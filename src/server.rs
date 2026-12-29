//! HTTP server of the page: security checks, routes, stop on inactivity.
//!
//! Requests are handled one at a time. See `docs/ARCHITECTURE.md`, sections API and Security.

use crate::agents;
use crate::config::{Config, Paths};
use crate::login;
use crate::prs;
use crate::{
    activity, admiral, collect, db, epic_stats, harness, memory, residents, reviews, routines,
    schedules, signals, uploads, wakes, week, AppError, Result,
};
use rusqlite::Connection;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::time::{Duration, Instant};
use tiny_http::{Header, Method, Request, Response};

const INDEX_HTML: &str = include_str!("../web/index.html");
const APP_JS: &str = include_str!("../web/app.js");
const ALPINE_JS: &str = include_str!("../web/vendor/alpine-3.17.5.min.js");
const TOKEN_META: &str = r#"<meta name="board-token" content="">"#;
const MAX_BODY: usize = 64 * 1024;
const PAGE_CSP: &str = "default-src 'none'; script-src 'self' 'unsafe-eval'; style-src 'unsafe-inline'; \
    img-src 'self' data:; connect-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'";
const OTHER_CSP: &str = "default-src 'none'; frame-ancestors 'none'";

struct State {
    paths: Paths,
    cfg: Config,
    conn: Connection,
    token: String,
    hosts: [String; 2],
    /// Changes at each start: a version of `/api/board` does not repeat from one server to the next.
    nonce: String,
    writes: u64,
    sessions: routines::SessionCache,
}

/// Socket passed by systemd (`LISTEN_FDS`), made close-on-exec so that the agents do not inherit it.
fn inherited_listener() -> Result<Option<TcpListener>> {
    let pid_ok = std::env::var("LISTEN_PID")
        .ok()
        .and_then(|p| p.parse::<u32>().ok())
        == Some(std::process::id());
    let fds = std::env::var("LISTEN_FDS")
        .ok()
        .and_then(|n| n.parse::<u32>().ok())
        .unwrap_or(0);
    std::env::remove_var("LISTEN_PID");
    std::env::remove_var("LISTEN_FDS");
    std::env::remove_var("LISTEN_FDNAMES");
    if !pid_ok || fds < 1 {
        return Ok(None);
    }
    use std::os::fd::FromRawFd;
    // SAFETY: systemd guarantees that descriptor 3 is an open socket that belongs to us
    // when LISTEN_PID equals our pid and LISTEN_FDS ≥ 1; nobody else owns it.
    let raw = unsafe { TcpListener::from_raw_fd(3) };
    // try_clone duplicates with FD_CLOEXEC; the inherited descriptor 3 is closed on exit.
    let listener = raw.try_clone()?;
    drop(raw);
    Ok(Some(listener))
}

/// Serves until `idle` without a request (zero: never).
pub fn serve(paths: &Paths, cfg: Config, port: Option<u16>, idle: Duration) -> Result<()> {
    let listener = match inherited_listener()? {
        Some(l) => l,
        None => {
            let port = port.unwrap_or(cfg.port);
            TcpListener::bind(("127.0.0.1", port))
                .map_err(|e| AppError::usage(format!("listen on 127.0.0.1:{port}: {e}")))?
        }
    };
    let addr = listener.local_addr()?;
    if !addr.ip().is_loopback() {
        return Err(AppError::usage(format!(
            "address refused: {addr} (127.0.0.1 only)"
        )));
    }
    let port = addr.port();
    println!("http://127.0.0.1:{port}/");
    std::io::stdout().flush()?;
    let server = tiny_http::Server::from_listener(listener, None)
        .map_err(|e| AppError::usage(format!("server: {e}")))?;
    let mut state = State {
        conn: db::open(&paths.db())?,
        paths: paths.clone(),
        cfg,
        token: agents::random_hex(32)?,
        hosts: [format!("127.0.0.1:{port}"), format!("localhost:{port}")],
        nonce: agents::random_hex(4)?,
        writes: 0,
        sessions: routines::SessionCache::default(),
    };
    let tick = if idle.is_zero() {
        Duration::from_secs(5)
    } else {
        idle.min(Duration::from_secs(5))
    };
    let mut last = Instant::now();
    loop {
        match server.recv_timeout(tick) {
            Ok(Some(req)) => {
                last = Instant::now();
                handle(&mut state, req);
            }
            Ok(None) => {}
            Err(e) => eprintln!("unreadable request: {e}"),
        }
        if !idle.is_zero() && last.elapsed() >= idle {
            eprintln!("stop: {} s without a request", idle.as_secs());
            return Ok(());
        }
    }
}

fn header<'a>(req: &'a Request, name: &'static str) -> Option<&'a str> {
    req.headers()
        .iter()
        .find(|h| h.field.equiv(name))
        .map(|h| h.value.as_str())
}

fn h(name: &str, value: &str) -> Header {
    // Names and values come from the code or from a hexadecimal ETag: always valid.
    Header::from_bytes(name.as_bytes(), value.as_bytes()).expect("valid header")
}

fn respond(req: Request, code: u16, body: Vec<u8>, ctype: &str, extra: &[(&str, &str)]) {
    let csp = if ctype.starts_with("text/html") {
        PAGE_CSP
    } else {
        OTHER_CSP
    };
    let mut resp = Response::from_data(body)
        .with_status_code(code)
        .with_header(h("Content-Type", ctype))
        .with_header(h("Cache-Control", "no-store"))
        .with_header(h("X-Content-Type-Options", "nosniff"))
        .with_header(h("Referrer-Policy", "no-referrer"))
        .with_header(h("Content-Security-Policy", csp));
    for (k, v) in extra {
        resp = resp.with_header(h(k, v));
    }
    if let Err(e) = req.respond(resp) {
        eprintln!("response not sent: {e}");
    }
}

fn respond_json(req: Request, code: u16, v: &Value) {
    respond(
        req,
        code,
        v.to_string().into_bytes(),
        "application/json; charset=utf-8",
        &[],
    );
}

fn error(req: Request, code: u16, msg: &str) {
    respond_json(req, code, &json!({ "error": msg }));
}

/// Constant-time comparison.
fn same(a: &str, b: &str) -> bool {
    a.len() == b.len()
        && a.bytes()
            .zip(b.bytes())
            .fold(0u8, |acc, (x, y)| acc | (x ^ y))
            == 0
}

fn handle(st: &mut State, mut req: Request) {
    let host = header(&req, "Host").unwrap_or("").to_string();
    if !st.hosts.contains(&host) {
        return error(req, 403, "Host refused");
    }
    let path = req.url().split('?').next().unwrap_or("").to_string();
    let method = req.method().clone();
    if method == Method::Get || method == Method::Head {
        return match path.as_str() {
            "/" | "/index.html" => {
                let html = INDEX_HTML.replace(
                    TOKEN_META,
                    &format!(r#"<meta name="board-token" content="{}">"#, st.token),
                );
                respond(req, 200, html.into_bytes(), "text/html; charset=utf-8", &[])
            }
            "/app.js" => respond(
                req,
                200,
                APP_JS.as_bytes().to_vec(),
                "text/javascript; charset=utf-8",
                &[],
            ),
            "/vendor/alpine.js" => respond(
                req,
                200,
                ALPINE_JS.as_bytes().to_vec(),
                "text/javascript; charset=utf-8",
                &[],
            ),
            p if p.starts_with("/uploads/") => match uploads::read(&st.paths, &p[9..]) {
                Some((bytes, mime)) => respond(
                    req,
                    200,
                    bytes,
                    mime,
                    &[("Cross-Origin-Resource-Policy", "same-origin")],
                ),
                None => error(req, 404, "not found"),
            },
            p if (p == "/api/board"
                || p == "/api/info"
                || p == "/api/wakes"
                || p == "/api/schedules"
                || p.starts_with(HEALTH_PATH))
                && !token_ok(st, &req) =>
            {
                error(req, 403, "token missing or wrong")
            }
            "/api/board" => board(st, req),
            "/api/wakes" => wakes_read(st, req),
            "/api/schedules" => schedules_read(st, req),
            "/api/info" => {
                let v = info(&st.paths, &mut st.sessions);
                respond_json(req, 200, &v)
            }
            p if p.starts_with(HEALTH_PATH) => health_detail(st, req, &p[HEALTH_PATH.len()..]),
            _ => error(req, 404, "not found"),
        };
    }
    if method != Method::Post {
        return error(req, 405, "method refused");
    }
    if header(&req, "Origin") != Some(format!("http://{host}").as_str()) {
        return error(req, 403, "Origin refused");
    }
    if !token_ok(st, &req) {
        return error(req, 403, "token missing or wrong");
    }
    let ctype = header(&req, "Content-Type").unwrap_or("").to_string();
    if path == "/api/uploads" {
        return upload(st, req, &ctype);
    }
    if !ctype
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .eq_ignore_ascii_case("application/json")
    {
        return error(req, 415, "Content-Type application/json required");
    }
    let Some((target, id, action)) = parse_action(&path) else {
        return error(req, 404, "not found");
    };
    if req.body_length().unwrap_or(0) > MAX_BODY {
        return error(req, 413, "body too long");
    }
    let mut raw = Vec::new();
    if req
        .as_reader()
        .take(MAX_BODY as u64 + 1)
        .read_to_end(&mut raw)
        .is_err()
        || raw.len() > MAX_BODY
    {
        return error(req, 413, "body unreadable or too long");
    }
    let body: BTreeMap<String, Value> = match serde_json::from_slice(&raw) {
        Ok(Value::Object(m)) => m.into_iter().collect(),
        _ => return error(req, 400, "invalid JSON"),
    };
    if let Err(e) = check_body(target, &id, &action, &body) {
        return error(req, 400, &e.message);
    }
    if (target, action.as_str()) == ("tasks", "create") {
        return create_task(st, req, &body);
    }
    if target == "schedules" {
        return match schedule_act(st, &id, &action, &body) {
            Ok(mut v) => {
                st.writes += 1;
                v["ok"] = json!(true);
                respond_json(req, 200, &v)
            }
            Err(e) => error(
                req,
                if e.code == crate::EXIT_NOT_FOUND {
                    404
                } else {
                    400
                },
                &e.message,
            ),
        };
    }
    let done = match (target, id.parse::<i64>()) {
        ("residents", _) => launch_resident(st, &id),
        ("epics", _) if action == "create" => create_epic(st, &body),
        ("admiral", _) => admiral::tour(&st.paths, &st.cfg, &mut st.conn)
            .map(|t| json!({ "summary": t.summary, "lines": t.lines, "failed": t.failed })),
        ("epics", Ok(n)) if action == "skipper-mode" => db::set_skipper_mode(
            &mut st.conn,
            &n.to_string(),
            &text_of(&body, "skipper_mode"),
            "board",
        )
        .map(|(id, changed)| json!({ "id": id, "changed": changed })),
        ("epics", Ok(n)) if action == "close" => db::close_epic(
            &mut st.conn,
            &n.to_string(),
            &text_of(&body, "reason"),
            "board",
        )
        .map(|(id, again)| json!({ "id": id, "again": again })),
        ("epics", Ok(n)) if action == "keep" => {
            db::keep_epic(&mut st.conn, &n.to_string(), None, "board").map(|id| json!({ "id": id }))
        }
        ("epics", Ok(n)) => agents::launch_skipper(
            &st.paths,
            &st.cfg,
            &mut st.conn,
            n,
            "manual launch from the board",
            None,
            "board",
        )
        .and_then(|out| Ok(serde_json::to_value(out)?)),
        ("outages", Ok(n)) => outage_act(st, n, &body),
        ("questions", Ok(n)) => question_act(st, n, &action, &body),
        ("todos", Ok(n)) => todo_act(st, n, &action, &body),
        ("signals", _) => signal_act(st, &id, &action, &body),
        ("annotations", _) => signals::annotate(
            &mut st.conn,
            &text_of(&body, "key"),
            &text_of(&body, "body"),
            "board",
        )
        .map(|changed| json!({ "changed": changed })),
        ("memory", _) => memory_act(st, &action, &body),
        ("events", Ok(n)) => db::edit_note(&mut st.conn, n, &text_of(&body, "body"), "board")
            .map(|task| json!({ "task_id": task })),
        ("tasks", Ok(n)) => act(st, n, &action, &body),
        ("prs", _) => prs::mark_ready(
            &st.conn,
            crate::repos::get(),
            &st.cfg.pr_ready,
            &text_of(&body, "pr"),
        )
        .map(|()| json!({})),
        ("wakes", Ok(n)) if action == "skip-interval" => {
            wakes::skip_interval(&mut st.conn, n).map(|agent| json!({ "agent": agent }))
        }
        ("wakes", Ok(n)) if action == "skip-checks" => {
            wakes::skip_checks(&mut st.conn, n).map(|agent| json!({ "agent": agent }))
        }
        ("wakes", Ok(n)) => {
            wakes::cancel(&mut st.conn, n, "board").map(|task| json!({ "task_id": task }))
        }
        _ => return error(req, 404, "not found"),
    };
    match done {
        Ok(mut v) => {
            st.writes += 1;
            v["ok"] = json!(true);
            respond_json(req, 200, &v)
        }
        Err(e) => error(
            req,
            match e.code {
                crate::EXIT_NOT_FOUND => 404,
                crate::EXIT_LOCKED => 409,
                _ => 400,
            },
            &e.message,
        ),
    }
}

/// Image pasted or dropped in a text of the page: raw body, exact image `Content-Type` (a
/// type outside the simple CORS list, so a preflight that the server never satisfies), 10 MB
/// at most. Response: `{ "path", "markdown" }`.
fn upload(st: &State, mut req: Request, ctype: &str) {
    if uploads::ext_of(ctype).is_none() {
        return error(req, 415, "type refused: png, jpeg, webp or gif");
    }
    if req.body_length().unwrap_or(0) > uploads::MAX_BYTES {
        return error(req, 413, "image too large: 10 MB at most");
    }
    let mut raw = Vec::new();
    if req
        .as_reader()
        .take(uploads::MAX_BYTES as u64 + 1)
        .read_to_end(&mut raw)
        .is_err()
        || raw.len() > uploads::MAX_BYTES
    {
        return error(req, 413, "image unreadable or too large: 10 MB at most");
    }
    match uploads::save(&st.paths, ctype, &raw) {
        Ok(path) => {
            let markdown = format!("![image]({path})");
            respond_json(
                req,
                200,
                &json!({ "ok": true, "path": path, "markdown": markdown }),
            )
        }
        Err(e) => error(req, 400, &e.message),
    }
}

/// The tick state now: period, last tick, late or not, active hours or not.
fn tick_now(st: &State) -> wakes::TickInfo {
    let now = chrono::Utc::now();
    let local = now.with_timezone(&chrono::Local).naive_local();
    wakes::tick_info(&st.paths, &st.cfg, now, local)
}

/// `GET /api/wakes`, the events of the "Activity & events" tab: the tick, the pending wakes with their hold and reason, the
/// past bulks. Writes nothing; no text of a task.
fn wakes_read(st: &State, req: Request) {
    let built = (|| -> Result<Value> {
        let now = chrono::Utc::now();
        let local = now.with_timezone(&chrono::Local).naive_local();
        Ok(json!({
            "tick": wakes::tick_info(&st.paths, &st.cfg, now, local),
            "pending": wakes::holds(&st.conn, &st.cfg, now, local)?,
            "planned": schedules::planned(&st.conn, now)?,
            "bulks": wakes::bulks(&st.conn)?,
        }))
    })();
    match built {
        Ok(v) => respond_json(req, 200, &v),
        Err(e) => error(req, 500, &e.message),
    }
}

/// `GET /api/schedules`, the "Schedules" tab: every schedule with its next run, and the names
/// that the form offers (residents, open epics, sources, jobs, models). Never a command of a job
/// nor an argument of a model.
fn schedules_read(st: &State, req: Request) {
    let built = (|| -> Result<Value> {
        let now = chrono::Utc::now();
        let epics: Vec<Value> = db::list(&st.conn, &[], false, Some(db::SKIPPER), db::Scope::All)?
            .into_iter()
            .filter(|t| t.is_epic())
            .map(|t| json!({ "id": t.id, "title": t.title, "emoji": t.emoji }))
            .collect();
        let residents: Vec<String> = residents::get()
            .residents
            .iter()
            .map(|r| r.id.clone())
            .collect();
        // A harness file that does not load offers no model: the tab still shows the schedules.
        let models: Vec<String> = harness::load(&st.paths)
            .map(|h| h.models.into_keys().collect())
            .unwrap_or_default();
        Ok(json!({
            "models": models,
            "schedules": schedules::list(&st.conn, None, true, now, &chrono::Local)?,
            "targets": {
                "resident": residents,
                "skipper": epics,
                "collector": collect::declared(&st.paths)?,
                "job": st.cfg.jobs.keys().collect::<Vec<_>>(),
            },
        }))
    })();
    match built {
        Ok(v) => respond_json(req, 200, &v),
        Err(e) => error(req, 500, &e.message),
    }
}

/// `POST /api/schedules` (create) and `/api/schedules/<id>/<edit|enable|disable|run|delete>`,
/// signed `board`. The body names a job, never a command: `check_body` refuses any other key.
fn schedule_act(
    st: &mut State,
    id: &str,
    action: &str,
    body: &BTreeMap<String, Value>,
) -> Result<Value> {
    let now = chrono::Utc::now();
    if action == "create" {
        let opt = |k: &str| Some(text_of(body, k)).filter(|v| !v.trim().is_empty());
        let new = schedules::New {
            kind: text_of(body, "target_kind"),
            target: text_of(body, "target"),
            cron: opt("cron"),
            at: opt("at"),
            reason: text_of(body, "reason"),
            enabled: true,
            model: opt("model"),
        };
        let id = schedules::add(
            &st.paths,
            &st.cfg,
            &mut st.conn,
            &new,
            "board",
            now,
            &chrono::Local,
        )?;
        return Ok(json!({ "id": id }));
    }
    let n: i64 = id
        .parse()
        .map_err(|_| AppError::not_found(format!("schedule not found: {id}")))?;
    match action {
        "enable" | "disable" => {
            let on = action == "enable";
            let changed = schedules::set_enabled(&mut st.conn, n, on, "board", now)?;
            Ok(json!({ "id": n, "changed": changed }))
        }
        "edit" => {
            // An absent key keeps its value; an empty rule is refused, an empty model gives back
            // the one of the agent.
            let opt = |k: &str| body.contains_key(k).then(|| text_of(body, k));
            let new = schedules::Edit {
                cron: opt("cron"),
                at: opt("at"),
                reason: opt("reason"),
                model: opt("model"),
            };
            schedules::edit(
                &st.paths,
                &st.cfg.wake,
                &mut st.conn,
                n,
                &new,
                "board",
                now,
                &chrono::Local,
            )?;
            Ok(json!({ "id": n }))
        }
        "delete" => {
            schedules::remove(&mut st.conn, n, "board")?;
            Ok(json!({ "id": n }))
        }
        _ => {
            let f = schedules::run_now(&st.paths, &st.cfg, &mut st.conn, n, "board", now)?;
            Ok(json!({ "id": n, "result": f.result, "detail": f.detail }))
        }
    }
}

/// Read route of one health score with its detail: `GET /api/health/<id>`.
const HEALTH_PATH: &str = "/api/health/";

/// Score of this id and its detail (the `health` event of a task carries one line). 404 for an
/// unknown or invalid id.
fn health_detail(st: &State, req: Request, id: &str) {
    let id = match id.parse::<i64>() {
        Ok(n) if n > 0 => n,
        _ => return error(req, 404, "not found"),
    };
    match db::health_by_id(&st.conn, id) {
        Ok(Some(h)) => respond_json(
            req,
            200,
            &json!({ "id": h.id, "pr_url": h.pr_url, "sha": h.sha, "score": h.score,
                     "reason": h.reason, "detail": h.detail, "author": h.author, "at": h.at }),
        ),
        Ok(None) => error(req, 404, "not found"),
        Err(e) => error(req, 500, &e.message),
    }
}

fn token_ok(st: &State, req: &Request) -> bool {
    header(req, "X-Board-Token").is_some_and(|t| same(t, &st.token))
}

/// `/api/admiral`, `/api/epics`, `/api/epics/<id>/<launch|skipper-mode|close|keep>`, `/api/tasks`, `/api/tasks/<id>/<action>`, `/api/outages/<id>/resolve`,
/// `/api/questions/<id>/<answer|withdraw>`, `/api/todos/<id>/<done|drop>`, `/api/events/<id>/edit`,
/// `/api/signals/<id|family>/<mute|unmute|task|epic>`, `/api/signals/annotate`, `/api/memory`,
/// `/api/wakes/<id>/<cancel|skip-interval|skip-checks>`,
/// `/api/memory/remove`, `/api/prs/ready` or `/api/residents/<resident id>/launch` → (target, id, action).
fn parse_action(path: &str) -> Option<(&'static str, String, String)> {
    if path == "/api/epics" {
        return Some(("epics", String::new(), "create".into()));
    }
    if path == "/api/tasks" {
        return Some(("tasks", String::new(), "create".into()));
    }
    if path == "/api/admiral" {
        return Some(("admiral", String::new(), "tour".into()));
    }
    if path == "/api/schedules" {
        return Some(("schedules", String::new(), "create".into()));
    }
    match path {
        "/api/prs/ready" => return Some(("prs", String::new(), "ready".into())),
        "/api/signals/annotate" => return Some(("annotations", String::new(), "annotate".into())),
        "/api/memory" => return Some(("memory", String::new(), "set".into())),
        "/api/memory/remove" => return Some(("memory", String::new(), "remove".into())),
        _ => {}
    }
    let rest = path.strip_prefix("/api/")?;
    let (target, rest) = rest.split_once('/')?;
    let (id, action) = rest.split_once('/')?;
    let (target, actions, id_ok): (&'static str, &[&str], bool) = match target {
        "tasks" => (
            "tasks",
            &["state", "note", "launch", "unblock", "review", "resume"],
            id.parse::<i64>().is_ok(),
        ),
        "outages" => ("outages", &["resolve"], id.parse::<i64>().is_ok()),
        "residents" => ("residents", &["launch"], db::check_agent(id).is_ok()),
        "epics" => (
            "epics",
            &["launch", "skipper-mode", "close", "keep"],
            id.parse::<i64>().is_ok(),
        ),
        "questions" => (
            "questions",
            &["answer", "withdraw"],
            id.parse::<i64>().is_ok(),
        ),
        "todos" => ("todos", &["done", "drop"], id.parse::<i64>().is_ok()),
        "wakes" => (
            "wakes",
            &["cancel", "skip-interval", "skip-checks"],
            id.parse::<i64>().is_ok(),
        ),
        "schedules" => (
            "schedules",
            &["edit", "enable", "disable", "run", "delete"],
            id.parse::<i64>().is_ok(),
        ),
        "events" => ("events", &["edit"], id.parse::<i64>().is_ok()),
        "signals" => (
            "signals",
            &["mute", "unmute", "task", "epic"],
            id == "family" || id.parse::<i64>().is_ok(),
        ),
        _ => return None,
    };
    (id_ok && actions.contains(&action)).then(|| (target, id.to_string(), action.to_string()))
}

/// Keys of the JSON body of an action. Each one is text, except `option` (a number).
fn body_keys(target: &str, id: &str, action: &str) -> &'static [&'static str] {
    match (target, action) {
        ("tasks", "state") => &["state", "note", "closed_reason"],
        ("tasks", "note") | ("events", "edit") => &["body"],
        ("tasks", "launch") => &["mode"],
        ("outages", "resolve") => &["note"],
        ("questions", "answer") => &["option", "text"],
        ("prs", "ready") => &["pr"],
        ("todos", "done") => &["result"],
        ("todos", "drop") => &["note"],
        ("signals", _) if id == "family" => &["family"],
        ("epics", "create") => &["title", "emoji", "source", "notes"],
        ("epics", "skipper-mode") => &["skipper_mode"],
        ("epics", "close") => &["reason"],
        ("tasks", "create") => &["title", "pr_url", "source", "repo", "notes"],
        ("annotations", _) => &["key", "body"],
        ("memory", "set") => &["agent", "key", "body", "expires"],
        ("memory", "remove") => &["agent", "key"],
        ("schedules", "edit") => &["cron", "at", "reason", "model"],
        ("schedules", "create") => &["target_kind", "target", "cron", "at", "reason", "model"],
        _ => &[],
    }
}

/// Refuses an unknown key, or a value of the wrong type, with the keys of the action.
fn check_body(target: &str, id: &str, action: &str, body: &BTreeMap<String, Value>) -> Result<()> {
    let keys = body_keys(target, id, action);
    for (k, v) in body {
        let typed = match k.as_str() {
            "option" => v.is_null() || v.is_i64(),
            _ => v.is_string(),
        };
        if !keys.contains(&k.as_str()) || !typed {
            let listed = if keys.is_empty() {
                "none".to_string()
            } else {
                keys.join(", ")
            };
            return Err(AppError::usage(format!(
                "body of {target}/{action}: key '{k}' unknown or of the wrong type (option: a number, \
                 the others: text); keys of this action: {listed}"
            )));
        }
    }
    Ok(())
}

fn outage_act(st: &mut State, id: i64, body: &BTreeMap<String, Value>) -> Result<Value> {
    db::resolve_outage(
        &mut st.conn,
        &id.to_string(),
        "board",
        &text_of(body, "note"),
    )?;
    Ok(json!({}))
}

/// Mute, unmute, or create the task or the epic of a signal (`<id>`) or of a family (`family`,
/// key in the body: it can contain `/` and spaces). The task is `ready`: the click is the
/// go-ahead, and its pawn starts at once; a follow-up when the linked task is closed, 409 when it
/// is open. The epic is a manual epic of the operator, with its first skipper pass; 409 when an
/// open task or epic carries the signal.
fn signal_act(
    st: &mut State,
    id: &str,
    action: &str,
    body: &BTreeMap<String, Value>,
) -> Result<Value> {
    let target = match id.parse::<i64>() {
        Ok(n) => signals::Target::Signal(n),
        Err(_) => signals::family(&st.conn, &text_of(body, "family"))?,
    };
    match action {
        "task" => {
            let task = signals::create_task(&mut st.conn, &st.cfg.signals, &target, "board")?;
            // The click is the go-ahead: the pawn starts in the same request.
            let pawn = agents::launch_on_go_ahead(&st.paths, &st.cfg, &mut st.conn, task, "board")?;
            Ok(json!({ "task_id": task, "pawn": pawn }))
        }
        "epic" => {
            let id = signals::create_epic(&mut st.conn, &st.cfg.signals, &target, "board")?;
            Ok(first_skipper_pass(st, id))
        }
        _ => {
            signals::set_muted(&mut st.conn, &target, action == "mute", "board")?;
            Ok(json!({}))
        }
    }
}

/// Writes (`set`) or removes (`remove`) a memory entry as the operator. An empty `expires` gives
/// no expiry.
fn memory_act(st: &mut State, action: &str, body: &BTreeMap<String, Value>) -> Result<Value> {
    let now = chrono::Utc::now();
    let (agent, key) = (text_of(body, "agent"), text_of(body, "key"));
    if action == "remove" {
        memory::rm(&mut st.conn, &agent, &key, "board", now)?;
        return Ok(json!({}));
    }
    let expires = text_of(body, "expires");
    let expires_at = Some(expires.as_str())
        .filter(|e| !e.is_empty())
        .map(|e| memory::parse_expires(e, now))
        .transpose()?;
    let text = text_of(body, "body");
    let w = memory::Write {
        agent: &agent,
        key: &key,
        body: &text,
        expires_at: expires_at.as_deref(),
    };
    let changed = memory::set(&mut st.conn, &w, "board", now)?;
    Ok(json!({ "changed": changed }))
}

fn question_act(
    st: &mut State,
    id: i64,
    action: &str,
    body: &BTreeMap<String, Value>,
) -> Result<Value> {
    if action == "withdraw" {
        db::withdraw_question(&mut st.conn, id, "board")?;
        return Ok(json!({}));
    }
    let option = match body.get("option") {
        None | Some(Value::Null) => None,
        Some(v) => Some(
            v.as_i64()
                .ok_or_else(|| AppError::usage("option: a number"))?,
        ),
    };
    let text = text_of(body, "text");
    let text = Some(text.as_str()).filter(|t| !t.is_empty());
    db::answer_question(&mut st.conn, id, option, text, "board")?;
    Ok(json!({}))
}

/// Marks a to-do done (`result`) or drops it (`note`), as the operator.
fn todo_act(
    st: &mut State,
    id: i64,
    action: &str,
    body: &BTreeMap<String, Value>,
) -> Result<Value> {
    let todo = if action == "done" {
        let result = text_of(body, "result");
        db::todo_done(&mut st.conn, id, Some(&result), "board")?
    } else {
        let note = text_of(body, "note");
        db::todo_drop(&mut st.conn, id, Some(&note), "board")?
    };
    Ok(json!({ "state": todo.state }))
}

/// Creates an epic from the page form, in preparation and manual, then launches right away the
/// first pass of its skipper (preliminary study): the one pass that the engine launches for a
/// manual epic. A launch failure leaves the epic created.
fn create_epic(st: &mut State, body: &BTreeMap<String, Value>) -> Result<Value> {
    let id = match db::add_epic(
        &mut st.conn,
        &text_of(body, "title"),
        &text_of(body, "emoji"),
        &text_of(body, "source"),
        &text_of(body, "notes"),
        "board",
    ) {
        Ok(id) => id,
        Err(db::AddError::Duplicate(t)) => {
            return Err(AppError::duplicate(format!(
                "an epic already has this source: task {} ({})",
                t.id, t.title
            )))
        }
        Err(db::AddError::Other(e)) => return Err(e),
    };
    Ok(first_skipper_pass(st, id))
}

/// The first pass of the skipper of a new manual epic (preliminary study): `{ "id", "skipper" }`,
/// or `{ "id", "skipper_error" }` when the launch fails (the epic stays created).
fn first_skipper_pass(st: &mut State, id: i64) -> Value {
    let launched = agents::launch_skipper(
        &st.paths,
        &st.cfg,
        &mut st.conn,
        id,
        "epic created: preliminary study",
        None,
        "board",
    );
    match launched {
        Ok(out) => json!({ "id": id, "skipper": out }),
        Err(e) => json!({ "id": id, "skipper_error": e.message }),
    }
}

/// `POST /api/tasks`: the operator creates a task from the "New task" form. No agent is launched
/// and GitHub is not read. A duplicate answers 409 with the id of the existing task.
fn create_task(st: &mut State, req: Request, body: &BTreeMap<String, Value>) {
    let (title, pr_url, source, repo, notes) = (
        text_of(body, "title"),
        text_of(body, "pr_url"),
        text_of(body, "source"),
        text_of(body, "repo"),
        text_of(body, "notes"),
    );
    let task = db::OperatorTask {
        title: &title,
        pr_url: &pr_url,
        source: &source,
        repo: &repo,
        notes: &notes,
    };
    match db::add_operator_task(&mut st.conn, &task, "board") {
        Ok(id) => {
            st.writes += 1;
            respond_json(req, 200, &json!({ "ok": true, "id": id }))
        }
        Err(db::AddError::Duplicate(t)) => {
            let what = if pr_url.trim().is_empty() {
                "source"
            } else {
                "PR"
            };
            let error = format!("task {} already carries this {what} ({})", t.id, t.title);
            respond_json(req, 409, &json!({ "error": error, "id": t.id }))
        }
        Err(db::AddError::Other(e)) => error(
            req,
            if e.code == crate::EXIT_NOT_FOUND {
                404
            } else {
                400
            },
            &e.message,
        ),
    }
}

/// The version of `/api/board`: what the page shows changes only when one of these parts does. The
/// days (UTC for the signals, local for the operator), the state of the crew and the agents expected
/// on the PRs change without a write. Never the time of the last tick: it would load the board again
/// every 2 minutes.
fn version(
    nonce: &str,
    data_version: i64,
    writes: u64,
    crew: &wakes::Crew,
    prs: &[prs::Row],
    utc: chrono::NaiveDate,
    local: chrono::NaiveDate,
) -> String {
    format!(
        "{nonce}-{data_version}-{writes}-{}-{}-{utc}-{local}",
        crew.tag(),
        prs::tag(prs)
    )
}

fn board(st: &State, req: Request) {
    let built = (|| -> Result<(String, Value)> {
        let today = signals::today();
        let now = chrono::Utc::now();
        let local = now.with_timezone(&chrono::Local).naive_local();
        // Before every other read: a write that lands between two reads then gives one refresh too
        // many, never an old row under a new version.
        let data_version = db::data_version(&st.conn)?;
        let held = wakes::holds(&st.conn, &st.cfg, now, local)?;
        let crew = wakes::crew(&st.paths, &st.cfg, &st.conn, now, local, &held)?;
        let prs = prs::open(&st.conn, crate::repos::get(), &held)?;
        let version = version(
            &st.nonce,
            data_version,
            st.writes,
            &crew,
            &prs,
            today,
            local.date(),
        );
        let tasks = db::list(&st.conn, &[], true, None, db::Scope::All)?;
        let mut events: BTreeMap<String, Vec<db::Event>> = BTreeMap::new();
        for e in db::all_events(&st.conn)? {
            events.entry(e.task_id.to_string()).or_default().push(e);
        }
        let mut outages = db::outages(&st.conn, false)?;
        for o in outages.iter_mut().filter(|o| o.tool == login::TOOL) {
            o.command = login::command(&st.paths);
        }
        let locks = db::locks(&st.conn)?;
        let passes = db::passes(&st.conn, chrono::Utc::now())?;
        let activity = activity::board(&st.conn, today)?;
        let questions = db::questions(&st.conn, &["open".to_string()], None)?;
        let todos = db::todos(&st.conn, &["open"], None)?;
        let reviews = reviews::latest(&st.conn, false)?;
        let signals = signals::board(
            &st.conn,
            &signals::compute(&st.conn, &st.cfg.signals, today)?,
        )?;
        let memory = memory::board(&st.conn, chrono::Utc::now())?;
        let collects = collect::latest(&st.conn)?;
        let week = week::board(&st.conn, now, &st.cfg.outcome)?;
        let epics = epic_stats::board(&st.conn, &prs)?;
        let slots = db::slots(&st.conn, st.cfg.open_prs_max)?;
        let merged = prs::merged(&st.conn, local.date(), &chrono::Local)?;
        let asked: Vec<Value> = held
            .iter()
            .map(|h| &h.wake)
            .filter(|w| wakes::is_asked(&w.kind))
            .map(|w| json!({ "id": w.id, "kind": w.kind, "task_id": w.task_id }))
            .collect();
        let wakes = json!({ "pending": held.len(), "asked": asked });
        let residents = residents::get();
        Ok((
            version.clone(),
            json!({ "version": version, "tasks": tasks, "events": events, "outages": outages,
                    "locks": locks, "passes": passes, "questions": questions, "todos": todos,
                    "reviews": reviews, "signals": signals, "residents": &residents.residents,
                    "roles": residents.roles(), "collects": collects, "week": week, "epics": epics,
                    "repos": repos(), "memory": memory, "activity": activity, "slots": slots,
                    "wakes": wakes, "crew": crew, "prs": prs, "merged_prs": merged }),
        ))
    })();
    match built {
        Ok((version, v)) => {
            let etag = format!("\"{version}\"");
            if header(&req, "If-None-Match") == Some(etag.as_str()) {
                respond(
                    req,
                    304,
                    Vec::new(),
                    "application/json; charset=utf-8",
                    &[("ETag", &etag)],
                );
            } else {
                respond(
                    req,
                    200,
                    v.to_string().into_bytes(),
                    "application/json; charset=utf-8",
                    &[("ETag", &etag)],
                );
            }
        }
        Err(e) => error(req, 500, &e.message),
    }
}

/// Repo registry for the page: key, GitHub slug and status. The default repo carries
/// `default`; the page shows nothing for it. No local path.
fn repos() -> Value {
    let reg = crate::repos::get();
    let list: Vec<Value> = reg
        .repos
        .iter()
        .map(|(k, r)| {
            json!({ "key": k, "github": r.github(), "status": r.status, "base": r.base(),
                    "default": *k == reg.default })
        })
        .collect();
    Value::Array(list)
}

/// Launch state for the page, read from `local/harness.json` at each call: cloud mode,
/// routines (`sessions_dir`) and binary. Without a valid declaration: cloud disabled with the
/// reason, no routine state, no binary.
fn info(paths: &Paths, sessions: &mut routines::SessionCache) -> Value {
    let decl = harness::load_optional(paths);
    let (enabled, reason) = match &decl {
        Err(e) => (false, e.message.clone()),
        Ok(None) => (
            false,
            format!(
                "No harness declaration: copy a file from {} to {}.",
                harness::EXAMPLES,
                harness::FILE
            ),
        ),
        Ok(Some(h)) => match h.cloud_enabled() {
            Ok(_) => (
                true,
                "Cloud session: it clones the GitHub remote of the task repo (origin of its \
                 local path). The cloud pawn has no access to the board."
                    .to_string(),
            ),
            Err(reason) => (false, reason),
        },
    };
    let decl = decl.ok().flatten();
    let routines = decl
        .as_ref()
        .and_then(|h| h.sessions_dir.as_deref())
        .map(|dir| routines::routines_state(dir, &residents::get().routines(), sessions))
        .unwrap_or_default();
    json!({
        "cloud": { "enabled": enabled, "reason": reason },
        "routines": routines,
        // Full path of the harness binary, for the resume commands of the modal.
        "claude": decl
            .as_ref()
            .and_then(|h| agents::harness_bin(paths, h).ok())
            .map(|p| p.display().to_string()),
    })
}

/// Pass of a resident launched from the page: its routine, followed by a local session.
fn launch_resident(st: &mut State, id: &str) -> Result<Value> {
    let resident = residents::get().resident(id).ok_or_else(|| {
        AppError::not_found(format!(
            "no resident: {id} (residents: {})",
            residents::get()
                .residents
                .iter()
                .map(|r| r.id.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        ))
    })?;
    let out = agents::launch_pass(&st.paths, &st.cfg, &mut st.conn, resident, "board")?;
    Ok(serde_json::to_value(out)?)
}

fn text_of(body: &BTreeMap<String, Value>, key: &str) -> String {
    body.get(key)
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string()
}

fn act(st: &mut State, id: i64, action: &str, body: &BTreeMap<String, Value>) -> Result<Value> {
    let author = "board";
    match action {
        "state" => {
            let state = text_of(body, "state");
            crate::one_of("state", &state, &db::STATES)?;
            if state == "merged" && db::get(&st.conn, id)?.is_some_and(|t| t.is_epic()) {
                return Err(AppError::usage(format!(
                    "the page does not set an epic merged: ask its skipper to close it with \
                     POST /api/epics/{id}/close (\"🏁 Close the epic\")"
                )));
            }
            let note = text_of(body, "note");
            let go_ahead = state == "ready"
                && db::get(&st.conn, id)?.is_some_and(|t| db::gives_go_ahead(&t, &state));
            let mut f = db::Fields::default();
            f.set("state", state);
            if body.contains_key("closed_reason") {
                f.set("closed_reason", text_of(body, "closed_reason"));
            }
            db::update_task(
                &mut st.conn,
                &id.to_string(),
                f,
                author,
                Some(note.as_str()),
            )?;
            if !go_ahead {
                return Ok(json!({}));
            }
            // The go-ahead of the operator launches the pawn in the same request.
            let pawn = agents::launch_on_go_ahead(&st.paths, &st.cfg, &mut st.conn, id, author)?;
            Ok(json!({ "pawn": pawn }))
        }
        "resume" => {
            let (_, state) = db::resume(&mut st.conn, &id.to_string(), author, None)?;
            Ok(json!({ "state": state }))
        }
        "note" => {
            let note = text_of(body, "body");
            if note.is_empty() {
                return Err(AppError::usage("empty note"));
            }
            db::add_event_to(
                &mut st.conn,
                &id.to_string(),
                "note",
                &note,
                author,
                None,
                None,
            )?;
            Ok(json!({}))
        }
        "launch" => {
            let mode = text_of(body, "mode");
            let mode = if mode.is_empty() { "local" } else { &mode };
            let out = agents::launch_asked(&st.paths, &st.cfg, &mut st.conn, id, mode, author)?;
            Ok(serde_json::to_value(out)?)
        }
        "unblock" | "review" => {
            // A request queued for the next tick: the click launches nothing, even when the tick
            // timer is stopped.
            let pass = wakes::Pass::parse(action)?;
            let asked = wakes::ask(&mut st.conn, id, pass, author)?;
            let tick = tick_now(st);
            Ok(json!({ "wake_id": asked.wake_id, "queued": asked.queued, "tick_late": tick.late }))
        }
        _ => Err(AppError::not_found("not found")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// "Midnight in local time", "Quiet tick": the parts of the version, and no time in it.
    #[test]
    fn the_version_follows_the_days_and_the_crew() {
        let day = |s: &str| s.parse::<chrono::NaiveDate>().unwrap();
        let crew = |state, reason, running: &[&str]| wakes::Crew {
            state,
            reason,
            running: running.iter().map(|k| k.to_string()).collect(),
            holds: Vec::new(),
        };
        let (mon, tue) = (day("2026-12-21"), day("2026-12-22"));
        let of = |c: &wakes::Crew, utc, local| version("n", 3, 1, c, &[], utc, local);
        let idle = crew("idle", "", &[]);
        let base = of(&idle, mon, mon);
        assert_eq!(base, of(&idle, mon, mon));
        assert_ne!(base, of(&idle, mon, tue), "local midnight");
        assert_ne!(base, of(&idle, tue, mon), "UTC midnight");
        assert_ne!(base, of(&crew("asleep", "tick", &[]), mon, mon), "state");
        let held = |reason| of(&crew("held", reason, &[]), mon, mon);
        assert_ne!(held("slots"), held("login"), "reason");
        let url = "https://github.com/acme/app/pull/1";
        let one = of(&crew("awake", "running", &[url]), mon, mon);
        assert_ne!(one, of(&crew("awake", "running", &[url, "4"]), mon, mon));
        assert!(!one.contains("github"), "no key of a lock in the ETag");
    }

    // spec: pr-view / Agent expected on a PR / Hold that changes with the clock
    #[test]
    fn the_version_follows_the_hold_of_an_expected_agent() {
        let c = db::memory();
        c.execute_batch(
            "INSERT INTO prs (pr_key, repo, branch, sha, state, draft, checks, conflict, comments, \
             reviews, threads, thread_comments, seen_at) VALUES \
             ('https://github.com/acme/app/pull/1', 'app', 'b', 's', 'open', 0, 'none', 0, 0, 0, 0, \
             0, 'x'); \
             INSERT INTO wakes (agent, kind, ref_url, at) VALUES ('unblocker', 'answer', \
             'https://github.com/acme/app/pull/1', '2026-12-07T18:50:00Z')",
        )
        .unwrap();
        let cfg: Config = serde_json::from_value(serde_json::json!({
            "default_repo_dir": "/x", "wake": { "from": "09:00", "to": "19:00" },
        }))
        .unwrap();
        let day = "2026-12-07".parse::<chrono::NaiveDate>().unwrap();
        let read = |time: &str| {
            let now = format!("2026-12-07T{time}:00Z").parse().unwrap();
            let local = format!("2026-12-07T{time}:00").parse().unwrap();
            let held = wakes::holds(&c, &cfg, now, local).unwrap();
            let rows = prs::open(&c, crate::repos::get(), &held).unwrap();
            // The same crew: the version must move by the rows alone.
            let crew = wakes::Crew {
                state: "asleep",
                reason: "tick",
                running: Vec::new(),
                holds: Vec::new(),
            };
            let version = version("n", 3, 1, &crew, &rows, day, day);
            (rows[0].agents[0].hold, version)
        };
        let (before, at_work) = read("18:58");
        assert_eq!((before, read("18:59").1), ("", at_work.clone()), "no time");
        let (after, evening) = read("19:01");
        assert_eq!(after, "hours");
        assert_ne!(evening, at_work, "the next poll gets the new hold");
        assert!(!evening.contains("github"), "no key in the ETag");
    }

    #[test]
    fn actions() {
        assert_eq!(
            parse_action("/api/tasks/3/state"),
            Some(("tasks", "3".into(), "state".into()))
        );
        assert_eq!(
            parse_action("/api/outages/2/resolve"),
            Some(("outages", "2".into(), "resolve".into()))
        );
        assert_eq!(
            parse_action("/api/residents/reviewer/launch"),
            Some(("residents", "reviewer".into(), "launch".into()))
        );
        assert_eq!(parse_action("/api/residents/../launch"), None);
        assert_eq!(parse_action("/api/residents/reviewer/state"), None);
        assert_eq!(parse_action("/api/tasks/x/state"), None);
        assert_eq!(parse_action("/api/tasks/3/drop"), None);
        assert_eq!(parse_action("/api/tasks/3/investigate"), None);
        assert_eq!(parse_action("/api/outages/2/explain"), None);
        assert_eq!(parse_action("/api/outages/2/state"), None);
        assert_eq!(parse_action("/api/other/2/resolve"), None);
        assert_eq!(
            parse_action("/api/questions/4/answer"),
            Some(("questions", "4".into(), "answer".into()))
        );
        assert_eq!(parse_action("/api/questions/4/delete"), None);
        assert_eq!(parse_action("/api/questions/x/answer"), None);
        assert_eq!(
            parse_action("/api/todos/5/done"),
            Some(("todos", "5".into(), "done".into()))
        );
        assert_eq!(
            parse_action("/api/todos/5/drop"),
            Some(("todos", "5".into(), "drop".into()))
        );
        assert_eq!(parse_action("/api/todos/5/answer"), None);
        assert_eq!(parse_action("/api/todos/x/done"), None);
        assert_eq!(
            parse_action("/api/epics"),
            Some(("epics", String::new(), "create".into()))
        );
        assert_eq!(
            parse_action("/api/epics/5/launch"),
            Some(("epics", "5".into(), "launch".into()))
        );
        assert_eq!(parse_action("/api/epics/x/launch"), None);
        assert_eq!(parse_action("/api/epics/5/create"), None);
        for action in ["close", "keep"] {
            assert_eq!(
                parse_action(&format!("/api/epics/5/{action}")),
                Some(("epics", "5".into(), action.into()))
            );
        }
        assert_eq!(parse_action("/api/epics/x/close"), None);
        assert_eq!(parse_action("/api/tasks/5/close"), None);
        assert_eq!(
            parse_action("/api/tasks"),
            Some(("tasks", String::new(), "create".into()))
        );
        assert_eq!(parse_action("/api/tasks/"), None);
        assert_eq!(parse_action("/api/tasks/3/create"), None);
        assert_eq!(
            parse_action("/api/admiral"),
            Some(("admiral", String::new(), "tour".into()))
        );
        assert_eq!(parse_action("/api/admiral/x"), None);
        assert_eq!(parse_action("/api/tasks/3/interact"), None);
        assert_eq!(
            parse_action("/api/tasks/3/unblock"),
            Some(("tasks", "3".into(), "unblock".into()))
        );
        assert_eq!(
            parse_action("/api/tasks/3/review"),
            Some(("tasks", "3".into(), "review".into()))
        );
        assert_eq!(
            parse_action("/api/events/7/edit"),
            Some(("events", "7".into(), "edit".into()))
        );
        assert_eq!(parse_action("/api/events/7/delete"), None);
        assert_eq!(parse_action("/api/events/x/edit"), None);
        assert_eq!(
            parse_action("/api/signals/3/mute"),
            Some(("signals", "3".into(), "mute".into()))
        );
        assert_eq!(
            parse_action("/api/signals/family/task"),
            Some(("signals", "family".into(), "task".into()))
        );
        assert_eq!(parse_action("/api/signals/x/mute"), None);
        assert_eq!(
            parse_action("/api/signals/annotate"),
            Some(("annotations", String::new(), "annotate".into()))
        );
        assert_eq!(
            parse_action("/api/memory"),
            Some(("memory", String::new(), "set".into()))
        );
        assert_eq!(
            parse_action("/api/memory/remove"),
            Some(("memory", String::new(), "remove".into()))
        );
        assert_eq!(parse_action("/api/memory/drop"), None);
        assert_eq!(parse_action("/api/signals/annotate/x"), None);
        assert_eq!(parse_action("/api/signals/3/delete"), None);
    }

    fn body(raw: &str) -> BTreeMap<String, Value> {
        serde_json::from_str(raw).unwrap()
    }

    #[test]
    fn body_keys_of_each_action() {
        let err = check_body("tasks", "12", "launch", &body(r#"{"mod": "cloud"}"#)).unwrap_err();
        assert_eq!(err.code, 2);
        assert!(
            err.message.contains("'mod'") && err.message.contains("mode"),
            "{}",
            err.message
        );
        let err = check_body("outages", "3", "resolve", &body(r#"{"note": 5}"#)).unwrap_err();
        assert!(err.message.contains("'note'"), "{}", err.message);
        let err = check_body("tasks", "3", "unblock", &body(r#"{"x": "y"}"#)).unwrap_err();
        assert!(err.message.contains("none"), "{}", err.message);
        for (target, id, action, raw) in [
            ("tasks", "3", "launch", r#"{"mode": "cloud"}"#),
            (
                "tasks",
                "3",
                "state",
                r#"{"state": "ready", "note": "", "closed_reason": ""}"#,
            ),
            ("questions", "4", "answer", r#"{"option": 2}"#),
            (
                "questions",
                "4",
                "answer",
                r#"{"text": "yes", "option": null}"#,
            ),
            ("signals", "family", "mute", r#"{"family": "a:b"}"#),
            ("signals", "3", "mute", "{}"),
            (
                "annotations",
                "",
                "annotate",
                r#"{"key": "a:b", "body": ""}"#,
            ),
            (
                "memory",
                "",
                "set",
                r#"{"agent": "lookout", "key": "k", "body": "b", "expires": "7d"}"#,
            ),
            (
                "memory",
                "",
                "remove",
                r#"{"agent": "lookout", "key": "k"}"#,
            ),
            (
                "epics",
                "",
                "create",
                r#"{"title": "t", "emoji": "", "source": "", "notes": ""}"#,
            ),
        ] {
            assert!(check_body(target, id, action, &body(raw)).is_ok(), "{raw}");
        }
        assert!(check_body("questions", "4", "answer", &body(r#"{"option": "2"}"#)).is_err());
        assert!(check_body("signals", "3", "mute", &body(r#"{"family": "a"}"#)).is_err());
        assert!(check_body("memory", "", "remove", &body(r#"{"body": "a"}"#)).is_err());
    }

    #[test]
    fn closed_values_list_the_valid_ones() {
        let err = crate::one_of("state", "done", &db::STATES).unwrap_err();
        assert_eq!(err.code, 2);
        for s in db::STATES {
            assert!(err.message.contains(s), "{}", err.message);
        }
    }

    #[test]
    fn constant_time_eq() {
        assert!(same("abc", "abc"));
        assert!(!same("abc", "abd"));
        assert!(!same("abc", "ab"));
    }

    #[test]
    fn page_has_token_slot() {
        assert!(INDEX_HTML.contains(TOKEN_META));
    }
}
