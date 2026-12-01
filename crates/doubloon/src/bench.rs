//! Measure the things the design claims instead of asserting them.
//!
//! Three numbers decide whether this is a "free" overlay or an fps tax:
//! the capture cost, the fingerprint cost, and what the loop burns while
//! nothing is happening. The last one is the one that matters, because it is
//! the state the app is in for 99% of a match.

use std::time::Duration;

use doubloon_core::time;

use crate::capture::{self, Capturer};
use crate::config;
use crate::ocr::Ocr;
use crate::sys::{self, Clock};
use doubloon_core::vision::{frame_hash, ChangeGate, Frame};

pub fn run(args: &[String]) -> i32 {
    let paths = config::Paths::discover();
    let (mut cfg, _) = config::load(&paths.config());
    if let Some(fps) = crate::flag(args, "--fps").and_then(|v| v.parse().ok()) {
        cfg.fps = fps;
    }

    match measure(&cfg) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("doubloon bench: {e}");
            1
        }
    }
}

fn measure(cfg: &config::Config) -> Result<(), String> {
    let game = capture::find_window(cfg.window.as_deref());
    let (gx, gy, cw, ch, label) = match &game {
        Some(g) => match capture::client_rect(g.hwnd) {
            Some((x, y, w, h)) => (x, y, w, h, format!("{} ({}×{})", g.title, w, h)),
            None => (0, 0, 1920, 1080, "desktop".to_string()),
        },
        None => (0, 0, 1920, 1080, "desktop (no game window)".to_string()),
    };
    let roi = cfg.roi.to_pixels(cw, ch);
    println!("target: {label}");
    println!("roi:    {}×{} at {},{}", roi.w, roi.h, roi.x, roi.y);

    let mut capturer = Capturer::new()?;
    let clock = Clock::new();

    // Warm the GDI path, then time 120 grabs.
    let mut capture_us = Vec::with_capacity(120);
    let mut first: Option<Frame> = None;
    for i in 0..120 {
        let t0 = clock.now_ns();
        let frame = capturer.grab(gx + roi.x, gy + roi.y, roi.w, roi.h)?;
        capture_us.push((clock.now_ns() - t0) as f64 / 1_000.0);
        if i == 0 {
            first = Some(frame);
        }
    }
    let frame = first.ok_or("no frame captured")?;

    // 20k fingerprints: this runs on every captured frame.
    let t0 = clock.now_ns();
    let mut sink = 0u64;
    for _ in 0..20_000 {
        sink = sink.wrapping_add(frame_hash(&frame));
    }
    let hash_ns = (clock.now_ns() - t0) as f64 / 20_000.0;
    std::hint::black_box(sink);

    let ocr = Ocr::new(cfg.ocr_language.as_deref());
    let mut ocr_ms = Vec::new();
    let mut ocr_note = String::new();
    match &ocr {
        Ok(engine) => {
            let upscaled = frame.scaled(cfg.ocr_scale.max(1));
            for _ in 0..2 {
                let _ = engine.read(&upscaled);
            }
            for _ in 0..6 {
                let t0 = clock.now_ns();
                match engine.read(&upscaled) {
                    Ok(_) => ocr_ms.push((clock.now_ns() - t0) as f64 / 1_000_000.0),
                    Err(e) => {
                        ocr_note = e;
                        break;
                    }
                }
            }
        }
        Err(e) => ocr_note = e.clone(),
    }

    // Steady state: capture + fingerprint at the configured rate. Twelve
    // seconds, because the process CPU clock only updates every ~16 ms and a
    // five-second window turns that quantisation into a fake result.
    let cpu0 = sys::process_cpu_seconds();
    let started = clock.now_ms();
    let mut gate = ChangeGate::new(cfg.settle_ms);
    let mut frames = 0u64;
    let period = (1_000 / cfg.fps.max(1) as u64).max(1);
    while clock.now_ms() - started < 12_000 {
        let t = clock.now_ms();
        let f = capturer.grab(gx + roi.x, gy + roi.y, roi.w, roi.h)?;
        gate.observe(frame_hash(&f), t);
        frames += 1;
        let spent = clock.now_ms() - t;
        if spent < period {
            std::thread::sleep(Duration::from_millis(period - spent));
        }
    }
    let wall = (clock.now_ms() - started) as f64 / 1_000.0;
    let cpu = (sys::process_cpu_seconds() - cpu0).max(0.0);

    // Does the capture cost track area, or is it a compositor sync? This decides
    // whether a tighter ROI is worth asking the user for.
    println!();
    println!("  capture cost by region (same origin, 40 grabs each)");
    for (w, h) in [
        (roi.w, roi.h),
        ((roi.w / 2).max(8), (roi.h / 2).max(8)),
        (256, 64),
        (64, 32),
        (8, 8),
    ] {
        let mut v = Vec::with_capacity(40);
        for _ in 0..40 {
            let t0 = clock.now_ns();
            if capturer.grab(gx + roi.x, gy + roi.y, w, h).is_ok() {
                v.push((clock.now_ns() - t0) as f64 / 1_000.0);
            }
        }
        if !v.is_empty() {
            println!("    {:>4}×{:<4} p50 {:>9.1}µs", w, h, pct(&mut v, 0.50));
        }
    }

    println!();
    println!("  stage                          p50        p90        p99");
    println!(
        "  capture ({}×{})          {:>8.1}µs {:>8.1}µs {:>8.1}µs",
        roi.w,
        roi.h,
        pct(&mut capture_us, 0.50),
        pct(&mut capture_us, 0.90),
        pct(&mut capture_us, 0.99),
    );
    println!(
        "  fingerprint ({}×{})        {:>8.2}µs",
        frame.w,
        frame.h,
        hash_ns / 1_000.0
    );
    if ocr_ms.is_empty() {
        println!("  OCR                            — ({ocr_note})");
    } else {
        println!(
            "  OCR ({}× upscale)          {:>8.2}ms {:>8.2}ms {:>8.2}ms",
            cfg.ocr_scale,
            pct(&mut ocr_ms, 0.50),
            pct(&mut ocr_ms, 0.90),
            pct(&mut ocr_ms, 0.99),
        );
    }
    // The read path: what a changing scene actually costs. The steady-state loop
    // below skips OCR entirely when nothing changes, so without this number the
    // headline would describe a loop that never counts anything.
    if let Ok(engine) = &ocr {
        let upscaled = frame.scaled(cfg.ocr_scale.max(1));
        let cpu0 = sys::process_cpu_seconds();
        let started = clock.now_ms();
        let mut reads = 0u32;
        let period = (1_000 / cfg.fps.max(1) as u64).max(50);
        while clock.now_ms() - started < 5_000 {
            if engine.read(&upscaled).is_ok() {
                reads += 1;
            }
            std::thread::sleep(Duration::from_millis(period));
        }
        let wall = (clock.now_ms() - started) as f64 / 1_000.0;
        let cpu = (sys::process_cpu_seconds() - cpu0).max(0.0);
        println!(
            "  reading at {} Hz (changed frames): {:.2}% of one core ({} reads in {:.1} s)",
            cfg.fps,
            if wall > 0.0 { cpu / wall * 100.0 } else { 0.0 },
            reads,
            wall
        );
    }

    println!();
    println!(
        "  steady state at {} Hz: {:.2}% of one core ({:.1} ms CPU over {:.1} s, {} frames)",
        cfg.fps,
        if wall > 0.0 { cpu / wall * 100.0 } else { 0.0 },
        cpu * 1_000.0,
        wall,
        frames
    );
    if frames > 0 {
        println!(
            "  per capture: {:.2} ms CPU, {:.1} ms wall (the rest is the compositor)",
            cpu * 1_000.0 / frames as f64,
            pct(&mut capture_us, 0.50) / 1_000.0
        );
    }
    println!(
        "  note: the process CPU timer updates every ~16 ms, so treat the percentage\n\
         \x20       as ±0.15% of a core. This loop excludes overlay painting, which\n\
         \x20       happens only when the number changes."
    );
    println!(
        "  note: OCR only runs on a settled change, not per frame. This measured\n\
         \x20       {} read(s) against whatever is on screen now, which may be blank.",
        ocr_ms.len()
    );
    println!(
        "  clock: {} UTC",
        time::format_short(time::now_unix())
    );
    Ok(())
}

fn pct(values: &mut [f64], p: f64) -> f64 {
    if values.is_empty() {
        return 0.0;
    }
    values.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let idx = (((values.len() - 1) as f64) * p).round() as usize;
    values[idx.min(values.len() - 1)]
}
