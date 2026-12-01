//! Reading a pass screen from recognized text.
//!
//! This is deliberately only a parser: the pixels are Windows OCR's job (in the
//! Windows crate) and the decision to save anything is the player's. A screen
//! gives us lines; this turns the ones that look like a level into a reading
//! with its evidence attached, and says nothing when it is not sure.
//!
//! The numbers here are checked against the same ceiling the pass editor uses:
//! no track is longer than 500, so "43,200 / 80,000" can never be mistaken for
//! "level 43 of 100".

use crate::passes::def;

/// A number on a pass screen has to be plausible as a level or a track length.
pub const MAX_TRACK: u32 = 500;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reading {
    /// A pass id from [`crate::passes::PASSES`], or `""` when the screen did
    /// not name the pass.
    pub id: &'static str,
    pub label: &'static str,
    pub level: Option<u32>,
    pub target: Option<u32>,
    /// The line this came from, so the dashboard can show why it believes it.
    pub evidence: String,
}

/// Read a pass screen. Returns at most one reading per pass, in the order the
/// passes are defined, plus any unattributed reading last.
pub fn read_pass_screen(text: &str) -> Vec<Reading> {
    let mut out: Vec<Reading> = Vec::new();
    let mut current: Option<&'static str> = None;

    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        let heading = named_pass(line);
        if let Some(id) = heading {
            current = Some(id);
        }
        let id = current.unwrap_or("");
        // "LEVEL 43", "TIER 17", "LVL 9" — the word is the strongest signal.
        let by_word = after_keyword(line, &["LEVEL", "TIER", "LVL"]);
        // "43 / 100", "17/50" — a level and a track length on one line. Without
        // a pass heading or a level word, any "a/b" on any screen becomes a
        // reading: a desktop scan turned "219/379 g" into a pass. The heading
        // is what makes a ratio mean a track.
        let by_ratio = if heading.is_some() || by_word.is_some() || current.is_some() {
            ratio(line)
        } else {
            None
        };
        let (level, target) = match (by_word, by_ratio) {
            (Some(l), Some((_, t))) => (Some(l), Some(t)),
            (Some(l), None) => (Some(l), None),
            (None, Some((l, t))) => (Some(l), Some(t)),
            (None, None) => continue,
        };
        add(&mut out, id, level, target, line);
    }

    order(out)
}

fn named_pass(line: &str) -> Option<&'static str> {
    let up = line.to_uppercase();
    if up.contains("BATTLE PASS") || up.contains("BATTLEPASS") {
        Some("battle")
    } else if up.contains("MUSIC PASS") || up.contains("FESTIVAL PASS") || up.contains("FESTIVAL") {
        Some("music")
    } else if up.contains("OG PASS") || up.contains("OGPASS") {
        Some("og")
    } else {
        None
    }
}

/// The first number after one of `keys`, allowing up to three punctuation
/// characters between the word and the digits (": ", " — ", "  ").
fn after_keyword(line: &str, keys: &[&str]) -> Option<u32> {
    let up = line.to_uppercase();
    for key in keys {
        let mut from = 0;
        while let Some(pos) = up[from..].find(key) {
            let at = from + pos + key.len();
            let rest = &up[at..];
            let skipped = rest.chars().take_while(|c| !c.is_ascii_digit()).count();
            if skipped <= 3 {
                let digits: String = rest
                    .chars()
                    .skip_while(|c| !c.is_ascii_digit())
                    .take_while(|c| c.is_ascii_digit())
                    .take(5)
                    .collect();
                if !digits.is_empty() {
                    if let Ok(v) = digits.parse::<u32>() {
                        if v <= MAX_TRACK {
                            return Some(v);
                        }
                    }
                }
            }
            from = at;
        }
    }
    None
}

/// A `level / target` pair, with or without spaces. Both sides must look like a
/// track, and a level can never exceed its track.
fn ratio(line: &str) -> Option<(u32, u32)> {
    let b = line.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if !b[i].is_ascii_digit() {
            i += 1;
            continue;
        }
        let start = i;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        let left = line[start..i].parse::<u32>().ok();
        let mut j = i;
        while j < b.len() && b[j] == b' ' {
            j += 1;
        }
        if j < b.len() && b[j] == b'/' {
            j += 1;
            while j < b.len() && b[j] == b' ' {
                j += 1;
            }
            let rstart = j;
            while j < b.len() && b[j].is_ascii_digit() {
                j += 1;
            }
            if j > rstart {
                if let (Some(left), Ok(right)) = (left, line[rstart..j].parse::<u32>()) {
                    if (1..=MAX_TRACK).contains(&left)
                        && (1..=MAX_TRACK).contains(&right)
                        && left <= right
                    {
                        return Some((left, right));
                    }
                }
            }
        }
    }
    None
}

fn add(out: &mut Vec<Reading>, id: &'static str, level: Option<u32>, target: Option<u32>, line: &str) {
    if let Some(r) = out.iter_mut().find(|r| r.id == id) {
        // The same screen often prints "LEVEL 43" and "43 / 100" on separate
        // lines. Fill the gaps; never replace a number with a different one —
        // two disagreeing levels is a reason to show the evidence, not to pick.
        if r.level.is_none() {
            if let Some(l) = level {
                r.level = Some(l);
                r.evidence = line.to_string();
            }
        }
        if r.target.is_none() {
            r.target = target;
        }
        return;
    }
    if level.is_none() && target.is_none() {
        return;
    }
    out.push(Reading {
        id,
        label: if id.is_empty() {
            "Unidentified pass"
        } else {
            def(id).map(|d| d.label).unwrap_or("Pass")
        },
        level,
        target,
        evidence: line.to_string(),
    });
}

/// Passes in their defined order, then unattributed readings. Stable output
/// keeps the dashboard from reshuffling between scans.
fn order(mut readings: Vec<Reading>) -> Vec<Reading> {
    readings.sort_by_key(|r| match r.id {
        "battle" => 0,
        "music" => 1,
        "og" => 2,
        _ => 3,
    });
    readings.dedup_by(|a, b| a.id == b.id && b.id.is_empty());
    readings
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn three_passes_on_one_screen() {
        let text = "BATTLE PASS\nLEVEL 43\n43 / 100\nMUSIC PASS\nTIER 17\n17/50\nOG PASS\nLEVEL 9";
        let got = read_pass_screen(text);
        assert_eq!(got.len(), 3);
        assert_eq!(got[0].id, "battle");
        assert_eq!((got[0].level, got[0].target), (Some(43), Some(100)));
        assert_eq!(got[1].id, "music");
        assert_eq!((got[1].level, got[1].target), (Some(17), Some(50)));
        assert_eq!(got[2].id, "og");
        assert_eq!((got[2].level, got[2].target), (Some(9), None));
    }

    #[test]
    fn a_ratio_without_a_pass_name_is_ignored() {
        // A desktop scan of an unrelated app reported "219/379 g" as a pass.
        // A track needs a pass around it, not just a pair of small numbers.
        assert!(read_pass_screen("43 / 100").is_empty());
        assert!(read_pass_screen("Fuel · macros\n219/379 g").is_empty());
    }

    #[test]
    fn a_word_level_needs_no_heading() {
        let got = read_pass_screen("LEVEL 63");
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].id, "");
        assert_eq!(got[0].level, Some(63));
        assert_eq!(got[0].label, "Unidentified pass");
    }

    #[test]
    fn a_ratio_in_a_named_pass_is_kept() {
        let got = read_pass_screen("BATTLE PASS\n62 / 100");
        assert_eq!(got[0].id, "battle");
        assert_eq!((got[0].level, got[0].target), (Some(62), Some(100)));
    }

    #[test]
    fn xp_numbers_are_not_pass_levels() {
        // The whole reason for the 500 ceiling: XP totals are thousands.
        let got = read_pass_screen("43,200 / 80,000 XP\nLEVEL 10000");
        assert!(got.is_empty(), "{got:?}");
    }

    #[test]
    fn words_without_numbers_say_nothing() {
        assert!(read_pass_screen("BATTLE PASS\nCLAIM ALL\nPREMIUM").is_empty());
    }

    #[test]
    fn level_and_ratio_merge_into_one_reading() {
        let got = read_pass_screen("BATTLE PASS\nLEVEL 43\nPROGRESS 43 / 100");
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].level, Some(43));
        assert_eq!(got[0].target, Some(100));
        assert!(got[0].evidence.contains("43"));
    }

    #[test]
    fn evidence_is_the_line_it_came_from() {
        let got = read_pass_screen("big text\nMusic Pass\nTier: 21 / 50");
        assert_eq!(got[0].id, "music");
        assert_eq!(got[0].evidence, "Tier: 21 / 50");
        assert_eq!((got[0].level, got[0].target), (Some(21), Some(50)));
    }

    #[test]
    fn a_level_past_its_track_is_not_trusted_as_a_pair() {
        // 5 / 3 is not a track; the ratio is skipped, but "LEVEL 5" still reads.
        let got = read_pass_screen("LEVEL 5\n5 / 3");
        assert_eq!(got[0].level, Some(5));
        assert_eq!(got[0].target, None);
    }

    #[test]
    fn first_number_wins_when_a_screen_disagrees() {
        let got = read_pass_screen("BATTLE PASS\nLEVEL 43\nLEVEL 44");
        assert_eq!(got[0].level, Some(43), "the first, with its evidence");
    }
}
