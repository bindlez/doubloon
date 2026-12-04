//! The live-popup logic, with no Windows in sight.
//!
//! Three pieces here, and each one exists because of a specific failure:
//!
//! 1. [`frame_hash`] — a cheap fingerprint of the region. OCR is expensive;
//!    an unchanged region must cost almost nothing.
//! 2. [`ChangeGate`] — `quiet → changed → FIRE`, rate-limited. It used to wait
//!    for the region to hold still, which a live scene never does: 45 seconds of
//!    play produced 1003 captures and zero OCR reads.
//! 3. [`classify_popup`] + [`Debouncer`] — one pop-up must equal exactly one
//!    chest, including as it fades. Counter drift destroys trust faster than any
//!    odds bug.

use serde::{Deserialize, Serialize};

use crate::model::ContainerType;

/// A region of interest, stored **normalised to the game's client rectangle**,
/// never in pixels. A fixed pixel rectangle is wrong the moment the resolution,
/// aspect ratio or HUD scale changes.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct NormRect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Default for NormRect {
    fn default() -> Self {
        // This season's chest pop-up is a bare `+600XP` toast in the
        // notification column right of centre — about 0.66 across and 0.30 down
        // on a 1080p client area — not the panel above the crosshair it used to
        // be. The column drifts a little with HUD scale and the toast prints on
        // two nearby rows, so the region covers the whole column rather than one
        // tight box.
        NormRect {
            x: 0.48,
            y: 0.14,
            w: 0.46,
            h: 0.36,
        }
    }
}

impl NormRect {
    /// The region Doubloon shipped while the pop-up was a panel above the
    /// crosshair. Nothing prints there any more, so a config still holding this
    /// exact value is carrying a stale default, not a choice of its own.
    pub const LEGACY_DEFAULT: NormRect = NormRect {
        x: 0.33,
        y: 0.55,
        w: 0.34,
        h: 0.12,
    };

    pub fn validate(&self) -> Result<(), &'static str> {
        let ok = |v: f64| v.is_finite() && (0.0..=1.0).contains(&v);
        if !(ok(self.x) && ok(self.y) && ok(self.w) && ok(self.h)) {
            return Err("region must be normalised to 0..1");
        }
        if self.w < 0.02 || self.h < 0.01 {
            return Err("region is too small to read");
        }
        if self.x + self.w > 1.0001 || self.y + self.h > 1.0001 {
            return Err("region runs off the client area");
        }
        Ok(())
    }

    /// Physical pixels inside a client area of `cw × ch`.
    pub fn to_pixels(&self, cw: i32, ch: i32) -> PxRect {
        let x = (self.x * cw as f64).round() as i32;
        let y = (self.y * ch as f64).round() as i32;
        let w = (self.w * cw as f64).round() as i32;
        let h = (self.h * ch as f64).round() as i32;
        PxRect { x, y, w, h }.clamp(cw, ch)
    }

    pub fn from_pixels(r: PxRect, cw: i32, ch: i32) -> NormRect {
        let cw = cw.max(1) as f64;
        let ch = ch.max(1) as f64;
        NormRect {
            x: r.x as f64 / cw,
            y: r.y as f64 / ch,
            w: r.w as f64 / cw,
            h: r.h as f64 / ch,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PxRect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl PxRect {
    pub fn clamp(self, cw: i32, ch: i32) -> PxRect {
        let x = self.x.clamp(0, (cw - 1).max(0));
        let y = self.y.clamp(0, (ch - 1).max(0));
        let w = self.w.clamp(1, cw - x);
        let h = self.h.clamp(1, ch - y);
        PxRect { x, y, w, h }
    }

    pub fn area(&self) -> i32 {
        self.w.max(0) * self.h.max(0)
    }
}

/// A BGRA frame, top-down, tightly described by `stride`.
#[derive(Clone, Debug)]
pub struct Frame {
    pub w: usize,
    pub h: usize,
    pub stride: usize,
    pub bgra: Vec<u8>,
}

impl Frame {
    pub fn new(w: usize, h: usize) -> Frame {
        let stride = w * 4;
        let mut bgra = vec![0u8; stride * h];
        for px in bgra.chunks_exact_mut(4) {
            px[3] = 255;
        }
        Frame { w, h, stride, bgra }
    }

    pub fn fill(&mut self, r: u8, g: u8, b: u8) {
        for px in self.bgra.chunks_exact_mut(4) {
            px[0] = b;
            px[1] = g;
            px[2] = r;
            px[3] = 255;
        }
    }

    pub fn pixel(&self, x: usize, y: usize) -> (u8, u8, u8) {
        let i = y * self.stride + x * 4;
        (self.bgra[i + 2], self.bgra[i + 1], self.bgra[i])
    }

    pub fn set_pixel(&mut self, x: usize, y: usize, r: u8, g: u8, b: u8) {
        let i = y * self.stride + x * 4;
        self.bgra[i] = b;
        self.bgra[i + 1] = g;
        self.bgra[i + 2] = r;
        self.bgra[i + 3] = 255;
    }

    /// Crop to a rectangle inside this frame.
    pub fn crop(&self, r: PxRect) -> Frame {
        let x = r.x.max(0) as usize;
        let y = r.y.max(0) as usize;
        let w = (r.w.max(1) as usize).min(self.w.saturating_sub(x));
        let h = (r.h.max(1) as usize).min(self.h.saturating_sub(y));
        let mut out = Frame::new(w, h);
        for row in 0..h {
            let src = (y + row) * self.stride + x * 4;
            let dst = row * out.stride;
            let n = w * 4;
            if src + n <= self.bgra.len() {
                out.bgra[dst..dst + n].copy_from_slice(&self.bgra[src..src + n]);
            }
        }
        out
    }

    /// Box-average downscale, for a frame bigger than the OCR engine accepts.
    pub fn downscaled(&self, factor: usize) -> Frame {
        if factor <= 1 {
            return self.clone();
        }
        let w = (self.w / factor).max(1);
        let h = (self.h / factor).max(1);
        let mut out = Frame::new(w, h);
        for y in 0..h {
            for x in 0..w {
                let mut acc = [0u32; 3];
                let mut n = 0u32;
                for sy in 0..factor {
                    for sx in 0..factor {
                        let px = self.pixel(
                            (x * factor + sx).min(self.w - 1),
                            (y * factor + sy).min(self.h - 1),
                        );
                        acc[0] += px.0 as u32;
                        acc[1] += px.1 as u32;
                        acc[2] += px.2 as u32;
                        n += 1;
                    }
                }
                let n = n.max(1);
                out.set_pixel(
                    x,
                    y,
                    (acc[0] / n) as u8,
                    (acc[1] / n) as u8,
                    (acc[2] / n) as u8,
                );
            }
        }
        out
    }

    /// Nearest-neighbour upscale. Used to give the OCR engine a bigger glyph;
    /// Windows OCR wants a sensible text height, not a retina scan.
    pub fn scaled(&self, factor: u32) -> Frame {
        if factor <= 1 {
            return self.clone();
        }
        let f = factor as usize;
        let mut out = Frame::new(self.w * f, self.h * f);
        for y in 0..out.h {
            let sy = y / f;
            for x in 0..out.w {
                let sx = x / f;
                let s = sy * self.stride + sx * 4;
                let d = y * out.stride + x * 4;
                out.bgra[d..d + 4].copy_from_slice(&self.bgra[s..s + 4]);
            }
        }
        out
    }
}

/// A 64-bit fingerprint of the region, sampled on a 24×8 grid.
///
/// Sampling rather than hashing every pixel is deliberate: this runs on every
/// captured frame, and its only job is "did something change here". A pop-up is
/// hundreds of pixels wide, so 192 luma samples cannot miss it.
pub fn frame_hash(frame: &Frame) -> u64 {
    const GX: usize = 24;
    const GY: usize = 8;
    if frame.w == 0 || frame.h == 0 {
        return 0;
    }
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for gy in 0..GY {
        let y = gy * (frame.h - 1) / (GY - 1);
        for gx in 0..GX {
            let x = gx * (frame.w - 1) / (GX - 1);
            let i = y * frame.stride + x * 4;
            if i + 2 >= frame.bgra.len() {
                continue;
            }
            let luma = ((frame.bgra[i + 2] as u32 * 77)
                + (frame.bgra[i + 1] as u32 * 150)
                + (frame.bgra[i] as u32 * 29))
                >> 8;
            hash ^= luma as u64;
            hash = hash.wrapping_mul(0x100_0000_01b3);
        }
    }
    hash
}

/// A 16×9 luma thumbnail: 144 bytes instead of a second 8 MB frame. It answers
/// "does this screen still look the same", with enough tolerance for the shimmer
/// of a video background and none for a screen that changed.
pub fn thumb(frame: &Frame) -> [u8; 16 * 9] {
    let mut out = [0u8; 16 * 9];
    let bw = (frame.w / 16).max(1);
    let bh = (frame.h / 9).max(1);
    for by in 0..9 {
        for bx in 0..16 {
            let x = (bx * bw + bw / 2).min(frame.w - 1);
            let y = (by * bh + bh / 2).min(frame.h - 1);
            let i = y * frame.stride + x * 4;
            let sum = frame.bgra[i] as u32 + frame.bgra[i + 1] as u32 + frame.bgra[i + 2] as u32;
            out[by * 16 + bx] = (sum / 3) as u8;
        }
    }
    out
}

/// How many of the 144 cells moved by more than a visible amount.
pub fn thumb_diff(a: &[u8; 16 * 9], b: &[u8; 16 * 9]) -> usize {
    a.iter()
        .zip(b)
        .filter(|(x, y)| x.abs_diff(**y) > 12)
        .count()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GateEvent {
    /// Nothing new.
    Idle,
    /// It changed, but the minimum gap between reads has not elapsed yet.
    Settling,
    /// It changed and may be read now.
    Fire,
}

/// `quiet → changed → FIRE`, rate-limited to one read per `min_gap_ms`.
///
/// This used to wait for the region to hold *still* before reading. On a live
/// 3D scene the region never holds still, so the product captured 1003 frames
/// in 45 seconds of play and ran zero OCR reads — a chest pop-up could never
/// have been seen. Change is the signal; the gap only stops a 60 fps camera
/// from asking for 60 reads a second.
#[derive(Clone, Debug)]
pub struct ChangeGate {
    min_gap_ms: u64,
    last_hash: u64,
    last_fire: u64,
    seen_any: bool,
}

impl ChangeGate {
    pub fn new(min_gap_ms: u64) -> Self {
        ChangeGate {
            min_gap_ms,
            last_hash: 0,
            last_fire: 0,
            seen_any: false,
        }
    }

    pub fn observe(&mut self, hash: u64, now_ms: u64) -> GateEvent {
        if !self.seen_any {
            self.seen_any = true;
            self.last_hash = hash;
            self.last_fire = now_ms;
            return GateEvent::Idle;
        }
        if hash == self.last_hash {
            // Nothing moved: there is nothing to read. This is what keeps a
            // paused game, a menu or a static HUD from burning OCR time.
            return GateEvent::Idle;
        }
        self.last_hash = hash;
        if now_ms.saturating_sub(self.last_fire) >= self.min_gap_ms {
            self.last_fire = now_ms;
            GateEvent::Fire
        } else {
            GateEvent::Settling
        }
    }

    pub fn reset(&mut self) {
        self.seen_any = false;
    }
}

/// Read a pop-up's words into a container type.
///
/// The XP amount is deliberately ignored: it varies by chest, and a digit misread
/// would corrupt the count for no benefit. What matters is that the text is an
/// **XP chest pop-up** and not the quest tracker's "Open 3 chests" or an ammo box
/// that happens to sit in the same corner.
pub fn classify_popup(text: &str) -> Option<ContainerType> {
    if text.trim().is_empty() {
        return None;
    }
    let upper = text.to_uppercase();
    let normalised: String = upper
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { ' ' })
        .collect();
    let tokens: Vec<&str> = normalised.split_whitespace().collect();
    if tokens.is_empty() {
        return None;
    }
    let has = |needle: &str| tokens.iter().any(|t| *t == needle);
    let has_prefix = |p: &str| tokens.iter().any(|t| t.starts_with(p));

    // Things that live in the same corner and must never count as a chest.
    if has("AMMO") || has("BOX") || has("SUPPLY") || has_prefix("ELIMINAT") {
        return None;
    }

    let xp = has("XP") || upper.contains('+');
    let singular = has("CHEST");
    // The quest tracker says "Open 12 chests" — plural, no XP, and a two-digit
    // count that used to satisfy a looser rule. Requiring the singular word, or
    // plural *with* XP evidence, is what keeps it out of the denominator.
    if !(singular || (has("CHESTS") && xp)) {
        return None;
    }
    let has_number = tokens
        .iter()
        .any(|t| t.len() >= 2 && t.chars().all(|c| c.is_ascii_digit()));
    if !(xp || has_number) {
        return None;
    }

    if has_prefix("SPRIT") {
        Some(ContainerType::Sprite)
    } else if has_prefix("RARE") || has_prefix("LEGEND") || has_prefix("MYTH") {
        Some(ContainerType::Rare)
    } else {
        Some(ContainerType::Normal)
    }
}

/// One pop-up, one chest.
///
/// A cooldown alone is not enough: a pop-up that lingers for seconds and then
/// fades produces more changed frames that still read "CHEST", and any of them
/// after the cooldown would count the same chest again. So the unit is an
/// *episode*: a chest counts when a read sees one and a read since the last
/// count saw none. A hard floor still guards against two reads of the same
/// frame burst.
#[derive(Clone, Debug)]
pub struct Debouncer {
    min_gap_ms: u64,
    last_fire: Option<u64>,
    blank_since_fire: bool,
}

impl Debouncer {
    pub fn new(min_gap_ms: u64) -> Self {
        Debouncer {
            min_gap_ms,
            last_fire: None,
            blank_since_fire: true,
        }
    }

    /// Feed it every read. Returns true exactly once per pop-up episode.
    pub fn accept(&mut self, is_chest: bool, now_ms: u64) -> bool {
        self.accept_count(usize::from(is_chest), now_ms) > 0
    }

    /// The same rule for a frame that held more than one pop-up: chests opened
    /// back-to-back can leave two toasts on screen together, so the episode
    /// counts every distinct toast in the frame that opened it. Returns how
    /// many of `hits` to count now (normally all of them, or none).
    pub fn accept_count(&mut self, hits: usize, now_ms: u64) -> usize {
        if hits == 0 {
            self.blank_since_fire = true;
            return 0;
        }
        let settled = match self.last_fire {
            Some(last) => now_ms.saturating_sub(last) >= self.min_gap_ms,
            None => true,
        };
        if self.blank_since_fire && settled {
            self.last_fire = Some(now_ms);
            self.blank_since_fire = false;
            hits
        } else {
            0
        }
    }

    pub fn last_fire(&self) -> Option<u64> {
        self.last_fire
    }
}

/// Normalise an OCR string for the debug panel: collapse whitespace and clip.
pub fn tidy(text: &str, max: usize) -> String {
    let one_line: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let collapsed = one_line.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.chars().count() <= max {
        collapsed
    } else {
        let mut out: String = collapsed.chars().take(max.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_popup_shapes_we_expect() {
        assert_eq!(classify_popup("+600 XP CHEST"), Some(ContainerType::Normal));
        assert_eq!(
            classify_popup("+900 XP SPRITE CHEST"),
            Some(ContainerType::Sprite)
        );
        assert_eq!(
            classify_popup("+600 XP RARE CHEST"),
            Some(ContainerType::Rare)
        );
        assert_eq!(
            classify_popup("+1,200 XP CHEST"),
            Some(ContainerType::Normal)
        );
        // OCR noise: punctuation, case, line breaks.
        assert_eq!(
            classify_popup(" +600  xp\nCHEST "),
            Some(ContainerType::Normal)
        );
        assert_eq!(
            classify_popup("+600 XP CHEST!"),
            Some(ContainerType::Normal)
        );
    }

    #[test]
    fn lookalikes_do_not_count() {
        assert_eq!(classify_popup("+600 XP AMMO BOX"), None);
        assert_eq!(classify_popup("+50 XP"), None);
        assert_eq!(
            classify_popup("Open 3 chests"),
            None,
            "quest tracker wording"
        );
        assert_eq!(classify_popup("ELIMINATED"), None);
        assert_eq!(classify_popup(""), None);
        assert_eq!(classify_popup("   "), None);
        assert_eq!(classify_popup("CHEST"), None, "no XP evidence, so no count");
        assert_eq!(classify_popup("SUPPLY DROP CHEST"), None);
        // The quest tracker's wording, including counts long enough to satisfy
        // a naive "has a number" rule. This is the ROI-drift failure mode.
        assert_eq!(classify_popup("Open 3 chests"), None);
        assert_eq!(classify_popup("Open 12 chests"), None);
        assert_eq!(classify_popup("Open 25 Chests"), None);
        assert_eq!(classify_popup("Collect 12 chests in a single match"), None);
        // But OCR may pluralise the pop-up itself; XP evidence keeps it.
        assert_eq!(
            classify_popup("+600 XP CHESTS"),
            Some(ContainerType::Normal)
        );
    }

    #[test]
    fn a_moving_scene_is_read() {
        // The live failure: 5 Hz, every frame different, 150 ms minimum gap.
        let mut g = ChangeGate::new(150);
        assert_eq!(
            g.observe(1, 0),
            GateEvent::Idle,
            "first sight is a baseline"
        );
        let mut fires = 0;
        for i in 1..=10u64 {
            if g.observe(i + 1, i * 200) == GateEvent::Fire {
                fires += 1;
            }
        }
        assert_eq!(fires, 10, "every changed frame at 5 Hz is a read");
    }

    #[test]
    fn a_still_picture_is_not_read_again() {
        let mut g = ChangeGate::new(100);
        g.observe(7, 0);
        assert_eq!(g.observe(7, 200), GateEvent::Idle);
        assert_eq!(g.observe(7, 2_000), GateEvent::Idle, "no change, no read");
    }

    #[test]
    fn reads_are_rate_limited() {
        let mut g = ChangeGate::new(150);
        g.observe(1, 0);
        assert_eq!(g.observe(2, 40), GateEvent::Settling, "too soon");
        assert_eq!(g.observe(3, 160), GateEvent::Fire, "the gap has passed");
        assert_eq!(g.observe(4, 200), GateEvent::Settling);
        assert_eq!(g.observe(5, 320), GateEvent::Fire);
    }

    #[test]
    fn one_pop_up_counts_once_even_as_it_fades() {
        // 2.5 s of a pop-up visible, with reads every 500 ms, then it goes away.
        let mut d = Debouncer::new(400);
        assert!(d.accept(true, 0), "first sight counts");
        for t in [500u64, 1_000, 1_500, 2_000, 2_500] {
            assert!(!d.accept(true, t), "still the same pop-up at {t} ms");
        }
        assert!(!d.accept(false, 3_000), "gone: no chest, no count");
        // The next chest, even a second later, is a new episode.
        assert!(d.accept(true, 3_500));
    }

    #[test]
    fn a_floor_stops_two_reads_of_one_frame_burst() {
        let mut d = Debouncer::new(400);
        assert!(d.accept(true, 0));
        assert!(!d.accept(false, 50));
        assert!(!d.accept(true, 100), "new episode, but inside the floor");
        assert!(d.accept(true, 500), "the floor has passed");
    }

    #[test]
    fn two_toasts_in_one_frame_are_two_chests() {
        let mut d = Debouncer::new(400);
        assert_eq!(
            d.accept_count(2, 0),
            2,
            "both toasts belong to this episode"
        );
        assert_eq!(d.accept_count(2, 500), 0, "the same two, still on screen");
        assert_eq!(d.accept_count(0, 1_000), 0);
        assert_eq!(d.accept_count(1, 1_500), 1, "a new episode counts again");
    }

    #[test]
    fn normalised_regions_survive_resolution_and_hud_scale() {
        let r = NormRect::default();
        assert!(r.validate().is_ok());
        let a = r.to_pixels(1920, 1080);
        let b = r.to_pixels(2560, 1440);
        assert!((a.w as f64 / 1920.0 - b.w as f64 / 2560.0).abs() < 0.002);
        let back = NormRect::from_pixels(a, 1920, 1080);
        assert!((back.x - r.x).abs() < 0.001);
        assert!((back.h - r.h).abs() < 0.001);
    }

    #[test]
    fn bad_regions_are_rejected() {
        let mut r = NormRect::default();
        r.w = 0.0;
        assert!(r.validate().is_err());
        let mut r = NormRect::default();
        r.x = 0.9;
        r.w = 0.3;
        assert!(r.validate().is_err());
        let mut r = NormRect::default();
        r.y = f64::NAN;
        assert!(r.validate().is_err());
    }

    #[test]
    fn pixels_clamp_inside_the_client_area() {
        let r = PxRect {
            x: -20,
            y: 2000,
            w: 5000,
            h: 5000,
        };
        let c = r.clamp(1920, 1080);
        assert!(c.x >= 0 && c.y < 1080);
        assert!(c.x + c.w <= 1920);
        assert!(c.y + c.h <= 1080);
        assert!(c.area() > 0);
    }

    #[test]
    fn hash_is_stable_and_sensitive() {
        let mut a = Frame::new(320, 96);
        a.fill(10, 10, 10);
        assert_eq!(frame_hash(&a), frame_hash(&a.clone()));

        // A pop-up is a large change, and the sampler sees it.
        let mut b = Frame::new(320, 96);
        b.fill(200, 200, 200);
        assert_ne!(frame_hash(&a), frame_hash(&b));

        // A patch over a sample point also lands.
        let mut c = a.clone();
        for y in 40..60 {
            for x in 150..200 {
                c.set_pixel(x, y, 255, 255, 255);
            }
        }
        assert_ne!(frame_hash(&a), frame_hash(&c));

        // Sampling means a single unsampled pixel is deliberately ignored: this
        // is a change detector, not a checksum, and it runs every frame.
        let mut d = a.clone();
        d.set_pixel(3, 3, 255, 0, 0);
        assert_eq!(frame_hash(&a), frame_hash(&d));
    }

    #[test]
    fn crop_matches_the_requested_pixels() {
        let mut f = Frame::new(100, 50);
        f.fill(0, 0, 0);
        f.set_pixel(20, 10, 255, 0, 0);
        let c = f.crop(PxRect {
            x: 10,
            y: 5,
            w: 40,
            h: 20,
        });
        assert_eq!((c.w, c.h), (40, 20));
        let (r, g, b) = c.pixel(10, 5);
        assert_eq!((r, g, b), (255, 0, 0));
    }

    #[test]
    fn scaling_doubles_the_glyph_and_keeps_colour() {
        let mut f = Frame::new(10, 6);
        f.fill(0, 0, 0);
        f.set_pixel(4, 2, 12, 34, 56);
        let s = f.scaled(3);
        assert_eq!((s.w, s.h), (30, 18));
        assert_eq!(s.pixel(12, 6), (12, 34, 56));
    }

    #[test]
    fn tidy_clips_instead_of_flooding_the_panel() {
        assert_eq!(tidy("  +600\n XP   CHEST  ", 40), "+600 XP CHEST");
        let long = "x".repeat(100);
        let out = tidy(&long, 10);
        assert_eq!(out.chars().count(), 10);
        assert!(out.ends_with('…'));
    }
}
