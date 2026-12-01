//! The chest ledger: one append-only owner for every chest fact.
//!
//! Rules, and the failure each one prevents:
//!
//! * **Append-only.** A bad reading is superseded, never subtracted. Subtraction
//!   is how counters go negative after a patch.
//! * **Replay supersedes OCR for the same match.** One flag on the OCR rows, so
//!   every reader applies the override without special-casing.
//! * **Dedupe on (match_id, container_id, source).** Without it a rescan doubles
//!   the season total, which is the most damaging bug a probability tool can have.
//! * **Atomic compaction.** Write a temp file, fsync, keep the old one as `.bak`.

use std::collections::{BTreeMap, HashSet};
use std::fs::{File, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::model::{ChestEvent, Source, TreasureFind};
use crate::passes::PassState;
use crate::time;

pub const LEDGER_VERSION: u32 = 1;

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Record {
    Meta {
        version: u32,
        created: i64,
    },
    Chest {
        event: ChestEvent,
    },
    Supersede {
        match_id: String,
        source: Source,
    },
    Find {
        find: TreasureFind,
    },
    Unfind {
        item_id: String,
    },
    /// Pass progress is a value, not a fact about a match: the newest record
    /// wins, exactly like a `Find` owns its item.
    Pass {
        id: String,
        level: u32,
        target: u32,
    },
}

fn key_of(e: &ChestEvent) -> String {
    format!("{}\u{1}{}\u{1}{:?}", e.match_id, e.container_id, e.source)
}

pub struct Ledger {
    path: PathBuf,
    file: Option<File>,
    events: Vec<ChestEvent>,
    seen: HashSet<String>,
    sealed: HashSet<String>,
    finds: BTreeMap<String, TreasureFind>,
    passes: BTreeMap<String, PassState>,
    /// Lines that failed to parse on load. Non-zero is a loud warning, not a
    /// silent reset to zero.
    pub bad_lines: u64,
    pub records_applied: u64,
    /// Rows dropped because the same key was already present.
    pub duplicates: u64,
}

impl Ledger {
    pub fn open(path: impl Into<PathBuf>) -> std::io::Result<Ledger> {
        let path = path.into();
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }

        let mut ledger = Ledger {
            path: path.clone(),
            file: None,
            events: Vec::new(),
            seen: HashSet::new(),
            sealed: HashSet::new(),
            finds: BTreeMap::new(),
            passes: BTreeMap::new(),
            bad_lines: 0,
            records_applied: 0,
            duplicates: 0,
        };

        let existed = path.exists();
        if existed {
            ledger.load_from(&path)?;
            // A crash mid-write leaves a partial last line; appending after it
            // would concatenate two records and lose the new one. Cut the torn
            // tail off before opening the append handle.
            let _ = truncate_partial_tail(&path);
            if ledger.records_applied == 0 && ledger.bad_lines > 0 {
                // The live file is unreadable. Try the backup before accepting a
                // reset to zero, because a silent zero is worse than a crash.
                let bak = path.with_extension("jsonl.bak");
                if bak.exists() {
                    ledger.bad_lines = 0;
                    if ledger.load_from(&bak).is_ok() && ledger.records_applied > 0 {
                        ledger.rewrite_from_memory()?;
                    }
                }
            }
        }

        let mut file = OpenOptions::new().create(true).append(true).open(&path)?;
        if !existed || ledger.records_applied == 0 {
            let meta = Record::Meta {
                version: LEDGER_VERSION,
                created: time::now_unix(),
            };
            let line = serde_json::to_string(&meta).unwrap_or_default();
            writeln!(file, "{line}")?;
            file.flush()?;
        }
        ledger.file = Some(file);
        Ok(ledger)
    }

    fn load_from(&mut self, path: &Path) -> std::io::Result<()> {
        let file = File::open(path)?;
        let reader = BufReader::new(file);
        for line in reader.lines() {
            let line = match line {
                Ok(l) => l,
                Err(_) => {
                    self.bad_lines += 1;
                    continue;
                }
            };
            if line.trim().is_empty() {
                continue;
            }
            match serde_json::from_str::<Record>(&line) {
                Ok(rec) => {
                    self.apply(&rec);
                    self.records_applied += 1;
                }
                Err(_) => self.bad_lines += 1,
            }
        }
        Ok(())
    }

    /// Apply a record to the in-memory state. Returns whether anything changed,
    /// which is what keeps a duplicate append from writing a redundant line.
    pub fn apply(&mut self, rec: &Record) -> bool {
        match rec {
            Record::Meta { .. } => false,
            Record::Chest { event } => {
                if event.source == Source::Ocr && self.sealed.contains(&event.match_id) {
                    self.duplicates += 1;
                    return false;
                }
                let k = key_of(event);
                if self.seen.contains(&k) {
                    self.duplicates += 1;
                    return false;
                }
                self.seen.insert(k);
                self.events.push(event.clone());
                true
            }
            Record::Supersede { match_id, source } => {
                let before = self.events.len();
                self.events
                    .retain(|e| !(e.match_id == *match_id && e.source == *source));
                let mut changed = self.events.len() != before;
                // Sealing is itself a change, even when there were no rows to
                // remove. Returning `false` there dropped the only record of the
                // seal for the common case: a replay for a match the live
                // counter never saw.
                if *source == Source::Ocr && self.sealed.insert(match_id.clone()) {
                    changed = true;
                }
                if self.events.len() != before {
                    self.seen = self.events.iter().map(key_of).collect();
                }
                changed
            }
            Record::Find { find } => {
                if self.finds.contains_key(&find.item_id) {
                    false
                } else {
                    self.finds.insert(find.item_id.clone(), find.clone());
                    true
                }
            }
            Record::Unfind { item_id } => self.finds.remove(item_id).is_some(),
            Record::Pass {
                id,
                level,
                target,
            } => {
                let next = PassState {
                    level: *level,
                    target: *target,
                };
                if self.passes.get(id) == Some(&next) {
                    false
                } else {
                    self.passes.insert(id.clone(), next);
                    true
                }
            }
        }
    }

    /// Append one record, syncing before returning. A tracker for a four-day
    /// event should survive a power cut.
    pub fn append(&mut self, rec: Record) -> std::io::Result<bool> {
        if !self.apply(&rec) {
            return Ok(false);
        }
        self.write_record(&rec)?;
        Ok(true)
    }

    pub fn append_many(&mut self, recs: Vec<Record>) -> std::io::Result<usize> {
        let mut text = String::new();
        let mut applied = 0;
        for rec in &recs {
            if self.apply(rec) {
                text.push_str(&serde_json::to_string(rec).map_err(bad_json)?);
                text.push('\n');
                applied += 1;
            }
        }
        if applied > 0 {
            if let Some(file) = self.file.as_mut() {
                file.write_all(text.as_bytes())?;
                file.flush()?;
                file.sync_data()?;
            }
        }
        Ok(applied)
    }

    fn write_record(&mut self, rec: &Record) -> std::io::Result<()> {
        let mut line = serde_json::to_string(rec).map_err(bad_json)?;
        line.push('\n');
        if let Some(file) = self.file.as_mut() {
            file.write_all(line.as_bytes())?;
            file.flush()?;
            file.sync_data()?;
        }
        Ok(())
    }

    /// Replace the log with the resolved state. Keeps the previous file as
    /// `ledger.jsonl.bak`, and restores it if the swap fails halfway.
    pub fn compact(&mut self) -> std::io::Result<()> {
        let tmp = self.path.with_extension("jsonl.tmp");
        let bak = self.path.with_extension("jsonl.bak");

        {
            let mut out = File::create(&tmp)?;
            let meta = Record::Meta {
                version: LEDGER_VERSION,
                created: time::now_unix(),
            };
            writeln!(out, "{}", serde_json::to_string(&meta).map_err(bad_json)?)?;
            for e in &self.events {
                let rec = Record::Chest { event: e.clone() };
                writeln!(out, "{}", serde_json::to_string(&rec).map_err(bad_json)?)?;
            }
            // Sealed matches are part of the resolved state: without these
            // records the next compaction-forgetting reload would accept live
            // rows for a match a replay already superseded.
            for match_id in &self.sealed {
                let rec = Record::Supersede {
                    match_id: match_id.clone(),
                    source: Source::Ocr,
                };
                writeln!(out, "{}", serde_json::to_string(&rec).map_err(bad_json)?)?;
            }
            for f in self.finds.values() {
                let rec = Record::Find { find: f.clone() };
                writeln!(out, "{}", serde_json::to_string(&rec).map_err(bad_json)?)?;
            }
            for (id, p) in &self.passes {
                let rec = Record::Pass {
                    id: id.clone(),
                    level: p.level,
                    target: p.target,
                };
                writeln!(out, "{}", serde_json::to_string(&rec).map_err(bad_json)?)?;
            }
            out.flush()?;
            out.sync_data()?;
        }

        self.file = None;
        if self.path.exists() {
            let _ = std::fs::copy(&self.path, &bak);
            std::fs::remove_file(&self.path)?;
        }
        if let Err(e) = std::fs::rename(&tmp, &self.path) {
            // Put the old ledger back rather than leaving no ledger at all.
            if bak.exists() {
                let _ = std::fs::copy(&bak, &self.path);
            }
            return Err(e);
        }
        self.file = Some(OpenOptions::new().create(true).append(true).open(&self.path)?);
        Ok(())
    }

    fn rewrite_from_memory(&mut self) -> std::io::Result<()> {
        let recs: Vec<Record> = self
            .events
            .iter()
            .map(|e| Record::Chest { event: e.clone() })
            .chain(self.finds.values().map(|f| Record::Find { find: f.clone() }))
            .chain(self.passes.iter().map(|(id, p)| Record::Pass {
                id: id.clone(),
                level: p.level,
                target: p.target,
            }))
            .collect();
        let count = self.events.len();
        let finds = self.finds.len();
        self.compact()?;
        debug_assert_eq!(self.events.len(), count);
        debug_assert_eq!(self.finds.len(), finds);
        self.records_applied += recs.len() as u64;
        Ok(())
    }

    pub fn events(&self) -> &[ChestEvent] {
        &self.events
    }

    pub fn finds(&self) -> &BTreeMap<String, TreasureFind> {
        &self.finds
    }

    pub fn pass(&self, id: &str) -> Option<&PassState> {
        self.passes.get(id)
    }

    pub fn passes(&self) -> &BTreeMap<String, PassState> {
        &self.passes
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn owns(&self, item_id: &str) -> bool {
        self.finds.contains_key(item_id)
    }

    /// Consistency check used by `doubloon selftest`.
    pub fn verify(&self) -> Vec<String> {
        let mut problems = Vec::new();
        let mut seen = HashSet::new();
        for e in &self.events {
            if !seen.insert(key_of(e)) {
                problems.push(format!("duplicate row {}/{}", e.match_id, e.container_id));
            }
            if e.match_id.is_empty() {
                problems.push("row with empty match id".to_string());
            }
        }
        if self.events.len() != self.seen.len() {
            problems.push("dedupe index out of sync with rows".to_string());
        }
        problems
    }
}

fn bad_json(e: serde_json::Error) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::InvalidData, e)
}

/// Drop a trailing partial line, if any. Returns how many bytes were removed.
fn truncate_partial_tail(path: &Path) -> std::io::Result<u64> {
    let data = std::fs::read(path)?;
    if data.is_empty() || data.last() == Some(&b'\n') {
        return Ok(0);
    }
    let cut = data
        .iter()
        .rposition(|&b| b == b'\n')
        .map(|i| i + 1)
        .unwrap_or(0);
    let file = OpenOptions::new().write(true).open(path)?;
    file.set_len(cut as u64)?;
    file.sync_all()?;
    Ok((data.len() - cut) as u64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{ContainerType, Disposition, Source};
    use std::sync::atomic::{AtomicU64, Ordering};

    static SEQ: AtomicU64 = AtomicU64::new(0);

    struct TempDir(PathBuf);
    impl TempDir {
        fn new() -> Self {
            let n = SEQ.fetch_add(1, Ordering::Relaxed);
            let p = std::env::temp_dir().join(format!("doubloon-ledger-{}-{}", std::process::id(), n));
            let _ = std::fs::remove_dir_all(&p);
            std::fs::create_dir_all(&p).unwrap();
            TempDir(p)
        }
        fn ledger(&self) -> PathBuf {
            self.0.join("ledger.jsonl")
        }
    }
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn event(match_id: &str, container: &str, source: Source) -> ChestEvent {
        ChestEvent {
            match_id: match_id.into(),
            container_id: container.into(),
            player_id: Some("me".into()),
            container_type: ContainerType::Normal,
            disposition: Disposition::Searched,
            opened_at: 1.0,
            source,
            confidence: 1.0,
        }
    }

    #[test]
    fn reopening_does_not_double_count() {
        let dir = TempDir::new();
        {
            let mut l = Ledger::open(dir.ledger()).unwrap();
            assert!(l
                .append(Record::Chest { event: event("m1", "c1", Source::Replay) })
                .unwrap());
            assert_eq!(l.events().len(), 1);
        }
        let mut l = Ledger::open(dir.ledger()).unwrap();
        assert_eq!(l.events().len(), 1, "reload must see the row");
        // The same row again: no new line, no new row.
        assert!(!l
            .append(Record::Chest { event: event("m1", "c1", Source::Replay) })
            .unwrap());
        assert_eq!(l.events().len(), 1);
        assert_eq!(l.duplicates, 1);
    }

    #[test]
    fn replay_supersedes_live_and_seals_the_match() {
        let dir = TempDir::new();
        let mut l = Ledger::open(dir.ledger()).unwrap();
        l.append(Record::Chest { event: event("m1", "live-1", Source::Ocr) }).unwrap();
        l.append(Record::Chest { event: event("m1", "live-2", Source::Ocr) }).unwrap();
        l.append(Record::Chest { event: event("m1", "actor-9", Source::Replay) }).unwrap();
        l.append(Record::Supersede { match_id: "m1".into(), source: Source::Ocr }).unwrap();
        assert_eq!(l.events().len(), 1);
        assert_eq!(l.events()[0].source, Source::Replay);
        // A later live row for a sealed match must not sneak back in.
        assert!(!l.append(Record::Chest { event: event("m1", "live-3", Source::Ocr) }).unwrap());
        assert_eq!(l.events().len(), 1);
    }

    #[test]
    fn compaction_preserves_resolved_state() {
        let dir = TempDir::new();
        {
            let mut l = Ledger::open(dir.ledger()).unwrap();
            for i in 0..50 {
                l.append(Record::Chest {
                    event: event("m1", &format!("c{i}"), Source::Replay),
                })
                .unwrap();
            }
            l.append(Record::Chest { event: event("m1", "live-1", Source::Ocr) }).unwrap();
            l.append(Record::Supersede { match_id: "m1".into(), source: Source::Ocr }).unwrap();
            l.append(Record::Find {
                find: TreasureFind {
                    item_id: "jam-london".into(),
                    first_seen_match_id: "m1".into(),
                    observed_at: 5,
                    source: Source::Replay,
                },
            })
            .unwrap();
            l.compact().unwrap();
        }
        let l = Ledger::open(dir.ledger()).unwrap();
        assert_eq!(l.events().len(), 50);
        assert!(l.owns("jam-london"));
        assert_eq!(l.bad_lines, 0);
        assert!(l.verify().is_empty());
        assert!(dir.ledger().with_extension("jsonl.bak").exists());
    }

    #[test]
    fn the_seal_survives_compaction() {
        let dir = TempDir::new();
        {
            let mut l = Ledger::open(dir.ledger()).unwrap();
            l.append(Record::Chest { event: event("m1", "live-1", Source::Ocr) }).unwrap();
            l.append(Record::Chest { event: event("m1", "actor-9", Source::Replay) }).unwrap();
            l.append(Record::Supersede { match_id: "m1".into(), source: Source::Ocr }).unwrap();
            l.compact().unwrap();
        }
        let mut l = Ledger::open(dir.ledger()).unwrap();
        assert_eq!(l.events().len(), 1);
        assert!(!l.append(Record::Chest { event: event("m1", "live-2", Source::Ocr) }).unwrap());
        assert_eq!(l.events().len(), 1, "a rewrite must not reopen a sealed match");
    }

    #[test]
    fn a_supersede_with_no_rows_is_still_recorded() {
        // The common replay case: the match was never watched live, so there is
        // nothing to delete — but the seal must still reach the file.
        let dir = TempDir::new();
        {
            let mut l = Ledger::open(dir.ledger()).unwrap();
            assert!(l
                .append(Record::Supersede { match_id: "m1".into(), source: Source::Ocr })
                .unwrap());
        }
        let mut l = Ledger::open(dir.ledger()).unwrap();
        assert!(!l.append(Record::Chest { event: event("m1", "late", Source::Ocr) }).unwrap());
        assert!(l.events().is_empty());
    }

    #[test]
    fn a_torn_tail_does_not_eat_the_next_chest() {
        let dir = TempDir::new();
        {
            let mut l = Ledger::open(dir.ledger()).unwrap();
            l.append(Record::Chest { event: event("m1", "c1", Source::Replay) }).unwrap();
        }
        // A crash mid-write: no newline, half a record.
        let mut text = std::fs::read_to_string(dir.ledger()).unwrap();
        text.push_str("{\"op\":\"chest\",\"event\":{\"match_id\":\"m2");
        std::fs::write(dir.ledger(), text).unwrap();

        let mut l = Ledger::open(dir.ledger()).unwrap();
        assert_eq!(l.events().len(), 1);
        l.append(Record::Chest { event: event("m1", "c2", Source::Replay) }).unwrap();
        drop(l);
        let l = Ledger::open(dir.ledger()).unwrap();
        assert_eq!(l.events().len(), 2, "the record after a torn tail must parse");
    }

    #[test]
    fn a_corrupt_line_is_counted_not_fatal() {
        let dir = TempDir::new();
        let mut l = Ledger::open(dir.ledger()).unwrap();
        l.append(Record::Chest { event: event("m1", "c1", Source::Replay) }).unwrap();
        drop(l);
        let mut text = std::fs::read_to_string(dir.ledger()).unwrap();
        text.push_str("{\"op\":\"chest\",\"event\":{oops\n");
        std::fs::write(dir.ledger(), text).unwrap();
        let l = Ledger::open(dir.ledger()).unwrap();
        assert_eq!(l.events().len(), 1, "the good row survives");
        assert_eq!(l.bad_lines, 1);
        assert!(l.verify().is_empty());
    }

    #[test]
    fn an_unreadable_ledger_restores_its_backup() {
        let dir = TempDir::new();
        let mut l = Ledger::open(dir.ledger()).unwrap();
        for i in 0..3 {
            l.append(Record::Chest {
                event: event("m1", &format!("c{i}"), Source::Replay),
            })
            .unwrap();
        }
        l.compact().unwrap();
        drop(l);
        // Leave a claimed-but-unreadable live file and a valid backup.
        std::fs::write(dir.ledger(), "not json\nnor this\n").unwrap();
        let l = Ledger::open(dir.ledger()).unwrap();
        assert_eq!(l.events().len(), 3, "restored from .bak, not reset to zero");
    }

    #[test]
    fn finds_are_idempotent_and_removable() {
        let dir = TempDir::new();
        let mut l = Ledger::open(dir.ledger()).unwrap();
        let find = TreasureFind {
            item_id: "load-plunder".into(),
            first_seen_match_id: "m2".into(),
            observed_at: 1,
            source: Source::Manual,
        };
        assert!(l.append(Record::Find { find: find.clone() }).unwrap());
        assert!(!l.append(Record::Find { find: find.clone() }).unwrap());
        assert!(l.owns("load-plunder"));
        assert!(l.append(Record::Unfind { item_id: "load-plunder".into() }).unwrap());
        assert!(!l.owns("load-plunder"));
    }

    #[test]
    fn pass_progress_keeps_the_newest_value_and_survives_compaction() {
        let dir = TempDir::new();
        let path = dir.ledger();
        let rec = |id: &str, level: u32, target: u32| Record::Pass {
            id: id.into(),
            level,
            target,
        };
        {
            let mut l = Ledger::open(&path).unwrap();
            assert!(l.append(rec("battle", 3, 0)).unwrap());
            // The same value twice is not a new fact.
            assert!(!l.append(rec("battle", 3, 0)).unwrap());
            assert!(l.append(rec("battle", 4, 0)).unwrap());
            assert!(l.append(rec("og", 12, 45)).unwrap());
            assert_eq!(l.pass("battle").unwrap().level, 4);
            assert_eq!(l.pass("og").unwrap().level, 12);
            l.compact().unwrap();
        }
        let reopened = Ledger::open(&path).unwrap();
        assert_eq!(reopened.pass("battle").unwrap().level, 4);
        assert_eq!(reopened.pass("battle").unwrap().target, 0);
        assert_eq!(reopened.pass("og").unwrap().target, 45);
        assert_eq!(reopened.passes().len(), 2);
    }
}
