//! Login of the harness: the check of `harness.login` (`local/harness.json`), the outage of the
//! tool `login`, and the gate that holds every launch while this outage is open.
//!
//! The open outage is the gate: a launch reads it in the database and runs no process. The check
//! runs at each tick, at the start of an admiral round and of a collect, and after a session that
//! ends `failed` with no pass.

use crate::config::Paths;
use crate::harness::{self, LoginCheck, LOGIN_TIMEOUT};
use crate::{agents, db, AppError, Result};
use rusqlite::Connection;

/// Tool of the outage.
pub const TOOL: &str = "login";

/// Note of the engine when a passing check lifts the outage.
const LIFTED: &str = "login check passed";

/// The login command of the harness, one line for a shell, `{bin}` resolved. None without a login
/// entry or without a readable declaration.
pub fn command(paths: &Paths) -> Option<String> {
    let h = harness::load_optional(paths).ok()??;
    let bin =
        agents::harness_bin(paths, &h).unwrap_or_else(|_| std::path::PathBuf::from(&h.harness.bin));
    h.harness.login_command(&bin)
}

/// Runs the check of the login entry. None without a declaration or without a login entry.
pub fn check(paths: &Paths) -> Result<Option<LoginCheck>> {
    let Some(h) = harness::load_optional(paths)? else {
        return Ok(None);
    };
    if h.harness.login.is_none() {
        return Ok(None);
    }
    Ok(match agents::harness_bin(paths, &h) {
        Ok(bin) => h.harness.check_login(&bin, &paths.root, LOGIN_TIMEOUT),
        Err(e) => Some(LoginCheck::Failed(e.message)),
    })
}

/// Runs the check and writes its result: a failed check reports the outage of `login`, a passing
/// check lifts it. Without a login entry, an open outage of `login` is lifted (nothing checks it any
/// more). Returns the result of the check.
pub fn refresh(paths: &Paths, conn: &mut Connection, author: &str) -> Result<Option<LoginCheck>> {
    let result = check(paths)?;
    match &result {
        Some(LoginCheck::Failed(why)) => {
            let cmd = command(paths).unwrap_or_else(|| "the login command".into());
            db::report_outage(
                conn,
                TOOL,
                &format!("The login check of the harness failed: {why}"),
                &format!(
                    "Run `{cmd}` in a terminal. The next tick checks the login again and lifts \
                     this outage. Until then csb launches no session."
                ),
                author,
            )?;
        }
        Some(LoginCheck::Passed) => lift(conn, author, LIFTED)?,
        None => lift(conn, author, "no login entry in local/harness.json")?,
    }
    Ok(result)
}

fn lift(conn: &mut Connection, author: &str, note: &str) -> Result<()> {
    if db::open_outage(conn, TOOL)?.is_some() {
        db::resolve_outage(conn, TOOL, author, note)?;
    }
    Ok(())
}

/// True when the outage of `login` is open.
pub fn outage_open(conn: &Connection) -> Result<bool> {
    Ok(db::open_outage(conn, TOOL)?.is_some())
}

/// Refuses a launch while the outage of `login` is open: code 2, with the login command.
pub fn gate(paths: &Paths, conn: &Connection) -> Result<()> {
    if !outage_open(conn)? {
        return Ok(());
    }
    let cmd = command(paths).unwrap_or_else(|| "the login command".into());
    Err(AppError::usage(format!(
        "login outage open: no session starts. Run `{cmd}` in a terminal, then wait for the \
         next tick"
    )))
}

/// Start of the `source_ref` of the event that holds a pawn: `login-hold:<outage id>`.
const HOLD_REF: &str = "login-hold:";

/// Reason of a go-ahead that the outage holds: `pawn: not started: login outage`.
pub const HELD: &str = "login outage";

/// Holds the pawn of `task_id`: one engine event of kind `pawn`, tied to the open outage. The
/// first tick whose check passes starts it (`start_held`). Idempotent within one outage.
pub fn hold_pawn(conn: &mut Connection, task_id: i64, author: &str) -> Result<()> {
    let outage = db::open_outage(conn, TOOL)?.map_or(0, |o| o.id);
    db::engine_event(
        conn,
        &task_id.to_string(),
        agents::Kind::Pawn.name(),
        "Pawn held by the login outage: it starts at the first tick after the login.",
        author,
        None,
        Some(&format!("{HOLD_REF}{outage}")),
    )?;
    Ok(())
}

/// The `ready` tasks whose last event of kind `pawn` is a hold, with the author of the hold (the
/// author of the go-ahead), the oldest first.
pub fn held(conn: &Connection) -> Result<Vec<(i64, String)>> {
    let pawn = agents::Kind::Pawn.name();
    let mut stmt = conn.prepare(
        "SELECT e.task_id, e.author FROM events e JOIN tasks t ON t.id = e.task_id \
         WHERE t.state = 'ready' AND e.kind = ?1 AND e.source_ref LIKE ?2 \
         AND e.id = (SELECT MAX(id) FROM events WHERE task_id = e.task_id AND kind = ?1) \
         ORDER BY e.id",
    )?;
    let rows = stmt.query_map(rusqlite::params![pawn, format!("{HOLD_REF}%")], |r| {
        Ok((r.get(0)?, r.get(1)?))
    })?;
    Ok(rows.collect::<std::result::Result<_, _>>()?)
}

/// Step of the tick once the outage is closed: the pawn of each held task, with the rules of the
/// go-ahead (`agents::launch_on_go_ahead`). A pawn that does not start gets an event with the
/// reason, which ends the hold: the tick tries it once. `dry`: one line per pawn, no launch.
pub fn start_held(
    paths: &Paths,
    cfg: &crate::config::Config,
    conn: &mut Connection,
    dry: bool,
) -> Result<Vec<String>> {
    let mut lines = Vec::new();
    for (task, author) in held(conn)? {
        if dry {
            lines.push(format!("would start the held pawn of task {task}"));
            continue;
        }
        let go = agents::launch_on_go_ahead(paths, cfg, conn, task, &author)?;
        if !go.started && go.reason != HELD {
            db::engine_event(
                conn,
                &task.to_string(),
                agents::Kind::Pawn.name(),
                &format!("Held pawn not started: {}.", go.reason),
                &author,
                None,
                None,
            )?;
        }
        lines.push(format!("held pawn of task {task}: {}", go.line()));
    }
    Ok(lines)
}

/// After a session that ended `failed` with no pass: runs the check and writes its result. True
/// when the check failed (the failure comes from the login, not from the session).
pub fn failed_on_login(paths: &Paths, conn: &mut Connection, author: &str) -> Result<bool> {
    Ok(matches!(
        refresh(paths, conn, author)?,
        Some(LoginCheck::Failed(_))
    ))
}
