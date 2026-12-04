//! The two facts the tracker owns: a container was opened, and a treasure was found.

use serde::{Deserialize, Serialize};

/// Which of the game's modes a chest was opened in.
///
/// Battle royale is the one the tracker's probability and quest numbers are
/// built on. Reload and Blitz chests are real chests, but they belong to their
/// own counters: mixing them into the battle-royale total would silently inflate
/// the one number this tool exists to report.
#[derive(
    Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Hash, Default, PartialOrd, Ord,
)]
#[serde(rename_all = "lowercase")]
pub enum GameMode {
    #[default]
    Br,
    Reload,
    Blitz,
}

impl GameMode {
    pub const ALL: [GameMode; 3] = [GameMode::Br, GameMode::Reload, GameMode::Blitz];

    /// The stable token used in the config file, the ledger and the dashboard.
    pub fn key(self) -> &'static str {
        match self {
            GameMode::Br => "br",
            GameMode::Reload => "reload",
            GameMode::Blitz => "blitz",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            GameMode::Br => "battle royale",
            GameMode::Reload => "reload",
            GameMode::Blitz => "blitz",
        }
    }

    /// The mode whose chests count toward the tool's own goal.
    pub fn is_goal(self) -> bool {
        self == GameMode::Br
    }

    /// Parse a config value or a transcript field. Anything unknown is `None`
    /// so the caller can fall back explicitly instead of guessing.
    pub fn parse(text: &str) -> Option<GameMode> {
        match text.trim().to_lowercase().replace(['-', ' '], "_").as_str() {
            "br" | "battle_royale" | "battle_royale_solo" | "br_solo" => Some(GameMode::Br),
            "reload" => Some(GameMode::Reload),
            "blitz" => Some(GameMode::Blitz),
            _ => None,
        }
    }

    /// Best effort from a playlist the game reports, e.g.
    /// `Playlist_ForbiddenFruitOldNoBuildBRSolo`.
    pub fn from_playlist(playlist: &str) -> Option<GameMode> {
        let name = playlist.to_lowercase();
        if name.contains("reload") {
            Some(GameMode::Reload)
        } else if name.contains("blitz") {
            Some(GameMode::Blitz)
        } else if name.contains("battle") || name.contains("_br") || name.contains("brsolo") {
            Some(GameMode::Br)
        } else {
            None
        }
    }
}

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
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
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
    /// Battle royale unless a caller says otherwise. Old ledger rows predate the
    /// field, and they are all battle royale, so the default is the truth.
    #[serde(default)]
    pub mode: GameMode,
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
            mode: GameMode::Br,
        }
    }

    /// The same row, attributed to another mode. Kept separate from the
    /// constructors so a caller cannot forget that the mode is a choice.
    pub fn in_mode(mut self, mode: GameMode) -> Self {
        self.mode = mode;
        self
    }

    /// A replay row. `opened_at` is match-relative seconds, because that is the
    /// only clock a replay has; the wall clock lives on the transcript.
    pub fn replay(
        match_id: impl Into<String>,
        container_id: impl Into<String>,
        at_seconds: f64,
        ty: ContainerType,
    ) -> Self {
        ChestEvent {
            match_id: match_id.into(),
            container_id: container_id.into(),
            player_id: Some("me".to_string()),
            container_type: ty,
            disposition: Disposition::Searched,
            opened_at: at_seconds,
            source: Source::Replay,
            confidence: 0.9,
            mode: GameMode::Br,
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
    fn a_replay_row_carries_the_match_clock() {
        let e = ChestEvent::replay("m", "replay-c1", 12.5, ContainerType::Sprite);
        assert_eq!(e.source, Source::Replay);
        assert_eq!(e.opened_at, 12.5);
        assert_eq!(e.container_type, ContainerType::Sprite);
        assert!(e.counts_toward_quests());
    }

    #[test]
    fn a_row_from_an_older_ledger_is_battle_royale() {
        // No "mode" key: every row written before modes existed was a BR chest.
        let json = r#"{"match_id":"m","container_id":"c","container_type":"normal",
            "disposition":"searched","opened_at":1700000000.0,"source":"ocr",
            "confidence":0.9}"#;
        let e: ChestEvent = serde_json::from_str(json).expect("old row");
        assert_eq!(e.mode, GameMode::Br);
    }

    #[test]
    fn modes_parse_from_config_and_playlists() {
        assert_eq!(GameMode::parse("br"), Some(GameMode::Br));
        assert_eq!(GameMode::parse(" Battle Royale "), Some(GameMode::Br));
        assert_eq!(GameMode::parse("RELOAD"), Some(GameMode::Reload));
        assert_eq!(GameMode::parse("blitz"), Some(GameMode::Blitz));
        assert_eq!(GameMode::parse("creative"), None);
        assert_eq!(
            GameMode::from_playlist("Playlist_ForbiddenFruitOldNoBuildBRSolo"),
            Some(GameMode::Br)
        );
        assert_eq!(
            GameMode::from_playlist("Playlist_Reload_Solo"),
            Some(GameMode::Reload)
        );
        assert_eq!(
            GameMode::from_playlist("Playlist_Blitz_Duos"),
            Some(GameMode::Blitz)
        );
        assert_eq!(GameMode::from_playlist("creative_playlist"), None);
    }

    #[test]
    fn only_battle_royale_is_the_goal() {
        assert!(GameMode::Br.is_goal());
        assert!(!GameMode::Reload.is_goal());
        assert!(!GameMode::Blitz.is_goal());
        let e = ChestEvent::live("m", 1, 1_700_000_000, ContainerType::Normal)
            .in_mode(GameMode::Reload);
        assert_eq!(e.mode, GameMode::Reload);
        assert_eq!(e.source, Source::Ocr);
    }

    #[test]
    fn live_ids_are_stable_and_unique() {
        let a = ChestEvent::live("m", 7, 0, ContainerType::Rare);
        let b = ChestEvent::live("m", 8, 0, ContainerType::Rare);
        assert_ne!(a.container_id, b.container_id);
        assert_eq!(a.source, Source::Ocr);
    }
}
