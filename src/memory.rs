//! Memory of the agents: what an agent knows that is tied to no task and no signal.
//!
//! An entry `(agent, key)` holds one text, replaced by the next write and never appended. Every
//! version stays in the table `memory`: the current entry is the most recent row, an empty body
//! removes it. An entry may expire (`expires_at`); an entry not written for `STALE_DAYS` days is
//! stale, so that its agent renews or removes it. Every agent reads every memory; only the agent
//! itself and the operator write it.

use crate::{db, residents, signals, AppError, Result};
use chrono::{DateTime, Duration, Utc};
use rusqlite::{params, Connection, Row};
use serde::Serialize;

pub const BODY_MAX: usize = 2000;
pub const KEY_MAX: usize = 120;
/// Days without a write after which a current entry is stale.
pub const STALE_DAYS: i64 = 60;
/// Largest `<n>d` of `--expires`.
pub const EXPIRES_MAX_DAYS: i64 = 365;

/// One version of an entry. `stale` and `expired` are computed against "now".
#[derive(Serialize, Clone, Debug)]
pub struct Entry {
    pub id: i64,
    pub agent: String,
    pub key: String,
    pub body: String,
    pub author: String,
    pub at: String,
    pub expires_at: Option<String>,
    pub stale: bool,
    pub expired: bool,
}

const SELECT: &str = "SELECT id, agent, key, body, author, at, expires_at FROM memory";

/// Current rows: the most recent row of each `(agent, key)`.
const CURRENT: &str = "SELECT m.id, m.agent, m.key, m.body, m.author, m.at, m.expires_at \
    FROM memory m WHERE m.id = (SELECT n.id FROM memory n WHERE n.agent = m.agent \
    AND n.key = m.key ORDER BY n.at DESC, n.id DESC LIMIT 1)";

fn stamp(t: DateTime<Utc>) -> String {
    t.format("%Y-%m-%dT%H:%M:%SZ").to_string()
}

fn from_row(r: &Row, now: &str, stale_before: &str) -> rusqlite::Result<Entry> {
    let at: String = r.get(5)?;
    let expires_at: Option<String> = r.get(6)?;
    let expired = expires_at.as_deref().is_some_and(|e| e <= now);
    Ok(Entry {
        id: r.get(0)?,
        agent: r.get(1)?,
        key: r.get(2)?,
        body: r.get(3)?,
        author: r.get(4)?,
        stale: !expired && at.as_str() < stale_before,
        at,
        expires_at,
        expired,
    })
}

/// Reads entries of a query; `now` gives the staleness and the expiry.
fn read(
    conn: &Connection,
    sql: &str,
    args: &[&dyn rusqlite::ToSql],
    now: DateTime<Utc>,
) -> Result<Vec<Entry>> {
    let (n, before) = (stamp(now), stamp(now - Duration::days(STALE_DAYS)));
    let mut stmt = conn.prepare(sql)?;
    let rows = stmt.query_map(args, |r| from_row(r, &n, &before))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// The agent of an entry: a resident of the registry or `skipper-<id>` of an existing epic.
pub fn check_agent(conn: &Connection, agent: &str) -> Result<()> {
    if db::is_board_agent(conn, agent)? {
        return Ok(());
    }
    Err(crate::refused(
        "memory agent (--agent, or the author)",
        agent,
        &db::board_agent_forms(),
    ))
}

/// The agent whose memory a read designates: `name` when it is an agent of an entry, otherwise the
/// resident whose routine is `name`. An exact resident id wins over a routine of the same name.
/// The writes do not use it: they are signed with the resident id.
pub fn reader_agent(conn: &Connection, name: &str) -> Result<String> {
    if db::is_board_agent(conn, name)? {
        return Ok(name.to_string());
    }
    if let Some(r) = residents::get().by_agent(name) {
        return Ok(r.id.clone());
    }
    check_agent(conn, name)?;
    Ok(name.to_string())
}

/// Only the agent itself and the operator write the memory of an agent.
fn check_writer(agent: &str, author: &str) -> Result<()> {
    if author == agent || db::is_operator(author) {
        return Ok(());
    }
    Err(AppError::usage(format!(
        "memory of {agent}: only {agent} and the operator write it, not '{author}'"
    )))
}

/// A key: one word without a space or a control character, `KEY_MAX` characters at most.
fn check_key_shape(key: &str) -> Result<()> {
    let n = key.chars().count();
    if n == 0 || n > KEY_MAX || key.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(AppError::usage(format!(
            "memory key: 1 to {KEY_MAX} characters without a space ({n}): '{key}'"
        )));
    }
    Ok(())
}

/// A key that names a task or a signal is refused: this knowledge belongs to the task or to the
/// signal. The message names the command to use instead.
fn check_key_owner(conn: &Connection, key: &str) -> Result<()> {
    if let Some(t) = db::find(conn, key)? {
        return Err(AppError::usage(format!(
            "memory key '{key}' is the fingerprint of task {}: write it on the task \
             (csb update {} …, csb event {} --body …)",
            t.id, t.id, t.id
        )));
    }
    if signals::resolve(conn, key).is_ok() {
        return Err(AppError::usage(format!(
            "memory key '{key}' is a signal or a family: write it on the signal \
             (csb signal annotate {key} --body …)"
        )));
    }
    Ok(())
}

/// `--expires`: an ISO date (2026-12-31 or 2026-12-31T09:00:00Z) in the future, or `<n>d` with
/// `n` from 1 to `EXPIRES_MAX_DAYS`. Returns the expiry as an ISO date-time UTC.
pub fn parse_expires(value: &str, now: DateTime<Utc>) -> Result<String> {
    let v = value.trim();
    if let Some(n) = v.strip_suffix('d') {
        let days: i64 = n.parse().map_err(|_| expires_error(v))?;
        if !(1..=EXPIRES_MAX_DAYS).contains(&days) {
            return Err(expires_error(v));
        }
        return Ok(stamp(now + Duration::days(days)));
    }
    let at = db::check_date(v).map_err(|_| expires_error(v))?;
    if at <= stamp(now) {
        return Err(AppError::usage(format!(
            "--expires: a date in the future ({at})"
        )));
    }
    Ok(at)
}

fn expires_error(v: &str) -> AppError {
    AppError::usage(format!(
        "--expires: unknown value '{v}'; valid: an ISO date (2026-12-31), or <n>d with n from 1 to \
         {EXPIRES_MAX_DAYS} (7d)"
    ))
}

/// The most recent row of `(agent, key)`, whatever its body or its expiry.
fn latest(conn: &Connection, agent: &str, key: &str, now: DateTime<Utc>) -> Result<Option<Entry>> {
    let sql = format!("{SELECT} WHERE agent = ?1 AND key = ?2 ORDER BY at DESC, id DESC LIMIT 1");
    Ok(read(conn, &sql, &[&agent, &key], now)?.into_iter().next())
}

/// A write of an entry.
pub struct Write<'a> {
    pub agent: &'a str,
    pub key: &'a str,
    pub body: &'a str,
    /// Expiry already parsed (`parse_expires`), or none.
    pub expires_at: Option<&'a str>,
}

/// Records a new version of `(agent, key)`. Returns false, and writes nothing, when the text and
/// the expiry equal the current ones and the entry is not stale (rewriting a stale entry renews it).
pub fn set(conn: &mut Connection, w: &Write, author: &str, now: DateTime<Utc>) -> Result<bool> {
    let key = w.key.trim();
    check_agent(conn, w.agent)?;
    check_writer(w.agent, author)?;
    check_key_shape(key)?;
    let body = w.body.trim();
    let n = body.chars().count();
    if n == 0 {
        return Err(AppError::usage(format!(
            "memory set: empty text (csb memory rm {key} removes the entry)"
        )));
    }
    if n > BODY_MAX {
        return Err(AppError::usage(format!(
            "memory text: {BODY_MAX} characters at most ({n}); keep what an agent needs, link a \
             longer document"
        )));
    }
    check_key_owner(conn, key)?;
    if let Some(cur) = latest(conn, w.agent, key, now)? {
        if cur.body == body && cur.expires_at.as_deref() == w.expires_at && !cur.stale {
            return Ok(false);
        }
    }
    insert(conn, w.agent, key, body, w.expires_at, author, now)?;
    Ok(true)
}

fn insert(
    conn: &mut Connection,
    agent: &str,
    key: &str,
    body: &str,
    expires_at: Option<&str>,
    author: &str,
    now: DateTime<Utc>,
) -> Result<()> {
    let at = stamp(now);
    db::write(conn, |tx| {
        tx.execute(
            "INSERT INTO memory (agent, key, body, author, at, expires_at) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![agent, key, body, author, at, expires_at],
        )?;
        Ok(())
    })
}

/// Records an empty version: the entry leaves `get` and `list`, and stays in the history. Code 1
/// when the entry does not exist or is already removed.
pub fn rm(
    conn: &mut Connection,
    agent: &str,
    key: &str,
    author: &str,
    now: DateTime<Utc>,
) -> Result<()> {
    let key = key.trim();
    check_agent(conn, agent)?;
    check_writer(agent, author)?;
    match latest(conn, agent, key, now)? {
        Some(cur) if !cur.body.is_empty() => insert(conn, agent, key, "", None, author, now),
        _ => Err(AppError::not_found(format!(
            "no memory entry: {agent} {key}"
        ))),
    }
}

/// The current entry of `(agent, key)`: none when it does not exist, is removed or is expired.
pub fn get(conn: &Connection, agent: &str, key: &str, now: DateTime<Utc>) -> Result<Option<Entry>> {
    Ok(latest(conn, agent, key.trim(), now)?.filter(|e| !e.body.is_empty() && !e.expired))
}

/// Current entries (not removed, not expired), by agent then key; `stale`: only the stale ones.
pub fn list(
    conn: &Connection,
    agent: Option<&str>,
    stale: bool,
    now: DateTime<Utc>,
) -> Result<Vec<Entry>> {
    let sql = format!("{CURRENT} AND (?1 IS NULL OR m.agent = ?1) ORDER BY m.agent, m.key");
    Ok(read(conn, &sql, &[&agent], now)?
        .into_iter()
        .filter(|e| !e.body.is_empty() && !e.expired && (!stale || e.stale))
        .collect())
}

/// Every version of `(agent, key)`, the most recent first (removed and expired included).
pub fn history(
    conn: &Connection,
    agent: &str,
    key: &str,
    now: DateTime<Utc>,
) -> Result<Vec<Entry>> {
    let sql = format!("{SELECT} WHERE agent = ?1 AND key = ?2 ORDER BY at DESC, id DESC");
    read(conn, &sql, &[&agent, &key.trim()], now)
}

/// Current entries of every agent whose key or text contains `text`, without regard to ASCII case.
pub fn search(conn: &Connection, text: &str, now: DateTime<Utc>) -> Result<Vec<Entry>> {
    let text = text.trim();
    if text.is_empty() {
        return Err(AppError::usage("memory search: empty text"));
    }
    let escaped = text
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_");
    let pattern = format!("%{escaped}%");
    let sql = format!(
        "{CURRENT} AND (m.key LIKE ?1 ESCAPE '\\' OR m.body LIKE ?1 ESCAPE '\\') \
         ORDER BY m.agent, m.key"
    );
    Ok(read(conn, &sql, &[&pattern], now)?
        .into_iter()
        .filter(|e| !e.body.is_empty() && !e.expired)
        .collect())
}

/// Current entries for the page, each with its earlier versions (`history`, the most recent first):
/// by agent, the stale entries first, then by key.
pub fn board(conn: &Connection, now: DateTime<Utc>) -> Result<Vec<serde_json::Value>> {
    let mut list = list(conn, None, false, now)?;
    list.sort_by(|a, b| (&a.agent, !a.stale, &a.key).cmp(&(&b.agent, !b.stale, &b.key)));
    let mut out = Vec::new();
    for e in list {
        let earlier: Vec<Entry> = history(conn, &e.agent, &e.key, now)?
            .into_iter()
            .skip(1)
            .collect();
        let mut v = serde_json::to_value(&e)?;
        v["history"] = serde_json::to_value(earlier)?;
        out.push(v);
    }
    Ok(out)
}

/// Number of versions of `(agent, key)`.
#[cfg(test)]
fn versions(conn: &Connection, agent: &str, key: &str) -> i64 {
    conn.query_row(
        "SELECT count(*) FROM memory WHERE agent = ?1 AND key = ?2",
        [agent, key],
        |r| r.get(0),
    )
    .unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(s: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
    }

    fn now() -> DateTime<Utc> {
        at("2026-12-03T10:00:00Z")
    }

    fn put(c: &mut Connection, agent: &str, key: &str, body: &str, author: &str) -> Result<bool> {
        let w = Write {
            agent,
            key,
            body,
            expires_at: None,
        };
        set(c, &w, author, now())
    }

    #[test]
    fn agent_remembers_and_the_entry_is_replaced_not_appended() {
        let mut c = db::memory();
        let text = "The operator wants one issue per module.";
        assert!(put(&mut c, "tracker", "note-issues", text, "tracker").unwrap());
        assert_eq!(
            get(&c, "tracker", "note-issues", now())
                .unwrap()
                .unwrap()
                .body,
            text
        );
        assert!(
            !put(&mut c, "tracker", "note-issues", text, "tracker").unwrap(),
            "same text"
        );
        assert!(put(
            &mut c,
            "tracker",
            "note-issues",
            "One issue per repo.",
            "tracker"
        )
        .unwrap());
        assert_eq!(
            get(&c, "tracker", "note-issues", now())
                .unwrap()
                .unwrap()
                .body,
            "One issue per repo."
        );
        let h = history(&c, "tracker", "note-issues", now()).unwrap();
        assert_eq!(h.len(), 2);
        assert_eq!(
            (h[0].body.as_str(), h[1].body.as_str()),
            ("One issue per repo.", text)
        );
        assert_eq!(versions(&c, "tracker", "note-issues"), 2);
        let shared = get(&c, "tracker", "note-issues", now()).unwrap();
        assert!(shared.is_some(), "every agent reads every memory");
    }

    #[test]
    fn only_the_agent_and_the_operator_write() {
        let mut c = db::memory();
        let err = put(&mut c, "tracker", "x", "y", "reviewer").unwrap_err();
        assert_eq!(err.code, 2);
        assert!(err.message.contains("only tracker"), "{}", err.message);
        assert!(
            put(&mut c, "tracker", "x", "y", "board").unwrap(),
            "operator"
        );
        assert_eq!(
            get(&c, "tracker", "x", now()).unwrap().unwrap().author,
            "board"
        );
        let err = put(&mut c, "ghost", "x", "y", "cli").unwrap_err();
        assert_eq!(err.code, 2);
        assert!(err.message.contains("skipper-<epic id>"), "{}", err.message);
        assert_eq!(
            put(&mut c, "skipper-9", "x", "y", "skipper-9")
                .unwrap_err()
                .code,
            2
        );
        let id = db::add_epic(&mut c, "E", "", "", "", "board").ok().unwrap();
        let skipper = format!("skipper-{id}");
        assert!(put(&mut c, &skipper, "x", "y", &skipper).unwrap());
        assert_eq!(
            versions(&c, "tracker", "x"),
            1,
            "nothing written by the refusals"
        );
    }

    #[test]
    fn a_read_takes_the_routine_of_a_resident() {
        let mut c = db::memory();
        assert_eq!(reader_agent(&c, "captain").unwrap(), "captain");
        assert_eq!(reader_agent(&c, "captain-test").unwrap(), "captain");
        let id = db::add_epic(&mut c, "E", "", "", "", "board").ok().unwrap();
        let skipper = format!("skipper-{id}");
        assert_eq!(reader_agent(&c, &skipper).unwrap(), skipper);
        for name in ["ghost", "skipper-99"] {
            let err = reader_agent(&c, name).unwrap_err();
            assert_eq!(err.code, 2, "{name}");
        }
        assert_eq!(check_agent(&c, "captain-test").unwrap_err().code, 2);
    }

    #[test]
    fn keys_and_texts_are_checked() {
        let mut c = db::memory();
        let long_key = "k".repeat(KEY_MAX + 1);
        for key in ["", "two words", long_key.as_str(), "a\tb"] {
            assert_eq!(
                put(&mut c, "tracker", key, "y", "tracker")
                    .unwrap_err()
                    .code,
                2,
                "{key:?}"
            );
        }
        assert!(put(&mut c, "tracker", &"k".repeat(KEY_MAX), "y", "tracker").unwrap());
        let long = "x".repeat(BODY_MAX + 1);
        assert_eq!(
            put(&mut c, "tracker", "k", &long, "tracker")
                .unwrap_err()
                .code,
            2
        );
        assert_eq!(
            put(&mut c, "tracker", "k", " ", "tracker")
                .unwrap_err()
                .code,
            2
        );
        assert!(put(&mut c, "tracker", "k", &long[1..], "tracker").unwrap());
    }

    #[test]
    fn keys_of_a_task_or_a_signal_are_refused_with_the_command() {
        let mut c = db::memory();
        let mut f = db::Fields::default();
        f.set("fingerprint", "sentry:T-1");
        f.set("title", "t");
        f.set("agent", "sentinel");
        f.set("complexity", "easy");
        db::add_task(&mut c, f, "t").ok().unwrap();
        signals::note(
            &mut c,
            &signals::Note {
                fingerprint: "sentry:A-1",
                title: "t",
                ref_url: None,
                family: Some("sentry:api"),
                count: 1,
                task: None,
                day: signals::today(),
                backlog: false,
            },
            "sentinel",
        )
        .unwrap();
        for (key, command) in [
            ("sentry:T-1", "csb update"),
            ("sentry:A-1", "csb signal annotate"),
            ("sentry:api", "csb signal annotate"),
        ] {
            let err = put(&mut c, "tracker", key, "y", "tracker").unwrap_err();
            assert_eq!(err.code, 2, "{key}");
            assert!(err.message.contains(command), "{}", err.message);
        }
        assert!(list(&c, None, false, now()).unwrap().is_empty());
    }

    #[test]
    fn removed_and_expired_entries_leave_get_and_list_and_stay_in_the_history() {
        let mut c = db::memory();
        put(&mut c, "tracker", "a", "kept", "tracker").unwrap();
        put(&mut c, "tracker", "b", "removed", "tracker").unwrap();
        rm(&mut c, "tracker", "b", "tracker", now()).unwrap();
        assert!(get(&c, "tracker", "b", now()).unwrap().is_none());
        assert_eq!(
            rm(&mut c, "tracker", "b", "tracker", now())
                .unwrap_err()
                .code,
            1
        );
        assert_eq!(
            rm(&mut c, "tracker", "a", "reviewer", now())
                .unwrap_err()
                .code,
            2
        );
        let expires = parse_expires("7d", now()).unwrap();
        assert_eq!(expires, "2026-12-10T10:00:00Z");
        let w = Write {
            agent: "tracker",
            key: "e",
            body: "for a week",
            expires_at: Some(&expires),
        };
        assert!(set(&mut c, &w, "tracker", now()).unwrap());
        assert!(
            !set(&mut c, &w, "tracker", now()).unwrap(),
            "same text and expiry"
        );
        let later = now() + Duration::days(8);
        assert!(get(&c, "tracker", "e", now()).unwrap().is_some());
        assert!(get(&c, "tracker", "e", later).unwrap().is_none(), "expired");
        let keys: Vec<String> = list(&c, None, false, later)
            .unwrap()
            .into_iter()
            .map(|e| e.key)
            .collect();
        assert_eq!(keys, ["a"]);
        let h = history(&c, "tracker", "e", later).unwrap();
        assert_eq!((h.len(), h[0].expired), (1, true));
        assert_eq!(history(&c, "tracker", "b", now()).unwrap()[0].body, "");
    }

    #[test]
    fn expiry_values() {
        assert_eq!(
            parse_expires("2026-12-31", now()).unwrap(),
            "2026-12-31T00:00:00Z"
        );
        assert_eq!(
            parse_expires("2027-01-01T09:00:00Z", now()).unwrap(),
            "2027-01-01T09:00:00Z"
        );
        for bad in ["0d", "366d", "xd", "tomorrow", "2026-12-01"] {
            let err = parse_expires(bad, now()).unwrap_err();
            assert_eq!(err.code, 2, "{bad}");
        }
        assert!(parse_expires("365d", now()).is_ok());
    }

    #[test]
    fn stale_after_sixty_days_and_renewed_by_a_write() {
        let mut c = db::memory();
        let old = Write {
            agent: "tracker",
            key: "old",
            body: "written long ago",
            expires_at: None,
        };
        set(&mut c, &old, "tracker", now() - Duration::days(61)).unwrap();
        put(&mut c, "tracker", "fresh", "written today", "tracker").unwrap();
        let all = list(&c, None, false, now()).unwrap();
        assert_eq!(
            all.iter()
                .map(|e| (e.key.as_str(), e.stale))
                .collect::<Vec<_>>(),
            [("fresh", false), ("old", true)]
        );
        let stale = list(&c, None, true, now()).unwrap();
        assert_eq!(stale.len(), 1);
        assert_eq!(stale[0].key, "old");
        assert_eq!(board(&c, now()).unwrap()[0]["key"], "old", "stale first");
        assert!(
            set(&mut c, &old, "tracker", now()).unwrap(),
            "rewrite renews"
        );
        assert!(list(&c, None, true, now()).unwrap().is_empty());
    }

    #[test]
    fn search_reads_key_and_text_of_every_agent() {
        let mut c = db::memory();
        put(&mut c, "tracker", "linter", "nothing", "tracker").unwrap();
        put(
            &mut c,
            "reviewer",
            "rules",
            "The Lint step is slow.",
            "reviewer",
        )
        .unwrap();
        put(&mut c, "reviewer", "other", "unrelated", "reviewer").unwrap();
        put(&mut c, "sentinel", "gone", "lint too", "sentinel").unwrap();
        rm(&mut c, "sentinel", "gone", "sentinel", now()).unwrap();
        let found: Vec<(String, String)> = search(&c, "lint", now())
            .unwrap()
            .into_iter()
            .map(|e| (e.agent, e.key))
            .collect();
        assert_eq!(
            found,
            [
                ("reviewer".to_string(), "rules".to_string()),
                ("tracker".to_string(), "linter".to_string())
            ]
        );
        put(&mut c, "tracker", "pct", "100% sure", "tracker").unwrap();
        assert_eq!(search(&c, "0%", now()).unwrap().len(), 1);
        assert_eq!(
            search(&c, "_", now()).unwrap().len(),
            0,
            "LIKE wildcard escaped"
        );
    }

    #[test]
    fn board_carries_the_earlier_versions() {
        let mut c = db::memory();
        put(&mut c, "tracker", "k", "one", "tracker").unwrap();
        put(&mut c, "tracker", "k", "two", "board").unwrap();
        let b = board(&c, now()).unwrap();
        assert_eq!(b.len(), 1);
        assert_eq!(b[0]["body"], "two");
        assert_eq!(b[0]["history"][0]["body"], "one");
    }
}
