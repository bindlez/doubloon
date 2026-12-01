//! The one object the dashboard reads, and the arithmetic behind its numbers.

use std::sync::{Arc, Mutex, RwLock};

use doubloon_core::catalog::{self, Category, Reach};
use doubloon_core::odds;
use doubloon_core::passes;
use doubloon_core::schedule::Schedule;
use doubloon_core::stats;
use doubloon_core::time;
use doubloon_core::vision::Frame;
use doubloon_core::{ChestEvent, Ledger};
use serde_json::{json, Value};

use crate::config::{Config, Paths};
use crate::live::Shared;

pub struct Ctx {
    pub shared: Arc<Shared>,
    pub ledger: Arc<Mutex<Ledger>>,
    pub cfg: Arc<RwLock<Config>>,
    pub paths: Paths,
    pub schedule: Schedule,
    pub token: String,
    pub port: u16,
    pub warnings: Mutex<Vec<String>>,
    /// The last full-screen OCR capture, kept as the preview the Scan tab shows
    /// with its boxes drawn over it. One frame, not a history.
    pub scan: Mutex<Option<Frame>>,
}

/// Exact chance of at least one token, using the multiplier that was actually
/// live at each chest's timestamp. This is the product-level number: replay rows
/// (match-relative clock) fall back to the base rate rather than inventing one.
pub fn token_chance(events: &[ChestEvent], schedule: &Schedule) -> f64 {
    let p = Category::Token.rate();
    let mut log_survival = 0.0f64;
    for e in events {
        let at = e.opened_at as i64;
        let multiplier = if at > 1_000_000_000 {
            schedule.multiplier(at, Category::Token)
        } else {
            1.0
        };
        let q = odds::effective_p(p, multiplier).clamp(0.0, 0.999_999);
        if q > 0.0 {
            log_survival += (-q).ln_1p();
        }
    }
    -log_survival.exp_m1()
}

fn reach_key(reach: Reach) -> &'static str {
    match reach {
        Reach::Reachable => "reachable",
        Reach::TreasureHoursOnly => "treasure_hours",
        Reach::Lottery => "lottery",
        Reach::Always => "always",
    }
}

pub fn state(ctx: &Ctx) -> Value {
    let now = time::now_unix();
    let cfg = ctx.cfg.read().map(|c| c.clone()).unwrap_or_default();
    let ledger = ctx.ledger.lock().unwrap_or_else(|e| e.into_inner());

    let events = ledger.events();
    let totals = stats::totals(events.iter());

    let session_events = stats::session(events, now);
    let session_count = session_events.len() as u64;
    let shared_start = ctx
        .shared
        .session_start
        .load(std::sync::atomic::Ordering::Relaxed);
    // Three cases, in order: the newest live row, a running pipeline's start,
    // or "nothing yet" — never a zero epoch, which reads as 57 years of play.
    let session_start = session_events
        .last()
        .map(|e| e.opened_at as i64)
        .or(if shared_start > 1_000_000_000 { Some(shared_start) } else { None })
        .unwrap_or(now);
    let session_minutes = ((now - session_start).max(0) / 60) as u64;
    // A five-minute sample with three chests extrapolates to a fantasy number.
    // The gate lives in `stats` so the overlay cannot use a looser one.
    let session_rate = if stats::rate_trustworthy(session_count, session_minutes) {
        Some(session_count as f64 * 60.0 / session_minutes as f64)
    } else {
        None
    };
    // "Last chest" is the newest row of any kind. Deriving it from the session
    // alone made the panel read "never" directly beside "all time: 72".
    let last_hit = session_events
        .first()
        .map(|e| e.opened_at as i64)
        .unwrap_or(0)
        .max(events.iter().map(|e| e.opened_at as i64).max().unwrap_or(0))
        .max(ctx.shared.last_hit.load(std::sync::atomic::Ordering::Relaxed));

    let all_rate = stats::per_hour(totals.chests, totals.first_unix, totals.last_unix);
    let insights = insights_json(events, totals.chests, now, session_start, session_count);
    let passes: Vec<Value> = passes::PASSES
        .iter()
        .map(|def| {
            let saved = ledger.pass(def.id);
            let target = passes::track_len(def, saved);
            // The earned level is shown as stored. Clamping it here made a real
            // 53 look like 20/20 after a track was shortened, and +1 look dead.
            let level = saved.map(|p| p.level).unwrap_or(0);
            json!({
                "id": def.id,
                "label": def.label,
                "noun": def.noun,
                "xp_note": def.xp_note,
                "level": level,
                "target": target,
                "default_target": def.target,
                "left": target.saturating_sub(level),
                "note": def.note,
            })
        })
        .collect();
    let rate = session_rate.or(all_rate);

    let (window_label, token_multiplier, confirmed) = ctx.schedule.describe(now);
    let chance = token_chance(events, &ctx.schedule);
    let base = Category::Token.rate();
    let effective = odds::effective_p(base, token_multiplier);
    let to_50 = odds::chests_for_confidence(effective, 0.5).unwrap_or(0);
    let hours_50 = rate.and_then(|r| odds::hours_for(to_50, r));
    let curve = odds::curve(base, token_multiplier)
        .into_iter()
        .map(|p| json!({ "confidence": p.confidence, "chests": p.chests }))
        .collect::<Vec<_>>();

    let one_in_so_far = if chance > 0.0 { Some(odds::one_in(chance)) } else { None };

    let tiers: Vec<Value> = catalog::tiers()
        .into_iter()
        .map(|(category, items)| {
            let owned = items.iter().filter(|i| ledger.owns(i.id)).count();
            json!({
                "key": category.key(),
                "label": category.label(),
                "owned": owned,
                "total": items.len(),
                "closed": owned == items.len(),
                "reach": category.reach().label(),
                "reach_key": reach_key(category.reach()),
                "one_in": odds::one_in(category.rate()),
            })
        })
        .collect();

    let items: Vec<Value> = catalog::CATALOG
        .iter()
        .map(|i| {
            json!({
                "id": i.id,
                "name": i.name,
                "category": i.category.key(),
                "category_label": i.category.label(),
                "week": i.week,
                "note": i.note,
                "owned": ledger.owns(i.id),
                "one_in": odds::one_in(i.category.rate()),
                "reach_key": reach_key(i.category.reach()),
            })
        })
        .collect();

    let set_total = 25usize;
    let set_owned = catalog::CATALOG
        .iter()
        .filter(|i| i.week.is_some() && ledger.owns(i.id))
        .count();

    let reachable_closed = Category::SET
        .iter()
        .filter(|c| c.reach() == Reach::Reachable)
        .all(|c| catalog::in_category(*c).all(|i| ledger.owns(i.id)));
    let banner = if reachable_closed {
        let left = catalog::CATALOG
            .iter()
            .filter(|i| i.week.is_some() && !ledger.owns(i.id))
            .count();
        Some(json!({
            "title": "This is a reasonable place to stop.",
            "body": format!(
                "You have collected {set_owned} of {set_total}. What is left is 1-in-7,813 per vehicle and 1-in-1,562,500 per gold outfit — and the token stays at 1 in 137,500 no matter how many chests you open. {left} items remain, all in tiers the rates do not let you finish."
            ),
        }))
    } else {
        None
    };

    let recent = ctx
        .shared
        .recent
        .lock()
        .map(|r| {
            r.iter()
                .map(|e| {
                    json!({
                        "at": e.at,
                        "kind": e.kind,
                        "detail": e.detail,
                        "ms": e.ms,
                    })
                })
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();

    let last_text = ctx.shared.last_text.lock().map(|s| s.clone()).unwrap_or_default();
    let last_error = ctx.shared.last_error.lock().map(|s| s.clone()).unwrap_or_default();
    let window = ctx.shared.window.lock().map(|s| s.clone()).unwrap_or_default();

    let mut warnings = ctx
        .warnings
        .lock()
        .map(|w| w.clone())
        .unwrap_or_default();
    if ledger.bad_lines > 0 {
        warnings.push(format!(
            "{} unreadable line(s) in the ledger were skipped; the rest of the history is intact.",
            ledger.bad_lines
        ));
    }
    if !last_error.is_empty() {
        warnings.push(last_error.clone());
    }

    let any_normal = catalog::any_treasure_normal();
    let any_golden = catalog::any_treasure_golden();

    json!({
        "now": now,
        "app": {
            "name": "Doubloon",
            "version": env!("CARGO_PKG_VERSION"),
            "origin": format!("http://127.0.0.1:{}/s/{}/", ctx.port, ctx.token),
            "ledger": ctx.paths.ledger().display().to_string(),
            "config": ctx.paths.config().display().to_string(),
        },
        "season": {
            "id": ctx.schedule.season_id,
            "label": ctx.schedule.season_label,
            "end": ctx.schedule.season_end,
            "end_label": time::format_short(ctx.schedule.season_end),
            "seconds_left": ctx.schedule.seconds_left(now),
            "over": ctx.schedule.over(now),
            "schedule_source": ctx.schedule.source,
        },
        "totals": totals,
        "sessions": stats::sessions(events, 12),
        "insights": insights,
        "passes": passes,
        "session": {
            "chests": session_count,
            "minutes": session_minutes,
            "per_hour": session_rate,
            "last_hit": last_hit,
        },
        "rate": {
            "per_hour": rate,
            "confident": rate.is_some(),
            "source": if session_rate.is_some() { "session" } else { "history" },
        },
        "odds": {
            "token_rate": base,
            "token_one_in": odds::one_in(base),
            "multiplier": token_multiplier,
            "window": window_label,
            "confirmed": confirmed,
            "chance": chance,
            "pct": chance * 100.0,
            "owned": ledger.owns(catalog::TOKEN_ID),
            "one_in_so_far": one_in_so_far,
            "chests_to_50": to_50,
            "hours_to_50": hours_50,
            "curve": curve,
            "any_treasure_one_in_normal": odds::one_in(any_normal),
            "any_treasure_one_in_golden": odds::one_in(any_golden),
        },
        "set": {
            "owned": set_owned,
            "total": set_total,
            "tiers": tiers,
            "items": items,
            "banner": banner,
        },
        "live": {
            "status": ctx.shared.status_label(),
            "running": ctx.shared.running.load(std::sync::atomic::Ordering::Relaxed),
            "window": window,
            "captures": ctx.shared.captures.load(std::sync::atomic::Ordering::Relaxed),
            "ocr_runs": ctx.shared.ocr_runs.load(std::sync::atomic::Ordering::Relaxed),
            "ocr_ms": ctx.shared.ocr_ms.load(std::sync::atomic::Ordering::Relaxed),
            "last_text": last_text,
            "recent": recent,
        },
        "config": cfg,
        "warnings": warnings,
    })
}

/// The after-game numbers. None of this belongs in the overlay: it is what you
/// look at once you are done, not while you are playing.
fn insights_json(
    events: &[ChestEvent],
    chests: u64,
    now: i64,
    session_start: i64,
    session_count: u64,
) -> Value {
    // Streaks roll over at the player's midnight, not UTC's.
    let tz = crate::sys::local_offset_secs();
    let local_midnight = (now + tz).div_euclid(86_400) * 86_400 - tz;
    // A minute of lead-in so a burst session (every chest in the same second)
    // still draws a rise instead of a filled rectangle at full height. With no
    // session, the curve stays empty: filling it with the last hour made a card
    // labelled "This session" show 22 chests while the session counter said 0.
    let curve = if session_count > 0 {
        stats::cumulative(events, session_start.saturating_sub(60), now, 24)
    } else {
        Vec::new()
    };
    let ladder = [
        10u64, 25, 50, 100, 250, 500, 1_000, 2_500, 5_000, 10_000,
    ];
    let milestone_next = ladder.iter().copied().find(|m| *m > chests);
    let milestones: Vec<u64> = ladder.iter().copied().filter(|m| *m <= chests).collect();
    let (streak_days, longest_streak) = stats::day_streak(events, now, tz);

    json!({
        "hourly": stats::hourly(events, now, 12),
        "daily": stats::daily(events, now, tz, 7),
        "curve": curve,
        "streak_days": streak_days,
        "longest_streak": longest_streak,
        "best_streak": stats::best_streak(events),
        "today": stats::since(events, local_midnight),
        "week": stats::since(events, local_midnight - 6 * 86_400),
        "milestone_next": milestone_next,
        "milestones": milestones,
        "ladder": ladder,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use doubloon_core::model::ContainerType;

    fn ev(at: i64, multiplier_at: i64) -> ChestEvent {
        let mut e = ChestEvent::live("m", 1, at, ContainerType::Normal);
        e.opened_at = if multiplier_at > 0 {
            multiplier_at as f64
        } else {
            at as f64
        };
        e
    }

    #[test]
    fn a_million_chests_is_still_not_steady() {
        let schedule = Schedule::embedded();
        let now = time::parse_utc("2026-12-02T12:00:00Z").unwrap();
        let events: Vec<ChestEvent> = (0..10_000).map(|_| ev(now, 0)).collect();
        let p = token_chance(&events, &schedule);
        assert!((p - 0.0699).abs() < 0.001, "got {p}");
        assert!(p < 0.5);
    }

    #[test]
    fn boosts_are_applied_per_chest_not_globally() {
        let schedule = Schedule::embedded();
        let normal = time::parse_utc("2026-12-02T12:00:00Z").unwrap();
        let boosted = time::parse_utc("2026-12-05T17:00:00Z").unwrap();
        let a = token_chance(&[ev(normal, 0)], &schedule);
        let b = token_chance(&[ev(boosted, 0)], &schedule);
        assert!((b / a - 1.5).abs() < 0.01, "boost ratio {}", b / a);
    }

    #[test]
    fn no_session_means_an_empty_curve() {
        let now = 1_700_000_000;
        let v = insights_json(&[], 0, now, now, 0);
        assert!(v["curve"].as_array().unwrap().is_empty());
    }

    #[test]
    fn a_running_session_draws_a_curve() {
        let now = 1_700_000_000;
        let v = insights_json(&[], 3, now, now - 600, 3);
        assert!(!v["curve"].as_array().unwrap().is_empty());
    }

    #[test]
    fn replay_rows_do_not_invent_a_multiplier() {
        let schedule = Schedule::embedded();
        let mut e = ChestEvent::live("m", 1, 0, ContainerType::Normal);
        e.opened_at = 12.0; // match-relative
        let p = token_chance(&[e], &schedule);
        assert!((p - Category::Token.rate()).abs() < 1e-12);
    }
}
