//! Study mode: record the game window over time for later tuning.
//!
//! The point is a dataset, not a live feature. While it runs, a background
//! thread asks the game window for its surface (never the desktop), OCRs it with
//! the same two-pass reader the Scan tab uses, and writes what it found:
//!
//! * `index.jsonl` — one small line per scan, always.
//! * `scan-*.bmp` + `scan-*.json` — the frame and its lines/sections, when the
//!   screen changed, a chest appeared, or 30 seconds passed.
//! * `chests.jsonl` + `chest-*.bmp` — every detected pop-up with its box and the
//!   normalized region it would save, plus a crop of that region.
//!
//! Only the Fortnite window is captured, so a menu opened while the dashboard is
//! in front is still recorded. Files stay local, and old frames are pruned to a
//! size cap so a long session cannot fill the disk.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use doubloon_core::screen;
use doubloon_core::time;
use serde_json::{json, Value};

use crate::capture;
use crate::config::{Config, Paths};
use crate::ocr::Ocr;

/// Native 1080p frames are ~8 MB; this is roughly 125 of them. The index keeps
/// every scan, so pruning only costs re-readable frames, never the timeline.
const CAP_BYTES: u64 = 1024 * 1024 * 1024;

pub struct Study {
    cfg: Arc<RwLock<Config>>,
    dir: PathBuf,
    inner: Mutex<Inner>,
}

struct Inner {
    generation: u64,
    on: bool,
    busy: bool,
    interval_ms: u64,
    scans: u64,
    saved: u64,
    chests: u64,
    last_chest: Option<Value>,
    last_error: String,
    started_at: i64,
    last_scan_at: i64,
    last_hash: u64,
    pending_hash: u64,
    pending_count: u32,
    last_frame_hash: u64,
    skipped: u64,
    last_save_at: i64,
}

impl Study {
    pub fn new(cfg: Arc<RwLock<Config>>, paths: &Paths) -> Study {
        Study::at(cfg, paths.dir.join("captures"))
    }

    /// A study recorder pointed at an explicit directory. The dashboard uses
    /// [`Study::new`]; `doubloon capture` uses this to keep each session in its
    /// own folder instead of mixing ten minutes into the shared archive.
    pub fn at(cfg: Arc<RwLock<Config>>, dir: PathBuf) -> Study {
        Study {
            cfg,
            dir,
            inner: Mutex::new(Inner {
                generation: 0,
                on: false,
                busy: false,
                interval_ms: 5_000,
                scans: 0,
                saved: 0,
                chests: 0,
                last_chest: None,
                last_error: String::new(),
                started_at: 0,
                last_scan_at: 0,
                last_hash: 0,
                pending_hash: 0,
                pending_count: 0,
                last_frame_hash: 0,
                skipped: 0,
                last_save_at: 0,
            }),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn status(&self) -> Value {
        let i = self.lock();
        json!({
            "on": i.on,
            "interval_ms": i.interval_ms,
            "dir": self.dir.display().to_string(),
            "scans": i.scans,
            "saved": i.saved,
            "skipped": i.skipped,
            "chests": i.chests,
            "last_chest": i.last_chest,
            "last_error": i.last_error,
            "started_at": i.started_at,
            "last_scan_at": i.last_scan_at,
        })
    }

    pub fn start(self: &Arc<Self>, interval_ms: u64) -> Value {
        let generation = {
            let mut i = self.lock();
            i.generation += 1;
            i.on = true;
            i.interval_ms = interval_ms.clamp(1_000, 30_000);
            i.started_at = time::now_unix();
            i.last_error.clear();
            i.generation
        };
        let _ = std::fs::create_dir_all(&self.dir);
        write_readme(&self.dir);
        let study = self.clone();
        let _ = std::thread::Builder::new()
            .name("doubloon-study".into())
            .spawn(move || study.run(generation));
        let mut value = self.status();
        if let Some(obj) = value.as_object_mut() {
            obj.insert("ok".into(), json!(true));
        }
        value
    }

    pub fn stop(&self) -> Value {
        self.lock().on = false;
        let mut value = self.status();
        if let Some(obj) = value.as_object_mut() {
            obj.insert("ok".into(), json!(true));
        }
        value
    }

    /// Wait for the worker's in-flight OCR pass to finish after `stop`, so the
    /// session summary sees the last scan. Returns false on timeout.
    pub fn wait_idle(&self, timeout: Duration) -> bool {
        let started = Instant::now();
        while started.elapsed() < timeout {
            if !self.lock().busy {
                return true;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        false
    }

    /// One capture outside the schedule, for a menu the player wants recorded
    /// without leaving recording on.
    pub fn once(&self) -> Result<Value, String> {
        if !self.claim() {
            return Err("a capture is already running".into());
        }
        let language = self
            .cfg
            .read()
            .map(|c| c.ocr_language.clone())
            .unwrap_or(None);
        let result = (|| {
            let mut ocr = Some(Ocr::new(language.as_deref())?);
            std::fs::create_dir_all(&self.dir).map_err(|e| e.to_string())?;
            write_readme(&self.dir);
            self.tick(&mut ocr, true)
        })();
        self.release();
        result?;
        let mut value = self.status();
        if let Some(obj) = value.as_object_mut() {
            obj.insert("ok".into(), json!(true));
        }
        Ok(value)
    }

    fn active(&self, generation: u64) -> bool {
        let i = self.lock();
        i.on && i.generation == generation
    }

    fn interval(&self) -> u64 {
        self.lock().interval_ms
    }

    fn claim(&self) -> bool {
        let mut i = self.lock();
        if i.busy {
            false
        } else {
            i.busy = true;
            true
        }
    }

    fn release(&self) {
        self.lock().busy = false;
    }

    fn run(self: Arc<Self>, generation: u64) {
        capture::lower_this_thread_priority();
        let mut ocr: Option<Ocr> = None;
        while self.active(generation) {
            if self.claim() {
                if let Err(e) = self.tick(&mut ocr, false) {
                    self.lock().last_error = e;
                }
                self.release();
            }
            // Wake often enough that Stop is felt immediately, even at 10 s.
            let interval = self.interval();
            let mut waited = 0u64;
            while waited < interval {
                if !self.active(generation) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(200));
                waited += 200;
            }
        }
    }

    fn tick(&self, ocr: &mut Option<Ocr>, force: bool) -> Result<(), String> {
        let cfg = self.cfg.read().map(|c| c.clone()).unwrap_or_default();
        let game = capture::find_window(cfg.window.as_deref()).ok_or_else(|| {
            "Fortnite window not found — study records only the game window".to_string()
        })?;
        let (_, _, cw, ch) = capture::client_rect(game.hwnd)
            .ok_or_else(|| "the game window has no client area".to_string())?;
        let mut capturer = capture::Capturer::new()?;
        let frame = capturer.grab_window(game.hwnd, 0, 0, cw, ch)?;
        if capture::looks_blank(&frame) {
            return Err("the game surface came back blank (minimised or protected)".into());
        }
        // A still screen is the normal state of a menu. Fingerprinting costs
        // microseconds and skipping the 60–90 ms OCR pass on an unchanged frame
        // is the cheapest saving in the whole app.
        let fingerprint = doubloon_core::vision::frame_hash(&frame);
        if !force {
            let mut i = self.lock();
            if i.last_frame_hash == fingerprint {
                i.skipped += 1;
                i.last_scan_at = time::now_unix();
                return Ok(());
            }
            i.last_frame_hash = fingerprint;
        } else {
            self.lock().last_frame_hash = fingerprint;
        }
        if ocr.is_none() {
            *ocr = Some(Ocr::new(cfg.ocr_language.as_deref())?);
        }
        let engine = ocr.as_ref().expect("created above");

        let started = Instant::now();
        let lines = crate::ocr::read_screen(engine, &frame)?;
        let ms = started.elapsed().as_millis() as u32;
        let text = lines
            .iter()
            .map(|l| l.text.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        let core_lines: Vec<screen::Line> = lines
            .iter()
            .map(|l| screen::Line {
                text: l.text.clone(),
                x: l.x,
                y: l.y,
                w: l.w as i32,
                h: l.h as i32,
            })
            .collect();
        let reading = screen::analyze(&core_lines);
        let frame_w = frame.w as i32;
        let frame_h = frame.h as i32;
        let chest = reading.chest.as_ref().map(|c| {
            let roi = screen::chest_roi(c, frame_w, frame_h);
            json!({
                "text": c.text,
                "confidence": (c.confidence * 100.0).round() as u32,
                "box": { "x": c.bbox.x, "y": c.bbox.y, "w": c.bbox.w, "h": c.bbox.h },
                "roi": roi,
            })
        });
        let now = time::now_unix();
        let hash = fnv(&coarse(&text));
        let has_chest = chest.is_some();
        let (save, stamp) = {
            let mut i = self.lock();
            i.scans += 1;
            i.last_scan_at = now;
            i.last_error.clear();
            // Save a frame when a screen holds still long enough to be worth
            // re-reading: two identical passes in a row. Combat changes text
            // every pass and no longer fills the disk; a menu settles and is
            // kept. A chest always wins, and a minute without a frame writes one
            // so the timeline never has a blind spot.
            if hash == i.pending_hash {
                i.pending_count += 1;
            } else {
                i.pending_hash = hash;
                i.pending_count = 1;
            }
            let settled = i.pending_count >= 2 && hash != i.last_hash;
            let beat = now - i.last_save_at >= 60;
            let save = !lines.is_empty() && (force || has_chest || settled || beat);
            if save {
                i.last_hash = hash;
                i.last_save_at = now;
            }
            (save, format!("{}-{:05}", stamp(now), i.scans))
        };

        let mut doc = json!({
                "at": now,
                "iso": time::format_utc(now),
                "source": "window",
                "frame": { "w": frame.w, "h": frame.h },
                "ms": ms,
                "text": text,
                "lines": lines.iter().map(|l| json!({
                    "text": l.text, "x": l.x, "y": l.y, "w": l.w, "h": l.h,
                })).collect::<Vec<_>>(),
                "chest": chest,
                "quests": reading.quests.iter().map(|g| json!({
                    "title": g.title,
                    "quests": g.quests.iter().map(|q| json!({
                        "text": q.text,
                        "progress": q.progress.map(|(have, want)| [have, want]),
                        "xp": q.xp,
                    })).collect::<Vec<_>>(),
                })).collect::<Vec<_>>(),
                "cosmetics": reading.cosmetics.iter().map(|c| json!({
                    "name": c.name,
                    "kind": c.kind,
                    "rarity": c.rarity,
                    "confidence": c.confidence,
                })).collect::<Vec<_>>(),
                "menu": reading.menu.as_ref().map(crate::api::menu_json),
        });

        let mut saved_file = String::new();
        if save {
            let name = format!("scan-{stamp}.bmp");
            std::fs::write(self.dir.join(&name), crate::server::encode_bmp(&frame))
                .map_err(|e| e.to_string())?;
            if let Some(obj) = doc.as_object_mut() {
                obj.insert("saved".into(), json!(name));
            }
            std::fs::write(
                self.dir.join(format!("scan-{stamp}.json")),
                serde_json::to_vec_pretty(&doc).map_err(|e| e.to_string())?,
            )
            .map_err(|e| e.to_string())?;
            saved_file = name;
            self.lock().saved += 1;
            prune(&self.dir, CAP_BYTES);
        }
        // The text of every pass is small, so it is always kept even when the
        // frame is not. Replaying a session needs the timeline, not 8 MB stills.
        append_jsonl(&self.dir.join("scans.jsonl"), &doc)?;

        if let Some(record) = chest.as_ref() {
            let mut record = record.clone();
            if let Some(obj) = record.as_object_mut() {
                obj.insert("at".into(), json!(now));
                obj.insert("iso".into(), json!(time::format_utc(now)));
                obj.insert("scan".into(), json!(saved_file));
                obj.insert("frame".into(), json!({ "w": frame.w, "h": frame.h }));
            }
            append_jsonl(&self.dir.join("chests.jsonl"), &record)?;
            // A crop of the proposed live region is what future tests need to
            // check auto-setup without re-reading a whole 2 MB frame.
            let roi = screen::chest_roi(reading.chest.as_ref().expect("checked"), frame_w, frame_h);
            let px = roi.to_pixels(frame_w, frame_h);
            std::fs::write(
                self.dir.join(format!("chest-{stamp}.bmp")),
                crate::server::encode_bmp(&frame.crop(px)),
            )
            .map_err(|e| e.to_string())?;
            let mut i = self.lock();
            i.chests += 1;
            i.last_chest = Some(record);
        }

        append_jsonl(
            &self.dir.join("index.jsonl"),
            &json!({
                "at": now,
                "iso": time::format_utc(now),
                "frame": { "w": frame.w, "h": frame.h },
                "lines": lines.len(),
                "ms": ms,
                "hash": format!("{hash:016x}"),
                "saved": saved_file,
                "chest": has_chest,
                "quests": reading.quests.len(),
                "cosmetics": reading.cosmetics.len(),
            }),
        )?;
        Ok(())
    }
}

fn stamp(unix: i64) -> String {
    time::format_utc(unix).replace([':', ' '], "-")
}

/// A stable signature for "is this the same screen?". Ammo, health, timers and
/// other live numbers change every frame; the words do not. Letters only, short
/// HUD noise dropped, so a match does not write a frame every five seconds.
fn coarse(text: &str) -> String {
    let mut out = String::new();
    for line in text.lines() {
        let words: String = line
            .chars()
            .filter(|c| c.is_alphabetic() || c.is_whitespace())
            .collect::<String>()
            .to_lowercase();
        if words.chars().filter(|c| c.is_alphabetic()).count() >= 4 {
            out.push_str(words.trim());
            out.push('\n');
        }
    }
    out
}

fn fnv(text: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in text.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

fn append_jsonl(path: &Path, value: &Value) -> Result<(), String> {
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .map_err(|e| e.to_string())?;
    let line = serde_json::to_string(value).map_err(|e| e.to_string())?;
    writeln!(file, "{line}").map_err(|e| e.to_string())
}

/// Keep the newest frames under the cap. Scan frames go first; chest crops are
/// the valuable part of the dataset and are pruned last.
fn prune(dir: &Path, cap: u64) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut frames: Vec<(PathBuf, u64, std::time::SystemTime, bool)> = entries
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("bmp") {
                return None;
            }
            let meta = entry.metadata().ok()?;
            let stamp = meta.modified().ok()?;
            let crop = path
                .file_name()
                .and_then(|n| n.to_str())
                .map(|n| n.starts_with("chest-"))
                .unwrap_or(false);
            Some((path, meta.len(), stamp, crop))
        })
        .collect();
    let mut total: u64 = frames.iter().map(|(_, size, _, _)| *size).sum();
    if total <= cap {
        return;
    }
    frames.sort_by_key(|(_, _, stamp, crop)| (*crop, *stamp));
    for (path, size, _, _) in frames {
        if total <= cap {
            break;
        }
        if std::fs::remove_file(&path).is_ok() {
            total = total.saturating_sub(size);
            let _ = std::fs::remove_file(path.with_extension("json"));
        }
    }
}

fn write_readme(dir: &Path) {
    let path = dir.join("README.txt");
    if path.exists() {
        return;
    }
    let _ = std::fs::write(
        path,
        "Doubloon study captures\n\
         =======================\n\
         Only the Fortnite window is captured; the desktop and other windows never are.\n\n\
         index.jsonl          one line per scan (time, line count, OCR ms, hash, saved file)\n\
         scans.jsonl          every scan in full: text, boxes, quests, cosmetics, chest\n\
         scan-*.bmp / .json   the game frame for a settled screen, plus that same record\n\
         chests.jsonl         every chest pop-up: text, confidence, pixel box, normalized ROI\n\
         chest-*.bmp          a crop of the proposed live region for that pop-up\n\n\
         Frames are pruned to 1 GB, oldest first (chest crops last); scans.jsonl is\n\
         never pruned. Safe to delete.\n",
    );
}
