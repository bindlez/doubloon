//! Battle Pass, Music Pass and OG Pass progress.
//!
//! All three advance from the same Season XP, so a session moves every pass at
//! once — but the tracks are different lengths and the Music Pass charges twice
//! the XP per tier. The level is *stored*, never derived: a guessed number is
//! worse than a typed one, and reading the pass screens is a separate job.
//!
//! Track lengths change between seasons, so `target` travels with the stored
//! level. A target of 0 means "use the definition's default".

pub struct PassDef {
    pub id: &'static str,
    pub label: &'static str,
    /// Default track length. The player can correct it; Epic changes these.
    pub target: u32,
    /// "level" or "tier", used in every sentence the UI builds.
    pub noun: &'static str,
    pub note: &'static str,
    /// The XP sentence, kept separate because the Battle Pass curve is
    /// progressive before it flattens: "80,000 XP per level" alone would be a
    /// lie for the first forty levels.
    pub xp_note: &'static str,
}

pub const PASSES: [PassDef; 3] = [
    PassDef {
        id: "battle",
        label: "Battle Pass",
        target: 100,
        noun: "level",
        note: "A hundred levels, then bonus pages",
        xp_note: "80,000 XP per level after the early curve",
    },
    PassDef {
        id: "music",
        label: "Music Pass",
        target: 50,
        noun: "tier",
        note: "Festival rewards on their own track",
        xp_note: "160,000 XP per tier",
    },
    PassDef {
        id: "og",
        label: "OG Pass",
        target: 45,
        noun: "level",
        note: "The short OG track, six pages",
        xp_note: "80,000 XP per level",
    },
];

pub fn def(id: &str) -> Option<&'static PassDef> {
    PASSES.iter().find(|p| p.id == id)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PassState {
    pub level: u32,
    pub target: u32,
}

/// Highest level a stored pass can hold. A typo should not create a
/// four-billion-level Battle Pass; the bar caps at 100% and anything past the
/// last reward is labelled as such.
pub const MAX_LEVEL: u32 = 10_000;

/// Longest track the editor and the screen reader accept. One owner: the scanner
/// refusing 501 while the editor accepts it is how a real level gets lost.
pub const MAX_TRACK: u32 = 500;

#[derive(Default, Clone, Copy)]
pub struct Update {
    pub level: Option<u32>,
    pub delta: Option<i32>,
    pub target: Option<u32>,
}

/// Resolve a requested update against the stored state. One owner for the
/// invariants the server and the API used to clamp separately:
///
/// * a level is never clamped to the track — lowering the track length must not
///   destroy progress you already earned;
/// * zero is not a track length, it is a mistake;
/// * deltas floor at 0 and nothing exceeds `MAX_LEVEL`.
pub fn resolve(saved: Option<&PassState>, update: Update) -> Result<PassState, &'static str> {
    let mut target = saved.map(|s| s.target).unwrap_or(0);
    if let Some(t) = update.target {
        if t == 0 {
            return Err("track length must be at least 1");
        }
        target = t.min(MAX_TRACK);
    }
    let base = saved.map(|s| s.level).unwrap_or(0) as i64;
    let level = match (update.level, update.delta) {
        (Some(v), _) => v as i64,
        (None, Some(d)) => base + d as i64,
        (None, None) => base,
    };
    Ok(PassState {
        level: level.clamp(0, MAX_LEVEL as i64) as u32,
        target,
    })
}

/// Effective track length for a stored state.
pub fn track_len(def: &PassDef, state: Option<&PassState>) -> u32 {
    match state {
        Some(s) if s.target > 0 => s.target,
        _ => def.target,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_three_passes_are_known() {
        let ids: Vec<&str> = PASSES.iter().map(|p| p.id).collect();
        assert_eq!(ids, vec!["battle", "music", "og"]);
        assert!(def("battle").is_some());
        assert!(def("music").is_some());
        assert!(def("og").is_some());
        assert!(def("nope").is_none());
        assert!(PASSES.iter().all(|p| p.target > 0 && !p.xp_note.is_empty()));
    }

    #[test]
    fn a_stored_target_wins_over_the_default() {
        let def = def("battle").unwrap();
        assert_eq!(track_len(def, None), 100);
        let saved = PassState {
            level: 12,
            target: 0,
        };
        assert_eq!(track_len(def, Some(&saved)), 100);
        let custom = PassState {
            level: 12,
            target: 120,
        };
        assert_eq!(track_len(def, Some(&custom)), 120);
    }

    #[test]
    fn a_target_edit_never_touches_the_level() {
        let saved = PassState {
            level: 43,
            target: 0,
        };
        let shrunk = resolve(
            Some(&saved),
            Update {
                target: Some(20),
                ..Update::default()
            },
        )
        .unwrap();
        assert_eq!(shrunk.level, 43, "shrinking the track keeps the level");
        assert_eq!(shrunk.target, 20);
        let restored = resolve(
            Some(&shrunk),
            Update {
                target: Some(100),
                ..Update::default()
            },
        )
        .unwrap();
        assert_eq!(restored.level, 43);
    }

    #[test]
    fn zero_is_not_a_track_length() {
        assert!(resolve(
            None,
            Update {
                target: Some(0),
                ..Update::default()
            }
        )
        .is_err());
    }

    #[test]
    fn deltas_floor_at_zero_and_levels_have_a_ceiling() {
        let saved = PassState {
            level: 3,
            target: 45,
        };
        let down = resolve(
            Some(&saved),
            Update {
                delta: Some(-10),
                ..Update::default()
            },
        )
        .unwrap();
        assert_eq!(down.level, 0);
        let up = resolve(
            Some(&saved),
            Update {
                level: Some(u32::MAX),
                ..Update::default()
            },
        )
        .unwrap();
        assert_eq!(up.level, MAX_LEVEL);
    }
}
