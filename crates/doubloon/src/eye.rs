//! `doubloon-eye` — the OCR reader for the game's screens, out of process.
//!
//! The dashboard no longer reads menus itself. This process owns that read: it
//! watches the game's client area, and when the screen holds still — a locker, an
//! Edit Style page, a Battle Pass reward panel — it runs one OCR pass and
//! publishes the result to `latest.json`. The dashboard polls that file, so the
//! same screen is never read twice by two processes.
//!
//! It is still the light half: one thread, no window, no console, no tray, no
//! overlay. A full-frame grab is cheap (`BitBlt` into a DIB we own), and a screen
//! in motion is never OCR'd at all.
//!
//! Everything it learns goes to `%LOCALAPPDATA%\Doubloon\eye\`:
//!
//!   latest.json   the last read: when, which window, how long, the lines, and
//!                 when the screen moved away from them
//!   eye.log       start/stop, window changes, reads, and errors
//!
//!   doubloon-eye [--window NAME] [--roi x,y,w,h] [--hz N] [--seconds N]
//!   doubloon-eye stop
//!
//! It reads the whole client area, because a menu is not inside the chest pop-up
//! region; `--roi` narrows a focused read, and `--hz` defaults to 1. `--seconds`
//! bounds a run; otherwise `doubloon-eye stop` ends it through a named event,
//! which doubles as the single-instance lock — a second copy leaves the first
//! alone.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::io::Write;
use std::path::Path;
use std::time::Duration;

use doubloon::capture::{self, Capturer, GameWindow};
use doubloon::config::{self, Paths};
use doubloon::feed::STOP_EVENT;
use doubloon::ocr::{self, Ocr, TextLine};
use doubloon::sys::{self, Clock};
use doubloon_core::time;
use doubloon_core::vision::{thumb, thumb_diff};

fn main() {
    capture::make_dpi_aware();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let command = match args.first().map(String::as_str) {
        Some("stop") => "stop",
        Some("help") | Some("--help") | Some("-h") => "help",
        _ => "run",
    };
    let code = match command {
        "stop" => stop(),
        "help" => 0,
        _ => run(&args),
    };
    std::process::exit(code);
}

fn run(args: &[String]) -> i32 {
    let paths = Paths::discover();
    let dir = paths.dir.join("eye");
    let _ = std::fs::create_dir_all(&dir);
    let latest_path = dir.join("latest.json");
    let mut log = Log::open(&dir.join("eye.log"));

    let cfg = config::load(&paths.config()).0;
    let opts = Opts::parse(args, &cfg);

    let stop = unsafe {
        let name = sys::wide(STOP_EVENT);
        sys::CreateEventW(std::ptr::null_mut(), 1, 0, name.as_ptr())
    };
    if stop.is_null() {
        log.say("could not create the stop event");
        return 1;
    }
    if unsafe { sys::GetLastError() } == sys::ERROR_ALREADY_EXISTS {
        log.say("another eye is already running; leaving it alone");
        return 0;
    }

    let ocr = match Ocr::new(cfg.ocr_language.as_deref()) {
        Ok(o) => o,
        Err(e) => {
            log.say(&format!("OCR unavailable: {e}"));
            return 1;
        }
    };
    capture::lower_this_thread_priority();
    let mut capturer = match Capturer::new() {
        Ok(c) => c,
        Err(e) => {
            log.say(&format!("capture unavailable: {e}"));
            return 1;
        }
    };

    let region = match opts.roi {
        Some(r) => format!("{}×{} at {},{}", r.2, r.3, r.0, r.1),
        None => "the whole client area".to_string(),
    };
    log.say(&format!(
        "started · OCR {} · {} Hz · {}",
        ocr.language, opts.hz, region
    ));

    let clock = Clock::new();
    let started = clock.now_ms();
    let period = (1_000 / opts.hz.max(1) as u64).max(100);
    let mut finder = Finder::new();
    let mut settled = Settled::new();
    let mut latest = Latest::default();
    // The thumbnail of the frame `latest` describes. When the screen stops
    // looking like it, the read is marked stale — no second OCR pass needed.
    let mut read_print: Option<[u8; 16 * 9]> = None;
    let mut seq = 0u64;
    let mut state = String::new();
    let mut label = String::new();
    // A menu can sit unchanged for minutes, and the dashboard drops a read it
    // cannot refresh. Read once on arrival and once after every idle stretch.
    let mut force = true;

    loop {
        if unsafe { sys::WaitForSingleObject(stop, 0) } == sys::WAIT_OBJECT_0 {
            log.say("stop event; leaving");
            break;
        }
        if let Some(limit) = opts.seconds {
            if clock.now_ms().saturating_sub(started) >= limit.saturating_mul(1_000) {
                log.say(&format!("{limit}s reached; leaving"));
                break;
            }
        }

        let tick = clock.now_ms();
        let Some(game) = finder.get(opts.window.as_deref(), tick) else {
            note(&mut log, &mut state, "idle · no game window");
            force = true;
            settled.reset();
            std::thread::sleep(Duration::from_millis(700));
            continue;
        };
        let name = if game.title.is_empty() {
            game.exe.clone()
        } else {
            game.title.clone()
        };
        if name != label {
            log.say(&format!("window: {name}"));
            label.clone_from(&name);
        }

        // The two states where a grab would be wasted: the game is not the
        // visible foreground (BitBlt would read whatever covers it) or it is
        // minimised (there is no surface at all).
        if capture::is_minimized(game.hwnd) || !capture::is_foreground(game.hwnd) {
            note(&mut log, &mut state, "idle · game not in front");
            force = true;
            settled.reset();
            std::thread::sleep(Duration::from_millis(400));
            continue;
        }

        let Some((gx, gy, cw, ch)) = capture::client_rect(game.hwnd) else {
            finder.forget();
            settled.reset();
            std::thread::sleep(Duration::from_millis(300));
            continue;
        };
        let Some(roi) = opts.region(cw, ch) else {
            note(&mut log, &mut state, "idle · no usable region");
            std::thread::sleep(Duration::from_millis(500));
            continue;
        };
        let frame = match capturer.grab(gx + roi.0, gy + roi.1, roi.2, roi.3) {
            Ok(f) => f,
            Err(e) => {
                note(&mut log, &mut state, &format!("capture failed: {e}"));
                force = true;
                settled.reset();
                std::thread::sleep(Duration::from_millis(500));
                continue;
            }
        };
        note(&mut log, &mut state, "watching");

        let print = thumb(&frame);
        // The screen has left the state `latest.json` describes. Say so once, so
        // the dashboard stops showing a menu the player is no longer looking at.
        if let Some(read) = read_print {
            if thumb_diff(&print, &read) > 8 {
                latest.moved = time::now_unix();
                read_print = None;
                match latest.write(&latest_path) {
                    Ok(()) => log.say("screen moved; the read is stale"),
                    Err(e) => log.say(&format!("could not mark latest.json stale: {e}")),
                }
            }
        }

        // Read only a screen that is holding still, and only once: that is what
        // keeps a match at zero OCR cost and a menu at one pass.
        if settled.observe(print) && (force || read_print.is_none()) {
            force = false;
            let t0 = clock.now_ns();
            match ocr::read_screen(&ocr, &frame) {
                Ok(lines) => {
                    let ms = ((clock.now_ns() - t0) / 1_000_000).max(0) as u32;
                    seq += 1;
                    latest = Latest {
                        seq,
                        window: name.clone(),
                        roi,
                        ms,
                        at: time::now_unix(),
                        moved: 0,
                        lines,
                    };
                    match latest.write(&latest_path) {
                        Ok(()) => log.say(&format!(
                            "read {ms} ms · {} lines · {}",
                            latest.lines.len(),
                            preview(&latest.lines)
                        )),
                        Err(e) => log.say(&format!("read {ms} ms but latest.json failed: {e}")),
                    }
                    read_print = Some(print);
                }
                Err(e) => log.say(&format!("OCR failed: {e}")),
            }
        }

        let spent = clock.now_ms().saturating_sub(tick);
        if spent < period {
            std::thread::sleep(Duration::from_millis(period - spent));
        }
    }

    unsafe {
        sys::CloseHandle(stop);
    }
    0
}

/// Signal the running eye to leave. A missing event means nothing was running,
/// which is not an error the caller can act on.
fn stop() -> i32 {
    let name = sys::wide(STOP_EVENT);
    let event = unsafe { sys::OpenEventW(sys::EVENT_MODIFY_STATE, 0, name.as_ptr()) };
    if event.is_null() {
        return 0;
    }
    let ok = unsafe { sys::SetEvent(event) };
    unsafe {
        sys::CloseHandle(event);
    }
    if ok == 0 {
        1
    } else {
        0
    }
}

#[derive(Clone, Debug)]
struct Opts {
    window: Option<String>,
    roi: Option<(i32, i32, i32, i32)>,
    hz: u32,
    seconds: Option<u64>,
}

impl Opts {
    fn parse(args: &[String], cfg: &config::Config) -> Opts {
        Opts {
            window: value(args, "--window").or_else(|| cfg.window.clone()),
            roi: value(args, "--roi").and_then(|v| parse_rect(&v)),
            hz: value(args, "--hz")
                .and_then(|v| v.parse().ok())
                .unwrap_or(1)
                .clamp(1, 10),
            seconds: value(args, "--seconds").and_then(|v| v.parse().ok()),
        }
    }

    /// The client-relative rectangle to grab. Menus are the point, so it is the
    /// whole client area unless `--roi` narrows it; the region is clamped,
    /// because a rectangle from a bigger window would otherwise read desktop
    /// pixels outside the game.
    fn region(&self, cw: i32, ch: i32) -> Option<(i32, i32, i32, i32)> {
        inside(self.roi.unwrap_or((0, 0, cw, ch)), cw, ch)
    }
}

fn inside(rect: (i32, i32, i32, i32), cw: i32, ch: i32) -> Option<(i32, i32, i32, i32)> {
    if cw <= 0 || ch <= 0 || rect.2 <= 0 || rect.3 <= 0 {
        return None;
    }
    let x = rect.0.max(0).min(cw);
    let y = rect.1.max(0).min(ch);
    let w = rect.2.min(cw - x);
    let h = rect.3.min(ch - y);
    (w > 0 && h > 0).then_some((x, y, w, h))
}

/// Decides when a screen is worth reading. `observe` counts frames that look
/// like the one before it; a game in motion never reaches the read state, so the
/// full-window OCR pass only happens on a screen that is actually holding still.
struct Settled {
    primed: bool,
    still: u32,
    last: [u8; 16 * 9],
}

impl Settled {
    fn new() -> Settled {
        Settled {
            primed: false,
            still: 0,
            last: [0u8; 16 * 9],
        }
    }

    /// True when this frame and the previous one look the same.
    fn observe(&mut self, print: [u8; 16 * 9]) -> bool {
        let same = self.primed && thumb_diff(&print, &self.last) <= 18;
        self.last = print;
        self.primed = true;
        self.still = if same {
            self.still.saturating_add(1)
        } else {
            0
        };
        self.still >= 1
    }

    fn reset(&mut self) {
        self.primed = false;
        self.still = 0;
    }
}

/// The last read, kept so the screen moving away can be recorded without OCR.
#[derive(Default)]
struct Latest {
    seq: u64,
    window: String,
    roi: (i32, i32, i32, i32),
    ms: u32,
    /// When the lines were read, and when the screen left them (0 = still).
    at: i64,
    moved: i64,
    lines: Vec<TextLine>,
}

impl Latest {
    /// Write `latest.json`: the contract the dashboard's `feed` module reads.
    fn write(&self, path: &Path) -> Result<(), String> {
        if self.at == 0 {
            // Nothing has been read yet, so there is nothing to mark stale.
            return Ok(());
        }
        let rows: Vec<serde_json::Value> = self
            .lines
            .iter()
            .map(|l| {
                serde_json::json!({
                    "text": l.text,
                    "x": l.x,
                    "y": l.y,
                    "w": l.w,
                    "h": l.h,
                })
            })
            .collect();
        let text = self
            .lines
            .iter()
            .map(|l| l.text.clone())
            .collect::<Vec<_>>()
            .join("\n");
        let body = serde_json::json!({
            "at": self.at,
            "moved": self.moved,
            "seq": self.seq,
            "window": self.window,
            "roi": [self.roi.0, self.roi.1, self.roi.2, self.roi.3],
            "ms": self.ms,
            "text": text,
            "lines": rows,
        });
        let bytes = serde_json::to_vec_pretty(&body).map_err(|e| format!("serialising: {e}"))?;
        std::fs::write(path, bytes).map_err(|e| format!("writing {}: {e}", path.display()))
    }
}

fn preview(lines: &[TextLine]) -> String {
    let joined = lines
        .iter()
        .take(3)
        .map(|l| l.text.as_str())
        .collect::<Vec<_>>()
        .join(" | ");
    joined.chars().take(120).collect()
}

/// Log only on a state change, so a game that is idle for an hour is one line,
/// not five thousand.
fn note(log: &mut Log, state: &mut String, message: &str) {
    if state.as_str() != message {
        log.say(message);
        *state = message.to_string();
    }
}

/// Append-only, and capped: this process has no console, so the log is the only
/// account of what it did.
struct Log {
    file: Option<std::fs::File>,
}

impl Log {
    fn open(path: &Path) -> Log {
        if let Ok(meta) = std::fs::metadata(path) {
            if meta.len() > 512 * 1024 {
                let _ = std::fs::remove_file(path);
            }
        }
        Log {
            file: std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(path)
                .ok(),
        }
    }

    fn say(&mut self, message: &str) {
        if let Some(file) = self.file.as_mut() {
            let _ = writeln!(file, "{} {message}", time::now_unix());
        }
    }
}

/// The window lookup is a full `EnumWindows`; caching it for two seconds keeps a
/// long-running eye from walking the window list every tick.
struct Finder {
    cached: Option<GameWindow>,
    checked_ms: u64,
}

impl Finder {
    fn new() -> Finder {
        Finder {
            cached: None,
            checked_ms: 0,
        }
    }

    fn get(&mut self, needle: Option<&str>, now_ms: u64) -> Option<GameWindow> {
        if self.cached.is_none() || now_ms.saturating_sub(self.checked_ms) > 2_000 {
            self.cached = capture::find_window(needle);
            self.checked_ms = now_ms;
        }
        self.cached.clone()
    }

    fn forget(&mut self) {
        self.cached = None;
        self.checked_ms = 0;
    }
}

fn value(args: &[String], name: &str) -> Option<String> {
    let prefix = format!("{name}=");
    let mut it = args.iter();
    while let Some(a) = it.next() {
        if a == name {
            return it.next().cloned();
        }
        if let Some(v) = a.strip_prefix(&prefix) {
            return Some(v.to_string());
        }
    }
    None
}

fn parse_rect(text: &str) -> Option<(i32, i32, i32, i32)> {
    let parts: Vec<i32> = text
        .split(',')
        .map(|p| p.trim().parse::<i32>())
        .collect::<Result<_, _>>()
        .ok()?;
    match parts.as_slice() {
        [x, y, w, h] => Some((*x, *y, *w, *h)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rect_is_clamped_into_the_client_area() {
        assert_eq!(
            inside((10, 20, 640, 120), 1920, 1080),
            Some((10, 20, 640, 120))
        );
        // A region captured on a bigger window cannot hang off the edge.
        assert_eq!(
            inside((1900, 1000, 640, 120), 1920, 1080),
            Some((1900, 1000, 20, 80))
        );
        assert_eq!(
            inside((-40, -10, 100, 50), 1920, 1080),
            Some((0, 0, 100, 50))
        );
        assert_eq!(inside((0, 0, 0, 0), 1920, 1080), None);
    }

    #[test]
    fn a_rect_argument_is_parsed_or_ignored() {
        assert_eq!(parse_rect("10,20,640,120"), Some((10, 20, 640, 120)));
        assert_eq!(
            parse_rect(" 10 , 20 , 640 , 120 "),
            Some((10, 20, 640, 120))
        );
        assert_eq!(parse_rect("10,20,640"), None);
        assert_eq!(parse_rect("a,b,c,d"), None);
    }

    #[test]
    fn the_default_region_is_the_whole_client_area() {
        let opts = Opts {
            window: None,
            roi: None,
            hz: 1,
            seconds: None,
        };
        assert_eq!(opts.region(1920, 1080), Some((0, 0, 1920, 1080)));
        // A focused read can still be asked for, and is clamped like any rect.
        let focused = Opts {
            roi: Some((10, 20, 640, 120)),
            ..opts.clone()
        };
        assert_eq!(focused.region(1920, 1080), Some((10, 20, 640, 120)));
        let big = Opts {
            roi: Some((1900, 1000, 640, 120)),
            ..opts
        };
        assert_eq!(big.region(1920, 1080), Some((1900, 1000, 20, 80)));
    }

    #[test]
    fn a_screen_is_read_only_after_it_holds_still() {
        let mut settled = Settled::new();
        let mut screen = [40u8; 16 * 9];
        // The first frame has nothing to compare with, so it never reads.
        assert!(!settled.observe(screen));
        assert!(settled.observe(screen));
        // A video background's shimmer is tolerated: one dimmed cell is still
        // the same screen.
        screen[70] = 44;
        assert!(settled.observe(screen));
        // A screen that actually changed is moving again until it settles.
        for cell in screen.iter_mut().take(30) {
            *cell = 220;
        }
        assert!(!settled.observe(screen));
        assert!(settled.observe(screen));
        // Alt-tabbing out and back gives the same answer as a fresh start.
        settled.reset();
        assert!(!settled.observe(screen));
    }

    #[test]
    fn a_read_is_written_in_the_shape_the_dashboard_reads() {
        let dir = std::env::temp_dir().join(format!("doubloon-eye-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let path = dir.join("latest.json");

        let mut latest = Latest {
            seq: 3,
            window: "Fortnite".into(),
            roi: (0, 0, 1920, 1080),
            ms: 61,
            at: 1_764_707_460,
            moved: 0,
            lines: vec![TextLine {
                text: "CLAIMED".into(),
                x: 1560,
                y: 1010,
                w: 200,
                h: 26,
            }],
        };
        latest.write(&path).expect("write");
        let reading = doubloon::feed::load(&path).expect("the dashboard can read it");
        assert_eq!(reading.seq, 3);
        assert_eq!(reading.ms, 61);
        assert_eq!(reading.text, "CLAIMED");
        assert_eq!(reading.lines.len(), 1);
        assert_eq!(reading.lines[0].w, 200);
        assert!(reading.is_current(1_764_707_500));

        // A screen the eye has moved on from must not stay current.
        latest.moved = 1_764_707_480;
        latest.write(&path).expect("write");
        let moved = doubloon::feed::load(&path).expect("still readable");
        assert!(!moved.is_current(1_764_707_500));

        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_dir(&dir);
    }
}
