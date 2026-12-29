//! What the crew delivers in the current ISO week (UTC) against the previous one, per agent, served
//! to the page as `week` of `/api/board`. Every measure is a number that adds up: the page divides,
//! takes the median and groups the agents.

use crate::activity::{key, COUNTED, FIRST_LINE, TASK_AGENT};
use crate::outcome::{self, Rules, CONFIRMED, NO_PROOF, PERSISTENT};
use crate::{repos, Result};
use chrono::{DateTime, Datelike, Duration, NaiveDate, NaiveTime, Utc};
use rusqlite::Connection;
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashSet};

/// A `ready`, `in-progress` or `in-review` task without an event for this long is stalled.
const STALE_DAYS: i64 = 3;
const OPEN_WORK: [&str; 3] = ["ready", "in-progress", "in-review"];

/// One count per window: this week up to now, the previous week up to the same moment, the full
/// previous week.
type Three = [i64; 3];

/// Measures of an agent.
#[derive(Serialize, Default, Debug)]
struct Agent {
    agent: String,
    /// The agent carried a task at least once: tells "0" from "does not apply".
    has_tasks: bool,
    merged: Three,
    /// Minutes from the first move to `in-review` to the merge, per merged task.
    delays: [Vec<i64>; 3],
    /// Merged tasks without a question to the operator.
    unasked: Three,
    /// PRs by the end of their first review, and those where it passed.
    reviewed: Three,
    review_ok: Three,
    confirmed: Three,
    persistent: Three,
    no_proof: Three,
    /// Last outcome of each task since the start: `confirmed`, `persistent`.
    gone: i64,
    back: i64,
    rejected: Three,
    /// Rejections of the current week by reason (`no-reason` without a reason).
    reasons: BTreeMap<String, i64>,
    stalled: Three,
    questions: Three,
    todos: Three,
    passes: Three,
    failed: Three,
    /// Distinct signals seen; of the current week, those first seen and those of the backlog.
    signals: Three,
    new_signals: i64,
    backlog: i64,
}

/// The bounds of the three windows.
struct Windows {
    now: DateTime<Utc>,
    monday: DateTime<Utc>,
}

impl Windows {
    fn new(now: DateTime<Utc>) -> Windows {
        let day = now.date_naive();
        let monday = day - Duration::days(day.weekday().num_days_from_monday() as i64);
        Windows {
            now,
            monday: monday.and_time(NaiveTime::MIN).and_utc(),
        }
    }

    /// The windows that hold a moment.
    fn of(&self, at: DateTime<Utc>) -> [bool; 3] {
        let week = Duration::days(7);
        let previous = at >= self.monday - week && at < self.monday;
        [
            at >= self.monday && at <= self.now,
            previous && at <= self.now - week,
            previous,
        ]
    }

    /// The same for a day, without a time: the day of the same moment counts whole.
    fn of_day(&self, day: NaiveDate) -> [bool; 3] {
        let (today, monday) = (self.now.date_naive(), self.monday.date_naive());
        let week = Duration::days(7);
        let previous = day >= monday - week && day < monday;
        [
            day >= monday && day <= today,
            previous && day <= today - week,
            previous,
        ]
    }

    /// The last moment of each window.
    fn ends(&self) -> [DateTime<Utc>; 3] {
        [self.now, self.now - Duration::days(7), self.monday]
    }
}

/// A date of the database. A date written by hand in another format counts in no window.
fn moment(at: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(at)
        .ok()
        .map(|d| d.with_timezone(&Utc))
}

fn add(into: &mut Three, windows: [bool; 3]) {
    for (n, inside) in into.iter_mut().zip(windows) {
        *n += i64::from(inside);
    }
}

/// A task that counts, with the agent that carries it.
struct Task {
    id: i64,
    agent: String,
    state: String,
    pr: Option<String>,
    created_at: String,
    closed_reason: String,
}

fn tasks(conn: &Connection) -> Result<Vec<Task>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT t.id, {TASK_AGENT}, t.state, t.pr_url, t.created_at, t.closed_reason \
         FROM tasks t WHERE {COUNTED}"
    ))?;
    let list = stmt.query_map([], |r| {
        Ok(Task {
            id: r.get(0)?,
            agent: key(&r.get::<_, String>(1)?),
            state: r.get(2)?,
            pr: r
                .get::<_, Option<String>>(3)?
                .as_deref()
                .and_then(repos::pr_key),
            created_at: r.get(4)?,
            closed_reason: r.get(5)?,
        })
    })?;
    Ok(list.collect::<rusqlite::Result<_>>()?)
}

/// An event: its moment and, for a `state` event, its states before and after.
struct Event {
    at: DateTime<Utc>,
    states: Option<(String, String)>,
}

/// The events of each task, the oldest first.
fn events(conn: &Connection) -> Result<BTreeMap<i64, Vec<Event>>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT e.task_id, e.at, CASE WHEN e.kind = 'state' THEN {FIRST_LINE} END \
         FROM events e ORDER BY e.at, e.id"
    ))?;
    let list = stmt.query_map([], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, Option<String>>(2)?,
        ))
    })?;
    let mut out: BTreeMap<i64, Vec<Event>> = BTreeMap::new();
    for row in list {
        let (id, at, line) = row?;
        let Some(at) = moment(&at) else { continue };
        let states = line
            .as_deref()
            .and_then(|l| l.trim_end().split_once(" → "))
            .map(|(from, to)| (from.to_string(), to.to_string()));
        out.entry(id).or_default().push(Event { at, states });
    }
    Ok(out)
}

/// True when the task is open work without an event for `STALE_DAYS` at the moment `end`.
fn stalled(t: &Task, events: &[Event], end: DateTime<Utc>) -> bool {
    let Some(created) = moment(&t.created_at).filter(|c| *c <= end) else {
        return false;
    };
    let last = events.iter().map(|e| e.at).filter(|at| *at <= end).max();
    if end - last.unwrap_or(created).max(created) < Duration::days(STALE_DAYS) {
        return false;
    }
    let mut state = None;
    for e in events {
        let Some((from, to)) = &e.states else {
            continue;
        };
        if e.at <= end {
            state = Some(to);
        } else {
            // The first move after `end` tells the state before it.
            state = state.or(Some(from));
            break;
        }
    }
    OPEN_WORK.contains(&state.unwrap_or(&t.state).as_str())
}

/// The tasks and the PRs that asked the operator a question, whatever its state.
fn asked(conn: &Connection) -> Result<(HashSet<i64>, HashSet<String>)> {
    let mut stmt = conn.prepare("SELECT task_id, ref_url FROM questions")?;
    let list = stmt.query_map([], |r| {
        Ok((r.get::<_, Option<i64>>(0)?, r.get::<_, Option<String>>(1)?))
    })?;
    let (mut ids, mut prs) = (HashSet::new(), HashSet::new());
    for row in list {
        let (id, url) = row?;
        ids.extend(id);
        prs.extend(url.as_deref().and_then(repos::pr_key));
    }
    Ok((ids, prs))
}

/// The measures being built, one entry per agent.
struct Board {
    windows: Windows,
    by: BTreeMap<String, Agent>,
}

impl Board {
    fn agent(&mut self, name: &str) -> &mut Agent {
        self.by.entry(name.to_string()).or_default()
    }

    /// Adds the rows `(agent, moment, flag)` of a query.
    fn rows(
        &mut self,
        conn: &Connection,
        sql: &str,
        mut count: impl FnMut(&mut Agent, [bool; 3], bool),
    ) -> Result<()> {
        let mut stmt = conn.prepare(sql)?;
        let list = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, bool>(2)?,
            ))
        })?;
        for row in list {
            let (agent, at, flag) = row?;
            if let Some(at) = moment(&at) {
                let windows = self.windows.of(at);
                count(self.agent(&key(&agent)), windows, flag);
            }
        }
        Ok(())
    }

    fn tasks(&mut self, conn: &Connection, tasks: &[Task]) -> Result<()> {
        let events = events(conn)?;
        let merges = outcome::merge_events(conn)?;
        let (asked_ids, asked_prs) = asked(conn)?;
        let ends = self.windows.ends();
        for t in tasks {
            let events = events.get(&t.id).map_or(&[][..], |v| v);
            let moved = |state: &str| {
                events
                    .iter()
                    .filter(|e| e.states.as_ref().is_some_and(|(_, to)| to == state))
                    .map(|e| e.at)
                    .collect::<Vec<_>>()
            };
            let mut rejected = [false; 3];
            for at in moved("ignored") {
                for (r, inside) in rejected.iter_mut().zip(self.windows.of(at)) {
                    *r |= inside;
                }
            }
            let merge = (t.state == "merged")
                .then(|| merges.get(&t.id).unwrap_or(&t.created_at))
                .and_then(|at| moment(at));
            let merged = merge.map_or([false; 3], |at| self.windows.of(at));
            let opened = moved("in-review").first().copied();
            let unasked = !asked_ids.contains(&t.id)
                && !t.pr.as_ref().is_some_and(|pr| asked_prs.contains(pr));

            let a = self.agent(&t.agent);
            a.has_tasks = true;
            add(&mut a.merged, merged);
            if unasked {
                add(&mut a.unasked, merged);
            }
            if let (Some(merge), Some(opened)) = (merge, opened) {
                let minutes = (merge - opened).num_minutes().max(0);
                for (list, inside) in a.delays.iter_mut().zip(merged) {
                    if inside {
                        list.push(minutes);
                    }
                }
            }
            add(&mut a.rejected, rejected);
            if rejected[0] && t.state == "ignored" {
                let reason = match t.closed_reason.as_str() {
                    "" => "no-reason",
                    r => r,
                };
                *a.reasons.entry(reason.to_string()).or_default() += 1;
            }
            add(&mut a.stalled, ends.map(|end| stalled(t, events, end)));
        }
        Ok(())
    }

    /// The first review of each PR that says something about it: a `failed` one does not.
    fn reviews(&mut self, conn: &Connection, agents: &BTreeMap<i64, String>) -> Result<()> {
        let mut stmt = conn.prepare(
            "SELECT pr_key, task_id, verdict = 'ok', COALESCE(ended_at, launched_at) FROM reviews \
             WHERE verdict IN ('ok', 'gaps') ORDER BY launched_at, id",
        )?;
        let list = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, Option<i64>>(1)?,
                r.get::<_, bool>(2)?,
                r.get::<_, String>(3)?,
            ))
        })?;
        let mut seen = BTreeSet::new();
        for row in list {
            let (pr, task, ok, at) = row?;
            if !seen.insert(pr) {
                continue;
            }
            let (Some(agent), Some(at)) = (task.and_then(|t| agents.get(&t)), moment(&at)) else {
                continue;
            };
            let windows = self.windows.of(at);
            let a = self.agent(agent);
            add(&mut a.reviewed, windows);
            if ok {
                add(&mut a.review_ok, windows);
            }
        }
        Ok(())
    }

    fn outcomes(&mut self, conn: &Connection, agents: &BTreeMap<i64, String>) -> Result<()> {
        let mut stmt = conn.prepare("SELECT task_id, result, result_at FROM outcomes")?;
        let list = stmt.query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
            ))
        })?;
        for row in list {
            let (task, result, at) = row?;
            let (Some(agent), Some(at)) = (agents.get(&task), moment(&at)) else {
                continue;
            };
            let windows = self.windows.of(at);
            let a = self.agent(agent);
            match result.as_str() {
                CONFIRMED => add(&mut a.confirmed, windows),
                PERSISTENT => add(&mut a.persistent, windows),
                NO_PROOF => add(&mut a.no_proof, windows),
                _ => {}
            }
        }
        for (task, (_, result)) in outcome::latest(conn)? {
            let Some(agent) = agents.get(&task) else {
                continue;
            };
            let a = self.agent(agent);
            a.gone += i64::from(result == CONFIRMED);
            a.back += i64::from(result == PERSISTENT);
        }
        Ok(())
    }

    fn signals(&mut self, conn: &Connection) -> Result<()> {
        let since = (self.windows.monday - Duration::days(7)).date_naive();
        let mut stmt = conn.prepare(
            "SELECT s.id, s.agent, s.first_day, s.backlog, d.day FROM signal_days d \
             JOIN signals s ON s.id = d.signal_id WHERE d.day >= ?1 ORDER BY s.id",
        )?;
        let list = stmt.query_map([since.to_string()], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, bool>(3)?,
                r.get::<_, String>(4)?,
            ))
        })?;
        /// A signal and the windows that saw it.
        struct Seen {
            agent: String,
            fresh: bool,
            backlog: bool,
            windows: [bool; 3],
        }
        let day = |s: &str| NaiveDate::parse_from_str(s, "%Y-%m-%d").ok();
        let mut seen: BTreeMap<i64, Seen> = BTreeMap::new();
        for row in list {
            let (id, agent, first, backlog, at) = row?;
            let Some(at) = day(&at) else { continue };
            let fresh = day(&first).is_some_and(|d| self.windows.of_day(d)[0]);
            let s = seen.entry(id).or_insert_with(|| Seen {
                agent: key(&agent),
                fresh,
                backlog,
                windows: [false; 3],
            });
            for (w, inside) in s.windows.iter_mut().zip(self.windows.of_day(at)) {
                *w |= inside;
            }
        }
        for s in seen.into_values() {
            let a = self.agent(&s.agent);
            add(&mut a.signals, s.windows);
            a.new_signals += i64::from(s.windows[0] && s.fresh);
            a.backlog += i64::from(s.windows[0] && s.backlog);
        }
        Ok(())
    }
}

/// `week` of `/api/board`: the measures of each agent at the moment `now`. `rules`: the ones of
/// the outcomes, shown by the page.
pub fn board(conn: &Connection, now: DateTime<Utc>, rules: &Rules) -> Result<Value> {
    let mut b = Board {
        windows: Windows::new(now),
        by: BTreeMap::new(),
    };
    let tasks = tasks(conn)?;
    let agents: BTreeMap<i64, String> = tasks.iter().map(|t| (t.id, t.agent.clone())).collect();
    b.tasks(conn, &tasks)?;
    b.reviews(conn, &agents)?;
    b.outcomes(conn, &agents)?;
    b.signals(conn)?;
    b.rows(
        conn,
        "SELECT author, asked_at, 0 FROM questions",
        |a, w, _| add(&mut a.questions, w),
    )?;
    b.rows(
        conn,
        "SELECT author, created_at, 0 FROM todos",
        |a, w, _| add(&mut a.todos, w),
    )?;
    b.rows(
        conn,
        "SELECT agent, at, outcome = 'failed' FROM passes WHERE outcome IS NOT NULL",
        |a, w, failed| {
            add(&mut a.passes, w);
            if failed {
                add(&mut a.failed, w);
            }
        },
    )?;
    let start = b.windows.monday.date_naive().to_string();
    let agents: Vec<Agent> =
        b.by.into_iter()
            .map(|(agent, a)| Agent { agent, ..a })
            .collect();
    Ok(json!({ "start": start, "proof": rules, "agents": agents }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;
    use chrono::{DateTime, Utc};
    use rusqlite::{params, Connection};
    use serde_json::{json, Value};

    const PR: &str = "https://github.com/acme/app/pull/";

    /// Wednesday 2026-12-09, 12:00 UTC. The week starts on 12-07, the previous one on 11-30.
    fn week(c: &Connection) -> Value {
        let now: DateTime<Utc> = "2026-12-09T12:00:00Z".parse().unwrap();
        board(c, now, &crate::outcome::Rules::default()).unwrap()
    }

    fn task(c: &Connection, id: i64, agent: &str, parent: Option<i64>, state: &str) {
        c.execute(
            "INSERT INTO tasks (id, fingerprint, title, agent, parent_id, state, pr_url, created_at, \
             updated_at) VALUES (?1, 'f:' || ?1, 't', ?2, ?3, ?4, ?5 || ?1, '2026-11-01T10:00:00Z', \
             '2026-11-01T10:00:00Z')",
            params![id, agent, parent, state, PR],
        )
        .unwrap();
    }

    fn moved(c: &Connection, task: i64, body: &str, at: &str) {
        c.execute(
            "INSERT INTO events (task_id, at, author, kind, body) VALUES (?1, ?2, 'timer', 'state', ?3)",
            params![task, at, body],
        )
        .unwrap();
    }

    fn merged(c: &Connection, id: i64, agent: &str, at: &str) {
        task(c, id, agent, None, "merged");
        moved(c, id, "in-review → merged\n\nPR merged", at);
    }

    fn of<'a>(v: &'a Value, agent: &str) -> &'a Value {
        v["agents"]
            .as_array()
            .unwrap()
            .iter()
            .find(|x| x["agent"] == agent)
            .unwrap_or_else(|| panic!("{agent} missing: {v}"))
    }

    // spec: week-measures / Windows of the week / Same moment of the previous week
    #[test]
    fn three_windows() {
        let c = db::memory();
        merged(&c, 1, "sentinel", "2026-12-08T09:00:00Z");
        merged(&c, 2, "sentinel", "2026-12-02T11:00:00Z");
        merged(&c, 3, "sentinel", "2026-12-02T13:00:00Z");
        let w = week(&c);
        assert_eq!(w["start"], "2026-12-07");
        assert_eq!(of(&w, "sentinel")["merged"], json!([1, 1, 2]));
    }

    // spec: week-measures / Agent of a measure / Epic and subtask of the week
    #[test]
    fn an_epic_is_no_task() {
        let c = db::memory();
        task(&c, 1, "skipper", None, "merged");
        task(&c, 2, "skipper", Some(1), "merged");
        moved(&c, 1, "in-progress → merged", "2026-12-08T09:00:00Z");
        moved(&c, 2, "in-review → merged", "2026-12-08T09:00:00Z");
        let w = week(&c);
        assert_eq!(of(&w, "skipper-1")["merged"], json!([1, 0, 0]));
        let all: i64 = w["agents"]
            .as_array()
            .unwrap()
            .iter()
            .map(|a| a["merged"][0].as_i64().unwrap())
            .sum();
        assert_eq!(all, 1, "{w}");
    }

    // spec: week-measures / Agent of a measure / Agent without a task
    // spec: week-measures / Requests and failed passes / Pass still running
    #[test]
    fn requests_and_passes() {
        let c = db::memory();
        merged(&c, 1, "sentinel", "2026-12-08T09:00:00Z");
        c.execute_batch(
            "INSERT INTO passes (agent, at, summary, outcome) VALUES \
               ('auditor', '2026-12-08T08:00:00Z', 'p', 'work'), \
               ('auditor', '2026-12-08T09:00:00Z', 'p', 'failed'), \
               ('auditor', '2026-12-08T10:00:00Z', 'p', NULL);
             INSERT INTO questions (task_id, author, question, asked_at) VALUES \
               (1, 'auditor', 'Q1?', '2026-12-08T10:00:00Z'), \
               (1, 'auditor', 'Q2?', '2026-12-08T11:00:00Z');
             INSERT INTO todos (task_id, author, kind, title, body, created_at) VALUES \
               (1, 'auditor', 'send', 'T', 'b', '2026-12-07T00:00:00Z');",
        )
        .unwrap();
        let w = week(&c);
        let a = of(&w, "auditor");
        assert_eq!(a["has_tasks"], false);
        assert_eq!(of(&w, "sentinel")["has_tasks"], true);
        assert_eq!(a["passes"], json!([2, 0, 0]), "a running pass is left out");
        assert_eq!(a["failed"], json!([1, 0, 0]));
        assert_eq!(a["questions"], json!([2, 0, 0]));
        assert_eq!(a["todos"], json!([1, 0, 0]));
    }

    // spec: week-measures / Time from the PR to the merge / Two merges
    #[test]
    fn time_from_the_pr_to_the_merge() {
        let c = db::memory();
        merged(&c, 1, "sentinel", "2026-12-08T10:00:00Z");
        moved(&c, 1, "ready → in-review", "2026-12-08T08:00:00Z");
        merged(&c, 2, "sentinel", "2026-12-08T10:00:00Z");
        let w = week(&c);
        let a = of(&w, "sentinel");
        assert_eq!(a["merged"][0], 2);
        assert_eq!(a["delays"], json!([[120], [], []]));
    }

    // spec: week-measures / Merged without a question / Question on the PR
    #[test]
    fn merged_without_a_question() {
        let c = db::memory();
        for id in 1..=3 {
            merged(&c, id, "sentinel", "2026-12-08T10:00:00Z");
        }
        c.execute(
            "INSERT INTO questions (task_id, author, question, asked_at, state) \
             VALUES (1, 'unblocker', 'Q?', '2026-12-01T10:00:00Z', 'handled')",
            [],
        )
        .unwrap();
        c.execute(
            "INSERT INTO questions (ref_url, author, question, asked_at, state) \
             VALUES (?1 || '2#discussion', 'unblocker', 'Q?', '2026-12-01T10:00:00Z', 'handled')",
            [PR],
        )
        .unwrap();
        let w = week(&c);
        let a = of(&w, "sentinel");
        assert_eq!((&a["merged"][0], &a["unasked"][0]), (&json!(3), &json!(1)));
    }

    // spec: week-measures / First review of a PR / Gaps, then ok
    #[test]
    fn first_review_of_a_pr() {
        let c = db::memory();
        task(&c, 1, "sentinel", None, "in-review");
        task(&c, 2, "sentinel", None, "in-review");
        for (id, sha, hour, verdict) in [
            (1, "a", 8, "gaps"),
            (1, "b", 9, "ok"),
            (2, "c", 8, "failed"),
            (2, "d", 9, "ok"),
        ] {
            let at = format!("2026-12-08T{hour:02}:00:00Z");
            c.execute(
                "INSERT INTO reviews (pr_key, sha, task_id, launched_at, ended_at, verdict) \
                 VALUES (?1 || ?2, ?3, ?2, ?4, ?4, ?5)",
                params![PR, id, sha, at, verdict],
            )
            .unwrap();
        }
        let w = week(&c);
        let a = of(&w, "sentinel");
        assert_eq!(a["reviewed"], json!([2, 0, 0]));
        assert_eq!(a["review_ok"], json!([1, 0, 0]));
    }

    // spec: week-measures / Problems gone after a merge / Outcomes of the week and since the start
    #[test]
    fn problems_gone_and_back() {
        let c = db::memory();
        for (id, result, at) in [
            (1, "confirmed", "2026-12-08"),
            (2, "no-proof", "2026-12-08"),
            (3, "persistent", "2026-11-09"),
        ] {
            merged(&c, id, "sentinel", "2026-11-05T10:00:00Z");
            c.execute(
                "INSERT INTO outcomes (task_id, merged_at, rule, result, result_at) \
                 VALUES (?1, '2026-11-05T10:00:00Z', 'r', ?2, ?3 || 'T09:00:00Z')",
                params![id, result, at],
            )
            .unwrap();
        }
        let w = week(&c);
        let a = of(&w, "sentinel");
        assert_eq!(a["confirmed"], json!([1, 0, 0]));
        assert_eq!(a["persistent"], json!([0, 0, 0]));
        assert_eq!(a["no_proof"], json!([1, 0, 0]));
        assert_eq!((&a["gone"], &a["back"]), (&json!(1), &json!(1)));
    }

    // spec: week-measures / Signals seen by an agent / Old, new and backlog
    #[test]
    fn signals_seen_new_and_backlog() {
        let c = db::memory();
        c.execute_batch(
            "INSERT INTO signals (id, fingerprint, agent, title, first_day, last_day, backlog) VALUES \
               (1, 'a', 'sentinel', 'old', '2026-11-01', '2026-12-08', 0), \
               (2, 'b', 'sentinel', 'new', '2026-12-08', '2026-12-08', 0), \
               (3, 'c', 'sentinel', 'debt', '2026-11-01', '2026-12-08', 1);
             INSERT INTO signal_days (signal_id, day, count) VALUES \
               (1, '2026-12-07', 4), (1, '2026-12-08', 1), (2, '2026-12-08', 1), (3, '2026-12-08', 1);",
        )
        .unwrap();
        let w = week(&c);
        let a = of(&w, "sentinel");
        assert_eq!(
            a["signals"],
            json!([3, 0, 0]),
            "a signal of two days counts once"
        );
        assert_eq!((&a["new_signals"], &a["backlog"]), (&json!(1), &json!(1)));
    }

    // spec: week-measures / Rejected and stalled tasks / Reason of a rejection
    #[test]
    fn rejected_with_its_reason() {
        let c = db::memory();
        task(&c, 1, "sentinel", None, "ignored");
        c.execute("UPDATE tasks SET closed_reason = 'duplicate'", [])
            .unwrap();
        moved(&c, 1, "proposed → ignored", "2026-12-08T10:00:00Z");
        let w = week(&c);
        let a = of(&w, "sentinel");
        assert_eq!(a["rejected"], json!([1, 0, 0]));
        assert_eq!(a["reasons"], json!({ "duplicate": 1 }));
    }

    // spec: week-measures / Rejected and stalled tasks / Task moved since
    #[test]
    fn stalled_at_the_end_of_each_window() {
        let c = db::memory();
        task(&c, 1, "sentinel", None, "in-progress");
        moved(&c, 1, "proposed → ready", "2026-11-20T10:00:00Z");
        moved(&c, 1, "ready → in-progress", "2026-12-09T10:00:00Z");
        assert_eq!(of(&week(&c), "sentinel")["stalled"], json!([0, 1, 1]));
    }
}
