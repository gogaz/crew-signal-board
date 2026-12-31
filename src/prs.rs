//! View "PRs" of the page: the next step of each open PR of the snapshot, the agents expected on it,
//! and the counts of merged PRs by local day and week. The reads touch the database only.
//! `mark_ready` runs the one command that writes on the forge.

use crate::collect::run_argv;
use crate::repos::Registry;
use crate::wakes::{self, Held, Wake};
use crate::{db, repos, reviews, AppError, Result};
use chrono::{DateTime, Datelike, Duration, NaiveDate, TimeZone};
use rusqlite::{Connection, OptionalExtension};
use serde::Serialize;
use std::collections::{HashMap, HashSet};

/// Timeout of the command of `mark_ready`: the server answers nothing else meanwhile.
const READY_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);
/// Name of a pawn in the agents of a row.
const PAWN: &str = "pawn";

/// What decides the next step of a PR. `verdict` is the review of its head sha: `ok`, `gaps`,
/// `failed`, `running`, `due`, or `none` (no review, and none expected). `checks` is the one of the
/// snapshot, or `missing`: `none` in a repo where another PR has checks.
#[derive(Debug, Clone, Copy)]
pub struct Facts<'a> {
    pub draft: bool,
    pub conflict: bool,
    pub checks: &'a str,
    pub review: &'a str,
    pub open_threads: i64,
    pub verdict: &'a str,
    /// An agent is at work on the PR or about to be.
    pub agent: bool,
}

/// The next step of an open PR: `waiting` when an agent is expected on it, whichever the agent, else
/// the first that applies of `blocked`, `waiting`, `read`, `merge`; and every reason that holds it,
/// whatever the step.
pub fn step(f: &Facts) -> (&'static str, Vec<&'static str>) {
    let mut reasons = Vec::new();
    for (holds, reason) in [
        (f.conflict, "conflict"),
        (f.checks == "failed", "checks-failed"),
        (f.checks == "missing", "no-checks"),
        (f.review == "changes_requested", "changes-requested"),
        (f.open_threads > 0, "open-threads"),
        (f.verdict == "gaps", "gaps"),
    ] {
        if holds {
            reasons.push(reason);
        }
    }
    let blocked = !reasons.is_empty();
    for (holds, reason) in [
        (f.checks == "pending", "checks-running"),
        (f.verdict == "running", "review-running"),
        (f.verdict == "due", "review-due"),
        (f.agent, "agent-expected"),
    ] {
        if holds {
            reasons.push(reason);
        }
    }
    let step = if blocked && !f.agent {
        "blocked"
    } else if !reasons.is_empty() {
        "waiting"
    } else if f.draft {
        "read"
    } else {
        "merge"
    };
    (step, reasons)
}

/// One open PR as `/api/board` carries it.
#[derive(Debug, Clone, Serialize)]
pub struct Row {
    pub pr: String,
    pub repo: String,
    /// Title on the forge; empty until the first watch after the migration.
    pub title: String,
    pub sha_at: String,
    pub draft: bool,
    pub open_threads: i64,
    pub task: Option<i64>,
    pub step: &'static str,
    pub reasons: Vec<&'static str>,
    pub verdict: String,
    /// Reason of the verdict of the head sha: text of an agent.
    pub verdict_reason: String,
    /// The agents at work on the PR or about to be. With one, the step is `waiting`.
    pub agents: Vec<Expected>,
}

/// An agent expected on a PR.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Expected {
    /// Resident id, `skipper-<id>`, `review` or `pawn`.
    pub agent: String,
    /// `running` or `queued`.
    pub state: &'static str,
    /// Hold of the queued wake (`wakes::holds`), empty when the next tick takes it.
    pub hold: &'static str,
}

/// True when the wake names the PR `pr` or its task.
fn names(w: &Wake, pr: &str, task: Option<i64>) -> bool {
    (task.is_some() && w.task_id == task)
        || w.ref_url.as_deref().and_then(repos::pr_key).as_deref() == Some(pr)
}

/// The agents expected on the PR `pr` of the task `task`, one item per agent: first the ones at work
/// (`at_work`, then a pawn by its lock), then the pending wakes. Of several wakes of one agent, the
/// one that nothing holds wins, else the oldest.
fn expected(
    pr: &str,
    task: Option<i64>,
    held: &[Held],
    at_work: &[Wake],
    locks: &[db::Lock],
) -> Vec<Expected> {
    let mut out: Vec<Expected> = Vec::new();
    let mut add =
        |agent: &str, state, hold: &'static str| match out.iter_mut().find(|e| e.agent == agent) {
            Some(e) if hold.is_empty() => e.hold = "",
            Some(_) => {}
            None => out.push(Expected {
                agent: agent.to_string(),
                state,
                hold,
            }),
        };
    for w in at_work.iter().filter(|w| names(w, pr, task)) {
        add(&w.agent, "running", "");
    }
    let pawn = |l: &&db::Lock| {
        l.note.starts_with(db::PAWN_LOCK_NOTE)
            && (l.key == pr || task.is_some_and(|t| l.task_ids.contains(&t)))
    };
    if locks.iter().any(|l| pawn(&l)) {
        add(PAWN, "running", "");
    }
    for h in held {
        if h.wake.kind != wakes::SCHEDULED && names(&h.wake, pr, task) {
            add(&h.wake.agent, "queued", h.hold);
        }
    }
    out
}

/// The part of the version of the board that follows the expected agents: a hold and a lock change
/// with the clock, without a write. Closed words and names of agents, never a time.
pub fn tag(rows: &[Row]) -> String {
    let mut out = String::new();
    for (i, r) in rows.iter().enumerate() {
        for a in &r.agents {
            out.push_str(&format!("{i}.{}.{}.{}_", a.agent, a.state, a.hold));
        }
    }
    out
}

/// The task of each PR: a task in review first, else the most recent one.
fn tasks_by_pr(conn: &Connection) -> Result<HashMap<String, i64>> {
    let mut stmt = conn.prepare(
        "SELECT id, pr_url FROM tasks WHERE pr_url IS NOT NULL \
         ORDER BY state = 'in-review' DESC, id DESC",
    )?;
    let rows: Vec<(i64, String)> = stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut out = HashMap::new();
    for (id, url) in rows {
        if let Some(key) = repos::pr_key(&url) {
            out.entry(key).or_insert(id);
        }
    }
    Ok(out)
}

/// The open PRs of the snapshot, the oldest head sha first. `held`: the pending wakes with their
/// hold (`wakes::holds`).
pub fn open(conn: &Connection, registry: &Registry, held: &[Held]) -> Result<Vec<Row>> {
    let at_work = wakes::at_work(conn)?;
    let locks = db::locks(conn)?;
    let due: HashSet<String> = reviews::expected(conn, registry)?
        .into_iter()
        .map(|d| d.pr)
        .collect();
    let tasks = tasks_by_pr(conn)?;
    let mut stmt = conn.prepare(
        "SELECT p.pr_key, p.repo, p.title, p.sha_at, p.draft, p.conflict, \
         CASE WHEN p.checks = 'none' AND EXISTS (SELECT 1 FROM prs q WHERE q.repo = p.repo \
         AND q.checks <> 'none') THEN 'missing' ELSE p.checks END, p.review, \
         p.open_threads, r.verdict, r.session, COALESCE(r.reason, '') \
         FROM prs p LEFT JOIN reviews r ON r.pr_key = p.pr_key AND r.sha = p.sha \
         WHERE p.state = 'open' ORDER BY p.sha_at, p.pr_key",
    )?;
    let rows = stmt.query_map([], |r| {
        let pr: String = r.get(0)?;
        let (verdict, session): (Option<String>, Option<String>) = (r.get(9)?, r.get(10)?);
        let verdict = match (verdict, session) {
            (Some(v), _) => v,
            (None, Some(_)) => "running".into(),
            (None, None) if due.contains(&pr) => "due".into(),
            (None, None) => "none".into(),
        };
        let (checks, review): (String, String) = (r.get(6)?, r.get(7)?);
        let task = tasks.get(&pr).copied();
        let agents = expected(&pr, task, held, &at_work, &locks);
        let facts = Facts {
            draft: r.get::<_, i64>(4)? != 0,
            conflict: r.get::<_, i64>(5)? != 0,
            checks: &checks,
            review: &review,
            open_threads: r.get(8)?,
            verdict: &verdict,
            agent: !agents.is_empty(),
        };
        let (step, reasons) = step(&facts);
        Ok(Row {
            agents,
            repo: r.get(1)?,
            title: r.get(2)?,
            sha_at: r.get(3)?,
            draft: facts.draft,
            open_threads: facts.open_threads,
            task,
            step,
            reasons,
            verdict_reason: r.get(11)?,
            verdict,
            pr,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Marks the draft `pr` as ready for review on the forge: runs the argv `command` (`pr_ready` of the
/// config) in the folder of its repo, with the URL of the snapshot. Code 1 for a PR that is not in
/// the snapshot, code 2 for one that is not an open draft and for a command that fails. Writes nothing in
/// the database: the next watch reads the change and records its event.
pub fn mark_ready(
    conn: &Connection,
    registry: &Registry,
    command: &[String],
    pr: &str,
) -> Result<()> {
    let found: Option<(String, String, bool)> = conn
        .query_row(
            "SELECT pr_key, repo, state = 'open' AND draft = 1 FROM prs WHERE pr_key = ?1",
            [pr],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    let (url, repo, open_draft) = found
        .ok_or_else(|| AppError::not_found("this PR is not in the snapshot of the PR watch"))?;
    if !open_draft {
        return Err(AppError::usage("this PR is not an open draft"));
    }
    let repo = registry
        .repos
        .get(&repo)
        .ok_or_else(|| AppError::usage(format!("no repo {repo} in the registry")))?;
    let values = [("pr", url)].into_iter().collect();
    run_argv(command, &values, &repo.path, READY_TIMEOUT).map_err(AppError::usage)?;
    Ok(())
}

/// PRs merged today, this week (Monday to Sunday), yesterday and last week.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Merged {
    pub today: i64,
    pub week: i64,
    pub yesterday: i64,
    pub last_week: i64,
}

/// Counts the merged PRs of the snapshot on the day of their merge on the forge, read in the time
/// zone `tz`, with or without a task. `today` is the day in the same zone.
pub fn merged<Tz: TimeZone>(conn: &Connection, today: NaiveDate, tz: &Tz) -> Result<Merged> {
    let monday = today - Duration::days(today.weekday().num_days_from_monday() as i64);
    let mut stmt =
        conn.prepare("SELECT merged_at FROM prs WHERE state = 'merged' AND merged_at IS NOT NULL")?;
    let dates: Vec<String> = stmt
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let mut out = Merged::default();
    for at in dates {
        let Ok(at) = DateTime::parse_from_rfc3339(&at) else {
            continue;
        };
        let day = at.with_timezone(tz).date_naive();
        out.today += i64::from(day == today);
        out.yesterday += i64::from(day == today - Duration::days(1));
        out.week += i64::from(day >= monday && day < monday + Duration::days(7));
        out.last_week += i64::from(day >= monday - Duration::days(7) && day < monday);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;
    use rusqlite::params;

    const PR: &str = "https://github.com/acme/app/pull/40";

    fn facts() -> Facts<'static> {
        Facts {
            draft: false,
            conflict: false,
            checks: "passed",
            review: "none",
            open_threads: 0,
            verdict: "ok",
            agent: false,
        }
    }

    /// Spec `pr-view`, "Next step of a PR": every scenario on the pure function.
    #[test]
    fn next_step_of_a_pr() {
        let f = facts();
        assert_eq!(step(&f), ("merge", vec![]), "green PR out of draft");
        assert_eq!(step(&Facts { draft: true, ..f }), ("read", vec![]));
        assert_eq!(
            step(&Facts {
                review: "changes_requested",
                ..f
            }),
            ("blocked", vec!["changes-requested"])
        );
        assert_eq!(
            step(&Facts {
                conflict: true,
                checks: "pending",
                ..f
            }),
            ("blocked", vec!["conflict", "checks-running"]),
            "conflict while the checks run"
        );
        assert_eq!(
            step(&Facts {
                verdict: "due",
                draft: true,
                ..f
            }),
            ("waiting", vec!["review-due"]),
            "new commit after gaps"
        );
        assert_eq!(
            step(&Facts {
                verdict: "running",
                ..f
            }),
            ("waiting", vec!["review-running"])
        );
        assert_eq!(
            step(&Facts {
                verdict: "gaps",
                open_threads: 2,
                checks: "failed",
                ..f
            }),
            ("blocked", vec!["checks-failed", "open-threads", "gaps"])
        );
        for (checks, verdict) in [("passed", "none"), ("none", "none"), ("passed", "failed")] {
            let f = Facts {
                checks,
                verdict,
                ..f
            };
            assert_eq!(step(&f), ("merge", vec![]), "no review expected: {f:?}");
        }
        let f = facts();
        assert_eq!(
            step(&Facts {
                review: "approved",
                ..f
            })
            .0,
            "merge"
        );
    }

    // spec: pr-view / A PR waits for its expected agent / Agent expected on a green PR
    // spec: pr-view / A PR waits for its expected agent / Agent expected on a green draft
    // spec: pr-view / A PR waits for its expected agent / Agent expected on a PR with a problem
    #[test]
    fn an_expected_agent_wins_over_every_step() {
        let f = Facts {
            agent: true,
            ..facts()
        };
        let draft = Facts { draft: true, ..f };
        let threads = Facts {
            open_threads: 1,
            checks: "pending",
            ..f
        };
        assert_eq!(step(&f), ("waiting", vec!["agent-expected"]));
        assert_eq!(step(&draft), ("waiting", vec!["agent-expected"]));
        assert_eq!(
            step(&threads),
            (
                "waiting",
                vec!["open-threads", "checks-running", "agent-expected"]
            )
        );
        for (f, former) in [(f, "merge"), (draft, "read"), (threads, "blocked")] {
            assert_eq!(step(&Facts { agent: false, ..f }).0, former);
        }
    }

    fn registry(review: bool) -> Registry {
        let mut app = serde_json::json!({ "path": "/m", "github": "acme/app", "status": "home",
                                          "base": "main" });
        if review {
            app["review"] = serde_json::json!({ "template": "review" });
        }
        let repos = serde_json::from_value(serde_json::json!({ "app": app })).unwrap();
        Registry::build("/m", Some(repos)).unwrap()
    }

    fn pr(c: &Connection, url: &str, sha: &str, sha_at: &str, state: &str, merged: Option<&str>) {
        c.execute(
            "INSERT OR REPLACE INTO prs (pr_key, repo, branch, sha, state, draft, checks, \
             conflict, comments, reviews, threads, thread_comments, seen_at, sha_at, title, \
             merged_at) VALUES (?1, 'app', 'b', ?2, ?3, 0, 'passed', 0, 0, 0, 0, 0, 'x', ?4, \
             '<b>t</b>', ?5)",
            params![url, sha, state, sha_at, merged],
        )
        .unwrap();
    }

    fn task(c: &mut Connection, fp: &str, state: &str) -> i64 {
        let mut f = db::Fields::default();
        f.set("fingerprint", fp);
        f.set("title", "t");
        f.set("agent", "sentinel");
        f.set("complexity", "easy");
        f.set("state", state);
        f.set("pr_url", PR);
        db::add_task(c, f, "cli").ok().unwrap()
    }

    /// "New commit after gaps", "No review expected", "PR without a task", the order of the rows,
    /// and a pawn at work: its lock delays the review, the PR still waits for it.
    #[test]
    fn rows_of_the_open_prs() {
        let mut c = db::memory();
        let alone = "https://github.com/acme/app/pull/7";
        pr(&c, PR, "aaa1111", "2026-12-10T10:00:00Z", "open", None);
        pr(&c, alone, "ccc3333", "2026-12-10T09:00:00Z", "open", None);
        let ended = "https://github.com/acme/app/pull/8";
        pr(&c, ended, "ddd", "2026-12-01T09:00:00Z", "merged", None);
        let id = task(&mut c, "t:40", "in-review");
        c.execute(
            "INSERT INTO reviews (pr_key, sha, task_id, session, launched_at, ended_at, verdict, \
             reason) VALUES (?1, 'aaa1111', ?2, 's', 'x', 'x', 'gaps', 'the export is missing')",
            params![PR, id],
        )
        .unwrap();
        let rows = open(&c, &registry(true), &[]).unwrap();
        assert_eq!(rows.len(), 2, "a merged PR is not there");
        assert_eq!(
            (rows[0].pr.as_str(), rows[0].task, rows[0].step),
            (alone, None, "merge"),
            "oldest sha first, no review without a task"
        );
        assert_eq!(rows[0].verdict, "none");
        assert_eq!((rows[1].task, rows[1].step), (Some(id), "blocked"));
        assert_eq!(rows[1].reasons, ["gaps"]);
        assert_eq!(rows[1].verdict_reason, "the export is missing");
        assert_eq!(rows[1].title, "<b>t</b>", "as it is: the page escapes it");

        pr(&c, PR, "bbb2222", "2026-12-10T10:30:00Z", "open", None);
        db::take_lock(&mut c, &id.to_string(), 60, "pawn", "cli")
            .unwrap()
            .unwrap();
        let rows = open(&c, &registry(true), &[]).unwrap();
        assert_eq!((rows[1].step, rows[1].verdict.as_str()), ("waiting", "due"));
        assert_eq!(rows[1].verdict_reason, "", "no reason of the former sha");
        let rows = open(&c, &registry(false), &[]).unwrap();
        assert_eq!((rows[1].step, rows[1].verdict.as_str()), ("merge", "none"));
    }

    // spec: pr-view / Next step of a PR / Head commit without checks
    // spec: pr-view / Next step of a PR / Repo without checks
    #[test]
    fn a_pr_without_checks_is_blocked_in_a_repo_with_checks() {
        let c = db::memory();
        pr(&c, PR, "aaa1111", "2026-12-10T10:00:00Z", "open", None);
        c.execute("UPDATE prs SET checks = 'none'", []).unwrap();
        let row = |c: &Connection| {
            let rows = open(c, &registry(false), &[]).unwrap();
            let r = rows.iter().find(|r| r.pr == PR).unwrap();
            (r.step, r.reasons.clone())
        };
        assert_eq!(row(&c), ("merge", vec![]), "no PR of the repo has checks");
        let other = "https://github.com/acme/app/pull/41";
        pr(&c, other, "bbb", "2026-12-10T09:00:00Z", "merged", None);
        c.execute("UPDATE prs SET repo = 'lib' WHERE pr_key = ?1", [other])
            .unwrap();
        assert_eq!(row(&c), ("merge", vec![]), "checks of another repo");
        c.execute("UPDATE prs SET repo = 'app' WHERE pr_key = ?1", [other])
            .unwrap();
        assert_eq!(row(&c), ("blocked", vec!["no-checks"]));
    }

    fn wake(c: &Connection, agent: &str, kind: &str, task: Option<i64>, pr: Option<&str>) -> i64 {
        c.execute(
            "INSERT INTO wakes (agent, kind, task_id, ref_url, at) \
             VALUES (?1, ?2, ?3, ?4, '2026-12-10T10:00:00Z')",
            params![agent, kind, task, pr],
        )
        .unwrap();
        c.last_insert_rowid()
    }

    /// The agents of the row of `PR`, as `agent state hold`.
    fn agents(c: &Connection) -> Vec<String> {
        let cfg: crate::config::Config =
            serde_json::from_value(serde_json::json!({ "default_repo_dir": "/x" })).unwrap();
        let now = "2026-12-10T10:05:00Z".parse().unwrap();
        let local = "2026-12-10T10:05:00".parse().unwrap();
        let held = wakes::holds(c, &cfg, now, local).unwrap();
        let rows = open(c, &registry(true), &held).unwrap();
        let row = rows.iter().find(|r| r.pr == PR).unwrap();
        assert_eq!(row.step, "waiting");
        let mut reasons = vec!["review-due"];
        if !row.agents.is_empty() {
            reasons.push("agent-expected");
        }
        assert_eq!(row.reasons, reasons);
        row.agents
            .iter()
            .map(|a| format!("{} {} {}", a.agent, a.state, a.hold).trim().into())
            .collect()
    }

    /// A PR of a task in review, whose review is due.
    fn board() -> (Connection, i64) {
        let mut c = db::memory();
        pr(&c, PR, "aaa1111", "2026-12-10T10:00:00Z", "open", None);
        let id = task(&mut c, "t:40", "in-review");
        c.execute("DELETE FROM wakes", []).unwrap();
        (c, id)
    }

    // spec: pr-view / Agent expected on a PR / Pending event
    // spec: pr-view / Agent expected on a PR / Agent at work
    // spec: pr-view / Agent expected on a PR / End of the session
    #[test]
    fn an_event_of_the_pr_expects_its_agent_until_its_session_ends() {
        let (mut c, id) = board();
        assert!(agents(&c).is_empty());
        // Another PR, and the epic of another task: not this row.
        wake(&c, "captain", "note", None, Some(&PR.replace("40", "41")));
        wake(&c, "captain", "note", None, None);
        let w = wake(&c, "unblocker", "answer", None, Some(PR));
        c.execute(
            "INSERT INTO passes (agent, at, summary, outcome) \
             VALUES ('routine-unblocker', '2026-12-10T10:01:00Z', 's', 'work')",
            [],
        )
        .unwrap();
        assert_eq!(agents(&c), ["unblocker queued interval"]);

        wakes::deliver(&mut c, &[w], "local_s1", "2026-12-10T10:04:00Z").unwrap();
        db::publish_pass(
            &mut c,
            "routine-unblocker",
            "started",
            Some("local_s1"),
            None,
        )
        .unwrap();
        assert!(agents(&c).is_empty(), "a session without its lock is dead");
        db::take_lock(&mut c, "pass:routine-unblocker", 60, "s", "timer")
            .unwrap()
            .unwrap();
        assert_eq!(agents(&c), ["unblocker running"]);
        // Two agents, and a second wake of the one at work: "running" wins.
        wake(&c, "unblocker", "note", Some(id), None);
        wake(&c, "captain", "comment", Some(id), None);
        assert_eq!(agents(&c), ["unblocker running", "captain queued"]);
        c.execute("DELETE FROM wakes WHERE state = 'pending'", [])
            .unwrap();
        let done = Some(db::PassOutcome::Work);
        db::publish_pass(&mut c, "routine-unblocker", "done", Some("local_s1"), done).unwrap();
        assert!(agents(&c).is_empty(), "its pass is published");
    }

    /// The engine ends a session that published nothing: its event waits again.
    // spec: pr-view / Agent expected on a PR / Session that ends without a pass
    #[test]
    fn a_session_ended_by_the_engine_still_expects_its_agent() {
        let (mut c, id) = board();
        let w = wake(&c, "unblocker", "note", Some(id), None);
        wakes::deliver(&mut c, &[w], "local_s1", "2026-12-10T10:04:00Z").unwrap();
        db::publish_pass(
            &mut c,
            "routine-unblocker",
            "started",
            Some("local_s1"),
            None,
        )
        .unwrap();
        db::take_lock(&mut c, "pass:routine-unblocker", 60, "s", "timer")
            .unwrap()
            .unwrap();
        assert_eq!(agents(&c), ["unblocker running"]);
        let silent = db::PassOutcome::Silent;
        db::finish_pass(&mut c, "local_s1", "ended", silent).unwrap();
        c.execute("DELETE FROM locks", []).unwrap();
        assert_eq!(agents(&c), ["unblocker queued interval"]);
    }

    /// Two wakes of one agent give one item: a free one wins, else the oldest gives the hold.
    #[test]
    fn two_wakes_of_one_agent_give_one_item() {
        let (mut c, id) = board();
        wake(&c, "unblocker", wakes::UNBLOCK_ASKED, Some(id), Some(PR));
        // The lock of the operator holds the request, not the fact. It is not an agent.
        db::take_lock(&mut c, PR, 60, "by hand", "cli")
            .unwrap()
            .unwrap();
        assert_eq!(agents(&c), ["unblocker queued lock"]);
        wake(&c, "unblocker", "note", Some(id), None);
        assert_eq!(agents(&c), ["unblocker queued"]);
    }

    // spec: pr-view / Agent expected on a PR / Scheduled pass of a skipper
    #[test]
    fn a_scheduled_pass_expects_nobody() {
        let (mut c, id) = board();
        let epic = task(&mut c, "e:141", "in-progress");
        c.execute_batch(&format!(
            "UPDATE tasks SET agent = '{}', pr_url = NULL WHERE id = {epic}; \
             UPDATE tasks SET parent_id = {epic} WHERE id = {id}; DELETE FROM wakes;",
            db::SKIPPER
        ))
        .unwrap();
        let skipper = format!("skipper-{epic}");
        // The wake of a schedule carries the epic; one on the subtask gives no item either.
        for task in [epic, id] {
            wake(&c, &skipper, wakes::SCHEDULED, Some(task), None);
        }
        assert!(agents(&c).is_empty());
        wake(&c, &skipper, "comment", Some(id), None);
        assert_eq!(agents(&c), [format!("{skipper} queued")], "an event");
    }

    /// The lock of a pawn on the task or on the PR; not once it expired.
    #[test]
    fn a_pawn_is_at_work_while_it_holds_its_lock() {
        let (mut c, id) = board();
        let note = format!("{}s1", db::PAWN_LOCK_NOTE);
        for key in [id.to_string(), PR.to_string()] {
            db::take_lock(&mut c, &key, 60, &note, "board")
                .unwrap()
                .unwrap();
            assert_eq!(agents(&c), ["pawn running"], "{key}");
            c.execute("UPDATE locks SET expires_at = '2026-01-01T00:00:00Z'", [])
                .unwrap();
            assert!(agents(&c).is_empty(), "expired");
        }
    }

    /// Spec `pr-view`, "Counts of merged PRs", one hour ahead of UTC.
    #[test]
    fn merged_prs_by_local_day_and_week() {
        let c = db::memory();
        let tz = chrono::FixedOffset::east_opt(3600).unwrap();
        let mut n = 0;
        let mut add = |count: usize, at: &str| {
            for _ in 0..count {
                n += 1;
                let url = format!("https://github.com/acme/app/pull/{n}");
                pr(&c, &url, "s", "x", "merged", Some(at));
            }
        };
        // Tuesday 2026-12-08: the first merge after midnight in local time is still Monday in UTC.
        add(9, "2026-12-08T09:00:00Z");
        add(1, "2026-12-07T23:30:00Z");
        add(16, "2026-12-07T10:00:00Z");
        add(1, "2026-12-07T22:50:00Z");
        add(53, "2026-12-03T10:00:00Z");
        add(1, "2026-12-06T22:59:00Z");
        add(5, "2026-11-29T22:59:00Z");
        add(1, "not a date");
        pr(
            &c,
            "https://github.com/acme/app/pull/900",
            "s",
            "x",
            "merged",
            None,
        );
        let day = |s: &str| s.parse::<NaiveDate>().unwrap();
        let tuesday = merged(&c, day("2026-12-08"), &tz).unwrap();
        let want = Merged {
            today: 10,
            week: 27,
            yesterday: 17,
            last_week: 54,
        };
        assert_eq!(tuesday, want);
        let monday = merged(&c, day("2026-12-07"), &tz).unwrap();
        assert_eq!(
            (monday.yesterday, monday.last_week),
            (1, 54),
            "Monday: yesterday is in last week"
        );
    }
}
