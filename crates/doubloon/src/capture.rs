//! Screen capture and game-window discovery.
//!
//! The capture path is deliberately the cheapest thing that works: one `BitBlt`
//! of the region of interest straight into a 32-bit DIB section, whose bits we
//! already own. No GPU copy of our own, no staging texture, no swap-chain hook.
//!
//! Measured on a 1920×1080 composited game: ~7.0 ms of wall time and ~0.26 ms of
//! CPU per grab, and — this is the important part — the wall time is **flat with
//! region size** (an 8×8 grab costs the same as a 653×130 one). So the cost is
//! the compositor handing over a frame, not the pixels, and shrinking the ROI
//! buys nothing. The rectangle *does* decide the OCR cost, which is per changed
//! frame: 12.5 ms for 653×130 at 2×, ~55 ms for 960×432. At the default 3 Hz a
//! reading session measures 3.9% of one core; an idle one (game unfocused) uses
//! 0.0 ms of CPU in a 12-second run.
//!
//! The live loop's trade-off is documented: `BitBlt` reads the composited
//! desktop, so it only works while the game is the visible foreground window
//! (which is exactly when the counter matters), and true exclusive fullscreen
//! bypasses DWM. Calibration uses `grab_window` (`PrintWindow`) instead, because
//! it is clicked from a browser that is by definition on top of the game.

/// True when a frame is essentially black. `PrintWindow` can return success for
/// a minimised or protected window and leave the surface untouched; without this
/// check that becomes a "good" calibration frame the user then drags a box on.
pub fn looks_blank(frame: &Frame) -> bool {
    let mut lit = 0u32;
    let mut total = 0u32;
    let step = ((frame.bgra.len() / 4 / 4_096).max(1)) * 4;
    let mut i = 0usize;
    while i + 3 < frame.bgra.len() {
        let sum = frame.bgra[i] as u32 + frame.bgra[i + 1] as u32 + frame.bgra[i + 2] as u32;
        if sum > 30 {
            lit += 1;
        }
        total += 1;
        i += step;
    }
    total > 0 && (lit as f32 / total as f32) < 0.01
}

use std::ffi::c_void;

use doubloon_core::vision::Frame;

use crate::sys::{self, *};

pub struct Capturer {
    screen: HDC,
    mem: HDC,
    dib: HBITMAP,
    old: HGDIOBJ,
    bits: *mut u8,
    w: i32,
    h: i32,
}

// Every handle in here is owned by this struct and only touched from the thread
// that created it; `Send` is to let the pipeline own it inside its worker.
unsafe impl Send for Capturer {}

impl Capturer {
    pub fn new() -> Result<Capturer, String> {
        unsafe {
            let screen = GetDC(std::ptr::null_mut());
            if screen.is_null() {
                return Err("GetDC(NULL) failed".into());
            }
            let mem = CreateCompatibleDC(screen);
            if mem.is_null() {
                ReleaseDC(std::ptr::null_mut(), screen);
                return Err("CreateCompatibleDC failed".into());
            }
            Ok(Capturer {
                screen,
                mem,
                dib: std::ptr::null_mut(),
                old: std::ptr::null_mut(),
                bits: std::ptr::null_mut(),
                w: 0,
                h: 0,
            })
        }
    }

    fn ensure_size(&mut self, w: i32, h: i32) -> Result<(), String> {
        if self.dib != std::ptr::null_mut() && self.w == w && self.h == h {
            return Ok(());
        }
        unsafe {
            if self.dib != std::ptr::null_mut() {
                SelectObject(self.mem, self.old);
                DeleteObject(self.dib);
                self.dib = std::ptr::null_mut();
                self.bits = std::ptr::null_mut();
            }
            let bmi = BITMAPINFO::bgra_top_down(w, h);
            let mut bits: *mut c_void = std::ptr::null_mut();
            let dib = CreateDIBSection(
                self.mem,
                &bmi,
                DIB_RGB_COLORS,
                &mut bits,
                std::ptr::null_mut(),
                0,
            );
            if dib.is_null() || bits.is_null() {
                return Err("CreateDIBSection failed".into());
            }
            self.old = SelectObject(self.mem, dib as HGDIOBJ);
            self.dib = dib;
            self.bits = bits as *mut u8;
            self.w = w;
            self.h = h;
        }
        Ok(())
    }

    /// Grab a screen rectangle (physical pixels) into a BGRA frame.
    pub fn grab(&mut self, x: i32, y: i32, w: i32, h: i32) -> Result<Frame, String> {
        if w <= 0 || h <= 0 {
            return Err("empty capture rectangle".into());
        }
        self.ensure_size(w, h)?;
        unsafe {
            if BitBlt(self.mem, 0, 0, w, h, self.screen, x, y, SRCCOPY) == 0 {
                return Err(
                    "BitBlt failed (is the region on a locked or protected surface?)".into(),
                );
            }
            let len = (w as usize) * (h as usize) * 4;
            let slice = std::slice::from_raw_parts(self.bits, len);
            let mut frame = Frame {
                w: w as usize,
                h: h as usize,
                stride: w as usize * 4,
                bgra: slice.to_vec(),
            };
            // GDI leaves the alpha byte untouched (zero). Everything downstream,
            // including Windows' OCR, expects opaque pixels.
            for px in frame.bgra.chunks_exact_mut(4) {
                px[3] = 255;
            }
            Ok(frame)
        }
    }
}

impl Capturer {
    /// Grab a sub-rectangle of a window's own surface with `PrintWindow`.
    ///
    /// `BitBlt` reads the composited desktop, so anything covering the game is
    /// what you get. That is correct for the live loop (which only runs when the
    /// game is foreground) but wrong for calibration: the dashboard lives in a
    /// browser, and clicking "Grab frame" puts that browser in front of the
    /// game. `PrintWindow` asks DWM for the window's own surface instead, so
    /// Setup sees the game no matter what is on top.
    pub fn grab_window(
        &mut self,
        hwnd: HWND,
        rx: i32,
        ry: i32,
        rw: i32,
        rh: i32,
    ) -> Result<Frame, String> {
        let (cx, cy, cw, ch) = client_rect(hwnd).ok_or("the game window has no client area")?;
        if rw <= 0 || rh <= 0 || rx < 0 || ry < 0 || rx + rw > cw || ry + rh > ch {
            return Err(format!(
                "region {rw}×{rh} at {rx},{ry} is outside the {cw}×{ch} client area"
            ));
        }
        unsafe {
            // `PrintWindow` paints the *whole window* into the DC, frame and all,
            // no matter which DIB size it is given. Capturing a client-sized DIB
            // therefore returned a title bar and cut off the bottom-right — the
            // pass screen's first scan looked offset because of it. Render at
            // window size, then crop from the client origin.
            let mut wr = RECT::default();
            if GetWindowRect(hwnd, &mut wr) == 0 {
                return Err("GetWindowRect failed".into());
            }
            let (ww, wh) = (wr.width(), wr.height());
            if ww <= 0 || wh <= 0 {
                return Err("window has no measurable frame".into());
            }
            let off_x = (cx - wr.left).max(0);
            let off_y = (cy - wr.top).max(0);
            self.ensure_size(ww.max(off_x + cw), wh.max(off_y + ch))?;
            if PrintWindow(hwnd, self.mem, PW_RENDERFULLCONTENT) == 0 {
                return Err("PrintWindow refused this window".into());
            }
            let src_stride = self.w as usize * 4;
            let src = std::slice::from_raw_parts(self.bits, src_stride * self.h as usize);
            let mut frame = Frame {
                w: rw as usize,
                h: rh as usize,
                stride: rw as usize * 4,
                bgra: vec![0u8; rw as usize * rh as usize * 4],
            };
            for row in 0..rh as usize {
                let from = (off_y as usize + ry as usize + row) * src_stride
                    + (off_x as usize + rx as usize) * 4;
                let to = row * frame.stride;
                frame.bgra[to..to + rw as usize * 4]
                    .copy_from_slice(&src[from..from + rw as usize * 4]);
            }
            for px in frame.bgra.chunks_exact_mut(4) {
                px[3] = 255;
            }
            Ok(frame)
        }
    }
}

impl Drop for Capturer {
    fn drop(&mut self) {
        unsafe {
            if self.dib != std::ptr::null_mut() {
                SelectObject(self.mem, self.old);
                DeleteObject(self.dib);
            }
            if self.mem != std::ptr::null_mut() {
                DeleteDC(self.mem);
            }
            if self.screen != std::ptr::null_mut() {
                ReleaseDC(std::ptr::null_mut(), self.screen);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_blank_surface_is_detected() {
        // `PrintWindow` can succeed and leave the surface untouched.
        assert!(looks_blank(&Frame::new(64, 64)));
        let mut lit = Frame::new(64, 64);
        for px in lit.bgra.chunks_exact_mut(4) {
            px[0] = 180;
            px[1] = 140;
            px[2] = 90;
            px[3] = 255;
        }
        assert!(!looks_blank(&lit));
        // Mostly dark with a little UI is still a real frame.
        let mut sparse = Frame::new(64, 64);
        for px in sparse.bgra.chunks_exact_mut(4).take(80) {
            px[0] = 240;
            px[1] = 240;
            px[2] = 240;
        }
        assert!(!looks_blank(&sparse));
    }
}

/// The game window we are watching.
#[derive(Clone, Debug)]
pub struct GameWindow {
    pub hwnd: HWND,
    pub exe: String,
    pub title: String,
}

unsafe impl Send for GameWindow {}

struct Search<'a> {
    needle: Option<&'a str>,
    found: Option<GameWindow>,
}

extern "system" fn enum_cb(hwnd: HWND, lp: LPARAM) -> BOOL {
    let search = unsafe { &mut *(lp as *mut Search) };
    if unsafe { IsWindowVisible(hwnd) } == 0 || unsafe { IsIconic(hwnd) } != 0 {
        return TRUE;
    }
    let mut pid = 0u32;
    unsafe {
        GetWindowThreadProcessId(hwnd, &mut pid);
    }
    if pid == 0 {
        return TRUE;
    }
    let exe = process_exe(pid).unwrap_or_default();
    let mut title_buf = [0u16; 512];
    let title_len = unsafe { GetWindowTextW(hwnd, title_buf.as_mut_ptr(), title_buf.len() as i32) };
    let title = sys::from_wide(&title_buf[..title_len.max(0) as usize]);
    let mut class_buf = [0u16; 256];
    let class_len = unsafe { GetClassNameW(hwnd, class_buf.as_mut_ptr(), class_buf.len() as i32) };
    let class = sys::from_wide(&class_buf[..class_len.max(0) as usize]);

    let matches = match search.needle {
        Some(needle) => {
            let n = needle.to_lowercase();
            title.to_lowercase().contains(&n)
                || class.to_lowercase().contains(&n)
                || exe.to_lowercase().contains(&n)
        }
        None => {
            exe.to_lowercase().contains("fortniteclient")
                && title.len() > 0
                // The shipping binary also owns hidden helper windows; the game
                // window is the one with a title and a size.
                && {
                    let mut r = RECT::default();
                    unsafe { GetClientRect(hwnd, &mut r) != 0 && r.width() > 320 && r.height() > 240 }
                }
        }
    };

    if matches {
        search.found = Some(GameWindow { hwnd, exe, title });
        return 0; // stop enumerating
    }
    TRUE
}

fn process_exe(pid: u32) -> Option<String> {
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle.is_null() {
            return None;
        }
        let mut buf = [0u16; 512];
        let mut size = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(handle, 0, buf.as_mut_ptr(), &mut size);
        CloseHandle(handle);
        if ok == 0 {
            return None;
        }
        let path = sys::from_wide(&buf[..size as usize]);
        Some(path.rsplit(['\\', '/']).next().unwrap_or(&path).to_string())
    }
}

/// Find the Fortnite window, or a window matching an explicit needle.
pub fn find_window(needle: Option<&str>) -> Option<GameWindow> {
    let mut search = Search {
        needle,
        found: None,
    };
    unsafe {
        EnumWindows(Some(enum_cb), &mut search as *mut Search as LPARAM);
    }
    search.found
}

/// Client area of `hwnd` in physical screen coordinates: `(x, y, w, h)`.
pub fn client_rect(hwnd: HWND) -> Option<(i32, i32, i32, i32)> {
    unsafe {
        let mut r = RECT::default();
        if GetClientRect(hwnd, &mut r) == 0 {
            return None;
        }
        let w = r.width();
        let h = r.height();
        if w <= 0 || h <= 0 {
            return None;
        }
        let mut origin = POINT { x: 0, y: 0 };
        if ClientToScreen(hwnd, &mut origin) == 0 {
            return None;
        }
        Some((origin.x, origin.y, w, h))
    }
}

/// True when `hwnd` is the foreground window or one of its children.
pub fn is_foreground(hwnd: HWND) -> bool {
    unsafe {
        let fg = GetForegroundWindow();
        if fg.is_null() {
            return false;
        }
        if fg == hwnd {
            return true;
        }
        let mut fg_pid = 0u32;
        let mut our_pid = 0u32;
        GetWindowThreadProcessId(fg, &mut fg_pid);
        GetWindowThreadProcessId(hwnd, &mut our_pid);
        fg_pid != 0 && fg_pid == our_pid
    }
}

pub fn is_minimized(hwnd: HWND) -> bool {
    unsafe { IsIconic(hwnd) != 0 }
}

/// Be per-monitor DPI aware before any window or coordinate exists, or a 125%
/// display silently gives every ROI the wrong rectangle.
pub fn make_dpi_aware() {
    unsafe {
        // DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2 == -4
        if SetProcessDpiAwarenessContext(-4isize) == 0 {
            SetProcessDPIAware();
        }
    }
}

pub fn open_in_browser(url: &str) {
    let op = sys::wide("open");
    let file = sys::wide(url);
    unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            op.as_ptr(),
            file.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            1, // SW_SHOWNORMAL
        );
    }
}

pub fn lower_this_thread_priority() {
    unsafe {
        SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
    }
}
