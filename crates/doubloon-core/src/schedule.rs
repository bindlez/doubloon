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
      "start_utc": "2026-11-28T14:00:00Z",
      "end_utc": "2026-12-05T18:20:00Z",
      "confirmed": true,
      "multipliers": {},
      "note": "All five weekly sets are back in the pool: 1 in 21 for any treasure, not a rate boost for one item."
    },
    {
      "id": "final-treasure-hours",
      "label": "Final Treasure Hours",
      "start_utc": "2026-12-05T16:20:00Z",
      "end_utc": "2026-12-05T18:20:00Z",
      "confirmed": true,
      "multipliers": { "token": 10.0, "outfit": 20.0, "vehicle": 10.0 },
      "note": "Epic's final session: 10x Treasure Hours stacked on Golden Week's 2x makes Gold Outfits 20x (1 in 78,125), with 10x Pirate Shop Access and 10x Gold Vehicles. Token odds fall to 1 in 13,750 — the best of the season, and still a lottery."
    }
  ],
  "milestones": [
    {
      "id": "golden-community-day",
      "label": "Golden Community Day login rewards",
      "kind": "login",
      "reward": true,
      "at_utc": "2026-12-05T14:00:00Z",
      "end_utc": "2026-12-05T20:00:00Z",
      "confirmed": true,
      "note": "Log in between 9 AM and 3 PM ET for the Golden Community 'Brella, Gold Streak Wrap and Hope's Rucksack back bling."
    },
    {
      "id": "golden-jonesy",
      "label": "Golden Jonesy Twitch Drops",
      "kind": "drops",
      "reward": true,
      "at_utc": "2026-12-05T14:00:00Z",
      "end_utc": "2026-12-07T14:00:00Z",
      "confirmed": true,
      "note": "Watch a partnered Fortnite stream while the window is open to earn the Golden Jonesy outfit."
    },
    {
      "id": "out-of-time-doors",
      "label": "Out of Time doors open",
      "kind": "event",
      "at_utc": "2026-12-05T18:20:00Z",
      "confirmed": true,
      "note": "The final Treasure Hours end and every other playlist closes. Get into the lobby before the finale starts."
    },
    {
      "id": "out-of-time",
      "label": "Out of Time finale",
      "kind": "event",
      "reward": true,
      "at_utc": "2026-12-05T19:00:00Z",
      "confirmed": true,
      "note": "Attend for one random unowned Solid Gold Captain outfit (Miku, Teto, A$AP Rocky, Lil Uzi Vert or Captain X) and the Out of Time loading screen. It is the end of Chapter 7."
    },
    {
      "id": "infinite-s1",
      "label": "Fortnite Infinite, Season 1",
      "kind": "launch",
      "at_utc": "2026-12-05T20:00:00Z",
      "confirmed": false,
      "note": "Epic says Battle Royale becomes Fortnite Infinite Season 1 on 5 Dec, after the event and downtime. The exact hour is not published, so this is a placeholder."
    },
    {
      "id": "pirate-shop-deadline",
      "label": "2026 Pirate Shop activation deadline",
      "kind": "deadline",
      "at_utc": "2026-12-16T00:00:00Z",
      "confirmed": true,
      "note": "A 2026 token must be activated by 15 Dec 21:00 GMT-3 (16 Dec 00:00 UTC). Activation makes every V-Bucks item in the Item Shop free for 14 days. A second activation is available in 2027."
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
struct MilestoneJson {
    id: String,
    label: String,
    #[serde(default = "default_kind")]
    kind: String,
    /// Whether attending pays out something guaranteed. The doors event is an
    /// event but not a reward, so kind alone cannot answer this.
    #[serde(default)]
    reward: bool,
    at_utc: String,
    #[serde(default)]
    end_utc: String,
    #[serde(default = "default_true")]
    confirmed: bool,
    #[serde(default)]
    note: String,
}

fn default_kind() -> String {
    "event".to_string()
}

fn default_true() -> bool {
    true
}

#[derive(Deserialize)]
struct ScheduleJson {
    season_id: String,
    season_label: String,
    season_end_utc: String,
    #[serde(default)]
    windows: Vec<WindowJson>,
    #[serde(default)]
    milestones: Vec<MilestoneJson>,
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

/// A dated thing that is not a rate change: a login window, the live event, a
/// Twitch drop, a deadline or the next season. They live in the schedule for
/// the same reason the windows do — they go stale in a week, and a data file
/// must be able to correct them without a rebuild.
#[derive(Clone, Debug)]
pub struct Milestone {
    pub id: String,
    pub label: String,
    /// `event`, `login`, `drops`, `deadline`, `launch`.
    pub kind: String,
    /// Attending this pays out something guaranteed (login, drops, finale).
    pub reward: bool,
    pub at: i64,
    pub end: Option<i64>,
    pub confirmed: bool,
    pub note: String,
}

impl Milestone {
    pub fn contains(&self, t: i64) -> bool {
        t >= self.at && self.end.map(|end| t < end).unwrap_or(t == self.at)
    }

    /// The last second this is still worth showing: an end if it has one,
    /// otherwise the moment itself.
    pub fn last(&self) -> i64 {
        self.end.unwrap_or(self.at)
    }

    /// Whether a player can tick this off. The schedule decides, not the kind:
    /// the doors open and the finale are both `event`, but only one pays out.
    pub fn attendance(&self) -> bool {
        self.reward
    }
}

#[derive(Clone, Debug)]
pub struct Schedule {
    pub season_id: String,
    pub season_label: String,
    pub season_end: i64,
    pub windows: Vec<Window>,
    pub milestones: Vec<Milestone>,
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
                milestones: Vec::new(),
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
        let mut milestones = Vec::with_capacity(raw.milestones.len());
        for m in raw.milestones {
            let at = time::parse_utc(&m.at_utc)
                .ok_or_else(|| format!("bad at_utc {:?} in {}", m.at_utc, m.id))?;
            let end = if m.end_utc.is_empty() {
                None
            } else {
                Some(
                    time::parse_utc(&m.end_utc)
                        .ok_or_else(|| format!("bad end_utc {:?} in {}", m.end_utc, m.id))?,
                )
            };
            if end.map(|e| e <= at).unwrap_or(false) {
                return Err(format!("milestone {} ends before it starts", m.id));
            }
            milestones.push(Milestone {
                id: m.id,
                label: m.label,
                kind: m.kind,
                reward: m.reward,
                at,
                end,
                confirmed: m.confirmed,
                note: m.note,
            });
        }
        Ok(Schedule {
            season_id: raw.season_id,
            season_label: raw.season_label,
            season_end,
            windows,
            milestones,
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
        self.windows
            .iter()
            .filter(|w| w.start > t)
            .min_by_key(|w| w.start)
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

    /// The next milestone of any kind. `None` once the last one has passed.
    pub fn next_milestone(&self, now: i64) -> Option<&Milestone> {
        self.milestones
            .iter()
            .filter(|m| m.last() > now)
            .min_by_key(|m| m.at)
    }

    /// The milestone happening right now, if one is open.
    pub fn milestone_at(&self, now: i64) -> Option<&Milestone> {
        self.milestones.iter().find(|m| m.contains(now))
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
    fn the_final_treasure_hours_are_the_confirmed_ten_times_window() {
        let s = Schedule::embedded();
        let t = time::parse_utc("2026-12-05T17:00:00Z").unwrap();
        assert_eq!(s.multiplier(t, Category::Vehicle), 10.0);
        assert_eq!(s.multiplier(t, Category::Token), 10.0);
        // 10x Treasure Hours on top of Golden Week's 2x: 1 in 78,125.
        assert_eq!(s.multiplier(t, Category::Outfit), 20.0);
        assert!((1.0 / (Category::Outfit.rate() * 20.0) - 78_125.0).abs() < 0.01);
        assert_eq!(s.multiplier(t, Category::LoadingScreen), 1.0);
        let w = s.window_at(t).unwrap();
        assert!(w.confirmed, "Epic announced the rates on 2 Dec");
        assert_eq!(time::format_utc(w.start), "2026-12-05T16:20:00Z");
        // Ten times 1 in 137,500 is the 1 in 13,750 the plan quotes.
        assert!((1.0 / (Category::Token.rate() * 10.0) - 13_750.0).abs() < 0.01);
    }

    #[test]
    fn the_milestones_carry_the_finale_rewards_and_deadline() {
        let s = Schedule::embedded();
        let ids: Vec<&str> = s.milestones.iter().map(|m| m.id.as_str()).collect();
        assert!(ids.contains(&"out-of-time"));
        assert!(ids.contains(&"golden-community-day"));
        assert!(ids.contains(&"golden-jonesy"));
        assert!(ids.contains(&"infinite-s1"));
        assert!(ids.contains(&"pirate-shop-deadline"));
        let event = s.milestones.iter().find(|m| m.id == "out-of-time").unwrap();
        assert_eq!(time::format_utc(event.at), "2026-12-05T19:00:00Z");
        assert_eq!(event.kind, "event");
        // The launch is explicitly unconfirmed until Epic posts a time.
        let launch = s.milestones.iter().find(|m| m.id == "infinite-s1").unwrap();
        assert!(!launch.confirmed);
        // The login window is a range, the finale is a moment.
        let login = s
            .milestones
            .iter()
            .find(|m| m.id == "golden-community-day")
            .unwrap();
        assert!(login.contains(time::parse_utc("2026-12-05T15:00:00Z").unwrap()));
        assert!(!login.contains(time::parse_utc("2026-12-05T21:00:00Z").unwrap()));
        assert_eq!(event.end, None);
        // Both are events; only the finale pays out for attending.
        assert!(event.attendance());
        let doors = s
            .milestones
            .iter()
            .find(|m| m.id == "out-of-time-doors")
            .unwrap();
        assert!(!doors.attendance(), "the doors opening is not a reward");
    }

    #[test]
    fn the_next_milestone_is_the_earliest_one_still_open() {
        let s = Schedule::embedded();
        let before = time::parse_utc("2026-12-03T12:00:00Z").unwrap();
        let next = s.next_milestone(before).expect("one is ahead");
        assert_eq!(next.id, "golden-community-day");
        let during = time::parse_utc("2026-12-05T15:00:00Z").unwrap();
        assert_eq!(
            s.milestone_at(during).map(|m| m.id.as_str()),
            Some("golden-community-day")
        );
        let after = time::parse_utc("2026-12-20T00:00:00Z").unwrap();
        assert!(s.next_milestone(after).is_none());
    }

    #[test]
    fn a_broken_milestone_is_an_error_too() {
        let bad = r#"{"season_id":"x","season_label":"x","season_end_utc":"2026-12-05T18:20:00Z",
            "milestones":[{"id":"m","label":"m","at_utc":"2026-12-05T19:00:00Z",
            "end_utc":"2026-12-05T18:00:00Z"}]}"#;
        assert!(Schedule::parse(bad).is_err());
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
