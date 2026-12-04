//! Quest progress, kept the way a pass level is kept: one value per quest that
//! the newest record owns.
//!
//! The Scan tab already reads quests off a quest screen (`screen::quests`), but a
//! reading is a photograph. This module gives it a durable shape: a stable id so
//! scanning the same screen twice updates a row instead of adding a second one,
//! progress arithmetic, and the XP that is still on the table.
//!
//! Nothing here talks to Epic. The numbers are what you scanned or typed.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::screen::QuestGroup;

/// Progress counts Fortnite uses are small; this only stops a mistyped number
/// from becoming a bar nobody can fill.
pub const MAX_TARGET: u32 = 1_000_000;
/// Quest rewards are in the hundreds to low thousands. An OCR slip of an extra
/// digit should not invent a million XP of remaining work.
pub const MAX_XP: u64 = 100_000_000;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuestState {
    pub id: String,
    pub title: String,
    /// The heading the quest sat under (`Quests`, `Battle Pass`, a story arc),
    /// so a scan can group them the way the game does.
    #[serde(default)]
    pub group: String,
    pub have: u32,
    pub want: u32,
    /// XP paid on completion, when the screen showed it.
    #[serde(default)]
    pub xp: u64,
    #[serde(default)]
    pub updated_at: i64,
    /// `scan` when it came off the screen, `manual` when it was typed.
    #[serde(default)]
    pub source: String,
}

impl QuestState {
    pub fn new(
        title: &str,
        group: &str,
        have: u32,
        want: u32,
        xp: u64,
        now: i64,
        source: &str,
    ) -> Result<QuestState, String> {
        let title = clean(title, 120);
        if title.is_empty() {
            return Err("a quest needs a title".to_string());
        }
        if want == 0 || want > MAX_TARGET {
            return Err(format!("a target must be between 1 and {MAX_TARGET}"));
        }
        let group = clean(group, 40);
        Ok(QuestState {
            id: quest_id(&group, &title),
            title,
            group,
            have: have.min(MAX_TARGET),
            want,
            xp: xp.min(MAX_XP),
            updated_at: now,
            source: source.to_string(),
        })
    }

    /// Complete is arithmetic, not a flag someone has to remember to set: a quest
    /// at 5/5 is done whether it got there by scanning or by a typed nudge.
    pub fn is_done(&self) -> bool {
        self.want > 0 && self.have >= self.want
    }

    /// XP still on the table. A finished quest pays nothing more.
    pub fn remaining_xp(&self) -> u64 {
        if self.is_done() {
            0
        } else {
            self.xp
        }
    }

    pub fn frac(&self) -> f64 {
        if self.want == 0 {
            0.0
        } else {
            (self.have as f64 / self.want as f64).clamp(0.0, 1.0)
        }
    }

    pub fn left(&self) -> u32 {
        self.want.saturating_sub(self.have)
    }
}

/// Progress counts as a group heading plus a title, so `Search 5 chests` under
/// two different arcs is two quests — which is how the game shows them.
pub fn quest_id(group: &str, title: &str) -> String {
    // Canonical form first: a scan that reads extra spaces or a different case is
    // the same quest, and the hash has to agree with the slug about that.
    let slug = format!("{} {}", clean(group, 80), clean(title, 160)).to_lowercase();
    let mut out = String::from("quest-");
    let mut last_dash = true;
    for ch in slug.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch);
            last_dash = false;
        } else if !last_dash {
            out.push('-');
            last_dash = true;
        }
        if out.len() >= 56 {
            break;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    // Two long titles can share their first 56 characters; the hash of the full
    // text keeps their ids apart instead of merging two quests into one.
    format!("{out}-{:08x}", hash(&slug))
}

/// FNV-1a, 32 bit. Not security, just a stable suffix for a long id.
fn hash(s: &str) -> u32 {
    let mut h: u32 = 2_166_136_261;
    for b in s.as_bytes() {
        h ^= *b as u32;
        h = h.wrapping_mul(16_777_619);
    }
    h
}

fn clean(s: &str, max: usize) -> String {
    let mut out: String = s.split_whitespace().collect::<Vec<_>>().join(" ");
    out.truncate(max);
    out.trim().to_string()
}

/// Quest candidates from the last whole-screen read. A line with no target
/// (`1,000 XP` and nothing to count) is not trackable and is left out rather than
/// offered as a bar that can never move.
pub fn from_groups(groups: &[QuestGroup], now: i64) -> Vec<QuestState> {
    let mut seen: BTreeMap<String, QuestState> = BTreeMap::new();
    for g in groups {
        for q in &g.quests {
            let Some((have, want)) = q.progress else {
                continue;
            };
            if want == 0 {
                continue;
            }
            let Ok(state) = QuestState::new(
                &q.text,
                &g.title,
                have,
                want,
                q.xp.unwrap_or(0),
                now,
                "scan",
            ) else {
                continue;
            };
            match seen.get_mut(&state.id) {
                // The same quest can be recognized on two overlapping lines; the
                // larger reading of the same frame is the one to keep.
                Some(prev) => {
                    prev.have = prev.have.max(state.have);
                    prev.want = prev.want.max(state.want);
                    prev.xp = prev.xp.max(state.xp);
                }
                None => {
                    seen.insert(state.id.clone(), state);
                }
            }
        }
    }
    seen.into_values().collect()
}

/// A nudge to an existing quest. Every field is optional on purpose: the
/// dashboard sends `delta: 1` for a `+1`, and the Scan tab sends a whole
/// progress pair.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct Update {
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub group: Option<String>,
    #[serde(default)]
    pub have: Option<u32>,
    #[serde(default)]
    pub want: Option<u32>,
    #[serde(default)]
    pub xp: Option<u64>,
    #[serde(default)]
    pub delta: Option<i32>,
}

/// Resolve one update against the stored value. The id never changes: a corrected
/// title is the same quest, and a new id would leave the old row behind.
pub fn apply(prev: &QuestState, update: Update, now: i64) -> Result<QuestState, String> {
    let mut next = prev.clone();
    next.id = prev.id.clone();
    if let Some(title) = update.title {
        let title = clean(&title, 120);
        if title.is_empty() {
            return Err("a quest needs a title".to_string());
        }
        next.title = title;
    }
    if let Some(group) = update.group {
        next.group = clean(&group, 40);
    }
    if let Some(want) = update.want {
        if want == 0 || want > MAX_TARGET {
            return Err(format!("a target must be between 1 and {MAX_TARGET}"));
        }
        next.want = want;
    }
    if let Some(have) = update.have {
        next.have = have.min(MAX_TARGET);
    }
    if let Some(delta) = update.delta {
        next.have = (next.have as i64 + delta as i64).clamp(0, MAX_TARGET as i64) as u32;
    }
    if let Some(xp) = update.xp {
        next.xp = xp.min(MAX_XP);
    }
    next.updated_at = now;
    Ok(next)
}

#[derive(Default, Clone, Debug, Serialize)]
pub struct Summary {
    pub total: u64,
    pub open: u64,
    pub done: u64,
    pub xp_open: u64,
    pub xp_done: u64,
}

pub fn summary<'a>(quests: impl Iterator<Item = &'a QuestState>) -> Summary {
    let mut s = Summary::default();
    for q in quests {
        s.total += 1;
        if q.is_done() {
            s.done += 1;
            s.xp_done += q.xp;
        } else {
            s.open += 1;
            s.xp_open += q.xp;
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::screen::Quest as ScreenQuest;

    fn quest(title: &str, group: &str, have: u32, want: u32, xp: Option<u64>) -> QuestState {
        QuestState::new(title, group, have, want, xp.unwrap_or(0), 10, "scan").unwrap()
    }

    #[test]
    fn ids_are_stable_and_grouped() {
        let a = quest_id("Quests", "Search 5 chests");
        assert_eq!(a, quest_id("Quests", "  search   5 CHESTS "));
        assert_eq!(a, quest_id("Quests", "Search 5 chests"));
        // The same title under another heading is another quest.
        assert_ne!(a, quest_id("Story", "Search 5 chests"));
        assert!(a.starts_with("quest-"));
        assert!(a.len() <= 64, "id {a} is too long for a ledger row");
        // Long titles that share a prefix must not collapse into one row.
        let long = "Search 5 chests in named locations across the whole island today";
        let other = "Search 5 chests in named locations across the whole island now";
        assert_ne!(quest_id("Quests", long), quest_id("Quests", other));
    }

    #[test]
    fn a_scan_without_a_target_is_not_trackable() {
        let groups = vec![QuestGroup {
            title: "Quests".into(),
            quests: vec![
                ScreenQuest {
                    text: "Search 5 chests".into(),
                    progress: Some((2, 5)),
                    xp: Some(5_000),
                },
                ScreenQuest {
                    text: "Deal damage".into(),
                    progress: None,
                    xp: Some(1_000),
                },
                // Same quest twice with different readings: the larger one wins.
                ScreenQuest {
                    text: "Search 5 chests".into(),
                    progress: Some((3, 5)),
                    xp: None,
                },
            ],
        }];
        let out = from_groups(&groups, 1_700_000_000);
        assert_eq!(out.len(), 1);
        assert_eq!((out[0].have, out[0].want, out[0].xp), (3, 5, 5_000));
        assert_eq!(out[0].source, "scan");
    }

    #[test]
    fn progress_arithmetic_is_honest() {
        let q = quest("Search 5 chests", "Quests", 2, 5, Some(5_000));
        assert_eq!(q.left(), 3);
        assert!(!q.is_done());
        assert_eq!(q.remaining_xp(), 5_000);
        let mut done = q.clone();
        done.have = 6;
        assert!(done.is_done(), "past the target still counts as done");
        assert_eq!(done.remaining_xp(), 0);
        assert!((done.frac() - 1.0).abs() < 1e-9);
    }

    #[test]
    fn deltas_never_go_negative_and_keep_the_id() {
        let q = quest("Search 5 chests", "Quests", 1, 5, Some(5_000));
        let bumped = apply(
            &q,
            Update {
                delta: Some(2),
                ..Default::default()
            },
            11,
        )
        .unwrap();
        assert_eq!(bumped.have, 3);
        assert_eq!(bumped.id, q.id);
        assert_eq!(bumped.updated_at, 11);
        let floored = apply(
            &q,
            Update {
                delta: Some(-9),
                ..Default::default()
            },
            12,
        )
        .unwrap();
        assert_eq!(floored.have, 0);
        // A corrected title is the same quest, not a second one.
        let renamed = apply(
            &q,
            Update {
                title: Some("Search 5 chests (weekly)".into()),
                ..Default::default()
            },
            13,
        )
        .unwrap();
        assert_eq!(renamed.id, q.id);
        assert_eq!(renamed.title, "Search 5 chests (weekly)");
    }

    #[test]
    fn a_target_of_zero_is_refused() {
        assert!(QuestState::new("Search", "Quests", 0, 0, 10, 1, "manual").is_err());
        let q = quest("Search 5 chests", "Quests", 0, 5, None);
        assert!(apply(
            &q,
            Update {
                want: Some(0),
                ..Default::default()
            },
            2
        )
        .is_err());
    }

    #[test]
    fn the_summary_counts_open_and_done_xp_apart() {
        let quests = vec![
            quest("Search 5 chests", "Quests", 2, 5, Some(5_000)),
            quest("Open 3 ammo boxes", "Quests", 3, 3, Some(2_500)),
            quest("Visit a landmark", "Quests", 0, 1, Some(900)),
        ];
        let s = summary(quests.iter());
        assert_eq!((s.total, s.open, s.done), (3, 2, 1));
        assert_eq!(s.xp_open, 5_900);
        assert_eq!(s.xp_done, 2_500);
    }
}
