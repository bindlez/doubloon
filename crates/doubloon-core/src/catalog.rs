//! The season's treasure pool, as data.
//!
//! The arithmetic in the design document only closes if the pool is modelled the
//! way Epic describes it: **one item per category per week**, five gizmos always
//! present, and every rate absolute. Five gizmos at 1:635 aggregate to exactly
//! Epic's published 1:127, and the normal-week sum lands on 1:62.5 — which is
//! the check that this table is right rather than merely plausible.

use serde::{Deserialize, Serialize};

/// The five cosmetic categories, plus the two things that are not sets.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Hash, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum Category {
    Outfit,
    Vehicle,
    Pickaxe,
    JamTrack,
    LoadingScreen,
    Gizmo,
    Token,
}

/// How realistic a target is, which is not the same as how desirable it is.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "snake_case")]
pub enum Reach {
    /// Closes in a realistic push.
    Reachable,
    /// Needs a Treasure Hours vehicle multiplier to be sane.
    TreasureHoursOnly,
    /// Not achievable at any multiplier this season offered.
    Lottery,
    /// Always in the pool, repeatable.
    Always,
}

impl Reach {
    pub fn label(self) -> &'static str {
        match self {
            Reach::Reachable => "Reachable",
            Reach::TreasureHoursOnly => "Treasure Hours only",
            Reach::Lottery => "Lottery",
            Reach::Always => "Always",
        }
    }
}

impl Category {
    /// Per-chest probability for one specific item in this category.
    ///
    /// Gizmos are the one aggregate: five of them at 1:635 each reproduce Epic's
    /// 1:127 "any gizmo", and there is no published split within the category,
    /// so a per-gizmo figure is a modelling assumption rather than a fact.
    pub fn rate(self) -> f64 {
        match self {
            Category::Outfit => 1.0 / 1_562_500.0,
            Category::Vehicle => 1.0 / 7_813.0,
            Category::Pickaxe => 1.0 / 568.0,
            Category::JamTrack => 1.0 / 391.0,
            Category::LoadingScreen => 1.0 / 272.0,
            Category::Gizmo => 1.0 / 635.0,
            Category::Token => 1.0 / 137_500.0,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Category::Outfit => "Gold outfit",
            Category::Vehicle => "Vehicle & decal",
            Category::Pickaxe => "Pickaxe / back bling",
            Category::JamTrack => "Jam track",
            Category::LoadingScreen => "Loading screen",
            Category::Gizmo => "Gizmo",
            Category::Token => "Pirate Shop Access",
        }
    }

    /// Stable key used in the multiplier schedule and the JSON API.
    pub fn key(self) -> &'static str {
        match self {
            Category::Outfit => "outfit",
            Category::Vehicle => "vehicle",
            Category::Pickaxe => "pickaxe",
            Category::JamTrack => "jam_track",
            Category::LoadingScreen => "loading_screen",
            Category::Gizmo => "gizmo",
            Category::Token => "token",
        }
    }

    pub fn reach(self) -> Reach {
        match self {
            Category::Outfit => Reach::Lottery,
            Category::Vehicle => Reach::TreasureHoursOnly,
            Category::Pickaxe | Category::JamTrack | Category::LoadingScreen => Reach::Reachable,
            Category::Gizmo => Reach::Always,
            Category::Token => Reach::Lottery,
        }
    }

    /// The five cosmetic categories that make up the 25-item set.
    pub const SET: [Category; 5] = [
        Category::LoadingScreen,
        Category::JamTrack,
        Category::Pickaxe,
        Category::Vehicle,
        Category::Outfit,
    ];
}

#[derive(Serialize, Clone, Copy, Debug)]
pub struct Item {
    /// Stable id. Never key on the display name: names get reworded and OCR
    /// mangles them, and a find must survive both.
    pub id: &'static str,
    pub name: &'static str,
    pub category: Category,
    /// 1..=5 for the weekly sets, `None` for anything always in the pool.
    pub week: Option<u8>,
    pub note: &'static str,
}

pub const TOKEN_ID: &str = "token-pirate-shop-access";
pub const TOKEN_NAME: &str = "Pirate Shop Access";

/// 25 cosmetics plus 5 gizmos. The token is deliberately not in this list: it is
/// Lane B, and mixing the two lanes is the UI mistake the design is built to
/// avoid.
pub static CATALOG: &[Item] = &[
    // ---- Week 1
    Item { id: "outfit-rugahand", name: "Solid Gold A$AP Rocky", category: Category::Outfit, week: Some(1), note: "Community name: Rugahand." },
    Item { id: "vehicle-gwagon", name: "Mercedes-AMG G 63 G-Wagon", category: Category::Vehicle, week: Some(1), note: "Golden Llama Crew decal. Repeats in Week 5 as a different decal." },
    Item { id: "pick-gauntlets", name: "Solid Gold Gauntlets", category: Category::Pickaxe, week: Some(1), note: "" },
    Item { id: "jam-notrespassing", name: "NO TRESPASSING", category: Category::JamTrack, week: Some(1), note: "" },
    Item { id: "load-plunder", name: "Plunder in Paradise", category: Category::LoadingScreen, week: Some(1), note: "" },
    // ---- Week 2
    Item { id: "outfit-uzi", name: "Solid Gold Lil Uzi Vert", category: Category::Outfit, week: Some(2), note: "" },
    Item { id: "vehicle-ct5v", name: "Cadillac CT5-V Blackwing", category: Category::Vehicle, week: Some(2), note: "" },
    Item { id: "pick-diamond-gold", name: "Diamond and Gold", category: Category::Pickaxe, week: Some(2), note: "Lil' Uzi Crew back bling." },
    Item { id: "jam-london", name: "London", category: Category::JamTrack, week: Some(2), note: "" },
    Item { id: "load-kawaii", name: "So Kawaii", category: Category::LoadingScreen, week: Some(2), note: "" },
    // ---- Week 3
    Item { id: "outfit-miku", name: "Solid Gold Miku", category: Category::Outfit, week: Some(3), note: "" },
    Item { id: "vehicle-zr1", name: "Chevrolet Corvette ZR1", category: Category::Vehicle, week: Some(3), note: "" },
    Item { id: "pick-takarabako", name: "Miku's Takarabako", category: Category::Pickaxe, week: Some(3), note: "" },
    Item { id: "jam-pppp", name: "PPPP", category: Category::JamTrack, week: Some(3), note: "" },
    Item { id: "load-fortune", name: "May Fortune Find You", category: Category::LoadingScreen, week: Some(3), note: "" },
    // ---- Week 4
    Item { id: "outfit-teto", name: "Solid Gold Kasane Teto", category: Category::Outfit, week: Some(4), note: "" },
    Item { id: "vehicle-urus", name: "Lamborghini Urus SE", category: Category::Vehicle, week: Some(4), note: "" },
    Item { id: "pick-hightide", name: "Solid Gold High Tide and Wavecutter", category: Category::Pickaxe, week: Some(4), note: "" },
    Item { id: "jam-wellerman", name: "Wellerman", category: Category::JamTrack, week: Some(4), note: "" },
    Item { id: "load-oscar", name: "Oscar's Wraps", category: Category::LoadingScreen, week: Some(4), note: "" },
    // ---- Week 5
    Item { id: "outfit-captainx", name: "Solid Gold Captain X", category: Category::Outfit, week: Some(5), note: "" },
    Item { id: "vehicle-gwagon-sleek", name: "G-Wagon + Golden Llama Crew (Sleek)", category: Category::Vehicle, week: Some(5), note: "The same G-Wagon body as Week 1; only the decal is new, so this is the one place a duplicate is possible." },
    Item { id: "pick-roastedmeat", name: "Roasted Meat", category: Category::Pickaxe, week: Some(5), note: "" },
    Item { id: "jam-ifollowrivers", name: "I Follow Rivers", category: Category::JamTrack, week: Some(5), note: "" },
    Item { id: "load-strawhats", name: "Jones and the Straw Hats", category: Category::LoadingScreen, week: Some(5), note: "" },
    // ---- Always in the pool
    Item { id: "gizmo-firework", name: "Golden Firework", category: Category::Gizmo, week: None, note: "Common within the gizmo category." },
    Item { id: "gizmo-extractor", name: "Portable Extractor", category: Category::Gizmo, week: None, note: "Common within the gizmo category." },
    Item { id: "gizmo-accelerator", name: "Extraction Accelerator", category: Category::Gizmo, week: None, note: "Common within the gizmo category." },
    Item { id: "gizmo-spritelocator", name: "Sprite Locator", category: Category::Gizmo, week: None, note: "Rare within the gizmo category." },
    Item { id: "gizmo-locator", name: "Lucky Locator", category: Category::Gizmo, week: None, note: "Legendary within the gizmo category." },
];

pub fn item(id: &str) -> Option<&'static Item> {
    CATALOG.iter().find(|i| i.id == id)
}

/// A reference to a catalogue entry. Aliased so the function signature below
/// does not shadow the struct `Item` with the iterator's associated type.
pub type ItemRef = &'static Item;

pub fn in_category(category: Category) -> impl Iterator<Item = ItemRef> {
    CATALOG.iter().filter(move |i| i.category == category)
}

/// Five gizmos are always in the pool; every cosmetic category contributes one
/// item per active week.
pub fn gizmo_copies() -> f64 {
    5.0
}

/// Per-chest chance of *any* treasure in a normal week: one item per cosmetic
/// category, plus the five gizmos. Epic publishes this as 1 in 62.
pub fn any_treasure_normal() -> f64 {
    let cosmetics: f64 = Category::SET.iter().map(|c| c.rate()).sum();
    cosmetics + Category::Gizmo.rate() * gizmo_copies()
}

/// Per-chest chance of any treasure during Golden Week, when all 25 cosmetics
/// are back in the pool. Epic publishes this as 1 in 21.
pub fn any_treasure_golden() -> f64 {
    let cosmetics: f64 = Category::SET.iter().map(|c| c.rate() * 5.0).sum();
    cosmetics + Category::Gizmo.rate() * gizmo_copies()
}

/// How many items a category contributes to the 25-item set.
pub fn set_size(category: Category) -> usize {
    in_category(category).filter(|i| i.week.is_some()).count()
}

/// The five tiers of the collection view, in the order the player finishes them.
pub fn tiers() -> Vec<(Category, Vec<&'static Item>)> {
    Category::SET
        .iter()
        .map(|&c| (c, in_category(c).collect()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn the_set_is_twenty_five_and_five_deep() {
        assert_eq!(CATALOG.iter().filter(|i| i.week.is_some()).count(), 25);
        for c in Category::SET {
            assert_eq!(set_size(c), 5, "{:?}", c);
        }
        assert_eq!(in_category(Category::Gizmo).count(), 5);
    }

    #[test]
    fn ids_are_unique_and_stable_looking() {
        let mut seen = HashSet::new();
        for i in CATALOG {
            assert!(seen.insert(i.id), "duplicate id {}", i.id);
            assert!(!i.id.contains(' '), "id has a space: {}", i.id);
            assert!(!i.name.is_empty());
        }
    }

    #[test]
    fn every_week_has_one_of_each_category() {
        for week in 1..=5u8 {
            for c in Category::SET {
                let n = CATALOG
                    .iter()
                    .filter(|i| i.week == Some(week) && i.category == c)
                    .count();
                assert_eq!(n, 1, "week {week} {:?}", c);
            }
        }
    }

    #[test]
    fn gizmos_aggregate_to_epics_one_in_127() {
        let sum: f64 = in_category(Category::Gizmo)
            .map(|i| i.category.rate())
            .sum();
        assert!((1.0 / sum - 127.0).abs() < 0.01, "1 in {}", 1.0 / sum);
    }

    #[test]
    fn tier_order_runs_reachable_to_lottery() {
        let order: Vec<Reach> = Category::SET.iter().map(|c| c.reach()).collect();
        assert_eq!(
            order,
            vec![
                Reach::Reachable,
                Reach::Reachable,
                Reach::Reachable,
                Reach::TreasureHoursOnly,
                Reach::Lottery
            ]
        );
    }

    #[test]
    fn lookup_by_id_works() {
        assert_eq!(
            item("vehicle-gwagon").map(|i| i.name),
            Some("Mercedes-AMG G 63 G-Wagon")
        );
        assert!(item("nope").is_none());
    }
}
