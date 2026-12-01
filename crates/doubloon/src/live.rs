//! The live pipeline: capture → change gate → OCR → classify → ledger.
//!
//! Threading and priority are part of the design, not an afterthought. This runs
//! on its own worker at `THREAD_PRIORITY_BELOW_NORMAL`, so the game always wins
//! the scheduler. The loop sleeps between captures; it is not a spin, and there
//! is no timer callback doing work 60 times a second.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, AtomicU64, AtomicU8, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use doubloon_core::ledger::{Ledger, Record};
use doubloon_core::model::ContainerType;
use doubloon_core::stats::SessionTracker;
use doubloon_core::time;
use doubloon_core::vision::{classify_popup, frame_hash, tidy, ChangeGate, Debouncer, GateEvent};

use crate::capture::{self, Capturer, GameWindow};
use crate::config::Config;
use crate::ocr::Ocr;
use crate::overlay::{self, Overlay};
use crate::sys::Clock;

pub const STATUS_IDLE: u8 = 0;
pub const STATUS_LISTENING: u8 = 1;
pub const STATUS_WARN: u8 = 2;
pub const STATUS_ERROR: u8 = 3;

#[derive(Clone, Debug)]
pub struct Recent {
    pub at: i64,
    pub kind: &'static str,
    pub detail: String,
    pub ms: u32,
}

pub struct Shared {
    pub status: AtomicU8,
    pub session_chests: AtomicU64,
    pub hits: AtomicU64,
    pub captures: AtomicU64,
    pub ocr_runs: AtomicU64,
    pub ocr_ms: AtomicU32,
    pub last_hit: AtomicI64,
    pub session_start: AtomicI64,
    /// Monotonic ms until which the overlay shows its "+1" pulse.
    pub pulse_until: AtomicU64,
    pub running: AtomicBool,
    pub last_text: Mutex<String>,
    pub last_error: Mutex<String>,
    pub window: Mutex<String>,
    pub recent: Mutex<VecDeque<Recent>>,
}

impl Shared {
    pub fn new() -> Arc<Shared> {
        Arc::new(Shared {
            status: AtomicU8::new(STATUS_IDLE),
            session_chests: AtomicU64::new(0),
            hits: AtomicU64::new(0),
            captures: AtomicU64::new(0),
            ocr_runs: AtomicU64::new(0),
            ocr_ms: AtomicU32::new(0),
            last_hit: AtomicI64::new(0),
            session_start: AtomicI64::new(0),
            pulse_until: AtomicU64::new(0),
            running: AtomicBool::new(false),
            last_text: Mutex::new(String::new()),
            last_error: Mutex::new(String::new()),
            window: Mutex::new(String::new()),
            recent: Mutex::new(VecDeque::with_capacity(32)),
        })
    }

    pub fn push(&self, kind: &'static str, detail: impl Into<String>, ms: u32) {
        let now = time::now_unix();
        if let Ok(mut recent) = self.recent.lock() {
            recent.push_front(Recent {
                at: now,
                kind,
                detail: detail.into(),
                ms,
            });
            while recent.len() > 24 {
                recent.pop_back();
            }
        }
    }

    pub fn error(&self, message: impl Into<String>) {
        let message = message.into();
        if let Ok(mut slot) = self.last_error.lock() {
            *slot = message.clone();
        }
        self.status.store(STATUS_ERROR, Ordering::Relaxed);
        self.push("error", message, 0);
    }

    pub fn status_label(&self) -> &'static str {
        match self.status.load(Ordering::Relaxed) {
            STATUS_LISTENING => "listening",
            STATUS_WARN => "warning",
            STATUS_ERROR => "error",
            _ => "idle",
        }
    }
}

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
        let stale = now_ms.saturating_sub(self.checked_ms) > 2_000;
        if stale || self.cached.is_none() {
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

/// Start the live worker. Returns immediately; the thread runs until the
/// process exits.
pub fn spawn(
    cfg: Arc<RwLock<Config>>,
    shared: Arc<Shared>,
    ledger: Arc<Mutex<Ledger>>,
) -> std::thread::JoinHandle<()> {
    std::thread::Builder::new()
        .name("doubloon-live".into())
        .spawn(move || run(cfg, shared, ledger))
        .expect("spawn live thread")
}

fn run(cfg: Arc<RwLock<Config>>, shared: Arc<Shared>, ledger: Arc<Mutex<Ledger>>) {
    capture::lower_this_thread_priority();
    let clock = Clock::new();

    let mut capturer = match Capturer::new() {
        Ok(c) => c,
        Err(e) => {
            shared.error(format!("capture unavailable: {e}"));
            return;
        }
    };

    let language = cfg
        .read()
        .map(|c| c.ocr_language.clone())
        .unwrap_or(None);
    let ocr = match Ocr::new(language.as_deref()) {
        Ok(o) => {
            shared.push("ocr", format!("engine ready ({})", o.language), 0);
            o
        }
        Err(e) => {
            shared.error(format!("OCR unavailable: {e}"));
            return;
        }
    };

    let mut finder = Finder::new();
    let mut gate = ChangeGate::new(cfg.read().map(|c| c.settle_ms).unwrap_or(160));
    let mut debounce = Debouncer::new(cfg.read().map(|c| c.cooldown_ms).unwrap_or(1_800));
    let mut session = SessionTracker::new(time::now_unix());
    shared
        .session_start
        .store(session.started(), Ordering::Relaxed);
    shared.running.store(true, Ordering::Relaxed);

    let mut overlay = match Overlay::new() {
        Ok(o) => Some(o),
        Err(e) => {
            shared.push("overlay", format!("unavailable: {e}"), 0);
            None
        }
    };

    let mut last_ocr_ms = 0u64;
    let mut last_cfg_poll = 0u64;
    let mut local_cfg = cfg.read().map(|c| c.clone()).unwrap_or_default();


    loop {
        let loop_start = clock.now_ms();

        // Re-read config about twice a second: ROI and overlay changes take
        // effect immediately without restarting the app.
        if loop_start.saturating_sub(last_cfg_poll) > 500 {
            if let Ok(c) = cfg.read() {
                if c.settle_ms != local_cfg.settle_ms {
                    gate = ChangeGate::new(c.settle_ms);
                }
                if c.cooldown_ms != local_cfg.cooldown_ms {
                    debounce = Debouncer::new(c.cooldown_ms);
                }
                local_cfg = c.clone();
            }
            last_cfg_poll = loop_start;
        }

        let game = finder.get(local_cfg.window.as_deref(), loop_start);
        let Some(game) = game else {
            shared.status.store(STATUS_IDLE, Ordering::Relaxed);
            if let Ok(mut w) = shared.window.lock() {
                w.clear();
            }
            if let Some(o) = overlay.as_mut() {
                o.show(false);
            }
            pause(700);
            continue;
        };

        if let Ok(mut w) = shared.window.lock() {
            let label = if game.title.is_empty() {
                game.exe.clone()
            } else {
                game.title.clone()
            };
            if *w != label {
                *w = label;
            }
        }

        if capture::is_minimized(game.hwnd) || !capture::is_foreground(game.hwnd) {
            shared.status.store(STATUS_IDLE, Ordering::Relaxed);
            if let Some(o) = overlay.as_mut() {
                o.show(false);
            }
            pause(250);
            continue;
        }

        let Some((gx, gy, cw, ch)) = capture::client_rect(game.hwnd) else {
            finder.forget();
            pause(300);
            continue;
        };

        let roi = local_cfg.roi.to_pixels(cw, ch);
        let frame = match capturer.grab(gx + roi.x, gy + roi.y, roi.w, roi.h) {
            Ok(f) => f,
            Err(e) => {
                shared.status.store(STATUS_WARN, Ordering::Relaxed);
                if let Ok(mut slot) = shared.last_error.lock() {
                    *slot = e;
                }
                pause(500);
                continue;
            }
        };
        shared.captures.fetch_add(1, Ordering::Relaxed);

        let hash = frame_hash(&frame);
        let now = clock.now_ms();
        if gate.observe(hash, now) == GateEvent::Fire {
            // A runaway OCR loop would be the one way this thread could cost
            // real frames, so cap it at ~8 reads/second regardless of config.
            let may_read = now.saturating_sub(last_ocr_ms) >= 120;
            if may_read {
                last_ocr_ms = now;
                let scale = local_cfg.ocr_scale.max(1);
                let upscaled = if scale > 1 { frame.scaled(scale) } else { frame.clone() };
                let started = clock.now_ns();
                match ocr.read(&upscaled) {
                    Ok(text) => {
                        let elapsed_ms = ((clock.now_ns() - started) / 1_000_000).max(0) as u32;
                        shared.ocr_runs.fetch_add(1, Ordering::Relaxed);
                        shared.ocr_ms.store(elapsed_ms, Ordering::Relaxed);
                        let cleaned = tidy(&text, 80);
                        if let Ok(mut slot) = shared.last_text.lock() {
                            *slot = cleaned.clone();
                        }
                        let kind = classify_popup(&text);
                        if debounce.accept(kind.is_some(), now) {
                            if let Some(kind) = kind {
                                on_chest(
                                    &shared,
                                    &ledger,
                                    &mut session,
                                    kind,
                                    text.trim(),
                                    elapsed_ms,
                                    now,
                                );
                            }
                        }
                        if kind.is_none() && text.to_uppercase().contains("CHEST") {
                            // The first real pop-up should teach us its exact
                            // words even when the classifier rejects them.
                            shared.push("unmatched", tidy(&text, 48), elapsed_ms);
                        }
                    }
                    Err(e) => {
                        shared.status.store(STATUS_WARN, Ordering::Relaxed);
                        if let Ok(mut slot) = shared.last_error.lock() {
                            *slot = e;
                        }
                    }
                }
            }
        }

        if shared.status.load(Ordering::Relaxed) != STATUS_ERROR {
            shared.status.store(STATUS_LISTENING, Ordering::Relaxed);
        }

        // Overlay: one paint per change, positioned inside the game's client
        // area. Never inside the play area's centre.
        if let Some(o) = overlay.as_mut() {
            let enabled = local_cfg.overlay;
            // One number and two words. The count is the only thing worth
            // reading mid-match; rates, mixes and streaks are for the
            // dashboard once you are out of the game.
            let chests = shared.session_chests.load(Ordering::Relaxed);
            let pulsing = loop_start < shared.pulse_until.load(Ordering::Relaxed);
            let text = format!("{chests}");
            let sub = if pulsing { "+1 chest" } else { "chests · this session" };
            let accent = if pulsing {
                overlay::ACCENT_OK
            } else if shared.last_error.lock().map(|e| e.is_empty()).unwrap_or(true) {
                overlay::ACCENT_IDLE
            } else {
                overlay::ACCENT_WARN
            };
            o.set_scale(dpi_scale(o.hwnd()));
            o.set_reserve("chests · this session");
            o.set(&text, &sub, accent);
            o.place(game.hwnd, local_cfg.corner, local_cfg.offset * dpi_scale(o.hwnd()) / 96);
            o.show(enabled);
            o.pump();
        }

        // Pace to the configured rate without drift.
        let period = 1_000u64 / local_cfg.fps.max(1) as u64;
        let spent = clock.now_ms().saturating_sub(loop_start);
        if spent < period {
            pause((period - spent).min(period));
        }
    }

}

/// Integer UI scale for this monitor: 1 at 100%, 2 at 200%. The overlay's
/// padding and fonts multiply by it, so a 150% display gets readable text
/// without a separate layout.
fn dpi_scale(hwnd: crate::sys::HWND) -> i32 {
    let dpi = unsafe { crate::sys::GetDpiForWindow(hwnd) };
    if dpi < 48 {
        return 1;
    }
    ((dpi as f32 / 96.0).round() as i32).clamp(1, 3)
}

fn on_chest(
    shared: &Shared,
    ledger: &Arc<Mutex<Ledger>>,
    session: &mut SessionTracker,
    kind: ContainerType,
    text: &str,
    ocr_ms: u32,
    now_ms: u64,
) {
    let now = time::now_unix();
    // Open the session (rolling after a gap) but only commit the count if the
    // row is really appended: a deduped or sealed row must not raise the rate.
    let match_id = session.open(now);
    let seq = shared.hits.load(Ordering::Relaxed) + 1;
    let event = doubloon_core::ChestEvent::live(match_id, seq, now, kind);
    let appended = {
        match ledger.lock() {
            Ok(mut l) => l
                .append(Record::Chest {
                    event: event.clone(),
                })
                .unwrap_or(false),
            Err(_) => false,
        }
    };
    if appended {
        session.commit();
        shared.hits.fetch_add(1, Ordering::Relaxed);
        shared
            .session_chests
            .store(session.count(), Ordering::Relaxed);
        shared
            .session_start
            .store(session.started(), Ordering::Relaxed);
        shared.last_hit.store(now, Ordering::Relaxed);
        // A chest you can see is also a chest you can feel without watching
        // the number: the overlay tints and says "+1" for a moment.
        shared.pulse_until.store(now_ms + 1_500, Ordering::Relaxed);
        shared.push(kind.label(), format!("{} · {ocr_ms}ms", tidy(text, 40)), ocr_ms);
    } else {
        // Dedupe or a sealed match: still tell the user we saw it, but do not
        // move the counter. A silent no-op is how counters and ledgers drift.
        shared.push("duplicate", tidy(text, 40), ocr_ms);
    }
}

fn pause(ms: u64) {
    std::thread::sleep(Duration::from_millis(ms));
}
