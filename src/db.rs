//! SQLite database: connection, schema, migrations, reads and writes of tasks and events.

use crate::{repos, residents, AppError, Result};
use rusqlite::types::Value;
use rusqlite::{params, params_from_iter, Connection, OptionalExtension, Row, Transaction};
use serde::Serialize;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::time::Duration;

pub const SCHEMA_VERSION: i64 = 22;
/// Full schema of a new database, at `SCHEMA_VERSION`.
const SCHEMA: &str = include_str!("../schema.sql");
/// `MIGRATIONS[n]` takes the database from version `n + 1` to `n + 2`. Each step ends in the same
/// tables and columns as `schema.sql`.
const MIGRATIONS: &[&str] = &[
    // v1 → v2: the to-dos of the operator, and the to-do that a question names.
    "CREATE TABLE todos (
       id           INTEGER PRIMARY KEY,
       task_id      INTEGER REFERENCES tasks (id) ON DELETE CASCADE,
       ref_url      TEXT CHECK (ref_url IS NULL OR ref_url LIKE 'https://%' OR ref_url LIKE 'http://%'),
       author       TEXT NOT NULL,
       kind         TEXT NOT NULL,
       title        TEXT NOT NULL,
       target       TEXT NOT NULL DEFAULT '',
       body         TEXT NOT NULL,
       wants_result INTEGER NOT NULL DEFAULT 0 CHECK (wants_result IN (0, 1)),
       state        TEXT NOT NULL DEFAULT 'open',
       created_at   TEXT NOT NULL,
       result       TEXT NOT NULL DEFAULT '',
       closed_by    TEXT,
       closed_at    TEXT,
       CHECK (task_id IS NOT NULL OR ref_url IS NOT NULL)
     );
     CREATE INDEX todos_state ON todos (state);
     ALTER TABLE questions ADD COLUMN todo_id INTEGER REFERENCES todos (id);",
    // v2 → v3: the old values of the fields that an `edit` event changed.
    "ALTER TABLE events ADD COLUMN before TEXT;",
    // v3 → v4: the annotations of a signal or a family, one row per version.
    "CREATE TABLE signal_annotations (
       id     INTEGER PRIMARY KEY,
       key    TEXT NOT NULL,
       body   TEXT NOT NULL,
       author TEXT NOT NULL,
       at     TEXT NOT NULL
     );
     CREATE INDEX signal_annotations_key_at ON signal_annotations (key, at);",
    // v4 → v5: the memory of the agents, one row per version of an entry.
    "CREATE TABLE memory (
       id         INTEGER PRIMARY KEY,
       agent      TEXT NOT NULL,
       key        TEXT NOT NULL,
       body       TEXT NOT NULL,
       author     TEXT NOT NULL,
       at         TEXT NOT NULL,
       expires_at TEXT
     );
     CREATE INDEX memory_agent_key_at ON memory (agent, key, at);",
    // v5 → v6: the snapshot of the PR watch, the wake events and the reports of the pawns.
    "CREATE TABLE prs (
       pr_key          TEXT PRIMARY KEY,
       repo            TEXT NOT NULL,
       branch          TEXT NOT NULL,
       sha             TEXT NOT NULL,
       state           TEXT NOT NULL CHECK (state IN ('open', 'merged', 'closed')),
       draft           INTEGER NOT NULL CHECK (draft IN (0, 1)),
       checks          TEXT NOT NULL CHECK (checks IN ('none', 'pending', 'passed', 'failed')),
       conflict        INTEGER NOT NULL CHECK (conflict IN (0, 1)),
       comments        INTEGER NOT NULL,
       reviews         INTEGER NOT NULL,
       threads         INTEGER NOT NULL,
       thread_comments INTEGER NOT NULL,
       seen_at         TEXT NOT NULL
     );
     CREATE TABLE wakes (
       id           INTEGER PRIMARY KEY,
       agent        TEXT NOT NULL,
       kind         TEXT NOT NULL,
       task_id      INTEGER REFERENCES tasks (id) ON DELETE CASCADE,
       ref_url      TEXT,
       at           TEXT NOT NULL,
       state        TEXT NOT NULL DEFAULT 'pending' CHECK (state IN ('pending', 'delivered', 'dropped')),
       session      TEXT,
       delivered_at TEXT
     );
     CREATE INDEX wakes_pending ON wakes (agent) WHERE state = 'pending';
     CREATE TABLE pawn_reports (
       id        INTEGER PRIMARY KEY,
       task_id   INTEGER NOT NULL REFERENCES tasks (id) ON DELETE CASCADE,
       launch_id INTEGER NOT NULL UNIQUE REFERENCES events (id) ON DELETE CASCADE,
       session   TEXT NOT NULL,
       reads     INTEGER NOT NULL DEFAULT 0,
       last_read TEXT,
       outcome   TEXT CHECK (outcome IN ('pr', 'blocked', 'replan', 'drop', 'silent', 'unknown')),
       event_id  INTEGER REFERENCES events (id) ON DELETE SET NULL
     );",
    // v6 → v7: the outcome of a pass replaces its attention flag. The table is rebuilt: a column
    // with a check cannot be dropped. An old pass counts as `work`, except the ones that the engine
    // closed for a session without a pass.
    "CREATE TABLE passes_v7 (
       id        INTEGER PRIMARY KEY,
       agent     TEXT NOT NULL,
       at        TEXT NOT NULL,
       summary   TEXT NOT NULL,
       session   TEXT,
       outcome   TEXT CHECK (outcome IN ('work', 'quiet', 'silent', 'failed'))
     );
     INSERT INTO passes_v7 (id, agent, at, summary, session, outcome)
       SELECT id, agent, at, summary, session,
         CASE WHEN summary LIKE '%exit code 0, no summary published.' THEN 'silent'
              WHEN summary LIKE '%no summary published.' THEN 'failed'
              WHEN summary LIKE 'Launch failed: %' THEN 'failed'
              ELSE 'work' END
       FROM passes;
     DROP TABLE passes;
     ALTER TABLE passes_v7 RENAME TO passes;
     CREATE UNIQUE INDEX passes_session ON passes (session) WHERE session IS NOT NULL;
     CREATE INDEX passes_at ON passes (at);",
    // v7 → v8: the optional detail of a question, the context that its line does not hold.
    "ALTER TABLE questions ADD COLUMN detail TEXT NOT NULL DEFAULT '';",
    // v8 → v9: the passes that the engine ended `failed`, and the deliveries of a wake to such
    // sessions.
    "ALTER TABLE passes ADD COLUMN engine_failed INTEGER NOT NULL DEFAULT 0;
     ALTER TABLE wakes ADD COLUMN attempts INTEGER NOT NULL DEFAULT 0;",
    // v9 → v10: the reviews of the review pawns, and the date the watch first read a head sha.
    "CREATE TABLE reviews (
       id          INTEGER PRIMARY KEY,
       pr_key      TEXT NOT NULL,
       sha         TEXT NOT NULL,
       task_id     INTEGER REFERENCES tasks (id) ON DELETE SET NULL,
       session     TEXT,
       attempts    INTEGER NOT NULL DEFAULT 1,
       launched_at TEXT NOT NULL,
       ended_at    TEXT,
       verdict     TEXT CHECK (verdict IN ('ok', 'gaps', 'failed')),
       reason      TEXT NOT NULL DEFAULT '',
       detail      TEXT NOT NULL DEFAULT '',
       UNIQUE (pr_key, sha)
     );
     ALTER TABLE prs ADD COLUMN sha_at TEXT NOT NULL DEFAULT '';",
    // v10 → v11: the skipper mode of an epic. Every task starts automatic.
    "ALTER TABLE tasks ADD COLUMN skipper_mode TEXT NOT NULL DEFAULT 'auto'
       CHECK (skipper_mode IN ('auto', 'manual'));",
    // v11 → v12: a to-do may stand alone, on no task and no URL (`csb todo add --no-task`).
    // SQLite drops a CHECK only by rebuilding the table.
    "CREATE TABLE todos_new (
       id           INTEGER PRIMARY KEY,
       task_id      INTEGER REFERENCES tasks (id) ON DELETE CASCADE,
       ref_url      TEXT CHECK (ref_url IS NULL OR ref_url LIKE 'https://%' OR ref_url LIKE 'http://%'),
       author       TEXT NOT NULL,
       kind         TEXT NOT NULL,
       title        TEXT NOT NULL,
       target       TEXT NOT NULL DEFAULT '',
       body         TEXT NOT NULL,
       wants_result INTEGER NOT NULL DEFAULT 0 CHECK (wants_result IN (0, 1)),
       state        TEXT NOT NULL DEFAULT 'open',
       created_at   TEXT NOT NULL,
       result       TEXT NOT NULL DEFAULT '',
       closed_by    TEXT,
       closed_at    TEXT
     );
     INSERT INTO todos_new (id, task_id, ref_url, author, kind, title, target, body, wants_result,
       state, created_at, result, closed_by, closed_at)
       SELECT id, task_id, ref_url, author, kind, title, target, body, wants_result,
         state, created_at, result, closed_by, closed_at FROM todos;
     DROP TABLE todos;
     ALTER TABLE todos_new RENAME TO todos;
     CREATE INDEX todos_state ON todos (state);",
    // v12 → v13: the declines of a signal or a family, and the task that a follow-up follows.
    "CREATE TABLE signal_declines (
       key    TEXT PRIMARY KEY,
       at     TEXT NOT NULL,
       author TEXT NOT NULL
     );
     ALTER TABLE tasks ADD COLUMN follows INTEGER REFERENCES tasks (id);
     CREATE UNIQUE INDEX tasks_follows ON tasks (follows) WHERE follows IS NOT NULL;",
    // v13 → v14: the tick that delivered or dropped a wake, and the reason of a drop or a failure.
    "ALTER TABLE wakes ADD COLUMN tick_at TEXT;
     ALTER TABLE wakes ADD COLUMN reason TEXT NOT NULL DEFAULT '';
     UPDATE wakes SET tick_at = delivered_at WHERE state = 'delivered';",
    // v14 → v15: the date the operator asked to close an epic. No epic starts in the closing phase.
    "ALTER TABLE tasks ADD COLUMN closing_at TEXT;",
    // v15 → v16: the count of the declines of a key. A row that exists was declined once.
    "ALTER TABLE signal_declines ADD COLUMN count INTEGER NOT NULL DEFAULT 1;",
    // v16 → v17: the schedules, and the schedule of a `scheduled` wake. The schedules of the
    // declared collect sources are written after this step (`seed_collectors`).
    "CREATE TABLE schedules (
       id            INTEGER PRIMARY KEY,
       target_kind   TEXT NOT NULL CHECK (target_kind IN ('resident', 'skipper', 'collector', 'job')),
       target        TEXT NOT NULL,
       cron          TEXT,
       at            TEXT,
       enabled       INTEGER NOT NULL DEFAULT 1 CHECK (enabled IN (0, 1)),
       reason        TEXT NOT NULL DEFAULT '',
       author        TEXT NOT NULL,
       created_at    TEXT NOT NULL,
       last_fired_at TEXT,
       last_result   TEXT CHECK (last_result IN ('fired', 'kept', 'failed', 'skipped')),
       last_detail   TEXT NOT NULL DEFAULT '',
       CHECK ((cron IS NULL) <> (at IS NULL))
     );
     ALTER TABLE wakes ADD COLUMN schedule_id INTEGER;",
    // v17 → v18: what the view "PRs" shows. The next watch fills these columns.
    "ALTER TABLE prs ADD COLUMN title TEXT NOT NULL DEFAULT '';
     ALTER TABLE prs ADD COLUMN review TEXT NOT NULL DEFAULT 'none'
       CHECK (review IN ('none', 'approved', 'changes_requested'));
     ALTER TABLE prs ADD COLUMN open_threads INTEGER NOT NULL DEFAULT 0;
     ALTER TABLE prs ADD COLUMN merged_at TEXT;",
    // v18 → v19: the holds that the operator lifted (interval, checks). No wake from before has one.
    "ALTER TABLE wakes ADD COLUMN skip_interval INTEGER NOT NULL DEFAULT 0;
     ALTER TABLE wakes ADD COLUMN skip_checks INTEGER NOT NULL DEFAULT 0;",
    // v19 → v20: the start of the rule of a schedule, after an edit or an enabling. NULL: none yet.
    "ALTER TABLE schedules ADD COLUMN start_at TEXT;",
    // v20 → v21: the model that a schedule names, and its copy on the wake. NULL: the one of the agent.
    "ALTER TABLE schedules ADD COLUMN model TEXT;
     ALTER TABLE wakes ADD COLUMN model TEXT;",
    // v21 → v22: the signal or the family of a question (`csb ask --signal`), enough without a task and
    // without a URL. SQLite drops a CHECK only by rebuilding the table.
    "CREATE TABLE questions_new (
       id            INTEGER PRIMARY KEY,
       task_id       INTEGER REFERENCES tasks (id) ON DELETE CASCADE,
       ref_url       TEXT CHECK (ref_url IS NULL OR ref_url LIKE 'https://%' OR ref_url LIKE 'http://%'),
       author        TEXT NOT NULL,
       question      TEXT NOT NULL,
       options       TEXT NOT NULL DEFAULT '[]',
       recommended   INTEGER,
       state         TEXT NOT NULL DEFAULT 'open'
                     CHECK (state IN ('open', 'answered', 'handled', 'withdrawn')),
       asked_at      TEXT NOT NULL,
       answer        TEXT,
       answer_option INTEGER,
       answered_by   TEXT,
       answered_at   TEXT,
       handled_by    TEXT,
       handled_at    TEXT,
       todo_id       INTEGER REFERENCES todos (id),
       detail        TEXT NOT NULL DEFAULT '',
       signal        TEXT,
       CHECK (task_id IS NOT NULL OR ref_url IS NOT NULL OR signal IS NOT NULL)
     );
     INSERT INTO questions_new (id, task_id, ref_url, author, question, options, recommended,
       state, asked_at, answer, answer_option, answered_by, answered_at, handled_by, handled_at,
       todo_id, detail)
       SELECT id, task_id, ref_url, author, question, options, recommended,
       state, asked_at, answer, answer_option, answered_by, answered_at, handled_by, handled_at,
       todo_id, detail FROM questions;
     DROP TABLE questions;
     ALTER TABLE questions_new RENAME TO questions;
     CREATE INDEX questions_state ON questions (state);",
];

pub const STATES: [&str; 7] = [
    "proposed",
    "ready",
    "in-progress",
    "in-review",
    "merged",
    "ignored",
    "paused",
];
pub const CLOSED: [&str; 2] = ["merged", "ignored"];
/// Paused state: neither open nor closed. The task stays silent until it resumes.
pub const PAUSED: &str = "paused";
/// Open states a resumed task returns to; `ignored` or an unknown state gives `proposed`.
const RESUMABLE: [&str; 4] = ["proposed", "ready", "in-progress", "in-review"];
/// Skipper mode of an automatic epic: the engine launches its skipper and its pawns.
pub const MODE_AUTO: &str = "auto";
/// Skipper mode of a manual epic: the engine launches neither its skipper nor its pawns.
pub const MODE_MANUAL: &str = "manual";
/// Skipper modes of an epic, the default first. Same list on the page: `SKIPPER_MODES` of
/// `web/app.js`.
pub const SKIPPER_MODES: [&str; 2] = [MODE_AUTO, MODE_MANUAL];
/// Refusal reasons of an `ignored` task (`closed_reason`, empty without a reason). Checked here, not by
/// a `CHECK`: one more reason needs no migration.
pub const CLOSED_REASONS: [&str; 7] = [
    "duplicate",
    "too-complex",
    "too-big",
    "out-of-scope",
    "wrong",
    "no-value",
    "other",
];
/// Agent of the epics and their subtasks.
pub const SKIPPER: &str = "skipper";
pub const ORIGIN_OPERATOR: &str = "operator";
pub const ORIGIN_AGENT: &str = "agent";
pub const VALIDATE_OPTION: &str = "✅ Approve";
pub const COMPLEXITIES: [&str; 3] = ["easy", "not-easy", "forbidden"];
/// Event kinds that only the engine writes: `csb event --kind` refuses them.
pub const ENGINE_KINDS: [&str; 11] = [
    "state", "created", "question", "answer", "health", "outcome", "todo", "edit", "watch",
    "report", "verdict",
];
/// Text fields traced by an `edit` event, in the order of the sections of a task: column, label.
/// Same list on the page: `EDIT_FIELDS` of `web/app.js`.
pub const TRACED: [(&str, &str); 13] = [
    ("title", "Title"),
    ("summary", "Summary"),
    ("status", "Status"),
    ("source", "Source"),
    ("facts", "Facts"),
    ("expected", "Expected"),
    ("limits", "Limits"),
    ("out_of_scope", "Out of scope"),
    ("ranking", "Ranking"),
    ("follow_up", "Follow-up"),
    ("complexity_reason", "Complexity reason"),
    ("pr_url", "PR"),
    ("emoji", "Emoji"),
];

/// Columns a write can touch. The column names of a query come from here.
const WRITABLE: [&str; 29] = [
    "fingerprint",
    "title",
    "state",
    "investigation",
    "agent",
    "complexity",
    "complexity_icon",
    "complexity_reason",
    "summary",
    "status",
    "pr_url",
    "source",
    "facts",
    "expected",
    "limits",
    "out_of_scope",
    "ranking",
    "follow_up",
    "gh_issue",
    "updated_at",
    "parent_id",
    "emoji",
    "origin",
    "paused_at",
    "paused_from",
    "closed_reason",
    "repo",
    "follows",
    "closing_at",
];

const TASK_SELECT: &str =
    "SELECT id, fingerprint, title, state, investigation, agent, complexity, \
    complexity_icon, complexity_reason, summary, status, pr_url, source, facts, expected, limits, \
    out_of_scope, ranking, follow_up, gh_issue, created_at, updated_at, parent_id, emoji, origin, \
    paused_at, paused_from, closed_reason, repo, skipper_mode, follows, closing_at, \
    (SELECT f.id FROM tasks f WHERE f.follows = tasks.id) FROM tasks";

#[derive(Serialize, Clone, Debug)]
pub struct Task {
    pub id: i64,
    pub fingerprint: String,
    pub title: String,
    pub state: String,
    pub investigation: bool,
    pub agent: String,
    pub complexity: String,
    pub complexity_icon: String,
    pub complexity_reason: String,
    pub summary: String,
    pub status: String,
    pub pr_url: Option<String>,
    pub source: String,
    pub facts: String,
    pub expected: String,
    pub limits: String,
    pub out_of_scope: String,
    pub ranking: String,
    pub follow_up: String,
    pub gh_issue: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    /// Epic of which the task is a subtask.
    pub parent_id: Option<i64>,
    /// Emoji of an epic (empty for the other tasks).
    pub emoji: String,
    pub origin: String,
    /// Date of the pause (`paused`), `None` outside a pause.
    pub paused_at: Option<String>,
    /// State before the pause.
    pub paused_from: Option<String>,
    /// Refusal reason of an `ignored` task (`CLOSED_REASONS`), empty otherwise.
    pub closed_reason: String,
    /// Repo of the pawn: key of the repo registry (`repos`), empty for the default repo.
    pub repo: String,
    /// Skipper mode of an epic (`SKIPPER_MODES`); `auto` for any other task.
    pub skipper_mode: String,
    /// Closed task that this task follows (`csb add --follows`): its earlier try.
    pub follows: Option<i64>,
    /// Date the operator asked to close an epic (`csb epic close`), `None` outside the closing
    /// phase.
    pub closing_at: Option<String>,
    /// Task that follows this one, its next try.
    pub followed_by: Option<i64>,
}

impl Task {
    fn from_row(r: &Row) -> rusqlite::Result<Task> {
        Ok(Task {
            id: r.get(0)?,
            fingerprint: r.get(1)?,
            title: r.get(2)?,
            state: r.get(3)?,
            investigation: r.get::<_, i64>(4)? != 0,
            agent: r.get(5)?,
            complexity: r.get(6)?,
            complexity_icon: r.get(7)?,
            complexity_reason: r.get(8)?,
            summary: r.get(9)?,
            status: r.get(10)?,
            pr_url: r.get(11)?,
            source: r.get(12)?,
            facts: r.get(13)?,
            expected: r.get(14)?,
            limits: r.get(15)?,
            out_of_scope: r.get(16)?,
            ranking: r.get(17)?,
            follow_up: r.get(18)?,
            gh_issue: r.get(19)?,
            created_at: r.get(20)?,
            updated_at: r.get(21)?,
            parent_id: r.get(22)?,
            emoji: r.get(23)?,
            origin: r.get(24)?,
            paused_at: r.get(25)?,
            paused_from: r.get(26)?,
            closed_reason: r.get(27)?,
            repo: r.get(28)?,
            skipper_mode: r.get(29)?,
            follows: r.get(30)?,
            closing_at: r.get(31)?,
            followed_by: r.get(32)?,
        })
    }

    /// An epic: task of the agent `skipper` without a parent.
    pub fn is_epic(&self) -> bool {
        self.agent == SKIPPER && self.parent_id.is_none()
    }

    /// A manual epic: the engine launches neither its skipper nor its pawns. The only place that
    /// compares the mode with a value.
    pub fn is_manual(&self) -> bool {
        self.is_epic() && self.skipper_mode == MODE_MANUAL
    }

    pub fn plan_validated(&self) -> bool {
        self.is_epic() && !self.is_closed() && !self.is_paused() && self.state != "proposed"
    }

    pub fn is_closed(&self) -> bool {
        CLOSED.contains(&self.state.as_str())
    }

    pub fn is_paused(&self) -> bool {
        self.state == PAUSED
    }

    /// Return state of a paused task: its previous state if it was open, otherwise `proposed`.
    pub fn resume_state(&self) -> &str {
        match self.paused_from.as_deref() {
            Some(s) if RESUMABLE.contains(&s) => s,
            _ => "proposed",
        }
    }

    /// State that decides the plan of an epic and the go-ahead of a task: the state before the
    /// pause for a paused task.
    fn plan_state(&self) -> &str {
        if self.is_paused() {
            self.resume_state()
        } else {
            &self.state
        }
    }
}

#[derive(Serialize, Clone, Debug)]
pub struct Event {
    pub id: i64,
    pub task_id: i64,
    pub at: String,
    pub author: String,
    pub kind: String,
    pub body: String,
    pub source_ref: Option<String>,
    /// Old value of each field that an `edit` event changed (column → text). Absent otherwise.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub before: Option<serde_json::Value>,
}

impl Event {
    fn from_row(r: &Row) -> rusqlite::Result<Event> {
        let before: Option<String> = r.get(7)?;
        Ok(Event {
            id: r.get(0)?,
            task_id: r.get(1)?,
            at: r.get(2)?,
            author: r.get(3)?,
            kind: r.get(4)?,
            body: r.get(5)?,
            source_ref: r.get(6)?,
            // A value that is not JSON (written by hand) stays readable as text.
            before: before
                .map(|b| serde_json::from_str(&b).unwrap_or(serde_json::Value::String(b))),
        })
    }
}

/// Fields to write, column by column. A column outside `WRITABLE` is refused.
#[derive(Default, Debug, Clone)]
pub struct Fields(Vec<(&'static str, Value)>);

impl Fields {
    fn put(&mut self, col: &'static str, v: Value) {
        assert!(WRITABLE.contains(&col), "column not writable: {col}");
        self.0.retain(|(c, _)| *c != col);
        self.0.push((col, v));
    }
    pub fn set(&mut self, col: &'static str, v: impl Into<String>) {
        self.put(col, Value::Text(v.into()));
    }
    pub fn set_opt(&mut self, col: &'static str, v: Option<String>) {
        self.put(col, v.map(Value::Text).unwrap_or(Value::Null));
    }
    pub fn set_int(&mut self, col: &'static str, v: i64) {
        self.put(col, Value::Integer(v));
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    pub fn text(&self, col: &str) -> Option<&str> {
        self.0
            .iter()
            .find(|(c, _)| *c == col)
            .and_then(|(_, v)| match v {
                Value::Text(s) => Some(s.as_str()),
                _ => None,
            })
    }
    pub fn int(&self, col: &str) -> Option<i64> {
        self.0
            .iter()
            .find(|(c, _)| *c == col)
            .and_then(|(_, v)| match v {
                Value::Integer(n) => Some(*n),
                _ => None,
            })
    }
    fn has(&self, col: &str) -> bool {
        self.0.iter().any(|(c, _)| *c == col)
    }
}

pub fn now() -> String {
    chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string()
}

/// Opens the database, creates or migrates it if needed. A new database has mode 0600. A database
/// with a more recent schema is refused before any write.
pub fn open(path: &Path) -> Result<Connection> {
    create_private(path);
    let mut conn = Connection::open(path)
        .map_err(|e| AppError::usage(format!("opening {}: {e}", path.display())))?;
    conn.busy_timeout(Duration::from_secs(30))?;
    check_readable(&conn, path)?;
    let mode: String = conn.pragma_update_and_check(None, "journal_mode", "WAL", |r| r.get(0))?;
    if !mode.eq_ignore_ascii_case("wal") {
        return Err(AppError::usage(format!(
            "journal_mode WAL refused ({mode})"
        )));
    }
    conn.pragma_update(None, "foreign_keys", "OFF")?;
    migrate(&mut conn, path)?;
    conn.pragma_update(None, "foreign_keys", "ON")?;
    Ok(conn)
}

/// Creates the file of a new database with mode 0600: SQLite gives the same mode to its `-wal` and
/// `-shm` files. An existing file keeps its mode. `Connection::open` reports any problem.
fn create_private(path: &Path) {
    if path != Path::new(":memory:") {
        let _ = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(path);
    }
}

fn user_version(conn: &Connection) -> Result<i64> {
    Ok(conn.query_row("PRAGMA user_version", [], |r| r.get(0))?)
}

/// Refuses, without writing anything, a database with a schema more recent than this csb.
fn check_readable(conn: &Connection, path: &Path) -> Result<()> {
    let v = user_version(conn)?;
    if v > SCHEMA_VERSION {
        return Err(AppError::usage(format!(
            "{} has schema v{v}, this csb knows v{SCHEMA_VERSION}",
            path.display()
        )));
    }
    Ok(())
}

fn migrate(conn: &mut Connection, path: &Path) -> Result<()> {
    loop {
        let v = user_version(conn)?;
        if v > SCHEMA_VERSION {
            return Err(AppError::usage(format!(
                "{} has schema v{v}, this csb knows v{SCHEMA_VERSION}",
                path.display()
            )));
        }
        if v == SCHEMA_VERSION {
            return Ok(());
        }
        write(conn, |tx| {
            // Another process may have migrated in the meantime: read again under the lock.
            let now_v = user_version(tx)?;
            if now_v == 0 {
                tx.execute_batch(SCHEMA)?;
            } else if now_v == v {
                let step = MIGRATIONS
                    .get((v - 1) as usize)
                    .ok_or_else(|| AppError::usage(format!("migration v{v} missing")))?;
                tx.execute_batch(step)?;
                if v == 16 {
                    seed_collectors(tx, path, crate::schedules::MIGRATION_REASON)?;
                }
                tx.pragma_update(None, "user_version", v + 1)?;
            }
            Ok(())
        })?;
    }
}

/// One disabled schedule per collect source declared under the root of the database, at the time
/// of the collect timer. No other schedule. For the step v16 → v17 and for `csb init` on a new
/// database. A database outside a root (in memory) declares no source.
pub fn seed_collectors(tx: &Connection, path: &Path, reason: &str) -> Result<()> {
    let Some(root) = path.parent().filter(|p| !p.as_os_str().is_empty()) else {
        return Ok(());
    };
    let paths = crate::config::Paths::new(Some(root.to_path_buf()));
    for source in crate::collect::declared(&paths).unwrap_or_default() {
        tx.execute(
            "INSERT INTO schedules (target_kind, target, cron, enabled, reason, author, created_at) \
             VALUES ('collector', ?1, ?2, 0, ?3, 'cli', ?4)",
            params![
                source,
                crate::schedules::MIGRATION_CRON,
                reason,
                now()
            ],
        )?;
    }
    Ok(())
}

/// Runs `f` in a `BEGIN IMMEDIATE` transaction, committed if `f` succeeds.
pub fn write<T>(conn: &mut Connection, f: impl FnOnce(&Transaction) -> Result<T>) -> Result<T> {
    let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let out = f(&tx)?;
    tx.commit()?;
    Ok(out)
}

pub fn get(conn: &Connection, id: i64) -> Result<Option<Task>> {
    let sql = format!("{TASK_SELECT} WHERE id = ?1");
    Ok(conn.query_row(&sql, [id], Task::from_row).optional()?)
}

pub fn find(conn: &Connection, fingerprint: &str) -> Result<Option<Task>> {
    let sql = format!("{TASK_SELECT} WHERE fingerprint = ?1");
    Ok(conn
        .query_row(&sql, [fingerprint], Task::from_row)
        .optional()?)
}

/// Finds a task by id, otherwise by fingerprint.
pub fn resolve(conn: &Connection, reference: &str) -> Result<Task> {
    if let Ok(id) = reference.parse::<i64>() {
        if let Some(t) = get(conn, id)? {
            return Ok(t);
        }
    }
    find(conn, reference)?
        .ok_or_else(|| AppError::not_found(format!("task not found: {reference}")))
}

fn check_enum(fields: &Fields, col: &str, allowed: &[&str]) -> Result<()> {
    match fields.text(col) {
        Some(v) if !allowed.contains(&v) => Err(AppError::usage(format!(
            "unknown {col}: {v} (expected: {})",
            allowed.join(", ")
        ))),
        _ => Ok(()),
    }
}

fn check_url(fields: &Fields, col: &str) -> Result<()> {
    match fields.text(col) {
        Some(u)
            if !(u.starts_with("https://") || u.starts_with("http://"))
                || u.contains(char::is_whitespace) =>
        {
            Err(AppError::usage(format!(
                "{col} must be an http(s) URL without spaces"
            )))
        }
        _ => Ok(()),
    }
}

/// Agent of a task: `skipper`, or a `creates_tasks` resident of the registry.
fn check_task_agent(fields: &Fields) -> Result<()> {
    match fields.text("agent") {
        Some(v) if v != SKIPPER && !residents::get().task_agents().contains(&v) => {
            Err(AppError::usage(format!(
                "unknown agent: {v} (expected: {}, {SKIPPER})",
                residents::get().task_agents().join(", ")
            )))
        }
        _ => Ok(()),
    }
}

fn validate(fields: &Fields) -> Result<()> {
    check_enum(fields, "state", &STATES)?;
    check_task_agent(fields)?;
    if let Some(r) = fields.text("closed_reason") {
        if !r.is_empty() && !CLOSED_REASONS.contains(&r) {
            return Err(AppError::usage(format!(
                "unknown closed_reason: {r} (expected: {}, or empty)",
                CLOSED_REASONS.join(", ")
            )));
        }
    }
    check_enum(fields, "complexity", &COMPLEXITIES)?;
    check_url(fields, "pr_url")?;
    check_url(fields, "gh_issue")?;
    if let Some(t) = fields.text("title") {
        if t.trim().is_empty() {
            return Err(AppError::usage("empty title"));
        }
    }
    Ok(())
}

/// Outside `easy`, the complexity icon is required.
pub fn check_complexity(complexity: &str, icon: &str) -> Result<()> {
    if complexity != "easy" && icon.trim().is_empty() {
        return Err(AppError::usage(format!(
            "{complexity} needs --icon (an emoji that says why) and --reason (one line)"
        )));
    }
    Ok(())
}

/// Emoji of an epic: 1 to 8 characters, without spaces or ASCII characters.
pub fn check_emoji(emoji: &str) -> Result<()> {
    let n = emoji.chars().count();
    if n == 0 || n > 8 || emoji.chars().any(|c| c.is_ascii() || c.is_whitespace()) {
        return Err(AppError::usage(format!(
            "invalid emoji: '{emoji}' (1 to 8 characters, without letters or spaces)"
        )));
    }
    Ok(())
}

/// What decides the place of a task in the epic tree.
struct TreeSlot<'a> {
    id: Option<i64>,
    agent: &'a str,
    state: &'a str,
    parent_id: Option<i64>,
    emoji: &'a str,
}

/// Epic rules: the parent of a subtask is an epic, the emoji (optional) belongs to
/// the epic and no other open epic has it, a task that has subtasks stays an epic.
fn check_tree(tx: &Connection, slot: &TreeSlot) -> Result<()> {
    if let Some(p) = slot.parent_id {
        let parent =
            get(tx, p)?.ok_or_else(|| AppError::not_found(format!("epic not found: {p}")))?;
        if Some(p) == slot.id || !parent.is_epic() {
            return Err(AppError::usage(format!(
                "parent {p} is not an epic (task of the agent skipper without a parent)"
            )));
        }
        if !slot.emoji.is_empty() {
            return Err(AppError::usage(
                "a subtask has no emoji: it takes the emoji of its epic",
            ));
        }
    } else if slot.agent == SKIPPER && !slot.emoji.is_empty() {
        check_emoji(slot.emoji)?;
        if !CLOSED.contains(&slot.state) {
            let sql = format!(
                "{TASK_SELECT} WHERE agent = ?1 AND parent_id IS NULL AND emoji = ?2 \
                 AND state NOT IN ('merged', 'ignored') AND id IS NOT ?3 LIMIT 1"
            );
            let other = tx
                .query_row(&sql, params![SKIPPER, slot.emoji, slot.id], Task::from_row)
                .optional()?;
            if let Some(o) = other {
                return Err(AppError::duplicate(format!(
                    "duplicate: the emoji {} is already used by the open epic {} ({})",
                    slot.emoji, o.id, o.title
                )));
            }
        }
    } else if slot.agent != SKIPPER && !slot.emoji.is_empty() {
        return Err(AppError::usage(
            "--emoji is for epics only (agent skipper, without a parent)",
        ));
    }
    if let Some(id) = slot.id {
        let children: i64 = tx.query_row(
            "SELECT count(*) FROM tasks WHERE parent_id = ?1",
            [id],
            |r| r.get(0),
        )?;
        if children > 0 && (slot.agent != SKIPPER || slot.parent_id.is_some()) {
            return Err(AppError::usage(format!(
                "task {id} has {children} subtask(s): it stays an epic"
            )));
        }
    }
    Ok(())
}

/// Repo of a task (`repo`): a key of the repo registry, written empty for the default
/// repo. An epic has no repo: each subtask has its own. A guest repo accepts
/// only the work the operator asks for: a task the operator writes, or a subtask of one
/// of the operator's epics written by the skipper of that epic (code 4 otherwise). Without `repo` in the fields,
/// nothing to check.
fn check_repo(
    tx: &Connection,
    fields: &mut Fields,
    author: &str,
    agent: &str,
    parent_id: Option<i64>,
) -> Result<()> {
    let Some(asked) = fields.text("repo").map(str::to_string) else {
        return Ok(());
    };
    let reg = repos::get();
    let (_, repo) = reg.resolve(&asked)?;
    let key = reg.normalize(&asked).to_string();
    fields.set("repo", key.clone());
    if key.is_empty() {
        return Ok(());
    }
    if agent == SKIPPER && parent_id.is_none() {
        return Err(AppError::usage(
            "an epic has no repo: each subtask has its own (--repo)",
        ));
    }
    if !repo.is_guest() || OPERATOR_AUTHORS.contains(&author) {
        return Ok(());
    }
    if let Some(p) = parent_id {
        let operator_epic = get(tx, p)?.is_some_and(|e| e.origin == ORIGIN_OPERATOR);
        if operator_epic && skipper_epic(author) == Some(p) {
            return Ok(());
        }
    }
    Err(AppError {
        code: crate::EXIT_GUEST,
        message: format!(
            "guest repo refused: {key} ({}) is off limits. {author} puts no task there. Only \
             the operator asks for work there: a task the operator creates, or a subtask of one of \
             the operator's epics, created by its skipper. An agent proposes nothing there: ask the \
             operator a question if the need is real.",
            repo.github()
        ),
    })
}

pub enum AddError {
    Duplicate(Box<Task>),
    Other(AppError),
}

impl From<AppError> for AddError {
    fn from(e: AppError) -> Self {
        AddError::Other(e)
    }
}

impl From<rusqlite::Error> for AddError {
    fn from(e: rusqlite::Error) -> Self {
        AddError::Other(e.into())
    }
}

/// Creates a task. The duplicate search and the insert are in the same transaction.
pub fn add_task(
    conn: &mut Connection,
    fields: Fields,
    author: &str,
) -> std::result::Result<i64, AddError> {
    add_task_with(conn, fields, author, None)
}

/// Event written with the task, in the same transaction: kind, body, author.
pub type FirstEvent<'a> = (&'a str, &'a str, &'a str);

/// Creates a task and, in the same transaction, an optional first event.
pub fn add_task_with(
    conn: &mut Connection,
    fields: Fields,
    author: &str,
    extra: Option<FirstEvent>,
) -> std::result::Result<i64, AddError> {
    insert_task(conn, fields, author, extra, false, MODE_AUTO)
}

/// Longest chain of tries that the engine walks: a guard, never reached by the rules.
const CHAIN_MAX: usize = 100;

/// The last task of the chain of tries that starts at `t`: `t` itself without a follow-up.
pub fn chain_end(conn: &Connection, t: Task) -> Result<Task> {
    let mut t = t;
    for _ in 0..CHAIN_MAX {
        match t.followed_by.map(|n| get(conn, n)).transpose()?.flatten() {
            Some(next) => t = next,
            None => break,
        }
    }
    Ok(t)
}

/// The first task of the chain of tries that ends at `t`, and the rank of `t` in it (1 for the
/// first task).
fn chain_start(conn: &Connection, t: &Task) -> Result<(Task, i64)> {
    let mut first = t.clone();
    let mut rank = 1;
    for _ in 0..CHAIN_MAX {
        match first.follows.map(|p| get(conn, p)).transpose()?.flatten() {
            Some(prev) => {
                first = prev;
                rank += 1;
            }
            None => break,
        }
    }
    Ok((first, rank))
}

/// Authors of `csb add --follows`: the arbiter of the residents and the operator.
fn check_follow_author(author: &str) -> Result<()> {
    let residents = residents::get();
    if is_operator(author) || residents.is_arbiter(author) {
        return Ok(());
    }
    let mut valid: Vec<String> = residents
        .residents
        .iter()
        .filter(|r| residents.is_arbiter(&r.id))
        .map(|r| r.id.clone())
        .collect();
    valid.extend(OPERATOR_AUTHORS.map(String::from));
    Err(crate::refused(
        "add --follows: author (the arbiter or the operator)",
        author,
        &valid,
    ))
}

/// Creates a follow-up task: a new simple task after the closed simple task `reference` (`merged`
/// or `ignored`), which does not change. The engine sets the fingerprint: the fingerprint of the
/// first task of the chain, `#`, the rank of the new task. Without an agent, the new task takes
/// the agent of the followed task. Code 2 for another author, a fingerprint or a parent given, an
/// epic, a subtask or an open task; code 3 when the task already has a follow-up.
pub fn add_follow_up(
    conn: &mut Connection,
    reference: &str,
    mut fields: Fields,
    author: &str,
) -> std::result::Result<i64, AddError> {
    check_follow_author(author)?;
    if fields.has("fingerprint") {
        return Err(AppError::usage(
            "add --follows: the engine sets the fingerprint of a follow-up; remove --fingerprint",
        )
        .into());
    }
    if fields.has("parent_id") {
        return Err(
            AppError::usage("add --follows: a subtask of an epic is not a follow-up").into(),
        );
    }
    let t = resolve(conn, reference)?;
    if t.is_epic() || t.parent_id.is_some() {
        return Err(AppError::usage(format!(
            "add --follows: task {} is an epic or a subtask: only a simple task is followed",
            t.id
        ))
        .into());
    }
    if !t.is_closed() {
        return Err(AppError::usage(format!(
            "add --follows: task {} is {}: only a closed task ({}) is followed",
            t.id,
            t.state,
            CLOSED.join(" or ")
        ))
        .into());
    }
    if let Some(n) = t.followed_by {
        return Err(already_followed(t.id, n).into());
    }
    let (first, rank) = chain_start(conn, &t)?;
    fields.set("fingerprint", format!("{}#{}", first.fingerprint, rank + 1));
    if !fields.has("agent") {
        fields.set("agent", t.agent.clone());
    }
    fields.set_int("follows", t.id);
    add_task(conn, fields, author)
}

/// Date of the last `state` event that moved the task to `state` (first line `… → <state>`); its
/// creation date without such an event (a task created in that state).
pub fn entered_at(conn: &Connection, t: &Task, state: &str) -> Result<String> {
    let mut stmt = conn.prepare(
        "SELECT at, body FROM events WHERE task_id = ?1 AND kind = 'state' ORDER BY at DESC, id DESC",
    )?;
    let rows = stmt.query_map([t.id], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
    })?;
    let end = format!(" → {state}");
    for row in rows {
        let (at, body) = row?;
        if body
            .lines()
            .next()
            .is_some_and(|l| l.trim_end().ends_with(&end))
        {
            return Ok(at);
        }
    }
    Ok(t.created_at.clone())
}

/// The earlier try of a follow-up task: the task it follows, its outcome (`merged` or `ignored`)
/// with the date, and its PR.
#[derive(Serialize, Clone, Debug)]
pub struct EarlierTry {
    pub id: i64,
    pub title: String,
    pub state: String,
    /// Date of the close of the earlier try.
    pub at: String,
    pub pr_url: Option<String>,
}

/// The earlier try of `t`, none when `t` follows nothing.
pub fn earlier_try(conn: &Connection, t: &Task) -> Result<Option<EarlierTry>> {
    let Some(prev) = t.follows.map(|p| get(conn, p)).transpose()?.flatten() else {
        return Ok(None);
    };
    let at = entered_at(conn, &prev, &prev.state)?;
    Ok(Some(EarlierTry {
        id: prev.id,
        title: prev.title,
        state: prev.state,
        at,
        pr_url: prev.pr_url,
    }))
}

fn already_followed(id: i64, next: i64) -> AppError {
    AppError::duplicate(format!(
        "task {id} already has a follow-up: task {next}; follow task {next} once it is closed"
    ))
}

/// The creation of `add_task_with`. `by_operator` (a task of the "New task" form) adds two rules
/// in the transaction of the insert: a PR URL that a task already carries is a duplicate, and a
/// task that is not `proposed` records a `note` wake event. `skipper_mode`: the mode of a new epic
/// (`SKIPPER_MODES`), set before the wake of the creation is recorded.
fn insert_task(
    conn: &mut Connection,
    mut fields: Fields,
    author: &str,
    extra: Option<FirstEvent>,
    by_operator: bool,
    skipper_mode: &str,
) -> std::result::Result<i64, AddError> {
    let fingerprint = fields
        .text("fingerprint")
        .and_then(|e| e.lines().map(str::trim).find(|l| !l.is_empty()))
        .map(str::to_string);
    let Some(fingerprint) = fingerprint else {
        return Err(
            AppError::usage("add needs --fingerprint (or the ## Fingerprint section)").into(),
        );
    };
    fields.set("fingerprint", fingerprint.clone());
    if fields.has("parent_id") && !fields.has("agent") {
        fields.set("agent", SKIPPER);
    }
    if fields.text("agent") == Some(SKIPPER) && !fields.has("parent_id") && !fields.has("origin") {
        fields.set("origin", ORIGIN_AGENT);
    }
    for required in ["title", "agent"] {
        if fields.text(required).is_none_or(|v| v.trim().is_empty()) {
            return Err(AppError::usage(format!("add needs --{required}")).into());
        }
    }
    if !fields.has("state") {
        fields.set("state", "proposed");
    }
    if !fields.has("complexity") {
        fields.set("complexity", "not-easy");
    }
    validate(&fields)?;
    let state = fields.text("state").unwrap_or_default();
    if state == PAUSED {
        return Err(AppError::usage(
            "a task is not created paused: create it, then `csb pause <id>`",
        )
        .into());
    }
    if fields.text("agent") == Some(SKIPPER)
        && !fields.has("parent_id")
        && state != "proposed"
        && !can_validate(author)
    {
        return Err(AppError::usage(format!(
            "{author} does not create an epic in state {state}: an epic starts proposed. \
             {PLAN_OPERATOR_ONLY}"
        ))
        .into());
    }
    check_complexity(
        fields.text("complexity").unwrap_or("not-easy"),
        fields.text("complexity_icon").unwrap_or(""),
    )?;
    let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    if let Some(existing) = find(&tx, &fingerprint)? {
        return Err(AddError::Duplicate(Box::new(existing)));
    }
    if let Some(followed) = fields.int("follows") {
        let next: Option<i64> = tx
            .query_row("SELECT id FROM tasks WHERE follows = ?1", [followed], |r| {
                r.get(0)
            })
            .optional()?;
        if let Some(n) = next {
            return Err(already_followed(followed, n).into());
        }
    }
    if let Some(url) = fields.text("pr_url").filter(|_| by_operator) {
        if let Some(existing) = task_of_pr_url(&tx, url)? {
            return Err(AddError::Duplicate(Box::new(existing)));
        }
    }
    check_tree(
        &tx,
        &TreeSlot {
            id: None,
            agent: fields.text("agent").unwrap_or_default(),
            state: fields.text("state").unwrap_or_default(),
            parent_id: fields.int("parent_id"),
            emoji: fields.text("emoji").unwrap_or_default(),
        },
    )?;
    let agent = fields.text("agent").unwrap_or_default().to_string();
    let parent_id = fields.int("parent_id");
    if let Some(parent) = parent_id.map(|p| get(&tx, p)).transpose()?.flatten() {
        check_epic_writer(&tx, &parent, author, Write::Add)?;
    }
    check_repo(&tx, &mut fields, author, &agent, parent_id)?;
    let ts = now();
    let mut cols: Vec<&str> = fields.0.iter().map(|(c, _)| *c).collect();
    let mut vals: Vec<Value> = fields.0.iter().map(|(_, v)| v.clone()).collect();
    cols.extend(["created_at", "updated_at", "skipper_mode"]);
    vals.extend([
        Value::Text(ts.clone()),
        Value::Text(ts.clone()),
        Value::Text(skipper_mode.to_string()),
    ]);
    let marks: Vec<String> = (1..=cols.len()).map(|i| format!("?{i}")).collect();
    let sql = format!(
        "INSERT INTO tasks ({}) VALUES ({})",
        cols.join(", "),
        marks.join(", ")
    );
    tx.execute(&sql, params_from_iter(vals))?;
    let id = tx.last_insert_rowid();
    let state = fields.text("state").unwrap_or("proposed");
    add_event(
        &tx,
        id,
        "created",
        &format!("Task created, state {state}."),
        author,
        Some(&ts),
        None,
    )?;
    if let Some((kind, body, by)) = extra {
        add_event(&tx, id, kind, body, by, Some(&ts), None)?;
    }
    if state == "proposed" {
        crate::wakes::record(&tx, "task-proposed", Some(id), None, author)?;
    } else if by_operator {
        crate::wakes::record(&tx, "note", Some(id), None, author)?;
    }
    tx.commit()?;
    Ok(id)
}

/// The oldest task that carries the PR of `url`, whatever its state: the same URL, or another
/// spelling of the same PR of a registry repo.
fn task_of_pr_url(conn: &Connection, url: &str) -> Result<Option<Task>> {
    let exact: Option<i64> = conn
        .query_row(
            "SELECT id FROM tasks WHERE pr_url = ?1 ORDER BY id LIMIT 1",
            [url],
            |r| r.get(0),
        )
        .optional()?;
    let id = match (exact, repos::pr_key(url)) {
        (Some(id), _) => Some(id),
        (None, Some(key)) => tasks_of_pr(conn, &key)?.into_iter().next(),
        (None, None) => None,
    };
    match id {
        Some(id) => get(conn, id),
        None => Ok(None),
    }
}

/// Complexity icon of an epic created without an emoji: its skipper picks the emoji on its first pass.
pub const EPIC_ICON: &str = "🎖️";

/// Author of the raw notes of the operator, written when an epic is created.
pub const OPERATOR: &str = "operator";

/// Authors who speak for the operator: the page, the raw notes, the CLI without an agent.
const OPERATOR_AUTHORS: [&str; 3] = ["board", OPERATOR, "cli"];

/// True for an author who speaks for the operator (`board`, `operator`, `cli`).
pub fn is_operator(author: &str) -> bool {
    OPERATOR_AUTHORS.contains(&author)
}

/// Notes of the operator, the only events that can be edited: (kind, author).
const OPERATOR_NOTES: [(&str, &str); 2] = [("note", "board"), ("notes", OPERATOR)];

/// Approves the plan of an epic: the operator only, whatever the origin and the creator of the
/// epic.
pub fn can_validate(author: &str) -> bool {
    is_operator(author)
}

/// Sentence of the refusal of a plan approval.
const PLAN_OPERATOR_ONLY: &str = "Only the operator approves the plan of an epic.";

/// Sentence of the refusal of a go-ahead.
const GO_AHEAD_OPERATOR_ONLY: &str = "Only the operator gives the go-ahead to a proposed task.";

/// Open states after `proposed`: a proposed task that moves there gets its go-ahead.
const AFTER_PROPOSED: [&str; 3] = ["ready", "in-progress", "in-review"];

/// True when a change to `new_state` gives the go-ahead to the simple task `t`: it leaves
/// `proposed` (or a pause taken from `proposed`) for a later open state. An epic and its subtasks
/// keep their own rule (`check_plan`, `check_epic_writer`).
pub fn gives_go_ahead(t: &Task, new_state: &str) -> bool {
    !t.is_epic()
        && t.parent_id.is_none()
        && t.plan_state() == "proposed"
        && AFTER_PROPOSED.contains(&new_state)
}

/// Refuses (code 2) a go-ahead on a proposed simple task by an author other than the operator.
/// The engine steps (PR watch, pawn report) do not call it.
pub fn check_go_ahead(t: &Task, new_state: &str, author: &str) -> Result<()> {
    if !gives_go_ahead(t, new_state) || is_operator(author) {
        return Ok(());
    }
    Err(AppError::usage(format!(
        "{author} does not move task {} from proposed to {new_state}: {GO_AHEAD_OPERATOR_ONLY} \
         Refuse it with --state ignored, or ask the operator with csb ask.",
        t.id
    )))
}

/// Author of the `created` event of a task, empty without that event.
pub fn creator(conn: &Connection, task_id: i64) -> Result<String> {
    Ok(conn
        .query_row(
            "SELECT author FROM events WHERE task_id = ?1 AND kind = 'created' ORDER BY at, id LIMIT 1",
            [task_id],
            |r| r.get(0),
        )
        .optional()?
        .unwrap_or_default())
}

/// Authors who pause or resume a task: the operator, and an arbiter of the residents
/// (the captain) on the operator's answer, for a task outside an epic only.
pub fn can_pause(author: &str, in_epic: bool) -> bool {
    is_operator(author) || (!in_epic && residents::get().is_arbiter(author))
}

/// Refuses (code 2) a pause or a resume by another author.
pub fn check_pause_author(conn: &Connection, author: &str, t: &Task) -> Result<()> {
    let in_epic = epic_of(conn, t)?.is_some();
    if can_pause(author, in_epic) {
        return Ok(());
    }
    let who = if in_epic {
        "only the operator does on an epic and its subtasks"
    } else {
        "only the operator and the captain do"
    };
    Err(AppError::usage(format!(
        "{author} does not pause or resume task {}: {who}",
        t.id
    )))
}

/// The epic of a task: the task itself when it is an epic, else its parent when it is one.
pub fn epic_of(conn: &Connection, t: &Task) -> Result<Option<Task>> {
    if t.is_epic() {
        return Ok(Some(t.clone()));
    }
    match t.parent_id {
        Some(p) => Ok(get(conn, p)?.filter(Task::is_epic)),
        None => Ok(None),
    }
}

/// A write that a command asks on a task: it chooses the hint of a refusal of the guard of the
/// epics (`check_epic_writer`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Write<'a> {
    /// `csb add --parent`.
    Add,
    /// `csb update`, `csb pause`, `csb resume`.
    Update,
    /// `csb epic validate`, or an update that moves an epic out of `proposed`.
    Plan,
    /// `csb event --kind <kind>`.
    Event(&'a str),
    /// `csb ask <task>`.
    Ask,
    /// `csb todo add <task>`.
    Todo,
    /// `csb lock <task id>`, `csb unlock <task id>`.
    Lock,
    /// `csb launch <subtask>`, `csb epic launch`.
    Launch,
}

/// Kind of event open to every author on every task: it changes no field.
pub const COMMENT_KIND: &str = "comment";

/// The guard of the epics. A write of a command on an epic or on one of its subtasks is accepted
/// from the operator (`board`, `operator`, `cli`) and from `skipper-<epic id>` only. Two narrow
/// exceptions: an event of kind `comment` is open to every author, and the resident whose
/// `pr_pass` is `<kind>` adds an event of this kind to a subtask that carries a PR. A task outside
/// an epic passes. Code 2 otherwise, with a message that names the author, the task, the epic, its
/// skipper and what to do instead. The engine steps never call it: they write through their own
/// functions (`update_fact`, `engine_update`, `engine_event`, `add_event`).
pub fn check_epic_writer(conn: &Connection, t: &Task, author: &str, write: Write) -> Result<()> {
    let Some(e) = epic_of(conn, t)? else {
        return Ok(());
    };
    if is_operator(author) || skipper_epic(author) == Some(e.id) {
        return Ok(());
    }
    let subtask = t.parent_id.is_some();
    if let Write::Event(kind) = write {
        if kind == COMMENT_KIND {
            return Ok(());
        }
        let pass = residents::get()
            .by_agent(author)
            .and_then(|r| r.pr_pass.as_deref());
        if subtask && t.pr_url.is_some() && pass == Some(kind) {
            return Ok(());
        }
    }
    let pr = t.pr_url.as_deref().filter(|u| !u.is_empty());
    let hint = match (write, pr) {
        (Write::Ask | Write::Todo, Some(u)) => format!(" Ask about its PR instead: --ref {u}."),
        (Write::Lock, Some(u)) => format!(" Lock the PR URL instead: {u}."),
        (Write::Plan, _) => format!(" {PLAN_OPERATOR_ONLY}"),
        (Write::Launch, _) => " The engine and the operator launch the skipper and the pawns of \
                               an epic; the skipper launches its own pawns."
            .to_string(),
        (Write::Update | Write::Event(_) | Write::Add, _) | (Write::Ask | Write::Todo, None) => {
            format!(
                " Tell its skipper with a comment: csb event {} --kind {COMMENT_KIND} --body \"…\".",
                t.id
            )
        }
        (Write::Lock, None) => String::new(),
    };
    Err(AppError::usage(format!(
        "{author} does not write on task {}: it belongs to the epic {epic}. Only skipper-{epic} and \
         the operator write there.{hint}",
        t.id,
        epic = e.id
    )))
}

/// Replaces the body of an operator note. The date and the author stay, the task is touched.
pub fn edit_note(conn: &mut Connection, event_id: i64, body: &str, author: &str) -> Result<i64> {
    if !OPERATOR_AUTHORS.contains(&author) {
        return Err(AppError::usage(format!(
            "{author} does not edit a note: only the operator edits the operator's notes"
        )));
    }
    if body.trim().is_empty() {
        return Err(AppError::usage("empty note"));
    }
    write(conn, |tx| {
        let e = event_by_id(tx, event_id)?;
        if !OPERATOR_NOTES.contains(&(e.kind.as_str(), e.author.as_str())) {
            return Err(AppError::usage(format!(
                "event {event_id} ({}, {}) is not an operator note: it cannot be edited",
                e.kind, e.author
            )));
        }
        tx.execute(
            "UPDATE events SET body = ?1 WHERE id = ?2",
            params![body, event_id],
        )?;
        touch(tx, e.task_id)?;
        Ok(e.task_id)
    })
}

pub fn skipper_epic(author: &str) -> Option<i64> {
    author.strip_prefix("skipper-")?.parse().ok()
}

/// An agent of the board: a resident id of the registry, or `skipper-<id>` of an existing epic.
pub fn is_board_agent(conn: &Connection, name: &str) -> Result<bool> {
    if residents::get().resident(name).is_some() {
        return Ok(true);
    }
    match skipper_epic(name) {
        Some(id) => Ok(get(conn, id)?.is_some_and(|t| t.is_epic())),
        None => Ok(false),
    }
}

/// The valid forms of `is_board_agent`, for a refusal: the resident ids, then the skipper form.
pub fn board_agent_forms() -> Vec<String> {
    let mut valid: Vec<String> = residents::get()
        .residents
        .iter()
        .map(|r| r.id.clone())
        .collect();
    valid.push("skipper-<epic id> of an existing epic (skipper-12)".into());
    valid
}

/// True when the update moves the open epic `t` out of `proposed`: it approves its plan.
fn approves_plan(t: &Task, new_state: &str) -> bool {
    let leaves = ["ready", "in-progress", "in-review"].contains(&new_state);
    t.is_epic() && t.plan_state() == "proposed" && leaves
}

fn check_plan(t: &Task, new_state: &str, author: &str) -> Result<()> {
    if !approves_plan(t, new_state) || can_validate(author) {
        return Ok(());
    }
    Err(AppError::usage(format!(
        "{author} does not approve the plan of epic {}: {PLAN_OPERATOR_ONLY}",
        t.id
    )))
}

/// Creates an operator epic: task of the agent `skipper`, without a parent, in preparation
/// (`proposed`, investigation), manual (`MODE_MANUAL`): the operator drives an epic made by hand.
/// The raw notes of the operator
/// go into the history (event `notes`, author `operator`) in the same transaction.
/// The fingerprint is `epic:<source>` (one source page makes only one epic), otherwise
/// `epic:<date>`.
pub fn add_epic(
    conn: &mut Connection,
    title: &str,
    emoji: &str,
    source: &str,
    notes: &str,
    author: &str,
) -> std::result::Result<i64, AddError> {
    if !is_operator(author) {
        return Err(AppError::usage(format!(
            "{author} does not create an epic with `epic add`: only the operator creates an epic \
             this way. Propose one with: csb add --agent skipper --fingerprint <key> --title \"…\" \
             (origin agent, proposed, its plan waits for the operator)"
        ))
        .into());
    }
    add_epic_in(conn, title, emoji, source, notes, author, MODE_MANUAL, None)
}

/// `add_epic` with a given fingerprint, without an emoji: the epic that the operator makes from a
/// signal (`signals::create_epic`).
pub fn add_epic_with_key(
    conn: &mut Connection,
    fingerprint: &str,
    title: &str,
    source: &str,
    notes: &str,
    author: &str,
) -> std::result::Result<i64, AddError> {
    if !is_operator(author) {
        return Err(AppError::usage(format!(
            "{author} does not make an epic from a signal: only the operator does"
        ))
        .into());
    }
    add_epic_in(
        conn,
        title,
        "",
        source,
        notes,
        author,
        MODE_MANUAL,
        Some(fingerprint),
    )
}

/// An automatic epic made as `add_epic` makes one: the fixture of the tests of the engine.
#[cfg(test)]
pub fn add_auto_epic(conn: &mut Connection, title: &str, author: &str) -> i64 {
    add_epic_in(conn, title, "", "", "", author, MODE_AUTO, None)
        .ok()
        .unwrap()
}

#[allow(clippy::too_many_arguments)]
fn add_epic_in(
    conn: &mut Connection,
    title: &str,
    emoji: &str,
    source: &str,
    notes: &str,
    author: &str,
    skipper_mode: &str,
    fingerprint: Option<&str>,
) -> std::result::Result<i64, AddError> {
    let (title, emoji, source, notes) = (title.trim(), emoji.trim(), source.trim(), notes.trim());
    if !source.is_empty()
        && (!(source.starts_with("https://") || source.starts_with("http://"))
            || source.contains(char::is_whitespace))
    {
        return Err(AppError::usage("source: an http(s) URL without spaces").into());
    }
    let fingerprint = if let Some(f) = fingerprint {
        f.to_string()
    } else if source.is_empty() {
        format!("epic:{}", chrono::Utc::now().format("%Y%m%dT%H%M%S%.6fZ"))
    } else {
        format!("epic:{source}")
    };
    let mut f = Fields::default();
    f.set("fingerprint", fingerprint);
    f.set("title", title);
    f.set("agent", SKIPPER);
    f.set("state", "proposed");
    f.set_int("investigation", 1);
    f.set("origin", ORIGIN_OPERATOR);
    f.set("complexity", "not-easy");
    f.set(
        "complexity_icon",
        if emoji.is_empty() { EPIC_ICON } else { emoji },
    );
    f.set(
        "complexity_reason",
        "Epic: several PRs, run by its skipper.",
    );
    f.set("emoji", emoji);
    f.set("source", source);
    let extra = (!notes.is_empty()).then_some(("notes", notes, OPERATOR));
    insert_task(conn, f, author, extra, false, skipper_mode)
}

/// Complexity icon of a task created by the operator, until the arbiter rates it.
pub const OPERATOR_TASK_ICON: &str = "📝";

/// Title of an operator task without a PR, notes or a source.
const OPERATOR_TASK_TITLE: &str = "Operator task";

/// Longest title taken from the first line of the notes, in characters.
const NOTES_TITLE_MAX: usize = 90;

/// The fields of the "New task" form. Each one is optional; at least one is filled.
#[derive(Default)]
pub struct OperatorTask<'a> {
    pub title: &'a str,
    pub pr_url: &'a str,
    pub source: &'a str,
    pub repo: &'a str,
    pub notes: &'a str,
}

fn is_http_url(u: &str) -> bool {
    (u.starts_with("https://") || u.starts_with("http://")) && !u.contains(char::is_whitespace)
}

/// "owner/repo#42" for a URL `…/<owner>/<repo>/pull/42`, on any host. `None` for another shape.
fn pr_label(url: &str) -> Option<String> {
    let path = url.split_once("://")?.1.split(['?', '#']).next()?;
    let parts: Vec<&str> = path.split('/').filter(|p| !p.is_empty()).collect();
    let i = parts
        .iter()
        .position(|p| *p == "pull")
        .filter(|i| *i >= 3)?;
    let number = parts.get(i + 1)?;
    if number.is_empty() || !number.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    Some(format!("{}/{}#{number}", parts[i - 2], parts[i - 1]))
}

/// Default title of an operator task: its PR, else the first line of its notes cut to
/// `NOTES_TITLE_MAX` characters, else its source URL.
fn operator_title(t: &OperatorTask) -> String {
    if let Some(label) = pr_label(t.pr_url) {
        return label;
    }
    if let Some(line) = t.notes.lines().map(str::trim).find(|l| !l.is_empty()) {
        return line.chars().take(NOTES_TITLE_MAX).collect();
    }
    [t.source, t.pr_url]
        .into_iter()
        .find(|u| !u.is_empty())
        .unwrap_or(OPERATOR_TASK_TITLE)
        .to_string()
}

/// Creates a task of the operator ("New task" form). Every field is optional, at least one is
/// filled. The agent is the first arbiter of the registry, the origin `operator`. With a PR URL
/// the task is `in-review` and records a `note` wake event; without one it is `proposed` and
/// records `task-proposed`. The notes go into the history (event `notes`, author `operator`) in
/// the same transaction. A PR URL that a task already carries, or a fingerprint that exists
/// (`operator:<PR URL>`, else `operator:<source>`, else `operator:<date>`), is a duplicate.
pub fn add_operator_task(
    conn: &mut Connection,
    task: &OperatorTask,
    author: &str,
) -> std::result::Result<i64, AddError> {
    let t = OperatorTask {
        title: task.title.trim(),
        pr_url: task.pr_url.trim(),
        source: task.source.trim(),
        repo: task.repo.trim(),
        notes: task.notes.trim(),
    };
    if [t.title, t.pr_url, t.source, t.repo, t.notes]
        .iter()
        .all(|v| v.is_empty())
    {
        return Err(AppError::usage(
            "new task: fill at least one field (title, pr_url, source, repo, notes)",
        )
        .into());
    }
    for (name, url) in [("pr_url", t.pr_url), ("source", t.source)] {
        if !url.is_empty() && !is_http_url(url) {
            return Err(AppError::usage(format!("{name}: an http(s) URL without spaces")).into());
        }
    }
    let Some(arbiter) = residents::get().first_arbiter() else {
        return Err(AppError::usage(
            "new task: an arbiter is needed to complete the task, and the registry has none              (\"arbiter\": true on a resident of residents.json)",
        )
        .into());
    };
    let fingerprint = match (t.pr_url.is_empty(), t.source.is_empty()) {
        (false, _) => format!("operator:{}", t.pr_url),
        (true, false) => format!("operator:{}", t.source),
        (true, true) => format!(
            "operator:{}",
            chrono::Utc::now().format("%Y%m%dT%H%M%S%.6fZ")
        ),
    };
    let mut f = Fields::default();
    f.set("fingerprint", fingerprint);
    if t.title.is_empty() {
        f.set("title", operator_title(&t));
    } else {
        f.set("title", t.title);
    }
    f.set("agent", arbiter);
    f.set("origin", ORIGIN_OPERATOR);
    f.set("complexity", "not-easy");
    f.set("complexity_icon", OPERATOR_TASK_ICON);
    f.set(
        "complexity_reason",
        format!("Created by the operator, to be completed by {arbiter}"),
    );
    f.set("source", t.source);
    if t.pr_url.is_empty() {
        f.set("state", "proposed");
    } else {
        f.set("state", "in-review");
        f.set("pr_url", t.pr_url);
    }
    if !t.repo.is_empty() {
        f.set("repo", t.repo);
    }
    let extra = (!t.notes.is_empty()).then_some(("notes", t.notes, OPERATOR));
    insert_task(conn, f, author, extra, true, MODE_AUTO)
}

/// Epics, open ones only unless `all`, the most recent first.
pub fn epics(conn: &Connection, all: bool) -> Result<Vec<Task>> {
    Ok(list(conn, &[], all, Some(SKIPPER), Scope::All)?
        .into_iter()
        .filter(Task::is_epic)
        .collect())
}

/// Changes fields: the update of a command, under the guard of the epics (`check_epic_writer`).
/// Returns the id and the list of the columns that really changed.
pub fn update_task(
    conn: &mut Connection,
    reference: &str,
    fields: Fields,
    author: &str,
    note: Option<&str>,
) -> Result<(i64, Vec<String>)> {
    check_update_fields(&fields)?;
    write(conn, |tx| {
        let t = resolve(tx, reference)?;
        let moves_plan = fields.text("state").is_some_and(|s| approves_plan(&t, s));
        let w = if moves_plan {
            Write::Plan
        } else {
            Write::Update
        };
        check_epic_writer(tx, &t, author, w)?;
        if let Some(s) = fields.text("state") {
            check_go_ahead(&t, s, author)?;
        }
        update_in(tx, reference, fields, author, note)
    })
}

/// The update of an engine step (admiral round, launch of a pawn): `update_task` without the guard
/// of the epics. The engine decides the write; its author name gives no right.
pub fn engine_update(
    conn: &mut Connection,
    reference: &str,
    fields: Fields,
    author: &str,
    note: Option<&str>,
) -> Result<(i64, Vec<String>)> {
    check_update_fields(&fields)?;
    write(conn, |tx| update_in(tx, reference, fields, author, note))
}

fn check_update_fields(fields: &Fields) -> Result<()> {
    if fields.has("fingerprint") || fields.has("parent_id") || fields.has("follows") {
        return Err(AppError::usage(
            "the fingerprint, the epic and the earlier try of a task do not change",
        ));
    }
    validate(fields)
}

/// `update_task` in an open transaction. A pause sets `paused_at` and `paused_from`;
/// a resume clears them.
fn update_in(
    tx: &Connection,
    reference: &str,
    fields: Fields,
    author: &str,
    note: Option<&str>,
) -> Result<(i64, Vec<String>)> {
    update_core(tx, reference, fields, author, note, true)
}

/// A fact that the engine writes in an open transaction (PR watch, pawn report): the update of
/// `update_task` without the refusal of a link under two locks. The watch decides nothing, and
/// writing the same fact twice changes nothing.
pub(crate) fn update_fact(
    tx: &Connection,
    reference: &str,
    fields: Fields,
    author: &str,
    note: Option<&str>,
) -> Result<(i64, Vec<String>)> {
    validate(&fields)?;
    update_core(tx, reference, fields, author, note, false)
}

fn update_core(
    tx: &Connection,
    reference: &str,
    mut fields: Fields,
    author: &str,
    note: Option<&str>,
    check_locks: bool,
) -> Result<(i64, Vec<String>)> {
    let note = note.map(str::trim).filter(|n| !n.is_empty());
    let t = resolve(tx, reference)?;
    if let Some(state) = fields.text("state").map(str::to_string) {
        if state != t.state && (state == PAUSED || t.is_paused()) {
            check_pause_author(tx, author, &t)?;
        }
        if state == PAUSED && !t.is_paused() {
            if t.state == "merged" {
                return Err(AppError::usage(format!(
                    "task {} is merged: it cannot be paused",
                    t.id
                )));
            }
            fields.set_opt("paused_at", Some(now()));
            fields.set_opt("paused_from", Some(t.state.clone()));
        } else if state != PAUSED && t.is_paused() {
            fields.set_opt("paused_at", None);
            fields.set_opt("paused_from", None);
        }
        check_plan(&t, &state, author)?;
    }
    check_closed_reason(&t, &mut fields)?;
    // A closed epic leaves the closing phase, whoever closes it.
    if fields.text("state").is_some_and(|s| CLOSED.contains(&s)) && t.closing_at.is_some() {
        fields.set_opt("closing_at", None);
    }
    check_complexity(
        fields.text("complexity").unwrap_or(&t.complexity),
        fields.text("complexity_icon").unwrap_or(&t.complexity_icon),
    )?;
    if ["agent", "state", "emoji"].iter().any(|c| fields.has(c)) {
        check_tree(
            tx,
            &TreeSlot {
                id: Some(t.id),
                agent: fields.text("agent").unwrap_or(&t.agent),
                state: fields.text("state").unwrap_or(&t.state),
                parent_id: t.parent_id,
                emoji: fields.text("emoji").unwrap_or(&t.emoji),
            },
        )?;
    }
    let agent = fields.text("agent").unwrap_or(&t.agent).to_string();
    check_repo(tx, &mut fields, author, &agent, t.parent_id)?;
    if let Some(url) = fields.text("pr_url").filter(|_| check_locks) {
        check_link(tx, &t, url)?;
    }
    let mut changed = Vec::new();
    for (col, val) in &fields.0 {
        let sql = format!("UPDATE tasks SET {col} = ?1 WHERE id = ?2 AND {col} IS NOT ?1");
        if tx.execute(&sql, params![val, t.id])? > 0 {
            changed.push(col.to_string());
        }
    }
    if !changed.is_empty() || note.is_some() {
        touch(tx, t.id)?;
    }
    let reason = fields
        .text("closed_reason")
        .filter(|r| !r.is_empty() && changed.iter().any(|c| c == "closed_reason"))
        .map(|r| format!("Refusal reason: {r}."));
    let extra: Vec<&str> = reason.iter().map(String::as_str).chain(note).collect();
    let state_changed = changed.iter().any(|c| c == "state");
    if state_changed {
        let new_state = fields.text("state").unwrap_or_default();
        let mut body = format!("{} → {new_state}", t.state);
        for line in &extra {
            body.push_str("\n\n");
            body.push_str(line);
        }
        add_event(tx, t.id, "state", &body, author, None, None)?;
        let pr = fields
            .text("pr_url")
            .map(str::to_string)
            .or(t.pr_url.clone());
        crate::wakes::record(tx, "state", Some(t.id), pr.as_deref(), author)?;
        // A closed epic asks no wake later: the schedules of its skipper go, in the same write.
        if t.is_epic() && CLOSED.contains(&new_state) {
            crate::schedules::delete_of_epic(tx, t.id)?;
        }
        let at_work = |s: &str| ["ready", "in-progress"].contains(&s);
        if is_operator(author) && at_work(&t.state) && !at_work(new_state) {
            release_pawn_lock(tx, t.id)?;
        }
    }
    // The note goes with the state event when there is one, else with the edit event.
    let rest: &[&str] = if state_changed { &[] } else { &extra };
    if !add_edit(tx, &t, &changed, rest, author)? && !rest.is_empty() {
        add_event(tx, t.id, "note", &rest.join("\n\n"), author, None, None)?;
    }
    Ok((t.id, changed))
}

/// Value of a traced field of a task, before a change (an absent PR: empty).
fn traced_value(t: &Task, col: &str) -> String {
    match col {
        "title" => t.title.clone(),
        "summary" => t.summary.clone(),
        "status" => t.status.clone(),
        "source" => t.source.clone(),
        "facts" => t.facts.clone(),
        "expected" => t.expected.clone(),
        "limits" => t.limits.clone(),
        "out_of_scope" => t.out_of_scope.clone(),
        "ranking" => t.ranking.clone(),
        "follow_up" => t.follow_up.clone(),
        "complexity_reason" => t.complexity_reason.clone(),
        "pr_url" => t.pr_url.clone().unwrap_or_default(),
        "emoji" => t.emoji.clone(),
        _ => String::new(),
    }
}

/// Writes the `edit` event of an update when a traced field changed: one line with the labels of
/// the changed fields, then `extra`; the old values in `before`. Returns false when no traced field
/// changed (nothing written).
fn add_edit(
    tx: &Connection,
    t: &Task,
    changed: &[String],
    extra: &[&str],
    author: &str,
) -> Result<bool> {
    let edited: Vec<(&str, &str)> = TRACED
        .iter()
        .filter(|(col, _)| changed.iter().any(|c| c == col))
        .copied()
        .collect();
    if edited.is_empty() {
        return Ok(false);
    }
    let labels: Vec<&str> = edited.iter().map(|(_, label)| *label).collect();
    let mut body = format!("{} changed", labels.join(", "));
    for line in extra {
        body.push_str("\n\n");
        body.push_str(line);
    }
    let before: serde_json::Map<String, serde_json::Value> = edited
        .iter()
        .map(|(col, _)| (col.to_string(), traced_value(t, col).into()))
        .collect();
    tx.execute(
        "INSERT INTO events (task_id, at, author, kind, body, before) \
         VALUES (?1, ?2, ?3, 'edit', ?4, ?5)",
        params![
            t.id,
            now(),
            author,
            body,
            serde_json::Value::Object(before).to_string()
        ],
    )?;
    Ok(true)
}

/// Refusal reason: allowed when the final state is `ignored` (code 2 otherwise). A task that leaves
/// `ignored` for a state other than the pause loses its reason.
fn check_closed_reason(t: &Task, fields: &mut Fields) -> Result<()> {
    let final_state = fields.text("state").unwrap_or(&t.state).to_string();
    match fields.text("closed_reason") {
        Some(r) if !r.is_empty() && final_state != "ignored" => Err(AppError::usage(format!(
            "refusal reason '{r}' on task {}: the final state must be ignored ({final_state})",
            t.id
        ))),
        Some(_) => Ok(()),
        None => {
            if final_state != "ignored" && final_state != PAUSED && !t.closed_reason.is_empty() {
                fields.set("closed_reason", "");
            }
            Ok(())
        }
    }
}

/// Pauses a task. Already paused: the pause date restarts from today (the resume is not
/// proposed before `resume_days` days), the previous state stays. Returns the id and true if the
/// pause already existed.
pub fn pause(
    conn: &mut Connection,
    reference: &str,
    author: &str,
    note: Option<&str>,
) -> Result<(i64, bool)> {
    write(conn, |tx| {
        let t = resolve(tx, reference)?;
        check_epic_writer(tx, &t, author, Write::Update)?;
        if !t.is_paused() {
            let mut f = Fields::default();
            f.set("state", PAUSED);
            update_in(tx, reference, f, author, note)?;
            return Ok((t.id, false));
        }
        check_pause_author(tx, author, &t)?;
        tx.execute(
            "UPDATE tasks SET paused_at = ?1 WHERE id = ?2",
            params![now(), t.id],
        )?;
        touch(tx, t.id)?;
        let mut body = "Pause extended: the pause date restarts from today.".to_string();
        if let Some(n) = note.map(str::trim).filter(|n| !n.is_empty()) {
            body.push_str("\n\n");
            body.push_str(n);
        }
        add_event(tx, t.id, "note", &body, author, None, None)?;
        Ok((t.id, true))
    })
}

/// Resumes a paused task: it returns to its previous state (`proposed` if it was `ignored`
/// or unknown). Code 2 if the task is not paused. Returns the id and the new state.
pub fn resume(
    conn: &mut Connection,
    reference: &str,
    author: &str,
    note: Option<&str>,
) -> Result<(i64, String)> {
    write(conn, |tx| {
        let t = resolve(tx, reference)?;
        check_epic_writer(tx, &t, author, Write::Update)?;
        if !t.is_paused() {
            return Err(AppError::usage(format!(
                "task {} is not paused ({})",
                t.id, t.state
            )));
        }
        let to = t.resume_state().to_string();
        let mut f = Fields::default();
        f.set("state", to.clone());
        update_in(tx, reference, f, author, note)?;
        Ok((t.id, to))
    })
}

/// Sets the skipper mode of an epic (`SKIPPER_MODES`). Only the operator (`board`, `operator`,
/// `cli`) does it; a task that is not an epic, a closed epic and an unknown value are refused
/// (code 2). A change writes one `state` event without a wake; the switch to manual drops the
/// pending wakes of the skipper in the same transaction. The current mode changes nothing.
/// Returns the id and true when the mode changed.
pub fn set_skipper_mode(
    conn: &mut Connection,
    reference: &str,
    mode: &str,
    author: &str,
) -> Result<(i64, bool)> {
    if !is_operator(author) {
        return Err(AppError::usage(format!(
            "{author} does not set the skipper mode of an epic: only the operator does"
        )));
    }
    crate::one_of("skipper mode", mode, &SKIPPER_MODES)?;
    write(conn, |tx| {
        let t = resolve(tx, reference)?;
        if !t.is_epic() || t.is_closed() {
            return Err(AppError::usage(format!(
                "task {} is not an open epic: only an open epic has a skipper mode",
                t.id
            )));
        }
        if t.skipper_mode == mode {
            return Ok((t.id, false));
        }
        tx.execute(
            "UPDATE tasks SET skipper_mode = ?1 WHERE id = ?2",
            params![mode, t.id],
        )?;
        touch(tx, t.id)?;
        let body = format!("Skipper mode: {mode}.");
        add_event(tx, t.id, "state", &body, author, None, None)?;
        if mode == MODE_MANUAL {
            crate::wakes::drop_pending(tx, &crate::agents::skipper_agent(t.id))?;
        }
        Ok((t.id, true))
    })
}

/// First words of the `note` event of a closing ask, before the reason of the operator.
pub const CLOSING_ASKED: &str = "Closing asked:";
/// Body of the `note` event that leaves the closing phase, before the note of the operator.
pub const KEPT_OPEN: &str = "Kept open.";

/// The open epic of a closing command, for the operator only (code 2 otherwise).
fn closing_epic(tx: &Connection, reference: &str, author: &str, verb: &str) -> Result<Task> {
    if !is_operator(author) {
        return Err(AppError::usage(format!(
            "{author} does not {verb} an epic: only the operator does. A skipper closes its epic \
             with the state merged, or asks the operator a question to keep it open"
        )));
    }
    let t = resolve(tx, reference)?;
    if !t.is_epic() || t.is_closed() {
        return Err(AppError::usage(format!(
            "task {} is not an open epic ({}): only an open epic has a closing phase",
            t.id, t.state
        )));
    }
    Ok(t)
}

/// Puts an open epic in the closing phase (`csb epic close`, "🏁 Close the epic"): records the
/// date of the ask and writes one `note` event "Closing asked: <reason>", which wakes the skipper
/// as every note of the operator. The epic keeps its state; a paused epic may enter the phase. A
/// second ask adds its note and keeps the first date. Reserved for the operator; an empty reason,
/// a closed epic and a task that is not an epic are refused (code 2). Returns the id and true when
/// the epic was already closing.
pub fn close_epic(
    conn: &mut Connection,
    reference: &str,
    reason: &str,
    author: &str,
) -> Result<(i64, bool)> {
    let reason = reason.trim();
    write(conn, |tx| {
        let t = closing_epic(tx, reference, author, "ask to close")?;
        if reason.is_empty() {
            return Err(AppError::usage(format!(
                "closing of epic {}: a reason is required (--reason)",
                t.id
            )));
        }
        let already = t.closing_at.is_some();
        if !already {
            tx.execute(
                "UPDATE tasks SET closing_at = ?1 WHERE id = ?2",
                params![now(), t.id],
            )?;
        }
        touch(tx, t.id)?;
        let body = format!("{CLOSING_ASKED} {reason}");
        add_event(tx, t.id, "note", &body, author, None, None)?;
        Ok((t.id, already))
    })
}

/// Leaves the closing phase (`csb epic keep`, "↩ Keep open"): clears the date and writes one
/// `note` event "Kept open.", followed by `note` when one is given. Reserved for the operator; an
/// epic that is not in the closing phase is refused (code 2).
pub fn keep_epic(
    conn: &mut Connection,
    reference: &str,
    note: Option<&str>,
    author: &str,
) -> Result<i64> {
    let note = note.map(str::trim).filter(|n| !n.is_empty());
    write(conn, |tx| {
        let t = closing_epic(tx, reference, author, "keep open")?;
        if t.closing_at.is_none() {
            return Err(AppError::usage(format!(
                "epic {} is not in the closing phase: nothing to keep open",
                t.id
            )));
        }
        tx.execute("UPDATE tasks SET closing_at = NULL WHERE id = ?1", [t.id])?;
        touch(tx, t.id)?;
        let body = match note {
            Some(n) => format!("{KEPT_OPEN}\n\n{n}"),
            None => KEPT_OPEN.to_string(),
        };
        add_event(tx, t.id, "note", &body, author, None, None)?;
        Ok(t.id)
    })
}

/// Adds an event. Returns false if `source_ref` already exists for this task.
pub fn add_event(
    tx: &Connection,
    task_id: i64,
    kind: &str,
    body: &str,
    author: &str,
    at: Option<&str>,
    source_ref: Option<&str>,
) -> Result<bool> {
    let at = at.map(str::to_string).unwrap_or_else(now);
    let n = tx.execute(
        "INSERT OR IGNORE INTO events (task_id, at, author, kind, body, source_ref) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![task_id, at, author, kind, body, source_ref],
    )?;
    if n > 0 && kind == "note" && is_operator(author) {
        crate::wakes::record(tx, "note", Some(task_id), None, author)?;
    }
    Ok(n > 0)
}

/// The event of a command (`csb event`, a note of the page): resolves the task and adds the event
/// in a transaction, under the guard of the epics (`check_epic_writer`). A `comment` records a
/// `comment` wake event: the skipper of the epic reads what another agent told it.
pub fn add_event_to(
    conn: &mut Connection,
    reference: &str,
    kind: &str,
    body: &str,
    author: &str,
    at: Option<&str>,
    source_ref: Option<&str>,
) -> Result<(i64, bool)> {
    write(conn, |tx| {
        let t = resolve(tx, reference)?;
        check_epic_writer(tx, &t, author, Write::Event(kind))?;
        let added = add_event(tx, t.id, kind, body, author, at, source_ref)?;
        if added {
            touch(tx, t.id)?;
            if kind == COMMENT_KIND {
                crate::wakes::record(tx, COMMENT_KIND, Some(t.id), None, author)?;
            }
        }
        Ok((t.id, added))
    })
}

/// The event of an engine step (launch and end of a session, trace of a launch from the page):
/// `add_event_to` without the guard of the epics.
pub fn engine_event(
    conn: &mut Connection,
    reference: &str,
    kind: &str,
    body: &str,
    author: &str,
    at: Option<&str>,
    source_ref: Option<&str>,
) -> Result<(i64, bool)> {
    write(conn, |tx| {
        let t = resolve(tx, reference)?;
        let added = add_event(tx, t.id, kind, body, author, at, source_ref)?;
        if added {
            touch(tx, t.id)?;
        }
        Ok((t.id, added))
    })
}

pub fn touch(tx: &Connection, id: i64) -> Result<()> {
    tx.execute(
        "UPDATE tasks SET updated_at = ?1 WHERE id = ?2",
        params![now(), id],
    )?;
    Ok(())
}

/// Scope of a list: everything, without the epics and their subtasks, or the subtasks of an epic.
#[derive(Clone, Copy, Debug)]
pub enum Scope {
    All,
    NoEpics,
    Children(i64),
}

/// Filtered tasks, the most recent first. Without `states` or `all`: the open ones.
pub fn list(
    conn: &Connection,
    states: &[String],
    all: bool,
    agent: Option<&str>,
    scope: Scope,
) -> Result<Vec<Task>> {
    let mut sql = format!("{TASK_SELECT} WHERE 1 = 1");
    let mut args: Vec<Value> = Vec::new();
    if !states.is_empty() {
        let marks: Vec<String> = (0..states.len())
            .map(|i| format!("?{}", args.len() + i + 1))
            .collect();
        sql.push_str(&format!(" AND state IN ({})", marks.join(", ")));
        args.extend(states.iter().map(|s| Value::Text(s.clone())));
    } else if !all {
        let closed: Vec<String> = CLOSED
            .iter()
            .chain([&PAUSED])
            .map(|s| format!("'{s}'"))
            .collect();
        sql.push_str(&format!(" AND state NOT IN ({})", closed.join(", ")));
    }
    if let Some(s) = agent {
        args.push(Value::Text(s.to_string()));
        sql.push_str(&format!(" AND agent = ?{}", args.len()));
    }
    match scope {
        Scope::All => {}
        Scope::NoEpics => sql.push_str(" AND agent <> 'skipper' AND parent_id IS NULL"),
        Scope::Children(p) => {
            args.push(Value::Integer(p));
            sql.push_str(&format!(" AND parent_id = ?{}", args.len()));
        }
    }
    sql.push_str(" ORDER BY updated_at DESC, id DESC");
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map(params_from_iter(args), Task::from_row)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

const EVENT_SELECT: &str =
    "SELECT id, task_id, at, author, kind, body, source_ref, before FROM events";

pub fn events_of(conn: &Connection, task_id: i64) -> Result<Vec<Event>> {
    let mut stmt = conn.prepare(&format!(
        "{EVENT_SELECT} WHERE task_id = ?1 ORDER BY at, id"
    ))?;
    let rows = stmt.query_map([task_id], Event::from_row)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Input date (`csb events --since`): ISO 8601 with a time zone, or a day `YYYY-MM-DD` (midnight
/// UTC). Returned in the date format of the database, for a text comparison.
pub fn check_date(value: &str) -> Result<String> {
    let v = value.trim();
    let parsed = chrono::DateTime::parse_from_rfc3339(v)
        .map(|d| d.with_timezone(&chrono::Utc))
        .or_else(|_| {
            chrono::NaiveDate::parse_from_str(v, "%Y-%m-%d")
                .map(|d| d.and_hms_opt(0, 0, 0).unwrap_or_default().and_utc())
        })
        .map_err(|_| {
            AppError::usage(format!(
                "invalid date: {v} (ISO 8601, for example 2026-11-25T09:00:00Z, or YYYY-MM-DD)"
            ))
        })?;
    Ok(parsed.format("%Y-%m-%dT%H:%M:%SZ").to_string())
}

/// An event and its task, for `csb events`.
#[derive(Serialize, Clone, Debug)]
pub struct EventRow {
    #[serde(flatten)]
    pub event: Event,
    pub task_title: String,
    pub task_state: String,
    /// Parent epic of the task, `null` outside a subtask.
    pub parent_id: Option<i64>,
    /// The task is an epic.
    pub epic: bool,
}

/// Events of all tasks after `since` (database date), from the oldest to the most
/// recent. `by_operator`: the operator notes only (`OPERATOR_NOTES`).
pub fn events_since(
    conn: &Connection,
    since: Option<&str>,
    by_operator: bool,
) -> Result<Vec<EventRow>> {
    let mut stmt = conn.prepare(
        "SELECT e.id, e.task_id, e.at, e.author, e.kind, e.body, e.source_ref, e.before, t.title, \
         t.state, t.parent_id, t.agent FROM events e JOIN tasks t ON t.id = e.task_id \
         WHERE ?1 IS NULL OR e.at > ?1 ORDER BY e.at, e.id",
    )?;
    let rows = stmt.query_map([since], |r| {
        let parent_id: Option<i64> = r.get(10)?;
        let agent: String = r.get(11)?;
        Ok(EventRow {
            event: Event::from_row(r)?,
            task_title: r.get(8)?,
            task_state: r.get(9)?,
            parent_id,
            epic: parent_id.is_none() && agent == SKIPPER,
        })
    })?;
    let mut out: Vec<EventRow> = rows.collect::<rusqlite::Result<_>>()?;
    if by_operator {
        out.retain(|e| OPERATOR_NOTES.contains(&(e.event.kind.as_str(), e.event.author.as_str())));
    }
    Ok(out)
}

/// Last pass that `agent` published (`work` or `quiet`), outside the `current` session (the
/// running pass). A `failed` or `silent` pass and a session that published nothing do not count:
/// the engine cannot know what they read.
pub fn last_pass(conn: &Connection, agent: &str, current: Option<&str>) -> Result<Option<Pass>> {
    check_agent(agent)?;
    Ok(conn
        .query_row(
            "SELECT id, agent, at, summary, session, outcome FROM passes WHERE agent = ?1 \
             AND outcome IN ('work', 'quiet') \
             AND (?2 IS NULL OR session IS NULL OR session <> ?2) \
             ORDER BY at DESC, id DESC LIMIT 1",
            params![agent, current],
            Pass::from_row,
        )
        .optional()?)
}

/// Start of the last session of `agent`, whatever its outcome: the tick spaces the sessions with
/// it, and a failed session counts as much as another.
pub fn last_session_at(conn: &Connection, agent: &str) -> Result<Option<String>> {
    check_agent(agent)?;
    Ok(conn
        .query_row(
            "SELECT at FROM passes WHERE agent = ?1 ORDER BY at DESC, id DESC LIMIT 1",
            [agent],
            |r| r.get(0),
        )
        .optional()?)
}

/// Date of the last published pass of `agent`, outside the `current` session (the running pass).
pub fn last_pass_at(
    conn: &Connection,
    agent: &str,
    current: Option<&str>,
) -> Result<Option<String>> {
    Ok(last_pass(conn, agent, current)?.map(|p| p.at))
}

/// One event by its id (code 1 if unknown).
pub fn event_by_id(conn: &Connection, id: i64) -> Result<Event> {
    conn.query_row(
        &format!("{EVENT_SELECT} WHERE id = ?1"),
        [id],
        Event::from_row,
    )
    .optional()?
    .ok_or_else(|| AppError::not_found(format!("event {id} not found")))
}

/// The short view of a task (`csb show --brief`) keeps the full body of an operator event (an author
/// of `OPERATOR_AUTHORS`, a kind of `BRIEF_KINDS`) and of an event after `since`, the last pass of the
/// reader. Without a pass, every body is full.
pub fn full_in_brief(e: &Event, since: Option<&str>) -> bool {
    let operator =
        OPERATOR_AUTHORS.contains(&e.author.as_str()) && BRIEF_KINDS.contains(&e.kind.as_str());
    operator || since.is_none_or(|s| e.at.as_str() > s)
}

/// Kinds of the operator events that the short view keeps in full.
const BRIEF_KINDS: [&str; 3] = ["note", "notes", "answer"];

pub fn all_events(conn: &Connection) -> Result<Vec<Event>> {
    let mut stmt = conn.prepare(&format!("{EVENT_SELECT} ORDER BY at, id"))?;
    let rows = stmt.query_map([], Event::from_row)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

#[derive(Serialize, Clone, Debug)]
pub struct Outage {
    pub id: i64,
    pub tool: String,
    pub problem: String,
    pub action: String,
    pub reporters: String,
    pub reports: i64,
    pub first_seen: String,
    pub last_seen: String,
    pub resolved_at: Option<String>,
    pub resolved_by: Option<String>,
    pub resolve_note: String,
    /// Session of the former "Explain" of the page. No code writes it: kept for the old rows.
    pub session_id: Option<String>,
    /// Command that the operator runs to fix the outage, given by the engine (the login command
    /// for the outage of `login`). Not stored.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
}

impl Outage {
    fn from_row(r: &Row) -> rusqlite::Result<Outage> {
        Ok(Outage {
            id: r.get(0)?,
            tool: r.get(1)?,
            problem: r.get(2)?,
            action: r.get(3)?,
            reporters: r.get(4)?,
            reports: r.get(5)?,
            first_seen: r.get(6)?,
            last_seen: r.get(7)?,
            resolved_at: r.get(8)?,
            resolved_by: r.get(9)?,
            resolve_note: r.get(10)?,
            session_id: r.get(11)?,
            command: None,
        })
    }
}

const OUTAGE_SELECT: &str = "SELECT id, tool, problem, action, reporters, reports, first_seen, \
    last_seen, resolved_at, resolved_by, resolve_note, session_id FROM outages";

/// Start of the tool of the outage of a failed PR watch: `watch:<repo key>`.
pub const WATCH_OUTAGE: &str = "watch:";

/// Reports of an open `watch:` outage before it shows. The next complete watch lifts it, so its
/// reports are the failures in a row: a network cut that ends alone never reaches the operator.
const WATCH_REPORTS_SHOWN: i64 = 3;

/// Tool name: lower case, digits and `:._-`, a letter first (`gh`, `mcp:sentry`).
pub fn check_tool(tool: &str) -> Result<()> {
    let ok = tool.len() <= 64
        && tool.starts_with(|c: char| c.is_ascii_lowercase())
        && tool
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || ":._-".contains(c));
    if ok {
        Ok(())
    } else {
        Err(AppError::usage(format!(
            "invalid tool: {tool} (lower case, digits, ':._-', a letter first, 64 characters at most)"
        )))
    }
}

pub fn open_outage(conn: &Connection, tool: &str) -> Result<Option<Outage>> {
    let sql = format!("{OUTAGE_SELECT} WHERE tool = ?1 AND resolved_at IS NULL");
    Ok(conn.query_row(&sql, [tool], Outage::from_row).optional()?)
}

/// Open outage by its id.
pub fn open_outage_by_id(conn: &Connection, id: i64) -> Result<Option<Outage>> {
    let sql = format!("{OUTAGE_SELECT} WHERE id = ?1 AND resolved_at IS NULL");
    Ok(conn.query_row(&sql, [id], Outage::from_row).optional()?)
}

/// Reports an outage. An open outage of the same tool is updated. Returns the outage and
/// true if it was just opened.
pub fn report_outage(
    conn: &mut Connection,
    tool: &str,
    problem: &str,
    action: &str,
    author: &str,
) -> Result<(Outage, bool)> {
    check_tool(tool)?;
    let (problem, action) = (problem.trim(), action.trim());
    if problem.is_empty() || action.is_empty() {
        return Err(AppError::usage(
            "an outage needs --problem and --action (what the operator must do)",
        ));
    }
    write(conn, |tx| {
        let ts = now();
        let created = match open_outage(tx, tool)? {
            Some(o) => {
                let mut reporters: Vec<&str> =
                    o.reporters.split(", ").filter(|s| !s.is_empty()).collect();
                if !reporters.contains(&author) {
                    reporters.push(author);
                }
                tx.execute(
                    "UPDATE outages SET problem = ?1, action = ?2, reporters = ?3, \
                     reports = reports + 1, last_seen = ?4 WHERE id = ?5",
                    params![problem, action, reporters.join(", "), ts, o.id],
                )?;
                false
            }
            None => {
                tx.execute(
                    "INSERT INTO outages (tool, problem, action, reporters, first_seen, last_seen) \
                     VALUES (?1, ?2, ?3, ?4, ?5, ?5)",
                    params![tool, problem, action, author, ts],
                )?;
                true
            }
        };
        let o = open_outage(tx, tool)?
            .ok_or_else(|| AppError::usage("outage gone during the write"))?;
        Ok((o, created))
    })
}

/// Resolves the open outage given by its id or by its tool.
pub fn resolve_outage(
    conn: &mut Connection,
    reference: &str,
    author: &str,
    note: &str,
) -> Result<Outage> {
    write(conn, |tx| {
        let o = match reference.parse::<i64>() {
            Ok(id) => open_outage_by_id(tx, id)?,
            Err(_) => open_outage(tx, reference)?,
        }
        .ok_or_else(|| AppError::not_found(format!("no open outage: {reference}")))?;
        tx.execute(
            "UPDATE outages SET resolved_at = ?1, resolved_by = ?2, resolve_note = ?3 WHERE id = ?4",
            params![now(), author, note.trim(), o.id],
        )?;
        Ok(o)
    })
}

/// Open outages (the oldest first), or all with `all` (the most recent first). The open ones leave
/// out a `watch:` outage with less than `WATCH_REPORTS_SHOWN` reports.
pub fn outages(conn: &Connection, all: bool) -> Result<Vec<Outage>> {
    let sql = if all {
        format!("{OUTAGE_SELECT} ORDER BY last_seen DESC, id DESC")
    } else {
        format!(
            "{OUTAGE_SELECT} WHERE resolved_at IS NULL AND NOT (tool LIKE '{WATCH_OUTAGE}%' \
             AND reports < {WATCH_REPORTS_SHOWN}) ORDER BY first_seen, id"
        )
    };
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map([], Outage::from_row)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Duration of a lock without `--ttl-min`.
pub const LOCK_TTL_MIN: i64 = 120;
/// Maximum duration of a lock: one week.
pub const LOCK_TTL_MAX: i64 = 7 * 24 * 60;

#[derive(Serialize, Clone, Debug)]
pub struct Lock {
    pub key: String,
    pub author: String,
    pub at: String,
    pub expires_at: String,
    pub note: String,
    /// Tasks that the lock covers (`locks`): its task, the tasks of its PR, none for a pass.
    pub task_ids: Vec<i64>,
}

impl Lock {
    fn from_row(r: &Row) -> rusqlite::Result<Lock> {
        Ok(Lock {
            key: r.get(0)?,
            author: r.get(1)?,
            at: r.get(2)?,
            expires_at: r.get(3)?,
            note: r.get(4)?,
            task_ids: Vec::new(),
        })
    }
}

const LOCK_SELECT: &str = "SELECT key, author, at, expires_at, note FROM locks";

fn check_lock_key(key: &str) -> Result<()> {
    if key.is_empty() || key.len() > 512 || key.contains(char::is_whitespace) {
        return Err(AppError::usage(
            "lock key: 1 to 512 characters, without spaces",
        ));
    }
    Ok(())
}

/// The thing that a lock protects: a task, an open PR, or a pass of a routine.
#[derive(Clone, Debug, PartialEq, Eq)]
enum KeyForm {
    Task(i64),
    /// The PR key (`repos::pr_key`).
    Pr(String),
    Pass,
}

impl KeyForm {
    /// The key that csb stores and prints.
    fn key(&self, raw: &str) -> String {
        match self {
            KeyForm::Task(n) => n.to_string(),
            KeyForm::Pr(u) => u.clone(),
            KeyForm::Pass => raw.to_string(),
        }
    }
}

fn task_id_of(key: &str) -> Option<i64> {
    (!key.is_empty() && key.len() <= 18 && key.chars().all(|c| c.is_ascii_digit()))
        .then(|| key.parse().ok())
        .flatten()
        .filter(|n| *n > 0)
}

/// The three forms of a lock key, each with an example, then the routines, for a refusal.
fn lock_forms() -> Vec<String> {
    let routines = residents::get().routines();
    let example = routines.first().copied().unwrap_or("<routine>");
    vec![
        "a task id (csb lock 42)".to_string(),
        "a PR URL of a registry repo (csb lock https://github.com/acme/app/pull/123)".to_string(),
        format!(
            "pass:<routine> (csb lock pass:{example}); routines: {}",
            routines.join(", ")
        ),
    ]
}

/// Form of a lock key: a task id, a PR URL of a registry repo, or `pass:<routine>` with the
/// routine of a resident. Any other key: code 2 with the forms.
fn key_form(key: &str) -> Result<KeyForm> {
    if let Some(routine) = key.strip_prefix("pass:") {
        if residents::get().routines().contains(&routine) {
            return Ok(KeyForm::Pass);
        }
    } else if let Some(n) = task_id_of(key) {
        return Ok(KeyForm::Task(n));
    } else if let Some(u) = repos::pr_key(key) {
        return Ok(KeyForm::Pr(u));
    }
    Err(crate::refused("lock key", key, &lock_forms()))
}

/// Key of a held lock in the form of `key_form`: a PR URL by its PR key.
fn held_key(key: &str) -> String {
    repos::pr_key(key).unwrap_or_else(|| key.to_string())
}

/// Ids of the tasks whose `pr_url` has the PR key `pr`.
pub(crate) fn tasks_of_pr(conn: &Connection, pr: &str) -> Result<Vec<i64>> {
    let number = pr.rsplit('/').next().unwrap_or_default();
    let mut stmt = conn.prepare("SELECT id, pr_url FROM tasks WHERE pr_url LIKE ?1 ORDER BY id")?;
    let rows = stmt.query_map([format!("%/pull/{number}%")], |r| {
        Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))
    })?;
    let mut out = Vec::new();
    for row in rows {
        let (id, url) = row?;
        if repos::pr_key(&url).as_deref() == Some(pr) {
            out.push(id);
        }
    }
    Ok(out)
}

/// The keys that a lock on `form` covers, each with why it names the same work (`None`: the key
/// itself). A task id covers the PR key of its `pr_url`; a PR key covers the id of each task
/// whose `pr_url` has this PR key; a pass covers itself.
fn cover(conn: &Connection, form: &KeyForm, key: &str) -> Result<Vec<(String, Option<String>)>> {
    let mut out = vec![(key.to_string(), None)];
    match form {
        KeyForm::Task(n) => {
            if let Some(u) = get(conn, *n)?
                .and_then(|t| t.pr_url)
                .and_then(|u| repos::pr_key(&u))
            {
                out.push((u, Some(format!("it is the PR of task {n}"))));
            }
        }
        KeyForm::Pr(u) => {
            for id in tasks_of_pr(conn, u)? {
                out.push((id.to_string(), Some(format!("task {id} has the PR {u}"))));
            }
        }
        KeyForm::Pass => {}
    }
    Ok(out)
}

/// A held lock that blocks a lock on another key, and why both keys name the same work.
#[derive(Clone, Debug)]
pub struct Held {
    pub lock: Lock,
    /// `None`: the held key is the asked key.
    pub link: Option<String>,
}

impl Held {
    /// Text of the refusal: the held key, its holder and why it counts.
    pub fn message(&self) -> String {
        let l = &self.lock;
        let base = format!(
            "lock {} already taken by {} since {} (expires {})",
            l.key, l.author, l.at, l.expires_at
        );
        match &self.link {
            Some(why) => format!("{base}: {why}, so both keys name the same work. Leave it alone."),
            None => base,
        }
    }
}

/// Held locks that are not expired and that cover the same work as the lock `form`.
fn blocking(conn: &Connection, form: &KeyForm, key: &str) -> Result<Vec<Held>> {
    let cover = cover(conn, form, key)?;
    let mut out = Vec::new();
    for lock in locks(conn)? {
        let h = held_key(&lock.key);
        if let Some((_, link)) = cover.iter().find(|(k, _)| *k == h) {
            out.push(Held {
                lock,
                link: link.clone(),
            });
        }
    }
    Ok(out)
}

/// Takes the lock `key` for `ttl_min` minutes. The key has one of the three forms of
/// `key_form`; a PR URL is stored as its PR key. An expired lock is replaced. Returns
/// `Err(held lock)` if a lock that is not expired covers the same work (`cover`).
pub fn take_lock(
    conn: &mut Connection,
    key: &str,
    ttl_min: i64,
    note: &str,
    author: &str,
) -> Result<std::result::Result<Lock, Held>> {
    check_lock_key(key)?;
    if !(1..=LOCK_TTL_MAX).contains(&ttl_min) {
        return Err(AppError::usage(format!(
            "--ttl-min: from 1 to {LOCK_TTL_MAX} minutes"
        )));
    }
    let form = key_form(key)?;
    let key = form.key(key);
    write(conn, |tx| {
        if let KeyForm::Task(n) = form {
            if get(tx, n)?.is_none() {
                return Err(AppError::not_found(format!("task not found: {n}")));
            }
        }
        let now = chrono::Utc::now();
        let at = now.format("%Y-%m-%dT%H:%M:%SZ").to_string();
        tx.execute(
            "DELETE FROM locks WHERE key = ?1 AND expires_at <= ?2",
            params![key, at],
        )?;
        if let Some(held) = blocking(tx, &form, &key)?.into_iter().next() {
            return Ok(Err(held));
        }
        let lock = Lock {
            key: key.clone(),
            author: author.to_string(),
            expires_at: (now + chrono::Duration::minutes(ttl_min))
                .format("%Y-%m-%dT%H:%M:%SZ")
                .to_string(),
            at,
            note: note.trim().to_string(),
            task_ids: Vec::new(),
        };
        tx.execute(
            "INSERT INTO locks (key, author, at, expires_at, note) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![lock.key, lock.author, lock.at, lock.expires_at, lock.note],
        )?;
        Ok(Ok(lock))
    })
}

/// The guard of the epics for `csb lock <key>` and `csb unlock <key>`: a task id of an epic or of
/// one of its subtasks is reserved for the operator and the
/// skipper of the epic. A PR URL and a pass key stay open; the locks of the engine (pawn, skipper
/// pass) never pass here. The parent of a task never changes, so the check reads outside the
/// transaction of the lock.
pub fn check_lock_writer(conn: &Connection, key: &str, author: &str) -> Result<()> {
    let Some(n) = task_id_of(&held_key(key)) else {
        return Ok(());
    };
    match get(conn, n)? {
        Some(t) => check_epic_writer(conn, &t, author, Write::Lock),
        None => Ok(()),
    }
}

/// Removes the lock `key`: the key of a held lock as written, else a key of a known form (a PR URL
/// by its PR key). Returns the removed key, `None` if no lock had it. Any other key: code 2.
pub fn release_lock(conn: &mut Connection, key: &str) -> Result<Option<String>> {
    write(conn, |tx| {
        if tx.execute("DELETE FROM locks WHERE key = ?1", [key])? > 0 {
            return Ok(Some(key.to_string()));
        }
        let key = key_form(key)?.key(key);
        Ok((tx.execute("DELETE FROM locks WHERE key = ?1", [&key])? > 0).then_some(key))
    })
}

/// Ids of the tasks that a held lock covers: its task, the tasks of its PR, none for a pass.
fn task_ids(conn: &Connection, key: &str) -> Result<Vec<i64>> {
    let h = held_key(key);
    if let Some(n) = task_id_of(&h) {
        return Ok(vec![n]);
    }
    if repos::pr_key(&h).is_some() {
        return tasks_of_pr(conn, &h);
    }
    Ok(Vec::new())
}

/// Locks that are not expired, the oldest first, each with the tasks that it covers.
pub fn locks(conn: &Connection) -> Result<Vec<Lock>> {
    let mut stmt = conn.prepare(&format!(
        "{LOCK_SELECT} WHERE expires_at > ?1 ORDER BY at, key"
    ))?;
    let rows = stmt.query_map([now()], Lock::from_row)?;
    let mut out: Vec<Lock> = rows.collect::<rusqlite::Result<_>>()?;
    for l in &mut out {
        l.task_ids = task_ids(conn, &l.key)?;
    }
    Ok(out)
}

/// Keys of the locks held at `now`, the oldest first. Without the tasks they cover: cheaper than
/// `locks`.
pub fn held_keys(conn: &Connection, now: &str) -> Result<Vec<String>> {
    let mut stmt = conn.prepare("SELECT key FROM locks WHERE expires_at > ?1 ORDER BY at, key")?;
    let rows = stmt.query_map([now], |r| r.get(0))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// True when the lock `key` itself is held and not expired. A read: it takes nothing.
pub fn lock_held(conn: &Connection, key: &str) -> Result<bool> {
    Ok(conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM locks WHERE key = ?1 AND expires_at > ?2)",
        params![key, now()],
        |r| r.get(0),
    )?)
}

/// Held locks that block a lock on `key` (`csb locks --for`): same cover, same forms.
pub fn locks_for(conn: &Connection, key: &str) -> Result<Vec<Lock>> {
    check_lock_key(key)?;
    let form = key_form(key)?;
    Ok(blocking(conn, &form, &form.key(key))?
        .into_iter()
        .map(|h| h.lock)
        .collect())
}

/// Refuses (code 3) to link the PR `url` to the task `t` when a lock covers the task and another
/// lock covers the PR: two agents would then work on the same thing.
fn check_link(tx: &Connection, t: &Task, url: &str) -> Result<()> {
    let Some(pr) = repos::pr_key(url) else {
        return Ok(());
    };
    if t.pr_url.as_deref().and_then(repos::pr_key).as_deref() == Some(pr.as_str()) {
        return Ok(());
    }
    let id = t.id.to_string();
    let on_task = blocking(tx, &KeyForm::Task(t.id), &id)?;
    let on_pr = blocking(tx, &KeyForm::Pr(pr.clone()), &pr)?;
    for a in &on_task {
        if let Some(b) = on_pr.iter().find(|b| b.lock.key != a.lock.key) {
            return Err(AppError {
                code: crate::EXIT_LOCKED,
                message: format!(
                    "task {id} and the PR {url} are both locked ({} by {}, {} by {}): linking them \
                     puts two agents on the same work. Nothing written. Release the lock you hold \
                     on one of the two keys, or wait until the other lock ends, then run the \
                     update again.",
                    a.lock.key, a.lock.author, b.lock.key, b.lock.author
                ),
            });
        }
    }
    Ok(())
}

/// Days of passes sent to the page.
pub const FEED_DAYS: i64 = 7;
/// Summary of a pass launched from the page, while the agent has published nothing.
pub const PASS_STARTED: &str = "Launched by hand from the board, in progress.";

/// Outcome of a pass. Same list on the page: `OUTCOMES` of `web/app.js`.
#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum PassOutcome {
    /// The agent wrote on the board or acted on a PR.
    Work,
    /// The agent passed and had nothing to do.
    Quiet,
    /// The session ended with exit code 0 and published no pass.
    Silent,
    /// The session ended with another exit code, or its launch failed.
    Failed,
}

pub const PASS_OUTCOMES: [PassOutcome; 4] = [
    PassOutcome::Work,
    PassOutcome::Quiet,
    PassOutcome::Silent,
    PassOutcome::Failed,
];

impl PassOutcome {
    pub fn name(self) -> &'static str {
        match self {
            PassOutcome::Work => "work",
            PassOutcome::Quiet => "quiet",
            PassOutcome::Silent => "silent",
            PassOutcome::Failed => "failed",
        }
    }

    fn parse(name: &str) -> Option<PassOutcome> {
        PASS_OUTCOMES.into_iter().find(|o| o.name() == name)
    }

    /// Outcome of a session that ended without a pass, by its exit code (`0` or another text).
    pub fn of_exit(code: &str) -> PassOutcome {
        if code == "0" {
            PassOutcome::Silent
        } else {
            PassOutcome::Failed
        }
    }
}

#[derive(Serialize, Clone, Debug)]
pub struct Pass {
    pub id: i64,
    pub agent: String,
    pub at: String,
    pub summary: String,
    pub session: Option<String>,
    /// `None` while the session has published nothing.
    pub outcome: Option<PassOutcome>,
}

impl Pass {
    fn from_row(r: &Row) -> rusqlite::Result<Pass> {
        let outcome: Option<String> = r.get(5)?;
        Ok(Pass {
            id: r.get(0)?,
            agent: r.get(1)?,
            at: r.get(2)?,
            summary: r.get(3)?,
            session: r.get(4)?,
            outcome: outcome.as_deref().and_then(PassOutcome::parse),
        })
    }
}

/// Agent: lower case, digits and `-`, a letter first (`lookout-routine`, `captain-routine`).
pub fn check_agent(agent: &str) -> Result<()> {
    let ok = agent.len() <= 64
        && agent.starts_with(|c: char| c.is_ascii_lowercase())
        && agent
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    if ok {
        Ok(())
    } else {
        Err(AppError::usage(format!(
            "invalid agent: {agent} (id of the routine: lower case, digits, '-')"
        )))
    }
}

/// Session that opens from the page: `local_<id>` of the desktop app or UUID of the CLI.
pub fn check_session(session: &str) -> Result<()> {
    let desktop = session.strip_prefix("local_").is_some_and(|id| {
        !id.is_empty()
            && id.len() <= 64
            && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
    });
    let cli = session.len() == 36 && session.chars().all(|c| c.is_ascii_hexdigit() || c == '-');
    if desktop || cli {
        Ok(())
    } else {
        Err(AppError::usage(format!(
            "invalid session: {session} (local_<id> of the desktop app or UUID of the CLI)"
        )))
    }
}

/// Publishes the pass of an agent. A pass of the same session is updated (its date stays
/// that of the first send). `outcome` is `None` for a session that the engine launches and that has
/// published nothing yet. A `quiet` call without a summary never replaces a `work` pass of the same
/// session. Returns the id of the pass.
pub fn publish_pass(
    conn: &mut Connection,
    agent: &str,
    summary: &str,
    session: Option<&str>,
    outcome: Option<PassOutcome>,
) -> Result<i64> {
    check_agent(agent)?;
    let summary = summary.split_whitespace().collect::<Vec<_>>().join(" ");
    if summary.is_empty() && outcome != Some(PassOutcome::Quiet) {
        return Err(AppError::usage(
            "pass needs --summary (one line) or --quiet",
        ));
    }
    if let Some(s) = session {
        check_session(s)?;
    }
    let name = outcome.map(PassOutcome::name);
    write(conn, |tx| {
        let kept: Option<i64> = match session {
            Some(s) if summary.is_empty() => tx
                .query_row(
                    "SELECT id FROM passes WHERE session = ?1 AND outcome = 'work'",
                    [s],
                    |r| r.get(0),
                )
                .optional()?,
            _ => None,
        };
        if let Some(id) = kept {
            return Ok(id);
        }
        Ok(tx.query_row(
            "INSERT INTO passes (agent, at, summary, session, outcome) VALUES (?1, ?2, ?3, ?4, ?5) \
             ON CONFLICT (session) WHERE session IS NOT NULL DO UPDATE SET \
             agent = excluded.agent, summary = excluded.summary, outcome = excluded.outcome \
             RETURNING id",
            params![agent, now(), summary, session, name],
            |r| r.get(0),
        )?)
    })
}

/// End of a session that the engine launched: if the agent published nothing (the pass has no
/// outcome), the pass takes `summary` and `outcome` (`silent` or `failed`).
pub fn finish_pass(
    conn: &mut Connection,
    session: &str,
    summary: &str,
    outcome: PassOutcome,
) -> Result<()> {
    finish_pass_after(conn, session, summary, outcome, false)
}

/// An end without a published pass gives the wakes of the session back, `silent` or `failed`: a
/// harness can stop the work of a session and exit with code 0.
///
/// After a login check: with `login` (the check failed after the session), the
/// wakes of a `failed` pass go back to `pending` with no new attempt, and the summary says why.
pub fn finish_pass_after(
    conn: &mut Connection,
    session: &str,
    summary: &str,
    outcome: PassOutcome,
    login: bool,
) -> Result<()> {
    let summary = if login && outcome == PassOutcome::Failed {
        format!("{summary} Login check failed: the wakes wait for the login.")
    } else {
        summary.to_string()
    };
    write(conn, |tx| {
        let changed = tx.execute(
            "UPDATE passes SET summary = ?1, outcome = ?2 WHERE session = ?3 AND outcome IS NULL",
            params![summary, outcome.name(), session],
        )? > 0;
        if changed {
            engine_ended(tx, session, outcome, !login)?;
        }
        Ok(())
    })
}

/// The engine ended the pass of `session` with no published pass: the pass does not count
/// as having seen the board, and the wakes delivered to the session go back to `pending` with one
/// more attempt (none when `count_attempt` is false: the login failed, not the session), no tick
/// time and a reason that names the session. The tick drops a wake at its second attempt. A wake of the role `review` stays delivered: a review pawn has its own attempts.
fn engine_ended(
    tx: &Connection,
    session: &str,
    outcome: PassOutcome,
    count_attempt: bool,
) -> Result<()> {
    tx.execute(
        "UPDATE passes SET engine_failed = 1 WHERE session = ?1",
        [session],
    )?;
    let reason = if count_attempt {
        let end = match outcome {
            PassOutcome::Failed => "failed",
            _ => "ended without a pass",
        };
        format!(
            "session {} {end}, to deliver again",
            &session[..session.len().min(8)]
        )
    } else {
        "login outage, to deliver again".to_string()
    };
    tx.execute(
        "UPDATE wakes SET state = 'pending', session = NULL, delivered_at = NULL, tick_at = NULL, \
         attempts = attempts + ?4, reason = ?2 \
         WHERE session = ?1 AND state = 'delivered' AND agent <> ?3",
        params![
            session,
            reason,
            crate::residents::REVIEW_ROLE,
            i64::from(count_attempt)
        ],
    )?;
    Ok(())
}

/// Start of the last pass of `agent` that read the board: the passes that the engine ended with no
/// published pass do not count.
pub fn last_seen_at(conn: &Connection, agent: &str) -> Result<Option<String>> {
    check_agent(agent)?;
    Ok(conn
        .query_row(
            "SELECT at FROM passes WHERE agent = ?1 AND engine_failed = 0 \
             ORDER BY at DESC, id DESC LIMIT 1",
            [agent],
            |r| r.get(0),
        )
        .optional()?)
}

/// The passes of the last `FEED_DAYS` days before `now`, from the most recent to the oldest.
pub fn passes(conn: &Connection, now: chrono::DateTime<chrono::Utc>) -> Result<Vec<Pass>> {
    let since = (now - chrono::Duration::days(FEED_DAYS))
        .format("%Y-%m-%dT%H:%M:%SZ")
        .to_string();
    let mut stmt = conn.prepare(
        "SELECT id, agent, at, summary, session, outcome FROM passes WHERE at >= ?1 \
         ORDER BY at DESC, id DESC",
    )?;
    let rows = stmt.query_map([since], Pass::from_row)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Start of the note of the lock `<id>` that a pawn takes (`agents::launch`).
pub const PAWN_LOCK_NOTE: &str = "pawn, session ";

/// Removes the lock `<task_id>` when a pawn took it (its note starts with `PAWN_LOCK_NOTE`): the
/// lock of another agent stays. Returns true when a lock was removed.
pub fn release_pawn_lock(tx: &Connection, task_id: i64) -> Result<bool> {
    Ok(tx.execute(
        "DELETE FROM locks WHERE key = ?1 AND substr(note, 1, ?2) = ?3",
        params![
            task_id.to_string(),
            PAWN_LOCK_NOTE.len() as i64,
            PAWN_LOCK_NOTE
        ],
    )? > 0)
}

/// PR slots of the operator: the open PRs of the snapshot of the PR watch, plus the pawns launched
/// on a simple task that have no PR yet. `max` (`open_prs_max`) minus `used`, never below 0, is the
/// number of free slots; without `max`, no limit (`max` and `free` absent).
#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Slots {
    /// Open PRs of the watch, the PRs of the subtasks included.
    pub open: i64,
    /// Simple tasks `ready` or `in-progress` that hold the live lock of a pawn and carry no PR.
    pub starting: i64,
    pub used: i64,
    pub max: Option<i64>,
    pub free: Option<i64>,
}

impl Slots {
    /// No slot is free.
    pub fn full(&self) -> bool {
        self.free == Some(0)
    }

    /// One line: `13 / 15 PR slots used, 2 free (11 open PRs, 2 pawns without a PR yet)`.
    pub fn line(&self) -> String {
        let count = match (self.max, self.free) {
            (Some(m), Some(f)) => format!("{} / {m} PR slots used, {f} free", self.used),
            _ => format!("{} PR slots used, no limit", self.used),
        };
        format!(
            "{count} ({} open PRs, {} pawns without a PR yet)",
            self.open, self.starting
        )
    }
}

/// The PR slots: one count for `csb slots`, the page and the refusal of `csb launch`. Runs no
/// command: the open PRs come from the snapshot of the watch (`prs`).
pub fn slots(conn: &Connection, max: Option<i64>) -> Result<Slots> {
    let open: i64 = conn.query_row("SELECT count(*) FROM prs WHERE state = 'open'", [], |r| {
        r.get(0)
    })?;
    let starting: i64 = conn.query_row(
        "SELECT count(*) FROM tasks t JOIN locks l ON l.key = CAST(t.id AS TEXT) \
         WHERE t.state IN ('ready', 'in-progress') AND t.pr_url IS NULL \
         AND t.parent_id IS NULL AND t.agent <> ?1 \
         AND substr(l.note, 1, ?2) = ?3 AND l.expires_at > ?4",
        params![SKIPPER, PAWN_LOCK_NOTE.len() as i64, PAWN_LOCK_NOTE, now()],
        |r| r.get(0),
    )?;
    let used = open + starting;
    Ok(Slots {
        open,
        starting,
        used,
        max,
        free: max.map(|m| (m - used).max(0)),
    })
}

/// Removes the lock `key` only if its note is `note`: a lock taken again by another holder stays.
pub fn release_lock_if(conn: &mut Connection, key: &str, note: &str) -> Result<bool> {
    write(conn, |tx| {
        Ok(tx.execute(
            "DELETE FROM locks WHERE key = ?1 AND note = ?2",
            params![key, note],
        )? > 0)
    })
}

pub const QUESTION_MAX: usize = 500;
/// Detail of a question: the context, with its line breaks.
pub const DETAIL_MAX: usize = 2000;
pub const OPTION_MAX: usize = 120;
pub const OPTIONS_MAX: usize = 3;
pub const ANSWER_MAX: usize = 4000;
pub const QUESTION_STATES: [&str; 4] = ["open", "answered", "handled", "withdrawn"];

#[derive(Serialize, Clone, Debug)]
pub struct Question {
    pub id: i64,
    pub task_id: Option<i64>,
    #[serde(rename = "ref")]
    pub ref_url: Option<String>,
    pub author: String,
    pub question: String,
    pub options: Vec<String>,
    pub recommended: Option<i64>,
    pub state: String,
    pub asked_at: String,
    pub answer: Option<String>,
    pub answer_option: Option<i64>,
    pub answered_by: Option<String>,
    pub answered_at: Option<String>,
    pub handled_by: Option<String>,
    pub handled_at: Option<String>,
    /// Open to-do that the question names (`csb ask --todo`).
    pub todo_id: Option<i64>,
    /// Context of the question (`csb ask --detail`), empty without one.
    pub detail: String,
    /// Fingerprint of the signal, or key of the family, that the question is about (`csb ask --signal`).
    pub signal: Option<String>,
}

impl Question {
    fn from_row(r: &Row) -> rusqlite::Result<Question> {
        Ok(Question {
            id: r.get(0)?,
            task_id: r.get(1)?,
            ref_url: r.get(2)?,
            author: r.get(3)?,
            question: r.get(4)?,
            options: serde_json::from_str(&r.get::<_, String>(5)?).unwrap_or_default(),
            recommended: r.get(6)?,
            state: r.get(7)?,
            asked_at: r.get(8)?,
            answer: r.get(9)?,
            answer_option: r.get(10)?,
            answered_by: r.get(11)?,
            answered_at: r.get(12)?,
            handled_by: r.get(13)?,
            handled_at: r.get(14)?,
            todo_id: r.get(15)?,
            detail: r.get(16)?,
            signal: r.get(17)?,
        })
    }
}

const QUESTION_SELECT: &str =
    "SELECT id, task_id, ref_url, author, question, options, recommended, \
    state, asked_at, answer, answer_option, answered_by, answered_at, handled_by, handled_at, todo_id, detail, signal \
    FROM questions";

fn one_line(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn question_by_id(conn: &Connection, id: i64) -> Result<Question> {
    conn.query_row(
        &format!("{QUESTION_SELECT} WHERE id = ?1"),
        [id],
        Question::from_row,
    )
    .optional()?
    .ok_or_else(|| AppError::not_found(format!("question not found: {id}")))
}

/// Checks the `--ref` URL of a question or a to-do: http(s), no space, 512 characters at most.
/// An empty value counts as none.
fn check_ref(ref_url: Option<&str>) -> Result<Option<&str>> {
    let ref_url = ref_url.map(str::trim).filter(|r| !r.is_empty());
    if let Some(u) = ref_url {
        if !(u.starts_with("https://") || u.starts_with("http://"))
            || u.contains(char::is_whitespace)
            || u.len() > 512
        {
            return Err(AppError::usage(
                "--ref must be an http(s) URL without spaces, 512 characters at most",
            ));
        }
    }
    Ok(ref_url)
}

/// Task of a question or a to-do: the given task, else the task whose `pr_url` is the URL.
/// Sentence of the refusal of a question or a to-do by the skipper of a manual epic.
pub const ASK_IN_SESSION: &str = "ask the operator directly in the interactive session";

/// The manual epic of `task_id` (the task itself or its parent) when `author` is its skipper:
/// the skipper of a manual epic talks to the operator in its interactive session, not on the board.
fn manual_epic_of_skipper(
    tx: &Connection,
    task_id: Option<i64>,
    author: &str,
) -> Result<Option<i64>> {
    let Some(t) = task_id.map(|id| get(tx, id)).transpose()?.flatten() else {
        return Ok(None);
    };
    let epic = match t.parent_id {
        Some(p) => get(tx, p)?,
        None => Some(t),
    };
    Ok(epic
        .filter(|e| e.is_manual() && author == crate::agents::skipper_agent(e.id))
        .map(|e| e.id))
}

/// The guard of the epics for a question or a to-do that names its task: a task given by id or
/// fingerprint. A question or a to-do by `--ref` alone stays open to every author: the engine
/// attaches it to the subtask that carries the PR.
fn guard_named_task(
    tx: &Connection,
    task: Option<&str>,
    task_id: Option<i64>,
    author: &str,
    write: Write,
) -> Result<()> {
    if task.is_none() {
        return Ok(());
    }
    match task_id.map(|id| get(tx, id)).transpose()?.flatten() {
        Some(t) => check_epic_writer(tx, &t, author, write),
        None => Ok(()),
    }
}

fn attach(tx: &Connection, task: Option<&str>, ref_url: Option<&str>) -> Result<Option<i64>> {
    Ok(match (task, ref_url) {
        (Some(t), _) => Some(resolve(tx, t)?.id),
        (None, Some(u)) => tx
            .query_row(
                "SELECT id FROM tasks WHERE pr_url = ?1 ORDER BY updated_at DESC, id DESC LIMIT 1",
                [u],
                |r| r.get(0),
            )
            .optional()?,
        (None, None) => None,
    })
}

/// Asks the operator a question, on a task, on a URL (PR) or on a signal. A URL that is the `pr_url`
/// of a task attaches the question to that task. `todo`: an open to-do that the question names
/// (code 1 if unknown, code 2 if not open). `detail`: the context, kept with its line breaks, empty
/// for none. `signal`: a fingerprint or a family key of the registry (code 1 if unknown). Returns
/// `Err(id)` if the same question of the same author, on the same task, or without a task on the same
/// URL and the same signal, is still open: the detail takes no part in this check.
#[allow(clippy::too_many_arguments)]
pub fn ask_question(
    conn: &mut Connection,
    task: Option<&str>,
    ref_url: Option<&str>,
    question: &str,
    detail: &str,
    options: &[String],
    recommended: Option<i64>,
    todo: Option<i64>,
    signal: Option<&str>,
    author: &str,
) -> Result<std::result::Result<i64, i64>> {
    let question = one_line(question);
    if question.is_empty() {
        return Err(AppError::usage("ask needs --question"));
    }
    let n = question.chars().count();
    if n > QUESTION_MAX {
        return Err(AppError::usage(format!(
            "question too long: {n} characters, {QUESTION_MAX} at most"
        )));
    }
    let detail = detail.trim();
    let n = detail.chars().count();
    if n > DETAIL_MAX {
        return Err(AppError::usage(format!(
            "detail too long: {n} characters, {DETAIL_MAX} at most"
        )));
    }
    if options.len() > OPTIONS_MAX {
        return Err(AppError::usage(format!(
            "{OPTIONS_MAX} options at most (--option)"
        )));
    }
    let options: Vec<String> = options.iter().map(|o| one_line(o)).collect();
    for o in &options {
        let n = o.chars().count();
        if n == 0 || n > OPTION_MAX {
            return Err(AppError::usage(format!(
                "option of 1 to {OPTION_MAX} characters ({n}): {o}"
            )));
        }
    }
    if let Some(r) = recommended {
        if r < 1 || r as usize > options.len() {
            return Err(AppError::usage(format!(
                "--recommended: number of an option, from 1 to {}",
                options.len()
            )));
        }
    }
    let ref_url = check_ref(ref_url)?;
    let signal = signal.map(str::trim).filter(|s| !s.is_empty());
    if task.is_none() && ref_url.is_none() && signal.is_none() {
        return Err(AppError::usage(
            "ask needs a task, --ref <PR URL> or --signal <fingerprint or family>",
        ));
    }
    let options_json = serde_json::to_string(&options)?;
    write(conn, |tx| {
        let task_id = attach(tx, task, ref_url)?;
        guard_named_task(tx, task, task_id, author, Write::Ask)?;
        if let Some(e) = manual_epic_of_skipper(tx, task_id, author)? {
            return Err(AppError::usage(format!(
                "{author} does not ask a question on manual epic {e}: {ASK_IN_SESSION}"
            )));
        }
        if let Some(t) = todo {
            open_todo(tx, t)?;
        }
        if let Some(s) = signal {
            crate::signals::resolve(tx, s)?;
        }
        let dup: Option<i64> = tx
            .query_row(
                "SELECT id FROM questions WHERE state = 'open' AND author = ?1 AND question = ?2 \
                 AND ((?3 IS NOT NULL AND task_id = ?3) OR (?3 IS NULL AND task_id IS NULL AND ref_url IS ?4 AND signal IS ?5))",
                params![author, question, task_id, ref_url, signal],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(id) = dup {
            return Ok(Err(id));
        }
        tx.execute(
            "INSERT INTO questions (task_id, ref_url, author, question, options, recommended, asked_at, \
             todo_id, detail, signal) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![
                task_id,
                ref_url,
                author,
                question,
                options_json,
                recommended,
                now(),
                todo,
                detail,
                signal
            ],
        )?;
        let id = tx.last_insert_rowid();
        if let Some(t) = task_id {
            touch(tx, t)?;
        }
        Ok(Ok(id))
    })
}

fn open_question(tx: &Connection, id: i64) -> Result<Question> {
    let q = question_by_id(tx, id)?;
    if q.state != "open" {
        return Err(AppError::not_found(format!(
            "no open question: {id} (state {})",
            q.state
        )));
    }
    Ok(q)
}

/// Answers an open question: an option (number from 1) or a free text. The answer
/// closes the question and goes into the history of its task (event `answer`).
pub fn answer_question(
    conn: &mut Connection,
    id: i64,
    option: Option<i64>,
    text: Option<&str>,
    author: &str,
) -> Result<Question> {
    let text = text.map(str::trim).filter(|t| !t.is_empty());
    if option.is_some() == text.is_some() {
        return Err(AppError::usage(
            "one answer: --option <n> or --text, not both",
        ));
    }
    if let Some(t) = text {
        let n = t.chars().count();
        if n > ANSWER_MAX {
            return Err(AppError::usage(format!(
                "answer too long: {n} characters, {ANSWER_MAX} at most"
            )));
        }
    }
    write(conn, |tx| {
        let q = open_question(tx, id)?;
        let answer = match option {
            Some(n) => usize::try_from(n)
                .ok()
                .and_then(|n| n.checked_sub(1))
                .and_then(|i| q.options.get(i))
                .cloned()
                .ok_or_else(|| {
                    AppError::usage(format!(
                        "option {n} missing (the question has {})",
                        q.options.len()
                    ))
                })?,
            None => text.unwrap_or_default().to_string(),
        };
        tx.execute(
            "UPDATE questions SET state = 'answered', answer = ?1, answer_option = ?2, \
             answered_by = ?3, answered_at = ?4 WHERE id = ?5",
            params![answer, option, author, now(), id],
        )?;
        if let Some(t) = q.task_id {
            let body = format!(
                "Question from {}: {}\n\nAnswer: {answer}",
                q.author, q.question
            );
            add_event(tx, t, "answer", &body, author, None, None)?;
            touch(tx, t)?;
            if option.is_some() && answer.starts_with(VALIDATE_OPTION) {
                validate_plan_on_answer(tx, t, &q, author)?;
            }
        }
        let r = q.ref_url.as_deref();
        crate::wakes::record_to(tx, "answer", q.task_id, r, &q.author, author)?;
        question_by_id(tx, id)
    })
}

fn validate_plan_on_answer(tx: &Connection, task: i64, q: &Question, author: &str) -> Result<()> {
    if skipper_epic(&q.author) != Some(task) {
        return Ok(());
    }
    let Some(e) = get(tx, task)? else {
        return Ok(());
    };
    if !e.is_epic() || e.state != "proposed" || !can_validate(author) {
        return Ok(());
    }
    tx.execute("UPDATE tasks SET state = 'ready' WHERE id = ?1", [task])?;
    let body = format!(
        "proposed → ready\n\nPlan approved: answer \"{}\" to question {}.",
        VALIDATE_OPTION, q.id
    );
    add_event(tx, task, "state", &body, author, None, None)?;
    crate::wakes::record(tx, "state", Some(task), None, author)?;
    Ok(())
}

/// Marks an answer as handled. Returns false if it already was.
pub fn handle_question(conn: &mut Connection, id: i64, author: &str) -> Result<bool> {
    write(conn, |tx| {
        let q = question_by_id(tx, id)?;
        match q.state.as_str() {
            "handled" => Ok(false),
            "answered" => {
                tx.execute(
                    "UPDATE questions SET state = 'handled', handled_by = ?1, handled_at = ?2 \
                     WHERE id = ?3",
                    params![author, now(), id],
                )?;
                Ok(true)
            }
            s => Err(AppError::usage(format!(
                "question {id} has no answer to handle (state {s})"
            ))),
        }
    })
}

/// Withdraws an open question, without an answer. The task keeps a trace (event `question`).
pub fn withdraw_question(conn: &mut Connection, id: i64, author: &str) -> Result<Question> {
    write(conn, |tx| withdraw_question_in(tx, id, author, None))
}

/// `withdraw_question` inside the transaction of the caller. `reason`: why the engine withdraws
/// the question, written in the event.
pub fn withdraw_question_in(
    tx: &Connection,
    id: i64,
    author: &str,
    reason: Option<&str>,
) -> Result<Question> {
    let q = open_question(tx, id)?;
    tx.execute(
        "UPDATE questions SET state = 'withdrawn', handled_by = ?1, handled_at = ?2 WHERE id = ?3",
        params![author, now(), id],
    )?;
    if let Some(t) = q.task_id {
        let why = reason.map(|r| format!(" ({r})")).unwrap_or_default();
        let body = format!(
            "Question from {} withdrawn without an answer{why}: {}",
            q.author, q.question
        );
        add_event(tx, t, "question", &body, author, None, None)?;
        touch(tx, t)?;
    }
    question_by_id(tx, id)
}

/// Open questions that name the PR `key` by their `ref_url`, whatever its spelling, the oldest
/// first. A question without a `ref_url` is about its task, not about a PR.
pub fn open_questions_of_pr(conn: &Connection, key: &str) -> Result<Vec<Question>> {
    let mut stmt = conn.prepare(&format!(
        "{QUESTION_SELECT} WHERE state = 'open' AND ref_url IS NOT NULL ORDER BY asked_at, id"
    ))?;
    let rows = stmt.query_map([], Question::from_row)?;
    let all: Vec<Question> = rows.collect::<rusqlite::Result<_>>()?;
    Ok(all
        .into_iter()
        .filter(|q| {
            q.ref_url
                .as_deref()
                .is_some_and(|u| u == key || repos::pr_key(u).as_deref() == Some(key))
        })
        .collect())
}

/// Open questions of a task, the oldest first.
pub fn open_questions_of_task(conn: &Connection, task: i64) -> Result<Vec<Question>> {
    let mut stmt = conn.prepare(&format!(
        "{QUESTION_SELECT} WHERE state = 'open' AND task_id = ?1 ORDER BY asked_at, id"
    ))?;
    let rows = stmt.query_map([task], Question::from_row)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Questions about a signal or a family, by its key, whatever their state, the oldest first.
pub fn questions_of_signal(conn: &Connection, key: &str) -> Result<Vec<Question>> {
    let mut stmt = conn.prepare(&format!(
        "{QUESTION_SELECT} WHERE signal = ?1 ORDER BY asked_at, id"
    ))?;
    let rows = stmt.query_map([key.trim()], Question::from_row)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// A column of the database that a filter reads: the agent of a task, the author of a question,
/// the agent of a pass.
#[derive(Clone, Copy, Debug)]
pub enum Carried {
    TaskAgent,
    QuestionAuthor,
    PassAgent,
}

/// True when a row of the database already carries `name` in the column `column`.
pub fn carries(conn: &Connection, column: Carried, name: &str) -> Result<bool> {
    let sql = match column {
        Carried::TaskAgent => "SELECT 1 FROM tasks WHERE agent = ?1 LIMIT 1",
        Carried::QuestionAuthor => "SELECT 1 FROM questions WHERE author = ?1 LIMIT 1",
        Carried::PassAgent => "SELECT 1 FROM passes WHERE agent = ?1 LIMIT 1",
    };
    Ok(conn
        .query_row(sql, [name], |_| Ok(()))
        .optional()?
        .is_some())
}

/// Questions in the given states (default: open, and answered but not handled), of the given
/// author, the oldest first.
pub fn questions(conn: &Connection, states: &[String], by: Option<&str>) -> Result<Vec<Question>> {
    let default = ["open".to_string(), "answered".to_string()];
    let states = if states.is_empty() {
        &default[..]
    } else {
        states
    };
    let mut args: Vec<Value> = states.iter().map(|s| Value::Text(s.clone())).collect();
    let marks: Vec<String> = (1..=args.len()).map(|i| format!("?{i}")).collect();
    let mut sql = format!("{QUESTION_SELECT} WHERE state IN ({})", marks.join(", "));
    if let Some(a) = by {
        args.push(Value::Text(a.to_string()));
        sql.push_str(&format!(" AND author = ?{}", args.len()));
    }
    sql.push_str(" ORDER BY asked_at, id");
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map(params_from_iter(args), Question::from_row)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Kinds of a to-do: a text to send as is, or an action outside the board (Markdown body).
pub const TODO_KINDS: [&str; 2] = ["send", "do"];
/// States of a to-do. `done` and `dropped` close it.
pub const TODO_STATES: [&str; 3] = ["open", "done", "dropped"];
pub const TODO_TITLE_MAX: usize = 160;
pub const TODO_TARGET_MAX: usize = 160;
/// Body of a to-do, result of `done` and note of `drop`.
pub const TODO_TEXT_MAX: usize = 8000;

/// Action that only the operator does, on a task or on a URL. `result`: the result of `done`, or
/// the note of `drop`.
#[derive(Serialize, Clone, Debug)]
pub struct Todo {
    pub id: i64,
    pub task_id: Option<i64>,
    #[serde(rename = "ref")]
    pub ref_url: Option<String>,
    pub author: String,
    pub kind: String,
    pub title: String,
    pub target: String,
    pub body: String,
    pub wants_result: bool,
    pub state: String,
    pub created_at: String,
    pub result: String,
    pub closed_by: Option<String>,
    pub closed_at: Option<String>,
}

impl Todo {
    fn from_row(r: &Row) -> rusqlite::Result<Todo> {
        Ok(Todo {
            id: r.get(0)?,
            task_id: r.get(1)?,
            ref_url: r.get(2)?,
            author: r.get(3)?,
            kind: r.get(4)?,
            title: r.get(5)?,
            target: r.get(6)?,
            body: r.get(7)?,
            wants_result: r.get::<_, i64>(8)? == 1,
            state: r.get(9)?,
            created_at: r.get(10)?,
            result: r.get(11)?,
            closed_by: r.get(12)?,
            closed_at: r.get(13)?,
        })
    }
}

const TODO_SELECT: &str = "SELECT id, task_id, ref_url, author, kind, title, target, body, \
    wants_result, state, created_at, result, closed_by, closed_at FROM todos";

/// A new to-do, as `csb todo add` gives it.
pub struct NewTodo<'a> {
    pub task: Option<&'a str>,
    pub ref_url: Option<&'a str>,
    pub kind: &'a str,
    pub title: &'a str,
    pub target: &'a str,
    pub body: &'a str,
    pub wants_result: bool,
    /// `--no-task`: a to-do that stands alone, on no task and no URL.
    pub no_task: bool,
    /// `--force`: skips the refusal of a to-do by the skipper of a manual epic on its epic.
    pub force: bool,
}

/// Refuses (code 2) a text longer than `max` characters.
fn check_len(what: &str, text: &str, max: usize) -> Result<()> {
    let n = text.chars().count();
    if n > max {
        return Err(AppError::usage(format!(
            "{what} too long: {n} characters, {max} at most"
        )));
    }
    Ok(())
}

pub fn todo_by_id(conn: &Connection, id: i64) -> Result<Todo> {
    conn.query_row(
        &format!("{TODO_SELECT} WHERE id = ?1"),
        [id],
        Todo::from_row,
    )
    .optional()?
    .ok_or_else(|| AppError::not_found(format!("to-do not found: {id}")))
}

/// The to-do `id`, open: code 1 if unknown, code 2 if done or dropped.
fn open_todo(tx: &Connection, id: i64) -> Result<Todo> {
    let t = todo_by_id(tx, id)?;
    if t.state != "open" {
        return Err(AppError::usage(format!(
            "to-do {id} is not open (state {})",
            t.state
        )));
    }
    Ok(t)
}

/// Adds a to-do for the operator, on a task, on a URL, or on neither (`no_task`). A URL that is the `pr_url` of a task
/// attaches the to-do to that task. Returns `Err(id)` if the same author has an open to-do with
/// the same title on the same task, on the same URL without a task, or on neither.
pub fn todo_add(
    conn: &mut Connection,
    new: &NewTodo,
    author: &str,
) -> Result<std::result::Result<i64, i64>> {
    crate::one_of("--kind", new.kind, &TODO_KINDS)?;
    let title = one_line(new.title);
    if title.is_empty() {
        return Err(AppError::usage("todo add needs --title"));
    }
    check_len("title", &title, TODO_TITLE_MAX)?;
    let target = one_line(new.target);
    check_len("target (--to)", &target, TODO_TARGET_MAX)?;
    if new.body.trim().is_empty() {
        return Err(AppError::usage("todo add needs --body"));
    }
    check_len("body", new.body, TODO_TEXT_MAX)?;
    let ref_url = check_ref(new.ref_url)?;
    if new.no_task && (new.task.is_some() || ref_url.is_some()) {
        return Err(AppError::usage(
            "todo add --no-task takes no task and no --ref",
        ));
    }
    if !new.no_task && new.task.is_none() && ref_url.is_none() {
        return Err(AppError::usage(
            "todo add needs a task, --ref <URL>, or --no-task for a to-do that concerns no task",
        ));
    }
    write(conn, |tx| {
        let task_id = attach(tx, new.task, ref_url)?;
        guard_named_task(tx, new.task, task_id, author, Write::Todo)?;
        if !new.force {
            if let Some(e) = manual_epic_of_skipper(tx, task_id, author)? {
                return Err(AppError::usage(format!(
                    "{author} does not add a to-do on manual epic {e}: {ASK_IN_SESSION}. --force \
                     allows you to create a to-do anyway, only use with explicit confirmation of \
                     the operator"
                )));
            }
        }
        let dup: Option<i64> = tx
            .query_row(
                "SELECT id FROM todos WHERE state = 'open' AND author = ?1 AND title = ?2 \
                 AND ((?3 IS NOT NULL AND task_id = ?3) OR (?3 IS NULL AND task_id IS NULL \
                 AND (ref_url = ?4 OR (?4 IS NULL AND ref_url IS NULL))))",
                params![author, title, task_id, ref_url],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(id) = dup {
            return Ok(Err(id));
        }
        tx.execute(
            "INSERT INTO todos (task_id, ref_url, author, kind, title, target, body, wants_result, \
             created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                task_id,
                ref_url,
                author,
                new.kind,
                title,
                target,
                new.body,
                new.wants_result as i64,
                now()
            ],
        )?;
        let id = tx.last_insert_rowid();
        if let Some(t) = task_id {
            touch(tx, t)?;
        }
        Ok(Ok(id))
    })
}

/// Closes an open to-do (`done` or `dropped`), keeps `text` (result or note) and writes the
/// `todo` event of its task.
fn close_todo(tx: &Connection, t: &Todo, state: &str, text: &str, author: &str) -> Result<Todo> {
    tx.execute(
        "UPDATE todos SET state = ?1, result = ?2, closed_by = ?3, closed_at = ?4 WHERE id = ?5",
        params![state, text, author, now(), t.id],
    )?;
    if let Some(task) = t.task_id {
        let mut body = format!("To do {} {state}: {}", t.id, t.title);
        if !text.is_empty() {
            let label = if state == "done" { "Result" } else { "Note" };
            body.push_str(&format!("\n\n{label}:\n{text}"));
        }
        add_event(tx, task, "todo", &body, author, None, None)?;
        touch(tx, task)?;
    }
    if state == "done" {
        let r = t.ref_url.as_deref();
        crate::wakes::record_to(tx, "todo-done", t.task_id, r, &t.author, author)?;
    }
    todo_by_id(tx, t.id)
}

/// Marks an open to-do done, with its result. Only the operator (code 2 for another author).
pub fn todo_done(
    conn: &mut Connection,
    id: i64,
    result: Option<&str>,
    author: &str,
) -> Result<Todo> {
    if !OPERATOR_AUTHORS.contains(&author) {
        return Err(AppError::usage(format!(
            "{author} does not mark to-do {id} done: only the operator does"
        )));
    }
    let result = result.map(str::trim).unwrap_or_default();
    check_len("result", result, TODO_TEXT_MAX)?;
    write(conn, |tx| {
        let t = open_todo(tx, id)?;
        close_todo(tx, &t, "done", result, author)
    })
}

/// Drops an open to-do, with an optional note. The operator or the author of the to-do (code 2
/// for another author).
pub fn todo_drop(conn: &mut Connection, id: i64, note: Option<&str>, author: &str) -> Result<Todo> {
    let note = note.map(str::trim).unwrap_or_default();
    check_len("note", note, TODO_TEXT_MAX)?;
    write(conn, |tx| {
        let t = todo_by_id(tx, id)?;
        if !OPERATOR_AUTHORS.contains(&author) && author != t.author {
            return Err(AppError::usage(format!(
                "{author} does not drop to-do {id}: only the operator and its author ({}) do",
                t.author
            )));
        }
        let t = open_todo(tx, id)?;
        close_todo(tx, &t, "dropped", note, author)
    })
}

/// To-dos in the given states (all states when empty), of a task when given, the oldest first.
pub fn todos(conn: &Connection, states: &[&str], task: Option<i64>) -> Result<Vec<Todo>> {
    let mut args: Vec<Value> = Vec::new();
    let mut sql = format!("{TODO_SELECT} WHERE 1 = 1");
    if !states.is_empty() {
        let marks: Vec<String> = states
            .iter()
            .map(|st| {
                args.push(Value::Text(st.to_string()));
                format!("?{}", args.len())
            })
            .collect();
        sql.push_str(&format!(" AND state IN ({})", marks.join(", ")));
    }
    if let Some(t) = task {
        args.push(Value::Integer(t));
        sql.push_str(&format!(" AND task_id = ?{}", args.len()));
    }
    sql.push_str(" ORDER BY created_at, id");
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map(params_from_iter(args), Todo::from_row)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Health score of a PR for a reviewed sha, written before the review pawns: history, read only
/// by its id (`GET /api/health/<id>`). `task_id`: the task whose `pr_url` it is.
#[derive(Serialize, Clone, Debug)]
pub struct Health {
    pub id: i64,
    pub pr_url: String,
    pub sha: String,
    pub score: i64,
    pub reason: String,
    pub detail: String,
    pub author: String,
    pub at: String,
    pub task_id: Option<i64>,
    pub closed_at: Option<String>,
    pub closed_reason: Option<String>,
}

const HEALTH_SELECT: &str = "SELECT h.id, h.pr_url, h.sha, h.score, h.reason, h.detail, h.author, h.at, \
    (SELECT t.id FROM tasks t WHERE t.pr_url = h.pr_url ORDER BY t.updated_at DESC, t.id DESC LIMIT 1), \
    c.at, c.reason \
    FROM health h LEFT JOIN health_closed c ON c.pr_url = h.pr_url";

impl Health {
    fn from_row(r: &Row) -> rusqlite::Result<Health> {
        Ok(Health {
            id: r.get(0)?,
            pr_url: r.get(1)?,
            sha: r.get(2)?,
            score: r.get(3)?,
            reason: r.get(4)?,
            detail: r.get(5)?,
            author: r.get(6)?,
            at: r.get(7)?,
            task_id: r.get(8)?,
            closed_at: r.get(9)?,
            closed_reason: r.get(10)?,
        })
    }
}

/// One score by its id, with its detail. None if the id is unknown.
pub fn health_by_id(conn: &Connection, id: i64) -> Result<Option<Health>> {
    Ok(conn
        .query_row(
            &format!("{HEALTH_SELECT} WHERE h.id = ?1"),
            [id],
            Health::from_row,
        )
        .optional()?)
}

/// Changes when another process commits a write.
pub fn data_version(conn: &Connection) -> Result<i64> {
    Ok(conn.query_row("PRAGMA data_version", [], |r| r.get(0))?)
}

/// In-memory database, migrated, for the unit tests of the other modules.
#[cfg(test)]
pub fn memory() -> Connection {
    let mut c = Connection::open_in_memory().unwrap();
    migrate(&mut c, Path::new(":memory:")).unwrap();
    c
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mem() -> Connection {
        memory()
    }

    /// A version 21 database: the table of the questions as it was, with its `CHECK`.
    fn v21() -> Connection {
        let c = mem();
        c.execute_batch(
            "DROP TABLE questions;
             CREATE TABLE questions (
               id            INTEGER PRIMARY KEY,
               task_id       INTEGER REFERENCES tasks (id) ON DELETE CASCADE,
               ref_url       TEXT CHECK (ref_url IS NULL OR ref_url LIKE 'https://%' OR ref_url LIKE 'http://%'),
               author        TEXT NOT NULL,
               question      TEXT NOT NULL,
               options       TEXT NOT NULL DEFAULT '[]',
               recommended   INTEGER,
               state         TEXT NOT NULL DEFAULT 'open'
                             CHECK (state IN ('open', 'answered', 'handled', 'withdrawn')),
               asked_at      TEXT NOT NULL,
               answer        TEXT,
               answer_option INTEGER,
               answered_by   TEXT,
               answered_at   TEXT,
               handled_by    TEXT,
               handled_at    TEXT,
               todo_id       INTEGER REFERENCES todos (id),
               detail        TEXT NOT NULL DEFAULT '',
               CHECK (task_id IS NOT NULL OR ref_url IS NOT NULL)
             );
             CREATE INDEX questions_state ON questions (state);
             PRAGMA user_version = 21;",
        )
        .unwrap();
        c
    }

    /// v21 → v22: every question stays as it was, without a signal; a signal alone is enough.
    #[test]
    fn migration_v21_adds_the_signal_of_a_question() {
        let mut old = v21();
        old.execute_batch(
            "INSERT INTO questions VALUES
               (3, NULL, 'https://github.com/acme/app/pull/7', 'reviewer', 'Merge?', '[\"Yes\",\"No\"]', 1,
                'handled', 'a', 'Yes', 1, 'board', 'b', 'reviewer', 'c', NULL, 'why');",
        )
        .unwrap();
        let rows = |c: &Connection| -> String {
            c.query_row(
                "SELECT json_array(id, task_id, ref_url, author, question, options, recommended, state,
                                   asked_at, answer, answer_option, answered_by, answered_at, handled_by,
                                   handled_at, todo_id, detail) FROM questions",
                [],
                |r| r.get(0),
            )
            .unwrap()
        };
        let before = rows(&old);
        migrate(&mut old, Path::new(":memory:")).unwrap();
        assert_eq!(user_version(&old).unwrap(), SCHEMA_VERSION);
        assert_eq!(shape(&old), shape(&mem()), "migrated v21 = fresh schema");
        assert_eq!(rows(&old), before);
        assert_eq!(question_by_id(&old, 3).unwrap().signal, None);
        let insert = |cols: &str, vals: &str| {
            old.execute(
                &format!("INSERT INTO questions (author, question, asked_at{cols}) VALUES ('a', 'q', 'd'{vals})"),
                [],
            )
        };
        assert!(insert(", signal", ", 'tool:x'").is_ok());
        assert!(insert("", "").is_err(), "attached to nothing");
    }

    /// A fresh database brought back to version 20.
    fn v20() -> Connection {
        let c = v21();
        c.execute_batch(
            "ALTER TABLE schedules DROP COLUMN model;
             ALTER TABLE wakes DROP COLUMN model;
             PRAGMA user_version = 20;",
        )
        .unwrap();
        c
    }

    /// v20 → v21: every schedule and every wake stays as it was, without a model.
    #[test]
    fn migration_v20_adds_the_model_of_a_schedule() {
        let mut old = v20();
        old.execute_batch(
            "INSERT INTO schedules (target_kind, target, cron, enabled, reason, author, created_at,
                                    last_fired_at, last_result, last_detail, start_at)
               VALUES ('resident', 'captain', '0 9 * * 1-5', 1, 'rhythm', 'cli', 'a', 'b', 'fired', 'd', 'e');
             INSERT INTO schedules (target_kind, target, at, enabled, author, created_at)
               VALUES ('skipper', '12', '2026-12-22T09:00:00Z', 0, 'skipper-12', 'c');
             INSERT INTO wakes (agent, kind, at, schedule_id) VALUES ('captain', 'scheduled', 'a', 1);
             INSERT INTO wakes (agent, kind, at, state, session, skip_checks)
               VALUES ('captain', 'note', 'b', 'delivered', 's', 1);",
        )
        .unwrap();
        let rows = |c: &Connection| -> Vec<String> {
            c.prepare(
                "SELECT json_array(id, target_kind, target, cron, at, enabled, reason, author,
                                   created_at, last_fired_at, last_result, last_detail, start_at)
                   FROM schedules
                 UNION ALL
                 SELECT json_array(id, agent, kind, at, state, session, schedule_id, skip_checks)
                   FROM wakes",
            )
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .map(|x| x.unwrap())
            .collect()
        };
        let before = rows(&old);
        migrate(&mut old, Path::new(":memory:")).unwrap();
        assert_eq!(user_version(&old).unwrap(), SCHEMA_VERSION);
        assert_eq!(shape(&old), shape(&mem()), "migrated v20 = fresh schema");
        assert_eq!((before.len(), rows(&old)), (4, before));
        let named: i64 = old
            .query_row(
                "SELECT (SELECT COUNT(model) FROM schedules) + (SELECT COUNT(model) FROM wakes)",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(named, 0);
    }

    /// A fresh database brought back to version 19.
    fn v19() -> Connection {
        let c = v20();
        c.execute_batch(
            "ALTER TABLE schedules DROP COLUMN start_at;
             PRAGMA user_version = 19;",
        )
        .unwrap();
        c
    }

    /// v19 → v20: every schedule stays as it was, with no start.
    #[test]
    fn migration_v19_adds_the_start_of_a_schedule() {
        let mut old = v19();
        old.execute_batch(
            "INSERT INTO schedules (target_kind, target, cron, enabled, reason, author, created_at,
                                    last_fired_at, last_result, last_detail)
               VALUES ('resident', 'captain', '0 9 * * 1-5', 1, 'rhythm', 'cli', 'a', 'b', 'fired', 'd');
             INSERT INTO schedules (target_kind, target, at, enabled, author, created_at)
               VALUES ('skipper', '12', '2026-12-22T09:00:00Z', 0, 'skipper-12', 'c');",
        )
        .unwrap();
        let rows = |c: &Connection| -> Vec<String> {
            c.prepare(
                "SELECT json_array(id, target_kind, target, cron, at, enabled, reason, author,
                                   created_at, last_fired_at, last_result, last_detail)
                   FROM schedules ORDER BY id",
            )
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .map(|x| x.unwrap())
            .collect()
        };
        let before = rows(&old);
        migrate(&mut old, Path::new(":memory:")).unwrap();
        assert_eq!(user_version(&old).unwrap(), SCHEMA_VERSION);
        assert_eq!(shape(&old), shape(&mem()), "migrated v19 = fresh schema");
        assert_eq!((before.len(), rows(&old)), (2, before));
        let started: i64 = old
            .query_row("SELECT COUNT(start_at) FROM schedules", [], |r| r.get(0))
            .unwrap();
        assert_eq!(started, 0);
    }

    /// A fresh database brought back to version 18.
    fn v18() -> Connection {
        let c = v19();
        c.execute_batch(
            "ALTER TABLE wakes DROP COLUMN skip_checks;
             ALTER TABLE wakes DROP COLUMN skip_interval;
             PRAGMA user_version = 18;",
        )
        .unwrap();
        c
    }

    /// v18 → v19: a pending wake stays, with no hold lifted.
    #[test]
    fn migration_v18_adds_the_lifted_holds() {
        let mut old = v18();
        old.execute_batch(
            "INSERT INTO wakes (agent, kind, at) VALUES ('captain', 'pr-merged', 'a');",
        )
        .unwrap();
        migrate(&mut old, Path::new(":memory:")).unwrap();
        assert_eq!(user_version(&old).unwrap(), SCHEMA_VERSION);
        assert_eq!(shape(&old), shape(&mem()), "migrated v18 = fresh schema");
        let row: (String, i64, i64) = old
            .query_row(
                "SELECT state, skip_interval, skip_checks FROM wakes",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
        assert_eq!(row, ("pending".into(), 0, 0));
    }

    /// A fresh database brought back to version 17.
    fn v17() -> Connection {
        let c = v18();
        c.execute_batch(
            "ALTER TABLE prs DROP COLUMN title;
             ALTER TABLE prs DROP COLUMN review;
             ALTER TABLE prs DROP COLUMN open_threads;
             ALTER TABLE prs DROP COLUMN merged_at;
             PRAGMA user_version = 17;",
        )
        .unwrap();
        c
    }

    /// v17 → v18: a PR of the snapshot stays, with an empty title and no merge date.
    #[test]
    fn migration_v17_adds_the_fields_of_the_view_prs() {
        let mut old = v17();
        old.execute_batch(
            "INSERT INTO prs (pr_key, repo, branch, sha, state, draft, checks, conflict, comments,
                              reviews, threads, thread_comments, seen_at, sha_at)
               VALUES ('https://github.com/acme/app/pull/1', 'app', 'b', 'abc1234', 'merged',
                       0, 'none', 0, 0, 0, 3, 3, 'a', 'a');",
        )
        .unwrap();
        migrate(&mut old, Path::new(":memory:")).unwrap();
        assert_eq!(user_version(&old).unwrap(), SCHEMA_VERSION);
        assert_eq!(shape(&old), shape(&mem()), "migrated v17 = fresh schema");
        let row: (String, String, i64, Option<String>, i64) = old
            .query_row(
                "SELECT title, review, open_threads, merged_at, threads FROM prs",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )
            .unwrap();
        assert_eq!(row, (String::new(), "none".into(), 0, None, 3));
    }

    /// A fresh database brought back to version 16.
    fn v16() -> Connection {
        let c = v17();
        c.execute_batch(
            "DROP TABLE schedules;
             ALTER TABLE wakes DROP COLUMN schedule_id;
             PRAGMA user_version = 16;",
        )
        .unwrap();
        c
    }

    /// Spec `schedules`, "Database of version 16": v16 → v17 creates the table of the schedules and
    /// one disabled schedule per declared source, and keeps every row.
    #[test]
    fn migration_v16_adds_the_schedules_of_the_sources() {
        let root = std::env::temp_dir().join(format!("csb-v16-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("collectors")).unwrap();
        std::fs::create_dir_all(root.join("local/collectors")).unwrap();
        std::fs::write(root.join("collectors/patterns.json"), "{}").unwrap();
        std::fs::write(root.join("local/collectors/usage.json"), "{}").unwrap();
        let path = root.join("board.db");
        {
            let fresh = v16();
            fresh
                .execute_batch(&format!(
                    "INSERT INTO tasks (fingerprint, title, agent, state, created_at, updated_at)
                       VALUES ('t:1', 'Task', 'captain', 'ready', 'a', 'a');
                     INSERT INTO wakes (agent, kind, task_id, at) VALUES ('captain', 'note', 1, 'a');
                     VACUUM INTO '{}';",
                    path.display()
                ))
                .unwrap();
        }
        let c = open(&path).unwrap();
        assert_eq!(user_version(&c).unwrap(), SCHEMA_VERSION);
        assert_eq!(shape(&c), shape(&mem()), "migrated v16 = fresh schema");
        let rows: Vec<(String, String, String, i64, String)> = c
            .prepare("SELECT target_kind, target, cron, enabled, reason FROM schedules ORDER BY id")
            .unwrap()
            .query_map([], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
            })
            .unwrap()
            .map(|x| x.unwrap())
            .collect();
        let want = |t: &str| {
            (
                "collector".to_string(),
                t.to_string(),
                "0 8 * * 1-5".to_string(),
                0,
                "created by the migration".to_string(),
            )
        };
        assert_eq!(rows, vec![want("patterns"), want("usage")]);
        let kept: (i64, i64) = c
            .query_row(
                "SELECT (SELECT COUNT(*) FROM tasks), (SELECT COUNT(*) FROM wakes)",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(kept, (1, 1), "every former row");
        drop(c);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A fresh database brought back to version 15.
    fn v15() -> Connection {
        let c = v16();
        c.execute_batch(
            "ALTER TABLE signal_declines DROP COLUMN count;
             PRAGMA user_version = 15;",
        )
        .unwrap();
        c
    }

    /// v15 → v16: the column `count` of a decline; a row that exists was declined once.
    #[test]
    fn migration_v15_counts_the_declines() {
        let mut old = v15();
        old.execute_batch(
            "INSERT INTO signal_declines (key, at, author)
               VALUES ('sentry:A', '2026-12-01T00:00:00Z', 'captain');",
        )
        .unwrap();
        migrate(&mut old, Path::new(":memory:")).unwrap();
        assert_eq!(user_version(&old).unwrap(), SCHEMA_VERSION);
        assert_eq!(shape(&old), shape(&mem()), "migrated v15 = fresh schema");
        let row: (String, String, i64) = old
            .query_row("SELECT key, at, count FROM signal_declines", [], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })
            .unwrap();
        assert_eq!(
            row,
            ("sentry:A".into(), "2026-12-01T00:00:00Z".into(), 1),
            "the date kept, declined once"
        );
    }

    /// A fresh database brought back to version 14.
    fn v14() -> Connection {
        let c = v15();
        c.execute_batch(
            "ALTER TABLE tasks DROP COLUMN closing_at;
             PRAGMA user_version = 14;",
        )
        .unwrap();
        c
    }

    /// v14 → v15: the column `closing_at`, null for every task; every row stays.
    #[test]
    fn migration_v14_adds_the_closing_date() {
        let mut old = v14();
        old.execute_batch(
            "INSERT INTO tasks (fingerprint, title, agent, state, created_at, updated_at)
               VALUES ('epic:1', 'Epic', 'skipper', 'in-progress', '2026-12-01T00:00:00Z',
                       '2026-12-01T00:00:00Z');
             INSERT INTO events (task_id, at, author, kind, body)
               VALUES (1, '2026-12-01T00:00:00Z', 'cli', 'created', 'Created.');",
        )
        .unwrap();
        migrate(&mut old, Path::new(":memory:")).unwrap();
        assert_eq!(user_version(&old).unwrap(), SCHEMA_VERSION);
        assert_eq!(shape(&old), shape(&mem()), "migrated v14 = fresh schema");
        let t = get(&old, 1).unwrap().unwrap();
        assert_eq!((t.state.as_str(), t.closing_at), ("in-progress", None));
        assert_eq!(events_of(&old, 1).unwrap().len(), 1, "every event kept");
    }

    fn v13() -> Connection {
        let c = v14();
        c.execute_batch(
            "ALTER TABLE wakes DROP COLUMN reason;
             ALTER TABLE wakes DROP COLUMN tick_at;
             PRAGMA user_version = 13;",
        )
        .unwrap();
        c
    }

    /// v13 → v14: the two columns of a wake; every wake stays, and a delivered wake takes its
    /// delivery time as its tick time.
    #[test]
    fn migration_v13_adds_the_tick_and_the_reason_of_a_wake() {
        let mut old = v13();
        old.execute_batch(
            "INSERT INTO wakes (agent, kind, at, state, session, delivered_at)
               VALUES ('captain', 'answer', '2026-12-01T07:00:00Z', 'delivered', 's1',
                       '2026-12-01T07:02:00Z');
             INSERT INTO wakes (agent, kind, at, state)
               VALUES ('captain', 'note', '2026-12-01T07:00:00Z', 'dropped');
             INSERT INTO wakes (agent, kind, at) VALUES ('captain', 'state', '2026-12-01T08:00:00Z');",
        )
        .unwrap();
        migrate(&mut old, Path::new(":memory:")).unwrap();
        assert_eq!(user_version(&old).unwrap(), SCHEMA_VERSION);
        assert_eq!(shape(&old), shape(&mem()), "migrated v13 = fresh schema");
        let rows: Vec<(String, Option<String>, String)> = old
            .prepare("SELECT state, tick_at, reason FROM wakes ORDER BY id")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap()
            .map(|x| x.unwrap())
            .collect();
        assert_eq!(
            rows,
            [
                (
                    "delivered".into(),
                    Some("2026-12-01T07:02:00Z".into()),
                    String::new()
                ),
                ("dropped".into(), None, String::new()),
                ("pending".into(), None, String::new()),
            ]
        );
    }

    /// A fresh database brought back to version 12: the start of the older migration tests.
    fn v12() -> Connection {
        let c = v13();
        c.execute_batch(
            "DROP TABLE signal_declines;
             DROP INDEX tasks_follows;
             ALTER TABLE tasks DROP COLUMN follows;
             PRAGMA user_version = 12;",
        )
        .unwrap();
        c
    }

    /// v12 → v13: the table of the declines and the column `follows`; every row stays.
    #[test]
    fn migration_v12_adds_the_declines_and_the_follow_up() {
        let mut old = v12();
        old.execute_batch(
            "INSERT INTO tasks (fingerprint, title, agent, state, created_at, updated_at)
               VALUES ('sentry:A', 'Fix A', 'sentinel', 'merged', '2026-12-01T00:00:00Z',
                       '2026-12-01T00:00:00Z');
             INSERT INTO signals (fingerprint, agent, title, first_day, last_day)
               VALUES ('sentry:A', 'sentinel', 'A', '2026-12-01', '2026-12-02');
             INSERT INTO signal_annotations (key, body, author, at)
               VALUES ('sentry:A', 'Context.', 'sentinel', '2026-12-02T00:00:00Z');",
        )
        .unwrap();
        migrate(&mut old, Path::new(":memory:")).unwrap();
        assert_eq!(user_version(&old).unwrap(), SCHEMA_VERSION);
        assert_eq!(shape(&old), shape(&mem()), "migrated v12 = fresh schema");
        let t = get(&old, 1).unwrap().unwrap();
        assert_eq!((t.title.as_str(), t.state.as_str()), ("Fix A", "merged"));
        assert_eq!((t.follows, t.followed_by), (None, None));
        let n: i64 = old
            .query_row(
                "SELECT (SELECT count(*) FROM signals) + (SELECT count(*) FROM signal_annotations) \
                 + (SELECT count(*) FROM signal_declines)",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(n, 2, "rows kept, no decline");
    }

    fn base() -> Fields {
        let mut f = Fields::default();
        f.set("fingerprint", "sentry:X-1");
        f.set("title", "fix(x): y");
        f.set("agent", "sentinel");
        f.set("complexity", "easy");
        f
    }

    /// A closed task of `fingerprint` and agent `agent`, with its PR when merged.
    fn closed(c: &mut Connection, fingerprint: &str, agent: &str, state: &str) -> i64 {
        let mut f = base();
        f.set("fingerprint", fingerprint);
        f.set("agent", agent);
        let id = add_task(c, f, "t").ok().unwrap();
        let mut s = Fields::default();
        s.set("state", state);
        if state == "merged" {
            s.set_opt(
                "pr_url",
                Some("https://github.com/acme/app/pull/123".into()),
            );
        }
        update_task(c, &id.to_string(), s, "board", None).unwrap();
        id
    }

    fn follow(c: &mut Connection, id: i64, author: &str, fields: Fields) -> Result<i64> {
        match add_follow_up(c, &id.to_string(), fields, author) {
            Ok(n) => Ok(n),
            Err(AddError::Other(e)) => Err(e),
            Err(AddError::Duplicate(t)) => Err(AppError::duplicate(format!("dup {}", t.id))),
        }
    }

    fn try_fields() -> Fields {
        let mut f = Fields::default();
        f.set("title", "fix: second try");
        f.set("complexity", "easy");
        f
    }

    /// Spec `tasks` "Second try after a merge", "Third try", "Open task", "Already followed",
    /// "Sensor adds a follow-up", "Agent kept", "Epic".
    #[test]
    fn follow_up_rules() {
        residents::install(residents::Residents::fixture());
        let mut c = mem();
        let first = closed(&mut c, "sentry:APP-1", "sentinel", "merged");
        let second = follow(&mut c, first, "captain", try_fields()).unwrap();
        let t = get(&c, second).unwrap().unwrap();
        assert_eq!(
            (
                t.fingerprint.as_str(),
                t.follows,
                t.agent.as_str(),
                t.state.as_str()
            ),
            ("sentry:APP-1#2", Some(first), "sentinel", "proposed")
        );
        let f = get(&c, first).unwrap().unwrap();
        assert_eq!((f.state.as_str(), f.followed_by), ("merged", Some(second)));
        assert_eq!(
            f.pr_url.as_deref(),
            Some("https://github.com/acme/app/pull/123")
        );
        let err = follow(&mut c, first, "captain", try_fields()).unwrap_err();
        assert_eq!(err.code, 3, "already followed");
        assert!(
            err.message.contains(&format!("task {second}")),
            "{}",
            err.message
        );
        let err = follow(&mut c, second, "captain", try_fields()).unwrap_err();
        assert_eq!(err.code, 2, "open task: {}", err.message);
        let mut s = Fields::default();
        s.set("state", "ignored");
        update_task(&mut c, &second.to_string(), s, "captain", None).unwrap();
        let mut other = try_fields();
        other.set("agent", "listener");
        let third = follow(&mut c, second, "board", other).unwrap();
        let t = get(&c, third).unwrap().unwrap();
        assert_eq!(
            (t.fingerprint.as_str(), t.agent.as_str()),
            ("sentry:APP-1#3", "listener")
        );
        let lone = closed(&mut c, "sentry:B", "sentinel", "ignored");
        for author in ["sentinel", "skipper-1", "pawn-3"] {
            let err = follow(&mut c, lone, author, try_fields()).unwrap_err();
            assert_eq!(err.code, 2, "{author}");
        }
        let mut fp = try_fields();
        fp.set("fingerprint", "x:1");
        assert_eq!(follow(&mut c, lone, "captain", fp).unwrap_err().code, 2);
        let epic = add_auto_epic(&mut c, "E", "cli");
        let mut s = Fields::default();
        s.set("state", "ignored");
        update_task(&mut c, &epic.to_string(), s, "board", None).unwrap();
        assert_eq!(
            follow(&mut c, epic, "board", try_fields())
                .unwrap_err()
                .code,
            2
        );
        let mut sub = base();
        sub.set("fingerprint", "sub:1");
        sub.set_int("parent_id", epic);
        sub.set("state", "merged");
        let sub = add_task(&mut c, sub, "board").ok().unwrap();
        assert_eq!(
            follow(&mut c, sub, "board", try_fields()).unwrap_err().code,
            2
        );
        let mut f = Fields::default();
        f.set_int("follows", first);
        assert_eq!(
            update_task(&mut c, &lone.to_string(), f, "board", None)
                .unwrap_err()
                .code,
            2,
            "set at the creation only"
        );
        assert_eq!(get(&c, lone).unwrap().unwrap().follows, None);
    }

    /// Spec `tasks` "Task without an earlier try", and the earlier try of a follow-up.
    #[test]
    fn earlier_try_names_the_followed_task() {
        residents::install(residents::Residents::fixture());
        let mut c = mem();
        let first = closed(&mut c, "sentry:E", "sentinel", "merged");
        assert!(earlier_try(&c, &get(&c, first).unwrap().unwrap())
            .unwrap()
            .is_none());
        let next = follow(&mut c, first, "captain", try_fields()).unwrap();
        let e = earlier_try(&c, &get(&c, next).unwrap().unwrap())
            .unwrap()
            .unwrap();
        assert_eq!((e.id, e.state.as_str()), (first, "merged"));
        assert_eq!(
            e.pr_url.as_deref(),
            Some("https://github.com/acme/app/pull/123")
        );
        let merged_at = entered_at(&c, &get(&c, first).unwrap().unwrap(), "merged").unwrap();
        assert_eq!(e.at, merged_at);
        let v = serde_json::to_value(get(&c, first).unwrap().unwrap()).unwrap();
        assert_eq!(
            (&v["follows"], &v["followed_by"]),
            (&serde_json::Value::Null, &next.into())
        );
    }

    fn open_pr(c: &Connection, n: i64) {
        c.execute(
            "INSERT INTO prs (pr_key, repo, branch, sha, state, draft, checks, conflict, comments, \
             reviews, threads, thread_comments, seen_at) \
             VALUES (?1, 'acme/app', 'b', 's', 'open', 0, 'none', 0, 0, 0, 0, 0, 'x')",
            [format!("https://github.com/acme/app/pull/{n}")],
        )
        .unwrap();
    }

    /// A simple task in `state` with the lock of a pawn.
    fn pawn_at_work(c: &mut Connection, fingerprint: &str, state: &str) -> i64 {
        let mut f = base();
        f.set("fingerprint", fingerprint);
        f.set("state", state);
        let id = add_task(c, f, "t").ok().unwrap();
        let note = format!("{PAWN_LOCK_NOTE}abc");
        take_lock(c, &id.to_string(), 60, &note, "captain")
            .unwrap()
            .ok()
            .unwrap();
        id
    }

    /// Spec `agent-launch` "Count", "PR of a subtask", "No limit".
    #[test]
    fn slots_count_the_open_prs_and_the_pawns_without_a_pr() {
        let mut c = mem();
        for n in 1..=11 {
            open_pr(&c, n);
        }
        c.execute(
            "INSERT INTO prs (pr_key, repo, branch, sha, state, draft, checks, conflict, comments, \
             reviews, threads, thread_comments, seen_at) \
             VALUES ('https://github.com/acme/app/pull/99', 'acme/app', 'b', 's', 'merged', 0, \
             'none', 0, 0, 0, 0, 0, 'x')",
            [],
        )
        .unwrap();
        pawn_at_work(&mut c, "a:1", "in-progress");
        pawn_at_work(&mut c, "a:2", "ready");
        let with_pr = pawn_at_work(&mut c, "a:3", "in-progress");
        let mut f = Fields::default();
        f.set_opt("pr_url", Some("https://github.com/acme/app/pull/1".into()));
        update_task(&mut c, &with_pr.to_string(), f, "board", None).unwrap();
        let mut f = base();
        f.set("fingerprint", "a:4");
        f.set("state", "in-progress");
        add_task(&mut c, f, "t").ok().unwrap();
        let epic = epic_ready(&mut c);
        let mut sub = base();
        sub.set("fingerprint", "sub:1");
        sub.set_int("parent_id", epic);
        sub.set("state", "ready");
        let sub = add_task(&mut c, sub, "cli").ok().unwrap();
        take_lock(
            &mut c,
            &sub.to_string(),
            60,
            &format!("{PAWN_LOCK_NOTE}x"),
            "admiral",
        )
        .unwrap()
        .ok()
        .unwrap();
        let s = slots(&c, Some(15)).unwrap();
        assert_eq!(
            s,
            Slots {
                open: 11,
                starting: 2,
                used: 13,
                max: Some(15),
                free: Some(2)
            }
        );
        assert!(!s.full());
        assert_eq!(
            s.line(),
            "13 / 15 PR slots used, 2 free (11 open PRs, 2 pawns without a PR yet)"
        );
        open_pr(&c, 123);
        open_pr(&c, 124);
        let s = slots(&c, Some(15)).unwrap();
        assert_eq!(
            (s.used, s.free, s.full()),
            (15, Some(0), true),
            "the PR of a subtask uses a slot"
        );
        assert_eq!(slots(&c, Some(10)).unwrap().free, Some(0), "never below 0");
        let v = serde_json::to_value(slots(&c, None).unwrap()).unwrap();
        assert_eq!(
            (&v["max"], &v["free"], &v["used"]),
            (
                &serde_json::Value::Null,
                &serde_json::Value::Null,
                &15.into()
            )
        );
        assert!(!slots(&c, None).unwrap().full(), "no limit");
    }

    #[test]
    fn add_then_duplicate() {
        let mut c = mem();
        let id = add_task(&mut c, base(), "t").ok().unwrap();
        assert!(matches!(add_task(&mut c, base(), "t"), Err(AddError::Duplicate(t)) if t.id == id));
        assert_eq!(events_of(&c, id).unwrap()[0].kind, "created");
    }

    #[test]
    fn edit_note_only_for_person_notes() {
        let mut c = mem();
        let id = add_task(&mut c, base(), "t").ok().unwrap();
        add_event_to(&mut c, "sentry:X-1", "note", "before", "board", None, None).unwrap();
        add_event_to(
            &mut c,
            "sentry:X-1",
            "note",
            "agent",
            "reviewer",
            None,
            None,
        )
        .unwrap();
        let evs = events_of(&c, id).unwrap();
        let (mine, other, creation) = (evs[1].clone(), evs[2].clone(), evs[0].clone());
        assert_eq!(edit_note(&mut c, mine.id, "after", "board").unwrap(), id);
        let after = events_of(&c, id).unwrap();
        assert_eq!(
            (after[1].body.as_str(), after[1].at.as_str()),
            ("after", mine.at.as_str())
        );
        assert_eq!(
            edit_note(&mut c, other.id, "x", "board").unwrap_err().code,
            2
        );
        assert_eq!(
            edit_note(&mut c, creation.id, "x", "board")
                .unwrap_err()
                .code,
            2
        );
        assert_eq!(
            edit_note(&mut c, mine.id, "x", "reviewer")
                .unwrap_err()
                .code,
            2
        );
        assert_eq!(edit_note(&mut c, mine.id, "  ", "cli").unwrap_err().code, 2);
        assert_eq!(edit_note(&mut c, 999, "x", "cli").unwrap_err().code, 1);
        assert_eq!(events_of(&c, id).unwrap()[2].body, "agent");
    }

    fn set_state(c: &mut Connection, id: i64, state: &str, by: &str) -> Result<(i64, Vec<String>)> {
        let mut f = Fields::default();
        f.set("state", state);
        update_task(c, &id.to_string(), f, by, None)
    }

    #[test]
    fn pause_and_resume_from_each_state() {
        let mut c = mem();
        let id = add_task(&mut c, base(), "t").ok().unwrap();
        for (from, back) in [
            ("proposed", "proposed"),
            ("ready", "ready"),
            ("in-progress", "in-progress"),
            ("in-review", "in-review"),
            ("ignored", "proposed"),
        ] {
            set_state(&mut c, id, from, "board").unwrap();
            assert_eq!(
                pause(&mut c, &id.to_string(), "board", None).unwrap(),
                (id, false)
            );
            let t = get(&c, id).unwrap().unwrap();
            assert_eq!(t.state, PAUSED, "{from}");
            assert_eq!(t.paused_from.as_deref(), Some(from));
            assert!(t.paused_at.is_some());
            assert!(!t.is_closed());
            let (_, to) = resume(&mut c, &id.to_string(), "board", None).unwrap();
            assert_eq!(to, back, "{from}");
            let t = get(&c, id).unwrap().unwrap();
            assert_eq!(t.state, back);
            assert!(t.paused_at.is_none() && t.paused_from.is_none());
        }
        let evs = events_of(&c, id).unwrap();
        assert!(evs
            .iter()
            .any(|e| e.kind == "state" && e.body == "ignored → paused"));
        assert!(evs
            .iter()
            .any(|e| e.kind == "state" && e.body == "paused → proposed"));
        assert_eq!(
            resume(&mut c, &id.to_string(), "board", None)
                .unwrap_err()
                .code,
            2,
            "not paused"
        );
        set_state(&mut c, id, "merged", "board").unwrap();
        assert_eq!(
            pause(&mut c, &id.to_string(), "board", None)
                .unwrap_err()
                .code,
            2,
            "merged"
        );
        assert_eq!(set_state(&mut c, id, PAUSED, "cli").unwrap_err().code, 2);
    }

    #[test]
    fn pause_again_refreshes_the_date_and_keeps_the_previous_state() {
        let mut c = mem();
        let id = add_task(&mut c, base(), "t").ok().unwrap();
        set_state(&mut c, id, "in-review", "board").unwrap();
        set_state(&mut c, id, PAUSED, "board").unwrap();
        c.execute(
            "UPDATE tasks SET paused_at = '2026-01-01T00:00:00Z' WHERE id = ?1",
            [id],
        )
        .unwrap();
        assert_eq!(
            pause(&mut c, &id.to_string(), "captain", None).unwrap(),
            (id, true)
        );
        let t = get(&c, id).unwrap().unwrap();
        assert_ne!(t.paused_at.as_deref(), Some("2026-01-01T00:00:00Z"));
        assert_eq!(t.paused_from.as_deref(), Some("in-review"));
        assert!(events_of(&c, id)
            .unwrap()
            .last()
            .unwrap()
            .body
            .starts_with("Pause extended"));
    }

    #[test]
    fn only_the_person_and_the_brain_pause_or_resume() {
        let mut c = mem();
        let id = add_task(&mut c, base(), "t").ok().unwrap();
        for by in ["unblocker", "reviewer", "admiral", "skipper-3"] {
            assert_eq!(
                set_state(&mut c, id, PAUSED, by).unwrap_err().code,
                2,
                "{by}"
            );
            assert_eq!(
                pause(&mut c, &id.to_string(), by, None).unwrap_err().code,
                2
            );
        }
        pause(&mut c, &id.to_string(), "captain", None).unwrap();
        assert_eq!(
            set_state(&mut c, id, "in-progress", "unblocker")
                .unwrap_err()
                .code,
            2
        );
        assert_eq!(
            resume(&mut c, &id.to_string(), "sentinel", None)
                .unwrap_err()
                .code,
            2
        );
        assert_eq!(get(&c, id).unwrap().unwrap().state, PAUSED);
        let err = set_state(&mut c, id, "ready", "captain").unwrap_err();
        assert_eq!(err.code, 2, "a pause taken from proposed gives no go-ahead");
        set_state(&mut c, id, "ignored", "captain").unwrap();
        assert!(
            get(&c, id).unwrap().unwrap().paused_at.is_none(),
            "left through another state"
        );
        let mut f = base();
        f.set("fingerprint", "x:2");
        f.set("state", PAUSED);
        assert!(matches!(add_task(&mut c, f, "board"), Err(AddError::Other(e)) if e.code == 2));
    }

    #[test]
    fn paused_task_is_out_of_the_default_list() {
        let mut c = mem();
        let id = add_task(&mut c, base(), "t").ok().unwrap();
        pause(&mut c, &id.to_string(), "board", None).unwrap();
        assert!(list(&c, &[], false, None, Scope::All).unwrap().is_empty());
        assert_eq!(
            list(&c, &[PAUSED.to_string()], false, None, Scope::All)
                .unwrap()
                .len(),
            1
        );
        assert_eq!(list(&c, &[], true, None, Scope::All).unwrap().len(), 1);
    }

    #[test]
    fn paused_epic_keeps_its_plan_rule() {
        let mut c = mem();
        let e = add_epic(&mut c, "Epic", "🚀", "", "", "board")
            .ok()
            .unwrap();
        pause(&mut c, &e.to_string(), "board", None).unwrap();
        let t = get(&c, e).unwrap().unwrap();
        assert!(!t.plan_validated());
        assert_eq!(
            set_state(&mut c, e, "ready", "captain").unwrap_err().code,
            2,
            "plan of the operator"
        );
        assert_eq!(
            resume(&mut c, &e.to_string(), "captain", None)
                .unwrap_err()
                .code,
            2,
            "the captain does not resume an epic"
        );
        assert_eq!(
            resume(&mut c, &e.to_string(), "board", None).unwrap().1,
            "proposed"
        );
        set_state(&mut c, e, "ready", "board").unwrap();
        pause(&mut c, &e.to_string(), "board", None).unwrap();
        assert!(
            epics(&c, false).unwrap().is_empty(),
            "paused epic outside the open epics"
        );
        let other = add_epic(&mut c, "Other", "🚀", "", "", "board");
        assert!(
            matches!(other, Err(AddError::Other(e)) if e.code == 3),
            "emoji kept during the pause"
        );
        assert_eq!(
            resume(&mut c, &e.to_string(), "board", None).unwrap().1,
            "ready"
        );
        assert!(get(&c, e).unwrap().unwrap().plan_validated());
    }

    #[test]
    fn complexity_needs_icon() {
        let mut c = mem();
        let mut f = base();
        f.set("complexity", "not-easy");
        assert!(matches!(add_task(&mut c, f, "t"), Err(AddError::Other(e)) if e.code == 2));
    }

    #[test]
    fn state_change_adds_event_once() {
        let mut c = mem();
        let id = add_task(&mut c, base(), "t").ok().unwrap();
        let mut f = Fields::default();
        f.set("state", "ready");
        let (_, changed) = update_task(&mut c, "sentry:X-1", f.clone(), "cli", Some("ok")).unwrap();
        assert_eq!(changed, vec!["state"]);
        let (_, changed) = update_task(&mut c, &id.to_string(), f, "cli", None).unwrap();
        assert!(changed.is_empty());
        let ev = events_of(&c, id).unwrap();
        assert_eq!(ev.len(), 2);
        assert_eq!(ev[1].body, "proposed → ready\n\nok");
    }

    fn reject(c: &mut Connection, state: &str, reason: Option<&str>) -> Result<(i64, Vec<String>)> {
        let mut f = Fields::default();
        f.set("state", state);
        if let Some(r) = reason {
            f.set("closed_reason", r);
        }
        update_task(c, "1", f, "board", Some("free note"))
    }

    #[test]
    fn closed_reason_rules() {
        let mut c = mem();
        add_task(&mut c, base(), "t").ok().unwrap();
        assert_eq!(reject(&mut c, "ready", Some("wrong")).unwrap_err().code, 2);
        assert_eq!(reject(&mut c, "ignored", Some("nope")).unwrap_err().code, 2);
        assert_eq!(get(&c, 1).unwrap().unwrap().state, "proposed");
        let (_, changed) = reject(&mut c, "ignored", Some("duplicate")).unwrap();
        assert_eq!(changed, vec!["state", "closed_reason"]);
        let t = get(&c, 1).unwrap().unwrap();
        assert_eq!(
            (t.state.as_str(), t.closed_reason.as_str()),
            ("ignored", "duplicate")
        );
        let last = events_of(&c, 1).unwrap().pop().unwrap();
        assert_eq!(
            (last.kind.as_str(), last.body.as_str()),
            (
                "state",
                "proposed → ignored\n\nRefusal reason: duplicate.\n\nfree note"
            )
        );
        let mut f = Fields::default();
        f.set("closed_reason", "too-big");
        update_task(&mut c, "1", f, "board", None).unwrap();
        let last = events_of(&c, 1).unwrap().pop().unwrap();
        assert_eq!(last.body, "Refusal reason: too-big.");
        pause(&mut c, "1", "board", None).unwrap();
        assert_eq!(get(&c, 1).unwrap().unwrap().closed_reason, "too-big");
        resume(&mut c, "1", "board", None).unwrap();
        let t = get(&c, 1).unwrap().unwrap();
        assert_eq!(
            (t.state.as_str(), t.closed_reason.as_str()),
            ("proposed", "")
        );
    }

    #[test]
    fn registry_rights_decide_agent_and_arbiter() {
        let mut c = mem();
        let mut f = base();
        f.set("agent", "unknown");
        assert!(matches!(add_task(&mut c, f, "t"), Err(AddError::Other(e)) if e.code == 2));
        let mut f = base();
        f.set("agent", "captain");
        add_task(&mut c, f, "t").ok().unwrap();
        assert!(can_pause("captain", false) && !can_pause("sentinel", false));
        assert!(!can_pause("captain", true) && can_pause("board", true));
        assert!(can_validate("board") && can_validate("cli") && can_validate("operator"));
        assert!(!can_validate("captain") && !can_validate("cartographer"));
    }

    /// An epic, its subtask with a PR and its subtask without one, and a simple task.
    struct Tree {
        epic: i64,
        sub: i64,
        bare: i64,
        simple: i64,
    }

    const SUB_PR: &str = "https://github.com/acme/app/pull/9";

    fn tree(c: &mut Connection) -> Tree {
        let epic = add_auto_epic(c, "E", "cli");
        let skipper = format!("skipper-{epic}");
        let sub_of = |c: &mut Connection, fp: &str| {
            let mut f = base();
            f.set("fingerprint", fp);
            f.set_int("parent_id", epic);
            f.set("agent", SKIPPER);
            add_task(c, f, &skipper).ok().unwrap()
        };
        let sub = sub_of(c, "sub:pr");
        let bare = sub_of(c, "sub:bare");
        let mut f = Fields::default();
        f.set_opt("pr_url", Some(SUB_PR.into()));
        update_task(c, &sub.to_string(), f, &skipper, None).unwrap();
        let mut f = base();
        f.set("fingerprint", "simple:1");
        let simple = add_task(c, f, "t").ok().unwrap();
        Tree {
            epic,
            sub,
            bare,
            simple,
        }
    }

    fn status(text: &str) -> Fields {
        let mut f = Fields::default();
        f.set("status", text);
        f
    }

    fn state(s: &str) -> Fields {
        let mut f = Fields::default();
        f.set("state", s);
        f
    }

    fn wake_count(c: &Connection) -> i64 {
        c.query_row("SELECT count(*) FROM wakes", [], |r| r.get(0))
            .unwrap()
    }

    #[test]
    fn the_guard_reserves_an_epic_for_its_skipper_and_the_operator() {
        let mut c = mem();
        let t = tree(&mut c);
        let other = add_auto_epic(&mut c, "Other", "cli");
        let get_t = |c: &Connection, id: i64| get(c, id).unwrap().unwrap();
        let (epic, sub, simple) = (get_t(&c, t.epic), get_t(&c, t.sub), get_t(&c, t.simple));
        let skipper = format!("skipper-{}", t.epic);
        for task in [&epic, &sub] {
            for ok in ["board", "operator", "cli", skipper.as_str()] {
                check_epic_writer(&c, task, ok, Write::Update).unwrap();
            }
            let refused = [
                "sentinel".to_string(),
                format!("skipper-{other}"),
                "admiral".into(),
                "timer".into(),
                "auditor".into(),
                "collector".into(),
                format!("pawn-{}", t.sub),
                format!("review-{}", t.sub),
            ];
            for who in refused {
                let e = check_epic_writer(&c, task, &who, Write::Update).unwrap_err();
                assert_eq!(e.code, 2, "{who}");
            }
        }
        for who in ["sentinel", "admiral", "pawn-3"] {
            check_epic_writer(&c, &simple, who, Write::Update).unwrap();
        }
        let e = check_epic_writer(&c, &sub, "unblocker", Write::Update).unwrap_err();
        for part in [
            "unblocker".to_string(),
            format!("task {}", t.sub),
            format!("epic {}", t.epic),
            skipper.clone(),
            "--kind comment".into(),
        ] {
            assert!(e.message.contains(&part), "{part}: {}", e.message);
        }
    }

    #[test]
    fn guarded_writes_change_nothing_and_record_no_wake() {
        let mut c = mem();
        let t = tree(&mut c);
        let skipper = format!("skipper-{}", t.epic);
        let other = add_auto_epic(&mut c, "Other", "cli");
        let before = get(&c, t.sub).unwrap().unwrap();
        let events = events_of(&c, t.epic).unwrap().len();
        let wakes = wake_count(&c);
        // A resident on a subtask, the skipper of another epic, an engine name typed by an agent.
        for who in [
            "unblocker".to_string(),
            format!("skipper-{other}"),
            "admiral".into(),
        ] {
            let e =
                update_task(&mut c, &t.sub.to_string(), state("ready"), &who, None).unwrap_err();
            assert_eq!(e.code, 2, "{who}");
            let e = update_task(&mut c, &t.sub.to_string(), status("x"), &who, None).unwrap_err();
            assert_eq!(e.code, 2, "{who}");
        }
        let mut f = base();
        f.set("fingerprint", "sentinel:new");
        f.set_int("parent_id", t.epic);
        assert!(matches!(add_task(&mut c, f, "sentinel"), Err(AddError::Other(e)) if e.code == 2));
        assert!(find(&c, "sentinel:new").unwrap().is_none());
        let e = add_event_to(
            &mut c,
            &t.epic.to_string(),
            "go-ahead",
            "seen",
            "captain",
            None,
            None,
        )
        .unwrap_err();
        assert_eq!(e.code, 2);
        let e = pause(&mut c, &t.sub.to_string(), "captain", None).unwrap_err();
        assert_eq!(e.code, 2);
        assert_eq!(get(&c, t.sub).unwrap().unwrap().state, before.state);
        assert_eq!(get(&c, t.sub).unwrap().unwrap().status, before.status);
        assert_eq!(events_of(&c, t.epic).unwrap().len(), events);
        assert_eq!(wake_count(&c), wakes, "a refused write records no wake");
        // The skipper of the epic and the operator write.
        update_task(
            &mut c,
            &t.sub.to_string(),
            status("PR open"),
            &skipper,
            None,
        )
        .unwrap();
        let mut f = Fields::default();
        f.set("limits", "3 files");
        update_task(&mut c, &t.sub.to_string(), f, "cli", None).unwrap();
        assert_eq!(get(&c, t.sub).unwrap().unwrap().limits, "3 files");
        // The engine path writes whatever its name.
        engine_update(&mut c, &t.bare.to_string(), state("ready"), "admiral", None).unwrap();
        engine_event(
            &mut c,
            &t.bare.to_string(),
            "pawn",
            "x",
            "admiral",
            None,
            None,
        )
        .unwrap();
    }

    #[test]
    fn the_creator_of_a_mini_epic_no_longer_writes_on_it() {
        let mut c = mem();
        let mut f = base();
        f.set("fingerprint", "debt:todo");
        f.set("agent", SKIPPER);
        f.set("complexity", "not-easy");
        f.set("complexity_icon", "🧭");
        let e = add_task(&mut c, f, "cartographer").ok().unwrap();
        let t = get(&c, e).unwrap().unwrap();
        assert_eq!(
            (t.state.as_str(), t.origin.as_str()),
            ("proposed", ORIGIN_AGENT)
        );
        let mut f = Fields::default();
        f.set("summary", "new");
        let err = update_task(&mut c, &e.to_string(), f, "cartographer", None).unwrap_err();
        assert_eq!(err.code, 2);
    }

    #[test]
    fn the_trace_of_a_pr_pass_stays_narrow() {
        let mut c = mem();
        let t = tree(&mut c);
        let ev = |c: &mut Connection, id: i64, kind: &str, who: &str| {
            add_event_to(c, &id.to_string(), kind, "x", who, None, None)
        };
        ev(&mut c, t.sub, "unblock", "unblocker").unwrap();
        // Its routine signs for the resident.
        ev(&mut c, t.sub, "unblock", "routine-unblocker").unwrap();
        for (id, kind, who) in [
            (t.sub, "diagnosis", "unblocker"),
            (t.bare, "unblock", "unblocker"),
            (t.epic, "unblock", "unblocker"),
            (t.sub, "unblock", "sentinel"),
        ] {
            assert_eq!(
                ev(&mut c, id, kind, who).unwrap_err().code,
                2,
                "{id} {kind} {who}"
            );
        }
        // No author of a former launch kind writes on a subtask: the investigation is gone.
        let former = format!("investigation-{}", t.sub);
        assert_eq!(ev(&mut c, t.sub, "note", &former).unwrap_err().code, 2);
        let mut f = Fields::default();
        f.set("summary", "refined");
        let err = update_task(&mut c, &t.sub.to_string(), f, &former, None).unwrap_err();
        assert_eq!(err.code, 2);
    }

    #[test]
    fn a_comment_is_open_to_every_author_and_wakes_the_skipper() {
        let mut c = mem();
        let t = tree(&mut c);
        let other = add_auto_epic(&mut c, "Other", "cli");
        let before = get(&c, t.sub).unwrap().unwrap();
        for who in ["unblocker".to_string(), format!("skipper-{other}")] {
            add_event_to(
                &mut c,
                &t.sub.to_string(),
                "comment",
                "Left alone",
                &who,
                None,
                None,
            )
            .unwrap();
        }
        let after = get(&c, t.sub).unwrap().unwrap();
        assert_eq!(
            (after.state, after.status, after.pr_url),
            (before.state, before.status, before.pr_url)
        );
        c.execute("DELETE FROM wakes", []).unwrap();
        add_event_to(
            &mut c,
            &t.epic.to_string(),
            "comment",
            "Deadline moved",
            "captain",
            None,
            None,
        )
        .unwrap();
        let w = crate::wakes::pending(&c).unwrap();
        let skipper = format!("skipper-{}", t.epic);
        assert!(
            w.iter().any(|w| w.agent == skipper && w.kind == "comment"),
            "{w:?}"
        );
        // The skipper writes its own comment: no wake for itself.
        c.execute("DELETE FROM wakes", []).unwrap();
        add_event_to(
            &mut c,
            &t.epic.to_string(),
            "comment",
            "Noted",
            &skipper,
            None,
            None,
        )
        .unwrap();
        assert!(crate::wakes::pending(&c).unwrap().is_empty());
    }

    #[test]
    fn only_the_operator_approves_a_plan() {
        let mut c = mem();
        let epic = |c: &mut Connection, e: &str, by: &str| {
            let mut f = base();
            f.set("fingerprint", e);
            f.set("agent", SKIPPER);
            f.set("complexity", "not-easy");
            f.set("complexity_icon", "🧭");
            add_task(c, f, by).ok().unwrap()
        };
        let mine = epic(&mut c, "milestone:1", "cartographer");
        assert_eq!(creator(&c, mine).unwrap(), "cartographer");
        let e =
            update_task(&mut c, &mine.to_string(), state("ready"), "captain", None).unwrap_err();
        assert_eq!(e.code, 2);
        assert!(e.message.contains(PLAN_OPERATOR_ONLY), "{}", e.message);
        let e = update_task(
            &mut c,
            &mine.to_string(),
            state("in-progress"),
            &format!("skipper-{mine}"),
            None,
        )
        .unwrap_err();
        assert!(e.message.contains(PLAN_OPERATOR_ONLY), "{}", e.message);
        update_task(&mut c, &mine.to_string(), state("ready"), "board", None).unwrap();
        let other = epic(&mut c, "milestone:2", "sentinel");
        let e =
            update_task(&mut c, &other.to_string(), state("ready"), "captain", None).unwrap_err();
        assert_eq!(e.code, 2);
        // An epic created in another state than proposed: the operator only.
        let mut f = base();
        f.set("fingerprint", "milestone:3");
        f.set("agent", SKIPPER);
        f.set("state", "ready");
        assert!(
            matches!(add_task(&mut c, f.clone(), "captain"), Err(AddError::Other(e)) if e.code == 2)
        );
        add_task(&mut c, f, "cli").ok().unwrap();
        assert_eq!(creator(&c, 999).unwrap(), "");
    }

    #[test]
    fn the_answer_of_the_captain_approves_no_plan() {
        let mut c = mem();
        let mut f = base();
        f.set("fingerprint", "milestone:1");
        f.set("agent", SKIPPER);
        let e = add_task(&mut c, f, "cartographer").ok().unwrap();
        let skipper = format!("skipper-{e}");
        let ask = |c: &mut Connection| {
            ask_question(
                c,
                Some(&e.to_string()),
                None,
                "Approve the plan?",
                "",
                &[format!("{VALIDATE_OPTION} the plan")],
                None,
                None,
                None,
                &skipper,
            )
            .unwrap()
            .unwrap()
        };
        let q = ask(&mut c);
        answer_question(&mut c, q, Some(1), None, "captain").unwrap();
        assert_eq!(question_by_id(&c, q).unwrap().state, "answered");
        assert_eq!(get(&c, e).unwrap().unwrap().state, "proposed");
        let q = ask(&mut c);
        answer_question(&mut c, q, Some(1), None, "board").unwrap();
        assert_eq!(get(&c, e).unwrap().unwrap().state, "ready");
    }

    #[test]
    fn only_the_operator_gives_the_go_ahead_to_a_proposed_task() {
        let mut c = mem();
        let t = tree(&mut c);
        let skipper = format!("skipper-{}", t.epic);
        let simple = t.simple.to_string();
        let events = |c: &Connection| events_of(c, t.simple).unwrap().len();
        let before = (events(&c), wake_count(&c));
        for to in AFTER_PROPOSED {
            for who in [
                "captain",
                "sentinel",
                "unblocker",
                "admiral",
                "pawn-3",
                "skipper-1",
            ] {
                let e = update_task(&mut c, &simple, state(to), who, Some("go")).unwrap_err();
                assert_eq!(e.code, 2, "{who} {to}");
                assert!(e.message.contains(GO_AHEAD_OPERATOR_ONLY), "{}", e.message);
            }
        }
        let tk = get(&c, t.simple).unwrap().unwrap();
        assert_eq!(tk.state, "proposed");
        assert_eq!((events(&c), wake_count(&c)), before, "nothing written");
        // A pause taken from proposed gives no go-ahead either; a resume goes back to proposed.
        pause(&mut c, &simple, "captain", None).unwrap();
        let e = update_task(&mut c, &simple, state("ready"), "captain", None).unwrap_err();
        assert!(e.message.contains(GO_AHEAD_OPERATOR_ONLY), "{}", e.message);
        assert_eq!(
            resume(&mut c, &simple, "captain", None).unwrap().1,
            "proposed"
        );
        // The refusal stays open to the agents.
        update_task(&mut c, &simple, state("ignored"), "captain", None).unwrap();
        // The operator gives the go-ahead.
        for (i, who) in ["board", "operator", "cli"].iter().enumerate() {
            let mut f = base();
            f.set("fingerprint", format!("op:{i}"));
            let id = add_task(&mut c, f, "t").ok().unwrap().to_string();
            update_task(&mut c, &id, state("ready"), who, None).unwrap();
        }
        // An arbiter creates a task ready: a draw, not a go-ahead.
        let mut f = base();
        f.set("fingerprint", "draw:1");
        f.set("state", "ready");
        add_task(&mut c, f, "captain").ok().unwrap();
        // An epic keeps its own rule: the skipper moves its proposed subtask.
        update_task(&mut c, &t.bare.to_string(), state("ready"), &skipper, None).unwrap();
        // The engine steps move the state as before.
        let mut f = base();
        f.set("fingerprint", "watch:1");
        let w = add_task(&mut c, f, "t").ok().unwrap();
        write(&mut c, |tx| {
            update_fact(tx, &w.to_string(), state("in-review"), "timer", None)
        })
        .unwrap();
        update_fact(&c, &w.to_string(), state("proposed"), "timer", None).unwrap();
        engine_update(&mut c, &w.to_string(), state("ready"), "admiral", None).unwrap();
        assert_eq!(get(&c, w).unwrap().unwrap().state, "ready");
    }

    #[test]
    fn the_captain_pauses_outside_an_epic_only() {
        let mut c = mem();
        let t = tree(&mut c);
        pause(&mut c, &t.simple.to_string(), "captain", None).unwrap();
        resume(&mut c, &t.simple.to_string(), "captain", None).unwrap();
        let e = pause(&mut c, &t.sub.to_string(), "captain", None).unwrap_err();
        assert_eq!(e.code, 2);
        assert_ne!(get(&c, t.sub).unwrap().unwrap().state, PAUSED);
        pause(&mut c, &t.epic.to_string(), "board", None).unwrap();
        let e = resume(&mut c, &t.epic.to_string(), "captain", None).unwrap_err();
        assert_eq!(e.code, 2);
        // The skipper does not pause its epic either.
        let skipper = format!("skipper-{}", t.epic);
        let e = resume(&mut c, &t.epic.to_string(), &skipper, None).unwrap_err();
        assert_eq!(e.code, 2);
        resume(&mut c, &t.epic.to_string(), "cli", None).unwrap();
    }

    #[test]
    fn a_question_and_a_to_do_on_an_epic_go_through_the_pr() {
        let mut c = mem();
        let t = tree(&mut c);
        let ask = |c: &mut Connection, task: Option<&str>, r: Option<&str>, who: &str| {
            ask_question(c, task, r, "Merge?", "", &[], None, None, None, who)
        };
        let e = ask(&mut c, Some(&t.sub.to_string()), None, "unblocker").unwrap_err();
        assert_eq!(e.code, 2);
        assert!(
            e.message.contains("--ref") && e.message.contains(SUB_PR),
            "{}",
            e.message
        );
        let q = ask(&mut c, None, Some(SUB_PR), "unblocker")
            .unwrap()
            .unwrap();
        assert_eq!(question_by_id(&c, q).unwrap().task_id, Some(t.sub));
        let skipper = format!("skipper-{}", t.epic);
        ask(&mut c, Some(&t.epic.to_string()), None, &skipper)
            .unwrap()
            .unwrap();
        let todo = |c: &mut Connection, task: Option<&str>, r: Option<&str>| {
            let new = NewTodo {
                task,
                ref_url: r,
                kind: "do",
                title: "Rerun the job",
                target: "",
                body: "Steps",
                wants_result: false,
                no_task: false,
                force: false,
            };
            todo_add(c, &new, "unblocker")
        };
        let e = todo(&mut c, Some(&t.sub.to_string()), None).unwrap_err();
        assert_eq!(e.code, 2);
        assert!(todos(&c, &["open"], None).unwrap().is_empty());
        let id = todo(&mut c, None, Some(SUB_PR)).unwrap().unwrap();
        assert_eq!(todo_by_id(&c, id).unwrap().task_id, Some(t.sub));
    }

    #[test]
    fn the_lock_of_an_epic_task_is_for_its_skipper_and_the_operator() {
        let mut c = mem();
        let t = tree(&mut c);
        let e = check_lock_writer(&c, &t.epic.to_string(), "unblocker").unwrap_err();
        assert_eq!(e.code, 2);
        let e = check_lock_writer(&c, &t.sub.to_string(), "captain").unwrap_err();
        assert!(e.message.contains(SUB_PR), "{}", e.message);
        check_lock_writer(&c, SUB_PR, "unblocker").unwrap();
        check_lock_writer(&c, "pass:captain-test", "captain").unwrap();
        check_lock_writer(&c, &t.simple.to_string(), "captain").unwrap();
        check_lock_writer(&c, &t.sub.to_string(), &format!("skipper-{}", t.epic)).unwrap();
        check_lock_writer(&c, &t.sub.to_string(), "board").unwrap();
    }

    #[test]
    fn an_agent_creates_no_operator_epic() {
        let mut c = mem();
        let e = add_epic(&mut c, "Dark mode", "", "", "", "sentinel");
        assert!(
            matches!(e, Err(AddError::Other(e)) if e.code == 2 && e.message.contains("csb add --agent skipper"))
        );
        assert!(epics(&c, true).unwrap().is_empty());
        add_epic(&mut c, "Dark mode", "", "", "", "cli")
            .ok()
            .unwrap();
    }

    #[test]
    fn rejects_bad_values() {
        let mut c = mem();
        add_task(&mut c, base(), "t").ok().unwrap();
        let mut f = Fields::default();
        f.set("state", "nope");
        assert!(update_task(&mut c, "1", f, "t", None).is_err());
        let mut f = Fields::default();
        f.set_opt("pr_url", Some("javascript:alert(1)".into()));
        assert!(update_task(&mut c, "1", f, "t", None).is_err());
    }

    #[test]
    fn outage_report_merges_then_resolves() {
        let mut c = mem();
        let (o, created) = report_outage(&mut c, "mcp:sentry", "401", "/mcp", "sentinel").unwrap();
        assert!(created);
        let (o2, created) = report_outage(
            &mut c,
            "mcp:sentry",
            "OAuth expired",
            "/mcp → Sentry",
            "unblocker",
        )
        .unwrap();
        assert!(!created);
        assert_eq!(o2.id, o.id);
        assert_eq!(o2.reports, 2);
        assert_eq!(o2.reporters, "sentinel, unblocker");
        assert_eq!(o2.problem, "OAuth expired");
        report_outage(&mut c, "mcp:sentry", "x", "y", "sentinel").unwrap();
        assert_eq!(
            outages(&c, false).unwrap()[0].reporters,
            "sentinel, unblocker"
        );
        assert!(report_outage(&mut c, "Sentry", "x", "y", "t").is_err());
        assert!(report_outage(&mut c, "gh", " ", "y", "t").is_err());
        resolve_outage(&mut c, "mcp:sentry", "board", "").unwrap();
        assert!(outages(&c, false).unwrap().is_empty());
        assert_eq!(
            resolve_outage(&mut c, "mcp:sentry", "t", "")
                .unwrap_err()
                .code,
            1
        );
        let (o3, created) = report_outage(&mut c, "mcp:sentry", "x", "y", "t").unwrap();
        assert!(created && o3.id != o.id);
        assert_eq!(outages(&c, true).unwrap().len(), 2);
    }

    const PR: &str = "https://github.com/acme/app/pull/123";

    #[test]
    fn lock_take_refuse_expire_release() {
        let mut c = mem();
        let l = take_lock(&mut c, PR, 120, "pawn", "unblocker")
            .unwrap()
            .unwrap();
        assert_eq!(l.author, "unblocker");
        let held = take_lock(&mut c, PR, 120, "", "other")
            .unwrap()
            .unwrap_err();
        assert_eq!(
            (held.lock.author.as_str(), held.lock.note.as_str()),
            ("unblocker", "pawn")
        );
        assert_eq!(locks(&c).unwrap().len(), 1);
        c.execute("UPDATE locks SET expires_at = '2000-01-01T00:00:00Z'", [])
            .unwrap();
        assert!(locks(&c).unwrap().is_empty(), "expired lock invisible");
        let again = take_lock(&mut c, PR, 5, "", "other").unwrap().unwrap();
        assert_eq!(again.author, "other");
        assert_eq!(release_lock(&mut c, PR).unwrap().as_deref(), Some(PR));
        assert_eq!(release_lock(&mut c, PR).unwrap(), None);
        assert!(take_lock(&mut c, "a b", 5, "", "t").is_err());
        assert!(take_lock(&mut c, PR, 0, "", "t").is_err());
    }

    #[test]
    fn lock_keys_have_three_forms() {
        let mut c = mem();
        let id = add_task(&mut c, base(), "t").ok().unwrap();
        for bad in [
            "review-batch",
            "sentry:X-1",
            "epic:12",
            "pass:lookut",
            "k",
            "0",
        ] {
            let err = take_lock(&mut c, bad, 5, "", "t").unwrap_err();
            assert_eq!(err.code, 2, "{bad}");
            for word in [
                "a task id",
                "csb lock 42",
                "https://github.com/acme/app/pull/123",
                "pass:<routine>",
                "routine-sentinel",
            ] {
                assert!(err.message.contains(word), "{bad}: {}", err.message);
            }
        }
        assert!(locks(&c).unwrap().is_empty());
        assert_eq!(take_lock(&mut c, "99", 5, "", "t").unwrap_err().code, 1);
        take_lock(&mut c, "pass:routine-sentinel", 5, "", "t")
            .unwrap()
            .unwrap();
        take_lock(&mut c, &id.to_string(), 5, "", "t")
            .unwrap()
            .unwrap();
        let l = take_lock(
            &mut c,
            "https://github.com/ACME/App/pull/123/files",
            5,
            "",
            "t",
        )
        .unwrap()
        .unwrap();
        assert_eq!(l.key, PR);
        assert!(take_lock(&mut c, PR, 5, "", "u").unwrap().is_err());
    }

    #[test]
    fn unlock_takes_a_form_or_a_held_key() {
        let mut c = mem();
        c.execute(
            "INSERT INTO locks (key, author, at, expires_at, note) \
             VALUES ('epic:12', 'board', '2026-01-01T00:00:00Z', '2999-01-01T00:00:00Z', 'x')",
            [],
        )
        .unwrap();
        assert_eq!(
            release_lock(&mut c, "epic:12").unwrap().as_deref(),
            Some("epic:12")
        );
        let err = release_lock(&mut c, "pass:lookut").unwrap_err();
        assert_eq!(err.code, 2);
        assert!(err.message.contains("routine-sentinel"), "{}", err.message);
        assert_eq!(release_lock(&mut c, "pass:routine-sentinel").unwrap(), None);
        take_lock(
            &mut c,
            "https://github.com/acme/app/pull/123#discussion_r1",
            5,
            "",
            "t",
        )
        .unwrap()
        .unwrap();
        assert_eq!(
            release_lock(&mut c, "https://github.com/Acme/App/pull/123/files")
                .unwrap()
                .as_deref(),
            Some(PR)
        );
    }

    fn task_with_pr(c: &mut Connection, fingerprint: &str, pr: Option<&str>) -> i64 {
        let mut f = base();
        f.set("fingerprint", fingerprint);
        f.set_opt("pr_url", pr.map(String::from));
        add_task(c, f, "t").ok().unwrap()
    }

    #[test]
    fn a_task_and_its_pr_are_one_thing() {
        let mut c = mem();
        let t = task_with_pr(&mut c, "a:1", Some(PR)).to_string();
        take_lock(&mut c, &t, 5, "", "board").unwrap().unwrap();
        let held = take_lock(&mut c, PR, 5, "", "unblocker")
            .unwrap()
            .unwrap_err();
        let m = held.message();
        assert!(m.contains(&format!("lock {t} ")) && m.contains(PR), "{m}");
        assert!(m.contains(&format!("task {t} has the PR")), "{m}");
        release_lock(&mut c, &t).unwrap();
        take_lock(&mut c, PR, 5, "", "unblocker").unwrap().unwrap();
        let held = take_lock(&mut c, &t, 5, "", "board").unwrap().unwrap_err();
        assert!(
            held.message().contains(&format!("lock {PR} ")),
            "{}",
            held.message()
        );
        assert_eq!(locks(&c).unwrap()[0].task_ids, [t.parse::<i64>().unwrap()]);
        assert_eq!(locks_for(&c, &t).unwrap().len(), 1);
        assert!(locks_for(&c, "https://github.com/acme/app/pull/7")
            .unwrap()
            .is_empty());
    }

    #[test]
    fn pr_attached_after_the_first_lock_and_other_spellings() {
        let mut c = mem();
        let t = task_with_pr(&mut c, "a:1", None).to_string();
        take_lock(&mut c, &t, 5, "", "board").unwrap().unwrap();
        let mut f = Fields::default();
        f.set_opt("pr_url", Some(PR.into()));
        update_task(&mut c, &t, f, "t", None).unwrap();
        assert!(take_lock(&mut c, PR, 5, "", "u").unwrap().is_err());
        let other = task_with_pr(
            &mut c,
            "a:2",
            Some("https://github.com/Acme/App/pull/77/files"),
        )
        .to_string();
        take_lock(&mut c, &other, 5, "", "board").unwrap().unwrap();
        assert!(
            take_lock(&mut c, "https://github.com/acme/app/pull/77", 5, "", "u")
                .unwrap()
                .is_err()
        );
        assert!(
            take_lock(&mut c, "https://github.com/acme/app/pull/7", 5, "", "u")
                .unwrap()
                .is_ok()
        );
    }

    #[test]
    fn link_with_both_keys_held() {
        let mut c = mem();
        let t = task_with_pr(&mut c, "a:1", None).to_string();
        take_lock(&mut c, &t, 5, "", "board").unwrap().unwrap();
        take_lock(&mut c, PR, 5, "", "unblocker").unwrap().unwrap();
        let link = |c: &mut Connection, url: Option<&str>| {
            let mut f = Fields::default();
            f.set_opt("pr_url", url.map(String::from));
            update_task(c, &t, f, "skipper-1", None)
        };
        let err = link(&mut c, Some(PR)).unwrap_err();
        assert_eq!(err.code, 3);
        assert!(
            err.message.contains(&t) && err.message.contains(PR),
            "{}",
            err.message
        );
        assert_eq!(get(&c, t.parse().unwrap()).unwrap().unwrap().pr_url, None);
        assert!(link(&mut c, None).is_ok(), "--pr \"\" always passes");
        release_lock(&mut c, PR).unwrap();
        assert!(link(&mut c, Some(PR)).is_ok(), "only the task held");
    }

    #[test]
    fn carried_names_of_the_filters() {
        let mut c = mem();
        add_task(&mut c, base(), "t").ok().unwrap();
        assert!(carries(&c, Carried::TaskAgent, "sentinel").unwrap());
        assert!(!carries(&c, Carried::TaskAgent, "ghost").unwrap());
        assert!(!carries(&c, Carried::QuestionAuthor, "sentinel").unwrap());
        publish_pass(&mut c, "old-routine", "done", None, WORK).unwrap();
        assert!(carries(&c, Carried::PassAgent, "old-routine").unwrap());
    }

    const WORK: Option<PassOutcome> = Some(PassOutcome::Work);
    const QUIET: Option<PassOutcome> = Some(PassOutcome::Quiet);

    fn pass_of(c: &Connection, session: &str) -> Pass {
        passes(c, chrono::Utc::now())
            .unwrap()
            .into_iter()
            .find(|p| p.session.as_deref() == Some(session))
            .unwrap()
    }

    #[test]
    fn pass_upsert_by_session() {
        let mut c = mem();
        let sid = "local_ab-12";
        let id = publish_pass(&mut c, "routine-sweeper", "  two\nlines ", Some(sid), WORK).unwrap();
        let again = publish_pass(&mut c, "routine-sweeper", "done", Some(sid), WORK).unwrap();
        assert_eq!(id, again, "same session, same pass");
        publish_pass(&mut c, "captain-routine", "no session", None, WORK).unwrap();
        publish_pass(&mut c, "captain-routine", "no session", None, WORK).unwrap();
        assert_eq!(passes(&c, chrono::Utc::now()).unwrap().len(), 3);
        let p = pass_of(&c, sid);
        assert_eq!((p.summary.as_str(), p.outcome), ("done", WORK));
        assert!(publish_pass(&mut c, "Pass", "x", None, WORK).is_err());
        assert!(publish_pass(&mut c, "routine-x", " ", None, WORK).is_err());
        assert!(publish_pass(&mut c, "routine-x", " ", None, None).is_err());
        assert!(publish_pass(&mut c, "routine-x", "x", Some("local_a b"), WORK).is_err());
    }

    /// "Pass with nothing to do", "Quiet after work", "Work after quiet in one session".
    #[test]
    fn outcome_of_a_published_pass() {
        let mut c = mem();
        let (a, b, d) = ("local_a", "local_b", "local_d");
        publish_pass(&mut c, "reviewer", "", Some(a), QUIET).unwrap();
        let p = pass_of(&c, a);
        assert_eq!((p.summary.as_str(), p.outcome), ("", QUIET));
        publish_pass(&mut c, "reviewer", "1 question asked", Some(a), WORK).unwrap();
        let p = pass_of(&c, a);
        assert_eq!((p.summary.as_str(), p.outcome), ("1 question asked", WORK));
        let id = publish_pass(&mut c, "reviewer", "2 pawns launched", Some(b), WORK).unwrap();
        let kept = publish_pass(&mut c, "reviewer", " ", Some(b), QUIET).unwrap();
        assert_eq!(id, kept);
        let p = pass_of(&c, b);
        assert_eq!((p.summary.as_str(), p.outcome), ("2 pawns launched", WORK));
        publish_pass(&mut c, "reviewer", "nothing new", Some(b), QUIET).unwrap();
        let p = pass_of(&c, b);
        assert_eq!(
            (p.summary.as_str(), p.outcome),
            ("nothing new", QUIET),
            "a summary always wins"
        );
        publish_pass(&mut c, "reviewer", PASS_STARTED, Some(d), None).unwrap();
        publish_pass(&mut c, "reviewer", "", Some(d), QUIET).unwrap();
        let p = pass_of(&c, d);
        assert_eq!((p.summary.as_str(), p.outcome), ("", QUIET));
        assert_eq!(passes(&c, chrono::Utc::now()).unwrap().len(), 3);
    }

    /// "Agent forgets to publish", "Session that crashes", "Agent published before the end".
    #[test]
    fn end_of_a_session_without_a_pass() {
        let mut c = mem();
        let (ok, crash, said) = ("local_ok", "local_crash", "local_said");
        for s in [ok, crash, said] {
            publish_pass(&mut c, "reviewer", PASS_STARTED, Some(s), None).unwrap();
            assert_eq!(pass_of(&c, s).outcome, None);
        }
        publish_pass(&mut c, "reviewer", "", Some(said), QUIET).unwrap();
        finish_pass(&mut c, ok, "exit code 0", PassOutcome::of_exit("0")).unwrap();
        finish_pass(&mut c, crash, "exit code 1", PassOutcome::of_exit("1")).unwrap();
        finish_pass(&mut c, said, "exit code 1", PassOutcome::of_exit("1")).unwrap();
        let p = pass_of(&c, ok);
        assert_eq!(
            (p.summary.as_str(), p.outcome),
            ("exit code 0", Some(PassOutcome::Silent))
        );
        let p = pass_of(&c, crash);
        assert_eq!(
            (p.summary.as_str(), p.outcome),
            ("exit code 1", Some(PassOutcome::Failed))
        );
        assert_eq!(pass_of(&c, said).outcome, QUIET, "a published pass stays");
        assert_eq!(PassOutcome::of_exit("none"), PassOutcome::Failed);
    }

    #[test]
    fn passes_of_the_last_seven_days() {
        let c = mem();
        let now = chrono::DateTime::parse_from_rfc3339("2026-12-09T12:00:00Z")
            .unwrap()
            .with_timezone(&chrono::Utc);
        for i in 0..60 {
            c.execute(
                "INSERT INTO passes (agent, at, summary, outcome) VALUES ('reviewer', ?1, 'p', 'quiet')",
                [format!("2026-12-08T10:{i:02}:00Z")],
            )
            .unwrap();
        }
        for at in [
            "2026-12-02T12:00:00Z",
            "2026-12-02T11:59:59Z",
            "2026-11-01T00:00:00Z",
        ] {
            c.execute(
                "INSERT INTO passes (agent, at, summary, outcome) VALUES ('reviewer', ?1, 'old', 'work')",
                [at],
            )
            .unwrap();
        }
        let list = passes(&c, now).unwrap();
        assert_eq!(
            list.len(),
            61,
            "every pass of the last 7 days, more than 50"
        );
        assert_eq!(list[0].at, "2026-12-08T10:59:00Z", "newest first");
        assert_eq!(list[60].at, "2026-12-02T12:00:00Z");
        assert_eq!(list[0].outcome, QUIET);
    }

    /// A version 6 database with the three kinds of rows.
    #[test]
    fn version_6_passes_take_an_outcome() {
        let mut old = v12();
        old.execute_batch(
            "ALTER TABLE questions DROP COLUMN detail;
             ALTER TABLE wakes DROP COLUMN attempts;
             DROP TABLE reviews;
             ALTER TABLE prs DROP COLUMN sha_at;
             ALTER TABLE tasks DROP COLUMN skipper_mode;
             DROP TABLE passes;
             CREATE TABLE passes (
               id        INTEGER PRIMARY KEY,
               agent     TEXT NOT NULL,
               at        TEXT NOT NULL,
               summary   TEXT NOT NULL,
               session   TEXT,
               attention INTEGER NOT NULL DEFAULT 0 CHECK (attention IN (0, 1))
             );
             CREATE UNIQUE INDEX passes_session ON passes (session) WHERE session IS NOT NULL;
             CREATE INDEX passes_at ON passes (at);
             INSERT INTO passes (id, agent, at, summary, session, attention) VALUES
               (1, 'reviewer', '2026-12-01T08:00:00Z', '1 PR reviewed', 'local_a', 1),
               (2, 'reviewer', '2026-12-01T09:00:00Z', 'Session ended, exit code 0, no summary published.', 'local_b', 0),
               (3, 'skipper-4', '2026-12-01T10:00:00Z', 'Skipper pass ended, exit code 1, no summary published.', 'local_c', 1),
               (4, 'reviewer', '2026-12-01T11:00:00Z', 'Launch failed: no unit', NULL, 1);
             PRAGMA user_version = 6;",
        )
        .unwrap();
        migrate(&mut old, Path::new(":memory:")).unwrap();
        assert_eq!(user_version(&old).unwrap(), SCHEMA_VERSION);
        assert_eq!(shape(&old), shape(&mem()), "migrated v6 = fresh schema");
        let outcomes: Vec<(i64, String, Option<String>)> = old
            .prepare("SELECT id, outcome, session FROM passes ORDER BY id")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap()
            .map(|x| x.unwrap())
            .collect();
        let names: Vec<&str> = outcomes.iter().map(|o| o.1.as_str()).collect();
        assert_eq!(names, ["work", "silent", "failed", "failed"]);
        assert_eq!(outcomes[0].2.as_deref(), Some("local_a"));
        let indexes: i64 = old
            .query_row(
                "SELECT count(*) FROM sqlite_master WHERE type = 'index' AND tbl_name = 'passes'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(indexes, 2);
        assert!(old
            .execute(
                "INSERT INTO passes (agent, at, summary, outcome) VALUES ('a', 'b', 'c', 'x')",
                []
            )
            .is_err());
    }

    /// A version 7 database that holds questions: the migration keeps them, without a detail.
    #[test]
    fn version_7_questions_take_an_empty_detail() {
        let mut old = v12();
        old.execute_batch(
            "ALTER TABLE passes DROP COLUMN engine_failed;
             ALTER TABLE wakes DROP COLUMN attempts;
             DROP TABLE reviews;
             ALTER TABLE prs DROP COLUMN sha_at;
             ALTER TABLE tasks DROP COLUMN skipper_mode;
             DROP TABLE questions;
             CREATE TABLE questions (
               id            INTEGER PRIMARY KEY,
               task_id       INTEGER REFERENCES tasks (id) ON DELETE CASCADE,
               ref_url       TEXT CHECK (ref_url IS NULL OR ref_url LIKE 'https://%' OR ref_url LIKE 'http://%'),
               author        TEXT NOT NULL,
               question      TEXT NOT NULL,
               options       TEXT NOT NULL DEFAULT '[]',
               recommended   INTEGER,
               state         TEXT NOT NULL DEFAULT 'open'
                             CHECK (state IN ('open', 'answered', 'handled', 'withdrawn')),
               asked_at      TEXT NOT NULL,
               answer        TEXT,
               answer_option INTEGER,
               answered_by   TEXT,
               answered_at   TEXT,
               handled_by    TEXT,
               handled_at    TEXT,
               todo_id       INTEGER REFERENCES todos (id),
               CHECK (task_id IS NOT NULL OR ref_url IS NOT NULL)
             );
             CREATE INDEX questions_state ON questions (state);
             INSERT INTO questions (id, ref_url, author, question, options, recommended, asked_at) VALUES
               (1, 'https://github.com/acme/app/pull/7', 'reviewer', 'Merge?', '[\"Yes\",\"No\"]', 1, '2026-12-01T08:00:00Z');
             INSERT INTO questions (id, ref_url, author, question, state, asked_at, answer) VALUES
               (2, 'https://github.com/acme/app/pull/8', 'captain', 'Close?', 'answered', '2026-12-01T09:00:00Z', 'yes');
             PRAGMA user_version = 7;",
        )
        .unwrap();
        migrate(&mut old, Path::new(":memory:")).unwrap();
        assert_eq!(user_version(&old).unwrap(), SCHEMA_VERSION);
        assert_eq!(shape(&old), shape(&mem()), "migrated v7 = fresh schema");
        let all: Vec<String> = QUESTION_STATES.iter().map(|s| s.to_string()).collect();
        let list = questions(&old, &all, None).unwrap();
        assert_eq!(list.len(), 2);
        assert!(list.iter().all(|q| q.detail.is_empty()));
        assert_eq!(
            (
                list[0].state.as_str(),
                list[0].options.len(),
                list[0].recommended
            ),
            ("open", 2, Some(1))
        );
        assert_eq!(list[1].answer.as_deref(), Some("yes"));
    }

    /// "Question with a detail", "Detail too long", "Same question, new detail".
    #[test]
    fn detail_of_a_question() {
        let mut c = mem();
        add_task(&mut c, base(), "t").ok().unwrap();
        let ask = |c: &mut Connection, detail: &str| {
            ask_question(
                c,
                Some("1"),
                None,
                "Merge?",
                detail,
                &[],
                None,
                None,
                None,
                "reviewer",
            )
        };
        let id = ask(&mut c, "line 1\n\n  line 3\n").unwrap().unwrap();
        assert_eq!(question_by_id(&c, id).unwrap().detail, "line 1\n\n  line 3");
        assert_eq!(
            ask(&mut c, "another detail").unwrap().unwrap_err(),
            id,
            "the detail takes no part in the duplicate check"
        );
        assert_eq!(question_by_id(&c, id).unwrap().detail, "line 1\n\n  line 3");
        let long = "x".repeat(DETAIL_MAX + 1);
        let e = ask(&mut c, &long).unwrap_err();
        assert_eq!(e.code, 2);
        assert!(e.message.contains("2000"), "{}", e.message);
        withdraw_question(&mut c, id, "reviewer").unwrap();
        let max = ask(&mut c, &"x".repeat(DETAIL_MAX)).unwrap().unwrap();
        assert_eq!(question_by_id(&c, max).unwrap().detail.len(), DETAIL_MAX);
    }

    #[test]
    fn question_attaches_to_task_by_pr_url() {
        let mut c = mem();
        let mut f = base();
        f.set_opt("pr_url", Some("https://github.com/acme/app/pull/7".into()));
        let tid = add_task(&mut c, f, "t").ok().unwrap();
        let opts = vec!["Yes".to_string(), "No".to_string()];
        let id = ask_question(
            &mut c,
            None,
            Some("https://github.com/acme/app/pull/7"),
            "Q ?",
            "",
            &opts,
            Some(1),
            None,
            None,
            "unblocker",
        )
        .unwrap()
        .unwrap();
        let q = question_by_id(&c, id).unwrap();
        assert_eq!(q.task_id, Some(tid));
        assert_eq!(
            q.ref_url.as_deref(),
            Some("https://github.com/acme/app/pull/7"),
            "the question attached to the task keeps the URL of its PR"
        );
        assert_eq!(
            open_questions_of_pr(&c, "https://github.com/acme/app/pull/7")
                .unwrap()
                .len(),
            1
        );
        let free = ask_question(
            &mut c,
            None,
            Some("https://github.com/acme/app/pull/8"),
            "Q ?",
            "",
            &[],
            None,
            None,
            None,
            "unblocker",
        )
        .unwrap()
        .unwrap();
        assert_eq!(question_by_id(&c, free).unwrap().task_id, None);
        assert_eq!(
            ask_question(
                &mut c,
                Some("1"),
                None,
                "Q ?",
                "",
                &[],
                None,
                None,
                None,
                "unblocker"
            )
            .unwrap()
            .unwrap_err(),
            id,
            "same task, same text, same author: duplicate"
        );
        assert!(answer_question(&mut c, id, Some(3), None, "t").is_err());
        assert!(answer_question(&mut c, id, Some(0), None, "t").is_err());
        let a = answer_question(&mut c, id, Some(2), None, "board").unwrap();
        assert_eq!(
            (a.state.as_str(), a.answer.as_deref()),
            ("answered", Some("No"))
        );
        let ev = events_of(&c, tid).unwrap();
        assert_eq!(ev.last().unwrap().kind, "answer");
        assert_eq!(
            ev.last().unwrap().body,
            "Question from unblocker: Q ?\n\nAnswer: No"
        );
    }

    fn sub(fingerprint: &str, parent: i64) -> Fields {
        let mut f = Fields::default();
        f.set("fingerprint", fingerprint);
        f.set("title", "feat: subtask");
        f.set("complexity", "easy");
        f.set_int("parent_id", parent);
        f
    }

    #[test]
    fn epic_tree_rules() {
        let mut c = mem();
        let organic = add_task(&mut c, base(), "cli").ok().unwrap();
        let epic = add_epic(&mut c, "Epic A", "🚀", "", "raw notes", "board")
            .ok()
            .unwrap();
        let e = get(&c, epic).unwrap().unwrap();
        assert!(e.is_epic() && e.state == "proposed" && e.investigation && e.emoji == "🚀");
        assert_eq!(e.origin, ORIGIN_OPERATOR);
        assert!(!e.plan_validated());
        let ev = events_of(&c, epic).unwrap();
        assert_eq!(
            (
                ev[1].kind.as_str(),
                ev[1].author.as_str(),
                ev[1].body.as_str()
            ),
            ("notes", OPERATOR, "raw notes")
        );
        let code = |r: std::result::Result<i64, AddError>| match r {
            Err(AddError::Other(e)) => e.code,
            Err(AddError::Duplicate(_)) => 99,
            Ok(_) => 0,
        };
        assert_eq!(code(add_epic(&mut c, "Epic B", "🚀", "", "", "cli")), 3);
        let bare = add_epic(&mut c, "Epic without emoji", "", "", "", "cli")
            .ok()
            .unwrap();
        assert_eq!(get(&c, bare).unwrap().unwrap().emoji, "");
        let mut f = Fields::default();
        f.set("emoji", "🚀");
        assert_eq!(
            update_task(&mut c, &bare.to_string(), f, "cli", None)
                .unwrap_err()
                .code,
            3,
            "emoji of another open epic"
        );
        let mut f = Fields::default();
        f.set("emoji", "🛰️");
        update_task(&mut c, &bare.to_string(), f, "cli", None).unwrap();
        assert_eq!(code(add_epic(&mut c, "Epic B", "ab", "", "", "cli")), 2);
        assert_eq!(
            code(add_epic(&mut c, "Epic B", "🛰️", "javascript:x", "", "cli")),
            2
        );
        let child = add_task(&mut c, sub("epic:a:1", epic), "cli").ok().unwrap();
        assert_eq!(get(&c, child).unwrap().unwrap().agent, SKIPPER);
        assert_eq!(code(add_task(&mut c, sub("epic:a:2", organic), "cli")), 2);
        assert_eq!(code(add_task(&mut c, sub("epic:a:3", child), "cli")), 2);
        assert_eq!(code(add_task(&mut c, sub("epic:a:4", 999), "cli")), 1);
        let mut f = sub("epic:a:5", epic);
        f.set("emoji", "🎯");
        assert_eq!(code(add_task(&mut c, f, "cli")), 2);
        let mut f = Fields::default();
        f.set("agent", "sentinel");
        assert_eq!(
            update_task(&mut c, &epic.to_string(), f, "cli", None)
                .unwrap_err()
                .code,
            2
        );
        let mut f = Fields::default();
        f.set("emoji", "🎯");
        assert_eq!(
            update_task(&mut c, &organic.to_string(), f, "cli", None)
                .unwrap_err()
                .code,
            2
        );
        let mut f = Fields::default();
        f.set("state", "merged");
        update_task(&mut c, &epic.to_string(), f, "cli", None).unwrap();
        let again = add_epic(&mut c, "Epic C", "🚀", "", "", "cli")
            .ok()
            .unwrap();
        let mut f = Fields::default();
        f.set("state", "in-progress");
        assert_eq!(
            update_task(&mut c, &epic.to_string(), f, "cli", None)
                .unwrap_err()
                .code,
            3,
            "reopen an epic whose emoji is taken"
        );
        assert_eq!(epics(&c, false).unwrap().len(), 2);
        assert_eq!(epics(&c, true).unwrap().len(), 3);
        let ids = |s: Scope| -> Vec<i64> {
            list(&c, &[], true, None, s)
                .unwrap()
                .iter()
                .map(|t| t.id)
                .collect()
        };
        assert_eq!(ids(Scope::NoEpics), vec![organic]);
        assert_eq!(ids(Scope::Children(epic)), vec![child]);
        assert!(ids(Scope::Children(again)).is_empty());
    }

    #[test]
    fn source_ref_is_idempotent() {
        let mut c = mem();
        add_task(&mut c, base(), "t").ok().unwrap();
        assert!(
            add_event_to(&mut c, "1", "comment", "a", "t", None, Some("r1"))
                .unwrap()
                .1
        );
        assert!(
            !add_event_to(&mut c, "1", "comment", "a", "t", None, Some("r1"))
                .unwrap()
                .1
        );
    }

    /// v8 → v9: the passes and the wakes keep their rows; the new columns start at 0.
    #[test]
    fn migration_v8_adds_engine_failed_and_attempts() {
        let mut old = v12();
        old.execute_batch(
            "ALTER TABLE passes DROP COLUMN engine_failed;
             ALTER TABLE wakes DROP COLUMN attempts;
             DROP TABLE reviews;
             ALTER TABLE prs DROP COLUMN sha_at;
             ALTER TABLE tasks DROP COLUMN skipper_mode;
             INSERT INTO passes (agent, at, summary, session, outcome)
               VALUES ('reviewer', '2026-12-01T08:00:00Z', 'done', 's1', 'work');
             INSERT INTO wakes (agent, kind, at, state, session)
               VALUES ('reviewer', 'answer', '2026-12-01T07:00:00Z', 'delivered', 's1');
             PRAGMA user_version = 8;",
        )
        .unwrap();
        migrate(&mut old, Path::new(":memory:")).unwrap();
        assert_eq!(user_version(&old).unwrap(), SCHEMA_VERSION);
        assert_eq!(shape(&old), shape(&mem()), "migrated v8 = fresh schema");
        let cols: (i64, i64) = old
            .query_row(
                "SELECT (SELECT engine_failed FROM passes), (SELECT attempts FROM wakes)",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(cols, (0, 0));
    }

    /// v9 → v10: the table `reviews` and the column `prs.sha_at` appear; the old health scores
    /// stay.
    #[test]
    fn migration_v9_adds_reviews_and_sha_at() {
        let mut old = v12();
        old.execute_batch(
            "DROP TABLE reviews;
             ALTER TABLE prs DROP COLUMN sha_at;
             ALTER TABLE tasks DROP COLUMN skipper_mode;
             INSERT INTO health (pr_url, sha, score, reason, detail, author, at)
               VALUES ('https://github.com/acme/app/pull/1', 'abc1234', 4, 'ok', '', 'captain',
                       '2026-12-01T08:00:00Z');
             INSERT INTO prs (pr_key, repo, branch, sha, state, draft, checks, conflict, comments,
                              reviews, threads, thread_comments, seen_at)
               VALUES ('https://github.com/acme/app/pull/1', 'acme/app', 'b', 'abc1234', 'open',
                       0, 'none', 0, 0, 0, 0, 0, '2026-12-01T08:00:00Z');
             PRAGMA user_version = 9;",
        )
        .unwrap();
        migrate(&mut old, Path::new(":memory:")).unwrap();
        assert_eq!(user_version(&old).unwrap(), SCHEMA_VERSION);
        assert_eq!(shape(&old), shape(&mem()), "migrated v9 = fresh schema");
        let (scores, sha_at, reviews): (i64, String, i64) = old
            .query_row(
                "SELECT (SELECT COUNT(*) FROM health), (SELECT sha_at FROM prs), \
                 (SELECT COUNT(*) FROM reviews)",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
        assert_eq!((scores, sha_at.as_str(), reviews), (1, "", 0));
    }

    fn epic_ready(c: &mut Connection) -> i64 {
        let e = add_auto_epic(c, "E", "cli");
        let mut f = Fields::default();
        f.set("state", "ready");
        update_task(c, &e.to_string(), f, "cli", None).unwrap();
        e
    }

    fn mode_events(c: &Connection, id: i64) -> Vec<(String, String)> {
        events_of(c, id)
            .unwrap()
            .into_iter()
            .filter(|e| e.body.starts_with("Skipper mode"))
            .map(|e| (e.kind, e.author))
            .collect()
    }

    /// Spec `epics`: "Operator sets an epic manual", "Simple task", "Unknown value", "Skipper sets
    /// its epic manual", "Same mode twice", "Event of the switch".
    #[test]
    fn set_skipper_mode_rules() {
        let mut c = mem();
        let e = epic_ready(&mut c);
        let id = e.to_string();
        assert_eq!(get(&c, e).unwrap().unwrap().skipper_mode, MODE_AUTO);
        assert_eq!(
            set_skipper_mode(&mut c, &id, "manual", "board").unwrap(),
            (e, true)
        );
        let t = get(&c, e).unwrap().unwrap();
        assert!(t.is_manual());
        assert_eq!(t.state, "ready", "keeps its state");
        assert_eq!(
            mode_events(&c, e),
            vec![("state".to_string(), "board".to_string())]
        );
        let body = events_of(&c, e).unwrap().last().unwrap().body.clone();
        assert_eq!(body, "Skipper mode: manual.");
        let pending: i64 = c
            .query_row(
                "SELECT count(*) FROM wakes WHERE state = 'pending'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(pending, 0, "the switch records no wake");
        assert_eq!(
            set_skipper_mode(&mut c, &id, "manual", "cli").unwrap(),
            (e, false),
            "same mode twice"
        );
        assert_eq!(mode_events(&c, e).len(), 1, "no event for the same mode");
        let err = set_skipper_mode(&mut c, &id, "semi", "cli").unwrap_err();
        assert_eq!(err.code, 2);
        assert!(err.message.contains("auto, manual"), "{}", err.message);
        let skipper = format!("skipper-{e}");
        for agent in [skipper.as_str(), "captain"] {
            let err = set_skipper_mode(&mut c, &id, "auto", agent).unwrap_err();
            assert_eq!(err.code, 2, "{agent}");
        }
        assert!(get(&c, e).unwrap().unwrap().is_manual(), "stays manual");
        let simple = add_task(&mut c, base(), "t").ok().unwrap();
        let err = set_skipper_mode(&mut c, &simple.to_string(), "manual", "cli").unwrap_err();
        assert_eq!(err.code, 2);
        assert!(!get(&c, simple).unwrap().unwrap().is_manual());
        set_skipper_mode(&mut c, &id, "auto", "operator").unwrap();
        assert!(!get(&c, e).unwrap().unwrap().is_manual());
        assert_eq!(
            events_of(&c, e).unwrap().last().unwrap().body,
            "Skipper mode: auto."
        );
        let mut f = Fields::default();
        f.set("state", "merged");
        update_task(&mut c, &id, f, "cli", None).unwrap();
        assert_eq!(
            set_skipper_mode(&mut c, &id, "manual", "cli")
                .unwrap_err()
                .code,
            2,
            "closed epic"
        );
    }

    /// Spec `epics`: "Pause and resume".
    #[test]
    fn a_manual_epic_keeps_its_mode_through_the_pause() {
        let mut c = mem();
        let e = epic_ready(&mut c);
        let id = e.to_string();
        set_skipper_mode(&mut c, &id, "manual", "board").unwrap();
        pause(&mut c, &id, "board", None).unwrap();
        let t = get(&c, e).unwrap().unwrap();
        assert!(t.is_paused() && t.is_manual());
        resume(&mut c, &id, "board", None).unwrap();
        let t = get(&c, e).unwrap().unwrap();
        assert_eq!(t.state, "ready");
        assert!(t.is_manual());
    }

    /// The bodies of the `note` events of a task, in order.
    fn notes_of(c: &Connection, id: i64) -> Vec<String> {
        events_of(c, id)
            .unwrap()
            .into_iter()
            .filter(|e| e.kind == "note")
            .map(|e| e.body)
            .collect()
    }

    fn closing_of(c: &Connection, id: i64) -> Option<String> {
        get(c, id).unwrap().unwrap().closing_at
    }

    /// Spec `epics`: "Operator asks to close", "No reason", "Skipper asks to close", "Epic already
    /// closing", and the refusal of a closed epic and of a simple task.
    #[test]
    fn close_epic_rules() {
        let mut c = mem();
        let e = epic_ready(&mut c);
        let id = e.to_string();
        let mut f = Fields::default();
        f.set("state", "in-progress");
        update_task(&mut c, &id, f, "cli", None).unwrap();
        let err = close_epic(&mut c, &id, "  ", "cli").unwrap_err();
        assert_eq!(err.code, 2, "no reason");
        assert_eq!(closing_of(&c, e), None);
        let skipper = format!("skipper-{e}");
        for agent in [skipper.as_str(), "captain"] {
            let err = close_epic(&mut c, &id, "done", agent).unwrap_err();
            assert_eq!(err.code, 2, "{agent}");
            assert!(err.message.contains("only the operator"), "{}", err.message);
        }
        assert_eq!(closing_of(&c, e), None);
        assert!(notes_of(&c, e).is_empty());
        let reason = "The last criterion is not worth a PR.";
        assert_eq!(close_epic(&mut c, &id, reason, "cli").unwrap(), (e, false));
        let t = get(&c, e).unwrap().unwrap();
        assert_eq!(t.state, "in-progress", "keeps its state");
        let first = t.closing_at.clone().expect("closing date");
        assert_eq!(notes_of(&c, e), vec![format!("Closing asked: {reason}")]);
        assert_eq!(
            close_epic(&mut c, &id, "Another argument.", "board").unwrap(),
            (e, true)
        );
        assert_eq!(closing_of(&c, e), Some(first), "keeps its first date");
        assert_eq!(notes_of(&c, e).len(), 2);
        let simple = add_task(&mut c, base(), "t").ok().unwrap();
        let err = close_epic(&mut c, &simple.to_string(), "x", "cli").unwrap_err();
        assert_eq!(err.code, 2, "a simple task");
        let mut f = Fields::default();
        f.set("state", "merged");
        update_task(&mut c, &id, f, "cli", None).unwrap();
        let err = close_epic(&mut c, &id, "x", "cli").unwrap_err();
        assert_eq!(err.code, 2, "a closed epic");
    }

    /// Spec `epics`: "Operator keeps the epic open", "Skipper leaves the closing", "Epic not
    /// closing".
    #[test]
    fn keep_epic_rules() {
        let mut c = mem();
        let e = epic_ready(&mut c);
        let id = e.to_string();
        let err = keep_epic(&mut c, &id, None, "cli").unwrap_err();
        assert_eq!(err.code, 2, "not closing");
        assert!(err.message.contains("not in the closing phase"));
        close_epic(&mut c, &id, "Stop here.", "board").unwrap();
        let err = keep_epic(&mut c, &id, None, &format!("skipper-{e}")).unwrap_err();
        assert_eq!(err.code, 2, "the skipper does not leave the closing");
        assert!(closing_of(&c, e).is_some());
        assert_eq!(keep_epic(&mut c, &id, None, "board").unwrap(), e);
        assert_eq!(closing_of(&c, e), None);
        assert_eq!(notes_of(&c, e).last().unwrap(), "Kept open.");
        close_epic(&mut c, &id, "Again.", "cli").unwrap();
        keep_epic(&mut c, &id, Some("Two regressions."), "operator").unwrap();
        assert_eq!(
            notes_of(&c, e).last().unwrap(),
            "Kept open.\n\nTwo regressions."
        );
        assert_eq!(get(&c, e).unwrap().unwrap().state, "ready");
    }

    /// Spec `epics`: "Skipper ends the closing", "Way out of the operator", "Abandon during the
    /// closing", "Pause during the closing".
    #[test]
    fn closing_ends_with_the_close_and_lasts_through_a_pause() {
        let mut c = mem();
        let e = epic_ready(&mut c);
        let id = e.to_string();
        close_epic(&mut c, &id, "Stop.", "board").unwrap();
        let date = closing_of(&c, e);
        pause(&mut c, &id, "board", None).unwrap();
        assert_eq!(closing_of(&c, e), date, "kept by the pause");
        close_epic(&mut c, &id, "Still stop.", "board").unwrap();
        resume(&mut c, &id, "board", None).unwrap();
        let t = get(&c, e).unwrap().unwrap();
        assert_eq!((t.state.as_str(), t.closing_at), ("ready", date));
        let mut f = Fields::default();
        f.set("state", "merged");
        update_task(&mut c, &id, f, &format!("skipper-{e}"), None).unwrap();
        let t = get(&c, e).unwrap().unwrap();
        assert_eq!((t.state.as_str(), t.closing_at), ("merged", None));
        let other = epic_ready(&mut c);
        let oid = other.to_string();
        close_epic(&mut c, &oid, "Gone.", "board").unwrap();
        let mut f = Fields::default();
        f.set("state", "ignored");
        update_task(&mut c, &oid, f, "board", None).unwrap();
        assert_eq!(closing_of(&c, other), None, "abandon clears the date");
        let third = epic_ready(&mut c);
        let tid = third.to_string();
        close_epic(&mut c, &tid, "Now.", "board").unwrap();
        let mut f = Fields::default();
        f.set("state", "merged");
        update_task(&mut c, &tid, f, "cli", None).unwrap();
        let t = get(&c, third).unwrap().unwrap();
        assert_eq!((t.state.as_str(), t.closing_at), ("merged", None));
    }

    /// Spec `epics`: "Skipper woken by the closing": "Automatic epic", "Manual epic".
    #[test]
    fn the_closing_note_wakes_the_skipper_of_an_automatic_epic_only() {
        let mut c = mem();
        let pending = |c: &Connection, agent: &str| -> Vec<String> {
            c.prepare("SELECT kind FROM wakes WHERE agent = ?1 AND state = 'pending'")
                .unwrap()
                .query_map([agent], |r| r.get(0))
                .unwrap()
                .map(|x| x.unwrap())
                .collect()
        };
        let auto = epic_ready(&mut c);
        let before = pending(&c, &format!("skipper-{auto}")).len();
        close_epic(&mut c, &auto.to_string(), "Stop.", "board").unwrap();
        let after = pending(&c, &format!("skipper-{auto}"));
        assert_eq!(after.len(), before + 1);
        assert_eq!(after.last().unwrap(), "note");
        let manual = epic_ready(&mut c);
        set_skipper_mode(&mut c, &manual.to_string(), "manual", "board").unwrap();
        close_epic(&mut c, &manual.to_string(), "Stop.", "board").unwrap();
        assert!(pending(&c, &format!("skipper-{manual}")).is_empty());
        assert!(closing_of(&c, manual).is_some());
    }

    /// v10 → v11: every task, epic or not, becomes automatic and keeps its row; another mode is
    /// refused by the `CHECK`.
    #[test]
    fn migration_v10_adds_the_skipper_mode() {
        let mut old = v12();
        old.execute_batch(
            "ALTER TABLE tasks DROP COLUMN skipper_mode;
             INSERT INTO tasks (fingerprint, title, agent, state, created_at, updated_at)
               VALUES ('epic:1', 'Epic', 'skipper', 'in-progress', '2026-12-01T00:00:00Z',
                       '2026-12-01T00:00:00Z'),
                      ('a:2', 'Simple', 'captain', 'proposed', '2026-12-01T00:00:00Z',
                       '2026-12-01T00:00:00Z');
             PRAGMA user_version = 10;",
        )
        .unwrap();
        migrate(&mut old, Path::new(":memory:")).unwrap();
        assert_eq!(user_version(&old).unwrap(), SCHEMA_VERSION);
        assert_eq!(shape(&old), shape(&mem()), "migrated v10 = fresh schema");
        let rows: Vec<(String, String, String)> = old
            .prepare("SELECT title, state, skipper_mode FROM tasks ORDER BY id")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap()
            .map(|x| x.unwrap())
            .collect();
        let want = |t: &str, s: &str| (t.to_string(), s.to_string(), MODE_AUTO.to_string());
        assert_eq!(
            rows,
            vec![want("Epic", "in-progress"), want("Simple", "proposed")]
        );
        assert!(old
            .execute("UPDATE tasks SET skipper_mode = 'semi' WHERE id = 1", [])
            .is_err());
        assert!(old
            .execute(
                "INSERT INTO tasks (fingerprint, title, agent, created_at, updated_at, skipper_mode) \
                 VALUES ('epic:3', 'E', 'skipper', 'a', 'a', 'semi')",
                [],
            )
            .is_err());
        let epic = get(&old, 1).unwrap().unwrap();
        assert!(epic.is_epic() && !epic.is_manual());
    }

    /// Tables, their columns (name, type, not null, default, key) and the indexes of a database.
    #[allow(clippy::type_complexity)]
    fn shape(c: &Connection) -> Vec<(String, Vec<(String, String, i64, Option<String>, i64)>)> {
        let mut stmt = c
            .prepare(
                "SELECT name FROM sqlite_schema WHERE type IN ('table', 'index') \
                 AND name NOT LIKE 'sqlite_%' ORDER BY type, name",
            )
            .unwrap();
        let names: Vec<String> = stmt
            .query_map([], |r| r.get(0))
            .unwrap()
            .map(|x| x.unwrap())
            .collect();
        names
            .into_iter()
            .map(|n| {
                let mut cols = c
                    .prepare(
                        "SELECT name, type, \"notnull\", dflt_value, pk FROM pragma_table_info(?1)",
                    )
                    .unwrap();
                let cols: Vec<_> = cols
                    .query_map([&n], |r| {
                        Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
                    })
                    .unwrap()
                    .map(|x| x.unwrap())
                    .collect();
                (n, cols)
            })
            .collect()
    }

    #[test]
    fn version_1_database_migrates_to_the_fresh_schema() {
        let mut old = Connection::open_in_memory().unwrap();
        old.execute_batch(include_str!("../tests/fixtures/schema-v1.sql"))
            .unwrap();
        old.execute_batch(
            "INSERT INTO tasks (fingerprint, title, agent, created_at, updated_at) \
             VALUES ('a:1', 't', 'sentinel', '2026-12-01T00:00:00Z', '2026-12-01T00:00:00Z');
             INSERT INTO questions (task_id, author, question, asked_at) \
             VALUES (1, 'sentinel', 'Q?', '2026-12-01T00:00:00Z');
             INSERT INTO events (task_id, at, author, kind, body) \
             VALUES (1, '2026-12-01T00:00:00Z', 'sentinel', 'note', 'old');",
        )
        .unwrap();
        assert_eq!(user_version(&old).unwrap(), 1);
        migrate(&mut old, Path::new(":memory:")).unwrap();
        assert_eq!(user_version(&old).unwrap(), SCHEMA_VERSION);
        assert_eq!(shape(&old), shape(&mem()), "migrated v1 = fresh schema");
        let q = question_by_id(&old, 1).unwrap();
        assert_eq!((q.question.as_str(), q.todo_id), ("Q?", None));
        for table in [
            "todos",
            "signal_annotations",
            "memory",
            "prs",
            "wakes",
            "pawn_reports",
        ] {
            assert!(shape(&old).iter().any(|(n, _)| n == table), "{table}");
        }
        for index in [
            "signal_annotations_key_at",
            "memory_agent_key_at",
            "wakes_pending",
        ] {
            assert!(shape(&old).iter().any(|(n, _)| n == index), "{index}");
        }
        let e = events_of(&old, 1).unwrap();
        assert_eq!(
            (e[0].body.as_str(), &e[0].before),
            ("old", &None),
            "old event: before NULL"
        );
    }

    fn todo_new<'a>(task: Option<&'a str>, kind: &'a str, title: &'a str) -> NewTodo<'a> {
        NewTodo {
            task,
            ref_url: None,
            kind,
            title,
            target: "#reviews",
            body: "Hello team,\nplease review.",
            wants_result: false,
            no_task: false,
            force: false,
        }
    }

    #[test]
    fn todo_add_checks_its_shape() {
        let mut c = mem();
        add_task(&mut c, base(), "t").ok().unwrap();
        let code = |c: &mut Connection, n: NewTodo| todo_add(c, &n, "skipper-1").unwrap_err().code;
        let err = todo_add(&mut c, &todo_new(Some("1"), "review", "T"), "skipper-1").unwrap_err();
        assert_eq!(err.code, 2);
        assert!(
            err.message.contains("'review'") && err.message.contains("send, do"),
            "{}",
            err.message
        );
        assert_eq!(
            code(&mut c, todo_new(Some("1"), "send", " ")),
            2,
            "empty title"
        );
        let long = "t".repeat(TODO_TITLE_MAX + 1);
        assert_eq!(
            code(&mut c, todo_new(Some("1"), "send", &long)),
            2,
            "long title"
        );
        let target = "x".repeat(TODO_TARGET_MAX + 1);
        let n = NewTodo {
            target: &target,
            ..todo_new(Some("1"), "send", "T")
        };
        assert_eq!(code(&mut c, n), 2, "long target");
        let n = NewTodo {
            body: "  \n",
            ..todo_new(Some("1"), "send", "T")
        };
        assert_eq!(code(&mut c, n), 2, "empty body");
        let body = "b".repeat(TODO_TEXT_MAX + 1);
        let n = NewTodo {
            body: &body,
            ..todo_new(Some("1"), "send", "T")
        };
        assert_eq!(code(&mut c, n), 2, "long body");
        assert_eq!(
            code(&mut c, todo_new(None, "send", "T")),
            2,
            "neither task nor URL"
        );
        let n = NewTodo {
            ref_url: Some("ftp://x"),
            ..todo_new(None, "send", "T")
        };
        assert_eq!(code(&mut c, n), 2, "URL other than http(s)");
        assert_eq!(
            code(&mut c, todo_new(Some("99"), "send", "T")),
            1,
            "unknown task"
        );
        assert!(todos(&c, &[], None).unwrap().is_empty(), "nothing written");
    }

    #[test]
    fn todo_attaches_by_pr_url_and_refuses_an_open_duplicate() {
        let mut c = mem();
        let mut f = base();
        f.set_opt("pr_url", Some("https://github.com/acme/app/pull/7".into()));
        let tid = add_task(&mut c, f, "t").ok().unwrap();
        let on_pr = NewTodo {
            ref_url: Some("https://github.com/acme/app/pull/7"),
            ..todo_new(None, "send", "Review request")
        };
        let id = todo_add(&mut c, &on_pr, "skipper-1").unwrap().unwrap();
        let t = todo_by_id(&c, id).unwrap();
        assert_eq!((t.task_id, t.state.as_str()), (Some(tid), "open"));
        assert_eq!(t.body, "Hello team,\nplease review.", "body kept as is");
        let again = todo_new(Some("1"), "send", "Review request");
        assert_eq!(
            todo_add(&mut c, &again, "skipper-1").unwrap(),
            Err(id),
            "duplicate"
        );
        let other = NewTodo {
            ref_url: Some("https://example.com/x"),
            ..todo_new(None, "do", "Run")
        };
        let free = todo_add(&mut c, &other, "skipper-1").unwrap().unwrap();
        assert_eq!(todo_by_id(&c, free).unwrap().task_id, None);
        assert_eq!(
            todo_add(&mut c, &other, "skipper-1").unwrap(),
            Err(free),
            "same URL"
        );
        assert!(
            todo_add(&mut c, &other, "sentinel").unwrap().is_ok(),
            "another author"
        );
        assert_eq!(todos(&c, &["open"], None).unwrap().len(), 3);
        assert_eq!(todos(&c, &["open"], Some(tid)).unwrap().len(), 1);
    }

    #[test]
    fn todo_without_a_task_needs_no_task_and_stands_alone() {
        let mut c = mem();
        add_task(&mut c, base(), "t").ok().unwrap();
        let err = todo_add(&mut c, &todo_new(None, "do", "Clean"), "cli").unwrap_err();
        assert_eq!(err.code, 2);
        assert!(err.message.contains("--no-task"), "{}", err.message);
        let alone = NewTodo {
            no_task: true,
            force: false,
            ..todo_new(None, "do", "Clean the worktree")
        };
        let with_task = NewTodo {
            no_task: true,
            force: false,
            ..todo_new(Some("1"), "do", "Clean")
        };
        assert_eq!(todo_add(&mut c, &with_task, "cli").unwrap_err().code, 2);
        let with_ref = NewTodo {
            ref_url: Some("https://example.com/x"),
            ..alone
        };
        assert_eq!(todo_add(&mut c, &with_ref, "cli").unwrap_err().code, 2);
        assert!(todos(&c, &[], None).unwrap().is_empty(), "nothing written");
        let alone = NewTodo {
            no_task: true,
            force: false,
            ..todo_new(None, "do", "Clean the worktree")
        };
        let id = todo_add(&mut c, &alone, "cli").unwrap().unwrap();
        let t = todo_by_id(&c, id).unwrap();
        assert_eq!((t.task_id, t.ref_url.as_deref()), (None, None));
        assert_eq!(
            todo_add(&mut c, &alone, "cli").unwrap(),
            Err(id),
            "duplicate"
        );
        assert!(todo_add(&mut c, &alone, "sentinel").unwrap().is_ok());
        let t = todo_done(&mut c, id, Some("cleaned"), "board").unwrap();
        assert_eq!((t.state.as_str(), t.result.as_str()), ("done", "cleaned"));
        assert!(events_of(&c, 1).unwrap().iter().all(|e| e.kind != "todo"));
    }

    /// v11 → v12: the table `todos` loses its CHECK and keeps every row as it was.
    #[test]
    fn migration_v11_lets_a_todo_stand_alone() {
        let mut old = v12();
        old.execute_batch(
            "DROP TABLE todos;
             CREATE TABLE todos (
               id           INTEGER PRIMARY KEY,
               task_id      INTEGER REFERENCES tasks (id) ON DELETE CASCADE,
               ref_url      TEXT CHECK (ref_url IS NULL OR ref_url LIKE 'https://%' OR ref_url LIKE 'http://%'),
               author       TEXT NOT NULL,
               kind         TEXT NOT NULL,
               title        TEXT NOT NULL,
               target       TEXT NOT NULL DEFAULT '',
               body         TEXT NOT NULL,
               wants_result INTEGER NOT NULL DEFAULT 0 CHECK (wants_result IN (0, 1)),
               state        TEXT NOT NULL DEFAULT 'open',
               created_at   TEXT NOT NULL,
               result       TEXT NOT NULL DEFAULT '',
               closed_by    TEXT,
               closed_at    TEXT,
               CHECK (task_id IS NOT NULL OR ref_url IS NOT NULL)
             );
             CREATE INDEX todos_state ON todos (state);
             INSERT INTO tasks (fingerprint, title, agent, created_at, updated_at)
               VALUES ('a:1', 't', 'cli', '2026-12-01T00:00:00Z', '2026-12-01T00:00:00Z');
             INSERT INTO todos (task_id, ref_url, author, kind, title, target, body, wants_result,
               state, created_at, result, closed_by, closed_at)
               VALUES (1, NULL, 'skipper-1', 'send', 'On a task', '#team', 'Hello', 1,
                       'done', '2026-12-01T00:00:00Z', 'sent', 'board', '2026-12-02T00:00:00Z'),
                      (NULL, 'https://example.com/x', 'listener', 'do', 'On a URL', '', 'Run', 0,
                       'open', '2026-12-03T00:00:00Z', '', NULL, NULL);
             PRAGMA user_version = 11;",
        )
        .unwrap();
        let before = todos(&old, &[], None).unwrap();
        assert!(old
            .execute(
                "INSERT INTO todos (author, kind, title, body, created_at) \
                 VALUES ('cli', 'do', 'T', 'B', 'a')",
                [],
            )
            .is_err());
        migrate(&mut old, Path::new(":memory:")).unwrap();
        assert_eq!(user_version(&old).unwrap(), SCHEMA_VERSION);
        assert_eq!(shape(&old), shape(&mem()), "migrated v11 = fresh schema");
        let after = todos(&old, &[], None).unwrap();
        assert_eq!(
            format!("{after:?}"),
            format!("{before:?}"),
            "rows unchanged"
        );
        assert_eq!(after.len(), 2);
        old.execute(
            "INSERT INTO todos (author, kind, title, body, created_at) \
             VALUES ('cli', 'do', 'T', 'B', 'a')",
            [],
        )
        .unwrap();
    }

    #[test]
    fn todo_done_by_the_operator_only_with_its_result() {
        let mut c = mem();
        let tid = add_task(&mut c, base(), "t").ok().unwrap();
        let id = todo_add(
            &mut c,
            &todo_new(Some("1"), "do", "Run the evaluation"),
            "skipper-1",
        )
        .unwrap()
        .unwrap();
        let err = todo_done(&mut c, id, None, "skipper-1").unwrap_err();
        assert_eq!(err.code, 2, "an agent does not mark done");
        assert_eq!(todo_by_id(&c, id).unwrap().state, "open");
        assert_eq!(todo_done(&mut c, 99, None, "board").unwrap_err().code, 1);
        let t = todo_done(&mut c, id, Some("eval: 71 → 74\n"), "board").unwrap();
        assert_eq!(t.state, "done");
        assert_eq!(t.result, "eval: 71 → 74");
        assert_eq!(t.closed_by.as_deref(), Some("board"));
        assert!(t.closed_at.is_some());
        let ev = events_of(&c, tid).unwrap();
        let last = ev.last().unwrap();
        assert_eq!(last.kind, "todo");
        assert_eq!(
            last.body,
            format!("To do {id} done: Run the evaluation\n\nResult:\neval: 71 → 74")
        );
        assert_eq!(
            todo_done(&mut c, id, None, "board").unwrap_err().code,
            2,
            "not open"
        );
        assert_eq!(
            todo_drop(&mut c, id, None, "board").unwrap_err().code,
            2,
            "not open"
        );
        assert_eq!(todos(&c, &["done"], None).unwrap().len(), 1);
        assert!(todos(&c, &["open"], None).unwrap().is_empty());
    }

    #[test]
    fn todo_drop_by_its_author_or_the_operator() {
        let mut c = mem();
        let tid = add_task(&mut c, base(), "t").ok().unwrap();
        let id = todo_add(&mut c, &todo_new(Some("1"), "send", "Message"), "skipper-1")
            .unwrap()
            .unwrap();
        assert_eq!(
            todo_drop(&mut c, id, None, "sentinel").unwrap_err().code,
            2,
            "another agent"
        );
        let t = todo_drop(
            &mut c,
            id,
            Some("message sent by another team"),
            "skipper-1",
        )
        .unwrap();
        assert_eq!(
            (t.state.as_str(), t.result.as_str()),
            ("dropped", "message sent by another team")
        );
        let ev = events_of(&c, tid).unwrap();
        assert_eq!(
            ev.last().unwrap().body,
            format!("To do {id} dropped: Message\n\nNote:\nmessage sent by another team")
        );
        let other = todo_add(&mut c, &todo_new(Some("1"), "send", "Other"), "skipper-1")
            .unwrap()
            .unwrap();
        let t = todo_drop(&mut c, other, None, "cli").unwrap();
        assert_eq!(t.state, "dropped", "the operator drops any to-do");
        assert_eq!(
            events_of(&c, tid).unwrap().last().unwrap().body,
            format!("To do {other} dropped: Other")
        );
    }

    #[test]
    fn question_names_an_open_todo() {
        let mut c = mem();
        add_task(&mut c, base(), "t").ok().unwrap();
        let ask = |c: &mut Connection, q: &str, todo: Option<i64>| {
            ask_question(
                c,
                Some("1"),
                None,
                q,
                "",
                &[],
                None,
                todo,
                None,
                "skipper-1",
            )
        };
        assert_eq!(ask(&mut c, "Unknown?", Some(9)).unwrap_err().code, 1);
        let id = todo_add(&mut c, &todo_new(Some("1"), "send", "Message"), "skipper-1")
            .unwrap()
            .unwrap();
        let q = ask(&mut c, "Send it?", Some(id)).unwrap().unwrap();
        assert_eq!(question_by_id(&c, q).unwrap().todo_id, Some(id));
        todo_drop(&mut c, id, None, "board").unwrap();
        assert_eq!(ask(&mut c, "Closed?", Some(id)).unwrap_err().code, 2);
        assert_eq!(questions(&c, &["open".to_string()], None).unwrap().len(), 1);
    }
    fn edits(c: &Connection, id: i64) -> Vec<Event> {
        events_of(c, id)
            .unwrap()
            .into_iter()
            .filter(|e| e.kind == "edit")
            .collect()
    }

    #[test]
    fn update_writes_one_edit_event_with_the_old_values() {
        let mut c = mem();
        let mut f = base();
        f.set("follow_up", "M1\nM2");
        f.set("status", "M1 created");
        let id = add_task(&mut c, f, "t").ok().unwrap();
        let mut f = Fields::default();
        f.set("follow_up", "M1\nM2 <b>new</b>\nM3");
        f.set("status", "M2 created");
        f.set("state", "ignored");
        let (_, changed) =
            update_task(&mut c, &id.to_string(), f, "skipper-1", Some("why")).unwrap();
        assert_eq!(changed, ["follow_up", "status", "state"]);
        let e = edits(&c, id);
        assert_eq!(e.len(), 1, "one event per call");
        assert_eq!(
            e[0].body, "Status, Follow-up changed",
            "labels in the order of the sections"
        );
        assert_eq!(e[0].author, "skipper-1");
        assert_eq!(
            e[0].before,
            Some(serde_json::json!({ "follow_up": "M1\nM2", "status": "M1 created" }))
        );
        let state: Vec<Event> = events_of(&c, id)
            .unwrap()
            .into_iter()
            .filter(|e| e.kind == "state")
            .collect();
        assert_eq!(
            state[0].body, "proposed → ignored\n\nwhy",
            "the state event keeps the note"
        );

        // Without a state change, the note follows the line of the edit event.
        let mut f = Fields::default();
        f.set("summary", "new summary");
        f.set_opt("pr_url", Some("https://github.com/acme/app/pull/9".into()));
        update_task(&mut c, &id.to_string(), f, "skipper-1", Some("a note")).unwrap();
        let e = edits(&c, id);
        assert_eq!(e[1].body, "Summary, PR changed\n\na note");
        assert_eq!(
            e[1].before,
            Some(serde_json::json!({ "summary": "", "pr_url": "" }))
        );
        assert!(
            !events_of(&c, id).unwrap().iter().any(|e| e.kind == "note"),
            "no second event for the note"
        );
    }

    #[test]
    fn same_value_or_untraced_field_writes_no_edit_event() {
        let mut c = mem();
        let mut f = base();
        f.set("status", "J2 created");
        let id = add_task(&mut c, f, "t").ok().unwrap();
        let mut f = Fields::default();
        f.set("status", "J2 created");
        update_task(&mut c, &id.to_string(), f, "skipper-1", None).unwrap();
        let mut f = Fields::default();
        f.set("state", "ready");
        f.set("complexity", "easy");
        update_task(&mut c, &id.to_string(), f, "board", None).unwrap();
        assert!(edits(&c, id).is_empty());
        let mut f = Fields::default();
        f.set("status", "J2 created");
        update_task(&mut c, &id.to_string(), f, "skipper-1", Some("only a note")).unwrap();
        let last = events_of(&c, id).unwrap().pop().unwrap();
        assert_eq!(
            (last.kind.as_str(), last.body.as_str()),
            ("note", "only a note")
        );
        assert!(
            ENGINE_KINDS.contains(&"edit"),
            "csb event refuses --kind edit"
        );
    }

    #[test]
    fn event_by_id_reads_the_old_values() {
        let mut c = mem();
        let id = add_task(&mut c, base(), "t").ok().unwrap();
        let mut f = Fields::default();
        f.set("title", "fix(x): z");
        update_task(&mut c, &id.to_string(), f, "t", None).unwrap();
        let e = edits(&c, id).pop().unwrap();
        let read = event_by_id(&c, e.id).unwrap();
        assert_eq!(
            read.before,
            Some(serde_json::json!({ "title": "fix(x): y" }))
        );
        assert_eq!(event_by_id(&c, 999).unwrap_err().code, 1);
    }

    fn pass_at(c: &Connection, agent: &str, at: &str, session: Option<&str>) {
        c.execute(
            "INSERT INTO passes (agent, at, summary, session, outcome) VALUES (?1, ?2, 'p', ?3, 'work')",
            params![agent, at, session],
        )
        .unwrap();
    }

    /// "Quiet pass moves the cursor", "Failed pass does not move the cursor".
    #[test]
    fn cursor_counts_work_and_quiet_only() {
        let c = mem();
        pass_at(&c, "reviewer", "2026-12-01T09:00:00Z", Some("local_a"));
        c.execute_batch(
            "INSERT INTO passes (agent, at, summary, outcome) VALUES
               ('reviewer', '2026-12-01T10:00:00Z', '', 'quiet');",
        )
        .unwrap();
        let at = |c: &Connection| last_pass_at(c, "reviewer", Some("local_new")).unwrap();
        assert_eq!(at(&c).as_deref(), Some("2026-12-01T10:00:00Z"));
        c.execute_batch(
            "INSERT INTO passes (agent, at, summary, outcome) VALUES
               ('reviewer', '2026-12-01T11:00:00Z', 'exit code 1', 'failed'),
               ('reviewer', '2026-12-01T12:00:00Z', 'exit code 0', 'silent'),
               ('reviewer', '2026-12-01T13:00:00Z', 'in progress', NULL);",
        )
        .unwrap();
        assert_eq!(at(&c).as_deref(), Some("2026-12-01T10:00:00Z"));
        assert_eq!(
            last_session_at(&c, "reviewer").unwrap().as_deref(),
            Some("2026-12-01T13:00:00Z"),
            "the tick counts every session"
        );
    }

    #[test]
    fn last_pass_of_an_agent_outside_the_current_session() {
        let c = mem();
        assert!(
            last_pass(&c, "reviewer", None).unwrap().is_none(),
            "never published"
        );
        pass_at(&c, "reviewer", "2026-12-01T08:30:00Z", Some("local_a"));
        pass_at(&c, "reviewer", "2026-12-02T08:30:00Z", Some("local_b"));
        pass_at(&c, "sentinel", "2026-12-03T08:30:00Z", None);
        let p = last_pass(&c, "reviewer", Some("local_new"))
            .unwrap()
            .unwrap();
        assert_eq!(
            (p.at.as_str(), p.session.as_deref()),
            ("2026-12-02T08:30:00Z", Some("local_b"))
        );
        let p = last_pass(&c, "reviewer", Some("local_b")).unwrap().unwrap();
        assert_eq!(p.at, "2026-12-01T08:30:00Z", "current session ignored");
        assert_eq!(
            last_pass_at(&c, "reviewer", None).unwrap().as_deref(),
            Some("2026-12-02T08:30:00Z")
        );
        assert_eq!(last_pass(&c, "Bad Name", None).unwrap_err().code, 2);
    }

    #[test]
    fn brief_keeps_operator_notes_and_events_after_the_last_pass() {
        let mut c = mem();
        let epic = add_task(&mut c, base(), "t").ok().unwrap();
        let at = |m: u32| format!("2026-12-01T0{m}:00:00Z");
        for (m, author, kind) in [
            (1, "skipper-1", "decision"),
            (2, "skipper-1", "progress"),
            (3, "board", "note"),
            (5, "admiral", "comment"),
            (6, "admiral", "comment"),
        ] {
            add_event(
                &c,
                epic,
                kind,
                &format!("{author} {m}"),
                author,
                Some(&at(m)),
                None,
            )
            .unwrap();
        }
        pass_at(&c, "skipper-1", &at(4), None);
        let since = last_pass_at(&c, "skipper-1", None).unwrap();
        let full: Vec<String> = events_of(&c, epic)
            .unwrap()
            .iter()
            .filter(|e| e.kind != "created" && full_in_brief(e, since.as_deref()))
            .map(|e| e.body.clone())
            .collect();
        assert_eq!(full, ["board 3", "admiral 5", "admiral 6"]);
        let all = events_of(&c, epic).unwrap();
        assert!(
            all.iter().all(|e| full_in_brief(e, None)),
            "without a pass: all in full"
        );
    }

    fn op<'a>(pr_url: &'a str, source: &'a str, notes: &'a str) -> OperatorTask<'a> {
        OperatorTask {
            pr_url,
            source,
            notes,
            ..OperatorTask::default()
        }
    }

    fn op_code(r: std::result::Result<i64, AddError>) -> (u8, i64) {
        match r {
            Ok(id) => (0, id),
            Err(AddError::Duplicate(t)) => (crate::EXIT_DUPLICATE, t.id),
            Err(AddError::Other(e)) => (e.code, 0),
        }
    }

    /// "PR link only", "Notes only", "With a PR", "Without a PR", "Title from the PR", "Title from
    /// the notes", "Empty form".
    #[test]
    fn operator_task_fields_state_title_and_fingerprint() {
        let mut c = mem();
        let url = "https://example.test/acme/app/pull/42";
        let id = add_operator_task(&mut c, &op(&format!("  {url} "), "", ""), "board")
            .ok()
            .unwrap();
        let t = get(&c, id).unwrap().unwrap();
        assert_eq!(
            (t.state.as_str(), t.agent.as_str(), t.origin.as_str()),
            ("in-review", "captain", ORIGIN_OPERATOR)
        );
        assert_eq!(t.pr_url.as_deref(), Some(url));
        assert_eq!(t.title, "acme/app#42");
        assert_eq!(t.fingerprint, format!("operator:{url}"));
        assert_eq!(t.complexity, "not-easy");
        assert_eq!(
            t.complexity_reason,
            "Created by the operator, to be completed by captain"
        );
        assert!(!t.investigation);
        let ev = events_of(&c, id).unwrap();
        assert_eq!(ev.len(), 1, "no notes event without notes");
        assert_eq!(
            (ev[0].kind.as_str(), ev[0].author.as_str()),
            ("created", "board")
        );

        let notes = "The export page times out for large accounts.\nSeen twice this week.";
        let id = add_operator_task(&mut c, &op("", "", notes), "board")
            .ok()
            .unwrap();
        let t = get(&c, id).unwrap().unwrap();
        assert_eq!(t.state, "proposed");
        assert_eq!(t.title, "The export page times out for large accounts.");
        assert!(
            t.fingerprint.starts_with("operator:20"),
            "{}",
            t.fingerprint
        );
        assert_eq!(t.pr_url, None);
        let ev = events_of(&c, id).unwrap();
        assert_eq!(
            (
                ev[1].kind.as_str(),
                ev[1].author.as_str(),
                ev[1].body.as_str()
            ),
            ("notes", OPERATOR, notes)
        );

        let long = format!("{}\nsecond line", "→".repeat(140));
        let id = add_operator_task(&mut c, &op("", "", &long), "board")
            .ok()
            .unwrap();
        assert_eq!(get(&c, id).unwrap().unwrap().title, "→".repeat(90));

        let source = "https://example.test/doc/7";
        let with_title = OperatorTask {
            title: " Export timeout ",
            source,
            ..OperatorTask::default()
        };
        let id = add_operator_task(&mut c, &with_title, "board")
            .ok()
            .unwrap();
        let t = get(&c, id).unwrap().unwrap();
        assert_eq!(
            (t.state.as_str(), t.title.as_str(), t.source.as_str()),
            ("proposed", "Export timeout", source)
        );
        assert_eq!(t.fingerprint, format!("operator:{source}"));
        assert_eq!(
            op_code(add_operator_task(&mut c, &op("", source, "again"), "board")),
            (crate::EXIT_DUPLICATE, id),
            "same source"
        );
        let other = "https://example.test/doc/8";
        let id = add_operator_task(&mut c, &op("", other, ""), "board")
            .ok()
            .unwrap();
        assert_eq!(get(&c, id).unwrap().unwrap().title, other);
        let odd = "https://example.test/changes/9";
        let id = add_operator_task(&mut c, &op(odd, "", "A change.\nMore."), "board")
            .ok()
            .unwrap();
        let t = get(&c, id).unwrap().unwrap();
        assert_eq!(
            (t.state.as_str(), t.title.as_str()),
            ("in-review", "A change.")
        );

        let count = |c: &Connection| -> i64 {
            c.query_row("SELECT count(*) FROM tasks", [], |r| r.get(0))
                .unwrap()
        };
        let before = count(&c);
        let blank = OperatorTask {
            title: "  ",
            ..OperatorTask::default()
        };
        for refused in [
            blank,
            op("javascript:alert(1)", "", ""),
            op("https://example.test/a b/pull/1", "", ""),
            op("", "ftp://example.test/x", "notes"),
            OperatorTask {
                repo: "ghost",
                notes: "n",
                ..OperatorTask::default()
            },
        ] {
            assert_eq!(
                op_code(add_operator_task(&mut c, &refused, "board")),
                (crate::EXIT_USAGE, 0)
            );
        }
        assert_eq!(count(&c), before, "a refusal creates nothing");
        let repo_only = OperatorTask {
            repo: "app",
            ..OperatorTask::default()
        };
        let id = add_operator_task(&mut c, &repo_only, "board").ok().unwrap();
        let t = get(&c, id).unwrap().unwrap();
        assert_eq!((t.title.as_str(), t.repo.as_str()), ("Operator task", ""));
    }

    #[test]
    fn pr_label_reads_owner_repo_and_number() {
        for (url, label) in [
            ("https://example.test/acme/app/pull/42", Some("acme/app#42")),
            (
                "https://example.test/acme/app/pull/42/files?w=1#x",
                Some("acme/app#42"),
            ),
            ("https://example.test/acme/app/issues/42", None),
            ("https://example.test/app/pull/42", None),
            ("https://example.test/acme/app/pull/4x", None),
            ("https://example.test/acme/app/pull/", None),
            ("", None),
        ] {
            assert_eq!(pr_label(url).as_deref(), label, "{url}");
        }
    }

    /// "PR already tracked", "PR of a merged task", and a paused task: one task per PR.
    #[test]
    fn operator_task_refuses_a_pr_that_a_task_carries() {
        let mut c = mem();
        let pr = |n: u32| format!("https://github.com/acme/app/pull/{n}");
        let mut ids = Vec::new();
        for (n, state) in [(123, "in-review"), (124, "merged"), (125, "in-review")] {
            let mut f = base();
            f.set("fingerprint", format!("fp:{n}"));
            f.set("state", state);
            f.set("pr_url", pr(n));
            ids.push(add_task(&mut c, f, "t").ok().unwrap());
        }
        pause(&mut c, &ids[2].to_string(), "board", None).unwrap();
        assert!(get(&c, ids[2]).unwrap().unwrap().is_paused());
        let before = list(&c, &[], true, None, Scope::All).unwrap().len();
        for (i, n) in [123, 124, 125].into_iter().enumerate() {
            assert_eq!(
                op_code(add_operator_task(&mut c, &op(&pr(n), "", "notes"), "board")),
                (crate::EXIT_DUPLICATE, ids[i]),
                "PR {n}"
            );
        }
        assert_eq!(
            op_code(add_operator_task(
                &mut c,
                &op(&format!("{}/files", pr(123)), "", ""),
                "board"
            )),
            (crate::EXIT_DUPLICATE, ids[0]),
            "another spelling of the same PR"
        );
        assert_eq!(list(&c, &[], true, None, Scope::All).unwrap().len(), before);
        let id = add_operator_task(&mut c, &op(&pr(126), "", ""), "board")
            .ok()
            .unwrap();
        assert_eq!(
            op_code(add_operator_task(&mut c, &op(&pr(126), "", ""), "board")),
            (crate::EXIT_DUPLICATE, id)
        );
    }

    #[test]
    fn a_new_database_is_private_and_an_old_one_keeps_its_mode() {
        use std::os::unix::fs::PermissionsExt;
        let root = std::env::temp_dir().join(format!("csb-mode-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let path = root.join("board.db");
        let mode = |name: &str| {
            let meta = std::fs::metadata(root.join(name)).unwrap();
            meta.permissions().mode() & 0o777
        };
        {
            let _open = open(&path).unwrap();
            for name in ["board.db", "board.db-wal", "board.db-shm"] {
                assert_eq!(mode(name), 0o600, "{name}");
            }
        }
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o640)).unwrap();
        drop(open(&path).unwrap());
        assert_eq!(mode("board.db"), 0o640);
        let _ = std::fs::remove_dir_all(&root);
    }
}
