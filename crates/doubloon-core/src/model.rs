//! The two facts the tracker owns: a container was opened, and a treasure was found.

use serde::{Deserialize, Serialize};

/// Which kind of chest. Buried chests are *not* a separate type: a buried chest
/// is a placement state on the same blueprint, so counting it separately would
/// double-count it.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Hash, PartialOrd, Ord)]
#[serde(rename_all = "lowercase")]
pub enum ContainerType {
    Normal,
    Rare,
    Sprite,
    Unknown,
}

impl ContainerType {
    pub fn label(self) -> &'static str {
        match self {
            ContainerType::Normal => "chest",
            ContainerType::Rare => "rare chest",
            ContainerType::Sprite => "sprite chest",
            ContainerType::Unknown => "chest (unclassified)",
        }
    }

    pub fn short(self) -> &'static str {
        match self {
            ContainerType::Normal => "normal",
            ContainerType::Rare => "rare",
            ContainerType::Sprite => "sprite",
            ContainerType::Unknown => "unknown",
        }
    }

    pub fn index(self) -> usize {
        match self {
            ContainerType::Normal => 0,
            ContainerType::Rare => 1,
            ContainerType::Sprite => 2,
            ContainerType::Unknown => 3,
        }
    }

    pub const ALL: [ContainerType; 4] = [
        ContainerType::Normal,
        ContainerType::Rare,
        ContainerType::Sprite,
        ContainerType::Unknown,
    ];
}

/// Searched or smashed. The in-game quest counter only counts searched chests,
/// so this split is what makes the parser's totals reconcilable against it.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Hash)]
#[serde(rename_all = "lowercase")]
pub enum Disposition {
    Searched,
    Broken,
}

/// Where the fact came from. Replay is authoritative; OCR is a pace signal;
/// manual is the user correcting the record.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Hash)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    Replay,
    Ocr,
    Manual,
}

impl Source {
    pub fn label(self) -> &'static str {
        match self {
            Source::Replay => "replay",
            Source::Ocr => "live",
            Source::Manual => "manual",
        }
    }
}

/// One opened container.
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct ChestEvent {
    pub match_id: String,
    pub container_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub player_id: Option<String>,
    pub container_type: ContainerType,
    pub disposition: Disposition,
    /// Match-relative seconds for replay rows; Unix seconds for live rows.
    pub opened_at: f64,
    pub source: Source,
    pub confidence: f32,
}

impl ChestEvent {
    /// A live-popup row. `opened_at` is Unix seconds because a live match has no
    /// replay clock to anchor to.
    pub fn live(match_id: impl Into<String>, seq: u64, at_unix: i64, ty: ContainerType) -> Self {
        ChestEvent {
            match_id: match_id.into(),
            container_id: format!("live-{seq:06}"),
            player_id: Some("me".to_string()),
            container_type: ty,
            disposition: Disposition::Searched,
            opened_at: at_unix as f64,
            source: Source::Ocr,
            confidence: 0.9,
        }
    }

    /// True when this row can be reconciled against the in-game quest counter,
    /// which only counts chests that were searched (not smashed).
    pub fn counts_toward_quests(&self) -> bool {
        self.disposition == Disposition::Searched
            && matches!(
                self.container_type,
                ContainerType::Normal | ContainerType::Rare | ContainerType::Sprite
            )
    }
}

/// A treasure pulled out of a golden chest. Keyed on the cosmetic id, never the
/// display name, because names get reworded and OCR mangles them.
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct TreasureFind {
    pub item_id: String,
    #[serde(default)]
    pub first_seen_match_id: String,
    pub observed_at: i64,
    pub source: Source,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quest_counts_exclude_broken_and_unknown() {
        let mut e = ChestEvent::live("m", 1, 1_700_000_000, ContainerType::Normal);
        assert!(e.counts_toward_quests());
        e.disposition = Disposition::Broken;
        assert!(!e.counts_toward_quests());
        e.disposition = Disposition::Searched;
        e.container_type = ContainerType::Unknown;
        assert!(!e.counts_toward_quests());
    }

    #[test]
    fn live_ids_are_stable_and_unique() {
        let a = ChestEvent::live("m", 7, 0, ContainerType::Rare);
        let b = ChestEvent::live("m", 8, 0, ContainerType::Rare);
        assert_ne!(a.container_id, b.container_id);
        assert_eq!(a.source, Source::Ocr);
    }
}
