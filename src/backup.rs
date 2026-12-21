//! Backup: text SQL dump of the database in `backup/board.sql`, handed to the command of the
//! config (`backup.command`), and careful restore of a given file.

use crate::collect::{execute, Exec};
use crate::config::{expand_home, BackupConfig, Paths};
use crate::{agents, db, AppError, Result};
use rusqlite::limits::Limit;
use rusqlite::Connection;
use std::collections::HashMap;
use std::io::Write;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

/// Tables whose schema the dump keeps but not their rows: ephemeral data.
const EPHEMERAL: [&str; 3] = ["locks", "prs", "wakes"];

/// A dump and what it contains.
pub struct Dump {
    pub sql: String,
    pub tasks: i64,
    pub events: i64,
}

fn ident(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

/// Deterministic SQL dump of the whole database, read in a single transaction (consistent WAL snapshot).
pub fn dump(conn: &mut Connection) -> Result<Dump> {
    let tx = conn.transaction()?;
    let version: i64 = tx.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    let objects: Vec<(String, String, String)> = {
        let mut stmt = tx.prepare(
            "SELECT type, name, sql FROM sqlite_schema \
             WHERE sql IS NOT NULL AND name NOT LIKE 'sqlite_%' \
             ORDER BY type <> 'table', name",
        )?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    let mut sql = format!(
        "-- Crew Signal Board backup (csb backup), schema v{version}.\n\
         PRAGMA foreign_keys = OFF;\nBEGIN;\n"
    );
    for (kind, name, create) in &objects {
        sql.push_str(create);
        sql.push_str(";\n");
        if kind == "table" && !EPHEMERAL.contains(&name.as_str()) {
            dump_rows(&tx, name, &mut sql)?;
        }
    }
    sql.push_str(&format!("PRAGMA user_version = {version};\nCOMMIT;\n"));
    let tasks = tx.query_row("SELECT count(*) FROM tasks", [], |r| r.get(0))?;
    let events = tx.query_row("SELECT count(*) FROM events", [], |r| r.get(0))?;
    tx.finish()?;
    Ok(Dump { sql, tasks, events })
}

/// One `INSERT` line per record, in rowid order. SQLite's `quote()` escapes.
fn dump_rows(tx: &Connection, table: &str, out: &mut String) -> Result<()> {
    let cols: Vec<String> = {
        let mut stmt = tx.prepare("SELECT name FROM pragma_table_info(?1) ORDER BY cid")?;
        let rows = stmt.query_map([table], |r| r.get(0))?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    let quoted: Vec<String> = cols
        .iter()
        .map(|c| format!("quote({})", ident(c)))
        .collect();
    let select = format!(
        "SELECT {} FROM {} ORDER BY rowid",
        quoted.join(", "),
        ident(table)
    );
    let mut stmt = tx.prepare(&select)?;
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        let values: Vec<String> = (0..cols.len())
            .map(|i| row.get::<_, String>(i))
            .collect::<rusqlite::Result<_>>()?;
        out.push_str(&format!(
            "INSERT INTO {} VALUES({});\n",
            ident(table),
            values.join(",")
        ));
    }
    Ok(())
}

/// Loads a dump into an in-memory database and checks it. `ATTACH` is forbidden: the dump
/// cannot write any file.
fn load(sql: &str) -> Result<Connection> {
    let conn = Connection::open_in_memory()?;
    conn.set_limit(Limit::SQLITE_LIMIT_ATTACHED, 0);
    conn.execute_batch(sql)
        .map_err(|e| AppError::usage(format!("unreadable backup: {e}")))?;
    let check: String = conn.query_row("PRAGMA integrity_check", [], |r| r.get(0))?;
    if check != "ok" {
        return Err(AppError::usage(format!("corrupt backup: {check}")));
    }
    let orphans: i64 =
        conn.query_row("SELECT count(*) FROM pragma_foreign_key_check", [], |r| {
            r.get(0)
        })?;
    if orphans > 0 {
        return Err(AppError::usage(format!(
            "inconsistent backup: {orphans} orphan foreign keys"
        )));
    }
    let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    if !(1..=db::SCHEMA_VERSION).contains(&version) {
        return Err(AppError::usage(format!(
            "the backup has schema v{version}, this csb knows v{}",
            db::SCHEMA_VERSION
        )));
    }
    Ok(conn)
}

const DUMP_FILE: &str = "board.sql";
/// Marker of the last successful command: present only when the dump was handed over.
const OK_FILE: &str = "board.sql.ok";
/// Outage opened by a failed backup, resolved by the next one that succeeds.
pub const OUTAGE_TOOL: &str = "csb:backup";

fn local_dump(paths: &Paths) -> Result<Dump> {
    dump(&mut db::open(&paths.db())?)
}

/// Tasks of a dump written by `dump`: one `INSERT` line per task.
fn dumped_tasks(sql: &str) -> usize {
    let prefix = format!("INSERT INTO {} VALUES(", ident("tasks"));
    sql.lines().filter(|l| l.starts_with(&prefix)).count()
}

/// Writes the dump next to it, in `0600`, then renames it: never a half-written file.
fn write_atomic(path: &Path, content: &str) -> Result<()> {
    let tmp = path.with_extension("sql.tmp");
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&tmp)?;
    std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600))?;
    f.write_all(content.as_bytes())?;
    f.sync_all()?;
    drop(f);
    std::fs::rename(&tmp, path)?;
    Ok(())
}

/// Last non-empty line of standard error, else the reason of the failure.
fn failure(exec: &Exec, timeout: u64) -> String {
    let stderr = String::from_utf8_lossy(&exec.stderr);
    let last = stderr.lines().rev().map(str::trim).find(|l| !l.is_empty());
    let why = match (&exec.error, exec.code) {
        (Some(e), _) => e.clone(),
        (None, Some(c)) => format!("code {c}"),
        (None, None) => format!("timeout of {timeout} s"),
    };
    match last {
        Some(l) => format!("{why}: {l}"),
        None => why,
    }
}

/// Runs the command without a shell, input closed, `{file}` replaced, from the root.
fn launch(paths: &Paths, cfg: &BackupConfig, argv: &[String], file: &Path) -> Result<()> {
    let values = HashMap::from([("file", file.display().to_string())]);
    let argv: Vec<String> = argv.iter().map(|a| agents::render(a, &values)).collect();
    let mut cmd = Command::new(expand_home(&argv[0]));
    cmd.args(&argv[1..])
        .current_dir(&paths.root)
        .stdin(Stdio::null());
    let exec = execute(cmd, Duration::from_secs(cfg.timeout_s));
    if exec.error.is_none() && exec.code == Some(0) {
        Ok(())
    } else {
        Err(AppError::usage(format!(
            "backup command failed ({})",
            failure(&exec, cfg.timeout_s)
        )))
    }
}

/// Opens or updates the `csb:backup` outage, or resolves it. A write failure is only a
/// warning: the backup keeps its own exit code.
fn record(paths: &Paths, failed: Option<&str>, author: &str) {
    let done = db::open(&paths.db()).and_then(|mut conn| match failed {
        Some(why) => db::report_outage(
            &mut conn,
            OUTAGE_TOOL,
            &format!("The backup failed: {why}"),
            "Run `csb backup run` by hand and read the error, then fix `backup.command` in \
             the config or its destination.",
            author,
        )
        .map(|_| ()),
        None => match db::resolve_outage(&mut conn, OUTAGE_TOOL, author, "Backup succeeded.") {
            Err(e) if e.code != crate::EXIT_NOT_FOUND => Err(e),
            _ => Ok(()),
        },
    });
    if let Err(e) = done {
        eprintln!("warning: outage {OUTAGE_TOOL} not written: {e}");
    }
}

/// Writes `backup/board.sql` and hands it to `backup.command`. Without a command, does nothing.
pub fn run(paths: &Paths, cfg: &BackupConfig, force: bool, author: &str) -> Result<String> {
    let Some(argv) = &cfg.command else {
        return Ok(
            "No backup configured (backup.command missing from the config): nothing written."
                .into(),
        );
    };
    if !paths.db().exists() {
        return Err(AppError::not_found(format!(
            "{} missing: nothing to back up",
            paths.db().display()
        )));
    }
    let local = local_dump(paths)?;
    let dir = paths.backup_dir();
    let (file, ok) = (dir.join(DUMP_FILE), dir.join(OK_FILE));
    let saved = std::fs::read_to_string(&file).ok();
    let same = saved.as_deref() == Some(local.sql.as_str());
    if same && ok.exists() {
        return Ok("Nothing to back up: the backup is up to date.".into());
    }
    let saved_tasks = saved.as_deref().map(dumped_tasks).unwrap_or(0);
    if local.tasks == 0 && saved_tasks > 0 && !force {
        return Err(AppError::usage(format!(
            "the local database is empty and {} has {saved_tasks} tasks: nothing written (--force to \
             back up anyway)",
            file.display()
        )));
    }
    std::fs::create_dir_all(&dir)?;
    match std::fs::remove_file(&ok) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
        _ => {}
    }
    if !same {
        write_atomic(&file, &local.sql)?;
    }
    let file = std::fs::canonicalize(&file)?;
    if let Err(e) = launch(paths, cfg, argv, &file) {
        record(paths, Some(&e.message), author);
        return Err(e);
    }
    std::fs::write(&ok, format!("{}\n", db::now()))?;
    record(paths, None, author);
    Ok(format!(
        "Backed up ({} tasks, {} events): {} handed to the command.",
        local.tasks,
        local.events,
        file.display()
    ))
}

/// Restores the given file into the database. The current database is first copied into `backup/`.
pub fn restore(paths: &Paths, from: &Path, force: bool) -> Result<String> {
    let saved = std::fs::read_to_string(from)
        .map_err(|e| AppError::usage(format!("cannot read {}: {e}", from.display())))?;
    let restored = load(&saved)?;
    let mut live = db::open(&paths.db())?;
    let local = dump(&mut live)?;
    if local.sql == saved {
        return Ok("Nothing to restore: the database is identical to the backup.".into());
    }
    if local.tasks > 0 && !force {
        return Err(AppError::usage(format!(
            "the local database ({} tasks) differs from the backup: nothing restored (--force to \
             replace it, a copy is kept in {})",
            local.tasks,
            paths.backup_dir().display()
        )));
    }
    let mut kept = String::new();
    if local.tasks > 0 {
        let aside = paths.backup_dir().join(format!(
            "board-before-restore-{}.db",
            chrono::Utc::now().format("%Y%m%dT%H%M%S%.3fZ")
        ));
        std::fs::create_dir_all(paths.backup_dir())?;
        live.execute("VACUUM INTO ?1", [aside.to_string_lossy()])?;
        kept = format!(" Old database kept in {}.", aside.display());
    }
    rusqlite::backup::Backup::new(&restored, &mut live)?.run_to_completion(
        64,
        Duration::from_millis(20),
        None,
    )?;
    drop(live);
    let check = dump(&mut db::open(&paths.db())?)?;
    Ok(format!(
        "Restored: {} tasks, {} events.{kept}",
        check.tasks, check.events
    ))
}

/// Configured command, last dump handed over successfully, gap with the local database.
pub fn status(paths: &Paths, cfg: &BackupConfig) -> Result<String> {
    let mut out = match &cfg.command {
        Some(argv) => format!("Command: {} (timeout {} s)\n", argv[0], cfg.timeout_s),
        None => "Command: none (backup.command missing from the config)\n".into(),
    };
    let dir = paths.backup_dir();
    let saved = std::fs::read_to_string(dir.join(DUMP_FILE)).ok();
    let last = std::fs::read_to_string(dir.join(OK_FILE)).ok();
    match last.as_deref().map(str::trim) {
        Some(at) => out.push_str(&format!("Last successful backup: {at}\n")),
        None => out.push_str("Last successful backup: none\n"),
    }
    if paths.db().exists() {
        let local = local_dump(paths)?;
        let state = if last.is_some() && saved.as_deref() == Some(local.sql.as_str()) {
            "up to date"
        } else {
            "unsaved changes"
        };
        out.push_str(&format!(
            "Local database: {} tasks, {} events, {state}\n",
            local.tasks, local.events
        ));
    } else {
        out.push_str("Local database: missing\n");
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Connection {
        let c = load(&format!(
            "{}\nPRAGMA user_version = {};",
            include_str!("../schema.sql"),
            db::SCHEMA_VERSION
        ))
        .unwrap();
        c.execute_batch(
            "INSERT INTO tasks (fingerprint, title, agent, complexity, facts, created_at, updated_at) \
             VALUES ('e:1', 'fix: l''apostrophe', 'captain', 'easy', \
                     'line 1\n<script>alert(1)</script>\n-- not a comment', 'a', 'a');\
             INSERT INTO events (task_id, at, body) VALUES (1, 'a', 'x');",
        )
        .unwrap();
        c
    }

    #[test]
    fn dump_round_trip_is_stable() {
        let mut c = sample();
        let first = dump(&mut c).unwrap();
        assert_eq!((first.tasks, first.events), (1, 1));
        let mut again = load(&first.sql).unwrap();
        assert_eq!(dump(&mut again).unwrap().sql, first.sql);
        let facts: String = again
            .query_row("SELECT facts FROM tasks", [], |r| r.get(0))
            .unwrap();
        assert!(facts.contains("<script>") && facts.contains("-- not"));
    }

    #[test]
    fn locks_keep_schema_but_no_rows() {
        let mut c = sample();
        let empty = dump(&mut c).unwrap().sql;
        c.execute_batch(
            "INSERT INTO locks (key, author, at, expires_at) \
             VALUES ('https://x/pull/1', 'lock-author', 'a', 'b');",
        )
        .unwrap();
        let locked = dump(&mut c).unwrap().sql;
        assert_eq!(locked, empty, "a lock does not change the backup");
        assert!(locked.contains("CREATE TABLE locks") && !locked.contains("lock-author"));
    }

    /// Spec `wake-events`, "Dump with a pending wake"; spec `pr-watch`, Snapshot.
    #[test]
    fn wakes_and_pr_snapshot_keep_schema_but_no_rows() {
        let mut c = sample();
        let empty = dump(&mut c).unwrap().sql;
        c.execute_batch(
            "INSERT INTO wakes (agent, kind, task_id, at) VALUES ('wake-agent', 'answer', 1, 'a');
             INSERT INTO prs (pr_key, repo, branch, sha, state, draft, checks, conflict, comments, \
             reviews, threads, thread_comments, seen_at) VALUES ('https://github.com/acme/app/pull/9', \
             'app', 'fix/snapshot-branch', 'abc', 'open', 0, 'none', 0, 0, 0, 0, 0, 'a');",
        )
        .unwrap();
        let sql = dump(&mut c).unwrap().sql;
        assert_eq!(sql, empty, "a wake and a snapshot do not change the backup");
        assert!(sql.contains("CREATE TABLE wakes") && sql.contains("CREATE TABLE prs"));
        assert!(!sql.contains("wake-agent") && !sql.contains("snapshot-branch"));
        assert!(sql.contains("CREATE TABLE pawn_reports"));
    }

    /// Spec `epics`, "Manual epic paused": the backup keeps the mode of a manual epic.
    #[test]
    fn a_manual_epic_is_restored_manual() {
        let mut c = sample();
        let e = crate::db::add_epic(&mut c, "E", "", "", "", "cli")
            .ok()
            .unwrap();
        crate::db::set_skipper_mode(&mut c, &e.to_string(), "manual", "board").unwrap();
        let back = load(&dump(&mut c).unwrap().sql).unwrap();
        let t = crate::db::get(&back, e).unwrap().unwrap();
        assert!(t.is_manual());
    }

    /// Spec `pr-review`, "Restore": the verdicts come back, and the tick does not review their
    /// shas again.
    #[test]
    fn reviews_are_restored() {
        let mut c = sample();
        let pr = "https://github.com/acme/app/pull/5";
        c.execute_batch(&format!(
            "UPDATE tasks SET state = 'in-review', pr_url = '{pr}';
             INSERT INTO reviews (pr_key, sha, task_id, session, launched_at, ended_at, verdict, \
             reason, detail) VALUES ('{pr}', 'abc1234', 1, 's', 'a', 'b', 'gaps', 'export', 'text');"
        ))
        .unwrap();
        let back = load(&dump(&mut c).unwrap().sql).unwrap();
        let r = crate::reviews::of_pr(&back, pr).unwrap();
        assert_eq!(r.len(), 1);
        assert_eq!(
            (
                r[0].verdict.as_deref(),
                r[0].reason.as_str(),
                r[0].detail.as_str()
            ),
            (Some("gaps"), "export", "text")
        );
        back.execute(
            "INSERT INTO prs (pr_key, repo, branch, sha, state, draft, checks, conflict, comments, \
             reviews, threads, thread_comments, seen_at) VALUES (?1, 'app', 'b', 'abc1234', \
             'open', 0, 'none', 0, 0, 0, 0, 0, 'a')",
            [pr],
        )
        .unwrap();
        let repos = serde_json::from_value(serde_json::json!({
            "app": { "path": "/m", "github": "acme/app", "status": "home", "base": "main",
                     "review": { "template": "review", "harness": "review" } }
        }))
        .unwrap();
        let registry = crate::repos::Registry::build("/m", Some(repos)).unwrap();
        let due = crate::reviews::due(&back, &registry, 0, chrono::Utc::now()).unwrap();
        assert!(due.is_empty(), "{due:?}");
    }

    /// Spec `signals` "Restore": the date and the count of a decline and the earlier try of a
    /// follow-up come back.
    #[test]
    fn declines_and_follow_ups_are_restored() {
        let mut c = sample();
        c.execute_batch(
            "INSERT INTO signals (fingerprint, agent, title, first_day, last_day) \
             VALUES ('sentry:R', 'sentinel', 'R', '2026-12-01', '2026-12-02');
             INSERT INTO signal_declines (key, at, author, count) \
             VALUES ('sentry:R', '2026-12-02T10:00:00Z', 'captain', 2);
             UPDATE tasks SET state = 'merged';
             INSERT INTO tasks (fingerprint, title, agent, complexity, created_at, updated_at, follows) \
             VALUES ('e:1#2', 'fix: again', 'captain', 'easy', 'a', 'a', 1);",
        )
        .unwrap();
        let back = load(&dump(&mut c).unwrap().sql).unwrap();
        let (at, count): (String, i64) = back
            .query_row(
                "SELECT at, count FROM signal_declines WHERE key = 'sentry:R'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!((at.as_str(), count), ("2026-12-02T10:00:00Z", 2));
        let first = crate::db::get(&back, 1).unwrap().unwrap();
        assert_eq!(first.followed_by, Some(2));
    }

    /// Change `schedules`, spec `schedules`, "Schedule": the backup keeps the schedules.
    #[test]
    fn schedules_are_restored() {
        let mut c = sample();
        c.execute_batch(
            "INSERT INTO schedules (target_kind, target, cron, enabled, reason, author, created_at, \
             last_fired_at, last_result, last_detail) VALUES ('resident', 'captain', \
             '0 9-17/2 * * 1-5', 0, 'rhythm', 'cli', 'a', 'b', 'skipped', 'missed');
             INSERT INTO schedules (target_kind, target, at, reason, author, created_at) \
             VALUES ('skipper', '1', '2026-12-22T09:00:00Z', 'measure', 'skipper-1', 'a');",
        )
        .unwrap();
        let back = load(&dump(&mut c).unwrap().sql).unwrap();
        let all = crate::schedules::all(&back).unwrap();
        assert_eq!(all, crate::schedules::all(&c).unwrap());
        assert_eq!(all.len(), 2);
        assert_eq!(
            (
                all[0].cron.as_deref(),
                all[0].enabled,
                all[0].last_result.as_deref()
            ),
            (Some("0 9-17/2 * * 1-5"), false, Some("skipped"))
        );
        assert_eq!(all[1].at.as_deref(), Some("2026-12-22T09:00:00Z"));
    }

    #[test]
    fn load_refuses_attach_and_future_schema() {
        let file = std::env::temp_dir().join(format!("csb-attach-{}.db", std::process::id()));
        let attach = format!("ATTACH '{}' AS y; CREATE TABLE y.t (a);", file.display());
        let err = load(&attach).err().unwrap();
        assert!(err.message.contains("unreadable"), "{}", err.message);
        assert!(!file.exists());
        assert!(load("CREATE TABLE t (a); PRAGMA user_version = 999;").is_err());
    }
}
