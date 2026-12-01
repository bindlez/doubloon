//! Multiplier and season schedule, loaded from data rather than baked into code.
//!
//! Epic announces Treasure Hours on social days in advance. A binary that hard-
//! codes them is stale the moment it ships, so the schedule is embedded JSON that
//! can be overridden by a file next to the ledger.

use std::collections::BTreeMap;
use std::path::Path;

use serde::Deserialize;

use crate::catalog::Category;
use crate::time;

const SCHEDULE_JSON: &str = r#"
{
  "season_id": "treasure-hunters-2026",
  "season_label": "Treasure Hunters",
  "season_end_utc": "2026-12-05T18:20:00Z",
  "windows": [
    {
      "id": "golden-week",
      "label": "Golden Week",
      "start_utc": "2026-11-28T00:00:00Z",
      "end_utc": "2026-12-05T18:20:00Z",
      "confirmed": true,
      "multipliers": {},
      "note": "All five weekly sets are back in the pool. This is a bigger pool, not a rate boost."
    },
    {
      "id": "final-treasure-hours",
      "label": "Final Treasure Hours",
      "start_utc": "2026-12-05T16:00:00Z",
      "end_utc": "2026-12-05T18:20:00Z",
      "confirmed": false,
      "multipliers": { "token": 1.5, "outfit": 7.5, "vehicle": 10.0 },
      "note": "Window from the in-game news card. The base rate was still unannounced on 1 Dec; category boosts are Epic's published Treasure Hours rates."
    }
  ]
}
"#;

#[derive(Deserialize)]
struct WindowJson {
    id: String,
    label: String,
    start_utc: String,
    end_utc: String,
    confirmed: bool,
    #[serde(default)]
    multipliers: BTreeMap<String, f64>,
    #[serde(default)]
    note: String,
}

#[derive(Deserialize)]
struct ScheduleJson {
    season_id: String,
    season_label: String,
    season_end_utc: String,
    #[serde(default)]
    windows: Vec<WindowJson>,
}

#[derive(Clone, Debug)]
pub struct Window {
    pub id: String,
    pub label: String,
    pub start: i64,
    pub end: i64,
    pub confirmed: bool,
    pub multipliers: BTreeMap<String, f64>,
    pub note: String,
}

impl Window {
    pub fn contains(&self, t: i64) -> bool {
        t >= self.start && t < self.end
    }

    pub fn multiplier(&self, category: Category) -> f64 {
        *self.multipliers.get(category.key()).unwrap_or(&1.0)
    }

    /// Whether this window changes any rate at all. Golden Week is a themed week
    /// that spans the season with an empty multiplier map, so calling it a boost
    /// would put a false line on screen for seven days.
    pub fn boosts(&self) -> bool {
        !self.multipliers.is_empty()
    }
}

#[derive(Clone, Debug)]
pub struct Schedule {
    pub season_id: String,
    pub season_label: String,
    pub season_end: i64,
    pub windows: Vec<Window>,
    /// Where this schedule came from, so the UI can say "embedded" or a path.
    pub source: String,
}

impl Schedule {
    /// The schedule compiled into the binary: correct for the season it shipped
    /// with, and honest about the one window it cannot confirm.
    pub fn embedded() -> Schedule {
        match Schedule::parse(SCHEDULE_JSON) {
            Ok(mut s) => {
                s.source = "embedded".to_string();
                s
            }
            Err(_) => Schedule {
                season_id: "unknown".into(),
                season_label: "Treasure Hunters".into(),
                season_end: time::parse_utc("2026-12-05T18:20:00Z").unwrap_or(0),
                windows: Vec::new(),
                source: "fallback".into(),
            },
        }
    }

    pub fn parse(json: &str) -> Result<Schedule, String> {
        let raw: ScheduleJson = serde_json::from_str(json).map_err(|e| e.to_string())?;
        let season_end = time::parse_utc(&raw.season_end_utc)
            .ok_or_else(|| format!("bad season_end_utc {:?}", raw.season_end_utc))?;
        let mut windows = Vec::with_capacity(raw.windows.len());
        for w in raw.windows {
            let start = time::parse_utc(&w.start_utc)
                .ok_or_else(|| format!("bad start_utc {:?} in {}", w.start_utc, w.id))?;
            let end = time::parse_utc(&w.end_utc)
                .ok_or_else(|| format!("bad end_utc {:?} in {}", w.end_utc, w.id))?;
            if end <= start {
                return Err(format!("window {} ends before it starts", w.id));
            }
            windows.push(Window {
                id: w.id,
                label: w.label,
                start,
                end,
                confirmed: w.confirmed,
                multipliers: w.multipliers,
                note: w.note,
            });
        }
        Ok(Schedule {
            season_id: raw.season_id,
            season_label: raw.season_label,
            season_end,
            windows,
            source: "parsed".into(),
        })
    }

    /// Prefer `schedule.json` beside the ledger; fall back to the embedded copy
    /// rather than refusing to start.
    pub fn load(path: Option<&Path>) -> Schedule {
        if let Some(path) = path {
            if let Ok(text) = std::fs::read_to_string(path) {
                if let Ok(mut s) = Schedule::parse(&text) {
                    s.source = path.display().to_string();
                    return s;
                }
            }
        }
        Schedule::embedded()
    }

    /// The window covering `t`, but only if it actually changes a rate.
    pub fn boost_at(&self, t: i64) -> Option<&Window> {
        self.window_at(t).filter(|w| w.boosts())
    }

    /// The earliest future window that changes a rate. Skips the decorative
    /// Golden Week window entirely.
    pub fn next_boost(&self, t: i64) -> Option<&Window> {
        self.windows
            .iter()
            .filter(|w| w.start > t && w.boosts())
            .min_by_key(|w| w.start)
    }

    /// The earliest window that has not started yet. The overlay uses it for a
    /// boost countdown, which is the one schedule fact worth carrying in-match.
    pub fn next_window(&self, t: i64) -> Option<&Window> {
        self.windows.iter().filter(|w| w.start > t).min_by_key(|w| w.start)
    }

    /// The most specific window covering `t`: the one that started latest.
    /// Windows nest (Golden Week spans the whole week, the final Treasure Hours
    /// sits inside it), so "first match" would let the broad window shadow the
    /// narrow one and silently discard the vehicle boost.
    pub fn window_at(&self, t: i64) -> Option<&Window> {
        self.windows
            .iter()
            .filter(|w| w.contains(t))
            .max_by_key(|w| w.start)
    }

    /// Multiplier for one category at one instant. The most specific window
    /// wins; outside every window the base rate applies.
    pub fn multiplier(&self, t: i64, category: Category) -> f64 {
        self.window_at(t)
            .map(|w| w.multiplier(category))
            .unwrap_or(1.0)
    }

    /// Label + token multiplier + whether that multiplier is confirmed.
    pub fn describe(&self, t: i64) -> (String, f64, bool) {
        match self.window_at(t) {
            Some(w) => (w.label.clone(), w.multiplier(Category::Token), w.confirmed),
            None => ("Normal rates".to_string(), 1.0, true),
        }
    }

    pub fn seconds_left(&self, now: i64) -> i64 {
        (self.season_end - now).max(0)
    }

    pub fn over(&self, now: i64) -> bool {
        now >= self.season_end
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_schedule_parses() {
        let s = Schedule::embedded();
        assert_eq!(s.season_id, "treasure-hunters-2026");
        assert_eq!(s.windows.len(), 2);
        assert_eq!(time::format_utc(s.season_end), "2026-12-05T18:20:00Z");
    }

    #[test]
    fn golden_week_is_not_a_boost() {
        let s = Schedule::embedded();
        let gw = s
            .windows
            .iter()
            .find(|w| w.id.contains("golden"))
            .expect("golden week window");
        assert!(gw.multipliers.is_empty(), "the data says no multiplier");
        assert!(!gw.boosts());
        assert!(s.boost_at(gw.start + 60).is_none(), "no boost during it");
        let next = s.next_boost(gw.start + 60).expect("a real boost later");
        assert!(next.boosts());
        assert!(next.start > gw.start + 60);
    }

    #[test]
    fn the_next_window_is_the_earliest_future_one() {
        let s = Schedule::embedded();
        let first = s.windows.iter().map(|w| w.start).min().unwrap();
        let next = s.next_window(first - 10).expect("a future window");
        assert_eq!(next.start, first);
        let last_end = s.windows.iter().map(|w| w.end).max().unwrap();
        assert!(s.next_window(last_end + 10).is_none(), "the season is over");
        // Inside the first window the answer is the second one, not the first.
        let inside = s.next_window(first + 60).unwrap();
        assert!(inside.start > first + 60);
    }

    #[test]
    fn golden_week_has_no_rate_boost() {
        let s = Schedule::embedded();
        let t = time::parse_utc("2026-12-02T12:00:00Z").unwrap();
        assert_eq!(s.multiplier(t, Category::Token), 1.0);
        assert_eq!(s.window_at(t).unwrap().id, "golden-week");
    }

    #[test]
    fn final_window_boosts_the_vehicle_most() {
        let s = Schedule::embedded();
        let t = time::parse_utc("2026-12-05T17:00:00Z").unwrap();
        assert_eq!(s.multiplier(t, Category::Vehicle), 10.0);
        assert_eq!(s.multiplier(t, Category::Token), 1.5);
        assert_eq!(s.multiplier(t, Category::Outfit), 7.5);
        assert_eq!(s.multiplier(t, Category::LoadingScreen), 1.0);
        assert!(!s.window_at(t).unwrap().confirmed);
    }

    #[test]
    fn outside_windows_is_normal_rate() {
        let s = Schedule::embedded();
        let t = time::parse_utc("2026-11-20T12:00:00Z").unwrap();
        assert!(s.window_at(t).is_none());
        assert_eq!(s.multiplier(t, Category::Token), 1.0);
        assert_eq!(s.describe(t).0, "Normal rates");
    }

    #[test]
    fn season_ends_and_counts_down() {
        let s = Schedule::embedded();
        let end = time::parse_utc("2026-12-05T18:20:00Z").unwrap();
        assert_eq!(s.seconds_left(end - 60), 60);
        assert_eq!(s.seconds_left(end + 60), 0);
        assert!(s.over(end));
        assert!(!s.over(end - 1));
    }

    #[test]
    fn a_broken_schedule_is_an_error_not_a_silent_default() {
        assert!(Schedule::parse("{").is_err());
        assert!(Schedule::parse(
            r#"{"season_id":"x","season_label":"x","season_end_utc":"2026-12-05T18:20:00Z",
                "windows":[{"id":"a","label":"a","start_utc":"2026-12-02T00:00:00Z",
                "end_utc":"2026-12-01T00:00:00Z","confirmed":true}]}"#
        )
        .is_err());
    }
}
