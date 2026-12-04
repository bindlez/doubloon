//! The probability model — the only part of this app that can quietly lie.
//!
//! Chests are independent trials. There is no pity counter, so the only honest
//! number is `P(at least one so far)`, never "progress". Everything here uses
//! log-space identities so a 300,000-chest input does not lose precision:
//!
//! ```text
//! P(at least one) = 1 - (1-p)^n = -expm1(n * ln1p(-p))
//! ```
//!
//! and across sessions with different multipliers the exact combination is a
//! product of survivals, which is a sum in log space.

/// One session's worth of trials: per-chest probability, multiplier, chests.
#[derive(Clone, Copy, Debug)]
pub struct Segment {
    pub p: f64,
    pub multiplier: f64,
    pub chests: f64,
}

impl Segment {
    pub fn new(p: f64, multiplier: f64, chests: f64) -> Self {
        Segment {
            p,
            multiplier,
            chests,
        }
    }
}

/// Per-chest probability after a multiplier, clamped to certainty.
pub fn effective_p(p: f64, multiplier: f64) -> f64 {
    if !p.is_finite() || !multiplier.is_finite() || p <= 0.0 || multiplier <= 0.0 {
        return 0.0;
    }
    (p * multiplier).clamp(0.0, 1.0)
}

/// `1 - (1-p)^n`, stable for tiny `p` and large `n`.
pub fn p_at_least_one(p: f64, n: f64) -> f64 {
    let p = p.clamp(0.0, 1.0);
    if p <= 0.0 || n <= 0.0 {
        return 0.0;
    }
    if p >= 1.0 {
        return 1.0;
    }
    // n·ln(1-p) is negative; expm1 of it is in (-1, 0); negate for a
    // probability in (0, 1). Getting this sign wrong is how a tracker reports
    // negative odds, so the tests pin it to the naive formula.
    -(n * (-p).ln_1p()).exp_m1()
}

/// `1 - Π (1 - p·mᵢ)^nᵢ`, the exact multi-session combination.
pub fn p_mixed(segments: &[Segment]) -> f64 {
    let mut log_survival = 0.0f64;
    let mut any = false;
    for s in segments {
        let q = effective_p(s.p, s.multiplier);
        if q >= 1.0 {
            return 1.0;
        }
        if q <= 0.0 || s.chests <= 0.0 {
            continue;
        }
        any = true;
        log_survival += s.chests * (-q).ln_1p();
    }
    if !any {
        return 0.0;
    }
    -log_survival.exp_m1()
}

/// How many chests buy `confidence` (0..1) at a fixed per-chest probability.
/// Returns `None` when no finite number can (p = 0), and `Some(0)` for a
/// certainty target already met.
pub fn chests_for_confidence(p: f64, confidence: f64) -> Option<u64> {
    if !(0.0..1.0).contains(&confidence) {
        return None;
    }
    if p >= 1.0 {
        return Some(1);
    }
    if !(p > 0.0) {
        return None;
    }
    let n = (1.0 - confidence).ln() / (-p).ln_1p();
    if !n.is_finite() || n < 0.0 {
        return None;
    }
    Some(n.ceil() as u64)
}

/// Expected number of distinct items collected from `copies` items that each
/// drop at `p`, over `n` chests. No duplicates is why this is not `n·p`.
pub fn expected_unique(p: f64, copies: u32, n: f64) -> f64 {
    copies as f64 * p_at_least_one(p, n)
}

/// Probability that at least one of `copies` equally-likely items drops.
pub fn p_any_of(p: f64, copies: u32) -> f64 {
    if copies == 0 {
        return 0.0;
    }
    -((copies as f64) * (-p.clamp(0.0, 1.0)).ln_1p()).exp_m1()
}

/// "1 in N" — people reason in this, and it makes the ceiling visceral.
pub fn one_in(p: f64) -> f64 {
    if p <= 0.0 {
        f64::INFINITY
    } else {
        1.0 / p
    }
}

pub fn pct(p: f64) -> f64 {
    p * 100.0
}

/// Hours to reach `chests`, given a measured chests/hour rate.
pub fn hours_for(chests: u64, per_hour: f64) -> Option<f64> {
    if per_hour > 0.0 {
        Some(chests as f64 / per_hour)
    } else {
        None
    }
}

#[derive(Clone, Copy, Debug)]
pub struct CurvePoint {
    pub confidence: f64,
    pub chests: u64,
}

/// The confidence ladder used by both the CLI and the dashboard.
pub const LADDER: [f64; 4] = [0.10, 0.25, 0.50, 0.90];

pub fn curve(p: f64, multiplier: f64) -> Vec<CurvePoint> {
    let p = effective_p(p, multiplier);
    LADDER
        .iter()
        .filter_map(|&confidence| {
            chests_for_confidence(p, confidence).map(|chests| CurvePoint { confidence, chests })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::{self, Category};

    const TOKEN: f64 = 1.0 / 137_500.0;

    fn close(a: f64, b: f64, eps: f64) -> bool {
        (a - b).abs() <= eps
    }

    #[test]
    fn survival_matches_the_naive_formula() {
        for n in [0.0, 1.0, 62.0, 1_000.0, 95_307.0, 1_000_000.0] {
            let naive = 1.0 - (1.0 - TOKEN).powf(n);
            assert!(close(p_at_least_one(TOKEN, n), naive, 1e-12), "n={n}");
        }
        assert_eq!(p_at_least_one(TOKEN, 0.0), 0.0);
        assert_eq!(p_at_least_one(1.0, 5.0), 1.0);
    }

    #[test]
    fn reproduces_the_design_documents_half_chance() {
        // §3 of the design: 95,307 chests is the 50% point at 1 in 137,500.
        let n = chests_for_confidence(TOKEN, 0.5).expect("finite");
        assert!((95_305..=95_310).contains(&n), "got {n}");
        assert!(p_at_least_one(TOKEN, n as f64) >= 0.5);
        assert!(p_at_least_one(TOKEN, (n - 2) as f64) < 0.5);
    }

    #[test]
    fn reproduces_every_ladder_step() {
        // §3's table, ±2 chests for ceil-vs-round in the document.
        let table = [
            (0.10, 14_487u64),
            (0.25, 39_556),
            (0.50, 95_307),
            (0.90, 316_604),
        ];
        for (confidence, expected) in table {
            let n = chests_for_confidence(TOKEN, confidence).expect("finite");
            assert!(
                n.abs_diff(expected) <= 2,
                "{confidence} -> {n}, expected {expected}"
            );
            assert!(p_at_least_one(TOKEN, n as f64) >= confidence);
        }
    }

    #[test]
    fn treasure_hours_rate_is_the_base_rate_over_the_multiplier() {
        assert!(close(one_in(effective_p(TOKEN, 1.5)), 91_666.67, 0.1));
        assert!(close(one_in(effective_p(TOKEN, 2.0)), 68_750.0, 0.1));
        assert!(close(
            one_in(effective_p(Category::Vehicle.rate(), 10.0)),
            781.3,
            0.1
        ));
    }

    #[test]
    fn mixed_multipliers_agree_with_the_average_at_small_p() {
        // §3: 1,000 normal + 350 at 2x vs. the same chests at the average
        // multiplier should agree to four decimal places. p is tiny, so the
        // product and the averaged form are the same function.
        let mixed = p_mixed(&[
            Segment::new(TOKEN, 1.0, 1_000.0),
            Segment::new(TOKEN, 2.0, 350.0),
        ]);
        let avg = p_at_least_one(TOKEN, 1_000.0 + 2.0 * 350.0);
        // Agree to four decimal places of a percentage, as §3 claims.
        assert!(
            (pct(mixed) - pct(avg)).abs() < 1e-4,
            "mixed={mixed} avg={avg}"
        );
        assert!(close(pct(mixed), 1.2288, 0.0002), "got {}%", pct(mixed));
    }

    #[test]
    fn segments_are_order_independent() {
        let a = p_mixed(&[
            Segment::new(TOKEN, 2.0, 100.0),
            Segment::new(TOKEN, 1.0, 900.0),
        ]);
        let b = p_mixed(&[
            Segment::new(TOKEN, 1.0, 900.0),
            Segment::new(TOKEN, 2.0, 100.0),
        ]);
        assert!(close(a, b, 1e-15));
    }

    #[test]
    fn pool_arithmetic_reproduces_epics_aggregates() {
        // §4 of the design: any treasure is 1 in 62 in a normal week and 1 in
        // 21 during Golden Week. These reproduce Epic's two published figures.
        let normal = catalog::any_treasure_normal();
        assert!(
            close(one_in(normal), 62.5, 0.1),
            "normal {}",
            one_in(normal)
        );
        let golden = catalog::any_treasure_golden();
        assert!(
            close(one_in(golden), 20.6, 0.05),
            "golden {}",
            one_in(golden)
        );
        // Five gizmos at 1:635 must aggregate to Epic's 1:127.
        assert!(close(one_in(Category::Gizmo.rate() * 5.0), 127.0, 0.01));

        // And "any of five gold vehicles" is 1 in 1,563, the number Epic quoted.
        let any_car = p_any_of(Category::Vehicle.rate(), 5);
        assert!(close(one_in(any_car), 1_562.6, 1.0));
    }

    #[test]
    fn golden_week_push_matches_the_table() {
        // §4: 1,800 chests at base rates collects about 15.8 of 25.
        let mut total = 0.0;
        for c in [
            Category::LoadingScreen,
            Category::JamTrack,
            Category::Pickaxe,
            Category::Vehicle,
            Category::Outfit,
        ] {
            total += expected_unique(c.rate(), 5, 1_800.0);
        }
        assert!((total - 15.8).abs() < 0.1, "got {total}");
    }

    #[test]
    fn completion_bends_the_wrong_way() {
        // §4: the chance at *any* new loading screen falls as the tier fills.
        let p = Category::LoadingScreen.rate();
        let mut previous = f64::INFINITY;
        for owned in 0..5u32 {
            let any_new = p_at_least_one(p, 1.0) * (5 - owned) as f64;
            assert!(any_new < previous, "owned={owned}");
            previous = any_new;
        }
        // Four of five owned is 1 in 272 per chest, not better than the start.
        assert!(close(one_in(previous), 272.0, 0.5));
    }

    #[test]
    fn impossible_inputs_do_not_produce_numbers() {
        assert_eq!(chests_for_confidence(0.0, 0.5), None);
        assert_eq!(chests_for_confidence(TOKEN, 1.0), None);
        assert_eq!(hours_for(100, 0.0), None);
        assert_eq!(p_mixed(&[]), 0.0);
        assert_eq!(p_mixed(&[Segment::new(TOKEN, 0.0, 5.0)]), 0.0);
        assert_eq!(p_at_least_one(-1.0, 10.0), 0.0);
    }

    #[test]
    fn curve_is_monotonic() {
        let points = curve(TOKEN, 1.0);
        assert_eq!(points.len(), 4);
        for w in points.windows(2) {
            assert!(w[1].chests > w[0].chests);
        }
    }
}
