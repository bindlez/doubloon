//! Capture-session SDK: turn a Study recording into development artefacts.
//!
//! Study writes the raw truth — every OCR pass, the frames that settled, chest
//! crops and its own small index. This module folds a directory of those files
//! into the things a developer actually uses:
//!
//! * `session.json` — a machine-readable summary;
//! * `dataset.jsonl` — one normalised row per scan, labels and boxes included;
//! * `fixtures.json` — one entry per unique meaningful screen, ready to become
//!   a parser regression case;
//! * `report.md` — what the OCR saw, in tables a human can scan;
//! * `gallery.html` — saved frames with every OCR box and the proposed chest
//!   region drawn on top.
//!
//! It only reads. Nothing here captures the screen or writes to the ledger, and
//! the input can be any directory with a `scans.jsonl` (a Study session, a
//! copied archive, or a hand-built fixture).

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use doubloon_core::scan;
use serde::Serialize;
use serde_json::{json, Value};

#[derive(Clone, Debug, Default, Serialize)]
pub struct Summary {
    pub session: String,
    pub scans: usize,
    pub saved_frames: usize,
    pub chests: usize,
    pub quests: usize,
    pub pass_readings: usize,
    pub cosmetics: usize,
    pub menus: usize,
    pub unique_screens: usize,
    pub lines: usize,
    pub malformed: usize,
    pub first_at: Option<i64>,
    pub last_at: Option<i64>,
    pub duration_s: i64,
    pub ocr_ms_p50: u32,
    pub ocr_ms_p95: u32,
    pub ocr_ms_max: u32,
    pub chest_confidence_min: Option<u32>,
    pub chest_confidence_max: Option<u32>,
}

#[derive(Debug)]
pub struct Bundle {
    pub dir: PathBuf,
    pub out: PathBuf,
    pub summary: Summary,
    pub session: PathBuf,
    pub dataset: PathBuf,
    pub fixtures: PathBuf,
    pub report: PathBuf,
    pub gallery: PathBuf,
}

#[derive(Clone, Debug)]
struct ScanRow {
    at: i64,
    iso: String,
    ms: u32,
    text: String,
    frame: Value,
    saved: String,
    lines: Value,
    labels: Value,
    fingerprint: String,
}

impl ScanRow {
    fn json(&self) -> Value {
        json!({
            "at": self.at,
            "iso": self.iso,
            "ms": self.ms,
            "frame": self.saved,
            "frame_size": self.frame,
            "fingerprint": self.fingerprint,
            "lines": self.lines,
            "text": self.text,
            "labels": self.labels,
        })
    }
}

struct Analysis {
    summary: Summary,
    rows: Vec<ScanRow>,
    fixtures: Vec<Value>,
    chests: Vec<Value>,
    passes: Vec<Value>,
    quests: Vec<Value>,
    menus: Vec<Value>,
}

struct Unique {
    first_at: i64,
    last_at: i64,
    scans: usize,
    best: ScanRow,
    best_rank: u8,
    /// The words, not the pixels. OCR reads the same HUD with one or two wrong
    /// letters per pass; exact text turns one screen into fifty fixtures.
    tokens: BTreeSet<String>,
}

/// Read a session and return its summary without writing anything.
pub fn summarize(dir: &Path) -> Result<Summary, String> {
    Ok(read_session(dir)?.summary)
}

/// Fold a session into `out` and return the paths that were written.
pub fn write_bundle(dir: &Path, out: &Path) -> Result<Bundle, String> {
    let analysis = read_session(dir)?;
    std::fs::create_dir_all(out).map_err(|e| format!("creating {}: {e}", out.display()))?;

    let mut dataset = String::new();
    for row in &analysis.rows {
        dataset.push_str(
            &serde_json::to_string(&row.json()).map_err(|e| format!("serialising a scan: {e}"))?,
        );
        dataset.push('\n');
    }
    let dataset_path = out.join("dataset.jsonl");
    std::fs::write(&dataset_path, dataset)
        .map_err(|e| format!("writing {}: {e}", dataset_path.display()))?;

    let fixtures_path = out.join("fixtures.json");
    std::fs::write(
        &fixtures_path,
        serde_json::to_vec_pretty(&analysis.fixtures)
            .map_err(|e| format!("serialising fixtures: {e}"))?,
    )
    .map_err(|e| format!("writing {}: {e}", fixtures_path.display()))?;

    let session_path = out.join("session.json");
    std::fs::write(
        &session_path,
        serde_json::to_vec_pretty(&analysis.summary)
            .map_err(|e| format!("serialising the summary: {e}"))?,
    )
    .map_err(|e| format!("writing {}: {e}", session_path.display()))?;

    let report_path = out.join("report.md");
    std::fs::write(&report_path, report(&analysis))
        .map_err(|e| format!("writing {}: {e}", report_path.display()))?;

    let gallery_path = out.join("gallery.html");
    std::fs::write(&gallery_path, gallery(dir, &analysis))
        .map_err(|e| format!("writing {}: {e}", gallery_path.display()))?;

    Ok(Bundle {
        dir: dir.to_path_buf(),
        out: out.to_path_buf(),
        summary: analysis.summary,
        session: session_path,
        dataset: dataset_path,
        fixtures: fixtures_path,
        report: report_path,
        gallery: gallery_path,
    })
}

/// The newest session under a captures root, or the root itself when it holds
/// a legacy flat recording. A session is any directory with `scans.jsonl`.
pub fn latest_session(root: &Path) -> Option<PathBuf> {
    let mut best: Option<(std::time::SystemTime, PathBuf)> = None;
    let mut consider = |stamp: std::time::SystemTime, path: PathBuf| {
        if best.as_ref().map(|(t, _)| stamp > *t).unwrap_or(true) {
            best = Some((stamp, path));
        }
    };
    // A legacy flat recording and named session folders can coexist. Whichever
    // was touched last is the session the command means.
    if root.join("scans.jsonl").is_file() {
        let stamp = std::fs::metadata(root.join("scans.jsonl"))
            .and_then(|m| m.modified())
            .unwrap_or(std::time::UNIX_EPOCH);
        consider(stamp, root.to_path_buf());
    }
    let entries = std::fs::read_dir(root).ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() || !path.join("scans.jsonl").is_file() {
            continue;
        }
        let stamp = entry
            .metadata()
            .and_then(|m| m.modified())
            .unwrap_or(std::time::UNIX_EPOCH);
        consider(stamp, path);
    }
    best.map(|(_, path)| path)
}

fn read_session(dir: &Path) -> Result<Analysis, String> {
    let scans_path = dir.join("scans.jsonl");
    if !scans_path.is_file() {
        return Err(format!(
            "{} has no scans.jsonl — record a session with `doubloon capture` first",
            dir.display()
        ));
    }
    let (values, malformed) = read_jsonl(&scans_path)?;
    let mut rows: Vec<ScanRow> = Vec::new();
    let mut chests: Vec<Value> = Vec::new();
    let mut passes: Vec<Value> = Vec::new();
    let mut quests: Vec<Value> = Vec::new();
    let mut menus: Vec<Value> = Vec::new();
    let mut unique: Vec<Unique> = Vec::new();
    let mut ms_values: Vec<u32> = Vec::new();
    let mut confidences: Vec<u32> = Vec::new();
    let mut first_at: Option<i64> = None;
    let mut last_at: Option<i64> = None;
    let mut total_lines = 0usize;
    let mut saved_frames = 0usize;
    let mut cosmetics = 0usize;

    for value in &values {
        let at = value.get("at").and_then(Value::as_i64).unwrap_or(0);
        let iso = value
            .get("iso")
            .and_then(Value::as_str)
            .map(str::to_string)
            .unwrap_or_else(|| at.to_string());
        let ms = value
            .get("ms")
            .and_then(Value::as_u64)
            .unwrap_or(0)
            .min(u32::MAX as u64) as u32;
        let text = value
            .get("text")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        let frame = value.get("frame").cloned().unwrap_or(Value::Null);
        let saved = value
            .get("saved")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        let lines = value
            .get("lines")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let labels = labels_of(value);

        total_lines += lines.len();
        if !saved.is_empty() {
            saved_frames += 1;
        }
        ms_values.push(ms);
        if at > 0 {
            first_at = Some(first_at.map_or(at, |t| t.min(at)));
            last_at = Some(last_at.map_or(at, |t| t.max(at)));
        }

        if let Some(chest) = labels.get("chest").filter(|c| c.is_object()) {
            let confidence = chest
                .get("confidence")
                .and_then(Value::as_u64)
                .unwrap_or(0)
                .min(100) as u32;
            confidences.push(confidence);
            chests.push(json!({
                "at": at,
                "iso": iso,
                "frame": saved,
                "text": chest.get("text").cloned().unwrap_or(Value::Null),
                "confidence": confidence,
                "box": chest.get("box").cloned().unwrap_or(Value::Null),
                "roi": chest.get("roi").cloned().unwrap_or(Value::Null),
            }));
        }
        if let Some(items) = labels.get("passes").and_then(Value::as_array) {
            for p in items {
                passes.push(json!({
                    "at": at,
                    "iso": iso,
                    "frame": saved,
                    "reading": p,
                }));
            }
        }
        for group in labels
            .get("quests")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let title = group.get("title").cloned().unwrap_or(Value::Null);
            for q in group
                .get("quests")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                quests.push(json!({
                    "at": at,
                    "iso": iso,
                    "frame": saved,
                    "group": title,
                    "quest": q,
                }));
            }
        }
        if let Some(items) = labels.get("cosmetics").and_then(Value::as_array) {
            cosmetics += items.len();
        }
        if let Some(menu) = labels.get("menu").filter(|m| m.is_object()) {
            menus.push(json!({
                "at": at,
                "iso": iso,
                "frame": saved,
                "menu": menu,
            }));
        }

        let row = ScanRow {
            at,
            iso,
            ms,
            text,
            frame,
            saved,
            lines: Value::Array(lines),
            labels: labels.clone(),
            fingerprint: fingerprint(value.get("text").and_then(Value::as_str).unwrap_or("")),
        };
        let useful = row.labels["chest"].is_object()
            || !row.saved.is_empty()
            || row.labels["menu"].is_object()
            || count_quests(&row.labels) > 0
            || row.labels["passes"]
                .as_array()
                .map(|a| !a.is_empty())
                .unwrap_or(false);
        if useful {
            let rank = sample_rank(&row);
            let tokens = screen_tokens(&row.text);
            let closest = unique
                .iter()
                .enumerate()
                .map(|(index, item)| (index, jaccard(&tokens, &item.tokens)))
                .max_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));
            if let Some((index, _)) = closest.filter(|(_, score)| *score >= 0.72) {
                let entry = &mut unique[index];
                entry.first_at = entry.first_at.min(at);
                entry.last_at = entry.last_at.max(at);
                entry.scans += 1;
                if rank >= entry.best_rank {
                    entry.best = row.clone();
                    entry.best_rank = rank;
                }
            } else {
                unique.push(Unique {
                    first_at: at,
                    last_at: at,
                    scans: 1,
                    best: row.clone(),
                    best_rank: rank,
                    tokens,
                });
            }
        }
        rows.push(row);
    }

    ms_values.sort_unstable();
    confidences.sort_unstable();
    // The same quest seen in twenty passes is one reading with twenty
    // observations, not twenty rows a developer has to read past.
    let quests = dedupe_rows(quests, quest_key);
    let passes = dedupe_rows(passes, pass_key);
    let menus = dedupe_rows(menus, menu_key);
    let mut unique_list: Vec<Unique> = unique;
    unique_list.sort_by_key(|u| u.first_at);
    let mut fixtures = Vec::with_capacity(unique_list.len());
    for (index, item) in unique_list.into_iter().enumerate() {
        fixtures.push(json!({
            "id": format!("screen-{:03}", index + 1),
            "fingerprint": item.best.fingerprint,
            "at": item.first_at,
            "iso": item.best.iso,
            "last_at": item.last_at,
            "scans": item.scans,
            "frame": item.best.saved,
            "frame_size": item.best.frame,
            "text": item.best.text,
            "lines": item.best.lines,
            "labels": item.best.labels,
        }));
    }

    let first = first_at;
    let last = last_at;
    let summary = Summary {
        session: dir
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("captures")
            .to_string(),
        scans: rows.len(),
        saved_frames,
        chests: chests.len(),
        quests: quests.len(),
        pass_readings: passes.len(),
        cosmetics,
        menus: menus.len(),
        unique_screens: fixtures.len(),
        lines: total_lines,
        malformed,
        first_at,
        last_at,
        duration_s: match (first, last) {
            (Some(a), Some(b)) => (b - a).max(0),
            _ => 0,
        },
        ocr_ms_p50: percentile(&ms_values, 0.50),
        ocr_ms_p95: percentile(&ms_values, 0.95),
        ocr_ms_max: ms_values.last().copied().unwrap_or(0),
        chest_confidence_min: confidences.first().copied(),
        chest_confidence_max: confidences.last().copied(),
    };

    Ok(Analysis {
        summary,
        rows,
        fixtures,
        chests,
        passes,
        quests,
        menus,
    })
}

fn labels_of(value: &Value) -> Value {
    let text = value.get("text").and_then(Value::as_str).unwrap_or("");
    let passes: Vec<Value> = scan::read_pass_screen(text)
        .iter()
        .map(|r| {
            json!({
                "id": r.id,
                "label": r.label,
                "level": r.level,
                "target": r.target,
                "evidence": r.evidence,
            })
        })
        .collect();
    json!({
        "chest": value.get("chest").cloned().unwrap_or(Value::Null),
        "passes": passes,
        "quests": value.get("quests").cloned().unwrap_or_else(|| json!([])),
        "cosmetics": value.get("cosmetics").cloned().unwrap_or_else(|| json!([])),
        "menu": value.get("menu").cloned().unwrap_or(Value::Null),
    })
}

fn count_quests(labels: &Value) -> usize {
    labels["quests"]
        .as_array()
        .map(|groups| {
            groups
                .iter()
                .map(|g| g["quests"].as_array().map_or(0, Vec::len))
                .sum()
        })
        .unwrap_or(0)
}

fn sample_rank(row: &ScanRow) -> u8 {
    let chest = u8::from(row.labels["chest"].is_object()) * 4;
    let saved = u8::from(!row.saved.is_empty()) * 2;
    let labelled = u8::from(
        row.labels["menu"].is_object()
            || count_quests(&row.labels) > 0
            || row.labels["passes"]
                .as_array()
                .map(|a| !a.is_empty())
                .unwrap_or(false),
    );
    chest + saved + labelled
}

fn screen_tokens(text: &str) -> BTreeSet<String> {
    let mut tokens = BTreeSet::new();
    for word in text
        .chars()
        .filter(|c| c.is_alphabetic() || c.is_whitespace())
        .collect::<String>()
        .split_whitespace()
    {
        let word = word.to_lowercase();
        if word.chars().count() >= 3 {
            tokens.insert(word);
        }
    }
    if tokens.is_empty() {
        tokens.insert(format!("raw-{}", fingerprint(text)));
    }
    tokens
}

fn jaccard(a: &BTreeSet<String>, b: &BTreeSet<String>) -> f64 {
    if a.is_empty() && b.is_empty() {
        return 1.0;
    }
    let intersection = a.intersection(b).count() as f64;
    let union = a.union(b).count() as f64;
    intersection / union
}

fn dedupe_rows(rows: Vec<Value>, key: impl Fn(&Value) -> String) -> Vec<Value> {
    let mut by_key: BTreeMap<String, Value> = BTreeMap::new();
    for row in rows {
        let key = key(&row);
        if let Some(existing) = by_key.get_mut(&key) {
            let seen = existing["observations"].as_u64().unwrap_or(1) + 1;
            existing["observations"] = json!(seen);
            existing["last_at"] = row["at"].clone();
        } else {
            let mut row = row;
            row["observations"] = json!(1);
            row["last_at"] = row["at"].clone();
            by_key.insert(key, row);
        }
    }
    let mut rows: Vec<Value> = by_key.into_values().collect();
    rows.sort_by_key(|row| row["at"].as_i64().unwrap_or(0));
    rows
}

fn quest_key(row: &Value) -> String {
    let quest = &row["quest"];
    let progress = quest["progress"]
        .as_array()
        .filter(|p| p.len() == 2)
        .map(|p| {
            format!(
                "{}/{}",
                p[0].as_u64().unwrap_or(0),
                p[1].as_u64().unwrap_or(0)
            )
        })
        .unwrap_or_default();
    let xp = quest["xp"]
        .as_u64()
        .map(|n| n.to_string())
        .unwrap_or_default();
    let group = norm_key(row["group"].as_str().unwrap_or(""));
    if progress.is_empty() && xp.is_empty() {
        format!("{group}|{}", norm_key(quest["text"].as_str().unwrap_or("")))
    } else {
        format!("{group}|{progress}|{xp}")
    }
}

fn pass_key(row: &Value) -> String {
    let reading = &row["reading"];
    format!(
        "{}|{}|{}",
        reading["id"].as_str().unwrap_or(""),
        reading["level"].as_u64().unwrap_or(0),
        reading["target"].as_u64().unwrap_or(0)
    )
}

fn menu_key(row: &Value) -> String {
    let menu = &row["menu"];
    format!(
        "{}|{}|{}",
        menu["kind"].as_str().unwrap_or(""),
        menu["tab"].as_str().unwrap_or(""),
        norm_key(menu["selected"]["name"].as_str().unwrap_or(""))
    )
}

fn norm_key(text: &str) -> String {
    text.chars()
        .filter(|c| c.is_alphanumeric())
        .collect::<String>()
        .to_lowercase()
}

fn read_jsonl(path: &Path) -> Result<(Vec<Value>, usize), String> {
    let text =
        std::fs::read_to_string(path).map_err(|e| format!("reading {}: {e}", path.display()))?;
    let mut values = Vec::new();
    let mut malformed = 0usize;
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        match serde_json::from_str::<Value>(line) {
            Ok(value) => values.push(value),
            Err(_) => malformed += 1,
        }
    }
    Ok((values, malformed))
}

fn percentile(sorted: &[u32], p: f64) -> u32 {
    if sorted.is_empty() {
        return 0;
    }
    let index = (((sorted.len() - 1) as f64) * p).round() as usize;
    sorted[index.min(sorted.len() - 1)]
}

fn fingerprint(text: &str) -> String {
    let normalised = text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
        .to_lowercase();
    format!("{:016x}", fnv(normalised.as_bytes()))
}

fn fnv(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in bytes {
        hash ^= *byte as u64;
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

fn duration(seconds: i64) -> String {
    let hours = seconds / 3_600;
    let minutes = (seconds % 3_600) / 60;
    let secs = seconds % 60;
    if hours > 0 {
        format!("{hours}h {minutes:02}m")
    } else if minutes > 0 {
        format!("{minutes}m {secs:02}s")
    } else {
        format!("{secs}s")
    }
}

fn report(analysis: &Analysis) -> String {
    let s = &analysis.summary;
    let mut out = String::new();
    let _ = writeln!(out, "# Capture session `{}`", s.session);
    let _ = writeln!(out);
    let _ = writeln!(
        out,
        "Recorded from the Fortnite window only. Generated {}.",
        doubloon_core::time::format_utc(doubloon_core::time::now_unix())
    );
    let _ = writeln!(out);
    let _ = writeln!(out, "| | |");
    let _ = writeln!(out, "| --- | --- |");
    let _ = writeln!(out, "| Duration | {} |", duration(s.duration_s));
    let _ = writeln!(out, "| OCR scans | {} |", s.scans);
    let _ = writeln!(out, "| Saved frames | {} |", s.saved_frames);
    let _ = writeln!(out, "| Unique meaningful screens | {} |", s.unique_screens);
    let _ = writeln!(out, "| OCR lines seen | {} |", s.lines);
    let _ = writeln!(
        out,
        "| OCR latency | p50 {} ms · p95 {} ms · max {} ms |",
        s.ocr_ms_p50, s.ocr_ms_p95, s.ocr_ms_max
    );
    let _ = writeln!(
        out,
        "| Chest pop-ups | {}{} |",
        s.chests,
        match (s.chest_confidence_min, s.chest_confidence_max) {
            (Some(lo), Some(hi)) => format!(" · confidence {lo}–{hi}%"),
            _ => String::new(),
        }
    );
    let _ = writeln!(
        out,
        "| Pass readings · quests · menus | {} · {} · {} |",
        s.pass_readings, s.quests, s.menus
    );
    let _ = writeln!(out, "| Cosmetic candidates | {} |", s.cosmetics);
    if s.malformed > 0 {
        let _ = writeln!(out, "| Malformed scan lines skipped | {} |", s.malformed);
    }
    let _ = writeln!(out);

    if section_start(&mut out, "Chest pop-ups", analysis.chests.len(), 30) {
        let _ = writeln!(out, "| Time | Confidence | Text | Frame |");
        let _ = writeln!(out, "| --- | --- | --- | --- |");
    }
    for chest in analysis.chests.iter().take(30) {
        let _ = writeln!(
            out,
            "| {} | {}% | {} | {} |",
            md_cell(chest["iso"].as_str().unwrap_or("")),
            chest["confidence"].as_u64().unwrap_or(0),
            md_cell(chest["text"].as_str().unwrap_or("")),
            md_cell(chest["frame"].as_str().unwrap_or("")),
        );
    }

    if section_start(&mut out, "Pass readings", analysis.passes.len(), 20) {
        let _ = writeln!(out, "| Time | Pass | Level | Target | Evidence | Seen |");
        let _ = writeln!(out, "| --- | --- | --- | --- | --- | --- |");
    }
    for pass in analysis.passes.iter().take(20) {
        let r = &pass["reading"];
        let _ = writeln!(
            out,
            "| {} | {} | {} | {} | {} | {} |",
            md_cell(pass["iso"].as_str().unwrap_or("")),
            md_cell(
                r["label"]
                    .as_str()
                    .unwrap_or(r["id"].as_str().unwrap_or(""))
            ),
            r["level"]
                .as_u64()
                .map(|n| n.to_string())
                .unwrap_or_else(|| "—".into()),
            r["target"]
                .as_u64()
                .map(|n| n.to_string())
                .unwrap_or_else(|| "—".into()),
            md_cell(r["evidence"].as_str().unwrap_or("")),
            pass["observations"].as_u64().unwrap_or(1),
        );
    }

    if section_start(&mut out, "Quest readings", analysis.quests.len(), 30) {
        let _ = writeln!(out, "| Time | Group | Quest | Progress | XP | Seen |");
        let _ = writeln!(out, "| --- | --- | --- | --- | --- | --- |");
    }
    for quest in analysis.quests.iter().take(30) {
        let q = &quest["quest"];
        let progress = q["progress"]
            .as_array()
            .filter(|p| p.len() == 2)
            .map(|p| {
                format!(
                    "{} / {}",
                    p[0].as_u64().unwrap_or(0),
                    p[1].as_u64().unwrap_or(0)
                )
            })
            .unwrap_or_else(|| "—".into());
        let _ = writeln!(
            out,
            "| {} | {} | {} | {} | {} | {} |",
            md_cell(quest["iso"].as_str().unwrap_or("")),
            md_cell(quest["group"].as_str().unwrap_or("")),
            md_cell(q["text"].as_str().unwrap_or("")),
            progress,
            q["xp"]
                .as_u64()
                .map(|xp| format!("{xp} XP"))
                .unwrap_or_else(|| "—".into()),
            quest["observations"].as_u64().unwrap_or(1),
        );
    }

    if section_start(&mut out, "Menu detections", analysis.menus.len(), 20) {
        let _ = writeln!(out, "| Time | Screen | Frame | Seen |");
        let _ = writeln!(out, "| --- | --- | --- | --- |");
    }
    for menu in analysis.menus.iter().take(20) {
        let m = &menu["menu"];
        let label = format!(
            "{}{}{}",
            m["kind"].as_str().unwrap_or("menu"),
            m["tab"]
                .as_str()
                .filter(|t| !t.is_empty())
                .map(|t| format!(" · {t}"))
                .unwrap_or_default(),
            m["selected"]["name"]
                .as_str()
                .map(|n| format!(" · {n}"))
                .unwrap_or_default()
        );
        let _ = writeln!(
            out,
            "| {} | {} | {} | {} |",
            md_cell(menu["iso"].as_str().unwrap_or("")),
            md_cell(&label),
            md_cell(menu["frame"].as_str().unwrap_or("")),
            menu["observations"].as_u64().unwrap_or(1),
        );
    }

    let _ = writeln!(out, "## Screen inventory");
    let _ = writeln!(out);
    let _ = writeln!(out, "| ID | Time | Scans | Frame | Labels |");
    let _ = writeln!(out, "| --- | --- | --- | --- | --- |");
    for fixture in analysis.fixtures.iter().take(40) {
        let labels = fixture_labels(&fixture["labels"]);
        let _ = writeln!(
            out,
            "| {} | {} | {} | {} | {} |",
            md_cell(fixture["id"].as_str().unwrap_or("")),
            md_cell(fixture["iso"].as_str().unwrap_or("")),
            fixture["scans"].as_u64().unwrap_or(0),
            md_cell(fixture["frame"].as_str().unwrap_or("")),
            md_cell(&labels),
        );
    }
    if analysis.fixtures.len() > 40 {
        let _ = writeln!(
            out,
            "\n_{} more screens are in `fixtures.json`._",
            analysis.fixtures.len() - 40
        );
    }
    let _ = writeln!(out);
    let _ = writeln!(out, "## For development");
    let _ = writeln!(out);
    let _ = writeln!(
        out,
        "- `dataset.jsonl` — one row per OCR pass: text, boxes, parsed labels and frame."
    );
    let _ = writeln!(
        out,
        "- `fixtures.json` — one entry per unique screen; the best sample for a parser test."
    );
    let _ = writeln!(
        out,
        "- `gallery.html` — saved frames with every OCR box and the proposed chest ROI."
    );
    let _ = writeln!(
        out,
        "- `session.json` — the numbers above, machine-readable."
    );
    let _ = writeln!(out);
    let _ = writeln!(
        out,
        "Nothing in this bundle changes the ledger. Applying a reading stays a separate, explicit step."
    );
    out
}

fn section_start(out: &mut String, title: &str, total: usize, cap: usize) -> bool {
    let _ = writeln!(out, "## {title}");
    let _ = writeln!(out);
    if total == 0 {
        let _ = writeln!(out, "_None in this session._");
        let _ = writeln!(out);
        return false;
    }
    if total > cap {
        let _ = writeln!(out, "_Showing the first {cap} of {total}._");
        let _ = writeln!(out);
    }
    true
}

fn fixture_labels(labels: &Value) -> String {
    let mut parts = Vec::new();
    if labels["chest"].is_object() {
        parts.push("chest".to_string());
    }
    if let Some(passes) = labels["passes"].as_array() {
        for p in passes {
            parts.push(format!(
                "{} {}",
                p["label"]
                    .as_str()
                    .or_else(|| p["id"].as_str())
                    .unwrap_or("pass"),
                p["level"]
                    .as_u64()
                    .map(|n| n.to_string())
                    .unwrap_or_else(|| "?".into())
            ));
        }
    }
    let quests = count_quests(labels);
    if quests > 0 {
        parts.push(format!(
            "{quests} quest{}",
            if quests == 1 { "" } else { "s" }
        ));
    }
    if labels["menu"].is_object() {
        parts.push(format!(
            "{} menu",
            labels["menu"]["kind"].as_str().unwrap_or("a")
        ));
    }
    if let Some(items) = labels["cosmetics"].as_array() {
        if !items.is_empty() {
            parts.push(format!("{} cosmetics", items.len()));
        }
    }
    if parts.is_empty() {
        "—".to_string()
    } else {
        parts.join(", ")
    }
}

fn md_cell(text: &str) -> String {
    text.replace('|', "\\|").replace('\n', " ")
}

fn esc(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

fn gallery(dir: &Path, analysis: &Analysis) -> String {
    let s = &analysis.summary;
    let mut out = String::new();
    let _ = writeln!(
        out,
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\">\
         <meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">\
         <title>Capture session {}</title>",
        esc(&s.session)
    );
    out.push_str(
        "<style>\
         :root{color-scheme:dark;--bg:#08111e;--panel:#0d1a2b;--line:#24374c;--ink:#e6edf5;--dim:#8fa3b8;--gold:#f2c14e}\
         *{box-sizing:border-box}body{margin:0;background:var(--bg);color:var(--ink);font:14px/1.45 system-ui,sans-serif}\
         header{padding:28px 28px 10px}h1{margin:0 0 6px;font-size:24px}header p{margin:0;color:var(--dim)}\
         main{display:grid;grid-template-columns:repeat(auto-fill,minmax(420px,1fr));gap:18px;padding:18px 28px 40px}\
         figure{margin:0;background:var(--panel);border:1px solid var(--line);border-radius:12px;overflow:hidden}\
         .shot{position:relative;background:#04080e;line-height:0}.shot img{width:100%;height:auto;display:block}\
         .box{position:absolute;border:1px solid rgba(143,163,184,.55);border-radius:2px;pointer-events:none}\
         .box.chest{border:2px solid var(--gold);box-shadow:0 0 0 2px rgba(242,193,78,.18)}\
         .box.roi{border:2px dashed #5ec8d8;box-shadow:none}\
         figcaption{padding:10px 12px;color:var(--dim);font:12px/1.4 ui-monospace,monospace}\
         figcaption b{color:var(--ink)}.tag{display:inline-block;margin-right:8px;color:var(--gold)}\
         @media(max-width:560px){main{grid-template-columns:1fr;padding:14px}}\
         </style></head><body><header>",
    );
    let _ = writeln!(
        out,
        "<h1>Capture session <span style=\"color:var(--gold)\">{}</span></h1>\
         <p>{} scans · {} saved frames · {} chests · {} unique screens · OCR p50 {} ms</p>\
         <p>Only the Fortnite window is captured. Gold = chest box; dashed = proposed live ROI.</p></header><main>",
        esc(&s.session),
        s.scans,
        s.saved_frames,
        s.chests,
        s.unique_screens,
        s.ocr_ms_p50
    );
    let mut shown = 0usize;
    for row in &analysis.rows {
        if row.saved.is_empty() {
            continue;
        }
        let name = Path::new(&row.saved)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(&row.saved);
        if !dir.join(name).is_file() {
            continue;
        }
        shown += 1;
        let _ = writeln!(
            out,
            "<figure><div class=\"shot\"><img src=\"{}\" loading=\"lazy\" alt=\"OCR frame from {}\">{}</div>\
             <figcaption><b>{}</b><br>{} lines · {} ms<br><span class=\"tag\">chest: {}</span>\
             <span class=\"tag\">quests: {}</span><span class=\"tag\">passes: {}</span>\
             <span class=\"tag\">menu: {}</span></figcaption></figure>",
            esc(name),
            esc(&row.iso),
            boxes_html(&row.lines, &row.labels, &row.frame),
            esc(&row.iso),
            row.lines.as_array().map_or(0, Vec::len),
            row.ms,
            esc(
                row.labels["chest"]["text"]
                    .as_str()
                    .unwrap_or(if row.labels["chest"].is_object() { "yes" } else { "—" })
            ),
            count_quests(&row.labels),
            row.labels["passes"].as_array().map_or(0, Vec::len),
            esc(row.labels["menu"]["kind"].as_str().unwrap_or("—")),
        );
    }
    if shown == 0 {
        let _ = writeln!(
            out,
            "<figure><figcaption>No saved frames in this session. Run it during a match or a menu, then rebuild the bundle.</figcaption></figure>"
        );
    }
    out.push_str("</main></body></html>\n");
    out
}

fn boxes_html(lines: &Value, labels: &Value, frame: &Value) -> String {
    let width = frame["w"].as_f64().unwrap_or(0.0);
    let height = frame["h"].as_f64().unwrap_or(0.0);
    if width <= 0.0 || height <= 0.0 {
        return String::new();
    }
    let mut out = String::new();
    if let Some(lines) = lines.as_array() {
        for line in lines {
            let (x, y, w, h) = box_of(line);
            if w <= 0.0 || h <= 0.0 {
                continue;
            }
            let _ = write!(
                out,
                "<span class=\"box\" style=\"left:{:.3}%;top:{:.3}%;width:{:.3}%;height:{:.3}%\" title=\"{}\"></span>",
                x / width * 100.0,
                y / height * 100.0,
                w / width * 100.0,
                h / height * 100.0,
                esc(line["text"].as_str().unwrap_or(""))
            );
        }
    }
    if let Some(chest) = labels.get("chest").filter(|c| c.is_object()) {
        if let Some(rect) = chest.get("box") {
            let (x, y, w, h) = box_of(rect);
            if w > 0.0 && h > 0.0 {
                let _ = write!(
                    out,
                    "<span class=\"box chest\" style=\"left:{:.3}%;top:{:.3}%;width:{:.3}%;height:{:.3}%\" title=\"chest: {}\"></span>",
                    x / width * 100.0,
                    y / height * 100.0,
                    w / width * 100.0,
                    h / height * 100.0,
                    esc(chest["text"].as_str().unwrap_or(""))
                );
            }
        }
        if let Some(roi) = chest.get("roi").filter(|r| r.is_object()) {
            let (x, y, w, h) = (
                roi["x"].as_f64().unwrap_or(0.0),
                roi["y"].as_f64().unwrap_or(0.0),
                roi["w"].as_f64().unwrap_or(0.0),
                roi["h"].as_f64().unwrap_or(0.0),
            );
            if w > 0.0 && h > 0.0 {
                let _ = write!(
                    out,
                    "<span class=\"box roi\" style=\"left:{:.3}%;top:{:.3}%;width:{:.3}%;height:{:.3}%\" title=\"proposed live region\"></span>",
                    x * 100.0,
                    y * 100.0,
                    w * 100.0,
                    h * 100.0
                );
            }
        }
    }
    out
}

fn box_of(value: &Value) -> (f64, f64, f64, f64) {
    (
        value["x"].as_f64().unwrap_or(0.0),
        value["y"].as_f64().unwrap_or(0.0),
        value["w"].as_f64().unwrap_or(0.0),
        value["h"].as_f64().unwrap_or(0.0),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!(
            "doubloon-captures-{tag}-{}-{nanos}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn sample_session(dir: &Path) {
        let scans = [
            json!({
                "at": 100, "iso": "2026-12-03T20:00:00Z", "frame": {"w": 1000, "h": 500},
                "ms": 40, "saved": "scan-a.bmp",
                "text": "BATTLE PASS\nLEVEL 42",
                "lines": [{"text": "BATTLE PASS", "x": 10, "y": 20, "w": 120, "h": 18},
                          {"text": "LEVEL 42", "x": 10, "y": 50, "w": 90, "h": 18}],
                "chest": null, "quests": [], "cosmetics": [], "menu": null
            }),
            json!({
                "at": 110, "iso": "2026-12-03T20:00:10Z", "frame": {"w": 1000, "h": 500},
                "ms": 60, "saved": "scan-b.bmp",
                "text": "+600XP CHEST",
                "lines": [{"text": "+600XP CHEST", "x": 500, "y": 100, "w": 150, "h": 20}],
                "chest": {"text": "+600XP CHEST", "confidence": 92,
                          "box": {"x": 500, "y": 100, "w": 150, "h": 20},
                          "roi": {"x": 0.48, "y": 0.14, "w": 0.46, "h": 0.36}},
                "quests": [], "cosmetics": [], "menu": null
            }),
            json!({
                "at": 120, "iso": "2026-12-03T20:00:20Z", "frame": {"w": 1000, "h": 500},
                "ms": 50, "saved": "",
                "text": "BATTLE PASS\nLEVEL 42",
                "lines": [{"text": "LEVEL 42", "x": 10, "y": 50, "w": 90, "h": 18}],
                "chest": null, "quests": [], "cosmetics": [], "menu": null
            }),
        ];
        let mut text = String::new();
        for scan in scans {
            text.push_str(&serde_json::to_string(&scan).unwrap());
            text.push('\n');
        }
        text.push_str("{not json}\n");
        std::fs::write(dir.join("scans.jsonl"), text).unwrap();
        std::fs::write(dir.join("scan-a.bmp"), b"BMP").unwrap();
        std::fs::write(dir.join("scan-b.bmp"), b"BMP").unwrap();
    }

    #[test]
    fn a_session_becomes_a_report_dataset_and_fixtures() {
        let dir = temp_dir("bundle");
        sample_session(&dir);
        let bundle = write_bundle(&dir, &dir).expect("bundle");
        assert_eq!(bundle.summary.scans, 3);
        assert_eq!(bundle.summary.malformed, 1);
        assert_eq!(bundle.summary.chests, 1);
        assert_eq!(bundle.summary.pass_readings, 1);
        assert_eq!(bundle.summary.saved_frames, 2);
        assert_eq!(bundle.summary.unique_screens, 2);
        assert_eq!(bundle.summary.chest_confidence_max, Some(92));
        assert_eq!(bundle.summary.duration_s, 20);

        let dataset = std::fs::read_to_string(&bundle.dataset).unwrap();
        assert_eq!(dataset.lines().count(), 3);
        assert!(dataset.contains("\"+600XP CHEST\""));

        let fixtures: Value =
            serde_json::from_str(&std::fs::read_to_string(&bundle.fixtures).unwrap()).unwrap();
        let fixtures = fixtures.as_array().unwrap();
        assert_eq!(fixtures.len(), 2);
        assert!(fixtures
            .iter()
            .any(|f| f["labels"]["passes"][0]["level"] == 42));
        assert!(fixtures
            .iter()
            .any(|f| f["labels"]["chest"]["confidence"] == 92));

        let report = std::fs::read_to_string(&bundle.report).unwrap();
        assert!(report.contains("LEVEL 42"));
        assert!(report.contains("+600XP CHEST"));
        assert!(report.contains("| Time | Confidence |"));
        assert!(report.contains("screen-001"));

        let gallery = std::fs::read_to_string(&bundle.gallery).unwrap();
        assert!(gallery.contains("scan-a.bmp"));
        assert!(gallery.contains("scan-b.bmp"));
        assert!(gallery.contains("class=\"box chest\""));
        assert!(gallery.contains("class=\"box roi\""));

        let summary = summarize(&dir).unwrap();
        assert_eq!(summary.unique_screens, 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn ocr_jitter_and_a_repeated_quest_collapse() {
        let dir = temp_dir("jitter");
        let scans = [
            json!({
                "at": 10, "iso": "2026-12-03T20:00:00Z", "frame": {"w": 100, "h": 50},
                "ms": 10, "saved": "", "text": "PASSES\nTREASURE 18/57\nLOCKER",
                "lines": [], "chest": null, "cosmetics": [], "menu": null,
                "quests": [{"title": "Quests", "quests": [{"text": "TREASURE 18/57", "progress": [18, 57], "xp": null}]}]
            }),
            json!({
                "at": 12, "iso": "2026-12-03T20:00:02Z", "frame": {"w": 100, "h": 50},
                "ms": 10, "saved": "", "text": "PASSES\nTREASURE 1B/57\nLOCKER",
                "lines": [], "chest": null, "cosmetics": [], "menu": null,
                "quests": [{"title": "Quests", "quests": [{"text": "TREASURE 1B/57", "progress": [18, 57], "xp": null}]}]
            }),
        ];
        let mut text = String::new();
        for scan in scans {
            text.push_str(&serde_json::to_string(&scan).unwrap());
            text.push('\n');
        }
        std::fs::write(dir.join("scans.jsonl"), text).unwrap();
        let bundle = write_bundle(&dir, &dir).expect("bundle");
        assert_eq!(bundle.summary.unique_screens, 1);
        assert_eq!(bundle.summary.quests, 1);
        let report = std::fs::read_to_string(&bundle.report).unwrap();
        assert!(report.lines().any(|line| line.ends_with("| 2 |")));
        let fixtures: Value =
            serde_json::from_str(&std::fs::read_to_string(&bundle.fixtures).unwrap()).unwrap();
        assert_eq!(fixtures[0]["scans"], 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_flat_recording_is_the_session_and_a_subfolder_wins() {
        let root = temp_dir("latest");
        std::fs::write(root.join("scans.jsonl"), "").unwrap();
        assert_eq!(latest_session(&root).as_deref(), Some(root.as_path()));
        // Let the filesystem clock move so the nested session is unambiguously
        // newer; Windows can otherwise stamp both within the same millisecond.
        std::thread::sleep(std::time::Duration::from_millis(20));
        let nested = root.join("session-a");
        std::fs::create_dir_all(&nested).unwrap();
        std::fs::write(nested.join("scans.jsonl"), "").unwrap();
        // A directory with a session is newer than the bare root file.
        assert_eq!(latest_session(&root).as_deref(), Some(nested.as_path()));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn html_and_markdown_do_not_trust_ocr_text() {
        assert_eq!(esc("<b>&\"'"), "&lt;b&gt;&amp;&quot;&#39;");
        assert_eq!(md_cell("a|b\nc"), "a\\|b c");
    }
}
