//! Reading the locker and edit-style menus into data.
//!
//! These screens are the only place the game names what the player owns, so the
//! parser is deliberately literal: a header decides the screen, the tab row
//! decides the type, `All (36)` gives the count, and the large name under the
//! rarity band is the selected item. A frame without that band has no detail
//! panel, so it is not read as a menu. Edit Style is read as `NAME ( VALUE )`
//! pairs, and a Battle Pass reward panel from its `CLAIM`/`CLAIMED` button.
//! Nothing is invented when a piece is missing.

use crate::screen::{self, CosmeticPick, Line};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StyleOption {
    pub name: String,
    pub value: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Menu {
    /// `locker`, `edit_style` or `reward`.
    pub kind: String,
    /// The active tab, as a locker kind key (`outfit`, `back_bling`, …).
    pub tab: String,
    /// `All (36)` on a locker screen.
    pub total: Option<u32>,
    /// The item the game is showing in its detail panel.
    pub selected: Option<CosmeticPick>,
    /// Edit Style options with their current value.
    pub styles: Vec<StyleOption>,
    /// The style's parent name, from `STYLE ( … )`.
    pub edit_of: String,
    pub set: String,
    pub description: String,
    /// A reward panel's button: `Some(true)` when it says `CLAIMED`.
    pub claimed: Option<bool>,
    /// The `LVL 14` badge on a reward panel.
    pub level: Option<u32>,
}

pub fn read(lines: &[Line]) -> Option<Menu> {
    let upper: Vec<String> = lines.iter().map(|l| l.text.to_uppercase()).collect();
    let joined = upper.join(" ");
    if joined.contains("EDIT STYLE") {
        return edit_style(lines);
    }
    // A reward panel is checked before the locker: its type band (`BACK BLING`,
    // `PICKAXE`) looks exactly like a locker tab row.
    if let Some(reward) = reward(lines) {
        return Some(reward);
    }
    let locker_like = lines.iter().any(|l| {
        let up = l.text.to_uppercase();
        up == "CHARACTER" || up == "LOCKER" || up.contains("BACK BLING") || up.contains("PICKAXE")
    });
    if locker_like {
        locker(lines)
    } else {
        None
    }
}

fn locker(lines: &[Line]) -> Option<Menu> {
    let mut ordered: Vec<&Line> = lines.iter().collect();
    ordered.sort_by_key(|l| l.y);
    let max_y = ordered.iter().map(|l| l.y + l.h).max().unwrap_or(1).max(1) as f64;

    let tab_line = ordered
        .iter()
        .find(|l| (l.y as f64) <= max_y * 0.30 && screen::type_of(&l.text).is_some());
    let tab = tab_line
        .and_then(|l| screen::type_of(&l.text))
        .unwrap_or("");

    let total = ordered.iter().find_map(|l| parse_total(&l.text));

    // The detail panel is the only place worth joining fragments: a stylised
    // name is often two boxes on the same baseline (`KAWAII TE` + `M LEA`). The
    // tab row is deliberately not merged — its gaps are real columns.
    let detail: Vec<Line> = ordered
        .iter()
        .filter(|l| (l.y as f64) > max_y * 0.40)
        .map(|l| (*l).clone())
        .collect();
    let detail = merge_runs(&detail);

    // The selected name is the largest text in the detail panel, which sits in
    // the lower half. Headers, tabs, rarities and the count are excluded.
    let name_line = detail
        .iter()
        .filter(|l| (l.y as f64) > max_y * 0.40)
        .filter(|l| screen::alphabetic(&l.text) >= 2)
        .filter(|l| {
            screen::type_of(&l.text).is_none()
                && !screen::is_rarity(&l.text)
                && !screen::ui_word(&l.text)
                && !l.text.contains('(')
        })
        .filter(|l| l.h >= 20)
        .max_by_key(|l| l.h)?;

    // A detail panel always prints its type and series band directly above the
    // name. Without one there is no panel on screen — the lobby's own nav has a
    // LOCKER tab but no item — so nothing is invented from whatever large text
    // the frame happens to hold.
    let band = ordered
        .iter()
        .copied()
        .filter(|l| l.y + l.h <= name_line.y + 4 && name_line.y - (l.y + l.h) < 170)
        .filter(|l| type_in(&l.text).is_some() || !rarity_in(&l.text).is_empty())
        .last()?;

    let series = rarity_in(&band.text);

    // The band names the item's own type, which beats the tab row: a pickaxe in
    // the detail panel is read as a pickaxe even when OUTFIT is the first tab.
    let kind = type_in(&band.text)
        .or_else(|| (!tab.is_empty()).then_some(tab))
        .or_else(|| {
            ordered
                .iter()
                .filter(|o| (o.y - name_line.y).abs() < 170)
                .find_map(|o| type_in(&o.text))
        })
        .unwrap_or("other");

    let set = ordered
        .iter()
        .find(|l| {
            let up = l.text.to_uppercase();
            up.contains("PART OF THE") && up.contains("SET")
        })
        .map(|l| screen::tidy_public(&l.text, 80))
        .unwrap_or_default();

    // Descriptions are prose under the name, measured from the name's box (its
    // bottom, not its top — a tall stylised name pushes the text down). A button
    // label like `VIEW LOADOUTS` is shouting, so a paragraph needs a lowercase
    // letter to qualify.
    let description = ordered
        .iter()
        .filter(|l| l.y > name_line.y && l.y - (name_line.y + name_line.h) < 130)
        .filter(|l| {
            let up = l.text.to_uppercase();
            !up.contains("PART OF THE") && !up.contains("INTRODUCED IN")
        })
        .filter(|l| screen::alphabetic(&l.text) >= 10)
        .filter(|l| l.text.chars().any(char::is_lowercase))
        .max_by_key(|l| screen::alphabetic(&l.text))
        .map(|l| screen::tidy_public(&l.text, 100))
        .unwrap_or_default();

    Some(Menu {
        kind: "locker".into(),
        tab: kind.to_string(),
        total,
        selected: Some(CosmeticPick {
            name: title_case(&name_line.text),
            kind: kind.to_string(),
            rarity: series,
            confidence: 75,
        }),
        styles: Vec::new(),
        edit_of: String::new(),
        set,
        description,
        claimed: None,
        level: None,
    })
}

fn edit_style(lines: &[Line]) -> Option<Menu> {
    let parent = lines
        .iter()
        .find(|l| {
            let up = l.text.to_uppercase();
            up.starts_with("STYLE") && paren(&l.text).is_some()
        })
        .and_then(|l| paren(&l.text))
        .unwrap_or_default();
    if parent.is_empty() {
        return None;
    }
    let kind = lines
        .iter()
        .find_map(|l| screen::type_of(&l.text))
        .unwrap_or("outfit");
    let styles = lines
        .iter()
        .filter(|l| !l.text.to_uppercase().starts_with("STYLE "))
        .filter_map(|l| {
            if l.text.to_uppercase().contains("EDIT STYLE") {
                return None;
            }
            let (name, value) = split_paren(&l.text)?;
            if name.chars().filter(|c| c.is_alphabetic()).count() < 2 || value.is_empty() {
                return None;
            }
            Some(StyleOption {
                name: title_case(&name),
                value: title_case(&value),
            })
        })
        .collect::<Vec<_>>();
    Some(Menu {
        kind: "edit_style".into(),
        tab: kind.to_string(),
        total: None,
        selected: Some(CosmeticPick {
            name: title_case(&parent),
            kind: kind.to_string(),
            rarity: String::new(),
            confidence: 70,
        }),
        styles,
        edit_of: title_case(&parent),
        set: String::new(),
        description: String::new(),
        claimed: None,
        level: None,
    })
}

/// A Battle Pass reward panel. The button is the anchor: these screens always
/// print `CLAIM` or `CLAIMED`, while the reward grid's `CLAIM ALL` does not
/// match. The rest follows the locker — a type band above the name, a level
/// badge, and the item's description below it.
fn reward(lines: &[Line]) -> Option<Menu> {
    let claimed = lines.iter().find_map(|l| {
        let word = l.text.trim().trim_matches(|c: char| !c.is_alphanumeric());
        if word.eq_ignore_ascii_case("claimed") {
            Some(true)
        } else if word.eq_ignore_ascii_case("claim") {
            Some(false)
        } else {
            None
        }
    })?;

    let mut ordered: Vec<&Line> = lines.iter().collect();
    ordered.sort_by_key(|l| (l.y, l.x));
    let max_y = ordered.iter().map(|l| l.y + l.h).max().unwrap_or(1).max(1) as f64;

    let band = ordered.iter().copied().find(|l| type_in(&l.text).is_some());
    let kind = band.and_then(|l| type_in(&l.text)).unwrap_or("other");
    let rarity = band.map(|l| rarity_in(&l.text)).unwrap_or_default();
    let level = ordered.iter().copied().find_map(|l| level_of(&l.text));

    // The name and description sit together, and a stylised name can arrive as
    // two boxes on one baseline — the same join the locker panel needs.
    let lower: Vec<Line> = ordered
        .iter()
        .copied()
        .filter(|l| (l.y as f64) > max_y * 0.40)
        .cloned()
        .collect();
    let lower = merge_runs(&lower);

    let name_line = lower
        .iter()
        .filter(|l| screen::alphabetic(&l.text) >= 2)
        .filter(|l| l.h >= 18)
        .filter(|l| screen::type_of(&l.text).is_none() && type_in(&l.text).is_none())
        .filter(|l| !screen::is_rarity(&l.text) && !screen::ui_word(&l.text))
        .filter(|l| level_of(&l.text).is_none())
        .filter(|l| !l.text.contains('(') && !l.text.trim().ends_with('.'))
        .filter(|l| {
            let up = l.text.to_uppercase();
            !up.contains("BATTLE PASS") && !up.contains("CLAIM")
        })
        .max_by_key(|l| l.h)?;

    let set = ordered
        .iter()
        .find(|l| {
            let up = l.text.to_uppercase();
            up.contains("PART OF THE") && up.contains("SET")
        })
        .map(|l| screen::tidy_public(&l.text, 80))
        .unwrap_or_default();

    let description = lower
        .iter()
        .filter(|l| l.y > name_line.y && l.y - name_line.y < 90)
        .filter(|l| screen::alphabetic(&l.text) >= 8)
        .filter(|l| {
            let up = l.text.to_uppercase();
            !up.contains("PART OF THE") && !up.contains("INTRODUCED IN")
        })
        .filter(|l| !l.text.contains('(') && !l.text.contains(')'))
        .max_by_key(|l| screen::alphabetic(&l.text))
        .map(|l| screen::tidy_public(&l.text, 100))
        .unwrap_or_default();

    Some(Menu {
        kind: "reward".into(),
        tab: kind.to_string(),
        total: None,
        selected: Some(CosmeticPick {
            name: title_case(&name_line.text),
            kind: kind.to_string(),
            rarity,
            confidence: 80,
        }),
        styles: Vec::new(),
        edit_of: String::new(),
        set,
        description,
        claimed: Some(claimed),
        level,
    })
}

/// `LVL 14`, `LEVEL 7`, `TIER 12` — the badge that rides with every reward.
/// A word with no number on the same line is not a level.
fn level_of(text: &str) -> Option<u32> {
    let up = text.to_uppercase();
    for key in ["LVL", "LEVEL", "TIER"] {
        let Some(pos) = up.find(key) else { continue };
        let rest = &up[pos + key.len()..];
        if rest.chars().take_while(|c| !c.is_ascii_digit()).count() > 3 {
            continue;
        }
        let digits: String = rest
            .chars()
            .skip_while(|c| !c.is_ascii_digit())
            .take_while(|c| c.is_ascii_digit())
            .take(5)
            .collect();
        if let Ok(v) = digits.parse::<u32>() {
            if (1..=crate::passes::MAX_LEVEL).contains(&v) {
                return Some(v);
            }
        }
    }
    None
}

/// Join boxes that sit on the same baseline with no real gap, so a name the
/// OCR split in two is one line again.
fn merge_runs(lines: &[Line]) -> Vec<Line> {
    let mut sorted: Vec<Line> = lines.to_vec();
    sorted.sort_by_key(|l| (l.y, l.x));
    let mut out: Vec<Line> = Vec::new();
    for line in sorted {
        if let Some(last) = out.last_mut() {
            let same_row = (last.y - line.y).abs() <= 8;
            let gap = line.x - (last.x + last.w);
            if same_row && (-12..=70).contains(&gap) {
                last.text = format!("{} {}", last.text.trim(), line.text.trim());
                last.w = (line.x + line.w - last.x).max(last.w);
                last.h = last.h.max(line.h);
                continue;
            }
        }
        out.push(line);
    }
    out
}

fn parse_total(text: &str) -> Option<u32> {
    let up = text.to_uppercase();
    let at = up.find("ALL (")?;
    let rest = &up[at + 5..];
    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    digits.parse().ok()
}

/// The rarity/series inside a mixed line such as `ICON SERIES  OUTFIT - FORTNITE
/// STYLE`, without inventing one when the line has none.
fn rarity_in(text: &str) -> String {
    let up = text.to_uppercase();
    const SERIES: &[&str] = &[
        "ICON SERIES",
        "MARVEL SERIES",
        "DC SERIES",
        "STAR WARS SERIES",
        "GAMING LEGENDS SERIES",
        "FROZEN SERIES",
        "LAVA SERIES",
        "DARK SERIES",
        "SLURP SERIES",
        "SHADOW SERIES",
    ];
    for s in SERIES {
        if up.contains(s) {
            return title_case(s);
        }
    }
    for word in [
        "LEGENDARY",
        "EPIC",
        "RARE",
        "UNCOMMON",
        "COMMON",
        "MYTHIC",
        "EXOTIC",
    ] {
        if screen::is_rarity(word) && up.split(|c: char| !c.is_alphanumeric()).any(|w| w == word) {
            return title_case(word);
        }
    }
    String::new()
}

fn type_in(text: &str) -> Option<&'static str> {
    for word in ["BACK BLING", "PICKAXE", "GLIDER", "OUTFIT", "EMOTE", "WRAP"] {
        if text.to_uppercase().contains(word) {
            return screen::type_of(word);
        }
    }
    None
}

fn paren(text: &str) -> Option<String> {
    let open = text.find('(')?;
    let close = text[open..].find(')')? + open;
    let inner = text[open + 1..close].trim();
    (!inner.is_empty()).then(|| inner.to_string())
}

fn split_paren(text: &str) -> Option<(String, String)> {
    let open = text.find('(')?;
    let close = text[open..].find(')')? + open;
    let name = text[..open].trim().to_string();
    let value = text[open + 1..close].trim().to_string();
    (!name.is_empty() && !value.is_empty()).then_some((name, value))
}

fn title_case(text: &str) -> String {
    screen::tidy_public(text, 90)
        .split_whitespace()
        .map(|word| {
            let mut chars = word.chars();
            match chars.next() {
                Some(first) => {
                    first.to_uppercase().collect::<String>() + &chars.as_str().to_lowercase()
                }
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(text: &str, x: i32, y: i32, w: i32, h: i32) -> Line {
        Line {
            text: text.to_string(),
            x,
            y,
            w,
            h,
        }
    }

    #[test]
    fn reads_the_locker_detail_panel() {
        let lines = vec![
            line("CHARACTER", 800, 40, 220, 34),
            line("OUTFIT", 900, 105, 90, 24),
            line("BACK BLING", 1010, 105, 120, 24),
            line("PICKAXE", 1150, 105, 90, 24),
            line("All (36)", 810, 225, 100, 20),
            line("ICON SERIES  OUTFIT - FORTNITE STYLE", 80, 676, 460, 18),
            line("KASANE TETO", 80, 716, 340, 40),
            line("Your favorite chimera on the mic!", 80, 760, 330, 16),
            line("Part of the Teto's Here! set.", 80, 782, 260, 16),
            line(
                "Introduced in Chapter 7, Season Treasure Hunters.",
                80,
                802,
                420,
                16,
            ),
        ];
        let menu = read(&lines).expect("a locker screen");
        assert_eq!(menu.kind, "locker");
        assert_eq!(menu.tab, "outfit");
        assert_eq!(menu.total, Some(36));
        let picked = menu.selected.expect("the detail panel names one item");
        assert_eq!(picked.name, "Kasane Teto");
        assert_eq!(picked.kind, "outfit");
        assert_eq!(picked.rarity, "Icon Series");
        assert!(menu.set.contains("Teto"), "{}", menu.set);
        assert!(
            menu.description.starts_with("Your favorite"),
            "{}",
            menu.description
        );
    }

    #[test]
    fn reads_an_edit_style_screen() {
        let lines = vec![
            line("EDIT STYLE", 800, 60, 300, 40),
            line("OUTFIT", 800, 120, 110, 24),
            line("STYLE ( CAMO COMMODORE JONES )", 800, 200, 360, 22),
            line("SUNGLASSES ( ON )", 800, 300, 240, 22),
            line("SHADING ( CEL )", 800, 430, 200, 22),
            line("SUPER LEVEL ( OFF )", 800, 560, 240, 22),
        ];
        let menu = read(&lines).expect("an edit style screen");
        assert_eq!(menu.kind, "edit_style");
        assert_eq!(menu.tab, "outfit");
        assert_eq!(menu.edit_of, "Camo Commodore Jones");
        assert_eq!(menu.styles.len(), 3, "{:?}", menu.styles);
        assert_eq!(menu.styles[0].name, "Sunglasses");
        assert_eq!(menu.styles[0].value, "On");
        assert_eq!(menu.styles[2].name, "Super Level");
        assert_eq!(menu.styles[2].value, "Off");
        assert_eq!(
            menu.selected.expect("the style's parent").name,
            "Camo Commodore Jones"
        );
    }

    #[test]
    fn a_split_name_is_joined_before_it_is_read() {
        let lines = vec![
            line("CHARACTER", 800, 40, 220, 34),
            line("OUTFIT", 900, 105, 90, 24),
            line("All (36)", 810, 225, 100, 20),
            line("OUTFIT - FORTNITE STYLE", 80, 700, 300, 18),
            line("KAWAII TEAM", 80, 740, 210, 34),
            line("LEADER", 300, 740, 120, 34),
            line("Keep it beary cute.", 80, 790, 330, 16),
        ];
        let menu = read(&lines).expect("locker");
        assert_eq!(menu.selected.expect("selected").name, "Kawaii Team Leader");
    }

    #[test]
    fn reads_a_battle_pass_reward_panel() {
        // The exact OCR strings the live read returned from the Kawaii Team
        // Leader reward panel at 2026-12-02 20:31: the name, the type band, the
        // CLAIMED button and the LVL 14 badge. Those strings are all that was
        // recorded, so the boxes below are a stand-in layout and nothing beyond
        // the text is asserted.
        let lines = vec![
            line("LVL 14", 1780, 60, 100, 22),
            line("OUTFIT - FORTNITE STYLE", 80, 764, 357, 16),
            line("KAWAII TEAM LEADER", 80, 796, 400, 31),
            line("CLAIMED", 1560, 1010, 200, 26),
        ];
        let menu = read(&lines).expect("a reward panel");
        assert_eq!(menu.kind, "reward");
        assert_eq!(menu.tab, "outfit");
        assert_eq!(menu.claimed, Some(true));
        assert_eq!(menu.level, Some(14));
        let picked = menu.selected.expect("the panel names its reward");
        assert_eq!(picked.name, "Kawaii Team Leader");
        assert_eq!(picked.kind, "outfit");
        // That read recorded no description line, so none is invented.
        assert_eq!(menu.description, "");
    }

    #[test]
    fn reads_the_kawaii_team_leader_description_from_its_locker_panel() {
        // "Keep it beary cute." was recorded by the locker detail panel for this
        // same item at 20:29 (captures/scan-2026-12-02T20-29-05Z-00073), not by
        // the reward panel. This covers the description rule where it was
        // actually seen, including the split name it hangs under.
        let lines = vec![
            line("CHARACTER", 800, 40, 220, 34),
            line("OUTFIT", 900, 105, 90, 24),
            line("OUTFIT - FORTNITE STYLE", 80, 700, 300, 18),
            line("KAWAII TEAM", 80, 740, 210, 34),
            line("LEADER", 300, 740, 120, 34),
            line("Keep it beary cute.", 80, 790, 330, 16),
        ];
        let menu = read(&lines).expect("the locker detail panel");
        assert_eq!(menu.kind, "locker");
        assert_eq!(menu.selected.expect("selected").name, "Kawaii Team Leader");
        assert_eq!(menu.description, "Keep it beary cute.");
    }

    #[test]
    fn an_unclaimed_reward_is_not_claimed() {
        let lines = vec![
            line("LEVEL 7", 1780, 62, 110, 22),
            line("BACK BLING - FORTNITE STYLE", 80, 764, 357, 16),
            line("Beary Backpack", 80, 797, 420, 34),
            line("CLAIM", 1560, 1010, 200, 26),
        ];
        let menu = read(&lines).expect("a reward panel");
        assert_eq!(menu.claimed, Some(false));
        assert_eq!(menu.level, Some(7));
        assert_eq!(menu.tab, "back_bling");
        assert_eq!(menu.selected.expect("reward").name, "Beary Backpack");
    }

    #[test]
    fn a_claim_all_button_is_not_a_reward_panel() {
        let lines = vec![
            line("BATTLE PASS", 60, 40, 260, 34),
            line("CLAIM ALL", 1560, 1010, 200, 26),
        ];
        assert!(read(&lines).is_none());
    }

    #[test]
    fn reads_the_pickaxe_panel_the_eye_recorded() {
        // The exact boxes from captures/scan-2026-12-02T23-27-06Z-00199: the tab
        // row says OUTFIT first, the detail panel's band says PICKAXE, and the
        // set line lost the word "set" to OCR.
        let lines = vec![
            line("CHARACTER", 982, 68, 349, 34),
            line("OUTFIT •", 1059, 129, 97, 23),
            line("BACK BLING •", 1195, 129, 156, 23),
            line("GLIDER •", 1545, 129, 98, 23),
            line("PICKAXE", 1390, 135, 103, 16),
            line("cco", 1610, 181, 179, 71),
            line("Q Search", 996, 204, 140, 26),
            line("GAMING LEGENDS SERIES PICKAXE", 92, 745, 505, 16),
            line("REINHAR S ROCKET", 80, 778, 611, 41),
            line("HAMME", 80, 826, 212, 31),
            line("Strike 'em down. T eth", 80, 874, 271, 19),
            line("Part of the overwa h", 82, 904, 240, 18),
            line("Introduced in Chapter ason 2.", 82, 934, 373, 21),
            line("38 FPS 30 451", 99, 1000, 101, 12),
            line("TRY OUT", 1349, 1016, 101, 17),
            line("EDIT BACK", 1571, 1016, 237, 16),
        ];
        let menu = read(&lines).expect("a locker detail panel");
        assert_eq!(menu.kind, "locker");
        // The item's own band, not the first tab in the row.
        assert_eq!(menu.tab, "pickaxe");
        let picked = menu.selected.expect("the panel names its item");
        assert_eq!(picked.name, "Reinhar S Rocket");
        assert_eq!(picked.kind, "pickaxe");
        assert_eq!(picked.rarity, "Gaming Legends Series");
        // Read from 96 px under a 41 px-tall name: one name-height further than
        // the old fixed window reached, which is why this used to be empty.
        assert_eq!(menu.description, "Strike 'em down. T eth");
        // The set line lost "set" to OCR, so no set is claimed.
        assert_eq!(menu.set, "");
        assert_eq!(menu.total, None);
    }

    #[test]
    fn a_loadout_card_does_not_turn_a_button_into_a_description() {
        // captures/scan-2026-12-02T23-26-41Z-00191: the My Locker Loadout screen.
        // The only text under the item's name is the page's own buttons.
        let lines = vec![
            line("PASSES'", 556, 56, 99, 23),
            line("0 1,400", 1096, 58, 94, 24),
            line("Q", 99, 59, 22, 22),
            line("PLAV", 223, 62, 61, 16),
            line("SHOP", 322, 62, 65, 17),
            line("LOCKER", 426, 62, 91, 17),
            line("QUESTS", 685, 62, 92, 19),
            line("COMPETE", 815, 62, 112, 17),
            line("CAREER", 965, 62, 93, 17),
            line("My Locker Loadout", 202, 202, 283, 26),
            line("CHARACTER", 201, 252, 349, 34),
            line("BACK BLING", 892, 896, 172, 16),
            line("EXALTED MAN LE", 884, 930, 514, 33),
            line("30 FPS 30 301", 99, 1000, 101, 12),
            line("Ä CHAT", 1682, 1012, 102, 24),
            line("SAVE LOADOUT", 1133, 1016, 182, 17),
            line("VIEW LOADOUTS", 1403, 1016, 197, 17),
        ];
        let menu = read(&lines).expect("the loadout card names an item");
        assert_eq!(menu.tab, "back_bling");
        assert_eq!(menu.selected.expect("selected").name, "Exalted Man Le");
        assert_eq!(menu.description, "", "a button label is not prose");
    }

    #[test]
    fn the_lobby_nav_is_not_a_locker_panel() {
        // captures/scan-2026-12-02T23-25-43Z-00180: the lobby shows a LOCKER tab
        // and the emote/chat control hints, and nothing else large. Reading those
        // hints as an item was the bug this test pins down.
        let lines = vec![
            line("PASSES'", 604, 56, 99, 23),
            line("0 1,400", 1144, 58, 94, 24),
            line("PLAV", 271, 62, 61, 16),
            line("SHOP", 370, 62, 65, 17),
            line("LOCKER", 474, 62, 91, 17),
            line("QUESTS", 733, 62, 92, 19),
            line("COMPET", 863, 62, 98, 17),
            line("CAREER", 1013, 62, 93, 16),
            line("Rand=ocg", 963, 199, 133, 26),
            line("TWINDR L VA", 99, 249, 229, 19),
            line("MUSIC PASS", 98, 274, 176, 17),
            line("BLITZ RO ALE", 128, 674, 266, 22),
            line("2; Solo", 111, 809, 93, 20),
            line("PLAY", 214, 900, 93, 24),
            line("30 FPS 30 301", 99, 1000, 101, 12),
            line("Emote (Hold) O Back", 1548, 1011, 276, 26),
            line("Chat (Double-", 1269, 1015, 162, 21),
            line("tap)", 1432, 1015, 46, 21),
        ];
        assert!(read(&lines).is_none(), "no detail panel, no menu");
    }

    #[test]
    fn a_gameplay_frame_is_not_a_menu() {
        let lines = vec![
            line("+ 150 XP", 900, 650, 120, 20),
            line("25 88", 100, 1000, 60, 20),
        ];
        assert!(read(&lines).is_none());
    }
}
