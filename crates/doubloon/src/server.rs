//! A very small local HTTP server for the dashboard.
//!
//! No framework, no async runtime, no TLS: it binds `127.0.0.1` and serves a
//! handful of routes to the browser the user already has. The session token in
//! the path is a CSRF defence — another origin cannot guess the URL, and the
//! server refuses anything outside it.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::time::Duration;

use doubloon_core::ledger::Record;
use doubloon_core::model::{ContainerType, Disposition, Source, TreasureFind};
use doubloon_core::time;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::api::{self, Ctx};
use crate::capture;
use crate::config;
use crate::ocr::Ocr;
use doubloon_core::vision::{classify_popup, Frame, PxRect};

const INDEX_HTML: &str = include_str!("../assets/index.html");
const APP_JS: &str = include_str!("../assets/app.js");
const SCAN_JS: &str = include_str!("../assets/scan.js");
const SESSION_JS: &str = include_str!("../assets/session.js");
const APP_CSS: &str = include_str!("../assets/app.css");

pub fn start(ctx: Arc<Ctx>) -> std::io::Result<String> {
    let listener = TcpListener::bind(("127.0.0.1", ctx.port))?;
    let port = listener.local_addr()?.port();
    let token = ctx.token.clone();
    std::thread::Builder::new()
        .name("doubloon-http".into())
        .spawn(move || {
            for stream in listener.incoming() {
                match stream {
                    Ok(s) => {
                        let ctx = ctx.clone();
                        std::thread::spawn(move || {
                            let _ = handle(s, &ctx);
                        });
                    }
                    Err(_) => break,
                }
            }
        })?;
    Ok(format!("http://127.0.0.1:{port}/s/{token}/"))
}

fn handle(mut stream: TcpStream, ctx: &Ctx) -> std::io::Result<()> {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
    let mut buf = Vec::with_capacity(4096);
    let mut chunk = [0u8; 4096];
    let mut header_end = None;
    while buf.len() < 64 * 1024 {
        let n = stream.read(&mut chunk)?;
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..n]);
        if let Some(pos) = find(&buf, b"\r\n\r\n") {
            header_end = Some(pos + 4);
            break;
        }
    }
    let Some(header_end) = header_end else {
        return respond(&mut stream, 400, "text/plain", b"bad request", &[]);
    };

    let head = String::from_utf8_lossy(&buf[..header_end]).to_string();
    let mut lines = head.split("\r\n");
    let request_line = lines.next().unwrap_or("");
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let path = parts.next().unwrap_or("/");

    let mut content_length = 0usize;
    for line in lines {
        let lower = line.to_ascii_lowercase();
        if let Some(v) = lower.strip_prefix("content-length:") {
            content_length = v.trim().parse().unwrap_or(0);
        }
    }
    let mut body = buf[header_end..].to_vec();
    while body.len() < content_length {
        let n = stream.read(&mut chunk)?;
        if n == 0 {
            break;
        }
        body.extend_from_slice(&chunk[..n]);
    }
    if content_length > 0 {
        body.truncate(content_length);
    }

    // The browser asks for a favicon on every load; answering it outside the
    // session path keeps the console clean instead of logging a 403 each time.
    if path == "/favicon.ico" {
        return respond(&mut stream, 204, "image/x-icon", b"", &[]);
    }

    let prefix = format!("/s/{}", ctx.token);
    // The page loads its assets relatively. Without the trailing slash the
    // browser resolves them against /s/ and every one of them 403s, leaving a
    // blank "Opening the ledger…" forever.
    if path == prefix {
        let location = format!("{prefix}/");
        return respond(&mut stream, 301, "text/plain", b"", &[("Location", &location)]);
    }
    if !path.starts_with(&prefix) {
        return respond(&mut stream, 403, "text/plain", b"forbidden", &[]);
    }
    let after = &path[prefix.len()..];
    // `route` drives the match; `query` carries `format=` for exports.
    let (route, query) = after.split_once('?').unwrap_or((after, ""));

    match (method, route) {
        ("GET", "" | "/") => respond(
            &mut stream,
            200,
            "text/html; charset=utf-8",
            INDEX_HTML.as_bytes(),
            &[],
        ),
        ("GET", "/app.js") => respond(
            &mut stream,
            200,
            "text/javascript; charset=utf-8",
            APP_JS.as_bytes(),
            &[],
        ),
        ("GET", "/scan.js") => respond(
            &mut stream,
            200,
            "text/javascript; charset=utf-8",
            SCAN_JS.as_bytes(),
            &[],
        ),
        ("GET", "/session.js") => respond(
            &mut stream,
            200,
            "text/javascript; charset=utf-8",
            SESSION_JS.as_bytes(),
            &[],
        ),
        ("GET", "/app.css") => respond(
            &mut stream,
            200,
            "text/css; charset=utf-8",
            APP_CSS.as_bytes(),
            &[],
        ),
        ("GET", "/api/state") => {
            let v = api::state(ctx);
            respond_json(&mut stream, &v)
        }
        ("GET", "/api/frame") => match grab_frame(ctx) {
            Ok((frame, note)) => {
                let bmp = encode_bmp(&frame);
                // Header values are ISO-8859-1 on the wire; the note carries a
                // window title, so percent-encode it and let the page decode it.
                let safe = header_safe(&note);
                respond(
                    &mut stream,
                    200,
                    "image/bmp",
                    &bmp,
                    &[("X-Doubloon-Note", &safe)],
                )
            }
            Err(e) => respond(&mut stream, 503, "text/plain", e.as_bytes(), &[]),
        },
        ("POST", "/api/testread") => match test_read(ctx) {
            Ok(v) => respond_json(&mut stream, &v),
            Err(e) => respond_json(&mut stream, &json!({ "ok": false, "error": e })),
        },
        ("POST", "/api/find") => match set_find(ctx, &body) {
            Ok(v) => respond_json(&mut stream, &v),
            Err(e) => respond_json(&mut stream, &json!({ "ok": false, "error": e })),
        },
        ("POST", "/api/chest") => match add_manual(ctx, &body) {
            Ok(v) => respond_json(&mut stream, &v),
            Err(e) => respond_json(&mut stream, &json!({ "ok": false, "error": e })),
        },
        ("POST", "/api/pass") => match set_pass(ctx, &body) {
            Ok(v) => respond_json(&mut stream, &v),
            Err(e) => respond_json(&mut stream, &json!({ "ok": false, "error": e })),
        },
        ("POST", "/api/scan") => match scan_screen(ctx) {
            Ok(v) => respond_json(&mut stream, &v),
            Err(e) => respond_json(&mut stream, &json!({ "ok": false, "error": e })),
        },
        ("GET", "/api/scan/frame") => match ctx.scan.lock().ok().and_then(|s| s.as_ref().cloned()) {
            Some(frame) => respond(&mut stream, 200, "image/bmp", &encode_bmp(&frame), &[]),
            None => respond(&mut stream, 404, "text/plain", b"no scan yet", &[]),
        },
        ("GET", "/api/export") => match export(ctx, query) {
            Ok((name, mime, bytes)) => {
                let disposition = format!("attachment; filename=\"{name}\"");
                respond(
                    &mut stream,
                    200,
                    mime,
                    &bytes,
                    &[("Content-Disposition", &disposition)],
                )
            }
            Err(e) => respond_json_status(
                &mut stream,
                400,
                &json!({ "ok": false, "error": e }),
            ),
        },
        ("POST", "/api/config") => match save_config(ctx, &body) {
            Ok(v) => respond_json(&mut stream, &v),
            Err(e) => respond_json(&mut stream, &json!({ "ok": false, "error": e })),
        },
        ("POST", "/api/overlay") => match toggle_overlay(ctx, &body) {
            Ok(v) => respond_json(&mut stream, &v),
            Err(e) => respond_json(&mut stream, &json!({ "ok": false, "error": e })),
        },
        ("GET", _) => respond(&mut stream, 404, "text/plain", b"not found", &[]),
        _ => respond(&mut stream, 405, "text/plain", b"method not allowed", &[]),
    }
}

/// Percent-encode a header value: ASCII visible characters stay, everything
/// else (including UTF-8 window titles) becomes %XX.
fn header_safe(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.as_bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(*b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|w| w == needle)
}

fn respond(
    stream: &mut TcpStream,
    status: u16,
    content_type: &str,
    body: &[u8],
    extra: &[(&str, &str)],
) -> std::io::Result<()> {
    let reason = match status {
        200 => "OK",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        503 => "Service Unavailable",
        _ => "OK",
    };
    // The dashboard is local, but it is still a browser origin. A page CSP
    // means a bad string in the ledger or an OCR reading cannot pull in a remote
    // script or image; blob: is needed by the Setup frame preview.
    let mut head = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nContent-Security-Policy: default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; connect-src 'self'; object-src 'none'; base-uri 'none'; form-action 'none'\r\nX-Content-Type-Options: nosniff\r\nConnection: close\r\n",
        body.len()
    );
    for (k, v) in extra {
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    head.push_str("\r\n");
    stream.write_all(head.as_bytes())?;
    stream.write_all(body)?;
    stream.flush()
}

fn respond_json(stream: &mut TcpStream, value: &Value) -> std::io::Result<()> {
    respond_json_status(stream, 200, value)
}

fn respond_json_status(stream: &mut TcpStream, status: u16, value: &Value) -> std::io::Result<()> {
    let body = serde_json::to_vec(value).unwrap_or_else(|_| b"{\"ok\":false}".to_vec());
    respond(stream, status, "application/json", &body, &[])
}

fn with_ledger<T>(ctx: &Ctx, f: impl FnOnce(&mut doubloon_core::Ledger) -> T) -> T {
    let mut guard = ctx.ledger.lock().unwrap_or_else(|e| e.into_inner());
    f(&mut guard)
}

#[derive(Deserialize)]
struct FindRequest {
    item_id: String,
    owned: bool,
}

fn set_find(ctx: &Ctx, body: &[u8]) -> Result<Value, String> {
    let req: FindRequest = serde_json::from_slice(body).map_err(|e| e.to_string())?;
    // Only the 25 collectables are tickable. The token is a one-off prize and the
    // gizmos are repeatable consumables, so neither belongs in an ownership list
    // that claims to be "the set".
    let valid = doubloon_core::catalog::item(&req.item_id)
        .map(|i| i.week.is_some())
        .unwrap_or(false)
        || req.item_id == doubloon_core::catalog::TOKEN_ID;
    if !valid {
        return Err(format!("not a collectable item id: {:?}", req.item_id));
    }
    let now = time::now_unix();
    let record = if req.owned {
        Record::Find {
            find: TreasureFind {
                item_id: req.item_id.clone(),
                first_seen_match_id: "manual".to_string(),
                observed_at: now,
                source: Source::Manual,
            },
        }
    } else {
        Record::Unfind {
            item_id: req.item_id.clone(),
        }
    };
    with_ledger(ctx, |l| l.append(record)).map_err(|e| e.to_string())?;
    Ok(api::state(ctx))
}

#[derive(Deserialize)]
struct ChestRequest {
    #[serde(default)]
    count: u32,
    #[serde(default)]
    kind: Option<String>,
}

fn add_manual(ctx: &Ctx, body: &[u8]) -> Result<Value, String> {
    let req: ChestRequest = serde_json::from_slice(body).unwrap_or(ChestRequest {
        count: 1,
        kind: None,
    });
    let kind = match req.kind.as_deref() {
        Some("sprite") => ContainerType::Sprite,
        Some("rare") => ContainerType::Rare,
        _ => ContainerType::Normal,
    };
    let now = time::now_unix();
    let count = req.count.clamp(1, 20);
    let match_id = format!("manual-{}", &time::format_utc(now)[..10]);
    // Two clicks in the same second must not collide on container_id: the
    // ledger would treat the second one as a duplicate and silently drop it.
    static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let records: Vec<Record> = (0..count)
        .map(|i| {
            let mut event = doubloon_core::ChestEvent::live(match_id.clone(), 0, now, kind);
            let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            event.container_id = format!("manual-{now}-{seq}-{i}");
            event.source = Source::Manual;
            event.confidence = 1.0;
            Record::Chest { event }
        })
        .collect();
    with_ledger(ctx, |l| l.append_many(records)).map_err(|e| e.to_string())?;
    Ok(api::state(ctx))
}

#[derive(Deserialize)]
struct PassRequest {
    id: String,
    #[serde(default)]
    level: Option<u32>,
    #[serde(default)]
    target: Option<u32>,
    #[serde(default)]
    delta: Option<i32>,
}

/// Set or nudge one pass. Levels are never clamped to the track (that lives in
/// `passes::resolve`); shortening a track keeps the earned level visible.
fn set_pass(ctx: &Ctx, body: &[u8]) -> Result<Value, String> {
    let req: PassRequest = serde_json::from_slice(body).map_err(|e| e.to_string())?;
    let def = doubloon_core::passes::def(&req.id)
        .ok_or_else(|| format!("unknown pass {:?}", req.id))?;
    let update = doubloon_core::passes::Update {
        level: req.level,
        delta: req.delta,
        target: req.target,
    };
    with_ledger(ctx, |l| {
        let saved = l.pass(def.id).cloned();
        let next = doubloon_core::passes::resolve(saved.as_ref(), update)
            .map_err(|e| e.to_string())?;
        l.append(Record::Pass {
            id: def.id.into(),
            level: next.level,
            target: next.target,
        })
        .map_err(|e| e.to_string())
    })?;
    Ok(api::state(ctx))
}

fn save_config(ctx: &Ctx, body: &[u8]) -> Result<Value, String> {
    let incoming: config::Config = serde_json::from_slice(body).map_err(|e| e.to_string())?;
    let incoming = incoming.sanitised();
    config::save(&ctx.paths.config(), &incoming).map_err(|e| e.to_string())?;
    if let Ok(mut slot) = ctx.cfg.write() {
        *slot = incoming;
    }
    Ok(api::state(ctx))
}

fn toggle_overlay(ctx: &Ctx, body: &[u8]) -> Result<Value, String> {
    #[derive(Deserialize)]
    struct Req {
        enabled: bool,
    }
    let req: Req = serde_json::from_slice(body).map_err(|e| e.to_string())?;
    let mut cfg = ctx.cfg.read().map(|c| c.clone()).unwrap_or_default();
    cfg.overlay = req.enabled;
    config::save(&ctx.paths.config(), &cfg).map_err(|e| e.to_string())?;
    if let Ok(mut slot) = ctx.cfg.write() {
        *slot = cfg;
    }
    Ok(api::state(ctx))
}

struct Grabbed {
    frame: Frame,
    source: &'static str,
    note: String,
}

/// The one owner of "read the game's client area, or the desktop". Calibration,
/// the Scan tab and the OCR test all depend on this geometry; two copies of it
/// had already started to drift.
fn grab_client(
    ctx: &Ctx,
    region: Option<(i32, i32, i32, i32)>,
) -> Result<Grabbed, String> {
    let cfg = ctx.cfg.read().map(|c| c.clone()).unwrap_or_default();
    let mut capturer = capture::Capturer::new()?;
    // Every entry point is clicked from a browser, which is by definition on top
    // of the game. Ask the window for its own surface first; fall back to the
    // desktop only when that is refused.
    let (frame, source, note) = match capture::find_window(cfg.window.as_deref()) {
        Some(g) => match capture::client_rect(g.hwnd) {
            Some((gx, gy, cw, ch)) => {
                // A region is client-relative, exactly like the OCR test's ROI.
                let (rx, ry, rw, rh) = region.unwrap_or((0, 0, cw, ch));
                let (rw, rh) = (rw.min(cw - rx).max(1), rh.min(ch - ry).max(1));
                match capturer.grab_window(g.hwnd, rx, ry, rw, rh) {
                    Ok(f) => (
                        f,
                        "window",
                        format!("{} · {rw}×{rh} · window surface", g.title.trim()),
                    ),
                    Err(e) => (
                        capturer.grab(gx + rx, gy + ry, rw, rh)?,
                        "desktop",
                        format!("{} · {rw}×{rh} · desktop ({e})", g.title.trim()),
                    ),
                }
            }
            None => (
                capturer.grab(0, 0, 1280, 720)?,
                "desktop",
                "window has no client area".to_string(),
            ),
        },
        None => unsafe {
            let (x, y, w, h) = region.unwrap_or((
                0,
                0,
                crate::sys::GetSystemMetrics(0).max(640),
                crate::sys::GetSystemMetrics(1).max(480),
            ));
            (
                capturer.grab(x, y, w, h)?,
                "desktop",
                "no game window — showing the desktop".to_string(),
            )
        },
    };
    // One definition of "blank" for calibration, scanning and the OCR test; a
    // desktop fallback can be black too (locked screen) and used to slip through.
    if capture::looks_blank(&frame) {
        return Err(
            "the screen came back black — the window may be minimised or protected, or the \
             screen is locked"
                .to_string(),
        );
    }
    Ok(Grabbed {
        frame,
        source,
        note,
    })
}

/// Capture for the calibration view: the client surface, scaled to a sane BMP.
fn grab_frame(ctx: &Ctx) -> Result<(Frame, String), String> {
    let grabbed = grab_client(ctx, None)?;
    // Keep the payload sane: a 4K screenshot as a BMP is 33 MB.
    let target = 1400;
    let factor = ((grabbed.frame.w as f32) / target as f32).ceil().max(1.0) as usize;
    let frame = if factor > 1 {
        downscale(&grabbed.frame, factor)
    } else {
        grabbed.frame
    };
    Ok((frame, grabbed.note))
}

fn downscale(frame: &Frame, factor: usize) -> Frame {
    let w = (frame.w / factor).max(1);
    let h = (frame.h / factor).max(1);
    let mut out = Frame::new(w, h);
    for y in 0..h {
        for x in 0..w {
            let mut acc = [0u32; 3];
            let mut n = 0u32;
            for sy in 0..factor {
                for sx in 0..factor {
                    let px = frame.pixel(
                        (x * factor + sx).min(frame.w - 1),
                        (y * factor + sy).min(frame.h - 1),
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

fn test_read(ctx: &Ctx) -> Result<Value, String> {
    let cfg = ctx.cfg.read().map(|c| c.clone()).unwrap_or_default();
    let game = capture::find_window(cfg.window.as_deref())
        .ok_or_else(|| "no game window found — start Fortnite, or set a window name".to_string())?;
    let (_, _, cw, ch) =
        capture::client_rect(game.hwnd).ok_or_else(|| "game window has no client area".to_string())?;
    let roi: PxRect = cfg.roi.to_pixels(cw, ch);
    let grabbed = grab_client(ctx, Some((roi.x, roi.y, roi.w, roi.h)))?;
    let frame = grabbed.frame;
    let source = grabbed.source;
    let upscaled = frame.scaled(cfg.ocr_scale.max(1));
    let ocr = Ocr::new(cfg.ocr_language.as_deref())?;
    let started = std::time::Instant::now();
    let text = ocr.read(&upscaled)?;
    let ms = started.elapsed().as_millis() as u32;
    let kind = classify_popup(&text);
    Ok(json!({
        "ok": true,
        "text": text.trim(),
        "container": kind.map(|k| k.short()),
        "counted": kind.is_some(),
        "roi": { "x": roi.x, "y": roi.y, "w": roi.w, "h": roi.h },
        "client": { "w": cw, "h": ch },
        "ms": ms,
        "language": ocr.language,
        "source": source,
    }))
}

#[cfg(test)]
mod tests {
    use super::{csv_field, export_format, header_safe};

    #[test]
    fn csv_fields_are_quoted_only_when_needed() {
        assert_eq!(csv_field("plain"), "plain");
        assert_eq!(csv_field("a,b"), "\"a,b\"");
        assert_eq!(csv_field("say \"hi\""), "\"say \"\"hi\"\"\"");
        assert_eq!(csv_field("two\nlines"), "\"two\nlines\"");
    }

    #[test]
    fn export_format_accepts_only_known_formats() {
        assert_eq!(export_format("format=csv").unwrap(), "csv");
        assert_eq!(export_format("x=1&format=jsonl").unwrap(), "jsonl");
        assert_eq!(export_format("").unwrap(), "jsonl");
        assert!(export_format("format=bogus").is_err());
    }

    #[test]
    fn header_values_are_percent_encoded() {
        assert_eq!(header_safe("Fortnite"), "Fortnite");
        assert_eq!(header_safe("a b"), "a%20b");
        // The bytes of UTF-8, not the characters.
        assert_eq!(header_safe("·"), "%C2%B7");
        assert_eq!(header_safe("1920×1080"), "1920%C3%971080");
        assert!(header_safe("Fortnite · 1920×1080").is_ascii());
    }
}

/// Full-window OCR for the Scan tab: pass levels, and the raw text with boxes so
/// a wrong read is visible. Nothing is written to the ledger here — the browser
/// asks the user which reading to keep.
fn scan_screen(ctx: &Ctx) -> Result<Value, String> {
    let cfg = ctx.cfg.read().map(|c| c.clone()).unwrap_or_default();
    let grabbed = grab_client(ctx, None)?;
    let frame = grabbed.frame;
    let source = grabbed.source;
    let note = grabbed.note;

    // Ask the engine for its limit only after COM is up: before init, the
    // dimension query silently falls back to a guess.
    let ocr = Ocr::new(cfg.ocr_language.as_deref())?;
    // The OCR engine refuses images past 2600 px on a side, so a 4K screen is
    // scaled down for reading but the preview keeps the same aspect ratio.
    let max = Ocr::max_dimension().max(640) as usize;
    let mut factor = 1usize;
    while frame.w / factor > max || frame.h / factor > max {
        factor += 1;
    }
    let scan_frame = if factor > 1 {
        downscale(&frame, factor)
    } else {
        frame.clone()
    };

    let started = std::time::Instant::now();
    let lines = ocr.read_lines(&scan_frame)?;
    let ms = started.elapsed().as_millis() as u32;
    let text = lines
        .iter()
        .map(|l| l.text.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    let readings = doubloon_core::scan::read_pass_screen(&text);
    let passes: Vec<Value> = readings
        .iter()
        .map(|r| {
            json!({
                "id": r.id,
                "label": r.label,
                "level": r.level,
                "target": r.target,
                "evidence": r.evidence,
            })
        })
        .collect();

    let preview_factor = ((scan_frame.w as f32) / 1400.0).ceil().max(1.0) as usize;
    let preview = if preview_factor > 1 {
        downscale(&scan_frame, preview_factor)
    } else {
        scan_frame.clone()
    };
    if let Ok(mut slot) = ctx.scan.lock() {
        *slot = Some(preview);
    }

    Ok(json!({
        "ok": true,
        "text": text,
        "lines": lines.iter().map(|l| json!({
            "text": l.text,
            "x": l.x,
            "y": l.y,
            "w": l.w,
            "h": l.h,
        })).collect::<Vec<_>>(),
        "passes": passes,
        "ms": ms,
        "source": source,
        "note": note,
        "language": ocr.language,
        "frame": { "w": scan_frame.w, "h": scan_frame.h },
    }))
}

/// `GET /api/export?format=jsonl|csv`. The ledger file is served verbatim for
/// JSONL; the CSV is built from the folded rows so a compacted ledger still
/// exports every chest it knows about.
fn export(ctx: &Ctx, query: &str) -> Result<(String, &'static str, Vec<u8>), String> {
    let format = export_format(query)?;
    let day = &time::format_utc(time::now_unix())[..10];
    match format {
        "csv" => {
            let mut out = String::from(
                "at_iso,at_unix,match_id,container_id,type,disposition,source,confidence\n",
            );
            let ledger = ctx.ledger.lock().unwrap_or_else(|e| e.into_inner());
            for e in ledger.events() {
                let at = e.opened_at as i64;
                let iso = if at > 1_000_000_000 {
                    time::format_utc(at)
                } else {
                    String::new()
                };
                let source = match e.source {
                    Source::Ocr => "live",
                    Source::Manual => "manual",
                    Source::Replay => "replay",
                };
                let disposition = match e.disposition {
                    Disposition::Searched => "searched",
                    Disposition::Broken => "broken",
                };
                out.push_str(&format!(
                    "{},{},{},{},{},{},{},{:.2}\n",
                    iso,
                    if at > 1_000_000_000 { at.to_string() } else { String::new() },
                    csv_field(&e.match_id),
                    csv_field(&e.container_id),
                    e.container_type.short(),
                    disposition,
                    source,
                    e.confidence,
                ));
            }
            Ok((
                format!("doubloon-chests-{day}.csv"),
                "text/csv; charset=utf-8",
                out.into_bytes(),
            ))
        }
        _ => {
            // Hold the ledger lock while reading: the live worker appends to this
            // file, and an export must not stop in the middle of a line.
            let _ledger = ctx.ledger.lock().unwrap_or_else(|e| e.into_inner());
            let bytes = match std::fs::read(ctx.paths.ledger()) {
                Ok(b) => b,
                // A fresh install has no ledger yet; an empty export is honest.
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
                Err(e) => return Err(format!("could not read the ledger: {e}")),
            };
            Ok((
                format!("doubloon-ledger-{day}.jsonl"),
                "application/x-ndjson",
                bytes,
            ))
        }
    }
}

/// `format=` is a closed list. Unknown values are a bad request rather than a
/// quiet JSONL download, so a typo cannot look like it worked.
fn export_format(query: &str) -> Result<&str, String> {
    match query
        .split('&')
        .find_map(|p| p.strip_prefix("format="))
        .unwrap_or("jsonl")
    {
        f @ ("jsonl" | "csv") => Ok(f),
        other => Err(format!("unknown export format {other:?} — use jsonl or csv")),
    }
}

fn csv_field(s: &str) -> String {
    if s.contains(',') || s.contains('"') || s.contains('\n') || s.contains('\r') {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

/// 32-bit BMP, bottom-up. Browsers render it directly, and it needs no encoder.
fn encode_bmp(frame: &Frame) -> Vec<u8> {
    let w = frame.w as u32;
    let h = frame.h as u32;
    let row = w * 4;
    let size = 54 + row * h;
    let mut out = Vec::with_capacity(size as usize);
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&size.to_le_bytes());
    out.extend_from_slice(&[0, 0, 0, 0]);
    out.extend_from_slice(&54u32.to_le_bytes());
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&(w as i32).to_le_bytes());
    out.extend_from_slice(&(h as i32).to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&32u16.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&(row * h).to_le_bytes());
    for _ in 0..4 {
        out.extend_from_slice(&0i32.to_le_bytes());
    }
    for y in (0..frame.h).rev() {
        let start = y * frame.stride;
        out.extend_from_slice(&frame.bgra[start..start + frame.w * 4]);
    }
    out
}
