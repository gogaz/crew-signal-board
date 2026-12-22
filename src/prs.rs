//! View "PRs" of the page: the next step of each open PR of the snapshot, and the counts of merged
//! PRs by local day and week. Reads the database only: no command, no forge.

use crate::repos::Registry;
use crate::{repos, reviews, Result};
use chrono::{DateTime, Datelike, Duration, NaiveDate, TimeZone};
use rusqlite::Connection;
use serde::Serialize;
use std::collections::{HashMap, HashSet};

/// What decides the next step of a PR. `verdict` is the review of its head sha: `ok`, `gaps`,
/// `failed`, `running`, `due`, or `none` (no review, and none expected).
#[derive(Debug, Clone, Copy)]
pub struct Facts<'a> {
    pub draft: bool,
    pub conflict: bool,
    pub checks: &'a str,
    pub review: &'a str,
    pub open_threads: i64,
    pub verdict: &'a str,
}

/// The next step of an open PR, the first that applies: `blocked`, `waiting`, `read`, `merge`; and
/// every reason that holds it, whatever the step.
pub fn step(f: &Facts) -> (&'static str, Vec<&'static str>) {
    let mut reasons = Vec::new();
    for (holds, reason) in [
        (f.conflict, "conflict"),
        (f.checks == "failed", "checks-failed"),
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
    ] {
        if holds {
            reasons.push(reason);
        }
    }
    let step = if blocked {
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

/// The open PRs of the snapshot, the oldest head sha first.
pub fn open(conn: &Connection, registry: &Registry) -> Result<Vec<Row>> {
    let due: HashSet<String> = reviews::expected(conn, registry)?
        .into_iter()
        .map(|d| d.pr)
        .collect();
    let tasks = tasks_by_pr(conn)?;
    let mut stmt = conn.prepare(
        "SELECT p.pr_key, p.repo, p.title, p.sha_at, p.draft, p.conflict, p.checks, p.review, \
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
        let facts = Facts {
            draft: r.get::<_, i64>(4)? != 0,
            conflict: r.get::<_, i64>(5)? != 0,
            checks: &checks,
            review: &review,
            open_threads: r.get(8)?,
            verdict: &verdict,
        };
        let (step, reasons) = step(&facts);
        Ok(Row {
            repo: r.get(1)?,
            title: r.get(2)?,
            sha_at: r.get(3)?,
            draft: facts.draft,
            open_threads: facts.open_threads,
            task: tasks.get(&pr).copied(),
            step,
            reasons,
            verdict_reason: r.get(11)?,
            verdict,
            pr,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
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
        assert_eq!(
            step(&Facts {
                review: "approved",
                ..f
            })
            .0,
            "merge"
        );
    }

    fn registry(review: bool) -> Registry {
        let mut app = serde_json::json!({ "path": "/m", "github": "acme/app", "status": "home",
                                          "base": "main" });
        if review {
            app["review"] = serde_json::json!({ "template": "review", "harness": "review" });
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
        let rows = open(&c, &registry(true)).unwrap();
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
        let rows = open(&c, &registry(true)).unwrap();
        assert_eq!((rows[1].step, rows[1].verdict.as_str()), ("waiting", "due"));
        assert_eq!(rows[1].verdict_reason, "", "no reason of the former sha");
        let rows = open(&c, &registry(false)).unwrap();
        assert_eq!((rows[1].step, rows[1].verdict.as_str()), ("merge", "none"));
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
