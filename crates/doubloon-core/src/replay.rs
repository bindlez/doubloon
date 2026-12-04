//! Replay ingest: the chest count that survives the match.
//!
//! The live counter reads a toast, and a toast can be missed or read twice. The
//! replay of the same match is the record of what actually happened, so the
//! ledger lets replay rows supersede the live rows for a match: `Supersede`
//! removes them and seals the match against new live rows.
//!
//! What this module owns: the transcript format, its validation, turning a
//! transcript into `ChestEvent` rows, and deciding which live match those rows
//! replace. What it does not own: decoding Epic's `.replay` container. That
//! format is Oodle-compressed and its net-field layout changes with every game
//! build, so a reader belongs in a producer outside this pure crate. The
//! producer's whole contract is the transcript below.
//!
//! ```json
//! {
//!   "version": 1,
//!   "match_id": "replay-2026-12-02T19-14-52Z",
//!   "started_at": 1796253292,
//!   "duration": 1112.5,
//!   "player": "me",
//!   "mode": "solo",
//!   "source": "fortnite-replay-parser 1.4.8",
//!   "chests": [
//!     { "time": 42.5, "actor": "Tiered_Chest_Athena_12", "kind": "normal" },
//!     { "time": 91.0, "actor": "Tiered_Chest_Athena_37", "kind": "sprite" }
//!   ]
//! }
//! ```
//!
//! Version 2 adds an optional `players` roster and a `player` on each chest:
//!
//! ```json
//! {
//!   "version": 2,
//!   "match_id": "replay-2026-12-02T19-14-52Z",
//!   "started_at": 1796253292,
//!   "duration": 1112.5,
//!   "players": [
//!     { "id": "p1", "name": "me", "self": true },
//!     { "id": "p2", "name": "Duo", "team": true }
//!   ],
//!   "chests": [
//!     { "time": 42.5, "actor": "Chest_A", "player": "p1" },
//!     { "time": 91.0, "actor": "Chest_B", "player": "p2" }
//!   ]
//! }
//! ```
//!
//! A roster is optional while no chest names an opener. If any chest does, the
//! roster must exist and contain exactly one `self: true` player; every opener
//! must match a roster id. Version 1 still means the recorder opened every
//! chest. In version 2 a missing `player` is unattributed, never assumed to be
//! the recorder.
//!
//! `time` is seconds since the replay started (`opened_at` on the row). `actor`
//! is the map actor the chest came from; it is what makes a second import of the
//! same file a no-op instead of a duplicate.

use std::collections::HashSet;
use std::fmt;
use std::path::Path;

use serde::Deserialize;

use crate::ledger::Record;
use crate::model::{ChestEvent, ContainerType, Disposition, GameMode, Source};

/// The highest transcript version this build understands. Version 1 is still
/// accepted because old producers wrote it; it has no player attribution.
pub const VERSION: u32 = 2;
/// A "match" longer than this is a corrupt header, not a match.
pub const MAX_DURATION_S: f64 = 4.0 * 3600.0;
/// How far a replay event may sit from its live row and still be the same
/// chest. The clocks are independent: the replay prints the match timeline,
/// while the live row records when the toast was read.
pub const PAIR_WINDOW_S: f64 = 20.0;
/// The oldest wall clock a transcript may claim (2020-09-13). A zero or a typo
/// here would put a match in 1970 and silently supersede nothing.
const MIN_STARTED_AT: i64 = 1_600_000_000;

/// One chest a replay saw.
#[derive(Clone, Debug, PartialEq)]
pub struct Chest {
    /// Seconds since the replay started.
    pub time: f64,
    /// The map actor id, when the producer knows it.
    pub actor: Option<String>,
    pub kind: ContainerType,
    pub disposition: Disposition,
    /// 0.0 means "not stated by the producer"; `events` then uses the model
    /// default rather than inventing certainty.
    pub confidence: f64,
    /// Display name of the opener, when the producer knows it.
    pub player: Option<String>,
    /// The opener was on the recorder's squad. `false` means self or another
    /// player; `events()` keeps the distinction in `player_id`.
    pub team: bool,
    /// The opener was neither the recorder nor a squadmate.
    pub other: bool,
}

/// Who a chest can be attributed to. Kept in one place so the ledger, report
/// and personal totals cannot disagree about a row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ChestScope {
    Personal,
    Team,
    Other,
    Unknown,
}

impl Chest {
    fn scope(&self, version: u32) -> ChestScope {
        if self.team {
            ChestScope::Team
        } else if self.other {
            ChestScope::Other
        } else if self.player.is_some() || version < 2 {
            ChestScope::Personal
        } else {
            ChestScope::Unknown
        }
    }
}

/// One player in a version 2 transcript's roster.
#[derive(Clone, Debug, PartialEq)]
pub struct Player {
    pub id: String,
    pub name: Option<String>,
    pub is_self: bool,
    pub team: bool,
}

/// A whole match, as a replay saw it.
#[derive(Clone, Debug, PartialEq)]
pub struct Transcript {
    pub version: u32,
    pub match_id: String,
    /// Unix seconds when the match (and so the replay clock) started.
    pub started_at: i64,
    /// Length of the match in seconds.
    pub duration: f64,
    pub player: Option<String>,
    /// Team size the producer reported (`solo`, `duo`, `squad`).
    pub mode: Option<String>,
    /// Version 2 roster. Empty for version 1, where every chest is the recorder's.
    pub players: Vec<Player>,
    /// The playlist's game mode. Battle royale unless the transcript says
    /// otherwise, because every row written before this field existed was one.
    pub game_mode: GameMode,
    pub source: String,
    /// The producer read the whole replay to the end. An import refuses a
    /// transcript that does not say so: a producer that died mid-write leaves a
    /// *valid* file with fewer chests than the match had, and importing it would
    /// delete live rows that were right.
    pub complete: bool,
    /// The live match this replay replaces, when the producer knows which one it
    /// was. Without it the import has to guess from the wall clock.
    pub live_match_id: Option<String>,
    /// Sorted by `time`, one row per chest, duplicate actors collapsed.
    pub chests: Vec<Chest>,
}

#[derive(Debug, PartialEq)]
pub enum Error {
    /// Not JSON, or not this shape.
    Json(String),
    Version(u32),
    /// The file was written but never finished.
    Incomplete,
    /// A field that cannot be used as given.
    Field(&'static str, String),
    Io(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Json(e) => write!(f, "not a replay transcript: {e}"),
            Error::Version(v) => write!(
                f,
                "transcript version {v}, this build reads versions 1 through {VERSION}"
            ),
            Error::Incomplete => write!(
                f,
                "the transcript does not say it is complete (\"complete\": true), so \
                 importing it could delete live chests the replay never got to; \
                 use --force if you have checked that file"
            ),
            Error::Field(name, why) => write!(f, "{name}: {why}"),
            Error::Io(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for Error {}

impl Transcript {
    /// Parse and validate a transcript. Everything a later rule relies on —
    /// a sane clock, a duration, times inside it — is checked here, once.
    pub fn read(bytes: &[u8]) -> Result<Transcript, Error> {
        Transcript::parse(bytes, true)
    }

    /// The same read without the completeness claim, for `doubloon replay
    /// --force`. Nothing else about the validation is relaxed.
    pub fn read_unchecked(bytes: &[u8]) -> Result<Transcript, Error> {
        Transcript::parse(bytes, false)
    }

    fn parse(bytes: &[u8], require_complete: bool) -> Result<Transcript, Error> {
        let raw: Raw = serde_json::from_slice(bytes).map_err(|e| Error::Json(e.to_string()))?;
        if !(1..=VERSION).contains(&raw.version) {
            return Err(Error::Version(raw.version));
        }
        if require_complete && !raw.complete {
            return Err(Error::Incomplete);
        }
        // Version 1 means the recorder opened every chest. Accepting a roster or
        // opener there would make the version contract a lie.
        if raw.version < 2
            && (!raw.players.is_empty() || raw.chests.iter().any(|c| c.player.is_some()))
        {
            return Err(Error::Field(
                "version",
                "player attribution requires version 2".into(),
            ));
        }
        let match_id = raw.match_id.trim().to_string();
        if match_id.is_empty() {
            return Err(Error::Field("match_id", "is empty".into()));
        }
        if match_id.chars().count() > 128 {
            return Err(Error::Field(
                "match_id",
                "is longer than 128 characters".into(),
            ));
        }
        if raw.started_at < MIN_STARTED_AT {
            return Err(Error::Field(
                "started_at",
                format!("{} is not a wall clock", raw.started_at),
            ));
        }
        if !raw.duration.is_finite() || raw.duration <= 0.0 || raw.duration > MAX_DURATION_S {
            return Err(Error::Field(
                "duration",
                format!("{} s is not a match length", raw.duration),
            ));
        }

        let mut players: Vec<Player> = Vec::with_capacity(raw.players.len());
        for p in &raw.players {
            let id = p.id.trim().to_string();
            if id.is_empty() {
                return Err(Error::Field("players.id", "is empty".into()));
            }
            if players.iter().any(|q| q.id == id) {
                return Err(Error::Field("players.id", format!("{id:?} is duplicated")));
            }
            players.push(Player {
                id,
                name: p
                    .name
                    .as_ref()
                    .map(|n| n.trim().to_string())
                    .filter(|n| !n.is_empty()),
                is_self: p.is_self,
                team: p.team,
            });
        }
        if !players.is_empty() && players.iter().filter(|p| p.is_self).count() != 1 {
            return Err(Error::Field(
                "players",
                "a roster needs exactly one player with self: true".into(),
            ));
        }
        if players.is_empty() && raw.chests.iter().any(|c| c.player.is_some()) {
            return Err(Error::Field(
                "players",
                "a chest names an opener, so the transcript must include a players roster".into(),
            ));
        }

        let mut chests: Vec<Chest> = Vec::with_capacity(raw.chests.len());
        for (i, c) in raw.chests.iter().enumerate() {
            if !c.time.is_finite() {
                return Err(Error::Field("chests.time", format!("#{i} is not a number")));
            }
            // A despawn can be timestamped a hair after the last packet.
            if c.time < -1.0 || c.time > raw.duration + 2.0 {
                return Err(Error::Field(
                    "chests.time",
                    format!(
                        "#{i} at {:.1}s is outside a {:.0}s match",
                        c.time, raw.duration
                    ),
                ));
            }
            let opener = c
                .player
                .as_ref()
                .map(|p| p.trim().to_string())
                .filter(|p| !p.is_empty());
            let (player, team, other) = match opener {
                None => (None, false, false),
                Some(id) => {
                    let p = players.iter().find(|p| p.id == id).ok_or_else(|| {
                        Error::Field(
                            "chests.player",
                            format!("#{i} names {id:?}, which is not in players"),
                        )
                    })?;
                    (
                        Some(p.name.clone().unwrap_or_else(|| p.id.clone())),
                        p.team && !p.is_self,
                        !p.team && !p.is_self,
                    )
                }
            };
            chests.push(Chest {
                time: c.time.max(0.0),
                actor: c
                    .actor
                    .as_ref()
                    .map(|a| a.trim().to_string())
                    .filter(|a| !a.is_empty()),
                kind: c.kind.unwrap_or(ContainerType::Normal),
                disposition: c.disposition.unwrap_or(Disposition::Searched),
                confidence: c.confidence.clamp(0.0, 1.0),
                player,
                team,
                other,
            });
        }
        // A chest despawns once, but a producer can report the same actor from
        // two export paths. Collapse by actor, keeping the earliest sighting.
        chests.sort_by(|a, b| {
            a.time
                .partial_cmp(&b.time)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        let mut actors: HashSet<String> = HashSet::new();
        chests.retain(|c| match &c.actor {
            Some(actor) => actors.insert(actor.clone()),
            None => true,
        });

        Ok(Transcript {
            version: raw.version,
            match_id,
            started_at: raw.started_at,
            duration: raw.duration,
            player: raw.player.filter(|p| !p.trim().is_empty()),
            mode: raw.mode.filter(|m| !m.trim().is_empty()),
            game_mode: raw
                .game_mode
                .as_deref()
                .and_then(GameMode::parse)
                .or_else(|| raw.playlist.as_deref().and_then(GameMode::from_playlist))
                .unwrap_or_default(),
            source: raw.source.trim().to_string(),
            players,
            complete: raw.complete,
            live_match_id: raw
                .live_match_id
                .as_ref()
                .map(|id| id.trim().to_string())
                .filter(|id| !id.is_empty()),
            chests,
        })
    }

    pub fn read_file(path: &Path) -> Result<Transcript, Error> {
        Transcript::read(&read_bytes(path)?)
    }

    /// `--force`: read a transcript that does not claim to be complete.
    pub fn read_file_unchecked(path: &Path) -> Result<Transcript, Error> {
        Transcript::read_unchecked(&read_bytes(path)?)
    }

    /// Unix seconds when the match ended, by the replay's own clock.
    pub fn ends_at(&self) -> i64 {
        self.started_at + self.duration.ceil() as i64
    }

    /// The window this match covers on the wall clock.
    pub fn window(&self) -> (i64, i64) {
        (self.started_at, self.ends_at())
    }

    /// The replay as ledger rows: match-relative clock, replay source.
    ///
    /// `container_id` is derived from the chest's actor when the producer gave
    /// one, so importing the same file twice dedupes on
    /// `(match_id, container_id, source)` without any import bookkeeping.
    pub fn events(&self) -> Vec<ChestEvent> {
        self.chests
            .iter()
            .enumerate()
            .map(|(i, c)| {
                let id = match &c.actor {
                    Some(actor) => format!("replay-{}", slug(actor)),
                    None => format!("replay-{:04}", i + 1),
                };
                let mut event = ChestEvent::replay(self.match_id.clone(), id, c.time, c.kind)
                    .in_mode(self.game_mode);
                event.player_id = match c.scope(self.version) {
                    ChestScope::Personal => Some("me".to_string()),
                    ChestScope::Team => Some(format!(
                        "team:{}",
                        c.player.as_deref().unwrap_or("observed")
                    )),
                    ChestScope::Other => Some(format!(
                        "other:{}",
                        c.player.as_deref().unwrap_or("observed")
                    )),
                    // A version 2 producer must name the opener. A missing one is
                    // not the recorder; counting it as personal would invent a
                    // chest the player may not have opened.
                    ChestScope::Unknown => Some("unknown".to_string()),
                };
                event.disposition = c.disposition;
                if c.confidence > 0.0 {
                    event.confidence = c.confidence as f32;
                }
                event
            })
            .collect()
    }

    /// Which live rows this replay replaces, and how well the two agree.
    ///
    /// A live match is "this match" when any of its rows falls inside the
    /// replay's window; then *all* of that match's live rows are members, which
    /// is what handles a match whose first toast landed a second before the
    /// replay clock started.
    pub fn reconcile(&self, live: &[ChestEvent]) -> Reconciliation {
        let (start, end) = self.window();
        // A producer that knows the live match id is believed: it recorded the
        // same match, and a clock comparison is a guess. The window is only the
        // fallback for producers that cannot name one.
        let matches: HashSet<String> = match &self.live_match_id {
            Some(id) => std::iter::once(id.clone()).collect(),
            None => live
                .iter()
                .filter(|e| e.source == Source::Ocr)
                .filter(|e| {
                    let at = e.opened_at as i64;
                    at >= start && at <= end
                })
                .map(|e| e.match_id.clone())
                .collect(),
        };
        let rows: Vec<&ChestEvent> = live
            .iter()
            .filter(|e| e.source == Source::Ocr && matches.contains(&e.match_id))
            .collect();
        // A named match whose rows all sit outside the replay's own window means
        // the transcript and the batch disagree about which match this was. It is
        // reported, not obeyed: the name came from the producer.
        let window_overlap = rows.is_empty()
            || rows
                .iter()
                .any(|e| (e.opened_at as i64) >= start && (e.opened_at as i64) <= end);

        let mut used = vec![false; rows.len()];
        let mut matched = 0usize;
        let mut replay_only = 0usize;
        let mut team_only = 0usize;
        let mut unattributed_only = 0usize;
        for c in &self.chests {
            // A team chest belongs to a teammate; pairing it with a personal
            // live row would make the report claim a match it cannot prove.
            // The same is true of another player's or an unnamed chest.
            match c.scope(self.version) {
                ChestScope::Team => {
                    team_only += 1;
                    continue;
                }
                ChestScope::Other | ChestScope::Unknown => {
                    unattributed_only += 1;
                    continue;
                }
                ChestScope::Personal => {}
            }
            let at = self.started_at as f64 + c.time;
            let mut best: Option<(usize, f64)> = None;
            for (i, row) in rows.iter().enumerate() {
                if used[i] {
                    continue;
                }
                let delta = (row.opened_at - at).abs();
                if delta <= PAIR_WINDOW_S && best.map(|(_, b)| delta < b).unwrap_or(true) {
                    best = Some((i, delta));
                }
            }
            match best {
                Some((i, _)) => {
                    used[i] = true;
                    matched += 1;
                }
                None => replay_only += 1,
            }
        }
        let live_only = used.iter().filter(|u| !**u).count();
        // The report is joined into a line; sorted ids make the same import print
        // the same string every time.
        let mut live_matches: Vec<String> = matches.into_iter().collect();
        live_matches.sort();
        let next = self.events();
        let current: Vec<ChestEvent> = live
            .iter()
            .filter(|e| e.source == Source::Replay && e.match_id == self.match_id)
            .cloned()
            .collect();
        let replace_replay = !current.is_empty()
            && (current.len() != next.len() || !current.iter().all(|e| next.contains(e)));
        let current_personal_replay = current
            .iter()
            .filter(|e| matches!(e.player_id.as_deref(), None | Some("me")))
            .count();

        Reconciliation {
            live_matches,
            live_rows: rows.len(),
            matched,
            replay_only,
            team_only,
            unattributed_only,
            live_only,
            current_replay: current.len(),
            current_personal_replay,
            replace_replay,
            named: self.live_match_id.is_some(),
            window_overlap,
            started_at: start,
            ends_at: end,
        }
    }

    /// Everything one import writes, in the order the ledger needs it:
    /// the supersede flags first (they remove the live rows and seal the match),
    /// then the replay rows themselves.
    pub fn records(&self, live: &[ChestEvent]) -> (Vec<Record>, Reconciliation) {
        let report = self.reconcile(live);
        let next = self.events();
        let mut records: Vec<Record> =
            Vec::with_capacity(report.live_matches.len() + self.chests.len() + 1);
        for match_id in &report.live_matches {
            records.push(Record::Supersede {
                match_id: match_id.clone(),
                source: Source::Ocr,
            });
        }
        if report.replace_replay {
            records.push(Record::Supersede {
                match_id: self.match_id.clone(),
                source: Source::Replay,
            });
        }
        for event in next {
            records.push(Record::Chest { event });
        }
        (records, report)
    }

    /// The import that must not happen without a human saying so: a transcript
    /// that would remove existing rows, or that has no personal chests while
    /// personal live/replay rows exist. A real zero-personal match exists, so
    /// this is a refusal the caller can override — but never silently.
    pub fn wipe_warning(&self, report: &Reconciliation) -> Option<String> {
        let existing = report.live_rows + report.current_replay;
        if existing == 0 {
            return None;
        }
        if self.chests.is_empty() {
            if report.live_rows == 0 && !report.replace_replay {
                return None;
            }
            let whose = if report.live_matches.is_empty() {
                "this match".to_string()
            } else {
                report.live_matches.join(", ")
            };
            return Some(format!(
                "this transcript has no chests, but {existing} existing row(s) belong to {whose} — \
                 importing it would remove them; use --force if the match really had none"
            ));
        }
        // A team-only or unattributed-only replay is useful, but it cannot
        // replace personal rows: that would silently turn a real chest into zero.
        // Re-importing the same team-only transcript removes nothing and is fine.
        let new_personal = self.summary().personal;
        let old_personal = report.current_personal_replay + report.live_rows;
        if new_personal < old_personal {
            return Some(format!(
                "this transcript has {new_personal} personal chest(s), but {old_personal} \
                 personal row(s) would be removed — use --force if that is the correction"
            ));
        }
        None
    }

    /// The numbers the import prints, and the ones a future dashboard would show.
    pub fn summary(&self) -> Summary {
        let mut s = Summary {
            chests: self.chests.len(),
            personal: self
                .chests
                .iter()
                .filter(|c| c.scope(self.version) == ChestScope::Personal)
                .count(),
            duration: self.duration,
            ..Summary::default()
        };
        for c in &self.chests {
            match c.kind {
                ContainerType::Normal => s.normal += 1,
                ContainerType::Rare => s.rare += 1,
                ContainerType::Sprite => s.sprite += 1,
                ContainerType::Unknown => s.unknown += 1,
            }
            match c.disposition {
                Disposition::Searched => s.searched += 1,
                Disposition::Broken => s.broken += 1,
            }
        }
        s.team = self
            .chests
            .iter()
            .filter(|c| c.scope(self.version) == ChestScope::Team)
            .count();
        s.team_goal = if self.game_mode.is_goal() { s.team } else { 0 };
        s.unattributed = self
            .chests
            .iter()
            .filter(|c| {
                matches!(
                    c.scope(self.version),
                    ChestScope::Other | ChestScope::Unknown
                )
            })
            .count();
        s.first = self.chests.first().map(|c| c.time);
        s.last = self.chests.last().map(|c| c.time);
        // The replay report's rate is the personal pace; teammate chests are a
        // floor and must not make the recorder look faster than they were.
        s.per_hour = s.personal as f64 * 3600.0 / self.duration;
        s
    }
}

/// What one import will do to the ledger, before it does it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Reconciliation {
    /// Live match ids the replay covers. Each one gets a `Supersede`.
    pub live_matches: Vec<String>,
    /// The transcript named its match instead of the import guessing.
    pub named: bool,
    /// False when a named match's live rows all fall outside the replay window.
    pub window_overlap: bool,
    /// Live rows belonging to those matches.
    pub live_rows: usize,
    /// Replay chests that had a live row within `PAIR_WINDOW_S`.
    pub matched: usize,
    /// Personal replay chests the live counter never saw. Team and unattributed
    /// rows are counted separately, because they are not personal misses.
    pub replay_only: usize,
    /// Team chests in the replay. They cannot match a personal live row.
    pub team_only: usize,
    /// Other/unknown-opener chests. They are observed, but not personal misses.
    pub unattributed_only: usize,
    /// Live rows the replay does not explain: a toast read twice, an OCR false
    /// positive, or a live row outside the decoded window.
    pub live_only: usize,
    /// Replay rows already in the ledger for this match.
    pub current_replay: usize,
    /// Personal replay rows already in the ledger for this match.
    pub current_personal_replay: usize,
    /// This import would clear the old replay rows before writing new ones.
    pub replace_replay: bool,
    pub started_at: i64,
    pub ends_at: i64,
}

/// The shape of a match, independent of how it was read.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Summary {
    /// Every chest the replay observed, including teammate and unattributed rows.
    pub chests: usize,
    /// The rows that count as the recorder's own chests.
    pub personal: usize,
    pub normal: usize,
    pub rare: usize,
    pub sprite: usize,
    pub unknown: usize,
    pub searched: usize,
    pub broken: usize,
    /// Opened by a squadmate and observed in this replay, in every game mode.
    /// A floor, not a full squad total. The dashboard's BR team card is goal-mode
    /// only and is fed by `stats::team`, not this field.
    pub team: usize,
    /// The subset of `team` inside the battle-royale goal, matching the Session
    /// card. For a Reload/Blitz transcript this is zero while `team` is not.
    pub team_goal: usize,
    /// Rows this replay could not attribute to the recorder or a squadmate.
    pub unattributed: usize,
    pub first: Option<f64>,
    pub last: Option<f64>,
    pub duration: f64,
    pub per_hour: f64,
}

/// An actor id as a container id: stable, and safe inside JSON and a URL.
fn slug(actor: &str) -> String {
    let mut out: String = actor
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect();
    out.truncate(64);
    out
}

#[derive(Deserialize)]
struct Raw {
    #[serde(default = "one")]
    version: u32,
    #[serde(default)]
    complete: bool,
    #[serde(default)]
    live_match_id: Option<String>,
    #[serde(default)]
    match_id: String,
    #[serde(default)]
    started_at: i64,
    #[serde(default)]
    duration: f64,
    #[serde(default)]
    player: Option<String>,
    #[serde(default)]
    mode: Option<String>,
    /// Version 2 roster. Version 1 transcripts omit it and every chest is the
    /// recorder's.
    #[serde(default)]
    players: Vec<RawPlayer>,
    /// `br`, `reload` or `blitz`, when the producer knows it.
    #[serde(default)]
    game_mode: Option<String>,
    /// The playlist string, used when `game_mode` is absent.
    #[serde(default)]
    playlist: Option<String>,
    #[serde(default)]
    source: String,
    #[serde(default)]
    chests: Vec<RawChest>,
}

#[derive(Deserialize)]
struct RawPlayer {
    #[serde(default)]
    id: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default, rename = "self")]
    is_self: bool,
    #[serde(default)]
    team: bool,
}

#[derive(Deserialize)]
struct RawChest {
    #[serde(default)]
    time: f64,
    #[serde(default)]
    actor: Option<String>,
    #[serde(default)]
    kind: Option<ContainerType>,
    #[serde(default)]
    disposition: Option<Disposition>,
    #[serde(default)]
    confidence: f64,
    #[serde(default)]
    player: Option<String>,
}

fn one() -> u32 {
    1
}

fn read_bytes(path: &Path) -> Result<Vec<u8>, Error> {
    std::fs::read(path).map_err(|e| Error::Io(format!("{}: {e}", path.display())))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Source;
    use crate::Ledger;

    fn transcript(chests: &str) -> String {
        format!(
            r#"{{ "version": 1, "match_id": "replay-1", "started_at": 1796253292,
                 "duration": 600, "source": "test", "complete": true,
                 "chests": [{chests}] }}"#
        )
    }

    fn version_two(players: &str, chests: &str) -> String {
        format!(
            r#"{{ "version": 2, "match_id": "replay-v2", "started_at": 1796253292,
                 "duration": 600, "source": "test", "complete": true,
                 "players": [{players}], "chests": [{chests}] }}"#
        )
    }

    fn live(match_id: &str, at: i64) -> ChestEvent {
        ChestEvent::live(match_id, 1, at, ContainerType::Normal)
    }

    #[test]
    fn a_transcript_becomes_replay_rows_on_the_match_clock() {
        let t = Transcript::read(
            transcript(r#"{ "time": 42.5, "actor": "Chest_A" }, { "time": 91, "actor": "Chest_B", "kind": "sprite" }"#)
                .as_bytes(),
        )
        .expect("a transcript");
        let rows = t.events();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].source, Source::Replay);
        assert_eq!(rows[0].opened_at, 42.5);
        assert_eq!(rows[0].container_id, "replay-Chest_A");
        assert_eq!(rows[1].container_type, ContainerType::Sprite);
        assert_eq!(t.ends_at(), 1796253292 + 600);
    }

    #[test]
    fn output_is_sorted_and_a_repeated_actor_collapses() {
        let t = Transcript::read(
            transcript(r#"{ "time": 90, "actor": "Chest_A" }, { "time": 30, "actor": "Chest_A" }"#)
                .as_bytes(),
        )
        .expect("a transcript");
        assert_eq!(t.chests.len(), 1, "one actor is one chest");
        assert_eq!(t.chests[0].time, 30.0, "the earliest sighting wins");
    }

    #[test]
    fn a_chest_outside_its_match_is_a_bad_transcript() {
        let err = Transcript::read(transcript(r#"{ "time": 900, "actor": "C" }"#).as_bytes())
            .expect_err("outside a 600 s match");
        assert!(matches!(err, Error::Field("chests.time", _)), "got {err:?}");
    }

    #[test]
    fn the_header_is_validated_before_anything_is_written() {
        let bad_clock = Transcript::read(transcript("").replace("1796253292", "12").as_bytes())
            .expect_err("a 1970 clock");
        assert!(matches!(bad_clock, Error::Field("started_at", _)));

        let bad_version = Transcript::read(
            transcript("")
                .replace("\"version\": 1", "\"version\": 9")
                .as_bytes(),
        )
        .expect_err("unknown version");
        assert_eq!(bad_version, Error::Version(9));

        let no_id = Transcript::read(transcript("").replace("replay-1", "  ").as_bytes())
            .expect_err("blank match id");
        assert!(matches!(no_id, Error::Field("match_id", _)));

        assert!(Transcript::read(b"not json").is_err());
    }

    #[test]
    fn a_live_match_inside_the_window_is_the_one_that_gets_superseded() {
        let t = Transcript::read(
            transcript(r#"{ "time": 42.5, "actor": "C1" }, { "time": 280, "actor": "C2" }"#)
                .as_bytes(),
        )
        .expect("a transcript");
        let live = vec![
            // This match: 42 s in at roughly the right wall clock.
            live("live-19:14", 1796253292 + 43),
            // A different match an hour later.
            live("live-20:14", 1796253292 + 600 + 3_600),
            // A replay row of an earlier import must never be re-superseded.
            {
                let mut e = ChestEvent::replay("live-19:14", "old", 10.0, ContainerType::Normal);
                e.match_id = "live-19:14".into();
                e
            },
        ];
        let report = t.reconcile(&live);
        assert_eq!(report.live_matches, vec!["live-19:14"]);
        assert_eq!(report.live_rows, 1);
        assert_eq!(report.matched, 1);
        assert_eq!(report.replay_only, 1, "the 280 s chest was never seen live");
        assert_eq!(report.live_only, 0);
    }

    #[test]
    fn a_match_the_live_counter_never_saw_needs_no_supersede() {
        let t = Transcript::read(transcript(r#"{ "time": 10, "actor": "C1" }"#).as_bytes())
            .expect("a transcript");
        let (records, report) = t.records(&[]);
        assert!(report.live_matches.is_empty());
        assert_eq!(records.len(), 1);
        assert!(matches!(records[0], Record::Chest { .. }));
    }

    #[test]
    fn importing_supersedes_then_replaces_the_live_count() {
        let t = Transcript::read(
            transcript(r#"{ "time": 42.5, "actor": "C1" }, { "time": 100, "actor": "C2" }"#)
                .as_bytes(),
        )
        .expect("a transcript");
        let path =
            std::env::temp_dir().join(format!("doubloon-replay-{}.jsonl", std::process::id()));
        // A fixed name survives the process: a second run must start clean.
        let _ = std::fs::remove_file(&path);
        let mut ledger = Ledger::open(path).expect("a ledger");
        ledger
            .append(Record::Chest {
                event: live("live-19:14", 1796253292 + 43),
            })
            .unwrap();

        let (records, report) = t.records(ledger.events());
        let applied = ledger.append_many(records).expect("append");
        assert_eq!(applied, 3, "one supersede and two replay rows");
        assert_eq!(report.matched, 1);

        let rows = ledger.events();
        assert_eq!(rows.len(), 2, "the live row is gone");
        assert!(rows.iter().all(|e| e.source == Source::Replay));

        // A second import of the same file is a no-op, not a duplicate.
        let (again, _) = t.records(ledger.events());
        assert_eq!(ledger.append_many(again).expect("append"), 0);
        assert_eq!(ledger.events().len(), 2);
    }

    #[test]
    fn a_live_row_the_replay_does_not_explain_is_reported_not_kept() {
        let t = Transcript::read(transcript(r#"{ "time": 42.5, "actor": "C1" }"#).as_bytes())
            .expect("a transcript");
        // Two live toasts, one chest: the second was a pop-up read twice.
        let live = vec![
            live("live-19:14", 1796253292 + 43),
            live("live-19:14", 1796253292 + 55),
        ];
        let report = t.reconcile(&live);
        assert_eq!(report.live_rows, 2);
        assert_eq!(report.matched, 1);
        assert_eq!(report.live_only, 1);
        assert_eq!(report.replay_only, 0);
    }

    #[test]
    fn a_replay_row_far_from_the_toast_is_not_a_match() {
        let t = Transcript::read(transcript(r#"{ "time": 42.5, "actor": "C1" }"#).as_bytes())
            .expect("a transcript");
        let live = vec![live(
            "live-19:14",
            1796253292 + 43 + PAIR_WINDOW_S as i64 + 1,
        )];
        let report = t.reconcile(&live);
        assert_eq!(report.matched, 0);
        assert_eq!(report.replay_only, 1);
    }

    #[test]
    fn a_producer_that_names_no_actor_still_gets_stable_ids() {
        let t = Transcript::read(transcript(r#"{ "time": 10 }, { "time": 20 }"#).as_bytes())
            .expect("a transcript");
        let a = t.events();
        let b = t.events();
        assert_eq!(a[0].container_id, "replay-0001");
        assert_eq!(a[1].container_id, "replay-0002");
        assert_eq!(a[0].container_id, b[0].container_id);
    }

    #[test]
    fn a_file_that_never_says_it_is_complete_cannot_delete_live_rows() {
        // The dangerous transcript: valid JSON, a real-looking header, no chests
        // — a producer that died before reading the packets.
        let truncated = r#"{ "version": 1, "match_id": "replay-1",
                             "started_at": 1796253292, "duration": 600,
                             "chests": [] }"#;
        let err = Transcript::read(truncated.as_bytes()).expect_err("incomplete");
        assert_eq!(err, Error::Incomplete);
        assert!(err.to_string().contains("--force"), "{err}");

        // The same bytes with an explicit claim are a real zero-chest match.
        let t = Transcript::read_unchecked(truncated.as_bytes()).expect("forced");
        assert!(t.chests.is_empty());
        assert!(!t.complete);

        let claimed = Transcript::read(transcript("").as_bytes()).expect("claims to be complete");
        assert!(claimed.chests.is_empty());
    }

    #[test]
    fn an_empty_reimport_cannot_silently_remove_replay_rows() {
        let old = Transcript::read(transcript(r#"{ "time": 10, "actor": "A" }"#).as_bytes())
            .expect("a transcript");
        let empty = Transcript::read(transcript("").as_bytes()).expect("an empty transcript");
        let direct = empty.reconcile(&old.events());
        assert!(
            empty.wipe_warning(&direct).is_some(),
            "reconcile alone must warn"
        );
        let (_, report) = empty.records(&old.events());
        let warning = empty.wipe_warning(&report).expect("must warn");
        assert!(warning.contains("existing"), "{warning}");
        assert!(warning.contains("--force"), "{warning}");
    }

    fn team_only() -> Transcript {
        Transcript::read(
            br#"{
                "version": 2, "match_id": "replay-team", "started_at": 1796253292,
                "duration": 600, "complete": true, "source": "test",
                "players": [
                    { "id": "p1", "name": "me", "self": true },
                    { "id": "p2", "name": "Duo", "team": true }
                ],
                "chests": [{ "time": 20, "actor": "B", "player": "p2" }]
            }"#,
        )
        .expect("a team transcript")
    }

    #[test]
    fn a_correction_that_drops_personal_rows_is_guarded() {
        let old = Transcript::read(
            transcript(r#"{ "time": 10, "actor": "A" }, { "time": 20, "actor": "B" }"#).as_bytes(),
        )
        .expect("two personal rows");
        let corrected = Transcript::read(transcript(r#"{ "time": 10, "actor": "A" }"#).as_bytes())
            .expect("one personal row");
        let (_, report) = corrected.records(&old.events());
        assert!(report.replace_replay);
        let warning = corrected.wipe_warning(&report).expect("must warn");
        assert!(warning.contains("personal"), "{warning}");
    }

    #[test]
    fn a_team_only_replay_cannot_silently_remove_a_live_personal_row() {
        let team = team_only();
        let live = vec![live("live-team", team.started_at + 20)];
        let (_, report) = team.records(&live);
        let warning = team.wipe_warning(&report).expect("must warn");
        assert!(warning.contains("personal"), "{warning}");
    }

    #[test]
    fn reimporting_the_same_team_only_transcript_removes_nothing() {
        let team = team_only();
        let (_, report) = team.records(&team.events());
        assert!(!report.replace_replay);
        assert!(team.wipe_warning(&report).is_none());
    }

    #[test]
    fn a_named_live_match_is_believed_over_the_clock() {
        let body = transcript(r#"{ "time": 10, "actor": "C1" }"#).replace(
            "\"complete\": true",
            "\"complete\": true, \"live_match_id\": \"live-named\"",
        );
        let t = Transcript::read(body.as_bytes()).expect("a transcript");
        assert_eq!(t.live_match_id.as_deref(), Some("live-named"));

        // The clock would pick live-by-clock; the name must win, even though its
        // rows sit outside the window (the producer's clock is the odd one out).
        let live = vec![
            live("live-by-clock", 1796253292 + 11),
            live("live-named", 1796253292 + 9_000),
        ];
        let report = t.reconcile(&live);
        assert_eq!(report.live_matches, vec!["live-named"]);
        assert!(report.named);
        assert!(!report.window_overlap, "the mismatch is reported");
        assert_eq!(report.live_rows, 1);
    }

    #[test]
    fn a_named_match_with_no_rows_is_still_sealed_against_late_live_reads() {
        let body = transcript("").replace(
            "\"complete\": true",
            "\"complete\": true, \"live_match_id\": \"live-empty\"",
        );
        let t = Transcript::read(body.as_bytes()).expect("a transcript");
        let path =
            std::env::temp_dir().join(format!("doubloon-replay-seal-{}.jsonl", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let mut ledger = Ledger::open(path).expect("a ledger");

        let (records, report) = t.records(ledger.events());
        assert_eq!(report.live_matches, vec!["live-empty"]);
        assert!(report.window_overlap, "no rows means nothing to contradict");
        assert_eq!(ledger.append_many(records).unwrap(), 1, "just the seal");

        // A live read that lands after the import is refused by the seal.
        let late = Record::Chest {
            event: live("live-empty", 1796253292 + 500),
        };
        assert!(!ledger.append(late).unwrap());
        assert!(ledger.events().is_empty());
    }

    #[test]
    fn an_empty_transcript_says_out_loud_that_it_would_wipe_a_match() {
        let t = Transcript::read(transcript("").as_bytes()).expect("zero-chest match");
        let live = vec![live("live-1", 1796253292 + 120)];
        let report = t.reconcile(&live);
        let warning = t.wipe_warning(&report).expect("must warn");
        assert!(warning.contains("live-1"), "{warning}");
        assert!(warning.contains("--force"), "{warning}");

        // A match the live counter never saw has nothing to wipe.
        let quiet = t.reconcile(&[]);
        assert!(t.wipe_warning(&quiet).is_none());

        // And a transcript with a chest is a correction, not a wipe.
        let one =
            Transcript::read(transcript(r#"{ "time": 10, "actor": "A" }"#).as_bytes()).unwrap();
        let report = one.reconcile(&live);
        assert!(one.wipe_warning(&report).is_none());
    }

    #[test]
    fn a_version_two_roster_marks_observed_team_chests() {
        let t = Transcript::read(
            br#"{
                "version": 2, "match_id": "replay-2", "started_at": 1796253292,
                "duration": 600, "complete": true, "source": "test",
                "players": [
                    { "id": "p1", "name": "me", "self": true },
                    { "id": "p2", "name": "Duo", "team": true }
                ],
                "chests": [
                    { "time": 10, "actor": "A", "player": "p1" },
                    { "time": 20, "actor": "B", "player": "p2" }
                ]
            }"#,
        )
        .expect("a roster transcript");
        let events = t.events();
        assert_eq!(events[0].player_id.as_deref(), Some("me"));
        assert_eq!(events[1].player_id.as_deref(), Some("team:Duo"));
        let summary = t.summary();
        assert_eq!((summary.chests, summary.personal, summary.team), (2, 1, 1));
        assert_eq!(summary.team_goal, 1);
        assert_eq!(summary.unattributed, 0);
        let report = t.reconcile(&[live("replay-2", t.started_at + 10)]);
        assert_eq!(
            (
                report.matched,
                report.team_only,
                report.replay_only,
                report.live_only
            ),
            (1, 1, 0, 0),
            "the team chest is not paired with a personal live row"
        );
    }

    #[test]
    fn reload_team_chests_are_not_in_the_br_goal_team_count() {
        let t = Transcript::read(
            br#"{
                "version": 2, "match_id": "replay-reload", "started_at": 1796253292,
                "duration": 600, "complete": true, "source": "test",
                "game_mode": "reload",
                "players": [
                    { "id": "p1", "name": "me", "self": true },
                    { "id": "p2", "name": "Duo", "team": true }
                ],
                "chests": [{ "time": 20, "actor": "B", "player": "p2" }]
            }"#,
        )
        .expect("a reload transcript");
        let events = t.events();
        let summary = t.summary();
        assert_eq!((summary.team, summary.team_goal), (1, 0));
        assert_eq!(crate::stats::team(events.iter()).observed, 0);
    }

    #[test]
    fn a_version_two_roster_is_optional_when_no_opener_is_named() {
        let t = Transcript::read(version_two("", r#"{ "time": 10, "actor": "A" }"#).as_bytes())
            .expect("a v2 transcript without a roster");
        assert_eq!(t.events()[0].player_id.as_deref(), Some("unknown"));
        let summary = t.summary();
        assert_eq!((summary.personal, summary.unattributed), (0, 1));
    }

    #[test]
    fn a_version_two_roster_needs_exactly_one_self() {
        for players in [
            r#"{ "id": "p1" }, { "id": "p2", "team": true }"#,
            r#"{ "id": "p1", "self": true }, { "id": "p2", "self": true }"#,
        ] {
            let err = Transcript::read(
                version_two(players, r#"{ "time": 10, "actor": "A" }"#).as_bytes(),
            )
            .expect_err("wrong self count");
            assert!(err.to_string().contains("exactly one"), "{err}");
        }
    }

    #[test]
    fn a_version_two_roster_rejects_duplicate_ids() {
        let err = Transcript::read(
            version_two(
                r#"{ "id": "p1", "self": true }, { "id": "p1", "team": true }"#,
                r#"{ "time": 10, "actor": "A", "player": "p1" }"#,
            )
            .as_bytes(),
        )
        .expect_err("duplicate roster id");
        assert!(err.to_string().contains("duplicated"), "{err}");
    }

    #[test]
    fn a_version_two_opener_must_be_in_the_roster() {
        let err = Transcript::read(
            version_two(
                r#"{ "id": "p1", "self": true }"#,
                r#"{ "time": 10, "actor": "A", "player": "p2" }"#,
            )
            .as_bytes(),
        )
        .expect_err("unknown opener");
        assert!(err.to_string().contains("not in players"), "{err}");
    }

    #[test]
    fn a_corrected_opener_replaces_the_old_replay_rows() {
        let original = Transcript::read(transcript(r#"{ "time": 10, "actor": "A" }"#).as_bytes())
            .expect("a v1 transcript");
        let mut corrected = original.clone();
        corrected.version = 2;
        corrected.players = vec![
            Player {
                id: "p1".into(),
                name: Some("me".into()),
                is_self: true,
                team: false,
            },
            Player {
                id: "p2".into(),
                name: Some("Duo".into()),
                is_self: false,
                team: true,
            },
        ];
        corrected.chests[0].player = Some("Duo".into());
        corrected.chests[0].team = true;

        let (records, _) = corrected.records(&original.events());
        assert!(
            matches!(
                records.first(),
                Some(Record::Supersede {
                    source: Source::Replay,
                    ..
                })
            ),
            "a changed opener must clear the old replay row first: {records:?}"
        );
    }

    #[test]
    fn a_version_two_chest_without_an_opener_is_unattributed() {
        let t = Transcript::read(
            br#"{
                "version": 2, "match_id": "replay-3", "started_at": 1796253292,
                "duration": 600, "complete": true, "source": "test",
                "players": [{ "id": "p1", "name": "me", "self": true }],
                "chests": [{ "time": 10, "actor": "A" }]
            }"#,
        )
        .expect("a version 2 transcript");
        assert_eq!(t.events()[0].player_id.as_deref(), Some("unknown"));
        let summary = t.summary();
        assert_eq!((summary.personal, summary.unattributed), (0, 1));
    }

    #[test]
    fn a_version_one_transcript_cannot_carry_attribution() {
        let raw = transcript(r#"{ "time": 10, "player": "p2" }"#);
        let err = Transcript::read(raw.as_bytes()).expect_err("v1 has no openers");
        assert!(err.to_string().contains("version 2"), "{err}");
    }

    #[test]
    fn an_opener_without_a_roster_is_refused() {
        let raw = transcript(r#"{ "time": 10, "player": "p2" }"#)
            .replace("\"version\": 1", "\"version\": 2");
        let err = Transcript::read(raw.as_bytes()).expect_err("roster required");
        assert!(err.to_string().contains("players roster"), "{err}");
    }

    #[test]
    fn the_summary_is_the_match() {
        let t = Transcript::read(
            transcript(
                r#"{ "time": 10, "actor": "A" }, { "time": 60, "actor": "B", "kind": "sprite" },
                   { "time": 90, "actor": "C", "disposition": "broken" }"#,
            )
            .as_bytes(),
        )
        .expect("a transcript");
        let s = t.summary();
        assert_eq!(s.chests, 3);
        assert_eq!((s.personal, s.team, s.unattributed), (3, 0, 0));
        assert_eq!((s.normal, s.sprite, s.searched, s.broken), (2, 1, 2, 1));
        assert_eq!((s.first, s.last), (Some(10.0), Some(90.0)));
        assert!((s.per_hour - 18.0).abs() < 1e-9, "3 chests in 600 s");
    }
}
