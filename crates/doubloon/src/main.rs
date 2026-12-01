#![cfg_attr(not(debug_assertions), windows_subsystem = "console")]

//! Doubloon — a chest tracker for Fortnite's Treasure Hunters season.
//!
//! `doubloon run` starts the live counter and the dashboard. Everything the app
//! knows lives in one append-only ledger; everything it decides lives in
//! `doubloon-core`, which has no Windows in it and is covered by unit tests.

mod api;
mod bench;
mod capture;
mod config;
mod live;
mod ocr;
mod overlay;
mod selftest;
mod server;
mod sys;

use std::sync::{Arc, Mutex, RwLock};

use doubloon_core::ledger::Ledger;
use doubloon_core::schedule::Schedule;
use doubloon_core::time;

fn main() {
    capture::make_dpi_aware();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let command = args
        .iter()
        .find(|a| !a.starts_with('-'))
        .map(String::as_str)
        .unwrap_or("run");

    let code = match command {
        "run" | "live" | "dash" => match run(&args) {
            Ok(()) => 0,
            Err(e) => {
                eprintln!("doubloon: {e}");
                1
            }
        },
        "bench" => bench::run(&args),
        "selftest" => selftest::run(),
        "where" => {
            let paths = config::Paths::discover();
            println!("{}", paths.dir.display());
            println!("  ledger  {}", paths.ledger().display());
            println!("  config  {}", paths.config().display());
            println!("  schedule {}", paths.schedule().display());
            0
        }
        "help" | "--help" | "-h" => {
            usage();
            0
        }
        other => {
            eprintln!("doubloon: unknown command {other:?}");
            usage();
            2
        }
    };
    std::process::exit(code);
}

fn usage() {
    println!(
        "doubloon {} — Treasure Hunters chest tracker\n\
         \n\
         USAGE\n\
         \x20 doubloon run [--port N] [--no-overlay] [--no-open] [--no-live] [--window NAME]\n\
         \x20 doubloon bench\n\
         \x20 doubloon selftest\n\
         \x20 doubloon where\n\
         \n\
         run starts the live counter and serves the dashboard on 127.0.0.1.",
        env!("CARGO_PKG_VERSION")
    );
}

fn run(args: &[String]) -> Result<(), String> {
    let paths = config::Paths::discover();
    let (mut cfg, warnings) = config::load(&paths.config());

    if let Some(p) = flag(args, "--port") {
        cfg.port = p.parse().map_err(|_| format!("--port {p:?} is not a number"))?;
    }
    if let Some(w) = flag(args, "--window") {
        cfg.window = Some(w);
    }
    if has(args, "--no-overlay") {
        cfg.overlay = false;
    }
    let no_open = has(args, "--no-open") || !cfg.open_browser;
    let no_live = has(args, "--no-live");
    if no_live {
        cfg.overlay = false;
    }
    let cfg = cfg.sanitised();

    let ledger = Ledger::open(paths.ledger()).map_err(|e| format!("opening ledger: {e}"))?;
    let schedule = Schedule::load(Some(&paths.schedule()));
    let shared = live::Shared::new();
    let token = random_token();

    let cfg_slot = Arc::new(RwLock::new(cfg.clone()));
    let ctx = Arc::new(api::Ctx {
        shared: shared.clone(),
        ledger: Arc::new(Mutex::new(ledger)),
        cfg: cfg_slot.clone(),
        paths: paths.clone(),
        schedule: schedule.clone(),
        token: token.clone(),
        port: cfg.port,
        warnings: Mutex::new(warnings),
        scan: Mutex::new(None),
    });

    if !paths.config().exists() {
        let _ = config::save(&paths.config(), &cfg);
    }

    let origin = server::start(ctx.clone()).map_err(|e| format!("starting the dashboard: {e}"))?;
    if !no_open {
        capture::open_in_browser(&origin);
    }

    println!("Doubloon {} — {}", env!("CARGO_PKG_VERSION"), schedule.season_label);
    println!("  dashboard  {origin}");
    println!("  ledger     {}", paths.ledger().display());
    println!(
        "  overlay    {} ({:?})",
        if cfg.overlay { "on" } else { "off" },
        cfg.corner
    );
    println!(
        "  live       {} Hz · ROI {:.0}%×{:.0}% at {:.0}%,{:.0}% · settle {} ms",
        cfg.fps,
        cfg.roi.w * 100.0,
        cfg.roi.h * 100.0,
        cfg.roi.x * 100.0,
        cfg.roi.y * 100.0,
        cfg.settle_ms
    );
    println!(
        "  season     ends {} ({} left)",
        time::format_short(schedule.season_end),
        time::format_duration(schedule.seconds_left(time::now_unix()))
    );
    println!("\n  Ctrl-C to stop. Calibrate the region under Setup in the dashboard.\n");

    let _live = if no_live {
        None
    } else {
        Some(live::spawn(cfg_slot, shared.clone(), ctx.ledger.clone()))
    };

    // The dashboard runs until the process is interrupted. The ledger syncs on
    // every append, so there is nothing to flush on the way out.
    loop {
        std::thread::sleep(std::time::Duration::from_millis(500));
    }
}

fn has(args: &[String], name: &str) -> bool {
    args.iter().any(|a| a == name)
}

fn flag(args: &[String], name: &str) -> Option<String> {
    let prefix = format!("{name}=");
    let mut it = args.iter();
    while let Some(a) = it.next() {
        if a == name {
            return it.next().cloned();
        }
        if let Some(v) = a.strip_prefix(&prefix) {
            return Some(v.to_string());
        }
    }
    None
}

/// 128 bits of hex from the clock and the pid. This is a CSRF token for a
/// loopback server, not a secret store.
fn random_token() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let mut x = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0x9E37_79B9_7F4A_7C15)
        ^ ((std::process::id() as u64) << 32);
    let mut out = String::with_capacity(32);
    for _ in 0..4 {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        out.push_str(&format!("{:08x}", (x & 0xFFFF_FFFF) as u32));
    }
    out
}
