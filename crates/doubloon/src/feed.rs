//! The eye's `latest.json`: the one screen read the dashboard consumes.
//!
//! `doubloon-eye` owns reading the game's menus; this module is the dashboard's
//! end of that hand-off. Nothing here captures or recognizes anything — it parses
//! what the eye wrote, decides whether it still describes the screen, and hands
//! the lines to the same menu parser a Scan uses. Running both processes now
//! costs one OCR pass, not two.

use std::path::{Path, PathBuf};

use doubloon_core::menu::Menu;
use doubloon_core::screen::{self, Line};
use serde::Deserialize;

use crate::config::Paths;

/// A read older than this is stale even if the screen never moved: the eye may
/// have been closed, or the player may have sat in a menu it has since left.
pub const HORIZON_S: i64 = 180;

/// The eye's stop event, which it holds open for its whole life as the
/// single-instance lock. Its existence is therefore the liveness signal too.
pub const STOP_EVENT: &str = "Local\\DoubloonEye.stop";

pub fn path(paths: &Paths) -> PathBuf {
    paths.dir.join("eye").join("latest.json")
}

/// True while a `doubloon-eye` process is running.
pub fn running() -> bool {
    event_exists(STOP_EVENT)
}

fn event_exists(name: &str) -> bool {
    let wide = crate::sys::wide(name);
    let event = unsafe { crate::sys::OpenEventW(crate::sys::EVENT_MODIFY_STATE, 0, wide.as_ptr()) };
    if event.is_null() {
        return false;
    }
    unsafe {
        crate::sys::CloseHandle(event);
    }
    true
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Reading {
    /// When the eye read these lines (unix seconds).
    pub at: i64,
    /// When the eye last saw the screen move away from this read; 0 while it
    /// still matches. A read the eye has moved on from must not be shown.
    pub moved: i64,
    /// The eye's own counter, so a repeated poll is not parsed twice.
    pub seq: u64,
    pub window: String,
    /// How long the eye's OCR pass took.
    pub ms: u32,
    pub text: String,
    pub lines: Vec<Line>,
}

impl Reading {
    /// True while this read can honestly be shown as "on screen now".
    pub fn is_current(&self, now: i64) -> bool {
        self.at > 0 && self.moved <= self.at && now.saturating_sub(self.at) <= HORIZON_S
    }

    /// The locker, edit-style or reward screen these lines describe.
    pub fn menu(&self) -> Option<Menu> {
        screen::analyze(&self.lines).menu
    }
}

pub fn load(path: &Path) -> Option<Reading> {
    parse(&std::fs::read(path).ok()?)
}

/// A missing, half-written or older file is not an error worth surfacing: the
/// dashboard simply has no fresh read yet.
pub fn parse(bytes: &[u8]) -> Option<Reading> {
    let raw: Raw = serde_json::from_slice(bytes).ok()?;
    Some(Reading {
        at: raw.at,
        moved: raw.moved,
        seq: raw.seq,
        window: raw.window,
        ms: raw.ms,
        text: raw.text,
        lines: raw
            .lines
            .into_iter()
            .filter(|l| !l.text.trim().is_empty())
            .map(|l| Line {
                text: l.text,
                x: l.x,
                y: l.y,
                w: l.w,
                h: l.h,
            })
            .collect(),
    })
}

#[derive(Deserialize)]
struct Raw {
    #[serde(default)]
    at: i64,
    #[serde(default)]
    moved: i64,
    #[serde(default)]
    seq: u64,
    #[serde(default)]
    window: String,
    #[serde(default)]
    ms: u32,
    #[serde(default)]
    text: String,
    #[serde(default)]
    lines: Vec<RawLine>,
}

#[derive(Deserialize)]
struct RawLine {
    text: String,
    #[serde(default)]
    x: i32,
    #[serde(default)]
    y: i32,
    #[serde(default)]
    w: i32,
    #[serde(default)]
    h: i32,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_eye_read_becomes_the_reward_panel_its_lines_describe() {
        // The exact strings the live read returned from the Kawaii Team Leader
        // reward panel, wrapped in the shape `doubloon-eye` writes; the boxes are
        // the same stand-in layout the menu test uses.
        let json = r#"{
            "at": 1764707460, "moved": 0, "seq": 7, "window": "Fortnite",
            "ms": 61, "roi": [0, 0, 1920, 1080],
            "text": "LVL 14\nOUTFIT - FORTNITE STYLE\nKAWAII TEAM LEADER\nCLAIMED",
            "lines": [
                {"text": "LVL 14", "x": 1780, "y": 60, "w": 100, "h": 22},
                {"text": "OUTFIT - FORTNITE STYLE", "x": 80, "y": 764, "w": 357, "h": 16},
                {"text": "KAWAII TEAM LEADER", "x": 80, "y": 796, "w": 400, "h": 31},
                {"text": "CLAIMED", "x": 1560, "y": 1010, "w": 200, "h": 26}
            ]
        }"#;
        let reading = parse(json.as_bytes()).expect("a reading");
        assert_eq!(reading.seq, 7);
        assert_eq!(reading.ms, 61);
        assert_eq!(reading.lines.len(), 4);
        assert!(reading.is_current(1764707500));

        let menu = reading.menu().expect("a reward panel");
        assert_eq!(menu.kind, "reward");
        assert_eq!(menu.claimed, Some(true));
        assert_eq!(menu.level, Some(14));
        assert_eq!(
            menu.selected.expect("the reward").name,
            "Kawaii Team Leader"
        );
    }

    #[test]
    fn a_screen_the_eye_has_moved_on_from_is_not_current() {
        let read = Reading {
            at: 1_764_707_460,
            moved: 1_764_707_470,
            seq: 3,
            ..Default::default()
        };
        assert!(!read.is_current(1_764_707_471));
        // The same read, still on screen, stays current well after the moment it
        // was taken: a menu can sit unchanged for minutes.
        let still = Reading {
            moved: 0,
            ..read.clone()
        };
        assert!(still.is_current(1_764_707_460 + HORIZON_S));
        assert!(!still.is_current(1_764_707_460 + HORIZON_S + 1));
    }

    #[test]
    fn a_running_eye_is_visible_through_its_lock() {
        const TEST_EVENT: &str = "Local\\DoubloonEye.test";
        let wide = crate::sys::wide(TEST_EVENT);
        let event = unsafe { crate::sys::CreateEventW(std::ptr::null_mut(), 1, 0, wide.as_ptr()) };
        assert!(!event.is_null(), "could not create the test event");
        assert!(event_exists(TEST_EVENT), "the dashboard can see it");
        unsafe {
            crate::sys::CloseHandle(event);
        }
        assert!(!event_exists(TEST_EVENT), "and sees it leave");
    }

    #[test]
    fn a_write_that_never_happened_is_not_a_reading() {
        assert!(parse(b"").is_none());
        assert!(parse(b"{}").is_some(), "empty defaults are tolerated");
        assert!(parse(b"not json").is_none());
        // A read with no lines yet must not claim to be current.
        assert!(!parse(b"{}").expect("defaults").is_current(1_764_707_460));
    }
}
