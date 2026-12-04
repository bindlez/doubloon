//! Sessions, totals and the rate that projections are allowed to use.

use std::collections::{BTreeMap, HashSet};

use serde::Serialize;

use crate::model::{ChestEvent, ContainerType, GameMode, Source};
use crate::time;

/// A projection is withheld below this many live rows: extrapolating a rate from
/// two games is how a tracker lies with a straight face.
pub const MIN_EVENTS_FOR_RATE: u64 = 5;
/// And below this much wall-clock, because "40 chests/hour" off a 90-second
/// sample is noise.
pub const MIN_SPAN_SECS: i64 = 600;

/// The smallest sample worth dividing: five chests over ten minutes. Shared by
/// the dashboard and the overlay so the two can never disagree about whether a
/// rate is trustworthy.
pub const RATE_MIN_CHESTS: u64 = 5;
pub const RATE_MIN_MINUTES: u64 = 10;

pub fn rate_trustworthy(chests: u64, minutes: u64) -> bool {
    chests >= RATE_MIN_CHESTS && minutes >= RATE_MIN_MINUTES
}

/// Ledger rows carry a wall-clock time; replay rows carry a match-relative one.
fn real_time(e: &ChestEvent) -> Option<i64> {
    let t = e.opened_at as i64;
    (t > 1_000_000_000).then_some(t)
}

/// Count events into a fixed number of buckets, oldest bucket first. `index`
/// maps an event time to a bucket, or `None` if it falls outside the window.
fn bucket_counts(
    events: &[ChestEvent],
    len: usize,
    index: impl Fn(i64) -> Option<usize>,
) -> Vec<u64> {
    let mut out = vec![0u64; len];
    for e in events {
        if !is_personal(e) {
            continue;
        }
        if let Some(t) = real_time(e) {
            if let Some(i) = index(t) {
                out[i] += 1;
            }
        }
    }
    out
}

/// Chests per hour for the last `hours` hours, **oldest bucket first**, so the
/// array can be drawn left to right without reversing it in the UI.
pub fn hourly(events: &[ChestEvent], now: i64, hours: usize) -> Vec<u64> {
    bucket_counts(events, hours, |t| {
        let age = now - t;
        (age >= 0 && (age as u64) < hours as u64 * 3_600)
            .then(|| hours - 1 - (age as usize / 3_600).min(hours - 1))
    })
}

/// Chests per **local** day for the last `days` days, oldest first.
pub fn daily(events: &[ChestEvent], now: i64, offset_secs: i64, days: usize) -> Vec<u64> {
    let today = (now + offset_secs).div_euclid(86_400);
    bucket_counts(events, days, |t| {
        let back = today - (t + offset_secs).div_euclid(86_400);
        (back >= 0 && (back as usize) < days).then(|| days - 1 - back as usize)
    })
}

/// Cumulative chests between `from` and `to`, sampled at `points` positions
/// including both ends. This is the session curve.
pub fn cumulative(events: &[ChestEvent], from: i64, to: i64, points: usize) -> Vec<u64> {
    let points = points.max(2);
    let span = (to - from).max(1);
    let mut times: Vec<i64> = events
        .iter()
        .filter(|e| is_personal(e))
        .filter_map(real_time)
        .filter(|&t| t >= from && t <= to)
        .collect();
    times.sort_unstable();
    let mut out = Vec::with_capacity(points);
    let mut seen = 0usize;
    for p in 0..points {
        let t = from + span * p as i64 / (points as i64 - 1);
        while seen < times.len() && times[seen] <= t {
            seen += 1;
        }
        out.push(seen as u64);
    }
    out
}

/// `(current, longest)` run of consecutive **local** days with at least one
/// chest. `offset_secs` is the local UTC offset, so midnight is the user's.
pub fn day_streak(events: &[ChestEvent], now: i64, offset_secs: i64) -> (u64, u64) {
    let mut days: Vec<i64> = events
        .iter()
        .filter(|e| is_personal(e))
        .filter_map(real_time)
        .map(|t| (t + offset_secs).div_euclid(86_400))
        .collect();
    days.sort_unstable();
    days.dedup();
    if days.is_empty() {
        return (0, 0);
    }
    let mut longest = 1u64;
    let mut run = 1u64;
    for w in days.windows(2) {
        if w[1] == w[0] + 1 {
            run += 1;
            longest = longest.max(run);
        } else if w[1] > w[0] + 1 {
            run = 1;
        }
    }
    let today = (now + offset_secs).div_euclid(86_400);
    let last = *days.last().unwrap();
    let current = if last == today || last == today - 1 {
        let mut count = 1u64;
        let mut day = last;
        for &prev in days.iter().rev().skip(1) {
            if prev == day - 1 {
                count += 1;
                day = prev;
            } else {
                break;
            }
        }
        count
    } else {
        0
    };
    (current, longest)
}

/// Chests opened in each **local** hour of the day, across the whole ledger.
/// This is a habit, not a rate: the 14:00 bucket holds every chest you have ever
/// opened between 14:00 and 15:00, which is what "when do I play" means.
pub fn by_hour(events: &[ChestEvent], offset_secs: i64) -> [u64; 24] {
    let mut out = [0u64; 24];
    for t in events
        .iter()
        .filter(|e| is_personal(e))
        .filter_map(real_time)
    {
        let hour = ((t + offset_secs).rem_euclid(86_400) / 3_600) as usize;
        out[hour] += 1;
    }
    out
}

/// The best **local** day on record: when it started (Unix seconds) and how many
/// chests it holds. A tie goes to the most recent day, which is the one you can
/// still remember playing.
pub fn best_day(events: &[ChestEvent], offset_secs: i64) -> Option<(i64, u64)> {
    use std::collections::HashMap;
    let mut days: HashMap<i64, u64> = HashMap::new();
    for t in events
        .iter()
        .filter(|e| is_personal(e))
        .filter_map(real_time)
    {
        *days
            .entry((t + offset_secs).div_euclid(86_400))
            .or_insert(0) += 1;
    }
    days.into_iter()
        .max_by_key(|(day, count)| (*count, *day))
        .map(|(day, count)| (day * 86_400 - offset_secs, count))
}

/// Longest run of chests with no gap longer than a session break. The number
/// people brag about: "14 in a row".
pub fn best_streak(events: &[ChestEvent]) -> u64 {
    let mut times: Vec<i64> = events
        .iter()
        .filter(|e| is_personal(e))
        .filter_map(real_time)
        .collect();
    times.sort_unstable();
    let mut best = 0u64;
    let mut run = 0u64;
    let mut last: Option<i64> = None;
    for t in times {
        run = match last {
            Some(p) if t - p <= SESSION_GAP_SECS => run + 1,
            _ => 1,
        };
        best = best.max(run);
        last = Some(t);
    }
    best
}

/// Chests at or after `from`.
pub fn since(events: &[ChestEvent], from: i64) -> u64 {
    events
        .iter()
        .filter(|e| is_personal(e))
        .filter_map(real_time)
        .filter(|&t| t >= from)
        .count() as u64
}
/// A gap longer than this starts a new session.
pub const SESSION_GAP_SECS: i64 = 600;

/// Matches a replay has already described.
fn verified<'a>(rows: &[&'a ChestEvent]) -> HashSet<&'a str> {
    rows.iter()
        .filter(|e| e.source == Source::Replay)
        .map(|e| e.match_id.as_str())
        .collect()
}

/// A live row whose match a replay has described is not evidence: the replay is
/// the record of that match.
fn superseded(e: &ChestEvent, verified: &HashSet<&str>) -> bool {
    e.source == Source::Ocr && verified.contains(e.match_id.as_str())
}

/// The rows the app is allowed to count.
///
/// `Supersede` deletes live rows at import time, but that guarantee should not
/// depend on one record surviving an export, a hand edit or an old backup. If
/// both sets are present, the match is counted once, from the replay — otherwise
/// every total silently double-counts it.
pub fn authoritative(events: &[ChestEvent]) -> Vec<&ChestEvent> {
    let rows: Vec<&ChestEvent> = events.iter().collect();
    let verified = verified(&rows);
    rows.into_iter()
        .filter(|e| !superseded(e, &verified))
        .collect()
}

/// Whether a row belongs to the local player's own totals. Legacy rows have no
/// player id; live and manual rows say `me`. Imported teammate and other-player
/// rows carry a prefixed id and are deliberately not personal.
pub fn is_personal(e: &ChestEvent) -> bool {
    matches!(e.player_id.as_deref(), None | Some("me"))
}

/// Observed teammate chests in the battle-royale goal, grouped by opener label.
/// These are a floor: a replay only contains what was network-relevant to the
/// recorder. Reload/Blitz team rows are kept out of the BR card, just like
/// their personal rows.
#[derive(Default, Clone, Debug, PartialEq, Serialize)]
pub struct TeamSummary {
    pub observed: u64,
    pub players: Vec<TeamPlayer>,
}

#[derive(Default, Clone, Debug, PartialEq, Serialize)]
pub struct TeamPlayer {
    pub player: String,
    pub chests: u64,
}

pub fn team<'a>(events: impl IntoIterator<Item = &'a ChestEvent>) -> TeamSummary {
    let mut by_player: BTreeMap<String, u64> = BTreeMap::new();
    for e in events {
        if e.source != Source::Replay || !e.mode.is_goal() {
            continue;
        }
        if let Some(label) = e.player_id.as_deref().and_then(|p| p.strip_prefix("team:")) {
            *by_player.entry(label.to_string()).or_insert(0) += 1;
        }
    }
    let players: Vec<TeamPlayer> = by_player
        .into_iter()
        .map(|(player, chests)| TeamPlayer { player, chests })
        .collect();
    TeamSummary {
        observed: players.iter().map(|p| p.chests).sum(),
        players,
    }
}

#[derive(Default, Clone, Debug, Serialize)]
pub struct Totals {
    /// Battle-royale chests: the number the tool's own goal is measured in.
    pub chests: u64,
    pub searched: u64,
    pub broken: u64,
    pub normal: u64,
    pub rare: u64,
    pub sprite: u64,
    pub unknown: u64,
    /// Personal battle-royale replay rows, kept apart from live OCR and hand
    /// rows. Team/other/unknown rows never enter `Totals`.
    pub replay: u64,
    /// Personal replay rows across every mode. Team rows are reported by
    /// `TeamSummary` separately.
    pub replay_source: u64,
    pub ocr: u64,
    pub manual: u64,
    /// Other modes, counted apart so they can never inflate `chests`.
    pub reload: u64,
    pub blitz: u64,
    /// Live matches, the same rows `sessions` groups. Replay rows carry
    /// match-relative clocks and are not sessions, so counting their ids here
    /// made the "latest 12 of N" footnote disagree with the table.
    pub matches: usize,
    pub first_unix: Option<i64>,
    pub last_unix: Option<i64>,
}

impl Totals {
    pub fn by_type(&self) -> [u64; 4] {
        [self.normal, self.rare, self.sprite, self.unknown]
    }
}

pub fn totals<'a>(events: impl Iterator<Item = &'a ChestEvent>) -> Totals {
    let rows: Vec<&ChestEvent> = events.collect();
    let verified = verified(&rows);
    let mut t = Totals::default();
    // A season is thousands of matches; scanning a Vec for each live row was
    // quadratic in exactly the number that grows every game.
    let mut matches: HashSet<&str> = HashSet::new();
    for e in rows {
        if superseded(e, &verified) || !is_personal(e) {
            continue;
        }
        if matches!(e.source, Source::Replay) {
            t.replay_source += 1;
        }
        match e.mode {
            GameMode::Reload => t.reload += 1,
            GameMode::Blitz => t.blitz += 1,
            GameMode::Br => {}
        }
        // Live and manual rows carry a Unix timestamp; replay rows are
        // match-relative seconds, so the magnitude check is what separates them.
        let at = e.opened_at as i64;
        if matches!(e.source, Source::Ocr | Source::Manual) && at > 1_000_000_000 {
            matches.insert(&e.match_id);
        }
        // Reload and Blitz chests are counted, but apart: they never touch the
        // battle-royale totals this tool reports on.
        if !e.mode.is_goal() {
            continue;
        }
        // The window belongs to the rows `chests` counts. Letting a Reload row
        // set `first_unix` stretched the span the all-time rate divides by,
        // understating the goal's per-hour figure.
        if at > 1_000_000_000 {
            t.first_unix = Some(t.first_unix.map_or(at, |v: i64| v.min(at)));
            t.last_unix = Some(t.last_unix.map_or(at, |v: i64| v.max(at)));
        }
        t.chests += 1;
        match e.disposition {
            crate::model::Disposition::Searched => t.searched += 1,
            crate::model::Disposition::Broken => t.broken += 1,
        }
        match e.container_type {
            ContainerType::Normal => t.normal += 1,
            ContainerType::Rare => t.rare += 1,
            ContainerType::Sprite => t.sprite += 1,
            ContainerType::Unknown => t.unknown += 1,
        }
        match e.source {
            Source::Replay => t.replay += 1,
            Source::Ocr => t.ocr += 1,
            Source::Manual => t.manual += 1,
        }
    }
    t.matches = matches.len();
    t
}

/// Newest-first window of live events, used for the session panel.
pub fn session<'a, I>(events: I, now: i64) -> Vec<&'a ChestEvent>
where
    I: IntoIterator<Item = &'a ChestEvent>,
{
    // Manual rows belong in the session too: a chest the user added by hand is
    // still a chest they opened, and excluding it made the panel read "0" while
    // the ledger held dozens.
    let rows: Vec<&ChestEvent> = events.into_iter().collect();
    let verified = verified(&rows);
    let mut live: Vec<&ChestEvent> = rows
        .into_iter()
        .filter(|e| {
            matches!(e.source, Source::Ocr | Source::Manual)
                && is_personal(e)
                && e.opened_at as i64 > 1_000_000_000
                && !superseded(e, &verified)
        })
        .collect();
    live.sort_by(|a, b| {
        b.opened_at
            .partial_cmp(&a.opened_at)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let mut out = Vec::new();
    let mut last = now;
    for e in live {
        let at = e.opened_at as i64;
        if last - at > SESSION_GAP_SECS {
            break;
        }
        last = at;
        out.push(e);
    }
    out
}

/// One match/session as the ledger remembers it. There is no summary record:
/// grouping the rows is the truth, because a match that is superseded or
/// compacted cannot leave an orphaned "session" behind.
#[derive(Clone, Debug, Serialize)]
pub struct SessionSummary {
    pub match_id: String,
    pub first: i64,
    pub last: i64,
    pub chests: u64,
    pub minutes: u64,
    pub per_hour: Option<f64>,
}

/// Newest-first history of live sessions. Replay rows carry match-relative
/// clocks, so they are excluded: a 12-second replay clock is not a date.
pub fn sessions<'a, I>(events: I, limit: usize) -> Vec<SessionSummary>
where
    I: IntoIterator<Item = &'a ChestEvent>,
{
    use std::collections::HashMap;
    // This runs on every dashboard poll, so grouping is indexed: scanning the
    // growing vector for each event is quadratic on a long ledger.
    let mut grouped: Vec<SessionSummary> = Vec::new();
    let mut index: HashMap<String, usize> = HashMap::new();
    let rows: Vec<&ChestEvent> = events.into_iter().collect();
    let verified = verified(&rows);
    for e in rows {
        let at = e.opened_at as i64;
        if at <= 1_000_000_000
            || !is_personal(e)
            || !matches!(e.source, Source::Ocr | Source::Manual)
            || superseded(e, &verified)
        {
            continue;
        }
        let slot = if let Some(&i) = index.get(&e.match_id) {
            i
        } else {
            grouped.push(SessionSummary {
                match_id: e.match_id.clone(),
                first: at,
                last: at,
                chests: 0,
                minutes: 0,
                per_hour: None,
            });
            let i = grouped.len() - 1;
            index.insert(e.match_id.clone(), i);
            i
        };
        let entry = &mut grouped[slot];
        entry.first = entry.first.min(at);
        entry.last = entry.last.max(at);
        entry.chests += 1;
    }
    for s in &mut grouped {
        s.minutes = ((s.last - s.first).max(0) / 60) as u64;
        s.per_hour = per_hour(s.chests, Some(s.first), Some(s.last));
    }
    grouped.sort_by(|a, b| b.last.cmp(&a.last));
    grouped.truncate(limit);
    grouped
}

/// Chests per hour over a span, or `None` when the sample is too thin to be
/// worth showing. The dashboard renders `None` as "not enough data yet".
pub fn per_hour(count: u64, first: Option<i64>, last: Option<i64>) -> Option<f64> {
    let (first, last) = (first?, last?);
    if count < MIN_EVENTS_FOR_RATE {
        return None;
    }
    let span = (last - first).max(1);
    if span < MIN_SPAN_SECS {
        return None;
    }
    Some(count as f64 / (span as f64 / 3_600.0))
}

/// Live matches have no replay clock, so they are bucketed into sessions: a new
/// match id after a ten-minute gap, which is roughly "you queued again".
pub struct SessionTracker {
    gap_secs: i64,
    id: String,
    started: i64,
    last: i64,
    count: u64,
}

impl SessionTracker {
    pub fn new(started: i64) -> Self {
        SessionTracker {
            gap_secs: SESSION_GAP_SECS,
            id: format!("live-{}", time::format_utc(started)),
            started,
            last: started,
            count: 0,
        }
    }

    /// Returns the match id the next event belongs to, rolling the session if a
    /// gap has passed, without counting anything. Pair it with `commit` so a row
    /// the ledger rejects cannot inflate the session.
    pub fn open(&mut self, now: i64) -> String {
        if now - self.last > self.gap_secs {
            self.id = format!("live-{}", time::format_utc(now));
            self.started = now;
            self.count = 0;
        }
        self.last = now;
        self.id.clone()
    }

    /// Count one accepted chest into the current session.
    pub fn commit(&mut self) {
        self.count += 1;
    }

    /// Returns the match id the next event belongs to.
    pub fn observe(&mut self, now: i64) -> String {
        let id = self.open(now);
        self.commit();
        id
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn started(&self) -> i64 {
        self.started
    }

    pub fn count(&self) -> u64 {
        self.count
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Disposition;

    fn ev(match_id: &str, source: Source, at: f64, ty: ContainerType) -> ChestEvent {
        ChestEvent {
            match_id: match_id.into(),
            container_id: format!("{match_id}-{at}"),
            player_id: None,
            container_type: ty,
            disposition: Disposition::Searched,
            opened_at: at,
            source,
            confidence: 1.0,
            mode: GameMode::Br,
        }
    }

    #[test]
    fn team_chests_stay_out_of_personal_totals() {
        let personal = ev("m1", Source::Replay, 1.0, ContainerType::Normal);
        let mut team = ev("m1", Source::Replay, 2.0, ContainerType::Normal);
        team.player_id = Some("team:Duo".into());
        let mut other = ev("m1", Source::Replay, 3.0, ContainerType::Normal);
        other.player_id = Some("other:Enemy".into());
        let mut unknown = ev("m1", Source::Replay, 4.0, ContainerType::Normal);
        unknown.player_id = Some("unknown".into());
        let rows = [&personal, &team, &other, &unknown];

        let t = totals(rows.into_iter());
        assert_eq!(t.chests, 1, "only the recorder's chest is personal");
        assert_eq!(t.by_type().iter().sum::<u64>(), 1);

        let team = crate::stats::team(rows.into_iter());
        assert_eq!(team.observed, 1);
        assert_eq!(
            team.players,
            vec![TeamPlayer {
                player: "Duo".into(),
                chests: 1,
            }]
        );
    }

    #[test]
    fn team_rows_stay_out_of_personal_time_series() {
        let now = 1_700_000_000_i64;
        let personal = ev("m-series", Source::Ocr, now as f64, ContainerType::Normal);
        let mut team = ev("m-series", Source::Ocr, now as f64, ContainerType::Normal);
        team.player_id = Some("team:Duo".into());
        let rows = [personal, team];

        assert_eq!(since(&rows, now - 60), 1);
        assert_eq!(hourly(&rows, now, 12).iter().sum::<u64>(), 1);
        assert_eq!(daily(&rows, now, 0, 7).iter().sum::<u64>(), 1);
        assert_eq!(by_hour(&rows, 0).iter().sum::<u64>(), 1);
        assert_eq!(best_streak(&rows), 1);
        assert_eq!(best_day(&rows, 0).map(|(_, n)| n), Some(1));
    }

    #[test]
    fn team_rows_stay_out_of_live_sessions() {
        let now = 1_700_000_000_i64;
        let personal = ev("m-session", Source::Ocr, now as f64, ContainerType::Normal);
        let mut team = ev(
            "m-session",
            Source::Ocr,
            now as f64 - 10.0,
            ContainerType::Normal,
        );
        team.player_id = Some("team:Duo".into());
        let mut other = ev(
            "m-session",
            Source::Ocr,
            now as f64 - 20.0,
            ContainerType::Normal,
        );
        other.player_id = Some("other:Enemy".into());
        let rows = [personal, team, other];

        let current = session(rows.iter(), now);
        assert_eq!(
            current.len(),
            1,
            "only the recorder's live row is in session"
        );
        let history = sessions(rows.iter(), 10);
        assert_eq!(history.len(), 1);
        assert_eq!(history[0].chests, 1);
    }

    #[test]
    fn team_stats_require_replay_evidence_in_the_goal_mode() {
        let mut br_team = ev("m-team", Source::Replay, 10.0, ContainerType::Normal);
        br_team.player_id = Some("team:Duo".into());
        let mut reload_team = ev("m-team", Source::Replay, 20.0, ContainerType::Normal);
        reload_team.player_id = Some("team:Duo".into());
        reload_team.mode = GameMode::Reload;
        let mut manual_team = ev("m-team", Source::Manual, 30.0, ContainerType::Normal);
        manual_team.player_id = Some("team:Duo".into());

        let summary = crate::stats::team([&br_team, &reload_team, &manual_team].into_iter());
        assert_eq!(summary.observed, 1);
        assert_eq!(summary.players[0].player, "Duo");
    }

    #[test]
    fn a_smashed_chest_is_still_an_opened_chest() {
        // A destroyed chest drops loot and rolls the token just like a searched
        // one. It is only excluded from the in-game quest counter, so every
        // total must count it alongside the searched chests.
        let searched = ev("m1", Source::Replay, 5.0, ContainerType::Normal);
        let mut broken = ev("m1", Source::Replay, 12.0, ContainerType::Normal);
        broken.disposition = Disposition::Broken;
        let t = totals([&searched, &broken].into_iter());
        assert_eq!(t.chests, 2, "destroyed chests are opened chests");
        assert_eq!(t.normal, 2);
        assert_eq!(t.broken, 1);
        assert_eq!(t.searched, 1);
        assert_eq!(t.by_type().iter().sum::<u64>(), t.chests);
        assert!(searched.counts_toward_quests());
        assert!(!broken.counts_toward_quests());
    }

    #[test]
    fn totals_split_by_type_and_source() {
        let events = vec![
            ev("m1", Source::Replay, 1.0, ContainerType::Normal),
            ev("m1", Source::Replay, 2.0, ContainerType::Rare),
            ev("m2", Source::Ocr, 1_700_000_000.0, ContainerType::Sprite),
        ];
        let t = totals(events.iter());
        assert_eq!(t.chests, 3);
        assert_eq!(t.normal, 1);
        assert_eq!(t.rare, 1);
        assert_eq!(t.sprite, 1);
        assert_eq!(t.replay, 2);
        assert_eq!(t.replay_source, 2);
        assert_eq!(t.ocr, 1);
        // Only the live row is a session; the two replay rows are not.
        assert_eq!(t.matches, 1);
        // Types partition chests; broken is a disposition inside them, not a
        // fifth slice. The Insights donut relies on this identity.
        assert_eq!(t.by_type().iter().sum::<u64>(), t.chests);
        // Replay rows are match-relative and must not poison the time window.
        assert_eq!(t.first_unix, Some(1_700_000_000));
    }

    #[test]
    fn a_replay_overrules_the_live_rows_of_its_match() {
        // Both sets present: the import record was lost, or the ledger was
        // exported and re-imported. Counting both would double the match.
        let events = vec![
            ev(
                "live-a",
                Source::Ocr,
                1_700_000_000.0,
                ContainerType::Normal,
            ),
            ev(
                "live-a",
                Source::Ocr,
                1_700_000_060.0,
                ContainerType::Normal,
            ),
            ev("live-a", Source::Ocr, 1_700_000_120.0, ContainerType::Rare),
            ev("live-a", Source::Replay, 12.0, ContainerType::Normal),
            ev("live-a", Source::Replay, 30.0, ContainerType::Rare),
            ev(
                "live-b",
                Source::Ocr,
                1_700_001_000.0,
                ContainerType::Normal,
            ),
        ];
        let t = totals(events.iter());
        assert_eq!(
            t.chests, 3,
            "two replay rows plus the other match's live row"
        );
        assert_eq!(t.replay, 2);
        assert_eq!(t.ocr, 1, "the replay's match contributes no live rows");
        assert_eq!(authoritative(&events).len(), 3);
        // The session panel must not show the replaced rows either.
        assert_eq!(session(&events, 1_700_001_100).len(), 1);
        assert_eq!(sessions(&events, 10).len(), 1);
    }

    #[test]
    fn reload_and_blitz_are_counted_apart() {
        let events = vec![
            ev("m", Source::Ocr, 1_700_000_000.0, ContainerType::Normal),
            ev("m", Source::Ocr, 1_700_000_060.0, ContainerType::Normal).in_mode(GameMode::Reload),
            ev("m", Source::Ocr, 1_700_000_120.0, ContainerType::Rare).in_mode(GameMode::Blitz),
        ];
        let t = totals(events.iter());
        assert_eq!(t.chests, 1, "only the battle-royale chest is the goal");
        assert_eq!(t.reload, 1);
        assert_eq!(t.blitz, 1);
        // The type split still partitions the goal total, not the other modes.
        assert_eq!(t.by_type().iter().sum::<u64>(), t.chests);
        // ...and so does the time window the all-time rate divides by.
        assert_eq!(t.first_unix, Some(1_700_000_000));
        assert_eq!(t.last_unix, Some(1_700_000_000));
    }

    #[test]
    fn the_hour_profile_counts_local_hours() {
        let day = 86_400i64;
        let base = 1_700_000_000i64.div_euclid(day) * day;
        let at = |h: i64, m: i64| {
            ev(
                "m",
                Source::Ocr,
                (base + h * 3_600 + m * 60) as f64,
                ContainerType::Normal,
            )
        };
        let events = [at(0, 30), at(0, 45), at(13, 10)];
        let hours = by_hour(&events, 0);
        assert_eq!(hours[0], 2);
        assert_eq!(hours[13], 1);
        assert_eq!(hours.iter().sum::<u64>(), 3);
        // A +2h offset moves the two midnight chests into 02:00.
        let shifted = by_hour(&events, 2 * 3_600);
        assert_eq!(shifted[2], 2);
        assert_eq!(shifted[15], 1);
        assert_eq!(shifted[0], 0);
    }

    #[test]
    fn the_best_day_is_the_busiest_and_ties_go_to_the_newest() {
        let day = 86_400i64;
        let base = 1_700_000_000i64.div_euclid(day) * day;
        let at = |d: i64, i: i64| {
            ev(
                "m",
                Source::Ocr,
                (base + d * day + i * 60) as f64,
                ContainerType::Normal,
            )
        };
        let events = [at(0, 0), at(1, 0), at(1, 1), at(2, 0), at(2, 1)];
        let (start, count) = best_day(&events, 0).unwrap();
        assert_eq!(count, 2);
        assert_eq!(start, base + 2 * day, "a tie goes to the newer day");
        assert_eq!(best_day(&[], 0), None);
    }

    #[test]
    fn rate_is_withheld_until_there_is_a_sample() {
        assert_eq!(per_hour(4, Some(0), Some(100_000)), None);
        assert_eq!(per_hour(10, Some(0), Some(120)), None);
        let r = per_hour(120, Some(0), Some(3_600)).expect("one hour, 120 chests");
        assert!((r - 120.0).abs() < 1e-9);
        assert_eq!(per_hour(10, None, None), None);
    }

    #[test]
    fn session_window_stops_at_a_long_gap() {
        // Live rows are Unix seconds, so the test has to use a real epoch.
        let now = 1_700_000_000i64;
        let events = vec![
            ev("a", Source::Ocr, (now - 60) as f64, ContainerType::Normal),
            ev("b", Source::Ocr, (now - 120) as f64, ContainerType::Normal),
            ev(
                "c",
                Source::Ocr,
                (now - 5_000) as f64,
                ContainerType::Normal,
            ),
        ];
        let s = session(&events, now);
        assert_eq!(s.len(), 2);
    }

    #[test]
    fn a_rejected_row_must_not_count_in_the_session() {
        let mut t = SessionTracker::new(1_000);
        let a = t.open(1_010);
        let b = t.open(1_020);
        assert_eq!(a, b, "same session");
        assert_eq!(t.count(), 0, "open alone does not count");
        t.commit();
        assert_eq!(t.count(), 1);
    }

    #[test]
    fn hourly_buckets_are_oldest_first() {
        let now = 1_700_000_000i64;
        let e = |t: i64| ev("m", Source::Ocr, t as f64, ContainerType::Normal);
        let events = [e(now - 30), e(now - 3_700), e(now - 7_300)];
        assert_eq!(hourly(&events, now, 4), vec![0, 1, 1, 1]);
        // Anything older than the window is outside it, not in bucket zero.
        assert_eq!(hourly(&events, now, 2), vec![1, 1]);
    }

    #[test]
    fn the_session_curve_ends_at_the_count() {
        let from = 1_700_000_000i64;
        let e = |t: i64| ev("m", Source::Ocr, t as f64, ContainerType::Normal);
        let events = [e(from + 10), e(from + 50), e(from + 90)];
        let curve = cumulative(&events, from, from + 100, 5);
        assert_eq!(curve.first(), Some(&0));
        assert_eq!(curve.last(), Some(&3));
        assert!(curve.windows(2).all(|w| w[1] >= w[0]), "never decreases");
    }

    #[test]
    fn a_streak_counts_local_days() {
        let day = 86_400i64;
        let now = 1_700_000_000i64;
        let today = now.div_euclid(day);
        let at = |back: i64| {
            ev(
                "m",
                Source::Ocr,
                ((today - back) * day + 3_600) as f64,
                ContainerType::Normal,
            )
        };
        let events = [at(0), at(1), at(2), at(4)];
        let (current, longest) = day_streak(&events, now, 0);
        assert_eq!((current, longest), (3, 3), "three days, then a gap");
        assert_eq!(since(&events, (today - 1) * day), 2);
    }

    #[test]
    fn daily_buckets_end_today() {
        let day = 86_400i64;
        let now = 1_700_000_000i64;
        let today = now.div_euclid(day);
        let at = |back: i64| {
            ev(
                "m",
                Source::Ocr,
                ((today - back) * day + 3_600) as f64,
                ContainerType::Normal,
            )
        };
        let events = [at(0), at(0), at(2)];
        assert_eq!(daily(&events, now, 0, 4), vec![0, 1, 0, 2]);
        // A one-day window sees only today.
        assert_eq!(daily(&events, now, 0, 1), vec![2]);
    }

    #[test]
    fn the_best_streak_stops_at_a_long_gap() {
        let e = |t: i64| ev("m", Source::Ocr, t as f64, ContainerType::Normal);
        let base = 1_700_000_000i64;
        let events = [
            e(base),
            e(base + 60),
            e(base + 120),
            e(base + 2_000),
            e(base + 2_060),
        ];
        assert_eq!(best_streak(&events), 3);
    }

    #[test]
    fn a_rate_needs_both_chests_and_time() {
        assert!(!rate_trustworthy(4, 600));
        assert!(!rate_trustworthy(40, 9));
        assert!(rate_trustworthy(5, 10));
        assert!(rate_trustworthy(30, 60));
    }

    #[test]
    fn manual_rows_belong_to_the_session() {
        // A chest the user added by hand is still a chest they opened; leaving
        // it out made the session panel read zero while the ledger held dozens.
        let now = 1_700_000_000i64;
        let e = ev(
            "m",
            Source::Manual,
            (now - 30) as f64,
            ContainerType::Normal,
        );
        let events = [e];
        let s = session(&events, now);
        assert_eq!(s.len(), 1);
    }

    #[test]
    fn sessions_roll_over_after_a_gap() {
        let mut t = SessionTracker::new(1_000);
        let first = t.observe(1_010);
        assert_eq!(t.count(), 1);
        let again = t.observe(1_020);
        assert_eq!(first, again);
        assert_eq!(t.count(), 2);
        let later = t.observe(1_020 + SESSION_GAP_SECS + 1);
        assert_ne!(first, later);
        assert_eq!(t.count(), 1);
    }

    #[test]
    fn session_history_groups_rows_and_skips_replay_clocks() {
        let base = 1_700_000_000i64;
        let rows = vec![
            ev("a", Source::Ocr, base as f64, ContainerType::Normal),
            ev("a", Source::Ocr, (base + 60) as f64, ContainerType::Normal),
            ev("a", Source::Ocr, (base + 120) as f64, ContainerType::Rare),
            ev(
                "b",
                Source::Ocr,
                (base + 86_400) as f64,
                ContainerType::Sprite,
            ),
            ev(
                "b",
                Source::Ocr,
                (base + 86_460) as f64,
                ContainerType::Normal,
            ),
            // Replay rows are match-relative seconds, not dates.
            ev("replay", Source::Replay, 12.0, ContainerType::Normal),
        ];
        let got = sessions(&rows, 10);
        assert_eq!(got.len(), 2);
        assert_eq!(got[0].match_id, "b", "newest first");
        assert_eq!(got[0].chests, 2);
        assert_eq!(got[1].match_id, "a");
        assert_eq!(got[1].chests, 3);
        assert_eq!(got[1].minutes, 2);
        assert!(got.iter().all(|s| s.match_id != "replay"));
    }

    #[test]
    fn session_history_is_capped() {
        let base = 1_700_000_000i64;
        let rows: Vec<ChestEvent> = (0..30)
            .map(|i| {
                let mut e = ev(
                    "m",
                    Source::Ocr,
                    (base + i * 3600) as f64,
                    ContainerType::Normal,
                );
                e.match_id = format!("m{i}");
                e
            })
            .collect();
        assert_eq!(sessions(&rows, 5).len(), 5);
    }
}
