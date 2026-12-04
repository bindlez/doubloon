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
use doubloon_core::menu::Menu;
use doubloon_core::model::{ContainerType, GameMode};
use doubloon_core::screen;
use doubloon_core::stats::SessionTracker;
use doubloon_core::time;
use doubloon_core::vision::{classify_popup, frame_hash, tidy, ChangeGate, Debouncer, GateEvent};

use crate::capture::{self, Capturer, GameWindow};
use crate::config::{Config, Paths};
use crate::feed;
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
    /// The last locker/edit-style screen `doubloon-eye` read, with provenance.
    pub menu: Mutex<Option<MenuRead>>,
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
            menu: Mutex::new(None),
        })
    }

    pub fn push(&self, kind: &'static str, detail: impl Into<String>, ms: u32) {
        let detail = detail.into();
        let now = time::now_unix();
        if let Ok(mut recent) = self.recent.lock() {
            // A scene that keeps reading the same non-chest line (an elimination
            // toast, a quest card) would otherwise rewrite the whole diagnostics
            // list at the capture rate. One line already says it.
            if recent
                .front()
                .is_some_and(|r| r.kind == kind && r.detail == detail)
            {
                return;
            }
            recent.push_front(Recent {
                at: now,
                kind,
                detail,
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

/// A menu the eye read, kept with where and how fast so the card can say so.
#[derive(Clone, Debug)]
pub struct MenuRead {
    pub at: i64,
    pub ms: u32,
    pub window: String,
    pub menu: Menu,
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

    let language = cfg.read().map(|c| c.ocr_language.clone()).unwrap_or(None);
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
    // One extra upscale step, switched on after a read that saw nothing. A
    // HUD-scale change can push the toast below the engine's comfortable glyph
    // height; one wasted pass is cheaper than a match of missed chests.
    let mut scale_boost = 0u32;
    // A blank frame happens constantly in a quiet notification column. One
    // failed boosted read every few seconds is enough to notice a HUD-scale
    // change without paying for a bigger OCR image most of the time.
    let mut last_boost_ms = 0u64;
    let mut local_cfg = cfg.read().map(|c| c.clone()).unwrap_or_default();

    // Menu data comes from `doubloon-eye`, not from a second OCR pass here: the
    // eye already reads the client area and writes `latest.json`. This thread
    // only parses that file, and only when the eye wrote a new read — so running
    // both processes does the OCR once, not twice.
    let feed = feed::path(&Paths::discover());
    let mut last_menu_seq = 0u64;
    let mut last_menu_poll = 0u64;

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

        // The eye's hand-off, polled at 1 Hz but parsed only when its seq moved.
        // This runs before our own window lookup: the eye's read is worth having
        // even when this thread's capture is idle. A read the eye has since seen
        // leave the screen (or one older than the horizon) drops the card rather
        // than letting it lie.
        if loop_start.saturating_sub(last_menu_poll) >= 1_000 {
            last_menu_poll = loop_start;
            match feed::load(&feed).filter(|r| r.is_current(time::now_unix())) {
                Some(reading) if reading.seq != last_menu_seq => {
                    last_menu_seq = reading.seq;
                    let menu = reading.menu();
                    let found = menu.is_some();
                    if let Ok(mut slot) = shared.menu.lock() {
                        *slot = menu.map(|menu| MenuRead {
                            at: reading.at,
                            ms: reading.ms,
                            window: reading.window.clone(),
                            menu,
                        });
                    }
                    if found {
                        shared.push(
                            "menu",
                            format!("doubloon-eye · {} ms", reading.ms),
                            reading.ms,
                        );
                    }
                }
                Some(_) => {}
                None => {
                    last_menu_seq = 0;
                    let had = shared
                        .menu
                        .lock()
                        .map(|mut slot| slot.take().is_some())
                        .unwrap_or(false);
                    if had {
                        shared.push("menu", "the eye's read went stale", 0);
                    }
                }
            }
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
                let was_boosted = scale_boost > 0;
                let scale = (local_cfg.ocr_scale.max(1) + scale_boost).min(5);
                let started = clock.now_ns();
                // Boxes matter here: the chest rules use them to separate a
                // pop-up from a quest line, and a single pass over the
                // notification column is what keeps this light.
                match crate::ocr::read_region(&ocr, &frame, scale) {
                    Ok(lines) => {
                        let elapsed_ms = ((clock.now_ns() - started) / 1_000_000).max(0) as u32;
                        shared.ocr_runs.fetch_add(1, Ordering::Relaxed);
                        shared.ocr_ms.store(elapsed_ms, Ordering::Relaxed);
                        let text = lines
                            .iter()
                            .map(|l| l.text.as_str())
                            .collect::<Vec<_>>()
                            .join("\n");
                        let cleaned = tidy(&text, 80);
                        if let Ok(mut slot) = shared.last_text.lock() {
                            *slot = cleaned;
                        }
                        let kinds = popups(&lines);
                        let mode = GameMode::parse(&local_cfg.game_mode).unwrap_or_default();
                        let count = debounce.accept_count(kinds.len(), now);
                        for kind in kinds.iter().take(count) {
                            on_chest(
                                &shared,
                                &ledger,
                                &mut session,
                                *kind,
                                mode,
                                text.trim(),
                                elapsed_ms,
                                now,
                            );
                        }
                        // One extra upscale after a read that saw nothing at all,
                        // then back to normal. Leaving it on made every later read
                        // in a quiet scene pay for a bigger OCR pass until a chest
                        // happened to land; the documented cost is one frame.
                        if count > 0 || was_boosted {
                            scale_boost = 0;
                        }
                        if count == 0
                            && !was_boosted
                            && lines.is_empty()
                            && now.saturating_sub(last_boost_ms) > 5_000
                        {
                            scale_boost = 1;
                            last_boost_ms = now;
                        }
                        if kinds.is_empty() && mentions_xp(&text) {
                            // A read that carried XP or a plus but did not count
                            // is the one case worth recording: it is how a
                            // missed chest names its own reason.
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
            let sub = if pulsing {
                "+1 chest"
            } else {
                "chests · this session"
            };
            let accent = if pulsing {
                overlay::ACCENT_OK
            } else if shared
                .last_error
                .lock()
                .map(|e| e.is_empty())
                .unwrap_or(true)
            {
                overlay::ACCENT_IDLE
            } else {
                overlay::ACCENT_WARN
            };
            o.set_scale(dpi_scale(o.hwnd()));
            o.set_reserve("chests · this session");
            o.set(&text, &sub, accent);
            o.place(
                game.hwnd,
                local_cfg.corner,
                local_cfg.offset * dpi_scale(o.hwnd()) / 96,
            );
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
    mode: GameMode,
    text: &str,
    ocr_ms: u32,
    now_ms: u64,
) {
    let now = time::now_unix();
    // Open the session (rolling after a gap) but only commit the count if the
    // row is really appended: a deduped or sealed row must not raise the rate.
    let match_id = session.open(now);
    let seq = shared.hits.load(Ordering::Relaxed) + 1;
    let event = doubloon_core::ChestEvent::live(match_id, seq, now, kind).in_mode(mode);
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
        shared.push(
            kind.label(),
            format!("{} · {ocr_ms}ms", tidy(text, 40)),
            ocr_ms,
        );
    } else {
        // Dedupe or a sealed match: still tell the user we saw it, but do not
        // move the counter. A silent no-op is how counters and ledgers drift.
        shared.push("duplicate", tidy(text, 40), ocr_ms);
    }
}

fn pause(ms: u64) {
    std::thread::sleep(Duration::from_millis(ms));
}

/// What a live read of the notification column means, if anything.
///
/// The study recorder and the live loop must agree on this rule, so both go
/// through `screen::chests`: a labelled pop-up, or the bare `+600XP` toast this
/// season prints instead, and every toast the frame held rather than only the
/// first. `classify_popup` on its own needs the word CHEST, and a season of
/// label-less toasts is exactly what it cannot see.
/// `+` or an `XP` anywhere, checked without uppercasing the whole read. The
/// toast prints both; a quest or elimination card prints a signed XP too.
fn mentions_xp(text: &str) -> bool {
    text.contains('+')
        || text
            .as_bytes()
            .windows(2)
            .any(|w| w[0].to_ascii_uppercase() == b'X' && w[1].to_ascii_uppercase() == b'P')
}

fn popups(lines: &[crate::ocr::TextLine]) -> Vec<ContainerType> {
    let core: Vec<screen::Line> = lines
        .iter()
        .map(|l| screen::Line {
            text: l.text.clone(),
            x: l.x,
            y: l.y,
            w: l.w as i32,
            h: l.h as i32,
        })
        .collect();
    screen::chests(&core)
        .into_iter()
        // A labelled pop-up still names its container; a bare toast does not,
        // and a chest is the only thing that prints a signed 600.
        .map(|hit| classify_popup(&hit.text).unwrap_or(ContainerType::Normal))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(text: &str, x: i32, y: i32) -> crate::ocr::TextLine {
        crate::ocr::TextLine {
            text: text.to_string(),
            x,
            y,
            w: 53,
            h: 12,
        }
    }

    #[test]
    fn the_bare_600xp_toast_is_a_chest() {
        // The exact strings the 2026-12-02 session recorded, with the boxes the
        // toast printed in inside the notification column at 1920×1080.
        assert_eq!(
            popups(&[line("+600XP", 1300, 322)]),
            vec![ContainerType::Normal]
        );
        assert_eq!(
            popups(&[line("+ 600 xp", 1285, 300)]),
            vec![ContainerType::Normal]
        );
        // The recogniser's digit lookalikes and a split toast.
        assert_eq!(
            popups(&[line("+6OOXP", 1300, 322)]),
            vec![ContainerType::Normal]
        );
        assert_eq!(
            popups(&[line("+600", 1300, 318), line("XP", 1310, 318)]),
            vec![ContainerType::Normal]
        );
    }

    #[test]
    fn eliminations_and_quest_cards_are_not_chests() {
        assert!(popups(&[line("+200 XP", 1300, 330)]).is_empty());
        assert!(popups(&[line("+250 XP", 1300, 330)]).is_empty());
        assert!(popups(&[line("+6000 XP", 1300, 330)]).is_empty());
        assert!(popups(&[line(
            "Locate a buried Chest, likely to contain a sprite you're LUCKY LOCATOR looking for!",
            1194,
            771
        )])
        .is_empty());
    }

    #[test]
    fn a_labelled_pop_up_keeps_its_container_type() {
        assert_eq!(
            popups(&[line("+900 XP SPRITE CHEST", 1200, 320)]),
            vec![ContainerType::Sprite]
        );
    }

    #[test]
    fn a_repeated_diagnostic_line_is_not_pushed_twice() {
        // The notification column re-reads the same elimination toast for over a
        // second; the panel should hold one line, not one per frame.
        let shared = Shared::new();
        shared.push("unmatched", "+200 XP", 12);
        shared.push("unmatched", "+200 XP", 12);
        shared.push("unmatched", "+250 XP", 12);
        let recent = shared.recent.lock().unwrap();
        assert_eq!(recent.len(), 2);
        assert_eq!(recent.front().unwrap().detail, "+250 XP");
    }

    #[test]
    fn two_toasts_in_one_frame_both_count() {
        let kinds = popups(&[line("+600XP", 1300, 300), line("+600XP", 1300, 700)]);
        assert_eq!(kinds, vec![ContainerType::Normal, ContainerType::Normal]);
    }
}
