//! Review pawns: the engine launches one session per PR and per head sha, reads the verdict line
//! of its answer, and writes the verdict on the task. No model decides which sha needs a review.
//!
//! The table `reviews` is the guard ("once per sha"), the queue (a row without a session waits for
//! its next attempt) and the verdict. The tick derives the work to do from the snapshot of the PR
//! watch (`prs`), the `in-review` tasks and this table, at each pass.

use crate::agents::{self, ReviewOf};
use crate::config::{Config, Paths};
use crate::repos::{self, Registry};
use crate::{db, text, AppError, Result, EXIT_LOCKED};
use chrono::{DateTime, Utc};
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;

/// The verdicts that a review pawn writes on its `verdict:` line.
pub const VERDICTS: [&str; 2] = ["ok", "gaps"];
/// Attempts of a sha before its review is `failed`.
pub const ATTEMPTS: i64 = 2;
/// A review without an end after this long is a failed attempt (the machine stopped).
pub const DEAD_MIN: i64 = 60;
/// The answer kept on a review and in its `verdict` event is cut at this length (characters).
pub const DETAIL_MAX: usize = crate::reports::TEXT_MAX;
/// Length of the `reason:` line of a verdict kept (characters). A pawn report keeps more
/// (`reports::REASON_MAX`): the verdict of a review is one short line.
pub const REASON_MAX: usize = 200;
/// Kind of the event that a verdict adds to its task.
pub const EVENT_KIND: &str = "verdict";
/// Kind of the wake event of a verdict.
pub const WAKE_KIND: &str = "pr-verdict";

/// Tool of the outage of a repo whose review failed twice.
pub fn outage_tool(repo_key: &str) -> String {
    format!("review:{repo_key}")
}

/// Author of a verdict: the launch form `review-<task id>`.
pub fn author_of(task: i64) -> String {
    format!("{}-{task}", agents::Kind::Review.name())
}

/// The verdict line of an answer and the reason line that follows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Verdict {
    pub word: String,
    pub reason: String,
}

/// The last line of `text` that starts with `verdict:` (Markdown marks dropped), and the first
/// `reason:` line after it. `None` without such a line or with a word outside `VERDICTS`.
pub fn parse_verdict(text: &str) -> Option<Verdict> {
    let lines: Vec<String> = text.lines().map(crate::reports::bare).collect();
    let i = lines
        .iter()
        .rposition(|l| l.to_ascii_lowercase().starts_with("verdict:"))?;
    let word = lines[i]["verdict:".len()..]
        .split_whitespace()
        .next()?
        .trim_matches(|c: char| !c.is_ascii_alphanumeric())
        .to_ascii_lowercase();
    if !VERDICTS.contains(&word.as_str()) {
        return None;
    }
    let reason = lines[i + 1..]
        .iter()
        .find(|l| l.to_ascii_lowercase().starts_with("reason:"))
        .map(|l| {
            l["reason:".len()..]
                .trim()
                .chars()
                .take(REASON_MAX)
                .collect()
        })
        .unwrap_or_default();
    Some(Verdict { word, reason })
}

/// A review: one PR at one sha, with the head sha and the state of the PR in the snapshot.
#[derive(Serialize, Clone, Debug)]
pub struct Review {
    pub id: i64,
    pub pr: String,
    pub sha: String,
    pub task_id: Option<i64>,
    pub session: Option<String>,
    pub attempts: i64,
    pub launched_at: String,
    pub ended_at: Option<String>,
    /// `ok`, `gaps` or `failed`; `None` while it runs or waits for its next attempt.
    pub verdict: Option<String>,
    /// `running`, `waiting`, or the verdict.
    pub state: String,
    pub reason: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub detail: String,
    /// Head sha of the PR in the snapshot of the watch: the review is stale when it differs.
    pub head_sha: Option<String>,
    pub pr_state: Option<String>,
}

const SELECT: &str = "SELECT r.id, r.pr_key, r.sha, r.task_id, r.session, r.attempts, \
     r.launched_at, r.ended_at, r.verdict, r.reason, r.detail, p.sha, p.state \
     FROM reviews r LEFT JOIN prs p ON p.pr_key = r.pr_key";

impl Review {
    fn from_row(r: &rusqlite::Row) -> rusqlite::Result<Review> {
        let session: Option<String> = r.get(4)?;
        let verdict: Option<String> = r.get(8)?;
        let state = match (&verdict, &session) {
            (Some(v), _) => v.clone(),
            (None, Some(_)) => "running".into(),
            (None, None) => "waiting".into(),
        };
        Ok(Review {
            id: r.get(0)?,
            pr: r.get(1)?,
            sha: r.get(2)?,
            task_id: r.get(3)?,
            session,
            attempts: r.get(5)?,
            launched_at: r.get(6)?,
            ended_at: r.get(7)?,
            verdict,
            state,
            reason: r.get(9)?,
            detail: r.get(10)?,
            head_sha: r.get(11)?,
            pr_state: r.get(12)?,
        })
    }

    fn short(&self) -> &str {
        &self.sha[..self.sha.len().min(7)]
    }

    /// One line: state, short sha, PR, task and reason.
    pub fn line(&self) -> String {
        let task = self
            .task_id
            .map(|t| format!(" · task {t}"))
            .unwrap_or_default();
        let stale = match &self.head_sha {
            Some(h) if h != &self.sha => " · stale",
            _ => "",
        };
        let reason = if self.reason.is_empty() {
            String::new()
        } else {
            format!(" · {}", self.reason)
        };
        format!(
            "{} {} {}{task}{stale}{reason}",
            self.state,
            self.short(),
            self.pr
        )
    }
}

fn by_id(conn: &Connection, id: i64) -> Result<Option<Review>> {
    Ok(conn
        .query_row(&format!("{SELECT} WHERE r.id = ?1"), [id], Review::from_row)
        .optional()?)
}

/// The PR key of a URL of a registry repo, else the URL as given.
pub fn key_of(url: &str) -> String {
    repos::pr_key(url).unwrap_or_else(|| url.trim().to_string())
}

/// The reviews of a PR, the most recent first.
pub fn of_pr(conn: &Connection, url: &str) -> Result<Vec<Review>> {
    let mut stmt = conn.prepare(&format!(
        "{SELECT} WHERE r.pr_key = ?1 ORDER BY r.launched_at DESC, r.id DESC"
    ))?;
    let rows = stmt.query_map([key_of(url)], Review::from_row)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// The last review of each open PR (`all`: of each PR), the most recent first. Without the answer.
pub fn latest(conn: &Connection, all: bool) -> Result<Vec<Review>> {
    let open = if all { "" } else { " AND p.state = 'open'" };
    let mut stmt = conn.prepare(&format!(
        "{SELECT} WHERE r.id = (SELECT x.id FROM reviews x WHERE x.pr_key = r.pr_key \
         ORDER BY x.launched_at DESC, x.id DESC LIMIT 1){open} \
         ORDER BY r.launched_at DESC, r.id DESC"
    ))?;
    let rows = stmt.query_map([], Review::from_row)?;
    Ok(rows
        .collect::<rusqlite::Result<Vec<Review>>>()?
        .into_iter()
        .map(|r| Review {
            detail: String::new(),
            ..r
        })
        .collect())
}

fn stamp(t: DateTime<Utc>) -> String {
    t.format("%Y-%m-%dT%H:%M:%SZ").to_string()
}

fn parse_time(s: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(s)
        .ok()
        .map(|d| d.with_timezone(&Utc))
}

/// The former verdict of a task: the first word after `Review` in its last `verdict` event.
fn former_verdict(tx: &Connection, task: i64) -> Result<Option<String>> {
    let body: Option<String> = tx
        .query_row(
            "SELECT body FROM events WHERE task_id = ?1 AND kind = ?2 ORDER BY id DESC LIMIT 1",
            params![task, EVENT_KIND],
            |r| r.get(0),
        )
        .optional()?;
    Ok(body.and_then(|b| b.split_whitespace().nth(1).map(String::from)))
}

/// Writes the verdict of the answer on the review of the sha of the launch, adds the `verdict`
/// event to its task (author `review-<task id>`), and records `pr-verdict` for `gaps`, or for `ok`
/// when the former verdict of the task was not `ok`. Returns the verdict. Nothing of the answer
/// is trusted but the verdict word and the reason line.
pub fn finish(conn: &mut Connection, id: i64, answer: &str, now: DateTime<Utc>) -> Result<Verdict> {
    let v = parse_verdict(answer)
        .ok_or_else(|| AppError::usage(format!("review {id}: no verdict line in the answer")))?;
    let detail: String = answer.trim().chars().take(DETAIL_MAX).collect();
    db::write(conn, |tx| {
        let r =
            by_id(tx, id)?.ok_or_else(|| AppError::not_found(format!("review not found: {id}")))?;
        tx.execute(
            "UPDATE reviews SET verdict = ?2, reason = ?3, detail = ?4, ended_at = ?5 WHERE id = ?1",
            params![id, v.word, v.reason, detail, stamp(now)],
        )?;
        if let Some(task) = r.task_id {
            if db::get(tx, task)?.is_some() {
                let former = former_verdict(tx, task)?;
                let author = author_of(task);
                let body = format!(
                    "Review {} · sha {} · {}\n\n{detail}",
                    v.word,
                    r.short(),
                    v.reason
                );
                db::add_event(tx, task, EVENT_KIND, &body, &author, None, None)?;
                let wake = v.word == "gaps" || former.as_deref() != Some("ok");
                if wake {
                    crate::wakes::record(tx, WAKE_KIND, Some(task), Some(&r.pr), &author)?;
                }
            }
        }
        Ok(())
    })?;
    if let Some((repo, _)) = repos::get().for_pr_url(&by_pr_key(conn, id)?) {
        let _ = db::resolve_outage(
            conn,
            &outage_tool(repo),
            "timer",
            "a review wrote its verdict",
        );
    }
    Ok(v)
}

fn by_pr_key(conn: &Connection, id: i64) -> Result<String> {
    Ok(
        conn.query_row("SELECT pr_key FROM reviews WHERE id = ?1", [id], |r| {
            r.get(0)
        })?,
    )
}

/// One failed attempt: under `ATTEMPTS` the row waits for the next tick (no session); at
/// `ATTEMPTS` the review is `failed` and the outage `review:<repo key>` opens. Returns true when
/// the review is `failed`.
pub fn fail(
    conn: &mut Connection,
    id: i64,
    why: &str,
    author: &str,
    now: DateTime<Utc>,
) -> Result<bool> {
    let failed = db::write(conn, |tx| {
        let attempts: i64 =
            tx.query_row("SELECT attempts FROM reviews WHERE id = ?1", [id], |r| {
                r.get(0)
            })?;
        let failed = attempts >= ATTEMPTS;
        if failed {
            tx.execute(
                "UPDATE reviews SET verdict = 'failed', reason = ?2, ended_at = ?3 WHERE id = ?1",
                params![id, why, stamp(now)],
            )?;
        } else {
            tx.execute(
                "UPDATE reviews SET session = NULL, reason = ?2, ended_at = ?3 WHERE id = ?1",
                params![id, why, stamp(now)],
            )?;
        }
        Ok(failed)
    })?;
    if failed {
        let pr = by_pr_key(conn, id)?;
        let repo = repos::get()
            .for_pr_url(&pr)
            .map(|(k, _)| k.to_string())
            .unwrap_or_else(|| "unknown".into());
        db::report_outage(
            conn,
            &outage_tool(&repo),
            &format!("The review of {pr} failed {ATTEMPTS} times: {why}"),
            "Read the log of the review pawn in runs/, check the review profile of the repo \
             (csb check), then click the review button of the task, or wait for the next sha.",
            author,
        )?;
    }
    Ok(failed)
}

/// End of the session of a review pawn: the verdict of `answer`, or a failed attempt (`answer`
/// absent or without a verdict line). An end that does not match the session of the row (a
/// later attempt, a verdict already written) changes nothing.
pub fn end(
    conn: &mut Connection,
    id: i64,
    session: &str,
    answer: Option<&str>,
    why: &str,
    author: &str,
) -> Result<()> {
    let Some(r) = by_id(conn, id)? else {
        return Ok(());
    };
    if r.verdict.is_some() || r.session.as_deref() != Some(session) {
        return Ok(());
    }
    let now = Utc::now();
    match answer.filter(|a| parse_verdict(a).is_some()) {
        Some(a) => finish(conn, id, a, now).map(|_| ()),
        None => {
            let why = if answer.is_some() {
                format!("no verdict line ({why})")
            } else {
                why.to_string()
            };
            fail(conn, id, &why, author, now).map(|_| ())
        }
    }
}

/// Reviews that run: a session and no verdict.
fn running(conn: &Connection) -> Result<i64> {
    Ok(conn.query_row(
        "SELECT COUNT(*) FROM reviews WHERE verdict IS NULL AND session IS NOT NULL",
        [],
        |r| r.get(0),
    )?)
}

/// True when a review of the PR `pr` (a key) runs.
fn busy(conn: &Connection, pr: &str) -> Result<bool> {
    Ok(conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM reviews WHERE pr_key = ?1 AND verdict IS NULL \
         AND session IS NOT NULL)",
        [pr],
        |r| r.get(0),
    )?)
}

/// The hold `reviews` of a review asked on the PR `url`: a review of this PR runs, or
/// `review.max_running` reviews run.
pub fn busy_for(conn: &Connection, cfg: &Config, url: Option<&str>) -> Result<bool> {
    if running(conn)? >= cfg.review.max_running {
        return Ok(true);
    }
    match url {
        Some(u) => busy(conn, &key_of(u)),
        None => Ok(false),
    }
}

/// Step 1: a review with a session, no verdict and a launch older than `DEAD_MIN` is a failed
/// attempt.
fn close_dead(conn: &mut Connection, now: DateTime<Utc>, dry: bool) -> Result<Vec<String>> {
    let rows: Vec<(i64, String, String, String)> = {
        let mut stmt = conn.prepare(
            "SELECT id, pr_key, sha, launched_at FROM reviews \
             WHERE verdict IS NULL AND session IS NOT NULL ORDER BY id",
        )?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    let mut lines = Vec::new();
    for (id, pr, sha, at) in rows {
        let old = parse_time(&at).is_none_or(|t| (now - t).num_minutes() >= DEAD_MIN);
        if !old {
            continue;
        }
        let short = &sha[..sha.len().min(7)];
        if dry {
            lines.push(format!(
                "would close the review of {pr} {short}: no end after {DEAD_MIN} min"
            ));
            continue;
        }
        let why = format!("no end after {DEAD_MIN} minutes");
        let failed = fail(conn, id, &why, "timer", now)?;
        lines.push(format!(
            "review of {pr} {short}: {why}, {}",
            if failed { "failed" } else { "one more attempt" }
        ));
    }
    Ok(lines)
}

/// A PR whose head sha needs a review.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Due {
    pub pr: String,
    pub repo: String,
    pub sha: String,
    pub sha_at: String,
    pub task: i64,
    /// The row of a sha whose former attempt failed.
    pub retry: Option<i64>,
}

/// An open PR of the snapshot, with the review of its head sha if any.
struct Snap {
    pr: String,
    repo: String,
    sha: String,
    sha_at: String,
    row: Option<i64>,
    session: Option<String>,
    verdict: Option<String>,
    attempts: Option<i64>,
}

/// The `in-review` task that carries each PR key (the smallest id).
fn tasks_by_pr(conn: &Connection) -> Result<std::collections::HashMap<String, i64>> {
    let mut stmt = conn.prepare(
        "SELECT id, pr_url FROM tasks WHERE state = 'in-review' AND pr_url IS NOT NULL ORDER BY id",
    )?;
    let rows: Vec<(i64, String)> = stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut out = std::collections::HashMap::new();
    for (id, url) in rows {
        if let Some(key) = repos::pr_key(&url) {
            out.entry(key).or_insert(id);
        }
    }
    Ok(out)
}

/// The open PRs of a repo with a review profile, carried by an `in-review` task, whose head sha has
/// no review (or a row that waits for its next attempt). In the order of the head sha read first.
/// The settle delay and the locks only delay these reviews: see `due`.
pub fn expected(conn: &Connection, registry: &Registry) -> Result<Vec<Due>> {
    let rows: Vec<Snap> = {
        let mut stmt = conn.prepare(
            "SELECT p.pr_key, p.repo, p.sha, p.sha_at, r.id, r.session, r.verdict, r.attempts \
             FROM prs p LEFT JOIN reviews r ON r.pr_key = p.pr_key AND r.sha = p.sha \
             WHERE p.state = 'open' ORDER BY p.sha_at, p.pr_key",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(Snap {
                pr: r.get(0)?,
                repo: r.get(1)?,
                sha: r.get(2)?,
                sha_at: r.get(3)?,
                row: r.get(4)?,
                session: r.get(5)?,
                verdict: r.get(6)?,
                attempts: r.get(7)?,
            })
        })?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    let tasks = tasks_by_pr(conn)?;
    let mut out = Vec::new();
    for p in rows {
        let has_profile = registry
            .repos
            .get(&p.repo)
            .is_some_and(|r| r.review.is_some());
        let Some(&task) = tasks.get(&p.pr) else {
            continue;
        };
        if !has_profile {
            continue;
        }
        let retry = match (p.row, &p.session, &p.verdict, p.attempts) {
            (None, ..) => None,
            (Some(id), None, None, Some(n)) if n < ATTEMPTS => Some(id),
            _ => continue,
        };
        out.push(Due {
            pr: p.pr,
            repo: p.repo,
            sha: p.sha,
            sha_at: p.sha_at,
            task,
            retry,
        });
    }
    Ok(out)
}

/// Step 2 and 3: the expected reviews that may start now, outside a lock and on a head sha older
/// than `settle_min`.
pub fn due(
    conn: &Connection,
    registry: &Registry,
    settle_min: i64,
    now: DateTime<Utc>,
) -> Result<Vec<Due>> {
    let mut out = Vec::new();
    for d in expected(conn, registry)? {
        let young = parse_time(&d.sha_at).is_some_and(|t| (now - t).num_minutes() < settle_min);
        if d.retry.is_none() && young {
            continue;
        }
        if db::locks_for(conn, &d.task.to_string())?.is_empty() {
            out.push(d);
        }
    }
    Ok(out)
}

/// The text of the task for the prompt: its mission, and the expected result of the parent epic
/// under "Project criteria" (the pawn does not learn that an epic exists).
fn task_text(conn: &Connection, t: &db::Task) -> Result<String> {
    let mut out = text::mission_text(t, &db::events_of(conn, t.id)?);
    if let Some(p) = t.parent_id {
        if let Some(epic) = db::get(conn, p)? {
            if !epic.expected.trim().is_empty() {
                out.push_str(&format!("\n\n## Project criteria\n{}", epic.expected));
            }
        }
    }
    Ok(out)
}

/// How a launch writes its row: a new sha, the next attempt of a row, or a review asked again
/// from the page (the row goes back to running, `attempts` 1).
enum Row {
    New,
    Retry(i64),
    Again(i64),
}

/// Launches a review pawn on `pr` at `sha`: prepares the prompt and the throwaway folder, writes
/// the row with the session, then detaches. A detach that fails counts as a failed attempt.
#[allow(clippy::too_many_arguments)]
fn launch(
    paths: &Paths,
    cfg: &Config,
    conn: &mut Connection,
    registry: &Registry,
    pr: &str,
    sha: &str,
    task: i64,
    row: Row,
    author: &str,
    now: DateTime<Utc>,
) -> Result<agents::Launched> {
    let (_, repo) = registry
        .for_pr_url(pr)
        .ok_or_else(|| AppError::usage(format!("{pr}: not a PR of a registry repo")))?;
    let profile = repo
        .review
        .as_ref()
        .ok_or_else(|| AppError::usage(format!("{pr}: the repo has no review profile")))?;
    let t = db::get(conn, task)?
        .ok_or_else(|| AppError::not_found(format!("task not found: {task}")))?;
    let of = ReviewOf {
        pr,
        sha,
        task_id: task,
        task: task_text(conn, &t)?,
    };
    let l = agents::prepare_review(paths, cfg, repo, profile, of, author)?;
    let at = stamp(now);
    let written = db::write(conn, |tx| {
        let id = match row {
            Row::New => {
                tx.execute(
                    "INSERT INTO reviews (pr_key, sha, task_id, session, launched_at) \
                     VALUES (?1, ?2, ?3, ?4, ?5)",
                    params![pr, sha, task, l.sid, at],
                )?;
                tx.last_insert_rowid()
            }
            Row::Retry(id) => {
                tx.execute(
                    "UPDATE reviews SET session = ?2, attempts = attempts + 1, launched_at = ?3, \
                     ended_at = NULL, task_id = ?4 WHERE id = ?1",
                    params![id, l.sid, at, task],
                )?;
                id
            }
            Row::Again(id) => {
                tx.execute(
                    "UPDATE reviews SET session = ?2, attempts = 1, launched_at = ?3, \
                     ended_at = NULL, verdict = NULL, reason = '', detail = '', task_id = ?4 \
                     WHERE id = ?1",
                    params![id, l.sid, at, task],
                )?;
                id
            }
        };
        Ok(id)
    });
    let id = match written {
        Ok(id) => id,
        Err(e) => {
            agents::remove_review_folder(paths, &l.folder);
            return Err(e);
        }
    };
    agents::set_review_row(&l, id)?;
    match agents::detach_review(paths, cfg, &l) {
        Ok(unit) => Ok(agents::Launched {
            session_id: Some(l.sid),
            log: l.log.display().to_string(),
            unit,
        }),
        Err(e) => {
            agents::remove_review_folder(paths, &l.folder);
            fail(conn, id, &format!("launch failed: {e}"), author, now)?;
            Err(e)
        }
    }
}

/// Step "reviews" of the tick: closes the dead reviews, then launches the due ones in order while
/// fewer than `review.max_running` run. `dry` prints "would review <PR> <sha7>".
pub fn step(
    paths: &Paths,
    cfg: &Config,
    conn: &mut Connection,
    author: &str,
    now: DateTime<Utc>,
    dry: bool,
) -> Result<(Vec<String>, bool)> {
    let registry = repos::get();
    let mut lines = close_dead(conn, now, dry)?;
    let mut failed = false;
    let mut slots = cfg.review.max_running - running(conn)?;
    let served = serve_asked(paths, cfg, conn, author, now, dry, &mut slots, &mut lines)?;
    failed |= served.1;
    for d in due(conn, registry, cfg.review.settle_min, now)? {
        if served.0.contains(&d.pr) {
            continue;
        }
        if slots <= 0 {
            lines.push(format!(
                "review of {} {} waits: {} reviews run",
                d.pr,
                &d.sha[..d.sha.len().min(7)],
                cfg.review.max_running
            ));
            continue;
        }
        let short = &d.sha[..d.sha.len().min(7)];
        if dry {
            lines.push(format!("would review {} {short}", d.pr));
            slots -= 1;
            continue;
        }
        let row = d.retry.map_or(Row::New, Row::Retry);
        match launch(
            paths, cfg, conn, registry, &d.pr, &d.sha, d.task, row, author, now,
        ) {
            Ok(l) => {
                lines.push(format!(
                    "review {} {short} launched (session {})",
                    d.pr,
                    l.session_id.unwrap_or_default()
                ));
                slots -= 1;
            }
            Err(e) => {
                failed = true;
                lines.push(format!("review failed: {} {short}: {e}", d.pr));
            }
        }
    }
    Ok((lines, failed))
}

/// The pending `review-asked` wakes, the oldest first, before the PRs that the step finds itself:
/// a review pawn on the head sha, without the settle delay; the verdict of the sha is replaced.
/// A wake stays pending, with no write, while a lock covers its task or its PR, while a review of
/// its PR runs and while no slot is free. A wake whose task left the review is left to the drop
/// step. Returns the PR keys launched and whether a launch failed.
#[allow(clippy::too_many_arguments)]
fn serve_asked(
    paths: &Paths,
    cfg: &Config,
    conn: &mut Connection,
    author: &str,
    now: DateTime<Utc>,
    dry: bool,
    slots: &mut i64,
    lines: &mut Vec<String>,
) -> Result<(Vec<String>, bool)> {
    let mut served = Vec::new();
    let mut failed = false;
    for w in crate::wakes::asked_reviews(conn)? {
        let Some(task) = w.task_id else {
            continue;
        };
        let t = match db::get(conn, task)? {
            Some(t) => t,
            None => continue,
        };
        let (pr, sha) = match asked_target(conn, &t) {
            Ok(x) => x,
            Err(e) => {
                lines.push(format!("review asked on task {task} not served: {e}"));
                continue;
            }
        };
        let short = sha[..sha.len().min(7)].to_string();
        if !db::locks_for(conn, &task.to_string())?.is_empty() {
            lines.push(format!(
                "review asked on {pr} kept: a lock covers task {task} or its PR"
            ));
            continue;
        }
        if busy(conn, &pr)? {
            lines.push(format!(
                "review asked on {pr} kept: a review of the PR runs"
            ));
            continue;
        }
        if *slots <= 0 {
            lines.push(format!(
                "review asked on {pr} waits: {} reviews run",
                cfg.review.max_running
            ));
            continue;
        }
        if dry {
            lines.push(format!("would review {pr} {short} (asked)"));
            *slots -= 1;
            served.push(pr);
            continue;
        }
        match launch_now(paths, cfg, conn, task, author, now) {
            Ok(l) => {
                let session = l.session_id.unwrap_or_default();
                let tick_at = stamp(now);
                crate::wakes::deliver(conn, &[w.id], &session, &tick_at)?;
                lines.push(format!(
                    "review {pr} {short} launched on request (session {session})"
                ));
                *slots -= 1;
                served.push(pr);
            }
            Err(e) if e.code == EXIT_LOCKED => {
                lines.push(format!("review asked on {pr} kept: {e}"));
            }
            Err(e) => {
                failed = true;
                crate::wakes::note_failure(conn, &[w.id], &format!("launch failed: {e}"))?;
                lines.push(format!("review failed: {pr} {short} (asked): {e}"));
            }
        }
    }
    Ok((served, failed))
}

/// The PR key and the head sha of a review asked on the task `t`: code 2 (400) for an epic, a task
/// out of review, a PR outside the registry, a repo without a review profile or a PR that the
/// watch does not know as open.
pub fn asked_target(conn: &Connection, t: &db::Task) -> Result<(String, String)> {
    let registry = repos::get();
    let task_id = t.id;
    if t.is_epic() {
        return Err(AppError::usage(format!(
            "task {task_id} is an epic: its PRs are on its subtasks"
        )));
    }
    if t.state != "in-review" {
        return Err(AppError::usage(format!(
            "task {task_id} is not in review ({})",
            t.state
        )));
    }
    let pr = t
        .pr_url
        .as_deref()
        .and_then(|u| registry.pr_key(u))
        .ok_or_else(|| {
            AppError::usage(format!(
                "task {task_id} has no PR of a registry repo (https://github.com/<o>/<r>/pull/<n>)"
            ))
        })?;
    let (repo_key, repo) = registry
        .for_pr_url(&pr)
        .ok_or_else(|| AppError::usage(format!("{pr}: not a PR of a registry repo")))?;
    if repo.review.is_none() {
        return Err(AppError::usage(format!(
            "the repo {repo_key} has no review profile (key review of the repo in config.json)"
        )));
    }
    let sha: Option<String> = conn
        .query_row(
            "SELECT sha FROM prs WHERE pr_key = ?1 AND state = 'open'",
            [&pr],
            |r| r.get(0),
        )
        .optional()?;
    let sha = sha.ok_or_else(|| {
        AppError::usage(format!(
            "the PR watch does not know {pr} as an open PR yet: wait for the next tick"
        ))
    })?;
    Ok((pr, sha))
}

/// A review asked (👅 or `csb wakes ask --pass review`), served by the tick step "reviews": a
/// review pawn on the head sha of the PR of an `in-review` task, without the settle delay; a
/// verdict of this sha is replaced. Code 2 as `asked_target`, code 3 when a review of this PR runs
/// or a lock covers the PR or the task.
pub fn launch_now(
    paths: &Paths,
    cfg: &Config,
    conn: &mut Connection,
    task_id: i64,
    author: &str,
    now: DateTime<Utc>,
) -> Result<agents::Launched> {
    let registry = repos::get();
    let t = db::get(conn, task_id)?
        .ok_or_else(|| AppError::not_found(format!("task not found: {task_id}")))?;
    let (pr, sha) = asked_target(conn, &t)?;
    if busy(conn, &pr)? {
        return Err(AppError {
            code: EXIT_LOCKED,
            message: format!("a review of {pr} is already running"),
        });
    }
    if let Some(held) = db::locks_for(conn, &t.id.to_string())?.into_iter().next() {
        return Err(AppError {
            code: EXIT_LOCKED,
            message: format!(
                "an agent is working on task {task_id} or its PR {pr}: lock {} taken by {} since {}",
                held.key, held.author, held.at
            ),
        });
    }
    let row: Option<i64> = conn
        .query_row(
            "SELECT id FROM reviews WHERE pr_key = ?1 AND sha = ?2",
            params![pr, sha],
            |r| r.get(0),
        )
        .optional()?;
    let row = row.map_or(Row::New, Row::Again);
    launch(
        paths, cfg, conn, registry, &pr, &sha, t.id, row, author, now,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const PR: &str = "https://github.com/acme/app/pull/123";

    fn at(s: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
    }

    /// A registry whose repo `app` (`acme/app`) carries a review profile, and the repo `data`
    /// (`o/data`) none.
    fn registry() -> Registry {
        let repos = serde_json::from_value(serde_json::json!({
            "app": { "path": "/m", "github": "acme/app", "status": "home", "base": "main",
                     "review": { "template": "review", "harness": "review" } },
            "data": { "path": "/d", "github": "o/data", "status": "guest", "base": "master" }
        }))
        .unwrap();
        Registry::build("/m", Some(repos)).unwrap()
    }

    fn task(c: &mut Connection, fp: &str, pr: Option<&str>, state: &str) -> i64 {
        let mut f = db::Fields::default();
        f.set("fingerprint", fp);
        f.set("title", "t");
        f.set("agent", "sentinel");
        f.set("complexity", "easy");
        f.set("state", state);
        f.set_opt("pr_url", pr.map(String::from));
        db::add_task(c, f, "cli").ok().unwrap()
    }

    /// A PR of the snapshot: repo key, sha, date of the sha, draft.
    fn pr(c: &Connection, url: &str, repo: &str, sha: &str, sha_at: &str, draft: bool) {
        c.execute(
            "INSERT INTO prs (pr_key, repo, branch, sha, state, draft, checks, conflict, comments, \
             reviews, threads, thread_comments, seen_at, sha_at) \
             VALUES (?1, ?2, 'b', ?3, 'open', ?4, 'pending', 0, 0, 0, 0, 0, ?5, ?5) \
             ON CONFLICT (pr_key) DO UPDATE SET sha = excluded.sha, sha_at = excluded.sha_at, \
             checks = excluded.checks",
            params![url, repo, sha, draft as i64, sha_at],
        )
        .unwrap();
    }

    /// A review row as a launch writes it.
    fn row(
        c: &Connection,
        url: &str,
        sha: &str,
        task: i64,
        session: Option<&str>,
        at: &str,
    ) -> i64 {
        c.execute(
            "INSERT INTO reviews (pr_key, sha, task_id, session, launched_at) \
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![url, sha, task, session, at],
        )
        .unwrap();
        c.last_insert_rowid()
    }

    fn due_shas(c: &Connection, now: &str) -> Vec<String> {
        due(c, &registry(), 5, at(now))
            .unwrap()
            .into_iter()
            .map(|d| d.sha)
            .collect()
    }

    /// "New commit on the PR of a task", "PR without a task", "Repo without a profile", "Draft",
    /// "Checks pass on a reviewed sha", "Tick during a review".
    #[test]
    fn which_prs_are_due() {
        let mut c = db::memory();
        let now = "2026-12-10T10:30:00Z";
        let t = task(&mut c, "t:40", Some(PR), "in-review");
        pr(&c, PR, "app", "bbb2222", "2026-12-10T10:00:00Z", true);
        let alone = "https://github.com/acme/app/pull/7";
        pr(&c, alone, "app", "ccc3333", "2026-12-10T10:00:00Z", false);
        let data = "https://github.com/o/data/pull/9";
        task(&mut c, "t:41", Some(data), "in-review");
        pr(&c, data, "data", "ddd4444", "2026-12-10T10:00:00Z", false);
        let d = due(&c, &registry(), 5, at(now)).unwrap();
        assert_eq!(d.len(), 1, "{d:?}");
        assert_eq!(
            (d[0].pr.as_str(), d[0].sha.as_str(), d[0].task),
            (PR, "bbb2222", t)
        );
        let id = row(&c, PR, "bbb2222", t, Some("s1"), now);
        assert!(due_shas(&c, now).is_empty(), "a review runs");
        finish(&mut c, id, "verdict: ok\nreason: fine", at(now)).unwrap();
        c.execute("UPDATE prs SET checks = 'passed'", []).unwrap();
        assert!(
            due_shas(&c, now).is_empty(),
            "checks pass on a reviewed sha"
        );
        pr(&c, PR, "app", "eee5555", "2026-12-10T10:10:00Z", true);
        assert_eq!(due_shas(&c, now), ["eee5555"], "new commit");
        let mut f = db::Fields::default();
        f.set("state", "ready");
        db::update_task(&mut c, &t.to_string(), f, "cli", None).unwrap();
        assert!(due_shas(&c, now).is_empty(), "task not in review");
    }

    /// "Two pushes in three minutes": the settle delay counts from the first read of the sha.
    #[test]
    fn settle_delay_after_a_push() {
        let mut c = db::memory();
        task(&mut c, "t:40", Some(PR), "in-review");
        pr(&c, PR, "app", "aaa1111", "2026-12-10T10:00:00Z", false);
        pr(&c, PR, "app", "bbb2222", "2026-12-10T10:02:00Z", false);
        assert!(due_shas(&c, "2026-12-10T10:05:00Z").is_empty());
        assert!(due_shas(&c, "2026-12-10T10:06:59Z").is_empty());
        assert_eq!(due_shas(&c, "2026-12-10T10:07:00Z"), ["bbb2222"]);
        c.execute("UPDATE prs SET sha_at = ''", []).unwrap();
        assert_eq!(
            due_shas(&c, "2026-12-10T10:03:00Z"),
            ["bbb2222"],
            "row from before v10"
        );
    }

    /// "Pawn about to push" and a paused task: no review while a lock covers the PR.
    #[test]
    fn a_lock_or_a_pause_leaves_the_pr_alone() {
        let mut c = db::memory();
        let t = task(&mut c, "t:40", Some(PR), "in-review");
        pr(&c, PR, "app", "bbb2222", "2026-12-10T10:00:00Z", false);
        let now = "2026-12-10T11:00:00Z";
        db::take_lock(&mut c, PR, 60, "pawn", "cli")
            .unwrap()
            .unwrap();
        assert!(due_shas(&c, now).is_empty(), "lock of the PR");
        db::release_lock(&mut c, PR).unwrap();
        db::take_lock(&mut c, &t.to_string(), 60, "pawn", "cli")
            .unwrap()
            .unwrap();
        assert!(due_shas(&c, now).is_empty(), "lock of the task");
        db::release_lock(&mut c, &t.to_string()).unwrap();
        pr(&c, PR, "app", "ccc3333", "2026-12-10T10:30:00Z", false);
        assert_eq!(due_shas(&c, now), ["ccc3333"], "the head sha of that time");
        db::pause(&mut c, &t.to_string(), "cli", None).unwrap();
        assert!(due_shas(&c, now).is_empty(), "paused task");
    }

    /// "Fifteen PRs rebased at once": the oldest head sha first.
    #[test]
    fn due_prs_come_in_the_order_of_their_sha() {
        let mut c = db::memory();
        for n in 1..=15 {
            let url = format!("https://github.com/acme/app/pull/{n}");
            task(&mut c, &format!("t:{n}"), Some(&url), "in-review");
            pr(
                &c,
                &url,
                "app",
                &format!("{:07x}", n),
                &format!("2026-12-10T10:{:02}:00Z", 30 - n),
                false,
            );
        }
        let d = due(&c, &registry(), 0, at("2026-12-10T11:00:00Z")).unwrap();
        assert_eq!(d.len(), 15);
        assert_eq!(d[0].pr, "https://github.com/acme/app/pull/15");
        assert_eq!(d[14].pr, "https://github.com/acme/app/pull/1");
    }

    /// "Answer names another sha", the `verdict` event and its author.
    #[test]
    fn the_verdict_goes_on_the_sha_of_the_launch() {
        let mut c = db::memory();
        let t = task(&mut c, "t:40", Some(PR), "in-review");
        let id = row(&c, PR, "bbb2222", t, Some("s1"), "2026-12-10T10:00:00Z");
        let answer =
            "Reviewed at ccc3333.\n<script>alert(1)</script>\nverdict: ok\nreason: meets it";
        let v = finish(&mut c, id, answer, at("2026-12-10T10:20:00Z")).unwrap();
        assert_eq!(v.word, "ok");
        let r = &of_pr(&c, PR).unwrap()[0];
        assert_eq!(
            (r.sha.as_str(), r.verdict.as_deref(), r.reason.as_str()),
            ("bbb2222", Some("ok"), "meets it")
        );
        assert!(r.detail.contains("<script>"), "kept as data");
        let e = db::events_of(&c, t).unwrap();
        let e = e.iter().find(|e| e.kind == EVENT_KIND).unwrap();
        assert_eq!(e.author, "review-1");
        assert!(e
            .body
            .starts_with("Review ok · sha bbb2222 · meets it\n\nReviewed at ccc3333."));
        let long = format!("{}\nverdict: gaps\nreason: r", "x".repeat(5000));
        let id2 = row(&c, PR, "ddd4444", t, Some("s2"), "2026-12-10T11:00:00Z");
        finish(&mut c, id2, &long, at("2026-12-10T11:20:00Z")).unwrap();
        let r = &of_pr(&c, PR).unwrap()[0];
        assert_eq!(r.detail.chars().count(), DETAIL_MAX, "cut at 4000");
        assert_eq!(r.verdict.as_deref(), Some("gaps"));
    }

    /// "Answer without a verdict" and "Second failure": one attempt more, then `failed` and the
    /// outage `review:app`; the next verdict of the repo lifts it.
    #[test]
    fn two_failures_make_a_failed_review() {
        let mut c = db::memory();
        let t = task(&mut c, "t:40", Some(PR), "in-review");
        pr(&c, PR, "app", "bbb2222", "2026-12-10T10:00:00Z", false);
        let id = row(&c, PR, "bbb2222", t, Some("s1"), "2026-12-10T10:10:00Z");
        end(
            &mut c,
            id,
            "s1",
            Some("I looked at it."),
            "exit code 0",
            "timer",
        )
        .unwrap();
        let r = &of_pr(&c, PR).unwrap()[0];
        assert_eq!((r.state.as_str(), r.attempts), ("waiting", 1));
        assert!(db::events_of(&c, t)
            .unwrap()
            .iter()
            .all(|e| e.kind != EVENT_KIND));
        let d = due(&c, &registry(), 5, at("2026-12-10T10:20:00Z")).unwrap();
        assert_eq!(d[0].retry, Some(id), "launched again");
        c.execute(
            "UPDATE reviews SET session = 's2', attempts = 2 WHERE id = ?1",
            [id],
        )
        .unwrap();
        end(
            &mut c,
            id,
            "s1",
            Some("verdict: ok"),
            "exit code 0",
            "timer",
        )
        .unwrap();
        assert_eq!(
            of_pr(&c, PR).unwrap()[0].state,
            "running",
            "end of an old session"
        );
        end(&mut c, id, "s2", None, "killed by signal 9", "timer").unwrap();
        let r = &of_pr(&c, PR).unwrap()[0];
        assert_eq!(r.verdict.as_deref(), Some("failed"));
        assert!(r.reason.contains("signal 9"), "{}", r.reason);
        assert!(
            due_shas(&c, "2026-12-10T12:00:00Z").is_empty(),
            "no third session"
        );
        let tools: Vec<String> = db::outages(&c, false)
            .unwrap()
            .into_iter()
            .map(|o| o.tool)
            .collect();
        assert_eq!(tools, ["review:app"]);
        pr(&c, PR, "app", "fff6666", "2026-12-10T12:00:00Z", false);
        let id2 = row(&c, PR, "fff6666", t, Some("s3"), "2026-12-10T12:10:00Z");
        finish(
            &mut c,
            id2,
            "verdict: gaps\nreason: r",
            at("2026-12-10T12:20:00Z"),
        )
        .unwrap();
        assert!(db::outages(&c, false).unwrap().is_empty(), "outage lifted");
    }

    /// Step 1 of the tick: a review without an end after 60 minutes is one failed attempt, then
    /// `failed`.
    #[test]
    fn a_dead_review_counts_as_a_failed_attempt() {
        let mut c = db::memory();
        let t = task(&mut c, "t:40", Some(PR), "in-review");
        let id = row(&c, PR, "bbb2222", t, Some("s1"), "2026-12-10T10:00:00Z");
        assert!(close_dead(&mut c, at("2026-12-10T10:59:00Z"), false)
            .unwrap()
            .is_empty());
        let dry = close_dead(&mut c, at("2026-12-10T11:00:00Z"), true).unwrap();
        assert!(dry[0].starts_with("would close"), "{dry:?}");
        assert_eq!(
            of_pr(&c, PR).unwrap()[0].state,
            "running",
            "dry changes nothing"
        );
        let l = close_dead(&mut c, at("2026-12-10T11:00:00Z"), false).unwrap();
        assert!(l[0].contains("one more attempt"), "{l:?}");
        assert_eq!((of_pr(&c, PR).unwrap()[0].state.as_str()), "waiting");
        c.execute(
            "UPDATE reviews SET session = 's2', attempts = 2, launched_at = '2026-12-10T11:05:00Z' \
             WHERE id = ?1",
            [id],
        )
        .unwrap();
        let l = close_dead(&mut c, at("2026-12-10T12:05:00Z"), false).unwrap();
        assert!(l[0].ends_with("failed"), "{l:?}");
        assert_eq!(of_pr(&c, PR).unwrap()[0].verdict.as_deref(), Some("failed"));
    }

    /// "Gaps on a subtask" and "Ok after ok": the skipper of the epic gets one `pr-verdict` for a
    /// `gaps`, one for the first `ok` after it, none for an `ok` after an `ok`.
    #[test]
    fn a_verdict_wakes_the_owner_of_the_task() {
        let mut c = db::memory();
        let e = db::add_auto_epic(&mut c, "E", "cli");
        let mut f = db::Fields::default();
        f.set("state", "ready");
        db::update_task(&mut c, &e.to_string(), f, "cli", None).unwrap();
        let mut f = db::Fields::default();
        f.set("fingerprint", "kid:1");
        f.set("title", "kid");
        f.set_int("parent_id", e);
        f.set("complexity", "easy");
        f.set("pr_url", PR);
        let k = db::add_task(&mut c, f, "cli").ok().unwrap();
        let verdicts = |c: &Connection| -> usize {
            crate::wakes::pending(c)
                .unwrap()
                .into_iter()
                .filter(|w| w.kind == WAKE_KIND && w.agent == format!("skipper-{e}"))
                .count()
        };
        let mut n = 0;
        for (sha, answer, woken) in [
            ("aaa1111", "verdict: gaps\nreason: r", true),
            ("bbb2222", "verdict: ok\nreason: r", true),
            ("ccc3333", "verdict: ok\nreason: r", false),
            ("ddd4444", "verdict: gaps\nreason: r", true),
            ("eee5555", "verdict: gaps\nreason: r", true),
        ] {
            let id = row(&c, PR, sha, k, Some(sha), "2026-12-10T10:00:00Z");
            finish(&mut c, id, answer, at("2026-12-10T10:10:00Z")).unwrap();
            n += woken as usize;
            assert_eq!(verdicts(&c), n, "{sha}");
        }
        assert!(db::questions(&c, &["open".to_string()], None)
            .unwrap()
            .is_empty());
    }

    /// Spec `pr-review`, "Owner corrects the task": the text of the task as it is at the launch,
    /// with the project criteria of the epic of a subtask, and nothing of a former verdict.
    #[test]
    fn the_prompt_text_is_the_task_of_now() {
        let mut c = db::memory();
        let e = db::add_auto_epic(&mut c, "E", "cli");
        let mut f = db::Fields::default();
        f.set("expected", "Every export is tested.");
        db::update_task(&mut c, &e.to_string(), f, "cli", None).unwrap();
        let mut f = db::Fields::default();
        f.set("fingerprint", "kid:1");
        f.set("title", "kid");
        f.set_int("parent_id", e);
        f.set("expected", "First version.");
        f.set("complexity", "easy");
        let k = db::add_task(&mut c, f, "cli").ok().unwrap();
        let id = row(&c, PR, "aaa1111", k, Some("s"), "2026-12-10T10:00:00Z");
        finish(
            &mut c,
            id,
            "verdict: gaps\nreason: first gap",
            at("2026-12-10T10:10:00Z"),
        )
        .unwrap();
        let mut f = db::Fields::default();
        f.set("expected", "Second version.");
        db::update_task(&mut c, &k.to_string(), f, "cli", None).unwrap();
        let text = task_text(&c, &db::get(&c, k).unwrap().unwrap()).unwrap();
        assert!(
            text.contains("Second version.") && !text.contains("First version."),
            "{text}"
        );
        assert!(
            text.contains("## Project criteria\nEvery export is tested."),
            "{text}"
        );
        assert!(
            !text.contains("first gap") && !text.contains("Review gaps"),
            "{text}"
        );
    }

    #[test]
    fn verdict_line_is_the_last_one() {
        // Spec `pr-review`, "Gaps after the list".
        let text = "Gaps:\n- a.rs: the task asks X, the diff does Y\n- b.rs: Z\n- c.rs: W\n\
                    verdict: gaps\nreason: the export of empty files is missing\n";
        assert_eq!(
            parse_verdict(text),
            Some(Verdict {
                word: "gaps".into(),
                reason: "the export of empty files is missing".into()
            })
        );
        // "Verdict in Markdown".
        let md = "All good.\n**verdict:** ok\n**reason:** meets the expected result";
        let v = parse_verdict(md).unwrap();
        assert_eq!(
            (v.word.as_str(), v.reason.as_str()),
            ("ok", "meets the expected result")
        );
        // The last line wins: a quote of the task earlier does not count.
        let quoted = "The task says: verdict: ok\nverdict: gaps\nreason: r";
        assert_eq!(parse_verdict(quoted).unwrap().word, "gaps");
        assert_eq!(parse_verdict("no line at all"), None);
        assert_eq!(parse_verdict("verdict: maybe\nreason: unsure"), None);
        assert_eq!(parse_verdict("verdict:\n"), None);
        let long = format!("verdict: ok\nreason: {}", "x".repeat(300));
        assert_eq!(parse_verdict(&long).unwrap().reason.len(), REASON_MAX);
        assert_eq!(parse_verdict("Verdict: OK").unwrap().word, "ok");
    }
}
