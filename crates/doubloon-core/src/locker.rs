//! Optional locker tracking: any cosmetic the player chooses to record.
//!
//! Doubloon deliberately does **not** bundle a Fortnite catalogue and does not
//! sign in anywhere. A catalogue would be stale within a week and an Epic login
//! would turn a local counter into an account product. Instead this module
//! accepts what the player already has — a pasted list, a CSV/TSV, or JSON — and
//! turns it into stable, deduplicated rows. Names are the input; the id is
//! derived, so a re-import updates metadata instead of adding a duplicate.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

pub const MAX_NAME: usize = 120;
pub const MAX_FIELD: usize = 80;
/// A full cosmetic export is tens of thousands of rows. The cap is a typo
/// guard, not a product limit; rows past it are reported as `truncated`.
pub const MAX_ITEMS: usize = 50_000;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Cosmetic {
    /// `kind-slug(name)`. Stable across imports; never derived from display
    /// order or a timestamp.
    pub id: String,
    pub name: String,
    /// Canonical key from `kind_order`.
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub rarity: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub source: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Imported {
    pub items: Vec<Cosmetic>,
    /// Rows that had no usable name.
    pub skipped: usize,
    /// Repeated ids inside the pasted list itself; the first wins.
    pub duplicates: usize,
    /// Rows left out because the list exceeded the item cap.
    pub truncated: usize,
}

pub const KIND_ORDER: &[&str] = &[
    "outfit",
    "back_bling",
    "pickaxe",
    "glider",
    "emote",
    "wrap",
    "music",
    "spray",
    "contrail",
    "loading_screen",
    "banner",
    "instrument",
    "vehicle",
    "other",
];

pub fn kind_label(key: &str) -> &'static str {
    match key {
        "outfit" => "Outfits",
        "back_bling" => "Back blings",
        "pickaxe" => "Pickaxes",
        "glider" => "Gliders",
        "emote" => "Emotes",
        "wrap" => "Wraps",
        "music" => "Music",
        "spray" => "Sprays",
        "contrail" => "Contrails",
        "loading_screen" => "Loading screens",
        "banner" => "Banners",
        "instrument" => "Instruments",
        "vehicle" => "Vehicles",
        _ => "Other",
    }
}

fn norm(raw: &str) -> String {
    raw.to_ascii_lowercase()
        .replace(['_', '-'], " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Collapse the labels different sites use into one set of buckets. "Other" is
/// honest: an unknown label is still tracked, it just does not get a bucket of
/// its own.
pub fn kind_key(raw: &str) -> &'static str {
    match norm(raw).as_str() {
        "outfit" | "outfits" | "skin" | "skins" | "character" | "characters" => "outfit",
        "back bling" | "back blings" | "backbling" | "backblings" | "backpack" | "backpacks"
        | "back pack" => "back_bling",
        "pickaxe" | "pickaxes" | "harvesting tool" | "harvesting tools" | "tool" | "tools" => {
            "pickaxe"
        }
        "glider" | "gliders" | "umbrella" | "umbrellas" => "glider",
        "emote" | "emotes" | "dance" | "dances" => "emote",
        "wrap" | "wraps" | "weapon wrap" | "weapon wraps" => "wrap",
        "music" | "music pack" | "music packs" | "music track" | "music tracks" | "jam track"
        | "jam tracks" | "lobby music" | "track" | "tracks" => "music",
        "spray" | "sprays" => "spray",
        "contrail" | "contrails" => "contrail",
        "loading screen" | "loading screens" => "loading_screen",
        "banner" | "banners" => "banner",
        "instrument" | "instruments" | "guitar" | "keytar" | "drums" | "bass" => "instrument",
        "vehicle" | "vehicles" | "car" | "cars" | "suv" | "suvs" | "sedan" | "sedans" => "vehicle",
        _ => "other",
    }
}

fn clean(s: &str, max: usize) -> String {
    s.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(max)
        .collect::<String>()
        .trim()
        .to_string()
}

/// ASCII slug, with an FNV fallback so a non-Latin name still gets a stable id.
pub fn slug(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut gap = false;
    for c in text.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
            gap = false;
        } else if !out.is_empty() && !gap {
            out.push('-');
            gap = true;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    out.truncate(80);
    while out.ends_with('-') {
        out.pop();
    }
    if out.is_empty() {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        for b in text.as_bytes() {
            h ^= *b as u64;
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        }
        out = format!("x{h:08x}");
    }
    out
}

/// Build a row from the fields an import can supply.
pub fn item(name: &str, kind: &str, rarity: &str, source: &str) -> Option<Cosmetic> {
    let name = clean(name, MAX_NAME);
    if name.is_empty() {
        return None;
    }
    let kind = kind_key(kind);
    Some(Cosmetic {
        id: format!("{kind}-{}", slug(&name)),
        name,
        kind: kind.to_string(),
        rarity: clean(rarity, MAX_FIELD),
        source: clean(source, MAX_FIELD),
    })
}

/// Parse a pasted list or a file. Formats, in order of detection:
/// JSON array / `{ "items": [...] }`, then delimited text with a header row,
/// then one cosmetic per line with optional tab/pipe-separated columns.
pub fn parse(text: &str) -> Result<Imported, String> {
    parse_capped(text, MAX_ITEMS)
}

fn parse_capped(text: &str, cap: usize) -> Result<Imported, String> {
    let text = text.trim_start_matches('\u{feff}').trim();
    if text.is_empty() {
        return Err("paste a list or choose a file first".to_string());
    }
    let mut rows = if text.starts_with('[') || text.starts_with('{') {
        parse_json(text)?
    } else {
        parse_table(text)
    };
    let truncated = rows.len().saturating_sub(cap);
    if truncated > 0 {
        rows.truncate(cap);
    }

    let mut out = Imported::default();
    out.truncated = truncated;
    let mut seen = HashSet::new();
    for (name, kind, rarity, source) in rows {
        match item(&name, &kind, &rarity, &source) {
            None => out.skipped += 1,
            Some(c) => {
                if seen.insert(c.id.clone()) {
                    out.items.push(c);
                } else {
                    out.duplicates += 1;
                }
            }
        }
    }
    if out.items.is_empty() {
        return Err(
            "no cosmetic names found — use one name per line, or a CSV with a name column"
                .to_string(),
        );
    }
    Ok(out)
}

type Row = (String, String, String, String);

fn parse_json(text: &str) -> Result<Vec<Row>, String> {
    let value: serde_json::Value =
        serde_json::from_str(text).map_err(|e| format!("not valid JSON: {e}"))?;
    let array = value
        .as_array()
        .or_else(|| value.get("items").and_then(|v| v.as_array()))
        .ok_or_else(|| {
            "JSON must be an array of cosmetics, or an object with an items array".to_string()
        })?;

    let mut out = Vec::new();
    for entry in array {
        match entry {
            serde_json::Value::String(name) => {
                out.push((name.clone(), String::new(), String::new(), String::new()))
            }
            serde_json::Value::Object(obj) => {
                // A full catalogue export can carry owned:false rows; those are
                // not part of this locker.
                let owned = ["owned", "isOwned", "is_owned"]
                    .iter()
                    .find_map(|k| obj.get(*k))
                    .and_then(|v| v.as_bool());
                if owned == Some(false) {
                    continue;
                }
                let get = |keys: &[&str]| {
                    keys.iter()
                        .find_map(|k| obj.get(*k).and_then(|v| v.as_str()))
                        .unwrap_or("")
                        .to_string()
                };
                let name = get(&[
                    "name",
                    "displayName",
                    "itemName",
                    "cosmeticName",
                    "display_name",
                    "item_name",
                    "item",
                    "title",
                    "cosmetic",
                    "skin",
                ]);
                if name.trim().is_empty() {
                    continue;
                }
                out.push((
                    name,
                    get(&[
                        "type",
                        "itemType",
                        "item_type",
                        "kind",
                        "category",
                        "slot",
                        "class",
                    ]),
                    get(&["rarity", "tier", "quality"]),
                    get(&["source", "series", "season", "origin", "notes", "note"]),
                ));
            }
            _ => {}
        }
    }
    Ok(out)
}

fn cell<'a>(row: &'a [String], i: Option<usize>) -> &'a str {
    i.and_then(|i| row.get(i)).map(|s| s.as_str()).unwrap_or("")
}

fn parse_table(text: &str) -> Vec<Row> {
    let rows = parse_rows(text);
    if let Some(header) = rows.first() {
        let find = |aliases: &[&str]| {
            header
                .iter()
                .position(|h| aliases.contains(&norm(h).as_str()))
        };
        if let Some(name_i) = find(&[
            "name",
            "cosmetic name",
            "item name",
            "display name",
            "item",
            "items",
            "cosmetic",
            "skin",
            "title",
        ]) {
            let kind_i = find(&["type", "item type", "kind", "category", "class", "slot"]);
            let rarity_i = find(&["rarity", "tier", "quality"]);
            let source_i = find(&["source", "series", "season", "origin", "notes", "note"]);
            let owned_i = find(&["owned", "is owned", "isowned", "have", "collected"]);
            return rows[1..]
                .iter()
                .filter(|r| {
                    let owned = norm(cell(r, owned_i));
                    !matches!(
                        owned.as_str(),
                        "false" | "no" | "0" | "missing" | "unowned" | "wishlist"
                    )
                })
                .filter_map(|r| {
                    let name = cell(r, Some(name_i));
                    if name.trim().is_empty() {
                        return None;
                    }
                    Some((
                        name.to_string(),
                        cell(r, kind_i).to_string(),
                        cell(r, rarity_i).to_string(),
                        cell(r, source_i).to_string(),
                    ))
                })
                .collect();
        }
    }

    // No header: one per line. Tabs and pipes are safe separators; commas are
    // not, because cosmetic names contain them.
    text.lines()
        .filter_map(|line| {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                return None;
            }
            let mut parts = line.split(['\t', '|']);
            let name = parts.next().unwrap_or("").trim();
            if name.is_empty() {
                return None;
            }
            Some((
                name.to_string(),
                parts.next().unwrap_or("").trim().to_string(),
                parts.next().unwrap_or("").trim().to_string(),
                parts.next().unwrap_or("").trim().to_string(),
            ))
        })
        .collect()
}

/// A small RFC 4180-style reader: quotes, doubled quotes and newlines inside
/// quoted fields. The delimiter is inferred from the first line.
fn parse_rows(text: &str) -> Vec<Vec<String>> {
    let first = text.lines().next().unwrap_or("");
    let delim = if first.contains('\t') {
        '\t'
    } else if first.contains('|') {
        '|'
    } else {
        ','
    };
    let mut rows = Vec::new();
    let mut row: Vec<String> = Vec::new();
    let mut field = String::new();
    let mut quoted = false;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if quoted {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    field.push('"');
                } else {
                    quoted = false;
                }
            } else {
                field.push(c);
            }
        } else if c == '"' && field.trim().is_empty() {
            quoted = true;
        } else if c == delim {
            row.push(field.trim().to_string());
            field.clear();
        } else if c == '\n' {
            row.push(field.trim().to_string());
            field.clear();
            if row.iter().any(|f| !f.is_empty()) {
                rows.push(std::mem::take(&mut row));
            } else {
                row.clear();
            }
        } else if c != '\r' {
            field.push(c);
        }
    }
    if !field.trim().is_empty() || !row.is_empty() {
        row.push(field.trim().to_string());
        if row.iter().any(|f| !f.is_empty()) {
            rows.push(row);
        }
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_names_are_one_per_line() {
        let parsed = parse(
            "Renegade Raider\n\nMidas\tOutfit\tLegendary\nLynx | Outfit | Legendary | Item Shop",
        )
        .unwrap();
        assert_eq!(parsed.items.len(), 3);
        assert_eq!(parsed.items[0].name, "Renegade Raider");
        assert_eq!(parsed.items[0].kind, "other");
        assert_eq!(parsed.items[1].kind, "outfit");
        assert_eq!(parsed.items[1].rarity, "Legendary");
        assert_eq!(parsed.items[2].source, "Item Shop");
    }

    #[test]
    fn csv_headers_aliases_and_quoted_commas() {
        let text = "Name,Type,Rarity,Season\n\
                    \"Rick, Morty & Summer\",Outfit,Legendary,Chapter 5\n\
                    Midas,Pickaxe,Rare,Chapter 2\n";
        let parsed = parse(text).unwrap();
        assert_eq!(parsed.items.len(), 2);
        assert_eq!(parsed.items[0].name, "Rick, Morty & Summer");
        assert_eq!(parsed.items[0].kind, "outfit");
        assert_eq!(parsed.items[1].kind, "pickaxe");
        assert!(parsed.items[0].id.starts_with("outfit-"));
    }

    #[test]
    fn other_exports_name_their_name_column() {
        let text = "Cosmetic Name,Item Type,Rarity\nMidas,Outfit,Legendary\n";
        let parsed = parse(text).unwrap();
        assert_eq!(parsed.items.len(), 1);
        assert_eq!(parsed.items[0].name, "Midas");
        assert_eq!(parsed.items[0].kind, "outfit");
    }

    #[test]
    fn camel_case_json_fields_are_understood() {
        let text = r#"[{"displayName":"Midas","itemType":"outfit","isOwned":false},{"displayName":"Lynx"}]"#;
        let parsed = parse(text).unwrap();
        assert_eq!(parsed.items.len(), 1);
        assert_eq!(parsed.items[0].name, "Lynx");
    }

    #[test]
    fn rows_past_the_cap_are_reported_not_hidden() {
        let parsed = parse_capped("A\nB\nC\n", 2).unwrap();
        assert_eq!(parsed.items.len(), 2);
        assert_eq!(parsed.truncated, 1);
        assert_eq!(parsed.skipped, 0);
    }

    #[test]
    fn unowned_catalogue_rows_are_skipped() {
        let text = "name,type,owned\nOwned Skin,outfit,true\nMissing Skin,outfit,false\n";
        let parsed = parse(text).unwrap();
        assert_eq!(parsed.items.len(), 1);
        assert_eq!(parsed.items[0].name, "Owned Skin");
    }

    #[test]
    fn json_accepts_strings_objects_and_items_wrapper() {
        let text =
            r#"{"items":["Plain Name",{"name":"Midas","type":"skin","rarity":"Legendary"}]}"#;
        let parsed = parse(text).unwrap();
        assert_eq!(parsed.items.len(), 2);
        assert_eq!(parsed.items[0].id, "other-plain-name");
        assert_eq!(parsed.items[1].kind, "outfit");
    }

    #[test]
    fn json_unowned_is_ignored() {
        let text = r#"[{"name":"Nope","owned":false},{"name":"Yep","owned":true}]"#;
        let parsed = parse(text).unwrap();
        assert_eq!(parsed.items.len(), 1);
        assert_eq!(parsed.items[0].name, "Yep");
    }

    #[test]
    fn duplicate_names_in_one_import_collapse() {
        let parsed = parse("Midas\toutfit\nMidas\tSkin\n").unwrap();
        assert_eq!(parsed.items.len(), 1);
        assert_eq!(parsed.duplicates, 1);
    }

    #[test]
    fn ids_are_stable_and_kind_scoped() {
        let a = item("Midas", "Skin", "", "").unwrap();
        let b = item("Midas", "Outfit", "", "").unwrap();
        assert_eq!(a.id, b.id);
        assert_eq!(a.id, "outfit-midas");
        let c = item("Midas", "Pickaxe", "", "").unwrap();
        assert_ne!(a.id, c.id);
        // Non-Latin names still get a deterministic, non-empty id.
        let jp = item("ミダス", "", "", "").unwrap().id;
        assert!(jp.starts_with("other-x"), "{jp}");
        assert_eq!(jp, item("ミダス", "", "", "").unwrap().id);
    }

    #[test]
    fn non_latin_names_survive_the_parser() {
        let parsed = parse("ミダス\nダンス\toutfit\n").unwrap();
        assert_eq!(parsed.items[0].name, "ミダス");
        assert_eq!(parsed.items[1].name, "ダンス");
    }

    #[test]
    fn empty_text_is_an_error_not_an_empty_locker() {
        assert!(parse("  \n\n ").is_err());
        assert!(parse("name,type\n,outfit\n").is_err());
    }

    #[test]
    fn kind_labels_cover_the_known_keys() {
        for key in KIND_ORDER {
            assert!(!kind_label(key).is_empty());
        }
        assert_eq!(kind_key("Back Bling"), "back_bling");
        assert_eq!(kind_key("Jam Track"), "music");
        assert_eq!(kind_key("Something New"), "other");
    }
}
