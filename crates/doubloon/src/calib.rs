//! Automatic region calibration.
//!
//! A pop-up is on screen for a couple of seconds; asking for one scan at the
//! instant the button is pressed is why calibration appeared not to work. This
//! watches the whole game window instead: every ~1.2 s it reads the full client
//! area, and the moment a chest pop-up (or an XP toast) is found it saves that
//! region and stops. Manual dragging stays the fallback.
//!
//! It captures the window, not the desktop, so the player can loot with the
//! dashboard in front. The watcher gives up after two minutes with a message,
//! and never writes a guessed region.

use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use doubloon_core::screen;
use doubloon_core::time;
use serde_json::{json, Value};

use crate::capture;
use crate::config::{self, Config, Paths};
use crate::ocr::Ocr;

const WATCH_SECONDS: i64 = 120;
const ATTEMPT_MS: u64 = 1_200;

pub struct Calibration {
    cfg: Arc<RwLock<Config>>,
    paths: Paths,
    inner: Mutex<Inner>,
}

struct Inner {
    generation: u64,
    watching: bool,
    attempts: u64,
    found: Option<Value>,
    error: String,
    started_at: i64,
    ends_at: i64,
}

impl Calibration {
    pub fn new(cfg: Arc<RwLock<Config>>, paths: Paths) -> Calibration {
        Calibration {
            cfg,
            paths,
            inner: Mutex::new(Inner {
                generation: 0,
                watching: false,
                attempts: 0,
                found: None,
                error: String::new(),
                started_at: 0,
                ends_at: 0,
            }),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn status(&self) -> Value {
        let i = self.lock();
        json!({
            "watching": i.watching,
            "attempts": i.attempts,
            "seconds_left": (i.ends_at - time::now_unix()).max(0),
            "found": i.found,
            "error": i.error,
            "started_at": i.started_at,
        })
    }

    pub fn start(self: &Arc<Self>) -> Value {
        let generation = {
            let mut i = self.lock();
            if i.watching {
                return self.status();
            }
            i.generation += 1;
            i.watching = true;
            i.attempts = 0;
            i.found = None;
            i.error.clear();
            i.started_at = time::now_unix();
            i.ends_at = i.started_at + WATCH_SECONDS;
            i.generation
        };
        let calib = self.clone();
        let _ = std::thread::Builder::new()
            .name("doubloon-calibrate".into())
            .spawn(move || calib.run(generation));
        self.status()
    }

    pub fn stop(&self) -> Value {
        {
            let mut i = self.lock();
            i.watching = false;
            i.generation += 1;
        }
        self.status()
    }

    fn active(&self, generation: u64) -> bool {
        let i = self.lock();
        i.watching && i.generation == generation
    }

    fn expired(&self) -> bool {
        time::now_unix() >= self.lock().ends_at
    }

    fn run(self: Arc<Self>, generation: u64) {
        capture::lower_this_thread_priority();
        let language = self
            .cfg
            .read()
            .map(|c| c.ocr_language.clone())
            .unwrap_or(None);
        let ocr = match Ocr::new(language.as_deref()) {
            Ok(ocr) => ocr,
            Err(e) => {
                self.finish(generation, None, e);
                return;
            }
        };
        while self.active(generation) && !self.expired() {
            match self.attempt(&ocr) {
                Ok(Some(found)) => {
                    self.finish(generation, Some(found), String::new());
                    return;
                }
                Ok(None) => {
                    let mut i = self.lock();
                    i.attempts += 1;
                }
                Err(e) => {
                    let mut i = self.lock();
                    i.attempts += 1;
                    i.error = e;
                }
            }
            for _ in 0..(ATTEMPT_MS / 200) {
                if !self.active(generation) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(200));
            }
        }
        self.finish(
            generation,
            None,
            "no chest pop-up appeared in two minutes — open one and press again, or drag the box manually"
                .to_string(),
        );
    }

    fn attempt(&self, ocr: &Ocr) -> Result<Option<Value>, String> {
        let cfg = self.cfg.read().map(|c| c.clone()).unwrap_or_default();
        let game = capture::find_window(cfg.window.as_deref()).ok_or_else(|| {
            "Fortnite window not found — calibration reads only the game window".to_string()
        })?;
        let (_, _, cw, ch) = capture::client_rect(game.hwnd)
            .ok_or_else(|| "the game window has no client area".to_string())?;
        let mut capturer = capture::Capturer::new()?;
        let frame = capturer.grab_window(game.hwnd, 0, 0, cw, ch)?;
        if capture::looks_blank(&frame) {
            return Err("the game surface came back blank (minimised or protected)".into());
        }
        let lines = crate::ocr::read_screen(ocr, &frame)?;
        let core_lines: Vec<screen::Line> = lines
            .iter()
            .map(|l| screen::Line {
                text: l.text.clone(),
                x: l.x,
                y: l.y,
                w: l.w as i32,
                h: l.h as i32,
            })
            .collect();
        let frame_w = frame.w as i32;
        let frame_h = frame.h as i32;
        let Some(hit) = screen::calibration(&core_lines, frame_w, frame_h) else {
            return Ok(None);
        };
        let roi = screen::chest_roi(&hit, frame_w, frame_h);
        let mut next = cfg;
        next.roi = roi;
        config::save(&self.paths.config(), &next).map_err(|e| e.to_string())?;
        if let Ok(mut slot) = self.cfg.write() {
            *slot = next;
        }
        Ok(Some(json!({
            "text": hit.text,
            "confidence": (hit.confidence * 100.0).round() as u32,
            "roi": roi,
        })))
    }

    fn finish(&self, generation: u64, found: Option<Value>, error: String) {
        let mut i = self.lock();
        if i.generation != generation {
            return;
        }
        i.watching = false;
        i.error = error;
        if found.is_some() {
            i.found = found;
        }
    }
}
