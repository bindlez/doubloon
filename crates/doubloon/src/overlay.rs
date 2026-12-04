//! The in-match overlay: a layered, click-through, never-focusing window.
//!
//! Cost model, because this is the one thing that touches the game's screen:
//! nothing is drawn on a timer. The window repaints only when the number or the
//! status changes, which is a few times per match. There is no present hook, no
//! GPU work, and no per-frame animation, so the steady-state cost is zero.
//!
//! Styles are the standard non-intrusive set: `WS_EX_LAYERED | WS_EX_TRANSPARENT
//! | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TOPMOST`. It never takes focus
//! and never eats a click.

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::sys::{self, *};

/// A failed layered-window update used to be invisible: the panel would simply
/// not appear. Log the first failure instead of swallowing it on every paint.
static PAINT_WARNED: AtomicBool = AtomicBool::new(false);

// Packed the way Win32 packs a colour: 0x00BBGGRR. The compositor unpacks the
// channels by hand, so these stay readable as "the green one".
pub const ACCENT_OK: u32 = 0x00A8_E76E; // green
pub const ACCENT_WARN: u32 = 0x0066_D1FF; // amber
pub const ACCENT_IDLE: u32 = 0x00A0_8290; // grey-violet

pub struct Overlay {
    hwnd: HWND,
    class: Vec<u16>,
    mem: HDC,
    dib: HBITMAP,
    old: HGDIOBJ,
    font: HFONT,
    font_sub: HFONT,
    bits: *mut u8,
    w: i32,
    h: i32,
    scale: i32,
    visible: bool,
    text: String,
    sub: String,
    /// Layout width reference; see `set_reserve`.
    reserve: String,
    accent: u32,
    coverage: Vec<u8>,
    panel_mask: Vec<u8>,
    /// The mask only depends on the surface size, so repaints reuse it.
    mask_ready: bool,
}

unsafe impl Send for Overlay {}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_DESTROY => {
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

impl Overlay {
    pub fn new() -> Result<Overlay, String> {
        crate::ocr::init_apartment();
        unsafe {
            let hinst = GetModuleHandleW(std::ptr::null());
            if hinst.is_null() {
                return Err("GetModuleHandleW failed".into());
            }
            let class = sys::wide("DoubloonOverlay");
            let wc = WNDCLASSW {
                style: 0,
                lpfnWndProc: Some(wndproc),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: hinst,
                hIcon: std::ptr::null_mut(),
                hCursor: std::ptr::null_mut(),
                hbrBackground: std::ptr::null_mut(),
                lpszMenuName: std::ptr::null(),
                lpszClassName: class.as_ptr(),
            };
            RegisterClassW(&wc);

            let ex_style = WS_EX_LAYERED
                | WS_EX_TRANSPARENT
                | WS_EX_TOOLWINDOW
                | WS_EX_NOACTIVATE
                | WS_EX_TOPMOST;
            let title = sys::wide("Doubloon");
            let hwnd = CreateWindowExW(
                ex_style,
                class.as_ptr(),
                title.as_ptr(),
                WS_POPUP,
                0,
                0,
                10,
                10,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                hinst,
                std::ptr::null_mut(),
            );
            if hwnd.is_null() {
                return Err("CreateWindowExW failed".into());
            }

            let screen = GetDC(std::ptr::null_mut());
            let mem = CreateCompatibleDC(screen);
            ReleaseDC(std::ptr::null_mut(), screen);
            if mem.is_null() {
                DestroyWindow(hwnd);
                return Err("CreateCompatibleDC failed".into());
            }

            let face = sys::wide("Segoe UI Semibold");
            let face_sub = sys::wide("Segoe UI");
            let font = CreateFontW(
                -20,
                0,
                0,
                0,
                FW_SEMIBOLD,
                0,
                0,
                0,
                DEFAULT_CHARSET,
                0,
                0,
                ANTIALIASED_QUALITY,
                0,
                face.as_ptr(),
            );
            let font_sub = CreateFontW(
                -12,
                0,
                0,
                0,
                400,
                0,
                0,
                0,
                DEFAULT_CHARSET,
                0,
                0,
                ANTIALIASED_QUALITY,
                0,
                face_sub.as_ptr(),
            );

            Ok(Overlay {
                hwnd,
                class,
                mem,
                dib: std::ptr::null_mut(),
                old: std::ptr::null_mut(),
                font,
                font_sub,
                bits: std::ptr::null_mut(),
                w: 0,
                h: 0,
                scale: 1,
                visible: false,
                text: String::new(),
                sub: String::new(),
                reserve: String::new(),
                accent: ACCENT_IDLE,
                coverage: Vec::new(),
                panel_mask: Vec::new(),
                mask_ready: false,
            })
        }
    }

    pub fn hwnd(&self) -> HWND {
        self.hwnd
    }

    /// Width the panel is measured against even when `sub` is shorter. The
    /// panel is anchored by the corner the player picked, so a shorter sub would
    /// move the number sideways every chest; this keeps it still.
    pub fn set_reserve(&mut self, text: &str) {
        if self.reserve == text {
            return;
        }
        self.reserve = text.to_string();
        self.paint_checked();
    }

    /// Main line, small second line, accent colour. Repaints only on change.
    pub fn set(&mut self, text: &str, sub: &str, accent: u32) {
        if self.text == text && self.sub == sub && self.accent == accent {
            return;
        }
        self.text = text.to_string();
        self.sub = sub.to_string();
        self.accent = accent;
        self.paint_checked();
    }

    fn paint_checked(&mut self) {
        if let Err(e) = self.paint() {
            if !PAINT_WARNED.swap(true, Ordering::Relaxed) {
                eprintln!("doubloon: overlay paint failed: {e}");
            }
        }
    }

    pub fn set_scale(&mut self, scale: i32) {
        if self.scale != scale && scale > 0 {
            self.scale = scale;
            self.w = 0;
            self.h = 0;
            self.paint_checked();
        }
    }

    fn ensure_surface(&mut self, w: i32, h: i32) {
        if self.dib != std::ptr::null_mut() && self.w == w && self.h == h {
            return;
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
                return;
            }
            self.old = SelectObject(self.mem, dib as HGDIOBJ);
            self.dib = dib;
            self.bits = bits as *mut u8;
            self.w = w;
            self.h = h;
            self.coverage = vec![0u8; (w * h) as usize];
            self.panel_mask = vec![0u8; (w * h) as usize];
            self.mask_ready = false;
        }
    }

    fn paint(&mut self) -> Result<(), String> {
        if self.text.is_empty() {
            return Ok(());
        }
        let scale = self.scale.max(1);
        let pad = 10 * scale;
        let accent_w = 3 * scale;
        let gap = 3 * scale;

        unsafe {
            // Measure both lines with the target font selected. Extents are
            // safer than DT_CALCRECT here: measuring must not depend on the
            // (still tiny) surface the DC currently has selected.
            let main_w = sys::wide(&self.text);
            let sub_w = sys::wide(&self.sub);
            let reserve_w = if self.reserve.is_empty() {
                sys::wide(&self.sub)
            } else {
                sys::wide(&self.reserve)
            };
            let mut extent = SIZE::default();
            SelectObject(self.mem, self.font as HGDIOBJ);
            GetTextExtentPoint32W(
                self.mem,
                main_w.as_ptr(),
                (main_w.len() - 1) as i32,
                &mut extent,
            );
            let main_size = (extent.cx, extent.cy);
            // The reserve is a floor on the width, never a ceiling: a longer
            // sub still widens the panel rather than being clipped.
            extent = SIZE::default();
            SelectObject(self.mem, self.font_sub as HGDIOBJ);
            GetTextExtentPoint32W(
                self.mem,
                reserve_w.as_ptr(),
                reserve_w.len().saturating_sub(1) as i32,
                &mut extent,
            );
            let reserved = (extent.cx, extent.cy);
            extent = SIZE::default();
            GetTextExtentPoint32W(
                self.mem,
                sub_w.as_ptr(),
                sub_w.len().saturating_sub(1) as i32,
                &mut extent,
            );
            let sub_size = if self.sub.is_empty() {
                (0, 0)
            } else {
                (reserved.0.max(extent.cx), reserved.1.max(extent.cy))
            };

            let text_w = main_size.0.max(sub_size.0);
            let w = text_w + pad * 2 + accent_w + gap;
            let h = main_size.1 + if sub_size.1 > 0 { gap + sub_size.1 } else { 0 } + pad * 2;
            if w <= 0 || h <= 0 {
                return Ok(());
            }
            self.ensure_surface(w, h);
            if self.bits.is_null() {
                return Err("overlay surface allocation failed".into());
            }

            // 1. Draw white text on black into the DIB; the luminance is the
            //    glyph coverage, which is all a compositor needs.
            let len = (w * h * 4) as usize;
            std::ptr::write_bytes(self.bits, 0, len);
            SetBkMode(self.mem, TRANSPARENT);
            SetTextColor(self.mem, 0x00FF_FFFF);
            let mut r = RECT {
                left: pad + accent_w + gap,
                top: pad,
                right: w - pad,
                bottom: h - pad,
            };
            SelectObject(self.mem, self.font as HGDIOBJ);
            DrawTextW(
                self.mem,
                main_w.as_ptr(),
                (main_w.len() - 1) as i32,
                &mut r,
                DT_LEFT | DT_SINGLELINE | DT_NOPREFIX,
            );
            if !self.sub.is_empty() {
                let mut r2 = RECT {
                    left: pad + accent_w + gap,
                    top: pad + main_size.1 + gap,
                    right: w - pad,
                    bottom: h - pad,
                };
                SelectObject(self.mem, self.font_sub as HGDIOBJ);
                DrawTextW(
                    self.mem,
                    sub_w.as_ptr(),
                    (sub_w.len() - 1) as i32,
                    &mut r2,
                    DT_LEFT | DT_SINGLELINE | DT_NOPREFIX,
                );
            }

            let src = std::slice::from_raw_parts(self.bits, len);
            for (i, px) in src.chunks_exact(4).enumerate() {
                self.coverage[i] = px[0].max(px[1]).max(px[2]);
            }

            // 2. Build the rounded panel mask once per surface size; a repaint
            //    at the same size reuses it.
            if !self.mask_ready {
                let radius = (8 * scale) as i32;
                for y in 0..h {
                    for x in 0..w {
                        self.panel_mask[(y * w + x) as usize] = rounded_alpha(x, y, w, h, radius);
                    }
                }
                self.mask_ready = true;
            }

            // 3. Composite premultiplied BGRA back over the same buffer.
            const BG: (f32, f32, f32) = (14.0, 11.0, 22.0);
            const FG: (f32, f32, f32) = (252.0, 250.0, 255.0);
            let accent = (
                (self.accent & 0xFF) as f32,
                ((self.accent >> 8) & 0xFF) as f32,
                ((self.accent >> 16) & 0xFF) as f32,
            );
            let dst = std::slice::from_raw_parts_mut(self.bits, len);
            for y in 0..h {
                for x in 0..w {
                    let idx = (y * w + x) as usize;
                    let text_a = self.coverage[idx] as f32 / 255.0;
                    let panel_a = self.panel_mask[idx] as f32 / 255.0 * 0.80;
                    // Accent bar on the left edge.
                    let bar = if x >= pad / 2 && x < pad / 2 + accent_w && y >= pad && y < h - pad {
                        0.95
                    } else {
                        0.0
                    };
                    let base_a = panel_a.max(bar);
                    let base = if bar > 0.0 { accent } else { BG };
                    let out_a = text_a + base_a * (1.0 - text_a);
                    let ch = |fg: f32, bg: f32| -> u8 {
                        ((fg * text_a + bg * base_a * (1.0 - text_a)).min(255.0)) as u8
                    };
                    let o = idx * 4;
                    dst[o] = ch(FG.2, base.2);
                    dst[o + 1] = ch(FG.1, base.1);
                    dst[o + 2] = ch(FG.0, base.0);
                    dst[o + 3] = (out_a.min(1.0) * 255.0) as u8;
                }
            }

            // 4. Hand it to the compositor.
            let screen = GetDC(std::ptr::null_mut());
            let mut pt = POINT { x: 0, y: 0 };
            let mut rect = RECT::default();
            GetWindowRect(self.hwnd, &mut rect);
            pt.x = rect.left;
            pt.y = rect.top;
            let size = SIZE { cx: w, cy: h };
            let src_pt = POINT { x: 0, y: 0 };
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA,
            };
            let ok = UpdateLayeredWindow(
                self.hwnd, screen, &pt, &size, self.mem, &src_pt, 0, &blend, ULW_ALPHA,
            );
            ReleaseDC(std::ptr::null_mut(), screen);
            if ok == 0 {
                return Err("UpdateLayeredWindow failed".into());
            }
        }
        Ok(())
    }

    /// Anchor the overlay inside the game's client area, above the HUD. Takes
    /// the game window explicitly: whatever happens to be foreground is not
    /// necessarily the thing we are tracking.
    pub fn place(&mut self, game: HWND, corner: crate::config::Corner, offset: i32) {
        use crate::config::Corner;
        let Some((gx, gy, cw, ch)) = crate::capture::client_rect(game) else {
            return;
        };
        unsafe {
            let mut r = RECT::default();
            if GetWindowRect(self.hwnd, &mut r) == 0 {
                return;
            }
            let (w, h) = (r.width(), r.height());
            let (x, y) = match corner {
                Corner::TopLeft => (gx + offset, gy + offset),
                Corner::TopRight => (gx + cw - w - offset, gy + offset),
                Corner::BottomLeft => (gx + offset, gy + ch - h - offset),
                Corner::BottomRight => (gx + cw - w - offset, gy + ch - h - offset),
            };
            SetWindowPos(
                self.hwnd,
                (-1isize) as HWND,
                x,
                y,
                0,
                0,
                SWP_NOSIZE | SWP_NOACTIVATE,
            );
        }
    }

    pub fn show(&mut self, visible: bool) {
        if self.visible == visible {
            return;
        }
        self.visible = visible;
        unsafe {
            ShowWindow(self.hwnd, if visible { SW_SHOWNOACTIVATE } else { SW_HIDE });
        }
    }

    /// Drain pending window messages. Called from the pipeline loop, so the
    /// overlay needs no thread of its own.
    pub fn pump(&mut self) {
        unsafe {
            let mut msg = std::mem::zeroed::<MSG>();
            while PeekMessageW(&mut msg, self.hwnd, 0, 0, 1) != 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }
}

fn rounded_alpha(x: i32, y: i32, w: i32, h: i32, radius: i32) -> u8 {
    let r = radius.max(0) as f32;
    let cx = if x < radius {
        r
    } else if x >= w - radius {
        (w - 1 - radius) as f32
    } else {
        x as f32
    };
    let cy = if y < radius {
        r
    } else if y >= h - radius {
        (h - 1 - radius) as f32
    } else {
        y as f32
    };
    let dx = x as f32 - cx;
    let dy = y as f32 - cy;
    let dist = (dx * dx + dy * dy).sqrt();
    if dist <= r {
        255
    } else if dist <= r + 1.0 {
        ((r + 1.0 - dist) * 255.0) as u8
    } else {
        0
    }
}

impl Drop for Overlay {
    fn drop(&mut self) {
        unsafe {
            if self.dib != std::ptr::null_mut() {
                SelectObject(self.mem, self.old);
                DeleteObject(self.dib);
            }
            if self.font != std::ptr::null_mut() {
                DeleteObject(self.font as HGDIOBJ);
            }
            if self.font_sub != std::ptr::null_mut() {
                DeleteObject(self.font_sub as HGDIOBJ);
            }
            if !self.mem.is_null() {
                DeleteDC(self.mem);
            }
            if !self.hwnd.is_null() {
                DestroyWindow(self.hwnd);
            }
            let _ = &self.class;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Paints the real layered panel and measures it. Ignored by default: it
    /// needs an interactive desktop, which build machines do not have. Run it
    /// with `cargo test -p doubloon overlay -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn the_panel_fits_its_text_and_keeps_its_width() {
        let mut o = Overlay::new().expect("overlay window");
        o.set_scale(1);
        o.set_reserve("chests · this session");
        o.set("47", "chests · this session", ACCENT_IDLE);
        let (w, h) = (o.w, o.h);
        assert!(w > 0 && h > 0, "panel should paint, got {w}x{h}");

        // The reserve must not cap the width: longer text widens the panel.
        o.set(
            "47",
            "a subtitle much longer than the reserved one",
            ACCENT_IDLE,
        );
        assert!(o.w > w, "longer sub should widen the panel: {w} -> {}", o.w);

        // The pulse label is shorter, so it keeps the normal width instead of
        // moving the number sideways.
        o.set_reserve("chests · this session");
        o.set("47", "+1 chest", ACCENT_OK);
        assert_eq!((o.w, o.h), (w, h), "pulse must not resize the panel");

        // A wider number only grows the panel if it really is wider.
        o.set("123456", "+1 chest", ACCENT_OK);
        assert!(o.w >= w);
        println!("overlay panel = {w}x{h} px at scale 1");
    }
}
