//! What holds each open automatic epic, and what a finished one cost, served to the page as `epics`
//! of `/api/board`. A manual epic has no part in it: it moves only when the operator asks.

use crate::{outcome, prs, repos, Result};
use chrono::DateTime;
use rusqlite::{Connection, OptionalExtension};
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};

/// An open epic.
#[derive(Serialize, Debug)]
struct Open {
    id: i64,
    merged: i64,
    /// Subtasks that are not rejected.
    total: i64,
    /// Date of the last merge; without a merge, the creation of the epic.
    last_merge: String,
    passes: i64,
    questions: i64,
    /// Who acts next: `you`, `crew`, `skipper`, `scheduled` or `nobody`.
    next: &'static str,
    /// What waits for the operator: PRs to read or to merge, open questions, to-dos with a result.
    prs: i64,
    asked: i64,
    todos: i64,
    /// Date of the next scheduled pass, for `scheduled`.
    at: Option<String>,
}

/// A subtask of an epic.
struct Subtask {
    id: i64,
    state: String,
}

/// A number over the finished epics, with its lowest and highest value.
#[derive(Serialize, Debug, PartialEq)]
struct Spread {
    value: f64,
    min: f64,
    max: f64,
}

fn round(n: f64) -> f64 {
    (n * 10.0).round() / 10.0
}

/// The lowest and the highest value of `list` around `value`; `None` for an empty list.
fn spread(value: Option<f64>, list: &[f64]) -> Option<Spread> {
    let min = list.iter().copied().reduce(f64::min)?;
    let max = list.iter().copied().reduce(f64::max)?;
    Some(Spread {
        value: round(value?),
        min: round(min),
        max: round(max),
    })
}

fn median(list: &[f64]) -> Option<f64> {
    let mut v = list.to_vec();
    v.sort_by(f64::total_cmp);
    let n = v.len();
    match n {
        0 => None,
        _ if n % 2 == 1 => Some(v[n / 2]),
        _ => Some((v[n / 2 - 1] + v[n / 2]) / 2.0),
    }
}

/// Rows `(key, count)` of a query.
fn counts(conn: &Connection, sql: &str) -> Result<HashMap<String, i64>> {
    let mut stmt = conn.prepare(sql)?;
    let list = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
    Ok(list.collect::<rusqlite::Result<_>>()?)
}

/// Questions of each task: all of them, and the open ones. A question on a PR goes to its task.
fn questions(conn: &Connection) -> Result<HashMap<i64, (i64, i64)>> {
    let mut by_pr = HashMap::new();
    let mut stmt = conn.prepare("SELECT id, pr_url FROM tasks WHERE pr_url IS NOT NULL")?;
    for row in stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))? {
        let (id, url) = row?;
        if let Some(pr) = repos::pr_key(&url) {
            by_pr.insert(pr, id);
        }
    }
    let mut stmt = conn.prepare("SELECT task_id, ref_url, state = 'open' FROM questions")?;
    let list = stmt.query_map([], |r| {
        Ok((
            r.get::<_, Option<i64>>(0)?,
            r.get::<_, Option<String>>(1)?,
            r.get::<_, i64>(2)?,
        ))
    })?;
    let mut out: HashMap<i64, (i64, i64)> = HashMap::new();
    for row in list {
        let (task, url, open) = row?;
        let pr = || by_pr.get(&repos::pr_key(url.as_deref()?)?).copied();
        if let Some(id) = task.or_else(pr) {
            let q = out.entry(id).or_default();
            q.0 += 1;
            q.1 += open;
        }
    }
    Ok(out)
}

/// Next one-time schedule of the skipper of an epic.
fn scheduled(conn: &Connection, epic: i64) -> Result<Option<String>> {
    Ok(conn
        .query_row(
            "SELECT at FROM schedules WHERE target_kind = 'skipper' AND target = ?1 \
             AND at IS NOT NULL AND enabled = 1 ORDER BY at LIMIT 1",
            [epic.to_string()],
            |r| r.get(0),
        )
        .optional()?)
}

/// `epics` of `/api/board`. `prs`: the open PRs with their step (`prs::open`), the one definition of
/// what waits for the operator on a PR.
pub fn board(conn: &Connection, prs: &[prs::Row]) -> Result<Value> {
    let merges = outcome::merge_events(conn)?;
    let questions = questions(conn)?;
    let passes = counts(
        conn,
        "SELECT agent, count(*) FROM passes WHERE outcome IS NOT NULL AND agent LIKE 'skipper-%' \
         GROUP BY 1",
    )?;
    let events = counts(
        conn,
        "SELECT agent, count(*) FROM wakes WHERE state = 'pending' AND agent LIKE 'skipper-%' \
         GROUP BY 1",
    )?;
    let todos = counts(
        conn,
        "SELECT CAST(task_id AS TEXT), count(*) FROM todos WHERE state = 'open' \
         AND wants_result = 1 AND task_id IS NOT NULL GROUP BY 1",
    )?;
    let steps: HashMap<i64, &str> = prs
        .iter()
        .filter_map(|p| p.task.map(|t| (t, p.step)))
        .collect();

    let mut subtasks: BTreeMap<i64, Vec<Subtask>> = BTreeMap::new();
    let mut stmt =
        conn.prepare("SELECT parent_id, id, state FROM tasks WHERE parent_id IS NOT NULL")?;
    for row in stmt.query_map([], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            Subtask {
                id: r.get(1)?,
                state: r.get(2)?,
            },
        ))
    })? {
        let (epic, s) = row?;
        subtasks.entry(epic).or_default().push(s);
    }

    let mut open = Vec::new();
    let (mut count, mut rejected) = (0, 0);
    let (mut days, mut all) = (Vec::new(), [0; 3]);
    let (mut per_pass, mut per_question) = (Vec::new(), Vec::new());
    let mut stmt = conn.prepare(
        "SELECT id, state, created_at FROM tasks WHERE agent = 'skipper' AND parent_id IS NULL \
         AND skipper_mode = 'auto' AND state <> 'paused' ORDER BY id",
    )?;
    let epics: Vec<(i64, String, String)> = stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for (id, state, created_at) in epics {
        if state == "ignored" {
            rejected += 1;
            continue;
        }
        let list = subtasks.get(&id).map_or(&[][..], |v| v);
        let ids = || std::iter::once(id).chain(list.iter().map(|s| s.id));
        let with = |state: &str| list.iter().filter(|s| s.state == state).count() as i64;
        let skipper = format!("skipper-{id}");
        let merged = with("merged");
        let passes = passes.get(&skipper).copied().unwrap_or(0);
        let (mut all_questions, mut asked) = (0, 0);
        for (n, o) in ids().filter_map(|i| questions.get(&i)) {
            all_questions += n;
            asked += o;
        }
        if state == "merged" {
            count += 1;
            let end = merges
                .get(&id)
                .and_then(|m| DateTime::parse_from_rfc3339(m).ok());
            let start = DateTime::parse_from_rfc3339(&created_at).ok();
            if let (Some(start), Some(end)) = (start, end) {
                days.push((end - start).num_minutes().max(0) as f64 / 1440.0);
            }
            if merged > 0 {
                for (sum, n) in all.iter_mut().zip([merged, passes, all_questions]) {
                    *sum += n;
                }
                per_pass.push(passes as f64 / merged as f64);
                per_question.push(all_questions as f64 / merged as f64);
            }
            continue;
        }
        let prs = list
            .iter()
            .filter(|s| s.state == "in-review")
            .filter(|s| matches!(steps.get(&s.id), Some(&"read") | Some(&"merge")))
            .count() as i64;
        let todos: i64 = ids().filter_map(|i| todos.get(&i.to_string())).sum();
        let at = scheduled(conn, id)?;
        let next = if state == "proposed" || prs + asked + todos > 0 {
            "you"
        } else if with("in-progress") + with("in-review") > 0 {
            "crew"
        } else if with("ready") > 0 || events.contains_key(&skipper) {
            "skipper"
        } else if at.is_some() {
            "scheduled"
        } else {
            "nobody"
        };
        open.push(Open {
            id,
            merged,
            total: list.len() as i64 - with("ignored"),
            last_merge: list
                .iter()
                .filter(|s| s.state == "merged")
                .filter_map(|s| merges.get(&s.id))
                .max()
                .unwrap_or(&created_at)
                .clone(),
            passes,
            questions: all_questions,
            next,
            prs,
            asked,
            todos,
            at: at.filter(|_| next == "scheduled"),
        });
    }
    let [merged, passes, questions] = all;
    let per = |n: i64| (merged > 0).then(|| n as f64 / merged as f64);
    Ok(json!({
        "open": open,
        "closed": {
            "count": count,
            "rejected": rejected,
            "days": spread(median(&days), &days),
            "passes": spread(per(passes), &per_pass),
            "questions": spread(per(questions), &per_question),
        },
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{db, prs};
    use rusqlite::{params, Connection};
    use serde_json::{json, Value};

    fn epics(c: &Connection, prs: &[prs::Row]) -> Value {
        board(c, prs).unwrap()
    }

    /// An epic created on 2026-12-01.
    fn epic(c: &Connection, id: i64, state: &str, mode: &str) {
        c.execute(
            "INSERT INTO tasks (id, fingerprint, title, agent, state, skipper_mode, created_at, \
             updated_at) VALUES (?1, 'e:' || ?1, 'e', 'skipper', ?2, ?3, '2026-12-01T00:00:00Z', 'x')",
            params![id, state, mode],
        )
        .unwrap();
    }

    fn subtask(c: &Connection, id: i64, epic: i64, state: &str) {
        c.execute(
            "INSERT INTO tasks (id, fingerprint, title, agent, parent_id, state, created_at, updated_at) \
             VALUES (?1, 's:' || ?1, 's', 'skipper', ?2, ?3, '2026-12-01T00:00:00Z', 'x')",
            params![id, epic, state],
        )
        .unwrap();
    }

    fn merged_at(c: &Connection, task: i64, at: &str) {
        c.execute(
            "INSERT INTO events (task_id, at, author, kind, body) \
             VALUES (?1, ?2, 'timer', 'state', 'in-review → merged')",
            params![task, at],
        )
        .unwrap();
    }

    fn passes(c: &Connection, epic: i64, n: usize) {
        for _ in 0..n {
            c.execute(
                "INSERT INTO passes (agent, at, summary, outcome) \
                 VALUES ('skipper-' || ?1, '2026-12-02T00:00:00Z', 'p', 'work')",
                [epic],
            )
            .unwrap();
        }
    }

    fn question(c: &Connection, task: i64, state: &str) {
        c.execute(
            "INSERT INTO questions (task_id, author, question, asked_at, state) \
             VALUES (?1, 'skipper', 'Q?', '2026-12-02T00:00:00Z', ?2)",
            params![task, state],
        )
        .unwrap();
    }

    fn row(task: i64, step: &'static str) -> prs::Row {
        prs::Row {
            pr: format!("https://github.com/acme/app/pull/{task}"),
            repo: "acme/app".into(),
            title: String::new(),
            sha_at: String::new(),
            draft: step == "read",
            open_threads: 0,
            task: Some(task),
            step,
            reasons: vec![],
            verdict: "ok".into(),
            verdict_reason: String::new(),
            agents: vec![],
        }
    }

    fn only(v: &Value) -> &Value {
        let open = v["open"].as_array().unwrap();
        assert_eq!(open.len(), 1, "{v}");
        &open[0]
    }

    // spec: epic-measures / Epics measured / Manual and paused epics
    #[test]
    fn automatic_epics_only() {
        let c = db::memory();
        epic(&c, 1, "in-progress", "auto");
        epic(&c, 2, "in-progress", "manual");
        epic(&c, 3, "paused", "auto");
        epic(&c, 4, "merged", "manual");
        let v = epics(&c, &[]);
        assert_eq!(only(&v)["id"], 1);
        assert_eq!(v["closed"]["count"], 0, "a manual epic has no part in it");
    }

    // spec: epic-measures / Progress and cost of an open epic / Epic under way
    #[test]
    fn progress_and_cost() {
        let c = db::memory();
        epic(&c, 1, "in-progress", "auto");
        for (id, state) in [
            (2, "merged"),
            (3, "merged"),
            (4, "in-progress"),
            (5, "ignored"),
        ] {
            subtask(&c, id, 1, state);
        }
        merged_at(&c, 2, "2026-12-10T10:00:00Z");
        merged_at(&c, 3, "2026-12-08T10:00:00Z");
        passes(&c, 1, 6);
        question(&c, 2, "handled");
        let v = epics(&c, &[]);
        let e = only(&v);
        assert_eq!((&e["merged"], &e["total"]), (&json!(2), &json!(3)));
        assert_eq!(e["last_merge"], "2026-12-10T10:00:00Z");
        assert_eq!((&e["passes"], &e["questions"]), (&json!(6), &json!(1)));
    }

    // spec: epic-measures / Who acts next on an epic / PRs to read
    #[test]
    fn the_operator_comes_first() {
        let c = db::memory();
        epic(&c, 1, "in-progress", "auto");
        subtask(&c, 2, 1, "in-review");
        subtask(&c, 3, 1, "in-review");
        subtask(&c, 4, 1, "in-progress");
        let v = epics(&c, &[row(2, "read"), row(3, "merge")]);
        assert_eq!(
            (&only(&v)["next"], &only(&v)["prs"]),
            (&json!("you"), &json!(2))
        );
    }

    /// The other cases of `you`: a question, a to-do that expects a result, a plan to approve.
    #[test]
    fn what_waits_for_the_operator() {
        let c = db::memory();
        epic(&c, 1, "in-progress", "auto");
        subtask(&c, 2, 1, "in-progress");
        let todo = |wants: i64| {
            c.execute(
                "INSERT INTO todos (task_id, author, kind, title, body, wants_result, created_at) \
                 VALUES (1, 'skipper-1', 'send', 'T', 'b', ?1, 'x')",
                [wants],
            )
            .unwrap();
        };
        todo(0);
        assert_eq!(only(&epics(&c, &[]))["next"], "crew", "nobody waits for it");
        todo(1);
        assert_eq!(only(&epics(&c, &[]))["next"], "you");
        c.execute("DELETE FROM todos", []).unwrap();
        question(&c, 2, "open");
        assert_eq!(only(&epics(&c, &[]))["next"], "you");
        c.execute("DELETE FROM questions", []).unwrap();
        c.execute("UPDATE tasks SET state = 'proposed' WHERE id = 1", [])
            .unwrap();
        assert_eq!(only(&epics(&c, &[]))["next"], "you");
    }

    // spec: epic-measures / Who acts next on an epic / PR blocked
    #[test]
    fn a_blocked_pr_is_for_the_crew() {
        let c = db::memory();
        epic(&c, 1, "in-progress", "auto");
        subtask(&c, 2, 1, "in-review");
        assert_eq!(only(&epics(&c, &[row(2, "blocked")]))["next"], "crew");
        assert_eq!(only(&epics(&c, &[]))["next"], "crew", "PR not seen yet");
    }

    // spec: epic-measures / Who acts next on an epic / Ready subtask
    #[test]
    fn a_ready_subtask_is_for_the_skipper() {
        let c = db::memory();
        epic(&c, 1, "in-progress", "auto");
        subtask(&c, 2, 1, "ready");
        assert_eq!(only(&epics(&c, &[]))["next"], "skipper");
    }

    // spec: epic-measures / Who acts next on an epic / Next pass scheduled
    // spec: epic-measures / Who acts next on an epic / Nothing in sight
    #[test]
    fn scheduled_or_nobody() {
        let c = db::memory();
        epic(&c, 1, "in-progress", "auto");
        subtask(&c, 2, 1, "merged");
        assert_eq!(only(&epics(&c, &[]))["next"], "nobody");
        c.execute(
            "INSERT INTO schedules (target_kind, target, at, author, created_at) \
             VALUES ('skipper', '1', '2027-01-05T08:30:00Z', 'skipper-1', 'x')",
            [],
        )
        .unwrap();
        let v = epics(&c, &[]);
        assert_eq!(only(&v)["next"], "scheduled");
        assert_eq!(only(&v)["at"], "2027-01-05T08:30:00Z");
        c.execute("UPDATE schedules SET enabled = 0", []).unwrap();
        assert_eq!(only(&epics(&c, &[]))["next"], "nobody");
        c.execute(
            "INSERT INTO wakes (agent, kind, at) VALUES ('skipper-1', 'answer', 'x')",
            [],
        )
        .unwrap();
        assert_eq!(only(&epics(&c, &[]))["next"], "skipper", "pending event");
    }

    // spec: epic-measures / Summary of the finished epics / Three closed epics
    #[test]
    fn finished_epics() {
        let c = db::memory();
        epic(&c, 1, "merged", "auto");
        epic(&c, 2, "merged", "auto");
        epic(&c, 3, "ignored", "auto");
        merged_at(&c, 1, "2026-12-05T00:00:00Z");
        merged_at(&c, 2, "2026-12-09T00:00:00Z");
        subtask(&c, 10, 1, "merged");
        for id in 20..24 {
            subtask(&c, id, 2, "merged");
            question(&c, id, "handled");
        }
        question(&c, 10, "handled");
        passes(&c, 1, 10);
        passes(&c, 2, 10);
        let v = epics(&c, &[]);
        let s = &v["closed"];
        assert_eq!((&s["count"], &s["rejected"]), (&json!(2), &json!(1)));
        let of = |k: &str| {
            let f = |x: &str| s[k][x].as_f64().unwrap();
            [f("value"), f("min"), f("max")]
        };
        assert_eq!(of("days"), [6.0, 4.0, 8.0]);
        assert_eq!(of("passes"), [4.0, 2.5, 10.0]);
        assert_eq!(of("questions"), [1.0, 1.0, 1.0]);
        assert_eq!(v["open"], json!([]));
    }
}
