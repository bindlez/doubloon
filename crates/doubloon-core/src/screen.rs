//! Whole-screen reading: what a set of OCR lines means.
//!
//! Windows OCR gives us lines with boxes; deciding what they are is pure logic
//! and lives here so it can be tested without a screen. Three readers share the
//! same evidence rules:
//!
//! * **The chest pop-up** — the one live thing. Its box becomes the region the
//!   counter watches, which is what makes setup automatic instead of a drag.
//! * **Quests** — progress and XP lines, grouped under the heading above them.
//! * **Cosmetics** — name/type/rarity cells from a locker screen, offered as
//!   candidates. Nothing is imported without the player choosing it.
//!
//! Every reader says nothing when it is not sure. A wrong region is worse than
//! no region, and a wrong cosmetic in the locker is worse than an empty row.

use std::collections::HashSet;

use crate::locker;
use crate::vision::{NormRect, PxRect};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub text: String,
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Line {
    fn cx(&self) -> f64 {
        self.x as f64 + self.w as f64 / 2.0
    }

    fn cy(&self) -> f64 {
        self.y as f64 + self.h as f64 / 2.0
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ChestHit {
    /// The recognized pop-up text, for showing why the box was chosen.
    pub text: String,
    /// 0.5 (the word alone) to ~0.97 (XP, rarity and more than one line).
    pub confidence: f64,
    /// Union of the pop-up's lines, in frame pixels.
    pub bbox: PxRect,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Quest {
    pub text: String,
    pub progress: Option<(u32, u32)>,
    pub xp: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QuestGroup {
    pub title: String,
    pub quests: Vec<Quest>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CosmeticPick {
    pub name: String,
    pub kind: String,
    pub rarity: String,
    /// 0–100. Anything below 55 is not offered.
    pub confidence: u8,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Reading {
    pub chest: Option<ChestHit>,
    pub quests: Vec<QuestGroup>,
    pub cosmetics: Vec<CosmeticPick>,
    /// A locker or edit-style screen, when the frame is one.
    pub menu: Option<crate::menu::Menu>,
}

pub fn analyze(lines: &[Line]) -> Reading {
    let mut cosmetics = cosmetics(lines);
    // Fortnite's locker cards often show the name but not a type or rarity as
    // text. On a screen that is clearly the locker, every plausible title-case
    // name is offered at low confidence instead of showing nothing.
    if cosmetics.is_empty() && is_locker_screen(lines) {
        cosmetics = locker_names(lines);
    }
    Reading {
        chest: chest(lines),
        quests: quests(lines),
        cosmetics,
        menu: crate::menu::read(lines),
    }
}

fn is_locker_screen(lines: &[Line]) -> bool {
    let tabs = lines.iter().filter(|l| type_of(&l.text).is_some()).count();
    let named = lines.iter().any(|l| norm(&l.text) == "locker");
    named || tabs >= 3
}

/// The last-resort locker reader: names only, no metadata. Menu chrome is
/// filtered out, and anything that is not title case is not an item name.
fn locker_names(lines: &[Line]) -> Vec<CosmeticPick> {
    let kinds: Vec<&Line> = lines
        .iter()
        .filter(|l| type_of(&l.text).is_some())
        .collect();
    let mut out: Vec<CosmeticPick> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for line in lines {
        let name = tidy(&line.text, 60);
        if !is_cosmetic_name(&name) || !name.chars().any(|c| c.is_lowercase()) {
            continue;
        }
        let chars = name.chars().count();
        if !(3..=48).contains(&chars) || name.split_whitespace().count() > 7 {
            continue;
        }
        let kind = kinds
            .iter()
            .min_by(|a, b| {
                let da = (a.cx() - line.cx()).abs() + (a.cy() - line.cy()).abs();
                let db = (b.cx() - line.cx()).abs() + (b.cy() - line.cy()).abs();
                da.partial_cmp(&db).unwrap_or(std::cmp::Ordering::Equal)
            })
            .and_then(|k| type_of(&k.text))
            .unwrap_or("other");
        let key = format!("{}-{}", kind, locker::slug(&name));
        if !seen.insert(key) {
            continue;
        }
        out.push(CosmeticPick {
            name,
            kind: kind.to_string(),
            rarity: String::new(),
            confidence: 55,
        });
        if out.len() >= 60 {
            break;
        }
    }
    out.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    out
}

/* ------------------------------------------------------------------- chest */

/// Every chest pop-up on one screen, best first.
///
/// A frame can hold two: you can open chests back-to-back and both toasts can
/// still be on screen, or one toast can be read twice at different boxes.
/// Returning only the first was an undercount no later stage could repair. Both
/// rules also detect the *same* toast (labelled and bare), so overlapping hits
/// are collapsed into one.
pub fn chests(lines: &[Line]) -> Vec<ChestHit> {
    let mut hits = label_chests(lines);
    hits.extend(xp_hits(lines, None));
    merge_hits(hits)
}

/// The best single pop-up, for calibration and callers that only need one.
pub fn chest(lines: &[Line]) -> Option<ChestHit> {
    chests(lines).into_iter().next()
}

/// More toasts than this at once is a summary or end-of-match screen.
const MAX_HITS: usize = 4;

fn merge_hits(hits: Vec<ChestHit>) -> Vec<ChestHit> {
    // A labelled toast is the same chest as its bare XP line, but it carries
    // more: it can name a sprite or rare chest and its box covers both lines.
    // So the labelled reading wins an overlap, and confidence breaks ties. The
    // label test is computed once per hit, not once per comparison: a sort
    // comparator that uppercased both texts allocated on every comparison.
    let mut keyed: Vec<(bool, ChestHit)> = hits
        .into_iter()
        .map(|h| (h.text.to_uppercase().contains("CHEST"), h))
        .collect();
    keyed.sort_by(|(la, a), (lb, b)| {
        lb.cmp(la)
            .then_with(|| {
                b.confidence
                    .partial_cmp(&a.confidence)
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .then_with(|| (b.bbox.w * b.bbox.h).cmp(&(a.bbox.w * a.bbox.h)))
    });
    let mut out: Vec<ChestHit> = Vec::new();
    for (_, hit) in keyed {
        if out.iter().any(|kept| overlapping(&kept.bbox, &hit.bbox)) {
            continue;
        }
        out.push(hit);
        if out.len() == MAX_HITS {
            break;
        }
    }
    // Reading order, so the live loop counts them in the order they appeared.
    out.sort_by(|a, b| a.bbox.y.cmp(&b.bbox.y).then(a.bbox.x.cmp(&b.bbox.x)));
    out
}

/// Two boxes describe the same toast when half of the smaller one is shared.
fn overlapping(a: &PxRect, b: &PxRect) -> bool {
    let x = a.x.max(b.x);
    let y = a.y.max(b.y);
    let right = (a.x + a.w).min(b.x + b.w);
    let bottom = (a.y + a.h).min(b.y + b.h);
    if right <= x || bottom <= y {
        return false;
    }
    let shared = (right - x) as i64 * (bottom - y) as i64;
    let smaller = (a.w as i64 * a.h as i64)
        .min(b.w as i64 * b.h as i64)
        .max(1);
    shared * 2 >= smaller
}

fn hit_from(parts: &[&Line], text: String, confidence: f64) -> ChestHit {
    let (mut x0, mut y0) = (i32::MAX, i32::MAX);
    let (mut x1, mut y1) = (i32::MIN, i32::MIN);
    for line in parts {
        x0 = x0.min(line.x);
        y0 = y0.min(line.y);
        x1 = x1.max(line.x + line.w);
        y1 = y1.max(line.y + line.h);
    }
    ChestHit {
        text: tidy(&text, 40),
        confidence,
        bbox: PxRect {
            x: x0.max(0),
            y: y0.max(0),
            w: (x1 - x0).max(1),
            h: (y1 - y0).max(1),
        },
    }
}

/// The XP a chest pays. Eliminations print 200–250, quests print other values.
const CHEST_XP: u32 = 600;

/// This season's pop-up is a bare toast: `+600XP` in the notification column,
/// with no `CHEST` label and only ~11 px tall
/// (captures/scan-2026-12-02T23-40-25Z). A chest awards 600 XP; eliminations
/// print 200–250 and quests print 900 and up, so on this HUD the value *is* the
/// label.
///
/// The reader is deliberately forgiving about how the value was recognised —
/// `+6OOXP`, `+6O0 XP`, a toast split over two lines — because those are the
/// shapes the OCR engine actually produces, and each of them used to be a
/// silently missed chest. `frame` is the client size when the caller knows it;
/// calibration uses it to keep the top HUD and the side tracker out, while
/// counting does not need it because only a chest prints a signed 600.
fn xp_hits(lines: &[Line], frame: Option<(i32, i32)>) -> Vec<ChestHit> {
    let mut out: Vec<ChestHit> = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        if !in_toast_band(line, frame) {
            continue;
        }
        let up = line.text.to_uppercase();
        if let Some(value) = signed_value(&up) {
            if value == CHEST_XP {
                out.push(hit_from(&[line], line.text.clone(), 0.8));
            }
            continue;
        }
        // `+600` and `XP` on separate lines: the engine splits a toast when the
        // glyphs sit on slightly different baselines.
        if !has_signed_number(&up) {
            continue;
        }
        let Some(neighbour) = neighbour_with_xp(lines, i) else {
            continue;
        };
        if signed_value(&format!("{} {}", up, neighbour.text.to_uppercase())) != Some(CHEST_XP) {
            continue;
        }
        out.push(hit_from(
            &[line, neighbour],
            format!("{} {}", line.text, neighbour.text),
            0.7,
        ));
    }
    out
}

fn in_toast_band(line: &Line, frame: Option<(i32, i32)>) -> bool {
    let Some((fw, fh)) = frame else { return true };
    let cy = line.cy() / fh.max(1) as f64;
    let cx = line.cx() / fw.max(1) as f64;
    (0.22..=0.45).contains(&cy) && (0.45..=0.85).contains(&cx)
}

/// The nearest other line that says `XP` without a number of its own.
fn neighbour_with_xp<'a>(lines: &'a [Line], i: usize) -> Option<&'a Line> {
    let line = lines.get(i)?;
    let band = (line.h.max(16) as f64 * 2.6).max(30.0);
    lines
        .iter()
        .enumerate()
        .filter(|(j, other)| {
            let up = other.text.to_uppercase();
            *j != i
                && (other.cy() - line.cy()).abs() <= band
                && up.contains("XP")
                && !has_signed_number(&up)
                && horizontal_overlap(line, other)
        })
        .min_by(|(_, a), (_, b)| {
            (a.cy() - line.cy())
                .abs()
                .partial_cmp(&(b.cy() - line.cy()).abs())
                .unwrap_or(std::cmp::Ordering::Equal)
        })
        .map(|(_, other)| other)
}

/// The value of a signed XP toast: `+600XP` → 600. `None` when there is no
/// signed number before the `XP` token, which is what rejects the tracker's
/// `1,000 xp`; a quest's `+2,550XP` parses and then fails the 600 gate.
fn signed_value(text: &str) -> Option<u32> {
    let up = text.to_uppercase();
    let at = up.find("XP")?;
    let head: Vec<char> = up[..at].chars().collect();
    let mut end = head.len();
    while end > 0 && (head[end - 1].is_whitespace() || head[end - 1] == ':') {
        end -= 1;
    }
    let mut start = end;
    while start > 0 && value_char(head[start - 1]) {
        start -= 1;
    }
    if start == end {
        return None;
    }
    let mut sign = start;
    while sign > 0 && head[sign - 1].is_whitespace() {
        sign -= 1;
    }
    if sign == 0 || !matches!(head[sign - 1], '+' | '*') {
        return None;
    }
    let raw: String = head[start..end].iter().collect();
    digits_of(&raw)
}

/// Does this line carry a signed number at all (`+600`, `+ 6OO`)?
fn has_signed_number(text: &str) -> bool {
    let chars: Vec<char> = text.chars().collect();
    let mut i = chars.len();
    while i > 0 {
        i -= 1;
        if !value_char(chars[i]) {
            continue;
        }
        let end = i + 1;
        while i > 0 && value_char(chars[i - 1]) {
            i -= 1;
        }
        let mut sign = i;
        while sign > 0 && chars[sign - 1].is_whitespace() {
            sign -= 1;
        }
        if sign > 0 && matches!(chars[sign - 1], '+' | '*') && i < end {
            return true;
        }
    }
    false
}

/// Characters that can appear in the value run of a toast. The letters are the
/// substitutions the recogniser makes at HUD size: `O` for `0`, `I`/`L` for
/// `1`, `S` for `5`, `B` for `8`, `Z` for `2`, `G` for `6`.
fn value_char(c: char) -> bool {
    c.is_ascii_digit()
        || matches!(
            c,
            'O' | 'Q' | 'I' | 'L' | 'S' | 'B' | 'Z' | 'G' | ',' | '.' | '_' | ' '
        )
}

/// Parse the value run, undoing the letter substitutions. At least one real
/// digit is required, so a word that happens to be all lookalikes cannot pass.
fn digits_of(raw: &str) -> Option<u32> {
    let mut out = String::new();
    let mut real = false;
    for c in raw.chars() {
        match c {
            '0'..='9' => {
                out.push(c);
                real = true;
            }
            'O' | 'Q' => out.push('0'),
            'I' | 'L' => out.push('1'),
            'S' => out.push('5'),
            'B' => out.push('8'),
            'Z' => out.push('2'),
            'G' => out.push('6'),
            ',' | '.' | '_' | ' ' => {}
            _ => return None,
        }
    }
    if !real || out.is_empty() || out.len() > 6 {
        return None;
    }
    out.parse().ok()
}

/// The pop-up that names itself: `CHEST`, `+600 XP CHEST`, `RARE CHEST`.
fn label_chests(lines: &[Line]) -> Vec<ChestHit> {
    let mut out: Vec<ChestHit> = Vec::new();
    for (i, anchor) in lines.iter().enumerate() {
        let up = anchor.text.to_uppercase();
        if !has_word(&up, "CHEST") {
            continue;
        }
        // A pop-up names a chest in a couple of words and the game prints it in
        // caps (`CHEST`, `+600 XP CHEST`). A quest line that mentions one is a
        // sentence, and a sentence has lowercase letters.
        if anchor.text.chars().any(|c| c.is_lowercase()) {
            continue;
        }
        let mut confidence: f64 = 0.5;
        let band = (anchor.h.max(18) as f64 * 3.0).max(48.0);
        let reach = anchor.w.max(60) as f64 * 2.0;
        let (mut x0, mut y0) = (anchor.x, anchor.y);
        let (mut x1, mut y1) = (anchor.x + anchor.w, anchor.y + anchor.h);
        let mut words = vec![anchor.text.trim().to_string()];
        for (j, line) in lines.iter().enumerate() {
            if i == j {
                continue;
            }
            if (line.cy() - anchor.cy()).abs() > band {
                continue;
            }
            if (line.cx() - anchor.cx()).abs() > reach {
                continue;
            }
            x0 = x0.min(line.x);
            y0 = y0.min(line.y);
            x1 = x1.max(line.x + line.w);
            y1 = y1.max(line.y + line.h);
            if words.len() < 3 {
                words.push(line.text.trim().to_string());
            }
        }
        let joined = words.join(" ");
        if joined.to_uppercase().contains("XP") || joined.contains('+') {
            confidence += 0.2;
        }
        if is_rarity(&joined) {
            confidence += 0.1;
        }
        if words.len() > 1 {
            confidence += 0.05;
        }
        if up.contains("GOLDEN") {
            confidence += 0.05;
        }
        let hit = ChestHit {
            text: tidy(&joined, 90),
            confidence: confidence.min(0.97),
            bbox: PxRect {
                x: x0.max(0),
                y: y0.max(0),
                w: (x1 - x0).max(1),
                h: (y1 - y0).max(1),
            },
        };
        if hit.confidence >= 0.5 {
            out.push(hit);
        }
    }
    out
}

/// The best labelled pop-up: calibration wants one box, not a list.
fn label_chest(lines: &[Line]) -> Option<ChestHit> {
    label_chests(lines).into_iter().max_by(|a, b| {
        a.confidence
            .partial_cmp(&b.confidence)
            .unwrap_or(std::cmp::Ordering::Equal)
    })
}

/// The live region for a detected pop-up: the union box plus enough margin for
/// OCR, never smaller than a sixteenth of the client area wide. Normalised, so
/// resolution and HUD scale changes keep working.
pub fn chest_roi(hit: &ChestHit, frame_w: i32, frame_h: i32) -> NormRect {
    let fw = frame_w.max(1) as f64;
    let fh = frame_h.max(1) as f64;
    let b = hit.bbox;
    let cx = (b.x as f64 + b.w as f64 / 2.0) / fw;
    let cy = (b.y as f64 + b.h as f64 / 2.0) / fh;
    let w = ((b.w as f64 / fw) * 1.6).max(0.16).min(0.9);
    let h = ((b.h as f64 / fh) * 2.4).max(0.05).min(0.5);
    NormRect {
        x: (cx - w / 2.0).clamp(0.0, 1.0 - w),
        y: (cy - h / 2.0).clamp(0.0, 1.0 - h),
        w,
        h,
    }
}

/// Setup only: find a chest pop-up, or failing that, an XP toast in the middle
/// of the screen.
///
/// Fortnite does not always print the word `CHEST` — often the pop-up is just
/// `+600 XP`. Calibration can propose a region around that, because the player
/// has just been asked to open a chest. Counting never uses this looser rule:
/// an XP line alone is not proof of a chest.
pub fn calibration(lines: &[Line], frame_w: i32, frame_h: i32) -> Option<ChestHit> {
    if let Some(hit) =
        label_chest(lines).or_else(|| xp_hits(lines, Some((frame_w, frame_h))).into_iter().next())
    {
        return Some(hit);
    }
    let fw = frame_w.max(1) as f64;
    let fh = frame_h.max(1) as f64;
    let mut best: Option<ChestHit> = None;
    for line in lines {
        let up = line.text.to_uppercase();
        let xp = has_word(&up, "XP") || up.contains('+');
        if !xp || !line.text.chars().any(|c| c.is_ascii_digit()) {
            continue;
        }
        // The middle band only: the quest tracker and the top HUD also print XP.
        let cy = line.cy() / fh;
        let cx = line.cx() / fw;
        if !(0.42..=0.82).contains(&cy) || !(0.20..=0.75).contains(&cx) {
            continue;
        }
        if line.w < 45 {
            continue;
        }
        let hit = ChestHit {
            text: tidy(&line.text, 90),
            confidence: 0.45,
            bbox: PxRect {
                x: line.x.max(0),
                y: line.y.max(0),
                w: line.w.max(1),
                h: line.h.max(1),
            },
        };
        if best
            .as_ref()
            .map(|b| hit.bbox.w * hit.bbox.h > b.bbox.w * b.bbox.h)
            .unwrap_or(true)
        {
            best = Some(hit);
        }
    }
    best
}

/* ------------------------------------------------------------------ quests */

pub fn quests(lines: &[Line]) -> Vec<QuestGroup> {
    let mut ordered: Vec<&Line> = lines.iter().collect();
    ordered.sort_by(|a, b| a.y.cmp(&b.y).then(a.x.cmp(&b.x)));
    let headers: Vec<&Line> = ordered
        .iter()
        .copied()
        .filter(|l| is_quest_header(&l.text))
        .collect();

    let group_for = |line: &Line| -> String {
        headers
            .iter()
            .filter(|h| h.y <= line.y + 8 && (line.y - h.y) < 900)
            .last()
            .map(|h| tidy(&h.text, 40))
            .unwrap_or_else(|| "Quests".to_string())
    };

    let mut groups: Vec<QuestGroup> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let mut pending: Option<(String, f64)> = None;
    let mut last: Option<(usize, usize, f64)> = None;

    for line in ordered.iter().copied() {
        let text = tidy(&line.text, 120);
        if text.is_empty() || is_quest_header(&text) {
            continue;
        }
        let progress = progress(&text);
        let xp = xp_reward(&text);
        let letters = alphabetic(&text) >= 3;
        let is_ui = ui_word(&text);

        if letters && progress.is_none() && xp.is_none() && !is_ui && is_title(&text) {
            pending = Some((text, line.cy()));
            continue;
        }

        if letters && (progress.is_some() || xp.is_some()) {
            pending = None;
            push_quest(
                &mut groups,
                &mut seen,
                group_for(&line),
                Quest { text, progress, xp },
            );
            if let Some(g) = groups.last() {
                last = Some((groups.len() - 1, g.quests.len() - 1, line.cy()));
            }
            continue;
        }

        if progress.is_none() && xp.is_none() {
            continue;
        }

        // A bare "0/5" or "5,000 XP" belongs to the line above it, and a quest
        // title can be above that. Take the title when it is still close.
        if let Some((title, ty)) = pending.clone() {
            if (line.cy() - ty).abs() <= 80.0 {
                pending = None;
                push_quest(
                    &mut groups,
                    &mut seen,
                    group_for(&line),
                    Quest {
                        text: title,
                        progress,
                        xp,
                    },
                );
                if !groups.is_empty() {
                    last = Some((
                        groups.len() - 1,
                        groups.last().map(|g| g.quests.len() - 1).unwrap_or(0),
                        line.cy(),
                    ));
                }
                continue;
            }
        }
        if let Some((gi, qi, ly)) = last {
            if (line.cy() - ly).abs() <= 70.0 {
                if let Some(q) = groups.get_mut(gi).and_then(|g| g.quests.get_mut(qi)) {
                    if progress.is_some() {
                        q.progress = progress;
                    }
                    if xp.is_some() {
                        q.xp = xp;
                    }
                    last = Some((gi, qi, line.cy()));
                }
            }
        }
    }

    groups.retain(|g| !g.quests.is_empty());
    for g in &mut groups {
        g.quests.truncate(40);
    }
    groups
}

fn push_quest(
    groups: &mut Vec<QuestGroup>,
    seen: &mut HashSet<String>,
    title: String,
    quest: Quest,
) {
    let key = format!("{}|{}", title.to_lowercase(), quest.text.to_lowercase());
    if !seen.insert(key) {
        return;
    }
    match groups.iter_mut().find(|g| g.title == title) {
        Some(g) => g.quests.push(quest),
        None => groups.push(QuestGroup {
            title,
            quests: vec![quest],
        }),
    }
}

fn is_quest_header(text: &str) -> bool {
    let up = text.to_uppercase();
    matches!(
        up.as_str(),
        "QUESTS"
            | "QUEST"
            | "DAILY"
            | "DAILY QUESTS"
            | "WEEKLY"
            | "WEEKLY QUESTS"
            | "STORY"
            | "STORY QUESTS"
            | "MILESTONES"
            | "EVENTS"
            | "EVENT"
            | "BATTLE PASS"
            | "PASS"
    )
}

fn is_title(text: &str) -> bool {
    let chars = text.chars().count();
    (2..=90).contains(&chars)
        && !text.ends_with(':')
        && !text.starts_with('+')
        && !ui_word(text)
        && type_of(text).is_none()
        && rarity_of(text).is_none()
}

fn progress(text: &str) -> Option<(u32, u32)> {
    let chars: Vec<char> = text.chars().collect();
    for (i, c) in chars.iter().enumerate() {
        if *c != '/' {
            continue;
        }
        // A second slash is a date, not a quest.
        if chars.get(i + 1) == Some(&'/') || (i > 0 && chars.get(i - 1) == Some(&'/')) {
            continue;
        }
        let mut left = i;
        while left > 0 && (chars[left - 1].is_ascii_digit() || chars[left - 1] == ',') {
            left -= 1;
        }
        let mut right = i + 1;
        while right < chars.len() && (chars[right].is_ascii_digit() || chars[right] == ',') {
            right += 1;
        }
        if left == i || right == i + 1 {
            continue;
        }
        let number = |slice: &[char]| -> Option<u32> {
            let text: String = slice.iter().filter(|c| **c != ',').collect();
            text.parse().ok()
        };
        if let (Some(have), Some(want)) = (number(&chars[left..i]), number(&chars[i + 1..right])) {
            if want > 0 && want <= 5_000 && have <= want * 2 {
                return Some((have, want));
            }
        }
    }
    None
}

fn xp_reward(text: &str) -> Option<u64> {
    let up = text.to_uppercase();
    let pos = up.find("XP")?;
    // "5,000 XP": digits immediately before the word.
    let before: Vec<char> = up[..pos].chars().collect();
    let mut end = before.len();
    while end > 0 && before[end - 1] == ' ' {
        end -= 1;
    }
    let mut start = end;
    while start > 0 && (before[start - 1].is_ascii_digit() || before[start - 1] == ',') {
        start -= 1;
    }
    let digits: String = before[start..end]
        .iter()
        .filter(|c| c.is_ascii_digit() || **c == ',')
        .collect();
    let number = digits.replace(',', "");
    if !number.is_empty() {
        if let Ok(n) = number.parse::<u64>() {
            if (1..=10_000_000).contains(&n) {
                return Some(n);
            }
        }
    }
    // "XP 5,000" is the other order some panels use.
    let after: String = up[pos + 2..]
        .chars()
        .skip_while(|c| !c.is_ascii_digit())
        .take_while(|c| c.is_ascii_digit() || *c == ',')
        .filter(|c| c.is_ascii_digit())
        .collect();
    after
        .parse::<u64>()
        .ok()
        .filter(|n| (1..=10_000_000).contains(n))
}

/* -------------------------------------------------------------- cosmetics */

pub fn cosmetics(lines: &[Line]) -> Vec<CosmeticPick> {
    let mut out: Vec<CosmeticPick> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();

    for anchor in lines {
        let kind = type_of(&anchor.text);
        let rarity = rarity_of(&anchor.text);
        if kind.is_none() && rarity.is_none() {
            continue;
        }
        let band = (anchor.h.max(16) as f64 * 4.0).max(48.0);
        let mut cell: Vec<&Line> = lines
            .iter()
            .filter(|l| {
                (l.cy() - anchor.cy()).abs() <= band
                    && (l.cx() - anchor.cx()).abs() <= anchor.w.max(l.w).max(80) as f64 * 1.4
                    && horizontal_overlap(anchor, l)
            })
            .collect();
        cell.sort_by(|a, b| {
            (a.cy() - anchor.cy())
                .abs()
                .partial_cmp(&(b.cy() - anchor.cy()).abs())
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        let Some(name_line) = cell.iter().copied().find(|l| is_cosmetic_name(&l.text)) else {
            continue;
        };
        let cell_kind = cell.iter().find_map(|l| type_of(&l.text));
        let cell_rarity = cell
            .iter()
            .find(|l| rarity_of(&l.text).is_some())
            .map(|l| tidy(&l.text, 40));
        let name = tidy(&name_line.text, 80);
        let key = format!("{}-{}", cell_kind.unwrap_or("other"), locker::slug(&name));
        if !seen.insert(key) {
            continue;
        }
        let confidence = match (cell_kind.is_some(), cell_rarity.is_some()) {
            (true, true) => 92,
            (true, false) => 74,
            (false, true) => 60,
            _ => continue,
        };
        out.push(CosmeticPick {
            name,
            kind: cell_kind.unwrap_or("other").to_string(),
            rarity: cell_rarity.unwrap_or_default(),
            confidence,
        });
        if out.len() >= 80 {
            break;
        }
    }
    out
}

fn horizontal_overlap(a: &Line, b: &Line) -> bool {
    let left = a.x.max(b.x);
    let right = (a.x + a.w).min(b.x + b.w);
    let overlap = right - left;
    let min_w = a.w.min(b.w).max(1);
    overlap as f64 >= min_w as f64 * 0.3
}

pub(crate) fn is_cosmetic_name(text: &str) -> bool {
    let t = text.trim();
    let chars = t.chars().count();
    (2..=60).contains(&chars)
        && alphabetic(t) >= 2
        && !ui_word(t)
        && type_of(t).is_none()
        && rarity_of(t).is_none()
        && progress(t).is_none()
        && xp_reward(t).is_none()
        && !t.ends_with(':')
}

const TYPE_WORDS: &[&str] = &[
    "outfit",
    "outfits",
    "skin",
    "skins",
    "character",
    "characters",
    "back bling",
    "back blings",
    "backbling",
    "backblings",
    "backpack",
    "backpacks",
    "back pack",
    "pickaxe",
    "pickaxes",
    "harvesting tool",
    "harvesting tools",
    "tool",
    "tools",
    "glider",
    "gliders",
    "umbrella",
    "umbrellas",
    "emote",
    "emotes",
    "dance",
    "dances",
    "wrap",
    "wraps",
    "weapon wrap",
    "weapon wraps",
    "music",
    "music pack",
    "music packs",
    "music track",
    "music tracks",
    "jam track",
    "jam tracks",
    "track",
    "tracks",
    "spray",
    "sprays",
    "contrail",
    "contrails",
    "loading screen",
    "loading screens",
    "banner",
    "banners",
    "instrument",
    "instruments",
    "guitar",
    "keytar",
    "drums",
    "bass",
    "vehicle",
    "vehicles",
    "car",
    "cars",
    "suv",
    "suvs",
    "sedan",
    "sedans",
];

const RARITY_WORDS: &[&str] = &[
    "common",
    "uncommon",
    "rare",
    "epic",
    "legendary",
    "mythic",
    "exotic",
    "icon",
    "icon series",
    "frozen",
    "frozen series",
    "lava",
    "lava series",
    "dark",
    "dark series",
    "slurp",
    "slurp series",
    "shadow",
    "shadow series",
    "marvel",
    "marvel series",
    "dc",
    "dc series",
    "star wars",
    "star wars series",
    "gaming legends",
    "gaming legends series",
    "limited",
];

const UI_WORDS: &[&str] = &[
    "locker",
    "all",
    "search",
    "sort",
    "filter",
    "equip",
    "equipped",
    "favorite",
    "favorites",
    "random",
    "back",
    "owned",
    "new",
    "styles",
    "style",
    "variants",
    "archive",
    "presets",
    "shop",
    "item shop",
    "battle pass",
    "quests",
    "quest",
    "daily",
    "weekly",
    "story",
    "milestones",
    "event",
    "events",
    "rewards",
    "reward",
    "level",
    "levels",
    "tier",
    "tiers",
    "season",
    "claim",
    "claimed",
    "view",
    "details",
    "preview",
    "select",
    "continue",
    "close",
    "save",
    "buy",
    "purchase",
    "gift",
    "bundles",
    "bundle",
    "featured",
    "limited time",
    "sort by",
    "filter by",
    "show all",
    "owned only",
    "favorites only",
];

pub(crate) fn type_of(text: &str) -> Option<&'static str> {
    let n = norm(text);
    if !TYPE_WORDS.contains(&n.as_str()) {
        return None;
    }
    let key = locker::kind_key(&n);
    (key != "other").then_some(key)
}

pub(crate) fn rarity_of(text: &str) -> Option<&'static str> {
    let n = norm(text);
    RARITY_WORDS.iter().find(|r| **r == n).map(|r| *r)
}

pub(crate) fn ui_word(text: &str) -> bool {
    let n = norm(text);
    UI_WORDS.contains(&n.as_str())
}

/* ------------------------------------------------------------------ shared */

fn norm(text: &str) -> String {
    text.trim()
        .trim_matches(|c: char| !c.is_alphanumeric())
        .to_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn has_word(text: &str, word: &str) -> bool {
    text.split(|c: char| !c.is_alphanumeric())
        .any(|part| part.eq_ignore_ascii_case(word))
}

pub(crate) fn is_rarity(text: &str) -> bool {
    let up = text.to_uppercase();
    RARITY_WORDS
        .iter()
        .any(|r| has_word(&up, &r.to_uppercase()))
}

pub(crate) fn alphabetic(text: &str) -> usize {
    text.chars().filter(|c| c.is_alphabetic()).count()
}

pub(crate) fn tidy_public(text: &str, max: usize) -> String {
    tidy(text, max)
}

fn tidy(text: &str, max: usize) -> String {
    let clean = text
        .trim()
        .trim_start_matches(|c: char| matches!(c, '•' | '·' | '-' | '*' | '>'))
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    clean
        .chars()
        .take(max)
        .collect::<String>()
        .trim()
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(text: &str, x: i32, y: i32, w: i32, h: i32) -> Line {
        Line {
            text: text.to_string(),
            x,
            y,
            w,
            h,
        }
    }

    #[test]
    fn finds_the_xp_chest_popup_and_its_region() {
        let lines = vec![
            line("+600 XP", 700, 560, 120, 30),
            line("CHEST", 740, 600, 90, 30),
            line("Eliminate 3 opponents", 80, 300, 260, 20),
        ];
        let hit = chest(&lines).expect("popup");
        assert!(hit.confidence >= 0.75, "{}", hit.confidence);
        assert_eq!(hit.bbox.x, 700);
        assert_eq!(hit.bbox.y, 560);
        assert_eq!(hit.bbox.w, 130);
        assert_eq!(hit.bbox.h, 70);

        let roi = chest_roi(&hit, 1920, 1080);
        roi.validate().unwrap();
        assert!(roi.w >= 0.16 && roi.h >= 0.05);
        assert!(roi.x < 0.37 && roi.y < 0.56, "{roi:?}");
    }

    #[test]
    fn reads_the_bare_600xp_toast_as_a_chest() {
        // captures/scan-2026-12-02T23-40-25Z: what opening a chest actually puts
        // on screen this season. There is no CHEST label to anchor on.
        let lines = vec![
            line("The", 176, 51, 16, 7),
            line("+600XP", 1282, 328, 53, 11),
            line("21", 1578, 1003, 18, 13),
        ];
        let hit = chest(&lines).expect("the +600 XP toast is the chest");
        assert!(hit.confidence >= 0.75, "{}", hit.confidence);
        assert_eq!(hit.bbox.x, 1282);
        assert_eq!(hit.bbox.y, 328);
        assert_eq!(hit.bbox.w, 53);
        chest_roi(&hit, 1920, 1080).validate().unwrap();
    }

    #[test]
    fn lookalike_digits_are_still_a_chest() {
        // O/0 and I/1 confusion is the commonest HUD misread; each of these used
        // to be a silently missed chest.
        assert!(chest(&[line("+6OOXP", 1300, 322, 53, 11)]).is_some());
        assert!(chest(&[line("+6O0 XP", 1300, 322, 53, 12)]).is_some());
        assert!(chest(&[line("+ 6O0xp", 1290, 322, 60, 12)]).is_some());
        // The 600 gate and the sign gate still hold.
        assert!(chest(&[line("+6000XP", 1300, 322, 60, 11)]).is_none());
        assert!(chest(&[line("6OOXP", 1300, 322, 53, 11)]).is_none());
        assert!(chest(&[line("1,OOO xp", 57, 157, 49, 10)]).is_none());
    }

    #[test]
    fn a_toast_split_over_two_lines_counts_once() {
        let lines = vec![
            line("+600", 1300, 318, 30, 11),
            line("XP", 1310, 318, 18, 11),
        ];
        let hits = chests(&lines);
        assert_eq!(hits.len(), 1);
        assert!(hits[0].text.contains("+600") && hits[0].text.contains("XP"));
    }

    #[test]
    fn two_toasts_in_one_frame_are_two_hits() {
        let lines = vec![
            line("+600XP", 1300, 300, 53, 11),
            line("+600XP", 1300, 700, 53, 11),
        ];
        assert_eq!(chests(&lines).len(), 2);
        // The labelled rule and the bare rule must not double-count one toast.
        let both = vec![
            line("CHEST", 1300, 286, 40, 11),
            line("+600XP", 1300, 300, 53, 11),
        ];
        assert_eq!(chests(&both).len(), 1);
        // And an absurd pile of them is a summary screen, not four chests.
        let many: Vec<Line> = (0..9)
            .map(|i| line("+600XP", 1300, 200 + i * 60, 53, 11))
            .collect();
        assert_eq!(chests(&many).len(), MAX_HITS);
    }

    #[test]
    fn elimination_and_quest_xp_are_not_chests() {
        // The same column, from captures/scan-2026-12-02T23-41-28Z-…-23-46-11Z:
        // +250 and +200 are eliminations, +900 and +2,550 are something else,
        // and the left-hand tracker prints thousands without a sign.
        let lines = vec![
            line("+250XP", 1277, 328, 54, 11),
            line("+200 XP", 1273, 322, 53, 12),
            line("+ 900 xp", 1275, 328, 53, 11),
            line("+ 2,550XP", 1248, 271, 65, 17),
            line("1,000 xp", 57, 157, 49, 10),
        ];
        assert!(chest(&lines).is_none(), "only +600 is a chest");
    }

    #[test]
    fn a_quest_card_in_the_lobby_is_not_a_chest_popup() {
        // captures/scan-2026-12-02T23-31-43Z-00049: the game-mode screen, whose
        // LUCKY LOCATOR quest says "Locate a buried Chest...". The old anchor
        // rule merged the heading and both description lines into a 514×70
        // pop-up at 55% confidence.
        let lines = vec![
            line("966.7K", 116, 65, 82, 18),
            line("'PLAYING BATTLE ROYALE", 220, 66, 301, 17),
            line("BUILD", 1298, 120, 79, 16),
            line("ZERO BUILD", 1563, 120, 156, 16),
            line("Ranked", 1194, 234, 81, 16),
            line("OFF", 1193, 259, 49, 16),
            line("Team Size", 1193, 359, 113, 17),
            line("SQUAD", 1193, 385, 94, 18),
            line("Team Fill", 1193, 485, 99, 16),
            line("FILL", 1194, 511, 52, 15),
            line("Gizmos", 1194, 603, 79, 18),
            line("Expires in 2D", 1230, 638, 126, 18),
            line("LUCKY LOCATOR", 1194, 771, 224, 16),
            line(
                "Locate a buried Chest, likely to contain a sprite you're",
                1194,
                802,
                514,
                17,
            ),
            line("looking for!", 1194, 823, 106, 18),
            line("BATTLE", 104, 888, 251, 50),
            line("PLAY", 1323, 945, 89, 29),
            line("ROYALE", 104, 948, 251, 51),
            line("DONE", 1635, 952, 73, 16),
        ];
        assert!(chest(&lines).is_none(), "a quest card is not a chest");
    }

    #[test]
    fn a_quest_mention_is_not_a_chest_popup() {
        let lines = vec![
            line("Search 3 chests", 80, 300, 220, 20),
            line("0/3", 80, 326, 40, 18),
        ];
        assert!(chest(&lines).is_none());
    }

    #[test]
    fn groups_quests_under_their_heading_and_merges_progress() {
        let lines = vec![
            line("QUESTS", 80, 100, 90, 24),
            line("Eliminate 5 opponents", 80, 140, 240, 22),
            line("1/5", 80, 166, 40, 18),
            line("5,000 XP", 80, 166, 90, 18),
            line("DAILY", 80, 240, 70, 22),
            line("Search 3 chests", 80, 280, 200, 22),
            line("0/3", 80, 306, 40, 18),
        ];
        let groups = quests(&lines);
        assert_eq!(groups.len(), 2, "{groups:?}");
        assert_eq!(groups[0].title, "QUESTS");
        assert_eq!(groups[0].quests[0].progress, Some((1, 5)));
        assert_eq!(groups[0].quests[0].xp, Some(5_000));
        assert_eq!(groups[1].title, "DAILY");
        assert_eq!(groups[1].quests[0].progress, Some((0, 3)));
    }

    #[test]
    fn dates_are_not_quests() {
        let lines = vec![line("Season ends 12/05", 80, 300, 200, 20)];
        assert!(quests(&lines).is_empty());
    }

    #[test]
    fn reads_a_cosmetic_card_from_its_name_type_and_rarity() {
        let lines = vec![
            line("Midas", 100, 300, 80, 20),
            line("Legendary", 100, 324, 70, 16),
            line("Outfit", 100, 344, 50, 16),
            line("Lynx", 400, 300, 60, 20),
            line("Epic", 400, 324, 40, 16),
            line("Outfit", 400, 344, 50, 16),
        ];
        let picks = cosmetics(&lines);
        assert_eq!(picks.len(), 2, "{picks:?}");
        assert_eq!(picks[0].name, "Midas");
        assert_eq!(picks[0].kind, "outfit");
        assert_eq!(picks[0].rarity, "Legendary");
        assert!(picks[0].confidence >= 90);
        assert_eq!(picks[1].name, "Lynx");
    }

    #[test]
    fn a_locker_screen_without_type_labels_still_offers_names() {
        let lines = vec![
            line("LOCKER", 60, 40, 90, 24),
            line("Outfits", 60, 90, 80, 20),
            line("Back Bling", 170, 90, 90, 20),
            line("Gliders", 280, 90, 70, 20),
            line("Midas", 100, 300, 80, 20),
            line("Renegade Raider", 400, 300, 140, 20),
            line("Equip", 100, 700, 60, 20),
            line("Search", 900, 90, 70, 20),
        ];
        let reading = analyze(&lines);
        assert_eq!(reading.cosmetics.len(), 2, "{:?}", reading.cosmetics);
        assert!(reading.cosmetics.iter().all(|c| c.confidence == 55));
        assert!(reading.cosmetics.iter().any(|c| c.name == "Midas"));
        assert!(reading
            .cosmetics
            .iter()
            .any(|c| c.name == "Renegade Raider"));
    }

    #[test]
    fn calibration_falls_back_to_an_xp_toast_without_the_word_chest() {
        let lines = vec![line("+ 600 XP", 800, 640, 140, 30)];
        let hit = calibration(&lines, 1920, 1080).expect("an XP toast is enough for setup");
        assert!(hit.confidence < 0.5, "looser than a real pop-up");
        assert!(hit.text.to_uppercase().contains("XP"));
    }

    #[test]
    fn calibration_ignores_xp_in_the_top_hud() {
        let lines = vec![line("+ 600 XP", 800, 60, 140, 30)];
        assert!(calibration(&lines, 1920, 1080).is_none());
    }

    #[test]
    fn calibration_prefers_a_real_chest_pop_up() {
        let lines = vec![
            line("+ 600 XP", 800, 640, 140, 30),
            line("CHEST", 802, 680, 110, 26),
        ];
        let hit = calibration(&lines, 1920, 1080).expect("chest");
        assert!(hit.confidence >= 0.5);
        assert!(hit.text.to_uppercase().contains("CHEST"));
    }

    #[test]
    fn ignores_locker_chrome_and_rarity_without_a_name() {
        let lines = vec![
            line("Outfits", 100, 60, 80, 20),
            line("Search", 300, 60, 70, 20),
            line("Legendary", 700, 300, 70, 16),
        ];
        assert!(cosmetics(&lines).is_empty());
    }

    #[test]
    fn xp_rewards_parse_both_orders() {
        assert_eq!(xp_reward("5,000 XP"), Some(5_000));
        assert_eq!(xp_reward("XP 1,250"), Some(1_250));
        assert_eq!(xp_reward("season 12/05"), None);
    }
}
