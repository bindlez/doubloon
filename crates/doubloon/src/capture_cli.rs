//! Terminal front end for the capture SDK.
//!
//! `doubloon capture` records the game window for a fixed time through the same
//! Study pipeline the dashboard uses, then writes the development bundle.
//! `doubloon captures` re-runs that fold over an existing session (or the newest
//! one) without capturing anything.

use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

use doubloon::captures;
use doubloon::config::{self, Paths};
use doubloon_core::time;

use crate::study::Study;

pub fn run(args: &[String]) -> i32 {
    match execute(args) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("doubloon capture: {e}");
            1
        }
    }
}

fn execute(args: &[String]) -> Result<(), String> {
    if args.iter().any(|a| a == "--help" || a == "-h") {
        usage();
        return Ok(());
    }
    let command = args
        .iter()
        .find(|a| !a.starts_with('-'))
        .map(String::as_str)
        .unwrap_or("");
    if command == "captures" {
        inspect(args)
    } else {
        record(args)
    }
}

fn record(args: &[String]) -> Result<(), String> {
    let paths = Paths::discover();
    let (mut cfg, warnings) = config::load(&paths.config());
    for warning in warnings {
        eprintln!("warning: {warning}");
    }
    if let Some(window) = flag(args, "--window") {
        cfg.window = Some(window);
    }
    cfg = cfg.sanitised();

    let minutes = flag(args, "--minutes")
        .map(|v| v.parse::<f64>())
        .transpose()
        .map_err(|_| "--minutes needs a number".to_string())?
        .unwrap_or(10.0)
        .clamp(0.05, 120.0);
    let interval = flag(args, "--interval-ms")
        .map(|v| v.parse::<u64>())
        .transpose()
        .map_err(|_| "--interval-ms needs a number".to_string())?
        .unwrap_or(2_000);
    let dir = flag(args, "--dir")
        .map(PathBuf::from)
        .unwrap_or_else(|| default_session_dir(&paths));

    std::fs::create_dir_all(&dir).map_err(|e| format!("creating {}: {e}", dir.display()))?;
    let study = Arc::new(Study::at(Arc::new(RwLock::new(cfg)), dir.clone()));
    let status = study.start(interval);
    if status.get("error").is_some() {
        return Err(format!("could not start recording: {status}"));
    }

    println!("Recording the Fortnite window for {minutes:.1} minutes");
    println!("  session  {}", dir.display());
    println!(
        "  interval {} ms · Ctrl-C stops early (raw scans are kept)",
        interval
    );
    println!();

    let total = (minutes * 60.0).round() as u64;
    let started = Instant::now();
    let mut last_report = 0u64;
    let mut last_error = String::new();
    while started.elapsed() < Duration::from_secs(total) {
        std::thread::sleep(Duration::from_millis(250));
        let elapsed = started.elapsed().as_secs();
        let status = study.status();
        let error = status
            .get("last_error")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        if !error.is_empty() && error != last_error {
            eprintln!("warning: {error}");
            last_error = error;
        }
        if elapsed >= last_report + 30 {
            last_report = elapsed;
            println!(
                "  {} / {} · {} scans · {} frames · {} chests",
                time::format_duration(elapsed as i64),
                time::format_duration(total as i64),
                status.get("scans").and_then(|v| v.as_u64()).unwrap_or(0),
                status.get("saved").and_then(|v| v.as_u64()).unwrap_or(0),
                status.get("chests").and_then(|v| v.as_u64()).unwrap_or(0),
            );
        }
    }

    study.stop();
    if !study.wait_idle(Duration::from_secs(5)) {
        eprintln!("warning: the last OCR pass is still finishing; the bundle may miss it");
    }
    print_bundle(&dir, &dir)
}

fn inspect(args: &[String]) -> Result<(), String> {
    let paths = Paths::discover();
    let root = paths.dir.join("captures");
    let dir = flag(args, "--dir")
        .map(PathBuf::from)
        .or_else(|| captures::latest_session(&root))
        .unwrap_or(root);
    let out = flag(args, "--out")
        .map(PathBuf::from)
        .unwrap_or_else(|| dir.clone());
    print_bundle(&dir, &out)
}

fn print_bundle(dir: &Path, out: &Path) -> Result<(), String> {
    let bundle = captures::write_bundle(dir, out)?;
    let s = &bundle.summary;
    println!();
    println!("Capture session {}", s.session);
    println!(
        "  {} scans · {} saved frames · {} unique screens",
        s.scans, s.saved_frames, s.unique_screens
    );
    println!(
        "  {} chests · {} passes · {} quests · {} menus · OCR p50 {} ms (p95 {})",
        s.chests, s.pass_readings, s.quests, s.menus, s.ocr_ms_p50, s.ocr_ms_p95
    );
    if s.duration_s > 0 {
        println!("  recorded over {}", time::format_duration(s.duration_s));
    }
    println!();
    println!("  report    {}", bundle.report.display());
    println!("  gallery   {}", bundle.gallery.display());
    println!("  dataset   {}", bundle.dataset.display());
    println!("  fixtures  {}", bundle.fixtures.display());
    println!("  summary   {}", bundle.session.display());
    Ok(())
}

fn default_session_dir(paths: &Paths) -> PathBuf {
    let stamp = time::format_utc(time::now_unix()).replace([':', ' '], "-");
    paths.dir.join("captures").join(format!("session-{stamp}"))
}

fn usage() {
    println!(
        "doubloon capture — record the game window for development\n\
         \n\
         USAGE\n\
         \x20 doubloon capture [--minutes N] [--interval-ms N] [--dir PATH] [--window NAME]\n\
         \x20 doubloon captures [--dir PATH] [--out PATH]\n\
         \n\
         capture records only the Fortnite window, writes the raw Study session,\n\
         then builds report.md, dataset.jsonl, fixtures.json and gallery.html.\n\
         captures rebuilds that bundle without recording; it defaults to the\n\
         newest session under the captures directory."
    );
}

fn flag(args: &[String], name: &str) -> Option<String> {
    let prefix = format!("{name}=");
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        if arg == name {
            return it.next().cloned();
        }
        if let Some(value) = arg.strip_prefix(&prefix) {
            return Some(value.to_string());
        }
    }
    None
}
