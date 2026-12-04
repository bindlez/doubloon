//! `doubloon selftest` — the checks worth running before trusting the number.
//!
//! These are not the unit tests (those run in `cargo test`); they are the
//! end-to-end invariants that a shipped binary can prove about itself on the
//! machine it is running on: the odds identities, the ledger's dedupe and
//! supersede rules, the popup classifier, that OCR is actually installed, and
//! that the screen can be read at all.

use doubloon_core::catalog::{self, Category};
use doubloon_core::ledger::{Ledger, Record};
use doubloon_core::model::{ContainerType, Source, TreasureFind};
use doubloon_core::odds;
use doubloon_core::time;
use doubloon_core::vision::{classify_popup, frame_hash, ChangeGate, Frame, GateEvent};

use crate::capture::Capturer;
use crate::ocr::{self, Ocr};

pub fn run() -> i32 {
    let mut failures = 0;
    println!("Doubloon {} selftest\n", env!("CARGO_PKG_VERSION"));

    failures += check("odds: 50% point at 1 in 137,500", || {
        let p = Category::Token.rate();
        let n = odds::chests_for_confidence(p, 0.5).ok_or("no finite answer")?;
        let at_n = odds::p_at_least_one(p, n as f64);
        if !(95_305..=95_310).contains(&n) {
            return Err(format!("got {n} chests"));
        }
        if at_n < 0.5 {
            return Err(format!("P at n is only {at_n}"));
        }
        Ok(format!("{n} chests, P = {:.4}", at_n))
    });

    failures += check("odds: the treasure pool reproduces Epic's figures", || {
        let normal = odds::one_in(catalog::any_treasure_normal());
        let golden = odds::one_in(catalog::any_treasure_golden());
        if (normal - 62.5).abs() > 0.2 {
            return Err(format!("normal week is 1 in {normal}"));
        }
        if (golden - 20.6).abs() > 0.1 {
            return Err(format!("golden week is 1 in {golden}"));
        }
        Ok(format!("1 in {normal:.1} normal, 1 in {golden:.1} golden"))
    });

    failures += check("catalogue: 25 cosmetics + 5 gizmos, five per tier", || {
        let weeks = catalog::CATALOG.iter().filter(|i| i.week.is_some()).count();
        let gizmos = catalog::in_category(Category::Gizmo).count();
        if weeks != 25 || gizmos != 5 {
            return Err(format!("{weeks} cosmetics, {gizmos} gizmos"));
        }
        for c in Category::SET {
            let n = catalog::set_size(c);
            if n != 5 {
                return Err(format!("{:?} has {n} items", c));
            }
        }
        Ok("25 + 5, five deep".to_string())
    });

    failures += check("ledger: round-trip, dedupe, supersede, compact", || {
        let dir = std::env::temp_dir().join(format!(
            "doubloon-selftest-{}-{}",
            std::process::id(),
            time::now_ms()
        ));
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let path = dir.join("ledger.jsonl");
        let result = (|| -> Result<String, String> {
            {
                let mut l = Ledger::open(&path).map_err(|e| e.to_string())?;
                let mut live = doubloon_core::ChestEvent::live(
                    "m1",
                    1,
                    time::now_unix(),
                    ContainerType::Normal,
                );
                live.opened_at = time::now_unix() as f64;
                l.append(Record::Chest { event: live })
                    .map_err(|e| e.to_string())?;
                let mut replay = doubloon_core::ChestEvent::live("m1", 2, 0, ContainerType::Normal);
                replay.source = Source::Replay;
                replay.opened_at = 12.0;
                l.append(Record::Chest { event: replay })
                    .map_err(|e| e.to_string())?;
                l.append(Record::Supersede {
                    match_id: "m1".into(),
                    source: Source::Ocr,
                })
                .map_err(|e| e.to_string())?;
                l.append(Record::Find {
                    find: TreasureFind {
                        item_id: "jam-london".into(),
                        first_seen_match_id: "m1".into(),
                        observed_at: 1,
                        source: Source::Manual,
                    },
                })
                .map_err(|e| e.to_string())?;
                l.compact().map_err(|e| e.to_string())?;
            }
            let l = Ledger::open(&path).map_err(|e| e.to_string())?;
            if l.events().len() != 1 {
                return Err(format!("{} rows after supersede", l.events().len()));
            }
            if !l.owns("jam-london") {
                return Err("find lost in compaction".into());
            }
            if !l.verify().is_empty() {
                return Err(l.verify().join("; "));
            }
            Ok("survived reload + compaction".to_string())
        })();
        let _ = std::fs::remove_dir_all(&dir);
        result
    });

    failures += check("vision: popups count, lookalikes do not", || {
        let cases = [
            ("+600 XP CHEST", Some(ContainerType::Normal)),
            ("+900 XP SPRITE CHEST", Some(ContainerType::Sprite)),
            ("+600 XP RARE CHEST", Some(ContainerType::Rare)),
            ("+600 XP AMMO BOX", None),
            ("Open 3 chests", None),
        ];
        for (text, want) in cases {
            let got = classify_popup(text);
            if got != want {
                return Err(format!("{text:?} -> {got:?}, wanted {want:?}"));
            }
        }
        // The gate reads on change, rate-limited. Stillness is not a signal: a
        // live scene never holds still, which is what made this fail in play.
        let mut gate = ChangeGate::new(120);
        gate.observe(1, 0);
        if gate.observe(2, 200) != GateEvent::Fire {
            return Err("the gate ignored a changed frame".into());
        }
        if gate.observe(2, 400) != GateEvent::Idle {
            return Err("the gate fired on an unchanged frame".into());
        }
        Ok("5 cases + gate".to_string())
    });

    failures += check(
        "capture: the screen can be read",
        || -> Result<String, String> {
            let mut capturer = Capturer::new()?;
            let frame = capturer.grab(0, 0, 64, 64)?;
            if frame.w != 64 || frame.h != 64 {
                return Err("wrong frame size".into());
            }
            let hash = frame_hash(&frame);
            if hash == 0 {
                return Err("fingerprint is zero".into());
            }
            Ok(format!("64×64, fingerprint {hash:016x}"))
        },
    );

    failures += check("OCR: a recognizer is installed", || {
        let langs = ocr::available_languages();
        if langs.is_empty() {
            return Err(
                "none installed — Settings → Time & Language → Language → English (US) → \
                 Optional features → OCR"
                    .to_string(),
            );
        }
        let engine = Ocr::new(None)?;
        Ok(format!("{} — using {}", langs.join(", "), engine.language))
    });

    failures += check(
        "vision: a rendered pop-up reads and counts",
        || -> Result<String, String> {
            let frame = synth_popup("+600 XP CHEST")?;
            let engine = Ocr::new(None)?;
            let text = engine.read(&frame)?;
            match classify_popup(&text) {
                Some(kind) => {
                    // And the rest of the path: one row through a real ledger,
                    // so the classifier-to-counter link is proven, not assumed.
                    let dir = std::env::temp_dir()
                        .join(format!("doubloon-selftest-{}", std::process::id()));
                    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
                    let path = dir.join("ledger.jsonl");
                    let _ = std::fs::remove_file(&path);
                    let mut ledger = Ledger::open(&path).map_err(|e| e.to_string())?;
                    let event = doubloon_core::ChestEvent::live(
                        "selftest".to_string(),
                        1,
                        time::now_unix(),
                        kind,
                    );
                    ledger
                        .append(Record::Chest { event })
                        .map_err(|e| e.to_string())?;
                    let chests = doubloon_core::stats::totals(ledger.events().iter()).chests;
                    let _ = std::fs::remove_file(&path);
                    if chests != 1 {
                        return Err(format!(
                            "read {:?} but the ledger counted {chests}",
                            text.trim()
                        ));
                    }
                    Ok(format!("read {:?} → {kind:?} → 1 ledger row", text.trim()))
                }
                None => Err(format!("read {:?} and did not count it", text.trim())),
            }
        },
    );

    failures += check(
        "vision: auto-setup finds the pop-up region",
        || -> Result<String, String> {
            let frame = synth_popup("+600 XP CHEST")?;
            let engine = Ocr::new(None)?;
            let lines = engine.read_lines(&frame)?;
            let core_lines: Vec<doubloon_core::screen::Line> = lines
                .iter()
                .map(|l| doubloon_core::screen::Line {
                    text: l.text.clone(),
                    x: l.x,
                    y: l.y,
                    w: l.w as i32,
                    h: l.h as i32,
                })
                .collect();
            let hit = doubloon_core::screen::chest(&core_lines).ok_or_else(|| {
                format!(
                    "read {:?} but found no chest pop-up",
                    lines
                        .iter()
                        .map(|l| l.text.as_str())
                        .collect::<Vec<_>>()
                        .join(" · ")
                )
            })?;
            let w = frame.w as i32;
            let h = frame.h as i32;
            let roi = doubloon_core::screen::chest_roi(&hit, w, h);
            roi.validate().map_err(|e| e.to_string())?;
            // The region has to read the pop-up it came from, or auto-setup is
            // worse than the manual box it replaces.
            let px = roi.to_pixels(w, h);
            let cx = hit.bbox.x + hit.bbox.w / 2;
            let cy = hit.bbox.y + hit.bbox.h / 2;
            if cx < px.x || cx > px.x + px.w || cy < px.y || cy > px.y + px.h {
                return Err(format!("region {px:?} does not cover popup {:?}", hit.bbox));
            }
            Ok(format!(
                "read {:?} → {:.0}% · region {}×{}",
                hit.text,
                hit.confidence * 100.0,
                px.w,
                px.h
            ))
        },
    );

    failures += check(
        "OCR: a rendered pass screen reads its levels",
        || -> Result<String, String> {
            let frame = synth_pass_screen()?;
            let engine = Ocr::new(None)?;
            let lines = engine.read_lines(&frame)?;
            let text = lines
                .iter()
                .map(|l| l.text.as_str())
                .collect::<Vec<_>>()
                .join("\n");
            let readings = doubloon_core::scan::read_pass_screen(&text);
            let battle = readings.iter().find(|r| r.id == "battle");
            let music = readings.iter().find(|r| r.id == "music");
            let ok = battle.map(|b| (b.level, b.target)) == Some((Some(43), Some(100)))
                && music.map(|m| (m.level, m.target)) == Some((Some(17), Some(50)));
            if ok {
                Ok(format!("read {:?}", text.replace('\n', " · ")))
            } else {
                Err(format!(
                    "read {:?} → {:?}",
                    text,
                    readings
                        .iter()
                        .map(|r| (r.id, r.level, r.target))
                        .collect::<Vec<_>>()
                ))
            }
        },
    );

    println!();
    if failures == 0 {
        println!("all checks passed");
        0
    } else {
        println!("{failures} check(s) failed");
        1
    }
}

/// Render a pop-up line with GDI into an off-screen 32-bit DIB: the same pixel
/// format capture produces. This is how the shipped binary proves the whole
/// OCR → classifier path on a real recognizer without waiting for a chest.
fn synth_popup(text: &str) -> Result<Frame, String> {
    synth_lines(&[(text, 52, 24, 20)], 900, 110)
}

/// A fake pass screen: enough lines for the scanner to have to name the pass,
/// read `LEVEL 43` and pair it with `43 / 100`.
fn synth_pass_screen() -> Result<Frame, String> {
    synth_lines(
        &[
            ("BATTLE PASS", 40, 30, 20),
            ("LEVEL 43", 72, 30, 100),
            ("43 / 100", 36, 30, 220),
            ("MUSIC PASS", 40, 30, 320),
            ("TIER 17", 72, 30, 400),
            ("17 / 50", 36, 30, 520),
        ],
        1000,
        620,
    )
}

fn synth_lines(lines: &[(&str, i32, i32, i32)], w: i32, h: i32) -> Result<Frame, String> {
    use crate::sys::*;
    use std::ffi::c_void;
    use std::ptr::null_mut;

    unsafe {
        let screen = GetDC(null_mut());
        if screen.is_null() {
            return Err("GetDC failed".into());
        }
        let mem = CreateCompatibleDC(screen);
        let bmi = BITMAPINFO::bgra_top_down(w, h);
        let mut bits: *mut c_void = null_mut();
        let dib = CreateDIBSection(mem, &bmi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
        if dib.is_null() || bits.is_null() {
            ReleaseDC(null_mut(), screen);
            return Err("CreateDIBSection failed".into());
        }
        let old_obj = SelectObject(mem, dib as HGDIOBJ);

        let brush = CreateSolidBrush(0x0012_1418);
        let rect = RECT {
            left: 0,
            top: 0,
            right: w,
            bottom: h,
        };
        FillRect(mem, &rect, brush);
        SetBkMode(mem, TRANSPARENT);
        SetTextColor(mem, 0x00FF_FFFF);

        let face = crate::sys::wide("Segoe UI");
        for (text, size, x, y) in lines {
            let font = CreateFontW(
                -*size,
                0,
                0,
                0,
                FW_SEMIBOLD,
                0,
                0,
                0,
                DEFAULT_CHARSET,
                0,
                0,
                ANTIALIASED_QUALITY,
                0,
                face.as_ptr(),
            );
            let old_font = SelectObject(mem, font as HGDIOBJ);
            let line = crate::sys::wide(text);
            let mut box_ = RECT {
                left: *x,
                top: *y,
                right: w,
                bottom: h,
            };
            // No DT_VCENTER: in a single-line box that leaves the text at the
            // rect's top, which is the line's y.
            DrawTextW(mem, line.as_ptr(), -1, &mut box_, DT_LEFT | DT_SINGLELINE);
            SelectObject(mem, old_font);
            DeleteObject(font as HGDIOBJ);
        }

        let stride = w as usize * 4;
        let mut bgra = vec![0u8; stride * h as usize];
        std::ptr::copy_nonoverlapping(bits as *const u8, bgra.as_mut_ptr(), bgra.len());

        SelectObject(mem, old_obj);
        DeleteObject(brush as HGDIOBJ);
        DeleteObject(dib as HGDIOBJ);
        DeleteDC(mem);
        ReleaseDC(null_mut(), screen);

        Ok(Frame {
            w: w as usize,
            h: h as usize,
            stride,
            bgra,
        })
    }
}

fn check<E: std::fmt::Display>(name: &str, f: impl FnOnce() -> Result<String, E>) -> i32 {
    match f() {
        Ok(detail) => {
            println!("PASS  {name}");
            println!("      {detail}");
            0
        }
        Err(e) => {
            println!("FAIL  {name}");
            println!("      {e}");
            1
        }
    }
}
