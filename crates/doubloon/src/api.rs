//! The one object the dashboard reads, and the arithmetic behind its numbers.

use std::sync::{Arc, Mutex, RwLock};

use doubloon_core::catalog::{self, Category, Reach};
use doubloon_core::locker;
use doubloon_core::odds;
use doubloon_core::passes;
use doubloon_core::plan;
use doubloon_core::quests::{self, QuestState};
use doubloon_core::schedule::Schedule;
use doubloon_core::stats;
use doubloon_core::time;
use doubloon_core::vision::Frame;
use doubloon_core::{ChestEvent, Ledger};
use serde_json::{json, Value};

use crate::config::{Config, Paths};
use crate::feed;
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
    /// Quest candidates from that same read, so the Quests tab can offer them
    /// without asking for a second capture.
    pub scan_quests: Mutex<Vec<QuestState>>,
    pub scan_quests_at: Mutex<i64>,
    /// The ledger-derived half of `/api/state`, keyed by ledger revision and the
    /// minute. The dashboard polls every two seconds; history does not change
    /// that often.
    pub derived: Mutex<Option<Arc<Derived>>>,
    /// Optional study mode: records the game window over time for tuning.
    pub study: Arc<crate::study::Study>,
    /// Watches the game window until a chest pop-up appears, then saves it.
    pub calib: Arc<crate::calib::Calibration>,
}

/// Exact chance of at least one token, using the multiplier that was actually
/// live at each chest's timestamp. This is the product-level number: replay rows
/// (match-relative clock) fall back to the base rate rather than inventing one.
pub fn token_chance<'a>(
    events: impl IntoIterator<Item = &'a ChestEvent>,
    schedule: &Schedule,
) -> f64 {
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

/// The ledger-derived half of `/api/state`. Rebuilt when the ledger changes or
/// the minute rolls; between those, every poll serializes these instead of
/// re-walking the whole history.
pub struct Derived {
    revision: u64,
    minute: i64,
    totals: stats::Totals,
    team: stats::TeamSummary,
    /// Goal-mode chests only: the numerator every rate and milestone divides
    /// with, so a Reload match can not inflate them.
    goal_chests: u64,
    sessions: Vec<stats::SessionSummary>,
    insights: Value,
    passes: Vec<Value>,
    quests: quests::Summary,
    /// The Captain's Table: the ranked next moves, priced in probability.
    plan: plan::Plan,
    tiers: Vec<Value>,
    items: Vec<Value>,
    set_owned: usize,
    set_total: usize,
    banner: Option<Value>,
    token_owned: bool,
    chance: f64,
    one_in_so_far: Option<f64>,
    any_normal: f64,
    any_golden: f64,
    session_count: u64,
    session_start: i64,
    last_event_at: i64,
    bad_lines: u64,
}

/// Return the cached derivation, recomputing it only when the ledger revision or
/// the minute changed. The ledger lock is held for the walk, which now happens
/// about once a minute instead of on every two-second poll — so the live thread
/// waiting to append a chest is no longer queued behind the dashboard.
fn derived(ctx: &Ctx, now: i64) -> Arc<Derived> {
    let minute = now.div_euclid(60);
    let ledger = ctx.ledger.lock().unwrap_or_else(|e| e.into_inner());
    let revision = ledger.revision();
    if let Some(cached) = ctx
        .derived
        .lock()
        .ok()
        .and_then(|slot| slot.clone())
        .filter(|d| d.revision == revision && d.minute == minute)
    {
        return cached;
    }
    let fresh = Arc::new(derive(ctx, &ledger, now, minute));
    if let Ok(mut slot) = ctx.derived.lock() {
        *slot = Some(fresh.clone());
    }
    fresh
}

fn derive(ctx: &Ctx, ledger: &Ledger, now: i64, minute: i64) -> Derived {
    // Replay-authoritative view: a match a replay has described is counted from
    // the replay, never from the live rows that preceded it. `Supersede` already
    // removes those rows at import; this is the guarantee that survives an
    // export/import, a hand edit or a restored backup.
    let rows: Vec<&ChestEvent> = stats::authoritative(ledger.events());
    // `totals` is personal by construction; teammate rows live in `team` and
    // never touch odds, sessions or the daily goal.
    let totals = stats::totals(rows.iter().copied());
    let team = stats::team(rows.iter().copied());
    // Reload and Blitz rows are counted in `totals` under their own keys. Every
    // number the goal is judged by — token odds, today/week, the charts and the
    // session rate the projection divides by — reads the goal list instead, or
    // a Reload match would quietly shorten the odds. This is the one copy the
    // derivation keeps: the readers below take slices.
    let goal: Vec<ChestEvent> = rows
        .iter()
        .filter(|e| e.mode.is_goal() && stats::is_personal(e))
        .map(|e| (*e).clone())
        .collect();

    let session_events = stats::session(goal.iter(), now);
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
        .or(if shared_start > 1_000_000_000 {
            Some(shared_start)
        } else {
            None
        })
        .unwrap_or(now);
    // "Last chest" is the newest row of any kind; the live counter can be ahead
    // of the ledger for the instant between its atomic store and the append, and
    // `state` maxes the two together.
    let last_event_at = rows
        .iter()
        .filter(|e| stats::is_personal(e))
        .map(|e| e.opened_at as i64)
        .max()
        .unwrap_or(0);

    let goal_chests = goal.len() as u64;
    let insights = insights_json(&goal, goal_chests, now, session_start, session_count);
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

    let chance = token_chance(&goal, &ctx.schedule);
    let one_in_so_far = if chance > 0.0 {
        Some(odds::one_in(chance))
    } else {
        None
    };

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

    let quest_summary = quests::summary(ledger.quests().values());
    // The plan reads typed values, not the display JSON. A rename in
    // `insights_json` must not be able to turn a streak into a zero.
    let tz = crate::sys::local_offset_secs();
    let local_midnight = (now + tz).div_euclid(86_400) * 86_400 - tz;
    let today = stats::since(&goal, local_midnight);
    let (streak, _) = stats::day_streak(&goal, now, tz);
    let best_streak = stats::best_streak(&goal);
    let passes_left: u64 = passes::PASSES
        .iter()
        .map(|def| {
            let saved = ledger.pass(def.id);
            passes::track_len(def, saved).saturating_sub(saved.map(|p| p.level).unwrap_or(0)) as u64
        })
        .sum();
    let owned: Vec<&'static str> = catalog::CATALOG
        .iter()
        .filter(|i| ledger.owns(i.id))
        .map(|i| i.id)
        .collect();
    // The plan quotes the same rate the dashboard does: a trustworthy session
    // rate when there is one, the all-time rate otherwise. Never a guess.
    let session_minutes = ((now - session_start).max(0) / 60) as u64;
    let session_rate = if stats::rate_trustworthy(session_count, session_minutes) {
        Some(session_count as f64 * 60.0 / session_minutes as f64)
    } else {
        None
    };
    let all_rate = stats::per_hour(goal_chests, totals.first_unix, totals.last_unix);
    let rate = session_rate.or(all_rate);
    // How long the player actually played on an average day this week. A plan
    // priced on the 46 hours the season has left would assume they never sleep.
    let last_7: u64 = stats::daily(&goal, now, tz, 7).iter().sum();
    let hours_per_day = rate.and_then(|r| (last_7 > 0).then(|| (last_7 as f64 / 7.0) / r));
    let facts = plan::Facts {
        now,
        season_end: ctx.schedule.season_end,
        chests: goal_chests,
        today,
        streak,
        per_hour: rate,
        owned,
        token_owned: ledger.owns(catalog::TOKEN_ID),
        token_activated_at: ledger.token_activated_at(),
        token_chance: chance,
        open_quests: quest_summary.open as u64,
        quest_xp: quest_summary.xp_open,
        passes_left,
        passes_known: passes::PASSES
            .iter()
            .any(|def| ledger.pass(def.id).is_some()),
        boosted_chests: plan::boosted_chests(goal.iter(), &ctx.schedule),
        daily_goal: ctx.cfg.read().map(|c| c.daily_goal as u64).unwrap_or(0),
        hours_per_day,
        best_streak,
        attended: ledger
            .attendance()
            .keys()
            .filter(|id| {
                ctx.schedule
                    .milestones
                    .iter()
                    .any(|m| &m.id == *id && m.attendance())
            })
            .cloned()
            .collect(),
    };
    let plan = plan::build(&facts, &ctx.schedule);

    Derived {
        revision: ledger.revision(),
        minute,
        totals,
        team,
        goal_chests,
        sessions: stats::sessions(rows.iter().copied(), 12),
        insights,
        passes,
        quests: quest_summary,
        plan,
        tiers,
        items,
        set_owned,
        set_total,
        banner,
        token_owned: ledger.owns(catalog::TOKEN_ID),
        chance,
        one_in_so_far,
        any_normal: catalog::any_treasure_normal(),
        any_golden: catalog::any_treasure_golden(),
        session_count,
        session_start,
        last_event_at,
        bad_lines: ledger.bad_lines,
    }
}

/// Price a budget against the current plan. The survival maths belongs to the
/// core, so the page only fetches and formats it.
pub fn whatif(ctx: &Ctx, chests: f64) -> Value {
    let derived = derived(ctx, time::now_unix());
    json!(plan::whatif(&derived.plan, chests))
}

pub fn state(ctx: &Ctx) -> Value {
    let now = time::now_unix();
    let cfg = ctx.cfg.read().map(|c| c.clone()).unwrap_or_default();
    let d = derived(ctx, now);

    // A five-minute sample with three chests extrapolates to a fantasy number.
    // The gate lives in `stats` so the overlay cannot use a looser one.
    let session_minutes = ((now - d.session_start).max(0) / 60) as u64;
    let session_rate = if stats::rate_trustworthy(d.session_count, session_minutes) {
        Some(d.session_count as f64 * 60.0 / session_minutes as f64)
    } else {
        None
    };
    let last_hit = d.last_event_at.max(
        ctx.shared
            .last_hit
            .load(std::sync::atomic::Ordering::Relaxed),
    );
    let all_rate = stats::per_hour(d.goal_chests, d.totals.first_unix, d.totals.last_unix);
    let rate = session_rate.or(all_rate);

    let (window_label, token_multiplier, confirmed) = ctx.schedule.describe(now);
    let base = Category::Token.rate();
    let effective = odds::effective_p(base, token_multiplier);
    let to_50 = odds::chests_for_confidence(effective, 0.5).unwrap_or(0);
    let hours_50 = rate.and_then(|r| odds::hours_for(to_50, r));
    let curve = odds::curve(base, token_multiplier)
        .into_iter()
        .map(|p| json!({ "confidence": p.confidence, "chests": p.chests }))
        .collect::<Vec<_>>();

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

    let last_text = ctx
        .shared
        .last_text
        .lock()
        .map(|s| s.clone())
        .unwrap_or_default();
    let last_error = ctx
        .shared
        .last_error
        .lock()
        .map(|s| s.clone())
        .unwrap_or_default();
    let window = ctx
        .shared
        .window
        .lock()
        .map(|s| s.clone())
        .unwrap_or_default();

    let mut warnings = ctx.warnings.lock().map(|w| w.clone()).unwrap_or_default();
    if d.bad_lines > 0 {
        warnings.push(format!(
            "{} unreadable line(s) in the ledger were skipped; the rest of the history is intact.",
            d.bad_lines
        ));
    }
    if !last_error.is_empty() {
        warnings.push(last_error.clone());
    }

    // The screen `doubloon-eye` last read. The live loop already dropped a read
    // the eye saw move away from; this second guard covers a clock change or a
    // file that stopped being refreshed.
    let menu = ctx
        .shared
        .menu
        .lock()
        .ok()
        .and_then(|slot| slot.clone())
        .filter(|read| now - read.at < 180)
        .map(|read| {
            let mut value = menu_json(&read.menu);
            if let Some(obj) = value.as_object_mut() {
                obj.insert("at".into(), json!(read.at));
                obj.insert("source".into(), json!("doubloon-eye"));
                obj.insert("read_ms".into(), json!(read.ms));
                if !read.window.is_empty() {
                    obj.insert("window".into(), json!(read.window));
                }
            }
            value
        });

    json!({
        "now": now,
        // Changes only when the ledger did. The dashboard uses it to skip a
        // full redraw on a poll that cannot have new history in it.
        "rev": d.revision,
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
        "totals": &d.totals,
        "team": &d.team,
        "sessions": &d.sessions,
        "insights": &d.insights,
        "passes": &d.passes,
        // Quest rows live behind `/api/quests`; the poll only needs the headline
        // so a tab can agree with the ledger without shipping every row.
        "quests": &d.quests,
        "session": {
            "chests": d.session_count,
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
            "chance": d.chance,
            "pct": d.chance * 100.0,
            "owned": d.token_owned,
            "one_in_so_far": d.one_in_so_far,
            "chests_to_50": to_50,
            "hours_to_50": hours_50,
            "curve": curve,
            "any_treasure_one_in_normal": odds::one_in(d.any_normal),
            "any_treasure_one_in_golden": odds::one_in(d.any_golden),
        },
        "plan": &d.plan,
        "set": {
            "owned": d.set_owned,
            "total": d.set_total,
            "tiers": &d.tiers,
            "items": &d.items,
            "banner": &d.banner,
        },
        "menu": menu,
        "eye": {
            // Alive or not, plus the last read even when stale, so a missing
            // menu card has an explanation.
            "running": feed::running(),
            "read": feed::load(&feed::path(&ctx.paths))
                .map(|r| json!({ "at": r.at, "ms": r.ms })),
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

/// A locker or edit-style screen as JSON. Shared by the Scan tab, the live menu
/// card, and the study captures so all three agree on the shape.
pub fn menu_json(m: &doubloon_core::menu::Menu) -> Value {
    json!({
        "kind": m.kind,
        "tab": m.tab,
        "total": m.total,
        "selected": m.selected.as_ref().map(|s| json!({
            "name": s.name,
            "kind": s.kind,
            "rarity": s.rarity,
            "confidence": s.confidence,
        })),
        "styles": m.styles.iter().map(|s| json!({
            "name": s.name,
            "value": s.value,
        })).collect::<Vec<_>>(),
        "edit_of": m.edit_of,
        "set": m.set,
        "description": m.description,
        "claimed": m.claimed,
        "level": m.level,
    })
}

/// The optional locker, as one object. Kept out of `/api/state` on purpose: a
/// 5,000-item locker would otherwise ride along on every two-second poll.
pub fn locker(ctx: &Ctx) -> Value {
    let ledger = ctx.ledger.lock().unwrap_or_else(|e| e.into_inner());
    let mut items: Vec<&locker::Cosmetic> = ledger.cosmetics().values().collect();
    // Sort keys are cached: a 50,000-row locker would otherwise lowercase two
    // names on every comparison.
    items.sort_by_cached_key(|i| (i.name.to_lowercase(), i.id.clone()));
    let kinds: Vec<Value> = locker::KIND_ORDER
        .iter()
        .filter_map(|key| {
            let count = items.iter().filter(|i| i.kind == *key).count();
            if count == 0 {
                None
            } else {
                Some(json!({
                    "key": key,
                    "label": locker::kind_label(key),
                    "count": count,
                }))
            }
        })
        .collect();
    // Rarity is free text from an import, so the tally is built from what is
    // there instead of a fixed list no export has to agree with.
    let mut tally: std::collections::HashMap<&str, u64> = std::collections::HashMap::new();
    for item in &items {
        if !item.rarity.trim().is_empty() {
            *tally.entry(item.rarity.trim()).or_insert(0) += 1;
        }
    }
    let mut rarities: Vec<(&str, u64)> = tally.into_iter().collect();
    rarities.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(b.0)));
    let with_rarity: u64 = rarities.iter().map(|(_, n)| n).sum();
    let rarities: Vec<Value> = rarities
        .into_iter()
        .map(|(name, count)| json!({ "name": name, "count": count }))
        .collect();
    let items: Vec<Value> = items
        .into_iter()
        .map(|i| {
            json!({
                "id": i.id,
                "name": i.name,
                "kind": i.kind,
                "kind_label": locker::kind_label(&i.kind),
                "rarity": i.rarity,
                "source": i.source,
            })
        })
        .collect();
    json!({
        "ok": true,
        "total": items.len(),
        "limit": locker::MAX_ITEMS,
        "kinds": kinds,
        "rarities": rarities,
        "with_rarity": with_rarity,
        "items": items,
    })
}

fn quest_json(q: &QuestState) -> Value {
    json!({
        "id": q.id,
        "title": q.title,
        "group": q.group,
        "have": q.have,
        "want": q.want,
        "left": q.left(),
        "xp": q.xp,
        "remaining_xp": q.remaining_xp(),
        "done": q.is_done(),
        "frac": q.frac(),
        "updated_at": q.updated_at,
        "source": q.source,
    })
}

/// The Quests tab's one object: open and done totals, the tracked rows, and the
/// candidates from the last whole-screen read. Kept out of `/api/state` for the
/// same reason the locker is: the poll should not carry rows the open tab is not
/// looking at.
pub fn quests_json(ctx: &Ctx) -> Value {
    let ledger = ctx.ledger.lock().unwrap_or_else(|e| e.into_inner());
    let mut rows: Vec<&QuestState> = ledger.quests().values().collect();
    // Open quests first, then by the heading the game grouped them under.
    rows.sort_by(|a, b| {
        a.is_done()
            .cmp(&b.is_done())
            .then_with(|| a.group.to_lowercase().cmp(&b.group.to_lowercase()))
            .then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase()))
    });
    let summary = quests::summary(rows.iter().copied());
    let scan = ctx
        .scan_quests
        .lock()
        .map(|s| s.clone())
        .unwrap_or_default();
    let scan_at = ctx.scan_quests_at.lock().map(|t| *t).unwrap_or(0);
    json!({
        "ok": true,
        "total": summary.total,
        "open": summary.open,
        "done": summary.done,
        "xp_open": summary.xp_open,
        "xp_done": summary.xp_done,
        "scan_at": scan_at,
        "scan": scan.iter().map(quest_json).collect::<Vec<_>>(),
        "quests": rows.iter().map(|q| quest_json(q)).collect::<Vec<_>>(),
    })
}

/// The rows the battle-royale goal is measured in. `totals` reports Reload and
/// Blitz separately; nothing derived from "how am I doing" — token odds,
/// today/week, the hourly and daily charts, streaks, the session curve or the
/// rate that feeds the projection — may see those rows.
#[cfg(test)]
fn goal_events(events: &[ChestEvent]) -> Vec<ChestEvent> {
    events
        .iter()
        .filter(|e| e.mode.is_goal())
        .cloned()
        .collect()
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
    let ladder = [10u64, 25, 50, 100, 250, 500, 1_000, 2_500, 5_000, 10_000];
    let milestone_next = ladder.iter().copied().find(|m| *m > chests);
    let milestones: Vec<u64> = ladder.iter().copied().filter(|m| *m <= chests).collect();
    let (streak_days, longest_streak) = stats::day_streak(events, now, tz);
    // Fourteen days so the dashboard can compare this week with the one before
    // it, and twelve weeks for the calendar. Both are derived from the same
    // local-day buckets as the seven-day chart, so the numbers cannot disagree.
    let last_14 = stats::daily(events, now, tz, 14);
    let calendar = stats::daily(events, now, tz, 84);
    let week_prev = last_14.iter().take(7).sum::<u64>();
    let best_week = calendar
        .windows(7)
        .map(|w| w.iter().sum::<u64>())
        .max()
        .unwrap_or(0);
    let active_days = calendar.iter().filter(|n| **n > 0).count();

    json!({
        "hourly": stats::hourly(events, now, 12),
        "daily": stats::daily(events, now, tz, 7),
        "week_prev": week_prev,
        "calendar": calendar,
        "calendar_days": 84,
        "active_days": active_days,
        "best_week": best_week,
        // A habit profile over the whole ledger, not another recent window.
        "hours": stats::by_hour(events, tz),
        "best_day": stats::best_day(events, tz)
            .map(|(at, chests)| json!({ "at": at, "chests": chests })),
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
    use doubloon_core::model::{ContainerType, Disposition, GameMode};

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
        // The final session is the confirmed 10x window, not the 1.5x the
        // schedule carried before Epic published the rates.
        assert!((b / a - 10.0).abs() < 0.01, "boost ratio {}", b / a);
        assert!(
            (1.0 / b - 13_750.0).abs() < 0.5,
            "one chest is 1 in {}",
            1.0 / b
        );
    }

    #[test]
    fn no_session_means_an_empty_curve() {
        let now = 1_700_000_000;
        let v = insights_json(&[], 0, now, now, 0);
        assert!(v["curve"].as_array().unwrap().is_empty());
    }

    #[test]
    fn calendar_and_previous_week_agree_with_the_history() {
        let now = 1_700_000_000;
        let old = ev(now - 8 * 86_400, 0);
        let v = insights_json(&[old], 1, now, now, 0);
        assert_eq!(v["calendar"].as_array().unwrap().len(), 84);
        assert_eq!(v["calendar_days"], 84);
        // Eight days back is outside this rolling week but inside the one before
        // it, which is exactly what the Overview comparison reads.
        assert_eq!(v["week"], 0);
        assert_eq!(v["week_prev"], 1);
        assert_eq!(v["best_week"], 1);
        assert_eq!(v["active_days"], 1);
    }

    #[test]
    fn a_running_session_draws_a_curve() {
        let now = 1_700_000_000;
        let v = insights_json(&[], 3, now, now - 600, 3);
        assert!(!v["curve"].as_array().unwrap().is_empty());
    }

    #[test]
    fn other_modes_never_reach_the_goal_numbers() {
        let schedule = Schedule::embedded();
        let now = time::parse_utc("2026-12-02T18:00:00Z").unwrap();
        let br = ev(now, 0);
        let reload = ev(now - 60, 0).in_mode(GameMode::Reload);
        let blitz = ev(now - 30, 0).in_mode(GameMode::Blitz);
        let all = vec![br.clone(), reload, blitz];

        // The filter every goal-facing number in `state()` reads.
        let goal = goal_events(&all);
        assert_eq!(goal.len(), 1, "only the battle-royale chest is the goal");

        // Today/week, the hourly and daily charts and the streaks see one chest.
        let v = insights_json(&goal, 1, now, now - 120, 1);
        assert_eq!(v["today"], 1);
        assert_eq!(v["week"], 1);
        assert_eq!(v["hourly"].as_array().unwrap().last(), Some(&json!(1)));
        assert_eq!(v["daily"].as_array().unwrap().last(), Some(&json!(1)));
        assert_eq!(v["best_streak"], 1);

        // Token odds are the BR chest's alone: the other two cannot shorten them.
        let g = token_chance(&goal, &schedule);
        assert!((g - token_chance(&[br], &schedule)).abs() < 1e-15);
        assert!(
            token_chance(&all, &schedule) > g,
            "unfiltered rows would inflate it"
        );
    }

    #[test]
    fn broken_chests_roll_the_token_like_searched_ones() {
        let schedule = Schedule::embedded();
        let now = time::parse_utc("2026-12-02T12:00:00Z").unwrap();
        let mut broken = ev(now, 0);
        broken.disposition = Disposition::Broken;
        let a = token_chance(&[broken], &schedule);
        let b = token_chance(&[ev(now, 0)], &schedule);
        assert!((a - b).abs() < 1e-15, "{a} vs {b}");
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
