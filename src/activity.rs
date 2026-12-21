//! Daily and weekly counts of the board, served to the page as `activity` of `/api/board`.
//! Every number is a count of rows by UTC day and by agent: the page only draws.

use crate::{db, residents, Result};
use chrono::{Datelike, Duration, NaiveDate};
use rusqlite::Connection;
use serde_json::{json, Value};
use std::collections::BTreeMap;

/// Days of the daily series, today included.
pub const DAYS: i64 = 14;

/// A task that counts: a subtask, or a task without a subtask that is not an epic. Never an epic.
const COUNTED: &str = "(t.parent_id IS NOT NULL OR (t.agent <> 'skipper' \
     AND NOT EXISTS (SELECT 1 FROM tasks s WHERE s.parent_id = t.id)))";
/// Agent of a task: a subtask of an epic belongs to the skipper of this epic.
const TASK_AGENT: &str = "CASE WHEN t.agent = 'skipper' AND t.parent_id IS NOT NULL \
     THEN 'skipper-' || t.parent_id ELSE t.agent END";
/// First line of the body of an event: `before → after` for a `state` event.
const FIRST_LINE: &str = "substr(e.body, 1, instr(e.body || char(10), char(10)) - 1)";

/// One agent, one name: the id of a resident for its id and for its routine, the name as is
/// otherwise (`skipper-12`, `admiral`, `collector`).
fn key(name: &str) -> String {
    residents::get()
        .by_agent(name)
        .map(|r| r.id.clone())
        .unwrap_or_else(|| name.to_string())
}

/// Rows `(agent, day, count)` of a query whose only parameter is the first day.
fn rows(conn: &Connection, sql: &str, since: NaiveDate) -> Result<Vec<(String, NaiveDate, i64)>> {
    let mut stmt = conn.prepare(sql)?;
    let list = stmt.query_map([since.to_string()], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, i64>(2)?,
        ))
    })?;
    let mut out = Vec::new();
    for row in list {
        let (agent, day, n) = row?;
        // A date written by hand in another format counts for no day.
        if let Ok(day) = NaiveDate::parse_from_str(&day, "%Y-%m-%d") {
            out.push((key(&agent), day, n));
        }
    }
    Ok(out)
}

fn created_sql() -> String {
    format!(
        "SELECT {TASK_AGENT}, substr(t.created_at, 1, 10), count(*) FROM tasks t \
         WHERE {COUNTED} AND substr(t.created_at, 1, 10) >= ?1 GROUP BY 1, 2"
    )
}

/// Tasks moved to `state` (a fixed name of the engine), once per task and per day.
fn moved_sql(state: &str) -> String {
    format!(
        "SELECT {TASK_AGENT}, substr(e.at, 1, 10), count(DISTINCT e.task_id) FROM events e \
         JOIN tasks t ON t.id = e.task_id \
         WHERE e.kind = 'state' AND {FIRST_LINE} LIKE '% → {state}' AND {COUNTED} \
         AND substr(e.at, 1, 10) >= ?1 GROUP BY 1, 2"
    )
}

fn passes_sql(outcome: Option<db::PassOutcome>) -> String {
    let filter = match outcome {
        Some(o) => format!("outcome = '{}'", o.name()),
        None => "outcome IS NOT NULL".to_string(),
    };
    format!(
        "SELECT agent, substr(at, 1, 10), count(*) FROM passes \
         WHERE {filter} AND substr(at, 1, 10) >= ?1 GROUP BY 1, 2"
    )
}

const QUESTIONS_SQL: &str = "SELECT author, substr(asked_at, 1, 10), count(*) FROM questions \
     WHERE substr(asked_at, 1, 10) >= ?1 GROUP BY 1, 2";
const TODOS_SQL: &str = "SELECT author, substr(created_at, 1, 10), count(*) FROM todos \
     WHERE substr(created_at, 1, 10) >= ?1 GROUP BY 1, 2";

/// Daily series per agent: agent → name of the series → one count per day.
type Series = BTreeMap<String, BTreeMap<&'static str, Vec<i64>>>;

fn add_daily(
    conn: &Connection,
    into: &mut Series,
    name: &'static str,
    sql: &str,
    first: NaiveDate,
) -> Result<()> {
    for (agent, day, n) in rows(conn, sql, first)? {
        let i = (day - first).num_days();
        if (0..DAYS).contains(&i) {
            let series = into.entry(agent).or_default();
            series.entry(name).or_insert_with(|| vec![0; DAYS as usize])[i as usize] += n;
        }
    }
    Ok(())
}

fn daily_json(series: Series, names: &[&'static str]) -> Value {
    let list: Vec<Value> = series
        .into_iter()
        .map(|(agent, mut s)| {
            let mut o = serde_json::Map::new();
            o.insert("agent".into(), json!(agent));
            for n in names {
                let v = s.remove(n).unwrap_or_else(|| vec![0; DAYS as usize]);
                o.insert((*n).into(), json!(v));
            }
            Value::Object(o)
        })
        .collect();
    Value::Array(list)
}

/// Open tasks per agent and state.
fn open(conn: &Connection) -> Result<Value> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {TASK_AGENT}, t.state, count(*) FROM tasks t WHERE {COUNTED} \
         AND t.state IN ('proposed', 'ready', 'in-progress', 'in-review') GROUP BY 1, 2 ORDER BY 1, 2"
    ))?;
    let list = stmt.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, i64>(2)?,
        ))
    })?;
    let mut out = Vec::new();
    for row in list {
        let (agent, state, n) = row?;
        out.push(json!({ "agent": key(&agent), "state": state, "count": n }));
    }
    Ok(Value::Array(out))
}

/// Signals seen today and signals first seen today, per agent.
fn signals(conn: &Connection, today: NaiveDate) -> Result<Value> {
    let mut stmt = conn.prepare(
        "SELECT s.agent, count(*), sum(s.first_day = ?1) FROM signal_days d \
         JOIN signals s ON s.id = d.signal_id WHERE d.day = ?1 GROUP BY 1 ORDER BY 1",
    )?;
    let list = stmt.query_map([today.to_string()], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, i64>(1)?,
            r.get::<_, i64>(2)?,
        ))
    })?;
    let mut out = Vec::new();
    for row in list {
        let (agent, seen, new) = row?;
        out.push(json!({ "agent": key(&agent), "seen": seen, "new": new }));
    }
    Ok(Value::Array(out))
}

/// The current ISO week and the previous one, per agent: `[current, previous]` for each count.
fn weeks(conn: &Connection, today: NaiveDate) -> Result<Value> {
    let current = today - Duration::days(today.weekday().num_days_from_monday() as i64);
    let previous = current - Duration::days(7);
    let mut by: BTreeMap<String, BTreeMap<&'static str, [i64; 2]>> = BTreeMap::new();
    let sources: [(&'static str, String); 4] = [
        ("passes", passes_sql(None)),
        ("tasks", created_sql()),
        ("questions", QUESTIONS_SQL.to_string()),
        ("todos", TODOS_SQL.to_string()),
    ];
    for (name, sql) in &sources {
        for (agent, day, n) in rows(conn, sql, previous)? {
            let week = usize::from(day < current);
            by.entry(agent).or_default().entry(name).or_default()[week] += n;
        }
    }
    let agents: Vec<Value> = by
        .into_iter()
        .map(|(agent, s)| {
            let of = |n: &str| s.get(n).copied().unwrap_or_default();
            json!({ "agent": agent, "passes": of("passes"), "tasks": of("tasks"),
                    "questions": of("questions"), "todos": of("todos") })
        })
        .collect();
    Ok(
        json!({ "current": current.to_string(), "previous": previous.to_string(),
               "agents": agents }),
    )
}

/// `activity` of `/api/board`: the last `DAYS` UTC days up to `today`, the open tasks, the signals
/// of today and two ISO weeks.
pub fn board(conn: &Connection, today: NaiveDate) -> Result<Value> {
    let first = today - Duration::days(DAYS - 1);
    let days: Vec<String> = (0..DAYS)
        .map(|i| (first + Duration::days(i)).to_string())
        .collect();
    let mut tasks = Series::new();
    add_daily(conn, &mut tasks, "created", &created_sql(), first)?;
    add_daily(conn, &mut tasks, "merged", &moved_sql("merged"), first)?;
    add_daily(conn, &mut tasks, "rejected", &moved_sql("ignored"), first)?;
    let mut passes = Series::new();
    for o in db::PASS_OUTCOMES {
        add_daily(conn, &mut passes, o.name(), &passes_sql(Some(o)), first)?;
    }
    let outcomes: Vec<&'static str> = db::PASS_OUTCOMES.iter().map(|o| o.name()).collect();
    Ok(json!({
        "days": days,
        "tasks": daily_json(tasks, &["created", "merged", "rejected"]),
        "passes": daily_json(passes, &outcomes),
        "open": open(conn)?,
        "signals": signals(conn, today)?,
        "weeks": weeks(conn, today)?,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::params;

    const TODAY: &str = "2026-12-09";

    fn today() -> NaiveDate {
        NaiveDate::parse_from_str(TODAY, "%Y-%m-%d").unwrap()
    }

    fn task(c: &Connection, id: i64, agent: &str, parent: Option<i64>, state: &str, day: &str) {
        c.execute(
            "INSERT INTO tasks (id, fingerprint, title, agent, parent_id, state, created_at, \
             updated_at) VALUES (?1, 'f:' || ?1, 't', ?2, ?3, ?4, ?5 || 'T10:00:00Z', ?5 || 'T10:00:00Z')",
            params![id, agent, parent, state, day],
        )
        .unwrap();
    }

    fn moved(c: &Connection, task: i64, body: &str, day: &str) {
        c.execute(
            "INSERT INTO events (task_id, at, author, kind, body) \
             VALUES (?1, ?2 || 'T11:00:00Z', 'board', 'state', ?3)",
            params![task, day, body],
        )
        .unwrap();
    }

    fn pass(c: &Connection, agent: &str, at: &str, outcome: Option<&str>) {
        c.execute(
            "INSERT INTO passes (agent, at, summary, outcome) VALUES (?1, ?2, 'p', ?3)",
            params![agent, at, outcome],
        )
        .unwrap();
    }

    fn of<'a>(v: &'a Value, list: &str, agent: &str) -> &'a Value {
        v[list]
            .as_array()
            .unwrap()
            .iter()
            .find(|x| x["agent"] == agent)
            .unwrap_or_else(|| panic!("{agent} missing in {list}: {v}"))
    }

    fn sum(v: &Value, list: &str, series: &str, day: usize) -> i64 {
        v[list]
            .as_array()
            .unwrap()
            .iter()
            .map(|x| x[series][day].as_i64().unwrap())
            .sum()
    }

    /// "Epic and subtask": an epic never counts, its subtasks do.
    #[test]
    fn epic_and_subtasks() {
        let c = db::memory();
        task(&c, 1, "skipper", None, "ready", TODAY);
        task(&c, 2, "skipper", Some(1), "ready", TODAY);
        task(&c, 3, "skipper", Some(1), "proposed", TODAY);
        task(&c, 4, "sentinel", None, "merged", "2026-12-01");
        moved(&c, 4, "in-review → merged\n\nnote → ignored", TODAY);
        moved(&c, 1, "proposed → ready", TODAY);
        let a = board(&c, today()).unwrap();
        assert_eq!(a["days"].as_array().unwrap().len(), 14);
        assert_eq!(a["days"][13], TODAY);
        assert_eq!(a["days"][0], "2026-11-26");
        assert_eq!(sum(&a, "tasks", "created", 13), 2, "{a}");
        assert_eq!(sum(&a, "tasks", "merged", 13), 1);
        assert_eq!(sum(&a, "tasks", "rejected", 13), 0, "only the first line");
        assert_eq!(of(&a, "tasks", "skipper-1")["created"][13], 2);
        assert_eq!(of(&a, "tasks", "sentinel")["created"][5], 1);
        let open: i64 = a["open"]
            .as_array()
            .unwrap()
            .iter()
            .map(|o| o["count"].as_i64().unwrap())
            .sum();
        assert_eq!(open, 2, "the epic is not an open task");
    }

    /// "Skippers", and the routine of a resident counted under its id.
    #[test]
    fn passes_by_agent_day_and_outcome() {
        let c = db::memory();
        for (at, o) in [
            ("2026-12-09T08:00:00Z", Some("work")),
            ("2026-12-09T09:00:00Z", Some("quiet")),
            ("2026-12-09T10:00:00Z", Some("work")),
            ("2026-12-08T10:00:00Z", Some("failed")),
            ("2026-12-09T11:00:00Z", None),
            ("2026-11-25T11:00:00Z", Some("work")),
        ] {
            pass(&c, "skipper-12", at, o);
        }
        let reg = residents::get();
        let r = &reg.residents[0];
        pass(&c, r.routine_name(), "2026-12-09T08:00:00Z", Some("silent"));
        pass(&c, &r.id, "2026-12-01T08:00:00Z", Some("work"));
        let a = board(&c, today()).unwrap();
        let s = of(&a, "passes", "skipper-12");
        assert_eq!((&s["work"][13], &s["quiet"][13]), (&json!(2), &json!(1)));
        assert_eq!(s["failed"][12], 1);
        assert_eq!(sum(&a, "passes", "work", 0), 0, "15 days ago: outside");
        let s = of(&a, "passes", &r.id);
        assert_eq!((&s["silent"][13], &s["work"][5]), (&json!(1), &json!(1)));
        let w = of(&a["weeks"], "agents", "skipper-12");
        assert_eq!(a["weeks"]["current"], "2026-12-07");
        assert_eq!(a["weeks"]["previous"], "2026-11-30");
        assert_eq!(
            w["passes"],
            json!([4, 0]),
            "a session without a pass is no pass"
        );
        assert_eq!(of(&a["weeks"], "agents", &r.id)["passes"], json!([1, 1]));
    }

    #[test]
    fn signals_questions_and_todos() {
        let c = db::memory();
        task(&c, 1, "sentinel", None, "proposed", "2026-12-02");
        c.execute_batch(
            "INSERT INTO signals (id, fingerprint, agent, title, first_day, last_day) VALUES \
               (1, 'a', 'sentinel', 'old', '2026-12-01', '2026-12-09'), \
               (2, 'b', 'sentinel', 'new', '2026-12-09', '2026-12-09'), \
               (3, 'c', 'sentinel', 'gone', '2026-12-01', '2026-12-08');
             INSERT INTO signal_days (signal_id, day, count) VALUES \
               (1, '2026-12-09', 4), (1, '2026-12-08', 1), (2, '2026-12-09', 1), (3, '2026-12-08', 1);
             INSERT INTO questions (task_id, author, question, asked_at) VALUES \
               (1, 'sentinel', 'Q1?', '2026-12-08T10:00:00Z'), \
               (1, 'sentinel', 'Q2?', '2026-12-03T10:00:00Z'), \
               (1, 'sentinel', 'Q3?', '2026-11-20T10:00:00Z');
             INSERT INTO todos (task_id, author, kind, title, body, created_at) VALUES \
               (1, 'skipper-1', 'send', 'T', 'b', '2026-12-07T00:00:00Z');",
        )
        .unwrap();
        let a = board(&c, today()).unwrap();
        let s = of(&a, "signals", "sentinel");
        assert_eq!((&s["seen"], &s["new"]), (&json!(2), &json!(1)));
        let w = of(&a["weeks"], "agents", "sentinel");
        assert_eq!(w["questions"], json!([1, 1]));
        assert_eq!(w["tasks"], json!([0, 1]));
        assert_eq!(
            of(&a["weeks"], "agents", "skipper-1")["todos"],
            json!([1, 0])
        );
        assert_eq!(
            a["open"][0],
            json!({ "agent": "sentinel", "state": "proposed", "count": 1 })
        );
    }
}
