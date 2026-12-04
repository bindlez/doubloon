//! The Captain's Table: the one place that answers "what now?".
//!
//! Doubloon already knows how many chests were opened and what the odds are.
//! That is a record. A companion should also make a **decision**, and the only
//! honest way to do that is to price every option in the same currency: the
//! chance it actually happens before the season closes.
//!
//! Two rules keep this from becoming a slot machine with a to-do list:
//!
//! 1. **Guaranteed beats probable.** A login reward or a live-event drop is
//!    worth more than any number of chests, and the plan says so first.
//! 2. **A finite tier can be finished; the token cannot.** The 25-item set is
//!    five independent coupon collections with wildly different rates. The
//!    cheap tiers (loading screens, jam tracks, pickaxes) have a real expected
//!    cost and a real finish line. Gold outfits do not, so they are labelled a
//!    lottery and never given a progress bar.
//!
//! The expected-chest figure is a continuous-time integral of the survival
//! function, `E[N] = ∫₀^∞ (1 − Π(1 − e^(−pᵢt))) dt`, which is the exact
//! coupon-collector expectation when the per-chest probabilities are small
//! (they are: 1:272 down to 1:1,562,500). For `k` equal rates it reduces to
//! `H_k / p`, which is the identity the tests pin it to.

use serde::Serialize;

use crate::catalog::{self, Category, Reach};
use crate::model::ChestEvent;
use crate::schedule::Schedule;

/// Five cosmetic tiers, in the order the pool pays them out.
pub const TIER_COUNT: usize = 5;

/// The rank ladder. It advances only when a whole tier closes, so it cannot be
/// farmed by opening chests that change nothing.
pub const RANKS: [(&str, &str); 6] = [
    ("dockhand", "Dockhand"),
    ("deckhand", "Deckhand"),
    ("lookout", "Lookout"),
    ("navigator", "Navigator"),
    ("quartermaster", "Quartermaster"),
    ("captain", "Captain"),
];

#[derive(Serialize, Clone, Debug)]
pub struct Plan {
    pub headline: String,
    pub subhead: String,
    /// The best thing to do right now. `None` only when there is nothing left
    /// this season worth doing.
    pub primary: Option<Move>,
    /// Every recommendation, best first. `primary` is also `moves[0]`.
    pub moves: Vec<Move>,
    /// The next dated thing that hands out something for free.
    pub appointment: Option<Appointment>,
    /// The Pirate Shop token's activation state. `None` until the token is
    /// owned: ownership and activation are separate ledger facts.
    pub activation: Option<Activation>,
    pub rank: Rank,
    /// The whole rank ladder, from the server. The page renders it; it does not
    /// keep a second copy that can disagree with `rank`.
    pub ladder: Vec<&'static str>,
    pub tiers: Vec<Tier>,
    pub timeline: Vec<TimelineItem>,
    pub badges: Vec<Badge>,
    pub projection: Projection,
    pub rates: Rates,
    pub budget: Budget,
    pub boosted_chests: u64,
}

#[derive(Serialize, Clone, Debug)]
pub struct Move {
    pub id: String,
    /// `window`, `goal`, `quest`, `pass`, `habit`, `honest`.
    pub kind: String,
    pub title: String,
    pub detail: String,
    pub why: String,
    /// The tab that continues the thought, if one does.
    pub cta: Option<String>,
    pub cta_label: Option<String>,
}

#[derive(Serialize, Clone, Debug)]
pub struct Appointment {
    pub id: String,
    pub label: String,
    pub kind: String,
    pub at: i64,
    pub end: Option<i64>,
    pub seconds: i64,
    pub note: String,
    pub confirmed: bool,
    /// Whether the player has marked this guaranteed reward as attended.
    pub attended: bool,
}

#[derive(Serialize, Clone, Debug)]
pub struct Activation {
    /// `unactivated`, `active`, `expired`, or `missed` (the 2026 deadline
    /// passed without an activation).
    pub status: &'static str,
    pub activated_at: Option<i64>,
    pub expires_at: Option<i64>,
    pub hours_left: Option<f64>,
    pub days_left: Option<f64>,
    /// The 2026 activation deadline from the schedule, when it is present.
    pub deadline: Option<i64>,
    pub deadline_passed: bool,
    pub seconds_to_deadline: Option<i64>,
    pub note: String,
    /// The next activation is in 2027; Epic has not published an exact date.
    pub second_window: String,
}

#[derive(Serialize, Clone, Debug)]
pub struct Rank {
    pub key: &'static str,
    pub label: &'static str,
    pub index: usize,
    pub closed: usize,
    pub total: usize,
    pub next: Option<&'static str>,
    pub hint: String,
}

#[derive(Serialize, Clone, Debug)]
pub struct Tier {
    pub key: &'static str,
    pub label: &'static str,
    pub owned: usize,
    pub total: usize,
    /// Per-chest rate for one item in this tier, as "1 in N".
    pub one_in: f64,
    /// Chance that the *next* treasure of any kind is from this tier.
    pub next_one_in: Option<f64>,
    /// Expected chests to close the tier. `None` once closed or impossible.
    pub expected_chests: Option<f64>,
    /// Chance to close inside the projected budget. `None` when no rate yet.
    pub chance: Option<f64>,
    /// Expected hours to close at the measured rate.
    pub hours: Option<f64>,
    pub reach: &'static str,
    pub verdict: &'static str,
    pub closed: bool,
    /// True for the one tier the plan is actually chasing.
    pub chase: bool,
}

#[derive(Serialize, Clone, Debug)]
pub struct TimelineItem {
    pub id: String,
    pub label: String,
    pub kind: String,
    pub at: i64,
    pub end: Option<i64>,
    pub seconds: i64,
    pub note: String,
    pub confirmed: bool,
    pub boost: bool,
    /// Whether attending this pays out a guarantee, so it can be ticked off.
    pub attendable: bool,
    /// Whether this guarantee has been ticked off from the ledger.
    pub attended: bool,
}

#[derive(Serialize, Clone, Debug)]
pub struct Badge {
    pub key: &'static str,
    pub icon: &'static str,
    pub title: &'static str,
    pub desc: &'static str,
    pub got: bool,
}

#[derive(Serialize, Clone, Debug)]
pub struct Projection {
    pub per_hour: Option<f64>,
    pub hours_left: f64,
    /// Measured play, not wall-clock availability.
    pub hours_per_day: Option<f64>,
    /// The hours the plan actually assumes: measured pace across the days left,
    /// or the boosted session if that is longer.
    pub planned_hours: f64,
    pub boost_hours: f64,
    pub chests_left: Option<f64>,
    pub season_over: bool,
}

#[derive(Serialize, Clone, Debug)]
pub struct Rates {
    pub token_one_in: f64,
    /// The best token rate still ahead before the season closes.
    pub best_one_in: f64,
    pub best_label: Option<String>,
    pub best_at: Option<i64>,
    /// How long that best window lasts from now (2 hours for the finale).
    pub best_hours: Option<f64>,
    pub window_one_in: Option<f64>,
    pub window_label: Option<String>,
    pub token_chance: f64,
    pub token_owned: bool,
    pub chests_to_50: Option<u64>,
}

#[derive(Serialize, Clone, Debug)]
pub struct Budget {
    pub default: u64,
    pub max: u64,
}

/// Everything the plan is allowed to know. Deliberately plain numbers: the
/// planner must not reach for a ledger, a clock or a config file itself, or it
/// becomes untestable.
pub struct Facts {
    pub now: i64,
    pub season_end: i64,
    pub chests: u64,
    pub today: u64,
    pub streak: u64,
    pub per_hour: Option<f64>,
    pub owned: Vec<&'static str>,
    pub token_owned: bool,
    /// Separate from ownership: when the token's 14-day shop window started.
    pub token_activated_at: Option<i64>,
    pub token_chance: f64,
    pub open_quests: u64,
    pub quest_xp: u64,
    pub passes_left: u64,
    /// Whether any pass has been read. A blank pass screen is not "195 levels
    /// left"; it is no data, and the plan says so instead of guessing.
    pub passes_known: bool,
    pub boosted_chests: u64,
    pub daily_goal: u64,
    /// Mean chests per active day over the last week, divided by the measured
    /// rate. This is how a plan avoids assuming the player will be online for
    /// every hour the season has left.
    pub hours_per_day: Option<f64>,
    /// Best run of chests without a long gap. A day streak cannot stand in for
    /// it, and the stamp is about chests.
    pub best_streak: u64,
    /// Guaranteed rewards the player has marked as attended, by milestone id.
    pub attended: Vec<String>,
}

/// The rates still standing in one tier. One entry per unowned item.
pub fn remaining_rates(owned: &[&str], category: Category) -> Vec<f64> {
    catalog::in_category(category)
        .filter(|i| i.week.is_some() && !owned.contains(&i.id))
        .map(|_| category.rate())
        .collect()
}

/// Probability that **every** item in `rates` has dropped within `n` chests.
/// Exact product form, computed in log space so a 300,000-chest input keeps
/// its precision.
pub fn p_all(rates: &[f64], n: f64) -> f64 {
    if rates.is_empty() {
        return 1.0;
    }
    if n.is_nan() || n <= 0.0 {
        return 0.0;
    }
    let mut log_survival = 0.0f64;
    for &p in rates {
        if !p.is_finite() || p <= 0.0 {
            continue;
        }
        // 1 - (1-p)^n = -expm1(n * ln(1-p)), accurate for tiny p and any n.
        let one_minus = -((n * (-p).ln_1p()).exp_m1());
        if one_minus <= 0.0 {
            return 0.0;
        }
        log_survival += one_minus.ln();
    }
    log_survival.exp().clamp(0.0, 1.0)
}

/// Expected chests to collect every item whose per-chest rate is in `rates`.
///
/// The survival integral is integrated in log time, because the interesting
/// scale spans six orders of magnitude between a loading screen and a gold
/// outfit. `None` for a rate that cannot produce a number, `Some(0)` when there
/// is nothing left to find.
pub fn expected_chests(rates: &[f64]) -> Option<f64> {
    if rates.is_empty() {
        return Some(0.0);
    }
    if rates.iter().any(|p| !p.is_finite() || *p <= 0.0) {
        return None;
    }
    let p_max = rates.iter().copied().fold(0.0f64, f64::max);
    let p_min = rates.iter().copied().fold(f64::INFINITY, f64::min);
    // Below the fastest item's scale the integrand is ~t·Σp, and above 20
    // lifetimes of the rarest item the tail is far below one chest.
    let t_min = (1e-4 / p_max).max(1e-9);
    let t_max = (20.0 / p_min).max(t_min * 10.0);
    let (lo, hi) = (t_min.ln(), t_max.ln());
    let steps = 2000usize; // even: Simpson's rule
    let h = (hi - lo) / steps as f64;

    let at = |u: f64| -> f64 {
        let t = u.exp();
        let mut log_survival = 0.0f64;
        for &p in rates {
            let one_minus = -((-p * t).exp_m1());
            log_survival += one_minus.ln();
        }
        t * (1.0 - log_survival.exp())
    };

    let mut sum = at(lo) + at(hi);
    for i in 1..steps {
        let weight = if i % 2 == 0 { 2.0 } else { 4.0 };
        sum += weight * at(lo + h * i as f64);
    }
    let estimate = sum * h / 3.0;
    (estimate.is_finite() && estimate >= 0.0).then_some(estimate)
}

/// Chests opened inside a window that actually boosted a rate. This is the
/// only "event participation" fact the ledger can honestly supply.
pub fn boosted_chests<'a>(
    events: impl IntoIterator<Item = &'a ChestEvent>,
    schedule: &Schedule,
) -> u64 {
    events
        .into_iter()
        .filter(|e| {
            let at = e.opened_at as i64;
            at > 1_000_000_000 && e.mode.is_goal() && schedule.boost_at(at).is_some()
        })
        .count() as u64
}

/// A category name that reads as a set in a sentence. The catalog labels are
/// singular because they name one reward.
fn plural_key(key: &str) -> &'static str {
    match key {
        "outfit" => "gold outfits",
        "vehicle" => "vehicles & decals",
        "pickaxe" => "pickaxes & back blings",
        "jam_track" => "jam tracks",
        "loading_screen" => "loading screens",
        "gizmo" => "gizmos",
        _ => "tokens",
    }
}

fn plural(category: Category) -> &'static str {
    plural_key(category.key())
}

fn pct(p: f64) -> String {
    if p <= 0.0 {
        "0%".to_string()
    } else if p < 0.0001 {
        "<0.01%".to_string()
    } else if p < 0.01 {
        format!("{:.4}%", p * 100.0)
    } else {
        format!("{:.2}%", p * 100.0)
    }
}

fn whole(n: f64) -> String {
    let n = n.max(0.0);
    if n >= 1_000_000.0 {
        format!("{:.1}M", n / 1_000_000.0)
    } else if n >= 10_000.0 {
        format!("{:.0}k", n / 1_000.0)
    } else {
        format!("{:.0}", n)
    }
}

/// An exact count with thousands separators. A published rate like 1 in
/// 13,750 must not be rounded to "14k" in the one sentence that quotes it.
fn exact(n: f64) -> String {
    let digits = (n.max(0.0).round() as u64).to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

fn hours_text(h: f64) -> String {
    if h >= 48.0 {
        format!("{:.0} days", h / 24.0)
    } else if h >= 1.0 {
        format!("{:.1} h", h)
    } else {
        format!("{:.0} min", h * 60.0)
    }
}

fn rank_for(closed: usize, tiers: &[Tier]) -> Rank {
    let index = closed.min(TIER_COUNT);
    let (key, label) = RANKS[index];
    let next = if index + 1 < RANKS.len() {
        Some(RANKS[index + 1].1)
    } else {
        None
    };
    let hint = tiers
        .iter()
        .filter(|t| !t.closed && t.reach == "reachable" && t.expected_chests.is_some())
        .min_by(|a, b| {
            a.expected_chests
                .unwrap_or(f64::INFINITY)
                .total_cmp(&b.expected_chests.unwrap_or(f64::INFINITY))
        })
        .map(|t| {
            format!(
                "Close the {} (~{} chests) to reach {}.",
                plural_key(t.key),
                whole(t.expected_chests.unwrap_or(0.0)),
                next.unwrap_or("the next rank")
            )
        })
        .unwrap_or_else(|| {
            if closed >= TIER_COUNT {
                "Every tier is closed. The hold is full.".to_string()
            } else {
                "The remaining tiers are lotteries, not finish lines.".to_string()
            }
        });
    Rank {
        key,
        label,
        index,
        closed,
        total: TIER_COUNT,
        next,
        hint,
    }
}

fn build_tiers(
    owned: &[&str],
    budget: Option<f64>,
    chase: Option<Category>,
    per_hour: Option<f64>,
) -> Vec<Tier> {
    Category::SET
        .iter()
        .map(|&category| {
            let all: Vec<&'static str> = catalog::in_category(category)
                .filter(|i| i.week.is_some())
                .map(|i| i.id)
                .collect();
            let total = all.len();
            let got = all.iter().filter(|id| owned.contains(id)).count();
            let rates = remaining_rates(owned, category);
            let closed = rates.is_empty();
            let expected = if closed {
                Some(0.0)
            } else {
                expected_chests(&rates)
            };
            let chance = match (closed, budget, expected) {
                (true, _, _) => Some(1.0),
                (false, Some(n), _) => Some(p_all(&rates, n)),
                _ => None,
            };
            let hours = match (expected, per_hour, closed) {
                (Some(e), Some(rate), false) => crate::odds::hours_for(e.ceil() as u64, rate),
                _ => None,
            };
            let next_one_in = if closed {
                None
            } else {
                let sum: f64 = rates.iter().sum();
                (sum > 0.0).then(|| 1.0 / sum)
            };
            let verdict = if closed {
                "Closed"
            } else {
                match category.reach() {
                    Reach::Lottery => "Lottery",
                    Reach::TreasureHoursOnly => "Treasure Hours only",
                    _ => match chance {
                        Some(c) if c >= 0.5 => "In reach",
                        Some(c) if c >= 0.15 => "A stretch",
                        Some(c) if c >= 0.02 => "Long shot",
                        Some(_) => "Out of reach",
                        None => "Needs a measured rate",
                    },
                }
            };
            Tier {
                key: category.key(),
                label: category.label(),
                owned: got,
                total,
                one_in: crate::odds::one_in(category.rate()),
                next_one_in,
                expected_chests: if closed { None } else { expected },
                chance,
                hours,
                reach: match category.reach() {
                    Reach::Reachable => "reachable",
                    Reach::TreasureHoursOnly => "treasure_hours",
                    Reach::Lottery => "lottery",
                    Reach::Always => "always",
                },
                verdict,
                closed,
                chase: !closed && chase == Some(category),
            }
        })
        .collect()
}

fn timeline(schedule: &Schedule, now: i64) -> Vec<TimelineItem> {
    let mut items: Vec<TimelineItem> = Vec::new();
    for w in &schedule.windows {
        if w.end <= now {
            continue;
        }
        // A live, non-boosting window is still happening: Golden Week puts
        // every item back in the pool, and a player cannot see that context
        // if only boosted windows are allowed on the timeline.
        items.push(TimelineItem {
            id: w.id.clone(),
            label: w.label.clone(),
            kind: if w.boosts() {
                "window".to_string()
            } else {
                "pool".to_string()
            },
            at: w.start,
            end: Some(w.end),
            seconds: (w.start - now).max(0),
            note: w.note.clone(),
            confirmed: w.confirmed,
            boost: w.boosts(),
            attendable: false,
            attended: false,
        });
    }
    for m in &schedule.milestones {
        let last = m.end.unwrap_or(m.at);
        if last <= now {
            continue;
        }
        items.push(TimelineItem {
            id: m.id.clone(),
            label: m.label.clone(),
            kind: m.kind.clone(),
            at: m.at,
            end: m.end,
            seconds: (m.at - now).max(0),
            note: m.note.clone(),
            confirmed: m.confirmed,
            boost: false,
            attendable: m.attendance(),
            attended: false,
        });
    }
    items.sort_by_key(|i| i.at);
    items.truncate(8);
    items
}

fn appointment(timeline: &[TimelineItem], now: i64) -> Option<Appointment> {
    // The nearest dated thing that hands out a reward for being present. A
    // boost window is not an appointment: it multiplies a lottery, it does not
    // guarantee a prize. A finished one is not an appointment either.
    timeline
        .iter()
        .filter(|i| i.attendable)
        .filter(|i| i.end.unwrap_or(i.at) > now)
        .min_by_key(|i| i.at)
        .map(|i| Appointment {
            id: i.id.clone(),
            label: i.label.clone(),
            kind: i.kind.clone(),
            at: i.at,
            end: i.end,
            seconds: i.seconds,
            note: i.note.clone(),
            confirmed: i.confirmed,
            attended: false,
        })
}

fn badges(f: &Facts, tiers: &[Tier]) -> Vec<Badge> {
    let closed = tiers.iter().filter(|t| t.closed).count();
    let badge = |key, icon, title, desc, got| Badge {
        key,
        icon,
        title,
        desc,
        got,
    };
    // The Overview already owns the chest milestones. This grid is the season
    // checklist the Overview does not show: tiers, windows and the token, plus
    // the run of chests that a day streak cannot stand in for.
    vec![
        badge(
            "tier",
            "◈",
            "First tier closed",
            "Finish one five-item tier",
            closed >= 1,
        ),
        badge(
            "three",
            "▦",
            "Three tiers",
            "Close three of five tiers",
            closed >= 3,
        ),
        badge(
            "full",
            "♛",
            "Captain's hold",
            "Close every tier",
            closed >= TIER_COUNT,
        ),
        badge(
            "boosted",
            "⚡",
            "Treasure Hours",
            "Open a chest inside a boosted window",
            f.boosted_chests >= 1,
        ),
        badge(
            "token",
            "☠",
            "Pirate's passage",
            "Find the Pirate Shop Access",
            f.token_owned,
        ),
        badge(
            "streak10",
            "☾",
            "Ten in a row",
            "Ten chests without a long gap",
            f.best_streak >= 10,
        ),
        badge(
            "attended",
            "⚑",
            "In port",
            "Mark all three guaranteed rewards as attended",
            f.attended.len() >= 3,
        ),
    ]
}

/// The token's shop window. Ownership is not activation: a token in the hold
/// does nothing until the player starts the 14-day window by hand.
fn activation(f: &Facts, schedule: &Schedule) -> Option<Activation> {
    if !f.token_owned {
        return None;
    }
    const WINDOW: i64 = 14 * 86_400;
    let deadline = schedule
        .milestones
        .iter()
        .find(|m| m.id == "pirate-shop-deadline")
        .map(|m| m.at);
    let deadline_passed = deadline.map(|d| f.now >= d).unwrap_or(false);
    let expires_at = f.token_activated_at.map(|at| at + WINDOW);
    let active = matches!((f.token_activated_at, expires_at), (Some(at), Some(end)) if at <= f.now && f.now < end);
    let expired = expires_at.map(|end| f.now >= end).unwrap_or(false);
    let status = if expired {
        "expired"
    } else if active {
        "active"
    } else if deadline_passed {
        "missed"
    } else {
        "unactivated"
    };
    let hours_left = if active {
        expires_at.map(|end| (end - f.now).max(0) as f64 / 3_600.0)
    } else {
        None
    };
    let note = match status {
        "active" => format!(
            "V-Bucks items are free in the Item Shop until {} UTC. That is the 14-day activation window, not a second token.",
            crate::time::format_short(expires_at.unwrap_or(f.now))
        ),
        "expired" => format!(
            "The first 14-day shop window closed on {} UTC. The next activation is in 2027.",
            crate::time::format_short(expires_at.unwrap_or(f.now))
        ),
        "missed" => format!(
            "The 2026 activation deadline passed on {} UTC. The token is still in the hold; the next activation is in 2027.",
            crate::time::format_short(deadline.unwrap_or(f.now))
        ),
        _ => match deadline {
            Some(d) => format!(
                "Owning the token is not activation. Activate by {} UTC to start 14 days of free V-Bucks items.",
                crate::time::format_short(d)
            ),
            None => "Owning the token is not activation. Activate it to start 14 days of free V-Bucks items."
                .to_string(),
        },
    };
    Some(Activation {
        status,
        activated_at: f.token_activated_at,
        expires_at,
        hours_left,
        days_left: hours_left.map(|h| h / 24.0),
        deadline,
        deadline_passed,
        seconds_to_deadline: deadline.map(|d| (d - f.now).max(0)),
        note,
        second_window:
            "A second activation is available in 2027; Epic has not published its exact start date."
                .to_string(),
    })
}

/// Build the plan. Pure: every input is a fact, every output is a decision.
pub fn build(f: &Facts, schedule: &Schedule) -> Plan {
    let hours_left = ((f.season_end - f.now).max(0) as f64) / 3_600.0;
    let season_over = f.now >= f.season_end;
    let days_left = hours_left / 24.0;
    // Room for the boosted session is a real plan even when the last week was
    // quiet: the app tells the player to be there, so it should price it.
    let boost_hours: f64 = schedule
        .windows
        .iter()
        .filter(|w| w.boosts() && w.end > f.now)
        .map(|w| ((w.end - w.start.max(f.now)).max(0) as f64) / 3_600.0)
        .sum();
    // Playtime, not uptime. A player who plays two hours a day does not open
    // the 46 hours of chests the season has left, and a plan that says so is
    // lying with a straight face.
    // A quiet week is not zero skill and it is not zero play either. With no
    // chests this week, the plan falls back to the boosted session it tells the
    // player to attend, not to "0% before the close".
    let baseline_hours = f.hours_per_day.map(|h| h * days_left).unwrap_or(0.0);
    let planned_hours = if season_over {
        0.0
    } else {
        baseline_hours.max(boost_hours).min(hours_left)
    };
    let chests_left = f.per_hour.map(|r| r * planned_hours);
    let chest_hint = chests_left.unwrap_or(300.0).clamp(0.0, 20_000.0);

    // The cheapest **reachable** tier is the chase. A vehicle or a gold outfit
    // is cheaper than nothing only in the sense that a lottery ticket is a
    // purchase; recommending it would be the progress bar this app refuses to
    // draw.
    let cheapest = Category::SET
        .iter()
        .filter(|c| c.reach() == Reach::Reachable)
        .filter_map(|&c| {
            let rates = remaining_rates(&f.owned, c);
            if rates.is_empty() {
                None
            } else {
                expected_chests(&rates).map(|e| (c, e))
            }
        })
        .min_by(|a, b| a.1.total_cmp(&b.1).then_with(|| a.0.cmp(&b.0)));
    let chase = if season_over {
        None
    } else {
        cheapest.map(|(c, _)| c)
    };
    let mut tiers = build_tiers(&f.owned, chests_left, chase, f.per_hour);
    if season_over {
        // A probability against a closed pool is not a plan. Keep the record of
        // what was collected, drop the odds that can no longer happen.
        for tier in &mut tiers {
            if !tier.closed {
                tier.chance = None;
                tier.verdict = "Season closed";
                tier.hours = None;
            }
        }
    }
    let closed = tiers.iter().filter(|t| t.closed).count();
    let rank = rank_for(closed, &tiers);
    let ladder: Vec<&'static str> = RANKS.iter().map(|(_, label)| *label).collect();
    let mut timeline = timeline(schedule, f.now);
    for item in &mut timeline {
        item.attended = f.attended.iter().any(|id| id == &item.id);
    }
    let appointment = appointment(&timeline, f.now).map(|mut a| {
        a.attended = f.attended.iter().any(|id| id == &a.id);
        a
    });
    let activation = activation(f, schedule);

    let current_window = schedule.boost_at(f.now);
    let current = current_window.map(|w| (w.label.clone(), w.multiplier(Category::Token)));
    let best_window = schedule
        .windows
        .iter()
        .filter(|w| w.boosts() && w.end > f.now)
        .fold(None::<&crate::schedule::Window>, |best, w| match best {
            None => Some(w),
            Some(b) => {
                let (bw, ww) = (b.multiplier(Category::Token), w.multiplier(Category::Token));
                if ww > bw || (ww == bw && w.start < b.start) {
                    Some(w)
                } else {
                    Some(b)
                }
            }
        });
    // The coin-flip figure quotes the best rate still available, which is the
    // one a player can plan around.
    let best_multiplier = best_window
        .map(|w| w.multiplier(Category::Token))
        .unwrap_or(1.0);
    let rates = Rates {
        token_one_in: crate::odds::one_in(Category::Token.rate()),
        best_one_in: best_window
            .map(|_| crate::odds::one_in(Category::Token.rate() * best_multiplier))
            .unwrap_or(crate::odds::one_in(Category::Token.rate())),
        best_label: best_window.map(|w| w.label.clone()),
        best_at: best_window.and_then(|w| (w.start > f.now).then_some(w.start)),
        best_hours: best_window.map(|w| ((w.end - w.start.max(f.now)).max(0) as f64) / 3_600.0),
        window_one_in: current
            .as_ref()
            .map(|(_, m)| crate::odds::one_in(Category::Token.rate() * m)),
        window_label: current.as_ref().map(|(l, _)| l.clone()),
        token_chance: f.token_chance,
        token_owned: f.token_owned,
        chests_to_50: crate::odds::chests_for_confidence(
            crate::odds::effective_p(Category::Token.rate(), best_multiplier),
            0.5,
        ),
    };

    let mut moves: Vec<Move> = Vec::new();

    // 1. A live window is the only moment "open a chest now" is the best move.
    if let Some(window) = current_window {
        let multiplier = window.multiplier(Category::Token);
        let one_in = crate::odds::one_in(Category::Token.rate() * multiplier);
        let hours = ((window.end - f.now).max(0) as f64) / 3_600.0;
        let expected = f.per_hour.map(|r| r * hours);
        let within = expected.map(|n| {
            crate::odds::p_at_least_one(
                crate::odds::effective_p(Category::Token.rate(), multiplier),
                n,
            )
        });
        let detail = match expected {
            Some(n) => format!(
                "Pirate Shop Access is 1 in {} right now. The {} left is about {} chests at your measured pace.",
                exact(one_in),
                hours_text(hours),
                exact(n)
            ),
            None => format!(
                "Pirate Shop Access is 1 in {} right now, with {} left in the window. Play a few minutes and the table can price the chests.",
                exact(one_in),
                hours_text(hours)
            ),
        };
        let why = match within {
            Some(p) => format!(
                "That is a {} shot at the token — the best window the season has left, and still a lottery ticket.",
                pct(p)
            ),
            None => "The odds need a measured pace first; the rate does not need one.".to_string(),
        };
        moves.push(Move {
            id: "window-now".into(),
            kind: "window".into(),
            title: format!("The {} rate is live", window.label),
            detail,
            why,
            cta: Some("odds".into()),
            cta_label: Some("See the token maths".into()),
        });
    } else if let Some(window) = best_window.filter(|w| w.start > f.now) {
        let multiplier = window.multiplier(Category::Token);
        let one_in = crate::odds::one_in(Category::Token.rate() * multiplier);
        moves.push(Move {
            id: "window".into(),
            kind: "window".into(),
            title: format!("Block out {}", window.label),
            detail: format!(
                "When it opens, Pirate Shop Access drops to 1 in {} — {} the normal rate.",
                exact(one_in),
                if multiplier >= 2.0 {
                    format!("{:.0}×", multiplier)
                } else {
                    "above".to_string()
                }
            ),
            why: "Boosted chests are the only time the token odds move. Everything else is the same independent trial."
                .into(),
            cta: Some("odds".into()),
            cta_label: Some("Compare the rates".into()),
        });
    }

    // 2. An owned but unactivated token is guaranteed value with a deadline.
    //    It outranks every chest grind, but not a live guaranteed event or a
    //    boost window that is already open.
    if let Some(a) = &activation {
        if a.status == "unactivated" && !a.deadline_passed {
            let deadline = a
                .deadline
                .map(crate::time::format_short)
                .unwrap_or_else(|| "the published deadline".to_string());
            moves.push(Move {
                id: "activate-token".into(),
                kind: "activation".into(),
                title: "Put the Pirate Shop token to work".into(),
                detail: format!(
                    "Activate it by {deadline}. The window is 14 days of free V-Bucks items; it starts when you activate, not when the token dropped."
                ),
                why: "Activation is guaranteed value. Unlike a chest, it does not depend on a rate or a roll."
                    .into(),
                cta: None,
                cta_label: None,
            });
        }
    }

    // 3. The closest reachable tier: the only goal with a finish line.
    if let Some((category, expected)) = cheapest.filter(|_| !season_over) {
        let rates = remaining_rates(&f.owned, category);
        let left = rates.len();
        let chance = chests_left.map(|n| p_all(&rates, n));
        let tier = tiers.iter().find(|t| t.key == category.key());
        let got = tier.map(|t| t.owned).unwrap_or(0);
        let hours = f
            .per_hour
            .and_then(|r| crate::odds::hours_for(expected.ceil() as u64, r));
        let detail = match (hours, f.per_hour) {
            (Some(h), Some(_)) => format!(
                "{} of {} found. Expect about {} chests to finish the last {} — {} at your measured pace.",
                got,
                tier.map(|t| t.total).unwrap_or(5),
                whole(expected),
                left,
                hours_text(h)
            ),
            _ => format!(
                "{} of {} found. Expect about {} chests to finish the last {}. Play a few minutes and the table will price the hours too.",
                got,
                tier.map(|t| t.total).unwrap_or(5),
                whole(expected),
                left
            ),
        };
        moves.push(Move {
            id: "tier".into(),
            kind: "goal".into(),
            title: format!("Close the {}", plural(category)),
            detail,
            why: match chance {
                Some(c) => format!(
                    "It is the cheapest reachable tier left, and its drops are the pool's most common. A {} chance before the season closes.",
                    pct(c)
                ),
                None => "It is the cheapest reachable tier left, and its drops are the pool's most common. The odds need a measured pace first."
                    .to_string(),
            },
            cta: Some("collection".into()),
            cta_label: Some("Open the collection".into()),
        });
    }

    // 4. The honest token line, always present unless it is already owned.
    if !f.token_owned {
        moves.push(Move {
            id: "token".into(),
            kind: "honest".into(),
            title: "The token is not a progress bar".into(),
            detail: format!(
                "{} chests so far is a {} chance. Even at the best rate of the season, a coin-flip needs {} chests.",
                exact(f.chests as f64),
                pct(f.token_chance),
                rates
                    .chests_to_50
                    .map(|n| exact(n as f64))
                    .unwrap_or_else(|| "an unbounded number of".into())
            ),
            why: "Chests are independent trials. Doubloon will not draw a bar for a number that has no memory."
                .into(),
            cta: Some("odds".into()),
            cta_label: Some("Open the odds lab".into()),
        });
    }

    // 5. Passes end with the season, and XP is the one currency luck does not
    //    control.
    if f.passes_known && f.passes_left > 0 {
        moves.push(Move {
            id: "passes".into(),
            kind: "pass".into(),
            title: format!("{} pass levels end with the season", f.passes_left),
            detail:
                "Battle, Music and OG all level from the same Season XP, so one match moves all three tracks."
                    .into(),
            why: "Levels are bought with XP, not odds. They are the part of the season a plan can actually finish."
                .into(),
            cta: Some("passes".into()),
            cta_label: Some("Open the passes".into()),
        });
    } else if !f.passes_known && !season_over {
        moves.push(Move {
            id: "read-passes".into(),
            kind: "pass".into(),
            title: "The pass tracks are unread".into(),
            detail:
                "Doubloon has no level for Battle, Music or OG yet, so it cannot price what is left there."
                    .into(),
            why: "One scan writes the levels. Then the table knows whether the clock or the XP is the problem."
                .into(),
            cta: Some("scan".into()),
            cta_label: Some("Read a pass screen".into()),
        });
    }

    // 6. Open quests are XP already on the table.
    if f.open_quests > 0 && f.quest_xp > 0 {
        moves.push(Move {
            id: "quests".into(),
            kind: "quest".into(),
            title: format!("Bank {} XP in open quests", whole(f.quest_xp as f64)),
            detail: format!(
                "{} quests are still open and their XP feeds every pass track.",
                f.open_quests
            ),
            why: "This XP is already owed to you. It is the cheapest thing left to collect.".into(),
            cta: Some("quests".into()),
            cta_label: Some("Open the quests".into()),
        });
    }

    // 7. The habit nudge, last and small. A streak is a reason to play, not a
    //    reason to lie about the odds.
    if !season_over && f.today < f.daily_goal.max(1) {
        if f.streak > 0 {
            moves.push(Move {
                id: "streak".into(),
                kind: "habit".into(),
                title: format!("Keep the {} day streak alive", f.streak),
                detail: format!(
                    "{} chests today{}.",
                    f.today,
                    if f.daily_goal > 0 {
                        format!(" of a {} chest daily target", f.daily_goal)
                    } else {
                        String::new()
                    }
                ),
                why: "A streak is a record of showing up. It is allowed to be the whole reason for one match."
                    .into(),
                cta: None,
                cta_label: None,
            });
        } else if f.today == 0 {
            moves.push(Move {
                id: "start".into(),
                kind: "habit".into(),
                title: "Open one chest to start today".into(),
                detail: "The ledger is empty for today.".into(),
                why: "One chest is a real sample; zero is the only number that cannot be analysed."
                    .into(),
                cta: None,
                cta_label: None,
            });
        }
    }

    // After the last chest there can still be one appointment left. A final
    // event is not a chest pool; it is the last guaranteed thing on the
    // calendar, and it must not disappear when the odds do.
    // The next thing that *starts* paying out, which is not always the next
    // appointment: a login window can still be open when the finale is minutes
    // away, and the finale is the thing that needs a move.
    let next_start = timeline
        .iter()
        .filter(|i| matches!(i.kind.as_str(), "event" | "login" | "drops"))
        .filter(|i| i.at > f.now)
        .min_by_key(|i| i.at);
    let imminent = next_start.filter(|i| i.at - f.now <= 6 * 3_600);

    if season_over {
        if let Some(a) = imminent {
            moves.push(Move {
                id: "finale".into(),
                kind: "event".into(),
                title: format!("Get in for {}", a.label),
                detail: a.note.clone(),
                why: "The chest pool is closed, but this still hands out something guaranteed. It is the last line on the calendar that does."
                    .into(),
                cta: None,
                cta_label: None,
            });
        }
    }

    // A live window outranks everything: it is the only move with a deadline
    // measured in minutes. Otherwise the tier goal leads.
    let order = |m: &Move| match m.kind.as_str() {
        "event" => 0,
        "window" if current.is_some() => 0,
        "activation" => 1,
        "goal" => 2,
        "window" => 3,
        "pass" => 4,
        "quest" => 5,
        "honest" => 6,
        "habit" => 7,
        _ => 8,
    };
    moves.sort_by_key(order);

    let primary = if season_over {
        moves
            .iter()
            .find(|m| m.id == "finale")
            .or_else(|| moves.iter().find(|m| m.id == "activate-token"))
            .cloned()
    } else {
        moves.first().cloned()
    };
    // No chest advice survives the pool it was priced against.
    let moves = if season_over {
        moves
            .into_iter()
            .filter(|m| m.id == "finale" || m.id == "activate-token")
            .collect()
    } else {
        moves
    };

    let activation_pending = activation
        .as_ref()
        .is_some_and(|a| a.status == "unactivated" && !a.deadline_passed);
    let activation_active = activation.as_ref().is_some_and(|a| a.status == "active");
    let headline = if imminent.is_some() {
        "The next drop is on the clock.".to_string()
    } else if season_over {
        "The season is in the ledger.".to_string()
    } else if appointment
        .as_ref()
        .map(|a| a.seconds <= 96 * 3_600)
        .unwrap_or(false)
    {
        "Saturday is worth more than any chest.".to_string()
    } else if activation_pending {
        "The token is in the hold. Put it to work.".to_string()
    } else if activation_active {
        "The Pirate Shop window is open.".to_string()
    } else if f.token_owned {
        "The token is in the hold.".to_string()
    } else if chase.is_none() {
        "The reachable tiers are closed.".to_string()
    } else {
        "Aim at the tier that can close.".to_string()
    };

    let subhead = if let Some(a) = imminent {
        format!(
            "{} from now: {}. It pays out something a chest cannot promise — the odds are still a lottery, the calendar is not.",
            hours_text((a.at - f.now) as f64 / 3_600.0),
            a.label
        )
    } else if season_over {
        "The last chest is counted and nothing here expires retroactively. Point schedule.json at the next pool when Epic posts it; the ledger and the maths carry over."
            .to_string()
    } else if let Some(a) = appointment.as_ref().filter(|a| a.seconds <= 96 * 3_600) {
        format!(
            "{} from now: {}. It pays out something a chest cannot promise — the odds are still a lottery, the calendar is not.",
            hours_text(a.seconds as f64 / 3_600.0),
            a.label
        )
    } else if let Some(a) = &activation {
        a.note.clone()
    } else if f.token_owned {
        "Activate it before 16 Dec 00:00 UTC and the Item Shop is free for 14 days. The 2027 window is the next one."
            .to_string()
    } else {
        "The chart is priced on the hours you actually play, not every hour the season has left. Gold outfits and vehicles are lotteries; the table prices both the same way: a chance, not a vibe."
            .to_string()
    };

    let badges = badges(f, &tiers);
    let projection = Projection {
        per_hour: f.per_hour,
        hours_left,
        hours_per_day: f.hours_per_day,
        planned_hours,
        boost_hours,
        chests_left,
        season_over,
    };
    let budget = Budget {
        default: if season_over || chests_left.is_none() {
            0
        } else {
            chest_hint.round() as u64
        },
        max: 20_000,
    };

    Plan {
        headline,
        subhead,
        primary,
        moves,
        appointment,
        activation,
        rank,
        ladder,
        tiers,
        timeline,
        badges,
        projection,
        rates,
        budget,
        boosted_chests: f.boosted_chests,
    }
}

#[derive(Serialize, Clone, Debug)]
pub struct WhatIf {
    pub chests: f64,
    pub token: Option<f64>,
    pub window: Option<f64>,
    /// Of the chests the player plans to open, the ones the best window holds.
    pub window_chests: Option<f64>,
    pub outfit: Option<f64>,
    pub chase: Option<f64>,
    pub hours: Option<f64>,
    pub season_over: bool,
}

/// Price a budget against the plan's rates. The arithmetic lives here, not in
/// the page: `plan.js` used to own a second copy of the survival formula and
/// the two could disagree without a test noticing.
///
/// The tier figures are exact (`p_all`), not the log approximation the page
/// once used: `1 - (1 - (1-p)^n)^k` is the chance one item drops, raised to k.
pub fn whatif(plan: &Plan, chests: f64) -> WhatIf {
    let n = if chests.is_finite() {
        chests.clamp(0.0, 20_000.0)
    } else {
        0.0
    };
    if plan.projection.season_over {
        return WhatIf {
            chests: n,
            token: None,
            window: None,
            window_chests: None,
            outfit: None,
            chase: None,
            hours: None,
            season_over: true,
        };
    }
    let chance = |one_in: f64| (one_in > 0.0).then(|| crate::odds::p_at_least_one(1.0 / one_in, n));
    let token = chance(plan.rates.token_one_in);
    let window_chests = match (plan.projection.per_hour, plan.rates.best_hours) {
        (Some(rate), Some(hours)) => Some((rate * hours).min(n)),
        _ => None,
    };
    let window = match window_chests {
        Some(chests) => chance(plan.rates.best_one_in)
            .map(|_| crate::odds::p_at_least_one(1.0 / plan.rates.best_one_in, chests)),
        None => None,
    };
    let any_of = |tier: &Tier| {
        let missing = tier.total.saturating_sub(tier.owned);
        if missing == 0 {
            return Some(1.0);
        }
        chance(tier.one_in).map(|one| 1.0 - (1.0 - one).powi(missing as i32))
    };
    let all_of = |tier: &Tier| {
        let missing = tier.total.saturating_sub(tier.owned);
        if missing == 0 {
            return Some(1.0);
        }
        if !(tier.one_in > 0.0) {
            return None;
        }
        Some(p_all(&vec![1.0 / tier.one_in; missing], n))
    };
    let outfit = plan
        .tiers
        .iter()
        .find(|t| t.key == "outfit")
        .and_then(any_of);
    let chase = plan.tiers.iter().find(|t| t.chase).and_then(all_of);
    WhatIf {
        chests: n,
        token,
        window,
        window_chests,
        outfit,
        chase,
        hours: plan.projection.per_hour.map(|rate| n / rate),
        season_over: false,
    }
}

/// A calendar for the dates worth remembering: the boosting windows and the
/// milestones that hand out something. Returning a string keeps the server
/// dumb and the format testable.
pub fn calendar(schedule: &Schedule, now: i64) -> String {
    fn stamp(secs: i64) -> String {
        let s = crate::time::format_utc(secs);
        s.chars()
            .filter(|c| c.is_ascii_digit() || *c == 'T' || *c == 'Z')
            .collect()
    }
    fn escape(text: &str) -> String {
        text.replace('\\', "\\\\")
            .replace(';', "\\;")
            .replace(',', "\\,")
            .replace('\n', "\\n")
    }
    let mut out = String::from(
        "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Doubloon//Treasure Hunters//EN\r\nCALSCALE:GREGORIAN\r\n",
    );
    let event = |id: &str, label: &str, start: i64, end: i64, note: &str| {
        let mut block = String::from("BEGIN:VEVENT\r\n");
        block.push_str(&format!("UID:{id}@doubloon.local\r\n"));
        block.push_str(&format!("DTSTAMP:{}\r\n", stamp(now)));
        block.push_str(&format!("DTSTART:{}\r\n", stamp(start)));
        block.push_str(&format!("DTEND:{}\r\n", stamp(end)));
        block.push_str(&format!("SUMMARY:{}\r\n", escape(label)));
        if !note.is_empty() {
            block.push_str(&format!("DESCRIPTION:{}\r\n", escape(note)));
        }
        block.push_str("END:VEVENT\r\n");
        block
    };
    // A calendar is chronological. Windows first, milestones second was the
    // order they happen to be stored in, not the order they happen in.
    let mut events: Vec<(i64, String)> = Vec::new();
    for w in &schedule.windows {
        // A pool window with no multiplier still matters: it is the week the
        // whole set is open, and it belongs on the calendar.
        if w.boosts() || !w.note.is_empty() {
            events.push((w.start, event(&w.id, &w.label, w.start, w.end, &w.note)));
        }
    }
    for m in &schedule.milestones {
        // An unconfirmed date is not a date. It stays on the plan's timeline
        // with a warning, but it does not leave the app as a calendar entry.
        if !m.confirmed {
            continue;
        }
        // A milestone with an end is an appointment window; one without is a
        // single moment, which a calendar needs as a point.
        events.push((
            m.at,
            event(
                &m.id,
                &m.label,
                m.at,
                m.end.unwrap_or(m.at + 3_600),
                &m.note,
            ),
        ));
    }
    events.sort_by_key(|(at, _)| *at);
    for (_, block) in events {
        out.push_str(&block);
    }
    out.push_str("END:VCALENDAR\r\n");
    fold_lines(&out)
}

/// RFC 5545 wants every content line under 75 octets, folded with CRLF and a
/// leading space. A long DESCRIPTION without folding is rejected by strict
/// clients (Google Calendar among them).
fn fold_lines(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 64);
    for line in text.split("\r\n") {
        if line.is_empty() {
            continue;
        }
        let mut width = 0usize;
        for ch in line.chars() {
            let octets = ch.len_utf8();
            if width + octets > 74 {
                out.push_str("\r\n ");
                width = 1;
            }
            out.push(ch);
            width += octets;
        }
        out.push_str("\r\n");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{ChestEvent, ContainerType};

    fn close(a: f64, b: f64, rel: f64) -> bool {
        (a - b).abs() <= (b.abs() * rel).max(1e-9)
    }

    fn activation_facts(now: i64, owned: bool, activated_at: Option<i64>) -> Facts {
        let season_end = Schedule::embedded().season_end;
        Facts {
            now,
            season_end,
            chests: 400,
            today: 12,
            streak: 3,
            per_hour: Some(30.0),
            owned: Vec::new(),
            token_owned: owned,
            token_activated_at: activated_at,
            token_chance: 0.003,
            open_quests: 0,
            quest_xp: 0,
            passes_left: 0,
            passes_known: true,
            boosted_chests: 0,
            daily_goal: 10,
            attended: Vec::new(),
            hours_per_day: Some(1.5),
            best_streak: 4,
        }
    }

    #[test]
    fn equal_rates_reduce_to_the_coupon_collector_identity() {
        for k in 1..=5u32 {
            let rates = vec![0.02; k as usize];
            let harmonic: f64 = (1..=k).map(|i| 1.0 / i as f64).sum();
            let expected = harmonic / 0.02;
            let got = expected_chests(&rates).expect("finite");
            assert!(close(got, expected, 0.002), "k={k}: {got} vs {expected}");
        }
    }

    #[test]
    fn two_rates_match_the_exponential_race_formula() {
        // E = 1/p1 + 1/p2 - 1/(p1+p2) for two independent exponential races.
        let (p, q) = (0.01, 0.002);
        let expected = 1.0 / p + 1.0 / q - 1.0 / (p + q);
        let got = expected_chests(&[p, q]).expect("finite");
        assert!(close(got, expected, 0.002), "{got} vs {expected}");
    }

    #[test]
    fn a_second_item_makes_the_goal_harder() {
        let one = expected_chests(&[1.0 / 272.0]).unwrap();
        let five = expected_chests(&[1.0 / 272.0; 5]).unwrap();
        assert!(five > one * 2.0, "five loading screens are not twice one");
        // Five copies at 1:272 is about 621 chests, the number the plan shows.
        assert!((five - 621.0).abs() < 3.0, "got {five}");
    }

    #[test]
    fn nothing_left_costs_nothing_and_a_bad_rate_is_none() {
        assert_eq!(expected_chests(&[]), Some(0.0));
        assert_eq!(expected_chests(&[0.0]), None);
        assert_eq!(expected_chests(&[f64::NAN]), None);
    }

    #[test]
    fn p_all_is_exact_for_the_geometric_trials() {
        let p = 0.02f64;
        let n = 100.0;
        let naive = (1.0 - (1.0 - p).powf(n)).powi(3);
        assert!(close(p_all(&[p; 3], n), naive, 1e-9));
        assert_eq!(p_all(&[], 10.0), 1.0);
        assert_eq!(p_all(&[p], 0.0), 0.0);
    }

    #[test]
    fn the_cheapest_tier_is_the_loading_screen_not_the_outfit() {
        let owned: Vec<&str> = Vec::new();
        let screen = expected_chests(&remaining_rates(&owned, Category::LoadingScreen)).unwrap();
        let outfit = expected_chests(&remaining_rates(&owned, Category::Outfit)).unwrap();
        assert!(
            outfit > screen * 1_000.0,
            "outfits {outfit}, screens {screen}"
        );
        // And the plan's own tiers agree: the first chase is the cheapest.
        let tiers = build_tiers(&owned, Some(500.0), Some(Category::LoadingScreen), None);
        let chase = tiers.iter().find(|t| t.chase).unwrap();
        assert_eq!(chase.key, "loading_screen");
    }

    #[test]
    fn a_closed_tier_is_free_and_certain() {
        let all: Vec<&str> = catalog::in_category(Category::LoadingScreen)
            .map(|i| i.id)
            .collect();
        let owned: Vec<&str> = all.clone();
        let tiers = build_tiers(&owned, Some(500.0), None, None);
        let screen = tiers.iter().find(|t| t.key == "loading_screen").unwrap();
        assert!(screen.closed);
        assert_eq!(screen.expected_chests, None);
        assert_eq!(screen.chance, Some(1.0));
        assert_eq!(remaining_rates(&owned, Category::LoadingScreen).len(), 0);
    }

    #[test]
    fn ranks_follow_closed_tiers_only() {
        let owned: Vec<&str> = Vec::new();
        let tiers = build_tiers(&owned, None, None, None);
        let rank = rank_for(0, &tiers);
        assert_eq!(rank.label, "Dockhand");
        assert_eq!(rank.next, Some("Deckhand"));
        assert!(rank.hint.contains("loading screen"));
        assert_eq!(rank_for(5, &tiers).label, "Captain");
        assert_eq!(rank_for(9, &tiers).label, "Captain");
    }

    #[test]
    fn a_live_window_means_open_chests_now() {
        let schedule = Schedule::embedded();
        let now = crate::time::parse_utc("2026-12-05T17:00:00Z").unwrap();
        let facts = Facts {
            now,
            season_end: schedule.season_end,
            chests: 1_000,
            today: 20,
            streak: 3,
            per_hour: Some(40.0),
            owned: Vec::new(),
            token_owned: false,
            token_activated_at: None,
            token_chance: 0.007,
            open_quests: 0,
            quest_xp: 0,
            passes_left: 0,
            passes_known: true,
            boosted_chests: 0,
            daily_goal: 10,
            attended: Vec::new(),
            hours_per_day: Some(1.5),
            best_streak: 4,
        };
        let plan = build(&facts, &schedule);
        let primary = plan.primary.expect("a live move");
        assert_eq!(primary.id, "window-now");
        assert_eq!(plan.rates.window_one_in, Some(13_750.0));
        assert!(primary.detail.contains("1 in 13,750"), "{}", primary.detail);
        // 17:00 to 18:20 is 1.3 h, so the window holds ~53 chests at 40/h —
        // not the four hours a doubled "two hours" used to imply.
        assert!(primary.detail.contains("53"), "{}", primary.detail);
        assert!(primary.detail.contains("1.3 h"), "{}", primary.detail);
        let best_hours = plan.rates.best_hours.expect("a window");
        assert!((best_hours - 4.0 / 3.0).abs() < 0.01, "got {best_hours}");
    }

    #[test]
    fn the_projection_prices_playtime_not_wall_clock() {
        let schedule = Schedule::embedded();
        let now = crate::time::parse_utc("2026-12-03T12:00:00Z").unwrap();
        let facts = Facts {
            now,
            season_end: schedule.season_end,
            chests: 60,
            today: 20,
            streak: 2,
            per_hour: Some(35.0),
            owned: Vec::new(),
            token_owned: false,
            token_activated_at: None,
            token_chance: 0.0004,
            open_quests: 0,
            quest_xp: 0,
            passes_left: 0,
            passes_known: true,
            boosted_chests: 0,
            daily_goal: 10,
            attended: Vec::new(),
            hours_per_day: Some(2.0),
            best_streak: 9,
        };
        let plan = build(&facts, &schedule);
        // Two hours a day for the 2.26 days left is ~158 chests, not the
        // 1,900 the season's remaining wall-clock hours would allow.
        let chests = plan.projection.chests_left.expect("a measured rate");
        assert!((140.0..175.0).contains(&chests), "got {chests}");
        assert!((plan.projection.planned_hours - 4.53).abs() < 0.1);
        let screens = plan
            .tiers
            .iter()
            .find(|t| t.key == "loading_screen")
            .unwrap();
        let chance = screens.chance.expect("priced");
        assert!(chance < 0.05, "five screens in ~158 chests: {chance}");
        assert_eq!(plan.budget.default, chests.round() as u64);
        // A 10-chest run is a chest streak, not a day streak.
        let stamp = plan.badges.iter().find(|b| b.key == "streak10").unwrap();
        assert!(!stamp.got, "best_streak is 9, not the 1.5-day streak");
    }

    #[test]
    fn a_quiet_week_falls_back_to_the_boosted_session() {
        let schedule = Schedule::embedded();
        let now = crate::time::parse_utc("2026-12-03T12:00:00Z").unwrap();
        let facts = Facts {
            now,
            season_end: schedule.season_end,
            chests: 0,
            today: 0,
            streak: 0,
            per_hour: Some(30.0),
            owned: Vec::new(),
            token_owned: false,
            token_activated_at: None,
            token_chance: 0.0,
            open_quests: 0,
            quest_xp: 0,
            passes_left: 0,
            passes_known: false,
            boosted_chests: 0,
            daily_goal: 10,
            attended: Vec::new(),
            hours_per_day: None,
            best_streak: 0,
        };
        let plan = build(&facts, &schedule);
        // No chests this week, but the app tells the player to attend the
        // boosted session; it is not "0% before the close".
        assert!(plan.projection.chests_left.is_some());
        assert_eq!(plan.projection.planned_hours, 2.0);
        assert!(plan.tiers.iter().any(|t| t.chance.is_some()));
    }

    #[test]
    fn no_measured_rate_is_not_a_probability() {
        let schedule = Schedule::embedded();
        let now = crate::time::parse_utc("2026-12-03T12:00:00Z").unwrap();
        let facts = Facts {
            now,
            season_end: schedule.season_end,
            chests: 0,
            today: 0,
            streak: 0,
            per_hour: None,
            owned: Vec::new(),
            token_owned: false,
            token_activated_at: None,
            token_chance: 0.0,
            open_quests: 0,
            quest_xp: 0,
            passes_left: 0,
            passes_known: false,
            boosted_chests: 0,
            daily_goal: 10,
            attended: Vec::new(),
            hours_per_day: None,
            best_streak: 0,
        };
        let plan = build(&facts, &schedule);
        let screens = plan
            .tiers
            .iter()
            .find(|t| t.key == "loading_screen")
            .unwrap();
        assert!(screens.chance.is_none());
        assert_eq!(screens.verdict, "Needs a measured rate");
        assert!(plan.projection.chests_left.is_none());
        assert_eq!(plan.budget.default, 0, "no rate, no invented budget");
    }

    #[test]
    fn the_finale_outlives_the_chest_pool() {
        let schedule = Schedule::embedded();
        let now = schedule.season_end + 300; // 18:25, 35 min before the event
        let facts = Facts {
            now,
            season_end: schedule.season_end,
            chests: 2_000,
            today: 30,
            streak: 5,
            per_hour: Some(30.0),
            owned: Vec::new(),
            token_owned: false,
            token_activated_at: None,
            token_chance: 0.02,
            open_quests: 0,
            quest_xp: 0,
            passes_left: 0,
            passes_known: true,
            boosted_chests: 5,
            daily_goal: 10,
            attended: Vec::new(),
            hours_per_day: Some(1.0),
            best_streak: 12,
        };
        let plan = build(&facts, &schedule);
        assert!(plan.projection.season_over);
        assert_eq!(plan.primary.as_ref().map(|m| m.id.as_str()), Some("finale"));
        assert_eq!(plan.moves.len(), 1, "only the guaranteed thing survives");
        assert!(plan.headline.contains("on the clock"));
        // The pool is closed. The login window is still live, so it keeps the
        // appointment card, but the finale is the move that needs a minute.
        assert_eq!(
            plan.appointment.map(|a| a.id).as_deref(),
            Some("golden-community-day")
        );
    }

    #[test]
    fn an_upcoming_event_is_the_appointment_and_the_headline() {
        let schedule = Schedule::embedded();
        let now = crate::time::parse_utc("2026-12-03T12:00:00Z").unwrap();
        let facts = Facts {
            now,
            season_end: schedule.season_end,
            chests: 500,
            today: 10,
            streak: 4,
            per_hour: Some(36.0),
            owned: Vec::new(),
            token_owned: false,
            token_activated_at: None,
            token_chance: 0.0036,
            open_quests: 2,
            quest_xp: 10_000,
            passes_left: 12,
            passes_known: true,
            boosted_chests: 0,
            daily_goal: 10,
            attended: Vec::new(),
            hours_per_day: Some(1.5),
            best_streak: 4,
        };
        let plan = build(&facts, &schedule);
        // The nearest guaranteed reward is the login window, not the finale.
        let appointment = plan.appointment.expect("saturday is ahead");
        assert_eq!(appointment.id, "golden-community-day");
        assert_eq!(
            appointment.at,
            crate::time::parse_utc("2026-12-05T14:00:00Z").unwrap()
        );
        // The finale itself is still on the timeline, with its guaranteed drop.
        let finale = plan
            .timeline
            .iter()
            .find(|t| t.id == "out-of-time")
            .unwrap();
        assert_eq!(
            finale.at,
            crate::time::parse_utc("2026-12-05T19:00:00Z").unwrap()
        );
        assert!(finale.note.contains("Solid Gold Captain"));
        assert!(plan.headline.contains("Saturday"));
        // The primary action is still something you can do now.
        assert_eq!(plan.primary.unwrap().id, "tier");
        // The timeline is chronological and includes the final window.
        assert!(plan.timeline.windows(2).all(|w| w[1].at >= w[0].at));
        assert!(plan.timeline.iter().any(|t| t.id == "final-treasure-hours"));
        // Three guaranteed appointments are on the board: login, doors, event.
        assert!(plan.timeline.iter().any(|t| t.id == "golden-community-day"));
    }

    #[test]
    fn the_pool_week_is_on_the_timeline() {
        let schedule = Schedule::embedded();
        let now = crate::time::parse_utc("2026-12-03T12:00:00Z").unwrap();
        let items = timeline(&schedule, now);
        let pool = items
            .iter()
            .find(|i| i.id == "golden-week")
            .expect("pool card");
        assert_eq!(pool.kind, "pool");
        assert!(!pool.boost);
        assert!(pool.note.contains("all 25") || pool.note.contains("pool"));
    }

    #[test]
    fn attendance_ticks_off_the_guarantees() {
        let schedule = Schedule::embedded();
        let now = crate::time::parse_utc("2026-12-03T12:00:00Z").unwrap();
        let facts = Facts {
            now,
            season_end: schedule.season_end,
            chests: 400,
            today: 10,
            streak: 3,
            per_hour: Some(30.0),
            owned: Vec::new(),
            token_owned: false,
            token_activated_at: None,
            token_chance: 0.003,
            open_quests: 0,
            quest_xp: 0,
            passes_left: 0,
            passes_known: true,
            boosted_chests: 0,
            daily_goal: 10,
            hours_per_day: Some(1.5),
            best_streak: 4,
            attended: vec![
                "golden-community-day".into(),
                "golden-jonesy".into(),
                "out-of-time".into(),
            ],
        };
        let plan = build(&facts, &schedule);
        // The appointment is the login window, and it is ticked off as a fact.
        let appointment = plan.appointment.expect("a guaranteed reward");
        assert_eq!(appointment.id, "golden-community-day");
        assert!(appointment.attended);
        let finale = plan
            .timeline
            .iter()
            .find(|t| t.id == "out-of-time")
            .expect("the finale");
        assert!(finale.attended);
        let drops = plan
            .timeline
            .iter()
            .find(|t| t.id == "golden-jonesy")
            .expect("the drops");
        assert!(drops.attended);
        let doors = plan
            .timeline
            .iter()
            .find(|t| t.id == "out-of-time-doors")
            .expect("the doors");
        assert!(!doors.attendable, "an event is not automatically a reward");
        let badge = plan.badges.iter().find(|b| b.key == "attended").unwrap();
        assert!(badge.got, "all three guarantees are ticked off");
        // The ladder is the server's, not a second copy in the page.
        assert_eq!(plan.ladder.len(), RANKS.len());
        assert_eq!(plan.ladder.last().copied(), Some("Captain"));
        assert_eq!(plan.ladder[plan.rank.index], plan.rank.label);
    }

    #[test]
    fn whatif_prices_the_same_trials_as_the_plan() {
        let schedule = Schedule::embedded();
        let now = crate::time::parse_utc("2026-12-03T12:00:00Z").unwrap();
        let owned: Vec<&str> = catalog::in_category(Category::LoadingScreen)
            .take(4)
            .map(|i| i.id)
            .collect();
        let mut facts = Facts {
            now,
            season_end: schedule.season_end,
            chests: 60,
            today: 20,
            streak: 2,
            per_hour: Some(35.0),
            owned,
            token_owned: false,
            token_activated_at: None,
            token_chance: 0.0004,
            open_quests: 0,
            quest_xp: 0,
            passes_left: 0,
            passes_known: true,
            boosted_chests: 0,
            daily_goal: 10,
            hours_per_day: Some(2.0),
            best_streak: 9,
            attended: Vec::new(),
        };
        let plan = build(&facts, &schedule);
        let w = whatif(&plan, 1_000.0);
        assert_eq!(w.chests, 1_000.0);
        let token = w.token.expect("the token is priced");
        assert!(token > 0.0 && token < 0.1);
        // A two-hour window holds 70 chests, not the whole budget.
        assert!((w.window_chests.unwrap() - 70.0).abs() < 1e-9);
        assert!(w.window.unwrap() < token, "the window is not 1,000 chests");
        // Any of four missing loading screens is likelier than all four.
        // "Any new gold outfit" is any of the missing, not all of them, and the
        // chase tier is closed exactly once, not any of its items.
        let out_tier = plan.tiers.iter().find(|t| t.key == "outfit").unwrap();
        let per = crate::odds::p_at_least_one(1.0 / out_tier.one_in, 1_000.0);
        let any = 1.0 - (1.0 - per).powi((out_tier.total - out_tier.owned) as i32);
        assert!((w.outfit.unwrap() - any).abs() < 1e-12);
        let chase_tier = plan.tiers.iter().find(|t| t.chase).unwrap();
        let missing = chase_tier.total - chase_tier.owned;
        let close = p_all(&vec![1.0 / chase_tier.one_in; missing], 1_000.0);
        assert!((w.chase.unwrap() - close).abs() < 1e-12);
        assert_eq!(w.hours, Some(1_000.0 / 35.0));

        let zero = whatif(&plan, 0.0);
        assert_eq!(zero.token, Some(0.0));
        assert_eq!(zero.chase, Some(0.0));

        // A closed pool has no odds to quote.
        facts.now = schedule.season_end + 3_600;
        let over = build(&facts, &schedule);
        let w = whatif(&over, 500.0);
        assert!(w.season_over);
        assert!(w.token.is_none());
        assert!(w.window.is_none());
        assert!(w.outfit.is_none());
        assert!(w.chase.is_none());
    }

    #[test]
    fn a_lottery_tier_is_never_the_chase() {
        // Own every loading screen, jam track and pickaxe: the only tiers left
        // are the ones the plan must refuse to treat as goals.
        let owned: Vec<&str> = catalog::CATALOG
            .iter()
            .filter(|i| {
                matches!(
                    i.category,
                    Category::LoadingScreen | Category::JamTrack | Category::Pickaxe
                )
            })
            .map(|i| i.id)
            .collect();
        let schedule = Schedule::embedded();
        let now = crate::time::parse_utc("2026-12-03T12:00:00Z").unwrap();
        let facts = Facts {
            now,
            season_end: schedule.season_end,
            chests: 1_000,
            today: 10,
            streak: 2,
            per_hour: Some(30.0),
            owned,
            token_owned: false,
            token_activated_at: None,
            token_chance: 0.01,
            open_quests: 0,
            quest_xp: 0,
            passes_left: 0,
            passes_known: true,
            boosted_chests: 0,
            daily_goal: 10,
            attended: Vec::new(),
            hours_per_day: Some(1.0),
            best_streak: 3,
        };
        let plan = build(&facts, &schedule);
        assert!(
            plan.tiers.iter().all(|t| !t.chase),
            "a lottery is never the chase"
        );
        assert!(
            !plan.moves.iter().any(|m| m.kind == "goal"),
            "no tier goal is invented"
        );
    }

    #[test]
    fn badges_are_earned_by_facts_not_by_opening_the_tab() {
        let schedule = Schedule::embedded();
        let now = crate::time::parse_utc("2026-12-03T12:00:00Z").unwrap();
        let facts = Facts {
            now,
            season_end: schedule.season_end,
            chests: 100,
            today: 0,
            streak: 0,
            per_hour: None,
            owned: Vec::new(),
            token_owned: false,
            token_activated_at: None,
            token_chance: 0.0,
            open_quests: 0,
            quest_xp: 0,
            passes_left: 0,
            passes_known: true,
            boosted_chests: 0,
            daily_goal: 10,
            attended: Vec::new(),
            hours_per_day: Some(1.5),
            best_streak: 4,
        };
        let plan = build(&facts, &schedule);
        let got = |key: &str| plan.badges.iter().find(|b| b.key == key).unwrap().got;
        // No duplicate of the Overview's chest milestones.
        assert!(!plan.badges.iter().any(|b| b.key == "first"));
        assert!(!got("boosted"));
        assert!(!got("token"));
        assert!(!got("tier"));
        // Nothing to chase and no rate yet: the plan still exists and is honest.
        assert!(plan.projection.chests_left.is_none());
        // With no rate to project from, the cheap tier is still the best move;
        // the habit nudge stays on the list but does not lead.
        assert_eq!(plan.primary.map(|m| m.id), Some("tier".to_string()));
        assert!(plan.moves.iter().any(|m| m.id == "start"));
    }

    #[test]
    fn boosted_chests_counts_only_goal_mode_inside_a_window() {
        let schedule = Schedule::embedded();
        let inside = crate::time::parse_utc("2026-12-05T17:00:00Z").unwrap();
        let outside = crate::time::parse_utc("2026-12-03T17:00:00Z").unwrap();
        let mut reload = ChestEvent::live("m", 1, inside, ContainerType::Normal);
        reload.mode = crate::model::GameMode::Reload;
        let events = vec![
            ChestEvent::live("m", 2, inside, ContainerType::Normal),
            ChestEvent::live("m", 3, outside, ContainerType::Normal),
            reload,
        ];
        assert_eq!(boosted_chests(&events, &schedule), 1);
    }

    #[test]
    fn the_calendar_folds_every_line_for_strict_clients() {
        let schedule = Schedule::embedded();
        let now = crate::time::parse_utc("2026-12-03T12:00:00Z").unwrap();
        let ics = calendar(&schedule, now);
        for line in ics.split("\r\n") {
            assert!(line.len() <= 75, "{} octets: {:?}", line.len(), line);
        }
        // Unfolding puts the content back together.
        assert!(ics.replace("\r\n ", "").contains("DESCRIPTION:"));
    }

    #[test]
    fn the_calendar_carries_the_finale_and_the_window() {
        let schedule = Schedule::embedded();
        let now = crate::time::parse_utc("2026-12-03T12:00:00Z").unwrap();
        let ics = calendar(&schedule, now);
        assert!(ics.starts_with("BEGIN:VCALENDAR\r\n"));
        assert!(ics.ends_with("END:VCALENDAR\r\n"));
        assert!(ics.contains("SUMMARY:Out of Time finale"));
        assert!(ics.contains("DTSTART:20261205T190000Z"));
        assert!(ics.contains("SUMMARY:Final Treasure Hours"));
        assert!(ics.contains("DTSTART:20261205T162000Z"));
        // One VEVENT per boosting window plus one per milestone.
        let events = ics.matches("BEGIN:VEVENT").count();
        assert_eq!(
            events,
            schedule
                .windows
                .iter()
                .filter(|w| w.boosts() || !w.note.is_empty())
                .count()
                + schedule.milestones.iter().filter(|m| m.confirmed).count()
        );
        // Creation time, not event start, and chronological order.
        assert!(ics.contains("DTSTAMP:20261203T120000Z"));
        let starts: Vec<&str> = ics
            .lines()
            .filter_map(|l| l.strip_prefix("DTSTART:"))
            .collect();
        assert!(starts.windows(2).all(|w| w[0] <= w[1]), "{starts:?}");
        assert!(
            !ics.contains("Fortnite Infinite"),
            "unconfirmed dates stay out"
        );
    }

    #[test]
    fn an_unread_pass_is_a_scan_not_a_level_count() {
        let schedule = Schedule::embedded();
        let now = crate::time::parse_utc("2026-12-03T12:00:00Z").unwrap();
        let facts = |known: bool| Facts {
            now,
            season_end: schedule.season_end,
            chests: 400,
            today: 12,
            streak: 3,
            per_hour: Some(30.0),
            owned: Vec::new(),
            token_owned: false,
            token_activated_at: None,
            token_chance: 0.003,
            open_quests: 0,
            quest_xp: 0,
            passes_left: 195,
            passes_known: known,
            boosted_chests: 0,
            daily_goal: 10,
            attended: Vec::new(),
            hours_per_day: Some(1.5),
            best_streak: 4,
        };
        let unread = build(&facts(false), &schedule);
        assert!(unread.moves.iter().any(|m| m.id == "read-passes"));
        assert!(!unread.moves.iter().any(|m| m.id == "passes"));
        let read = build(&facts(true), &schedule);
        assert!(read.moves.iter().any(|m| m.id == "passes"));
        assert!(!read.moves.iter().any(|m| m.id == "read-passes"));
    }

    #[test]
    fn a_met_daily_target_is_not_a_nag() {
        let schedule = Schedule::embedded();
        let now = crate::time::parse_utc("2026-12-03T12:00:00Z").unwrap();
        let facts = Facts {
            now,
            season_end: schedule.season_end,
            chests: 400,
            today: 60,
            streak: 5,
            per_hour: Some(30.0),
            owned: Vec::new(),
            token_owned: false,
            token_activated_at: None,
            token_chance: 0.003,
            open_quests: 0,
            quest_xp: 0,
            passes_left: 0,
            passes_known: true,
            boosted_chests: 0,
            daily_goal: 10,
            attended: Vec::new(),
            hours_per_day: Some(1.5),
            best_streak: 4,
        };
        let plan = build(&facts, &schedule);
        assert!(!plan.moves.iter().any(|m| m.id == "streak"));
        // The record stays available even when the nudge is gone.
        assert_eq!(plan.projection.per_hour, Some(30.0));
    }

    #[test]
    fn an_over_season_plan_has_no_primary_but_keeps_the_record() {
        let schedule = Schedule::embedded();
        let facts = Facts {
            now: schedule.season_end + 3 * 3_600, // after the 19:00 finale
            season_end: schedule.season_end,
            chests: 4_000,
            today: 0,
            streak: 0,
            per_hour: Some(30.0),
            owned: Vec::new(),
            token_owned: false,
            token_activated_at: None,
            token_chance: 0.03,
            open_quests: 0,
            quest_xp: 0,
            passes_left: 0,
            passes_known: true,
            boosted_chests: 10,
            daily_goal: 10,
            attended: Vec::new(),
            hours_per_day: Some(1.5),
            best_streak: 4,
        };
        let plan = build(&facts, &schedule);
        assert!(plan.primary.is_none());
        assert!(plan.moves.is_empty(), "no advice survives a closed pool");
        assert!(plan.projection.season_over);
        assert_eq!(plan.projection.chests_left, Some(0.0));
        assert!(plan.headline.contains("ledger"));
        // The chart keeps the record but stops quoting odds that cannot happen.
        let open: Vec<&Tier> = plan.tiers.iter().filter(|t| !t.closed).collect();
        assert!(!open.is_empty());
        assert!(open.iter().all(|t| t.chance.is_none()));
        assert!(open.iter().all(|t| t.verdict == "Season closed"));
        assert!(plan.tiers.iter().all(|t| !t.chase));
    }

    #[test]
    fn an_owned_unactivated_token_is_promoted_above_the_chest_grind() {
        let schedule = Schedule::embedded();
        let now = crate::time::parse_utc("2026-12-04T12:00:00Z").unwrap();
        let facts = activation_facts(now, true, None);
        let plan = build(&facts, &schedule);
        let activation = plan.activation.expect("the token is owned");
        assert_eq!(activation.status, "unactivated");
        assert_eq!(activation.activated_at, None);
        assert_eq!(
            activation.deadline,
            Some(crate::time::parse_utc("2026-12-16T00:00:00Z").unwrap())
        );
        assert!(!activation.deadline_passed);
        assert!(
            activation.note.contains("2026-12-16"),
            "{}",
            activation.note
        );
        assert!(
            activation.note.contains("not activation"),
            "{}",
            activation.note
        );
        let primary = plan.primary.expect("activation is a move");
        assert_eq!(primary.id, "activate-token");
        assert!(primary.detail.contains("14 days"), "{}", primary.detail);
        assert!(primary.detail.contains("2026-12-16"), "{}", primary.detail);
        assert!(activation.second_window.contains("2027"));
    }

    #[test]
    fn an_active_token_reports_the_remaining_shop_window() {
        let schedule = Schedule::embedded();
        let now = crate::time::parse_utc("2026-12-04T12:00:00Z").unwrap();
        let activated = now - 2 * 86_400;
        let facts = activation_facts(now, true, Some(activated));
        let plan = build(&facts, &schedule);
        let activation = plan.activation.expect("the token is owned");
        assert_eq!(activation.status, "active");
        assert_eq!(activation.activated_at, Some(activated));
        assert_eq!(activation.expires_at, Some(activated + 14 * 86_400));
        assert!(activation.hours_left.unwrap() > 287.0);
        assert!(activation.hours_left.unwrap() < 289.0);
        assert!(!plan.moves.iter().any(|m| m.id == "activate-token"));
        assert!(
            activation.note.contains("V-Bucks items are free"),
            "{}",
            activation.note
        );
    }

    #[test]
    fn an_expired_window_points_to_2027_without_inventing_a_date() {
        let schedule = Schedule::embedded();
        let now = crate::time::parse_utc("2026-12-20T12:00:00Z").unwrap();
        let facts = activation_facts(now, true, Some(now - 20 * 86_400));
        let plan = build(&facts, &schedule);
        let activation = plan.activation.expect("the token is owned");
        assert_eq!(activation.status, "expired");
        assert!(activation.note.contains("2027"));
        assert!(activation.note.contains("closed"), "{}", activation.note);
        assert!(!activation.note.contains("2027-"), "no invented date");
        assert!(!plan.moves.iter().any(|m| m.id == "activate-token"));
    }

    #[test]
    fn a_missed_deadline_is_not_offered_as_a_current_activation() {
        let schedule = Schedule::embedded();
        let now = crate::time::parse_utc("2026-12-20T12:00:00Z").unwrap();
        let facts = activation_facts(now, true, None);
        let plan = build(&facts, &schedule);
        let activation = plan.activation.expect("the token is owned");
        assert_eq!(activation.status, "missed");
        assert!(activation.deadline_passed);
        assert!(activation.note.contains("deadline passed"));
        assert!(activation.note.contains("2027"));
        assert!(!plan.moves.iter().any(|m| m.id == "activate-token"));
    }

    #[test]
    fn a_token_not_owned_has_no_activation_card() {
        let schedule = Schedule::embedded();
        let now = crate::time::parse_utc("2026-12-04T12:00:00Z").unwrap();
        let plan = build(&activation_facts(now, false, None), &schedule);
        assert!(plan.activation.is_none());
        assert!(!plan.moves.iter().any(|m| m.kind == "activation"));
    }

    #[test]
    fn activation_survives_the_season_until_its_own_deadline() {
        let schedule = Schedule::embedded();
        let now = crate::time::parse_utc("2026-12-06T12:00:00Z").unwrap();
        let plan = build(&activation_facts(now, true, None), &schedule);
        assert!(plan.projection.season_over);
        assert_eq!(
            plan.primary.as_ref().map(|m| m.id.as_str()),
            Some("activate-token")
        );
        assert!(plan.moves.iter().any(|m| m.id == "activate-token"));
    }
}
