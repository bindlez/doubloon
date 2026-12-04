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
use doubloon_core::replay::Transcript;
use doubloon_core::screen;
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
const FEATURES_JS: &str = include_str!("../assets/features.js");
const SCAN_JS: &str = include_str!("../assets/scan.js");
const SESSION_JS: &str = include_str!("../assets/session.js");
const LOCKER_JS: &str = include_str!("../assets/locker.js");
const QUESTS_JS: &str = include_str!("../assets/quests.js");
const PLAN_JS: &str = include_str!("../assets/plan.js");
const SHARE_JS: &str = include_str!("../assets/share.js");
const APP_CSS: &str = include_str!("../assets/app.css");
const THEME_CSS: &str = include_str!("../assets/theme.css");
const PLAN_CSS: &str = include_str!("../assets/plan.css");
const SHARE_CSS: &str = include_str!("../assets/share.css");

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
    // Replay transcripts and locker imports are documents, not form posts. A
    // request larger than this is a mistake or a probe; refuse it before its
    // body is read into memory.
    if content_length > 2 * 1024 * 1024 {
        return respond(&mut stream, 413, "text/plain", b"request too large", &[]);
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
        return respond(
            &mut stream,
            301,
            "text/plain",
            b"",
            &[("Location", &location)],
        );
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
        ("GET", "/features.js") => respond(
            &mut stream,
            200,
            "text/javascript; charset=utf-8",
            FEATURES_JS.as_bytes(),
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
        ("GET", "/locker.js") => respond(
            &mut stream,
            200,
            "text/javascript; charset=utf-8",
            LOCKER_JS.as_bytes(),
            &[],
        ),
        ("GET", "/quests.js") => respond(
            &mut stream,
            200,
            "text/javascript; charset=utf-8",
            QUESTS_JS.as_bytes(),
            &[],
        ),
        ("GET", "/plan.js") => respond(
            &mut stream,
            200,
            "text/javascript; charset=utf-8",
            PLAN_JS.as_bytes(),
            &[],
        ),
        ("GET", "/share.js") => respond(
            &mut stream,
            200,
            "text/javascript; charset=utf-8",
            SHARE_JS.as_bytes(),
            &[],
        ),
        ("GET", "/app.css") => respond(
            &mut stream,
            200,
            "text/css; charset=utf-8",
            APP_CSS.as_bytes(),
            &[],
        ),
        ("GET", "/theme.css") => respond(
            &mut stream,
            200,
            "text/css; charset=utf-8",
            THEME_CSS.as_bytes(),
            &[],
        ),
        ("GET", "/plan.css") => respond(
            &mut stream,
            200,
            "text/css; charset=utf-8",
            PLAN_CSS.as_bytes(),
            &[],
        ),
        ("GET", "/share.css") => respond(
            &mut stream,
            200,
            "text/css; charset=utf-8",
            SHARE_CSS.as_bytes(),
            &[],
        ),
        ("GET", "/api/state") => {
            let v = api::state(ctx);
            respond_json(&mut stream, &v)
        }
        // The dates worth remembering, as a calendar file. Everything the
        // Captain's Table shows can leave the app and still be useful.
        ("GET", "/api/calendar.ics") => {
            let ics = doubloon_core::plan::calendar(&ctx.schedule, doubloon_core::time::now_unix());
            respond(
                &mut stream,
                200,
                "text/calendar; charset=utf-8",
                ics.as_bytes(),
                &[(
                    "Content-Disposition",
                    "attachment; filename=\"doubloon.ics\"",
                )],
            )
        }
        ("GET", "/api/history") => match history(ctx, query) {
            Ok(v) => respond_json(&mut stream, &v),
            Err(e) => respond_json_status(&mut stream, 400, &json!({ "ok": false, "error": e })),
        },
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
        ("GET", "/api/scan/frame") => {
            match ctx.scan.lock().ok().and_then(|s| s.as_ref().cloned()) {
                Some(frame) => respond(&mut stream, 200, "image/bmp", &encode_bmp(&frame), &[]),
                None => respond(&mut stream, 404, "text/plain", b"no scan yet", &[]),
            }
        }
        ("GET", "/api/calibrate") => respond_json(&mut stream, &ctx.calib.status()),
        ("POST", "/api/calibrate") => respond_json(&mut stream, &ctx.calib.start()),
        ("POST", "/api/calibrate/stop") => respond_json(&mut stream, &ctx.calib.stop()),
        ("GET", "/api/study") => respond_json(&mut stream, &ctx.study.status()),
        ("POST", "/api/study/start") => {
            let interval = serde_json::from_slice::<Value>(&body)
                .ok()
                .and_then(|v| v.get("interval_ms").and_then(|n| n.as_u64()))
                .unwrap_or(5_000);
            respond_json(&mut stream, &ctx.study.start(interval))
        }
        ("POST", "/api/study/stop") => respond_json(&mut stream, &ctx.study.stop()),
        ("POST", "/api/study/once") => match ctx.study.once() {
            Ok(v) => respond_json(&mut stream, &v),
            Err(e) => respond_json_status(&mut stream, 400, &json!({ "ok": false, "error": e })),
        },
        ("GET", "/api/quests") => respond_json(&mut stream, &api::quests_json(ctx)),
        ("POST", "/api/quests/track") => match track_quests(ctx, &body) {
            Ok(v) => respond_json(&mut stream, &v),
            Err(e) => respond_json_status(&mut stream, 400, &json!({ "ok": false, "error": e })),
        },
        ("POST", "/api/quests/set") => match set_quest(ctx, &body) {
            Ok(v) => respond_json(&mut stream, &v),
            Err(e) => respond_json_status(&mut stream, 400, &json!({ "ok": false, "error": e })),
        },
        ("POST", "/api/quests/remove") => match remove_quest(ctx, &body) {
            Ok(v) => respond_json(&mut stream, &v),
            Err(e) => respond_json_status(&mut stream, 400, &json!({ "ok": false, "error": e })),
        },
        ("GET", "/api/whatif") => {
            // A budget the page cannot price itself: the survival maths stays in
            // the planner, so the slider and the chart can never disagree.
            let chests = query_value(query, "chests")
                .and_then(|v| v.parse::<f64>().ok())
                .unwrap_or(0.0)
                .clamp(0.0, 20_000.0);
            respond_json(&mut stream, &api::whatif(ctx, chests))
        }
        ("POST", "/api/attendance") => match set_attendance(ctx, &body) {
            Ok(v) => respond_json(&mut stream, &v),
            Err(e) => respond_json_status(&mut stream, 400, &json!({ "ok": false, "error": e })),
        },
        ("POST", "/api/token/activate") => match set_token_activation(ctx, &body) {
            Ok(v) => respond_json(&mut stream, &v),
            Err(e) => respond_json_status(&mut stream, 400, &json!({ "ok": false, "error": e })),
        },
        ("GET", "/api/locker") => respond_json(&mut stream, &api::locker(ctx)),
        ("POST", "/api/locker/import") => match import_locker(ctx, &body) {
            Ok(v) => respond_json(&mut stream, &v),
            Err(e) => respond_json_status(&mut stream, 400, &json!({ "ok": false, "error": e })),
        },
        ("POST", "/api/locker/remove") => match remove_cosmetic(ctx, &body) {
            Ok(v) => respond_json(&mut stream, &v),
            Err(e) => respond_json_status(&mut stream, 400, &json!({ "ok": false, "error": e })),
        },
        ("GET", "/api/locker/export") => match export_locker(ctx, query) {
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
            Err(e) => respond_json_status(&mut stream, 400, &json!({ "ok": false, "error": e })),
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
            Err(e) => respond_json_status(&mut stream, 400, &json!({ "ok": false, "error": e })),
        },
        ("POST", "/api/config") => match save_config(ctx, &body) {
            Ok(v) => respond_json(&mut stream, &v),
            Err(e) => respond_json(&mut stream, &json!({ "ok": false, "error": e })),
        },
        ("POST", "/api/replay") => match import_replay(ctx, &body) {
            Ok(v) => respond_json(&mut stream, &v),
            Err(e) => respond_json_status(&mut stream, 400, &json!({ "ok": false, "error": e })),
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
    haystack.windows(needle.len()).position(|w| w == needle)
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
        413 => "Payload Too Large",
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
    // A hand-added chest belongs to whichever mode the counter is watching, or
    // it would land in the battle-royale total from a Reload match.
    let mode = ctx
        .cfg
        .read()
        .map(|c| doubloon_core::model::GameMode::parse(&c.game_mode).unwrap_or_default())
        .unwrap_or_default();
    let match_id = format!("manual-{}", &time::format_utc(now)[..10]);
    // Two clicks in the same second must not collide on container_id: the
    // ledger would treat the second one as a duplicate and silently drop it.
    static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let records: Vec<Record> = (0..count)
        .map(|i| {
            let mut event =
                doubloon_core::ChestEvent::live(match_id.clone(), 0, now, kind).in_mode(mode);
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
    let def =
        doubloon_core::passes::def(&req.id).ok_or_else(|| format!("unknown pass {:?}", req.id))?;
    let update = doubloon_core::passes::Update {
        level: req.level,
        delta: req.delta,
        target: req.target,
    };
    with_ledger(ctx, |l| {
        let saved = l.pass(def.id).cloned();
        let next =
            doubloon_core::passes::resolve(saved.as_ref(), update).map_err(|e| e.to_string())?;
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

/// One value from a query string, decoded as a browser would decode it. History
/// is the only route with filters; a tiny parser keeps the server dependency
/// free and makes `q=my match` behave like a search box should.
fn query_value(query: &str, key: &str) -> Option<String> {
    query.split('&').find_map(|pair| {
        let (k, v) = pair.split_once('=')?;
        (k == key).then(|| percent_decode(v))
    })
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b'%' if i + 2 < bytes.len() => {
                let hi = (bytes[i + 1] as char).to_digit(16);
                let lo = (bytes[i + 2] as char).to_digit(16);
                if let (Some(hi), Some(lo)) = (hi, lo) {
                    out.push((hi * 16 + lo) as u8);
                    i += 3;
                } else {
                    out.push(bytes[i]);
                    i += 1;
                }
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The replay journal, newest first. This is the authoritative view: a match a
/// replay has described is represented by its replay rows, not by the live
/// rows it replaced. Replay rows keep their match-relative clock and are marked
/// so the UI never pretends they happened at Unix second 12.
fn history(ctx: &Ctx, query: &str) -> Result<Value, String> {
    let limit = query_value(query, "limit")
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(100)
        .clamp(1, 300);
    let offset = query_value(query, "offset")
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(0);
    let mode = query_value(query, "mode")
        .filter(|m| !m.is_empty() && m != "all")
        .map(|m| {
            doubloon_core::model::GameMode::parse(&m).ok_or_else(|| format!("unknown mode {m:?}"))
        })
        .transpose()?;
    let kind = query_value(query, "kind")
        .filter(|k| !k.is_empty() && k != "all")
        .map(|k| match k.as_str() {
            "normal" => Ok(ContainerType::Normal),
            "rare" => Ok(ContainerType::Rare),
            "sprite" => Ok(ContainerType::Sprite),
            "unknown" => Ok(ContainerType::Unknown),
            _ => Err(format!("unknown chest kind {k:?}")),
        })
        .transpose()?;
    let source = query_value(query, "source")
        .filter(|s| !s.is_empty() && s != "all")
        .map(|s| match s.as_str() {
            "replay" => Ok(Source::Replay),
            "ocr" | "live" => Ok(Source::Ocr),
            "manual" => Ok(Source::Manual),
            _ => Err(format!("unknown source {s:?}")),
        })
        .transpose()?;
    let needle = query_value(query, "q")
        .map(|q| q.trim().to_lowercase())
        .filter(|q| !q.is_empty());

    let ledger = ctx.ledger.lock().unwrap_or_else(|e| e.into_inner());
    let mut rows: Vec<&doubloon_core::model::ChestEvent> =
        doubloon_core::stats::authoritative(ledger.events());
    // Filters are for the journal below; the summary should describe the whole
    // ledger so the source split does not change when a filter is selected.
    let sources = json!({
        "ocr": rows.iter().filter(|e| matches!(e.source, Source::Ocr)).count(),
        "manual": rows.iter().filter(|e| matches!(e.source, Source::Manual)).count(),
        "replay": rows.iter().filter(|e| matches!(e.source, Source::Replay)).count(),
        "personal_replay": rows
            .iter()
            .filter(|e| matches!(e.source, Source::Replay) && doubloon_core::stats::is_personal(e))
            .count(),
    });
    rows.retain(|e| {
        mode.map(|m| e.mode == m).unwrap_or(true)
            && kind.map(|k| e.container_type == k).unwrap_or(true)
            && source.map(|s| e.source == s).unwrap_or(true)
            && needle
                .as_ref()
                .map(|q| {
                    e.match_id.to_lowercase().contains(q)
                        || e.container_id.to_lowercase().contains(q)
                })
                .unwrap_or(true)
    });
    let total = rows.len();
    rows.sort_by(|a, b| {
        b.opened_at
            .partial_cmp(&a.opened_at)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.match_id.cmp(&b.match_id))
    });
    let events: Vec<Value> = rows
        .into_iter()
        .skip(offset)
        .take(limit)
        .map(|e| {
            json!({
                "match_id": e.match_id,
                "container_id": e.container_id,
                "kind": e.container_type.short(),
                "kind_label": e.container_type.label(),
                "disposition": e.disposition,
                "opened_at": e.opened_at,
                "source": e.source,
                "mode": e.mode.key(),
                "confidence": e.confidence,
                "player_id": e.player_id,
                "team": e.player_id.as_deref().map_or(false, |p| p.starts_with("team:")),
                "replay_clock": (e.opened_at as i64) <= 1_000_000_000,
            })
        })
        .collect();
    Ok(json!({
        "ok": true,
        "total": total,
        "offset": offset,
        "limit": limit,
        "has_more": offset + events.len() < total,
        "sources": sources,
        "events": events,
    }))
}

#[derive(Deserialize)]
struct ReplayRequest {
    #[serde(default)]
    transcript: Value,
    #[serde(default)]
    dry_run: bool,
    #[serde(default)]
    force: bool,
    #[serde(default)]
    live_match_id: Option<String>,
}

/// Import one finished match from a transcript. The CLI has always been able to
/// do this; the dashboard gets the same reconciliation, refusal rules and
/// dry-run preview, without asking the player to leave the page.
fn import_replay(ctx: &Ctx, body: &[u8]) -> Result<Value, String> {
    if body.len() > 2 * 1024 * 1024 {
        return Err("that transcript is larger than 2 MB".to_string());
    }
    let req: ReplayRequest = serde_json::from_slice(body).map_err(|e| e.to_string())?;
    let bytes = match req.transcript {
        Value::String(s) if !s.trim().is_empty() => s.into_bytes(),
        Value::String(_) => {
            return Err("paste a transcript or choose a JSON file first".to_string())
        }
        Value::Null => return Err("paste a transcript or choose a JSON file first".to_string()),
        v => serde_json::to_vec(&v).map_err(|e| e.to_string())?,
    };
    let mut transcript = if req.force {
        Transcript::read_unchecked(&bytes)
    } else {
        Transcript::read(&bytes)
    }
    .map_err(|e| {
        e.to_string().replace(
            "use --force if you have checked that file",
            "tick the force option if you have checked that file",
        )
    })?;
    if let Some(id) = req.live_match_id.map(|id| id.trim().to_string()) {
        if !id.is_empty() {
            transcript.live_match_id = Some(id);
        }
    }
    let live_rows: Vec<doubloon_core::model::ChestEvent> = {
        let ledger = ctx.ledger.lock().unwrap_or_else(|e| e.into_inner());
        ledger.events().to_vec()
    };
    let (records, report) = transcript.records(&live_rows);
    let warning = transcript.wipe_warning(&report);
    if !req.force {
        if let Some(warning) = warning.as_deref() {
            return Err(warning.replace("use --force", "tick the force option"));
        }
    }
    let forced = req.force && (!transcript.complete || warning.is_some());
    let planned = records.len();
    let applied = if req.dry_run {
        0
    } else {
        with_ledger(ctx, |l| l.append_many(records)).map_err(|e| e.to_string())?
    };
    let s = transcript.summary();
    Ok(json!({
        "ok": true,
        "match_id": transcript.match_id,
        "started_at": transcript.started_at,
        "duration": transcript.duration,
        "game_mode": transcript.game_mode.key(),
        "source": transcript.source,
        "dry_run": req.dry_run,
        "forced": forced,
        "planned": planned,
        "applied": applied,
        "summary": {
            "chests": s.chests,
            "personal": s.personal,
            "normal": s.normal,
            "rare": s.rare,
            "sprite": s.sprite,
            "unknown": s.unknown,
            "searched": s.searched,
            "broken": s.broken,
            "team": s.team,
            "team_goal": s.team_goal,
            "unattributed": s.unattributed,
            "per_hour": s.per_hour,
        },
        "report": {
            "live_matches": report.live_matches,
            "live_rows": report.live_rows,
            "matched": report.matched,
            "replay_only": report.replay_only,
            "team_only": report.team_only,
            "unattributed_only": report.unattributed_only,
            "live_only": report.live_only,
            "current_replay": report.current_replay,
            "current_personal_replay": report.current_personal_replay,
            "replace_replay": report.replace_replay,
            "named": report.named,
            "window_overlap": report.window_overlap,
        },
    }))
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
fn grab_client(ctx: &Ctx, region: Option<(i32, i32, i32, i32)>) -> Result<Grabbed, String> {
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
        grabbed.frame.downscaled(factor)
    } else {
        grabbed.frame
    };
    Ok((frame, grabbed.note))
}

fn test_read(ctx: &Ctx) -> Result<Value, String> {
    let cfg = ctx.cfg.read().map(|c| c.clone()).unwrap_or_default();
    let game = capture::find_window(cfg.window.as_deref())
        .ok_or_else(|| "no game window found — start Fortnite, or set a window name".to_string())?;
    let (_, _, cw, ch) = capture::client_rect(game.hwnd)
        .ok_or_else(|| "game window has no client area".to_string())?;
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
    use super::{activation_at, csv_field, export_format, header_safe, percent_decode};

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

    #[test]
    fn token_activation_dates_are_past_only_and_before_the_deadline() {
        assert_eq!(activation_at(None, 1_000, Some(2_000)).unwrap(), 1_000);
        assert_eq!(activation_at(Some(900), 1_000, Some(2_000)).unwrap(), 900);
        assert!(activation_at(Some(1_001), 1_000, Some(2_000)).is_err());
        assert!(activation_at(Some(2_000), 1_000, Some(2_000)).is_err());
        assert!(activation_at(Some(0), 1_000, Some(2_000)).is_err());
    }

    #[test]
    fn history_query_values_decode_like_a_browser() {
        assert_eq!(percent_decode("battle+royale"), "battle royale");
        assert_eq!(percent_decode("my%20match"), "my match");
        assert_eq!(percent_decode("100%25"), "100%");
        assert_eq!(percent_decode("bad%2"), "bad%2");
    }
}

fn scan_screen(ctx: &Ctx) -> Result<Value, String> {
    let cfg = ctx.cfg.read().map(|c| c.clone()).unwrap_or_default();
    let grabbed = grab_client(ctx, None)?;
    let frame = grabbed.frame;
    let source = grabbed.source;
    let note = grabbed.note;

    // Ask the engine for its limit only after COM is up: before init, the
    // dimension query silently falls back to a guess.
    let ocr = Ocr::new(cfg.ocr_language.as_deref())?;
    let started = std::time::Instant::now();
    let lines = crate::ocr::read_screen(&ocr, &frame)?;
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

    // The whole-screen readers share these lines: a chest pop-up (whose box can
    // become the live region), quests, and cosmetic candidates from a locker
    // screen. Everything stays a suggestion until the player acts on it.
    let core_lines: Vec<screen::Line> = lines
        .iter()
        .map(|l| screen::Line {
            text: l.text.clone(),
            x: l.x,
            y: l.y,
            w: l.w as i32,
            h: l.h as i32,
        })
        .collect();
    let reading = screen::analyze(&core_lines);
    // Keep the quest candidates the read found so the Quests tab can offer them
    // without capturing the same screen twice. Still only candidates: nothing is
    // written to the ledger until a Track button is pressed.
    {
        let now = time::now_unix();
        let found = doubloon_core::quests::from_groups(&reading.quests, now);
        if let Ok(mut slot) = ctx.scan_quests.lock() {
            *slot = found;
        }
        if let Ok(mut at) = ctx.scan_quests_at.lock() {
            *at = now;
        }
    }
    let frame_w = frame.w as i32;
    let frame_h = frame.h as i32;
    let chest = reading.chest.as_ref().map(|c| {
        json!({
            "text": c.text,
            "confidence": (c.confidence * 100.0).round() as u32,
            "box": { "x": c.bbox.x, "y": c.bbox.y, "w": c.bbox.w, "h": c.bbox.h },
            "roi": screen::chest_roi(c, frame_w, frame_h),
        })
    });
    let quests: Vec<Value> = reading
        .quests
        .iter()
        .map(|g| {
            json!({
                "title": g.title,
                "quests": g.quests.iter().map(|q| json!({
                    "text": q.text,
                    "progress": q.progress.map(|(have, want)| [have, want]),
                    "xp": q.xp,
                })).collect::<Vec<_>>(),
            })
        })
        .collect();
    let cosmetics: Vec<Value> = reading
        .cosmetics
        .iter()
        .map(|c| {
            json!({
                "name": c.name,
                "kind": c.kind,
                "kind_label": doubloon_core::locker::kind_label(&c.kind),
                "rarity": c.rarity,
                "confidence": c.confidence,
            })
        })
        .collect();

    let preview_factor = ((frame.w as f32) / 1400.0).ceil().max(1.0) as usize;
    let preview = if preview_factor > 1 {
        frame.downscaled(preview_factor)
    } else {
        frame.clone()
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
        "chest": chest,
        "quests": quests,
        "cosmetics": cosmetics,
        "menu": reading.menu.as_ref().map(api::menu_json),
        "ms": ms,
        "source": source,
        "note": note,
        "language": ocr.language,
        "frame": { "w": frame.w, "h": frame.h },
    }))
}

#[derive(Deserialize)]
struct QuestRow {
    title: String,
    #[serde(default)]
    group: String,
    #[serde(default)]
    have: u32,
    want: u32,
    #[serde(default)]
    xp: u64,
    #[serde(default)]
    source: Option<String>,
}

/// Track quests from a scan (a batch) or from the manual form (one row). Ids are
/// derived here, never taken from the browser: the id is what makes a re-scan an
/// update rather than a duplicate.
fn track_quests(ctx: &Ctx, body: &[u8]) -> Result<Value, String> {
    // A batch is 500 rows at most; a body far past that is a mistake or a probe,
    // and it should be refused before it is parsed into memory.
    if body.len() > 256 * 1024 {
        return Err("that quest import is larger than 256 KB".to_string());
    }
    let value: Value = serde_json::from_slice(body).map_err(|e| e.to_string())?;
    let rows: Vec<QuestRow> = match value.get("quests") {
        Some(Value::Array(_)) => {
            serde_json::from_value(value["quests"].clone()).map_err(|e| format!("quests: {e}"))?
        }
        Some(_) => return Err("`quests` must be an array".to_string()),
        None => vec![serde_json::from_value(value).map_err(|e| e.to_string())?],
    };
    if rows.is_empty() {
        return Err("no quests in that request".to_string());
    }
    if rows.len() > 500 {
        return Err("that is more than 500 quests at once".to_string());
    }
    let now = time::now_unix();
    let mut records = Vec::with_capacity(rows.len());
    for row in rows {
        let source = match row.source.as_deref() {
            Some("manual") => "manual",
            _ => "scan",
        };
        let state = doubloon_core::quests::QuestState::new(
            &row.title, &row.group, row.have, row.want, row.xp, now, source,
        )?;
        records.push(Record::Quest { quest: state });
    }
    let added = with_ledger(ctx, |l| l.append_many(records)).map_err(|e| e.to_string())?;
    let mut out = api::quests_json(ctx);
    if let Some(obj) = out.as_object_mut() {
        obj.insert("added".into(), json!(added));
    }
    Ok(out)
}

#[derive(Deserialize)]
struct QuestSetRequest {
    id: String,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    group: Option<String>,
    #[serde(default)]
    have: Option<u32>,
    #[serde(default)]
    want: Option<u32>,
    #[serde(default)]
    xp: Option<u64>,
    #[serde(default)]
    delta: Option<i32>,
}

fn set_quest(ctx: &Ctx, body: &[u8]) -> Result<Value, String> {
    let req: QuestSetRequest = serde_json::from_slice(body).map_err(|e| e.to_string())?;
    let now = time::now_unix();
    with_ledger(ctx, |l| {
        let prev = l
            .quest(&req.id)
            .cloned()
            .ok_or_else(|| format!("no quest {:?}", req.id))?;
        let update = doubloon_core::quests::Update {
            title: req.title,
            group: req.group,
            have: req.have,
            want: req.want,
            xp: req.xp,
            delta: req.delta,
        };
        let next = doubloon_core::quests::apply(&prev, update, now)?;
        l.append(Record::Quest { quest: next })
            .map_err(|e| e.to_string())
    })?;
    Ok(api::quests_json(ctx))
}

#[derive(Deserialize)]
struct AttendanceRequest {
    id: String,
    #[serde(default)]
    attended: bool,
}

#[derive(Deserialize)]
struct TokenActivationRequest {
    activated: bool,
    #[serde(default)]
    at: Option<i64>,
}

/// The client may choose a past date (it may be recording an activation it
/// already did), but never a future one, and never after the published deadline.
fn activation_at(at: Option<i64>, now: i64, deadline: Option<i64>) -> Result<i64, String> {
    let at = at.unwrap_or(now);
    if at <= 0 {
        return Err("activation date must be a real Unix timestamp".to_string());
    }
    if at > now {
        return Err("activation date cannot be in the future".to_string());
    }
    if let Some(deadline) = deadline {
        if at >= deadline {
            return Err("the 2026 Pirate Shop activation deadline has passed".to_string());
        }
    }
    Ok(at)
}

/// Activate or undo the Pirate Shop token. This is deliberately not a generic
/// item flag: the only item this endpoint can touch is the token, and the token
/// must already be in the ledger.
fn set_token_activation(ctx: &Ctx, body: &[u8]) -> Result<Value, String> {
    let req: TokenActivationRequest = serde_json::from_slice(body).map_err(|e| e.to_string())?;
    if req.activated {
        let owned = with_ledger(ctx, |l| l.owns(doubloon_core::catalog::TOKEN_ID));
        if !owned {
            return Err("the ledger does not own the Pirate Shop token".to_string());
        }
        let deadline = ctx
            .schedule
            .milestones
            .iter()
            .find(|m| m.id == "pirate-shop-deadline")
            .map(|m| m.at);
        let at = activation_at(req.at, time::now_unix(), deadline)?;
        with_ledger(ctx, |l| l.append(Record::ActivateToken { at })).map_err(|e| e.to_string())?;
    } else {
        with_ledger(ctx, |l| l.append(Record::UnactivateToken)).map_err(|e| e.to_string())?;
    }
    Ok(api::state(ctx))
}

/// Tick a guaranteed reward off (or back on). Only a dated thing that pays out
/// for attending is a valid id: a deadline is not attendance.
fn set_attendance(ctx: &Ctx, body: &[u8]) -> Result<Value, String> {
    let req: AttendanceRequest = serde_json::from_slice(body).map_err(|e| e.to_string())?;
    let valid = ctx
        .schedule
        .milestones
        .iter()
        .any(|m| m.id == req.id && m.attendance());
    if !valid {
        return Err(format!("not a guaranteed reward id: {:?}", req.id));
    }
    let record = if req.attended {
        Record::Attend {
            id: req.id.clone(),
            at: time::now_unix(),
        }
    } else {
        Record::Unattend { id: req.id.clone() }
    };
    with_ledger(ctx, |l| l.append(record)).map_err(|e| e.to_string())?;
    Ok(api::state(ctx))
}

fn remove_quest(ctx: &Ctx, body: &[u8]) -> Result<Value, String> {
    let req: CosmeticId = serde_json::from_slice(body).map_err(|e| e.to_string())?;
    with_ledger(ctx, |l| l.append(Record::Unquest { id: req.id.clone() }))
        .map_err(|e| e.to_string())?;
    Ok(api::quests_json(ctx))
}

const MAX_IMPORT_BYTES: usize = 8 * 1024 * 1024;

/// Import a pasted list or a file body. Every row means "owned"; a file that
/// carries `owned:false` rows (a full catalogue export) has those rows skipped
/// by the parser.
fn import_locker(ctx: &Ctx, body: &[u8]) -> Result<Value, String> {
    if body.len() > MAX_IMPORT_BYTES {
        return Err("that list is larger than 8 MB — split it into two imports".to_string());
    }
    let text = std::str::from_utf8(body).map_err(|_| "the file is not UTF-8 text".to_string())?;
    let parsed = doubloon_core::locker::parse(text)?;
    let records: Vec<Record> = parsed
        .items
        .into_iter()
        .map(|item| Record::Cosmetic { item })
        .collect();
    let added = with_ledger(ctx, |l| l.append_many(records)).map_err(|e| e.to_string())?;
    let mut value = api::locker(ctx);
    if let Some(obj) = value.as_object_mut() {
        obj.insert("added".into(), json!(added));
        obj.insert("skipped".into(), json!(parsed.skipped));
        obj.insert("duplicates".into(), json!(parsed.duplicates));
        obj.insert("truncated".into(), json!(parsed.truncated));
    }
    Ok(value)
}

#[derive(Deserialize)]
struct CosmeticId {
    id: String,
}

fn remove_cosmetic(ctx: &Ctx, body: &[u8]) -> Result<Value, String> {
    let req: CosmeticId = serde_json::from_slice(body).map_err(|e| e.to_string())?;
    with_ledger(ctx, |l| l.append(Record::Uncosmetic { id: req.id.clone() }))
        .map_err(|e| e.to_string())?;
    Ok(api::locker(ctx))
}

/// `GET /api/locker/export?format=csv|json`. CSV columns are the same names the
/// importer understands, so an export can be edited and re-imported.
fn export_locker(ctx: &Ctx, query: &str) -> Result<(String, &'static str, Vec<u8>), String> {
    let format = query
        .split('&')
        .find_map(|p| p.strip_prefix("format="))
        .unwrap_or("csv");
    let day = &time::format_utc(time::now_unix())[..10];
    let ledger = ctx.ledger.lock().unwrap_or_else(|e| e.into_inner());
    let mut items: Vec<&doubloon_core::locker::Cosmetic> = ledger.cosmetics().values().collect();
    items.sort_by_cached_key(|i| (i.name.to_lowercase(), i.id.clone()));
    match format {
        "json" => {
            let body = serde_json::to_vec_pretty(&items).map_err(|e| e.to_string())?;
            Ok((
                format!("doubloon-locker-{day}.json"),
                "application/json",
                body,
            ))
        }
        "csv" => {
            let mut out = String::from("name,type,rarity,source\n");
            for item in items {
                out.push_str(&format!(
                    "{},{},{},{}\n",
                    csv_field(&item.name),
                    csv_field(&item.kind),
                    csv_field(&item.rarity),
                    csv_field(&item.source),
                ));
            }
            Ok((
                format!("doubloon-locker-{day}.csv"),
                "text/csv; charset=utf-8",
                out.into_bytes(),
            ))
        }
        other => Err(format!("unknown locker format {other:?} — use csv or json")),
    }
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
                "at_iso,at_unix,match_id,container_id,type,disposition,source,confidence,player_id\n",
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
                    "{},{},{},{},{},{},{},{:.2},{}\n",
                    iso,
                    if at > 1_000_000_000 {
                        at.to_string()
                    } else {
                        String::new()
                    },
                    csv_field(&e.match_id),
                    csv_field(&e.container_id),
                    e.container_type.short(),
                    disposition,
                    source,
                    e.confidence,
                    csv_field(e.player_id.as_deref().unwrap_or("")),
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
        other => Err(format!(
            "unknown export format {other:?} — use jsonl or csv"
        )),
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
pub(crate) fn encode_bmp(frame: &Frame) -> Vec<u8> {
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
