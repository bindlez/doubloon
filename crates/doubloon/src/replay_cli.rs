//! `doubloon replay <transcript.json>` — import a finished match.
//!
//! The live counter is a pace signal; this is the correction. One import writes
//! the supersede flags and the replay rows in one synced append, so a replay can
//! never leave a match half-replaced.
//!
//! Imports that would delete rows are refused by default: a transcript whose
//! producer never claimed to finish reading the replay, an empty transcript
//! replacing a match that already has rows, and a team-only/unattributed-only
//! transcript that would remove personal live or replay rows. `--force` is the
//! human override, and the report says when it was used.

use std::path::Path;

use doubloon_core::model::ChestEvent;
use doubloon_core::replay::{Reconciliation, Summary, Transcript};
use doubloon_core::time;
use doubloon_core::Ledger;

use crate::config;

pub fn run(args: &[String]) -> i32 {
    let path = args.iter().filter(|a| !a.starts_with('-')).nth(1);
    let dry = args.iter().any(|a| a == "--dry-run");
    let force = args.iter().any(|a| a == "--force");
    let live = crate::flag(args, "--live-match").map(|s| s.trim().to_string());
    let Some(path) = path else {
        eprintln!("doubloon replay: name the transcript file, e.g. `doubloon replay match.json`");
        return 2;
    };
    match import(Path::new(path), dry, force, live) {
        Ok(text) => {
            println!("{text}");
            0
        }
        Err(e) => {
            eprintln!("doubloon replay: {e}");
            1
        }
    }
}

fn import(path: &Path, dry: bool, force: bool, live: Option<String>) -> Result<String, String> {
    let mut transcript = if force {
        Transcript::read_file_unchecked(path)
    } else {
        Transcript::read_file(path)
    }
    .map_err(|e| e.to_string())?;
    // A producer that recorded the match id is the best source; the flag lets a
    // producer that did not still say which live match this was.
    if let Some(id) = live.filter(|id| !id.is_empty()) {
        transcript.live_match_id = Some(id);
    }

    let paths = config::Paths::discover();
    let mut ledger = Ledger::open(paths.ledger()).map_err(|e| e.to_string())?;
    let live_rows: Vec<ChestEvent> = ledger.events().to_vec();
    // Reconcile before writing: the report and the records come from the same
    // pass, so what is printed is what was decided.
    let (records, report) = transcript.records(&live_rows);
    let warning = transcript.wipe_warning(&report);
    if !force {
        if let Some(warning) = warning.as_deref() {
            return Err(warning.to_string());
        }
    }
    let forced = force && (!transcript.complete || warning.is_some());
    let planned = records.len();
    let applied = if dry {
        0
    } else {
        ledger.append_many(records).map_err(|e| e.to_string())?
    };
    Ok(report_text(
        &transcript,
        &report,
        &transcript.summary(),
        dry,
        forced,
        planned,
        applied,
    ))
}

#[allow(clippy::too_many_arguments)]
fn report_text(
    transcript: &Transcript,
    report: &Reconciliation,
    summary: &Summary,
    dry: bool,
    forced: bool,
    planned: usize,
    applied: usize,
) -> String {
    let mut lines: Vec<String> = Vec::new();
    lines.push(format!(
        "{:<10} {} · {} · {} · {}/h",
        "replay",
        time::format_utc(transcript.started_at),
        time::format_duration(transcript.duration as i64),
        kinds(summary),
        summary.per_hour.round() as i64
    ));
    if !transcript.source.is_empty() {
        lines.push(format!("{:<10} {}", "source", transcript.source));
    }
    if let Some(mode) = &transcript.mode {
        lines.push(format!("{:<10} {mode}", "mode"));
    }
    if summary.team > 0 || summary.unattributed > 0 {
        lines.push(format!(
            "{:<10} {} of {} observed chest(s) are personal",
            "personal", summary.personal, summary.chests
        ));
    }
    if report.replace_replay {
        lines.push(format!(
            "{:<10} {} old replay row(s) will be replaced",
            "replace", report.current_replay
        ));
    }
    if summary.team > 0 {
        let scope = if transcript.game_mode.is_goal() {
            ""
        } else {
            " (all modes; not in the BR team card)"
        };
        lines.push(format!(
            "{:<10} {} observed by squadmates (≥; not in personal totals){scope}",
            "team", summary.team
        ));
    }
    if summary.unattributed > 0 {
        lines.push(format!(
            "{:<10} {} chest(s) are not attributed to you or a squadmate",
            "unattributed", summary.unattributed
        ));
    }
    // Battle royale is the default and needs no line; the other two exist so the
    // report says which counter the rows landed in.
    if !transcript.game_mode.is_goal() {
        lines.push(format!(
            "{:<10} {} (counted apart from the battle-royale goal)",
            "game mode",
            transcript.game_mode.key()
        ));
    }
    if report.live_matches.is_empty() {
        lines.push(format!("{:<10} no live match in this window", "live"));
    } else {
        lines.push(format!(
            "{:<10} {} · {} live row(s) · matched {} · replay-only {} · team-only {} · unattributed-only {} · live-only {} · {}",
            "live",
            report.live_matches.join(", "),
            report.live_rows,
            report.matched,
            report.replay_only,
            report.team_only,
            report.unattributed_only,
            report.live_only,
            if report.named { "named" } else { "by clock" }
        ));
        // Only when there are rows to remove. A seal written for a match the
        // live counter never saw is covered by the record count, and printing
        // "supersede" beside "already imported" reads as if it did something.
        if report.live_rows > 0 {
            lines.push(format!(
                "{:<10} {}",
                "supersede",
                report.live_matches.join(", ")
            ));
        }
        if !report.window_overlap {
            lines.push(format!(
                "{:<10} the named match has no live row inside the replay window — check the clock",
                "warn"
            ));
        }
    }
    if forced {
        lines.push(format!(
            "{:<10} imported with --force; check the transcript before trusting it",
            "forced"
        ));
    }
    let wrote = if dry {
        format!("{planned} record(s) would be written (dry run)")
    } else if applied == 0 && planned > 0 {
        "already imported — nothing changed".to_string()
    } else {
        format!("{applied} record(s)")
    };
    lines.push(format!("{:<10} {wrote}", "wrote"));
    lines.join("\n")
}

/// `3 chests (2 chest · 1 sprite) · 1 broken` — the total first, then only the
/// kinds that occurred, so a match of normal chests stays one short phrase.
/// Broken chests are a disposition, not a kind: counting them inside the
/// parenthesis made a 3-chest match list four things.
fn kinds(s: &Summary) -> String {
    let mut parts: Vec<String> = Vec::new();
    for (name, n) in [
        ("chest", s.normal),
        ("rare", s.rare),
        ("sprite", s.sprite),
        ("unclassified", s.unknown),
    ] {
        if n > 0 {
            parts.push(format!("{n} {name}"));
        }
    }
    let base = if parts.is_empty() {
        "no chests".to_string()
    } else {
        format!("{} chest(s) ({})", s.chests, parts.join(" · "))
    };
    if s.broken > 0 {
        format!("{base} · {} broken", s.broken)
    } else {
        base
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use doubloon_core::model::{ContainerType, Disposition, GameMode, Source};
    use doubloon_core::replay::Chest;

    fn transcript() -> Transcript {
        Transcript {
            version: 1,
            match_id: "replay-1".into(),
            started_at: 1_796_253_292,
            duration: 600.0,
            player: None,
            players: Vec::new(),
            mode: Some("solo".into()),
            game_mode: GameMode::Br,
            source: "test".into(),
            complete: true,
            live_match_id: None,
            chests: vec![
                Chest {
                    time: 10.0,
                    actor: Some("A".into()),
                    kind: ContainerType::Normal,
                    disposition: Disposition::Searched,
                    confidence: 0.0,
                    player: None,
                    team: false,
                    other: false,
                },
                Chest {
                    time: 60.0,
                    actor: Some("B".into()),
                    kind: ContainerType::Sprite,
                    disposition: Disposition::Searched,
                    confidence: 0.0,
                    player: None,
                    team: false,
                    other: false,
                },
            ],
        }
    }

    #[test]
    fn the_report_says_what_it_will_replace() {
        let t = transcript();
        let live = vec![ChestEvent::live(
            "live-a",
            1,
            t.started_at + 11,
            ContainerType::Normal,
        )];
        let (records, report) = t.records(&live);
        let text = report_text(
            &t,
            &report,
            &t.summary(),
            false,
            false,
            records.len(),
            records.len(),
        );
        assert!(text.contains("2 chest(s) (1 chest · 1 sprite)"), "{text}");
        assert!(text.contains("supersede"), "{text}");
        assert!(text.contains("live-a"), "{text}");
        assert!(text.contains("by clock"), "{text}");
        assert!(text.contains("3 record(s)"), "{text}");
        assert!(text.contains("solo"), "{text}");
        assert!(!text.contains("warn"), "{text}");
    }

    #[test]
    fn a_named_match_that_does_not_fit_the_clock_is_flagged() {
        let mut t = transcript();
        t.live_match_id = Some("live-named".into());
        // Live rows for the named match, but an hour away from the window.
        let live = vec![ChestEvent::live(
            "live-named",
            1,
            t.started_at + 3_600,
            ContainerType::Normal,
        )];
        let (_, report) = t.records(&live);
        let text = report_text(&t, &report, &t.summary(), false, false, 3, 3);
        assert!(text.contains("named"), "{text}");
        assert!(text.contains("check the clock"), "{text}");
    }

    #[test]
    fn a_dry_run_and_a_second_import_say_so() {
        let t = transcript();
        let (records, report) = t.records(&[]);
        let dry = report_text(&t, &report, &t.summary(), true, false, records.len(), 0);
        assert!(dry.contains("would be written"), "{dry}");
        assert!(dry.contains("no live match"), "{dry}");

        let again = report_text(&t, &report, &t.summary(), false, false, records.len(), 0);
        assert!(again.contains("already imported"), "{again}");
    }

    #[test]
    fn rows_and_reports_agree_on_the_source() {
        let t = transcript();
        let rows = t.events();
        assert!(rows.iter().all(|e| e.source == Source::Replay));
    }
}
