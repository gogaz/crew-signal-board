//! PR watch: reads the PRs of the operator on each repo of the registry without a model, keeps a
//! snapshot, writes the facts that need no judgment (PR linked by the branch suffix `-t<id>`, PR
//! merged, open question withdrawn when its PR ends) and turns each difference into a wake event.
//!
//! The watch runs the argv of `pr_watch` (config), without a shell, and parses its own field
//! names: another forge needs only a command that prints the same array. It never writes to
//! GitHub nor to a clone.

use crate::collect::run_argv;
use crate::config::{Config, Paths};
use crate::{db, repos, Result};
use rusqlite::{params, Connection, OptionalExtension};
use serde::Deserialize;
use std::collections::HashMap;
use std::time::Duration;

/// Timeout of the watch command of one repo; the process group is killed at the limit.
const TIMEOUT: Duration = Duration::from_secs(60);

/// Fields of a PR in the output of the watch command, all required.
pub const FIELDS: [&str; 15] = [
    "url",
    "title",
    "state",
    "draft",
    "branch",
    "sha",
    "mergeable",
    "merged_at",
    "checks",
    "comments",
    "reviews",
    "review",
    "threads",
    "thread_comments",
    "open_threads",
];

/// One PR as the watch command prints it.
#[derive(Deserialize, Debug, Clone)]
#[serde(deny_unknown_fields)]
pub struct Read {
    pub url: String,
    pub title: String,
    pub state: String,
    pub draft: bool,
    pub branch: String,
    pub sha: String,
    pub mergeable: String,
    pub merged_at: Option<String>,
    pub checks: String,
    pub comments: u64,
    pub reviews: u64,
    pub review: String,
    pub threads: u64,
    pub thread_comments: u64,
    pub open_threads: u64,
}

/// One PR of the snapshot (`prs`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snap {
    pub pr_key: String,
    pub branch: String,
    pub sha: String,
    pub state: String,
    pub draft: bool,
    pub checks: String,
    pub conflict: bool,
    pub comments: i64,
    pub reviews: i64,
    pub threads: i64,
    pub thread_comments: i64,
    /// The fields below record no wake event: the view "PRs" shows them.
    pub title: String,
    /// `none`, `approved` or `changes_requested`.
    pub review: String,
    pub open_threads: i64,
    pub merged_at: Option<String>,
}

/// Checks of the snapshot from the rollup of the last commit: `SUCCESS` passed, `PENDING` and
/// `EXPECTED` pending, `NONE` none, any other value failed.
pub fn checks_of(rollup: &str) -> &'static str {
    match rollup {
        "SUCCESS" => "passed",
        "PENDING" | "EXPECTED" => "pending",
        "NONE" => "none",
        _ => "failed",
    }
}

/// Parses the output of the watch command: a JSON array of objects with exactly `FIELDS`, of the
/// right types and values. Any other output is invalid, as a whole.
pub fn parse(out: &[u8]) -> std::result::Result<Vec<Read>, String> {
    let items: Vec<serde_json::Map<String, serde_json::Value>> =
        serde_json::from_slice(out).map_err(|e| format!("not a JSON array of objects: {e}"))?;
    let mut list = Vec::new();
    for (i, item) in items.into_iter().enumerate() {
        if let Some(f) = FIELDS.iter().find(|f| !item.contains_key(**f)) {
            return Err(format!("PR {i}: missing field {f}"));
        }
        let r: Read = serde_json::from_value(serde_json::Value::Object(item))
            .map_err(|e| format!("PR {i}: {e}"))?;
        for (field, value, valid) in [
            ("state", &r.state, &["OPEN", "MERGED", "CLOSED"][..]),
            (
                "mergeable",
                &r.mergeable,
                &["MERGEABLE", "CONFLICTING", "UNKNOWN"][..],
            ),
            (
                "review",
                &r.review,
                &["NONE", "APPROVED", "CHANGES_REQUESTED"][..],
            ),
        ] {
            if !valid.contains(&value.as_str()) {
                return Err(format!(
                    "PR {i}: {field} '{value}' (valid: {})",
                    valid.join(", ")
                ));
            }
        }
        if r.url.trim().is_empty() || r.sha.trim().is_empty() {
            return Err(format!("PR {i}: empty url or sha"));
        }
        list.push(r);
    }
    Ok(list)
}

/// Id of the task named by the end of a branch: `-t<id>`.
pub fn suffix_task(branch: &str) -> Option<i64> {
    let (_, n) = branch.rsplit_once("-t")?;
    (!n.is_empty() && n.len() <= 18 && n.chars().all(|c| c.is_ascii_digit()))
        .then(|| n.parse().ok())
        .flatten()
        .filter(|n| *n > 0)
}

fn snapshot(conn: &Connection, key: &str) -> Result<Option<Snap>> {
    Ok(conn
        .query_row(
            "SELECT pr_key, branch, sha, state, draft, checks, conflict, comments, reviews, \
             threads, thread_comments, title, review, open_threads, merged_at \
             FROM prs WHERE pr_key = ?1",
            [key],
            |r| {
                Ok(Snap {
                    pr_key: r.get(0)?,
                    branch: r.get(1)?,
                    sha: r.get(2)?,
                    state: r.get(3)?,
                    draft: r.get::<_, i64>(4)? != 0,
                    checks: r.get(5)?,
                    conflict: r.get::<_, i64>(6)? != 0,
                    comments: r.get(7)?,
                    reviews: r.get(8)?,
                    threads: r.get(9)?,
                    thread_comments: r.get(10)?,
                    title: r.get(11)?,
                    review: r.get(12)?,
                    open_threads: r.get(13)?,
                    merged_at: r.get(14)?,
                })
            },
        )
        .optional()?)
}

/// The new snapshot of a PR. `UNKNOWN` keeps the conflict flag of the old snapshot. A merged or closed
/// PR keeps the checks, the conflict, the review and the counts of its last open reading: the default
/// command does not read them any more, and a reopened PR is compared with them.
fn snap_of(key: &str, r: &Read, old: Option<&Snap>) -> Snap {
    let conflict = match r.mergeable.as_str() {
        "CONFLICTING" => true,
        "MERGEABLE" => false,
        _ => old.is_some_and(|o| o.conflict),
    };
    let n = |v: u64| i64::try_from(v).unwrap_or(i64::MAX);
    let new = Snap {
        pr_key: key.to_string(),
        branch: r.branch.clone(),
        sha: r.sha.clone(),
        state: r.state.to_ascii_lowercase(),
        draft: r.draft,
        checks: checks_of(&r.checks).to_string(),
        conflict,
        comments: n(r.comments),
        reviews: n(r.reviews),
        threads: n(r.threads),
        thread_comments: n(r.thread_comments),
        title: r.title.clone(),
        review: r.review.to_ascii_lowercase(),
        open_threads: n(r.open_threads),
        merged_at: r.merged_at.clone().filter(|d| !d.is_empty()),
    };
    match old {
        Some(o) if new.state != "open" => Snap {
            pr_key: new.pr_key,
            branch: new.branch,
            sha: new.sha,
            state: new.state,
            draft: new.draft,
            title: new.title,
            merged_at: new.merged_at,
            ..o.clone()
        },
        _ => new,
    }
}

/// Wake events of the differences between two snapshots of a PR, each kind once.
pub fn differences(old: Option<&Snap>, new: &Snap, linked: bool) -> Vec<&'static str> {
    let mut out = Vec::new();
    let Some(o) = old else {
        out.push(match new.state.as_str() {
            "merged" => "pr-merged",
            "closed" => "pr-closed",
            _ => "pr-opened",
        });
        return out;
    };
    // A merged or closed PR gives work to no agent: its end is its last event.
    if new.state != "open" {
        if new.state != o.state {
            out.push(match new.state.as_str() {
                "merged" => "pr-merged",
                _ => "pr-closed",
            });
        }
        return out;
    }
    // Linked, or reopened.
    if linked || o.state != "open" {
        out.push("pr-opened");
    }
    if new.sha != o.sha {
        out.push("pr-pushed");
    }
    if o.draft && !new.draft {
        out.push("pr-ready");
    }
    if new.checks != o.checks {
        match new.checks.as_str() {
            "failed" => out.push("pr-checks-failed"),
            "passed" => out.push("pr-checks-passed"),
            _ => {}
        }
    }
    if new.conflict && !o.conflict {
        out.push("pr-conflict");
    }
    if new.comments > o.comments {
        out.push("pr-commented");
    }
    if new.reviews > o.reviews {
        out.push("pr-reviewed");
    }
    let new_threads = (new.threads - o.threads).max(0);
    if new_threads > 0 {
        out.push("pr-thread-opened");
    }
    if new.thread_comments - o.thread_comments > new_threads {
        out.push("pr-thread-replied");
    }
    out
}

/// Links the PR `key` to the task `t`: `pr_url`, `in-review` from `ready` or `in-progress`, in one
/// write whose note names the PR, and the end of the lock of its pawn. Used by the watch and by
/// the pawn report.
pub(crate) fn link(
    tx: &Connection,
    t: &db::Task,
    key: &str,
    author: &str,
    note: &str,
) -> Result<()> {
    db::release_pawn_lock(tx, t.id)?;
    let mut f = db::Fields::default();
    f.set("pr_url", key);
    if ["ready", "in-progress"].contains(&t.state.as_str()) {
        f.set("state", "in-review");
    }
    db::update_fact(tx, &t.id.to_string(), f, author, Some(note))?;
    Ok(())
}

/// The task whose `pr_url` is the PR `key`: an open one first.
fn task_of_pr(conn: &Connection, key: &str) -> Result<Option<db::Task>> {
    let mut found: Vec<db::Task> = Vec::new();
    for id in db::tasks_of_pr(conn, key)? {
        if let Some(t) = db::get(conn, id)? {
            found.push(t);
        }
    }
    found.sort_by_key(|t| (t.is_closed(), t.id));
    Ok(found.into_iter().next())
}

/// What the watch writes for one PR of a repo.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Fact {
    Link {
        task: i64,
        key: String,
    },
    Merge {
        task: i64,
        key: String,
        at: String,
    },
    Watch {
        task: i64,
        body: String,
    },
    /// The PR ended: an open question that names it by its `ref_url` has no object left.
    Withdraw {
        question: i64,
        key: String,
        reason: &'static str,
    },
    Wake {
        kind: &'static str,
        task: Option<i64>,
        key: String,
    },
}

impl Fact {
    fn line(&self, dry: bool) -> String {
        let w = if dry { "would " } else { "" };
        match self {
            Fact::Link { task, key } => format!("{w}link {key} to task {task}"),
            Fact::Merge { task, key, .. } => format!("{w}move task {task} to merged ({key})"),
            Fact::Watch { task, body } => format!("{w}note on task {task}: {body}"),
            Fact::Withdraw {
                question,
                key,
                reason,
            } => format!("{w}withdraw question {question} ({reason}: {key})"),
            Fact::Wake { kind, task, key } => match task {
                Some(t) => format!("{w}record {kind} for {key} (task {t})"),
                None => format!("{w}record {kind} for {key}"),
            },
        }
    }
}

/// The facts of one PR read, against its snapshot. `first`: first watch of the repo, no wake.
fn facts_of(
    conn: &Connection,
    repo_key: &str,
    r: &Read,
    (old, new): (Option<&Snap>, &Snap),
    first: bool,
    linked_now: &mut Vec<i64>,
) -> Result<Vec<Fact>> {
    let key = new.pr_key.clone();
    let mut out = Vec::new();
    let mut task = task_of_pr(conn, &key)?;
    let mut linked = false;
    if task.is_none() && new.state != "closed" {
        if let Some(id) = suffix_task(&r.branch) {
            if let Some(t) = db::get(conn, id)? {
                let fits = !t.is_epic()
                    && ["ready", "in-progress"].contains(&t.state.as_str())
                    && same_repo_key(&t, repo_key);
                let taken = t.pr_url.is_some() || linked_now.contains(&t.id);
                if fits && !taken {
                    linked_now.push(t.id);
                    out.push(Fact::Link {
                        task: t.id,
                        key: key.clone(),
                    });
                    linked = true;
                    let mut t = t;
                    t.state = "in-review".into();
                    t.pr_url = Some(key.clone());
                    task = Some(t);
                } else if taken && old.is_none() && same_repo_key(&t, repo_key) {
                    out.push(Fact::Watch {
                        task: t.id,
                        body: format!("Second PR for this task, not linked: {key}"),
                    });
                }
            }
        }
    }
    let was = old.map(|o| o.state.as_str());
    if let Some(t) = &task {
        if new.state == "merged" {
            if ["ready", "in-progress", "in-review"].contains(&t.state.as_str()) {
                out.push(Fact::Merge {
                    task: t.id,
                    key: key.clone(),
                    at: r.merged_at.clone().unwrap_or_default(),
                });
            } else if t.is_paused() && was != Some("merged") {
                out.push(Fact::Watch {
                    task: t.id,
                    body: format!("PR merged: {key}"),
                });
            }
        }
        if new.state == "closed" && was != Some("closed") && !t.is_closed() {
            out.push(Fact::Watch {
                task: t.id,
                body: format!("PR closed without a merge: {key}"),
            });
        }
    }
    let reason = match new.state.as_str() {
        "merged" => Some("PR merged"),
        "closed" => Some("PR closed without a merge"),
        _ => None,
    };
    if let Some(reason) = reason {
        for q in db::open_questions_of_pr(conn, &key)? {
            out.push(Fact::Withdraw {
                question: q.id,
                key: key.clone(),
                reason,
            });
        }
    }
    if !first {
        for kind in differences(old, new, linked) {
            out.push(Fact::Wake {
                kind,
                task: task.as_ref().map(|t| t.id),
                key: key.clone(),
            });
        }
    }
    Ok(out)
}

fn same_repo_key(t: &db::Task, repo_key: &str) -> bool {
    repos::get()
        .resolve(&t.repo)
        .is_ok_and(|(k, _)| k == repo_key)
}

fn save(tx: &Connection, repo: &str, s: &Snap) -> Result<()> {
    tx.execute(
        "INSERT INTO prs (pr_key, repo, branch, sha, state, draft, checks, conflict, comments, \
         reviews, threads, thread_comments, seen_at, sha_at, title, review, open_threads, \
         merged_at) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?13, ?14, ?15, ?16, ?17) \
         ON CONFLICT (pr_key) DO UPDATE SET repo = excluded.repo, branch = excluded.branch, \
         sha_at = CASE WHEN prs.sha = excluded.sha THEN prs.sha_at ELSE excluded.sha_at END, \
         sha = excluded.sha, state = excluded.state, draft = excluded.draft, \
         checks = excluded.checks, conflict = excluded.conflict, comments = excluded.comments, \
         reviews = excluded.reviews, threads = excluded.threads, \
         thread_comments = excluded.thread_comments, seen_at = excluded.seen_at, \
         title = excluded.title, review = excluded.review, \
         open_threads = excluded.open_threads, merged_at = excluded.merged_at",
        params![
            s.pr_key,
            repo,
            s.branch,
            s.sha,
            s.state,
            s.draft as i64,
            s.checks,
            s.conflict as i64,
            s.comments,
            s.reviews,
            s.threads,
            s.thread_comments,
            db::now(),
            s.title,
            s.review,
            s.open_threads,
            s.merged_at
        ],
    )?;
    Ok(())
}

fn apply(tx: &Connection, f: &Fact, author: &str) -> Result<()> {
    match f {
        Fact::Link { task, key } => {
            let t = db::get(tx, *task)?
                .ok_or_else(|| crate::AppError::not_found(format!("task not found: {task}")))?;
            link(
                tx,
                &t,
                key,
                author,
                &format!("PR linked by the watch: {key}"),
            )
        }
        Fact::Merge { task, key, at } => {
            let mut fields = db::Fields::default();
            fields.set("state", "merged");
            let when = if at.is_empty() {
                String::new()
            } else {
                format!(" on {at}")
            };
            let note = format!("PR merged{when}: {key}");
            db::update_fact(tx, &task.to_string(), fields, author, Some(&note))?;
            Ok(())
        }
        Fact::Watch { task, body } => {
            db::add_event(tx, *task, "watch", body, author, None, None)?;
            db::touch(tx, *task)
        }
        Fact::Withdraw {
            question, reason, ..
        } => {
            // Answered or withdrawn since the read of the plan: nothing left to withdraw.
            match db::withdraw_question_in(tx, *question, author, Some(reason)) {
                Err(e) if e.code == crate::EXIT_NOT_FOUND => Ok(()),
                other => other.map(|_| ()),
            }
        }
        Fact::Wake { kind, task, key } => {
            crate::wakes::record(tx, kind, *task, Some(key), author)?;
            Ok(())
        }
    }
}

/// Watch of one repo from the output of its command: writes the snapshot, the facts and the
/// events in one transaction (or prints them with `dry`). The first watch of a repo writes the
/// facts and no wake.
pub fn apply_reads(
    conn: &mut Connection,
    repo_key: &str,
    reads: &[Read],
    author: &str,
    dry: bool,
) -> Result<Vec<String>> {
    let first: bool = !conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM prs WHERE repo = ?1)",
        [repo_key],
        |r| r.get(0),
    )?;
    let mut plan: Vec<(Snap, Vec<Fact>)> = Vec::new();
    let mut linked_now = Vec::new();
    for r in reads {
        let key = repos::pr_key(&r.url).unwrap_or_else(|| r.url.trim().to_string());
        let old = snapshot(conn, &key)?;
        let new = snap_of(&key, r, old.as_ref());
        let pair = (old.as_ref(), &new);
        let facts = facts_of(conn, repo_key, r, pair, first, &mut linked_now)?;
        plan.push((new, facts));
    }
    let lines: Vec<String> = plan
        .iter()
        .flat_map(|(_, f)| f.iter().map(|x| x.line(dry)))
        .collect();
    if dry {
        return Ok(lines);
    }
    db::write(conn, |tx| {
        let before: i64 =
            tx.query_row("SELECT COALESCE(MAX(id), 0) FROM wakes", [], |r| r.get(0))?;
        for (snap, facts) in &plan {
            for f in facts {
                apply(tx, f, author)?;
            }
            save(tx, repo_key, snap)?;
        }
        if first {
            // The facts of a first watch (links, merges) wake nobody: the board did not see the
            // PRs change.
            tx.execute("DELETE FROM wakes WHERE id > ?1", [before])?;
        }
        Ok(())
    })?;
    Ok(lines)
}

/// Runs the watch command of a repo: its JSON array, or why it failed.
fn read_repo(cfg: &Config, repo: &repos::Repo) -> std::result::Result<Vec<Read>, String> {
    let github = repo.need_github().map_err(|e| e.message)?;
    let values: HashMap<&str, String> = [("github", github.to_string())].into_iter().collect();
    parse(&run_argv(&cfg.pr_watch, &values, &repo.path, TIMEOUT)?)
}

/// Tool of the outage of a failed watch of a repo.
pub fn outage_tool(repo_key: &str) -> String {
    format!("{}{repo_key}", db::WATCH_OUTAGE)
}

/// Step 2 of the tick: the watch of every repo of the registry. A failed repo writes nothing,
/// reports the outage `watch:<repo>` and does not stop the others; the next complete watch lifts it.
/// The outage shows from the third failure in a row (`db::outages`).
pub fn run(
    _paths: &Paths,
    cfg: &Config,
    conn: &mut Connection,
    author: &str,
    dry: bool,
) -> Result<(Vec<String>, bool)> {
    let mut lines = Vec::new();
    let mut failed = false;
    for (key, repo) in &repos::get().repos {
        let tool = outage_tool(key);
        let read = read_repo(cfg, repo).and_then(|reads| {
            apply_reads(conn, key, &reads, author, dry).map_err(|e| format!("write: {e}"))
        });
        match read {
            Err(e) => {
                failed = true;
                lines.push(format!("watch failed: {key}: {e}"));
                if !dry {
                    db::report_outage(
                        conn,
                        &tool,
                        &format!("The PR watch of the repo {key} failed: {e}"),
                        "Run the pr_watch command of config.json by hand in the folder of the \
                         repo (gh auth status for the default), fix it, then mark the outage fixed.",
                        author,
                    )?;
                }
            }
            Ok(facts) => {
                lines.extend(facts);
                if !dry {
                    let _ = db::resolve_outage(conn, &tool, author, "next watch complete");
                }
            }
        }
    }
    Ok((lines, failed))
}

#[cfg(test)]
mod tests {
    use super::*;

    const URL: &str = "https://github.com/acme/app/pull/123";

    fn read(branch: &str) -> serde_json::Value {
        serde_json::json!({
            "url": URL, "title": "fix: x", "state": "OPEN", "draft": false, "branch": branch, "sha": "aaa",
            "mergeable": "MERGEABLE", "merged_at": null, "checks": "PENDING", "comments": 0,
            "reviews": 0, "review": "NONE", "threads": 0, "thread_comments": 0, "open_threads": 0
        })
    }

    fn reads(v: &[serde_json::Value]) -> Vec<Read> {
        parse(serde_json::to_string(v).unwrap().as_bytes()).unwrap()
    }

    fn task(c: &mut Connection, fp: &str, state: &str) -> i64 {
        let mut f = db::Fields::default();
        f.set("fingerprint", fp);
        f.set("title", "t");
        f.set("agent", "sentinel");
        f.set("complexity", "easy");
        f.set("state", state);
        db::add_task(c, f, "cli").ok().unwrap()
    }

    fn state(c: &Connection, id: i64) -> (String, Option<String>) {
        let t = db::get(c, id).unwrap().unwrap();
        (t.state, t.pr_url)
    }

    /// Kinds of the wake events that a watch recorded, read from its lines (the fixture registry
    /// has no subscriber: the routing is tested in `wakes.rs`).
    fn recorded(lines: &[String]) -> Vec<String> {
        lines
            .iter()
            .filter_map(|l| l.strip_prefix("record "))
            .map(|l| l.split(' ').next().unwrap().to_string())
            .collect()
    }

    fn pending_count(c: &Connection) -> usize {
        crate::wakes::pending(c).unwrap().len()
    }

    fn events(c: &Connection, id: i64, kind: &str) -> Vec<String> {
        db::events_of(c, id)
            .unwrap()
            .into_iter()
            .filter(|e| e.kind == kind)
            .map(|e| e.body)
            .collect()
    }

    /// A first watch of the repo with another PR: the next watches record events.
    fn seed(c: &mut Connection) {
        let mut other = read("feat/other");
        other["url"] = "https://github.com/acme/app/pull/1".into();
        apply_reads(c, "app", &reads(&[other]), "timer", false).unwrap();
    }

    /// "Checks of a PR", "Mergeable not computed yet".
    #[test]
    fn checks_and_conflict_of_the_snapshot() {
        assert_eq!(checks_of("FAILURE"), "failed");
        assert_eq!(checks_of("ERROR"), "failed");
        assert_eq!(checks_of("SUCCESS"), "passed");
        assert_eq!(checks_of("EXPECTED"), "pending");
        assert_eq!(checks_of("NONE"), "none");
        let mut c = db::memory();
        let mut r = read("fix/x");
        r["mergeable"] = "CONFLICTING".into();
        apply_reads(&mut c, "app", &reads(&[r.clone()]), "timer", false).unwrap();
        assert!(snapshot(&c, URL).unwrap().unwrap().conflict);
        r["mergeable"] = "UNKNOWN".into();
        let lines = apply_reads(&mut c, "app", &reads(&[r]), "timer", false).unwrap();
        assert!(snapshot(&c, URL).unwrap().unwrap().conflict, "kept");
        assert!(recorded(&lines).is_empty(), "no event");
    }

    /// `sha_at` keeps the date the watch first read the head sha: a second watch of the same sha
    /// leaves it, a new sha moves it.
    #[test]
    fn sha_at_moves_with_the_head_sha_only() {
        let mut c = db::memory();
        let sha_at = |c: &Connection| -> String {
            c.query_row("SELECT sha_at FROM prs WHERE pr_key = ?1", [URL], |r| {
                r.get(0)
            })
            .unwrap()
        };
        apply_reads(&mut c, "app", &reads(&[read("fix/x")]), "timer", false).unwrap();
        assert!(!sha_at(&c).is_empty(), "set at the insert");
        let old = "2026-01-01T00:00:00Z";
        c.execute("UPDATE prs SET sha_at = ?1", [old]).unwrap();
        apply_reads(&mut c, "app", &reads(&[read("fix/x")]), "timer", false).unwrap();
        assert_eq!(sha_at(&c), old, "same sha: kept");
        let mut r = read("fix/x");
        r["sha"] = "bbb".into();
        apply_reads(&mut c, "app", &reads(&[r]), "timer", false).unwrap();
        assert_ne!(sha_at(&c), old, "new sha: moved");
    }

    /// "Title changed on the forge", "Thread resolved", "PR without a task", "Database from before
    /// the change": the fields of the view "PRs" follow the forge and record no event.
    #[test]
    fn fields_of_the_view_record_no_event() {
        let mut c = db::memory();
        seed(&mut c);
        let mut r = read("fix/x");
        r["threads"] = 3.into();
        r["thread_comments"] = 3.into();
        r["open_threads"] = 3.into();
        apply_reads(&mut c, "app", &reads(&[r.clone()]), "timer", false).unwrap();
        r["title"] = "<b>new</b>".into();
        r["open_threads"] = 2.into();
        r["review"] = "CHANGES_REQUESTED".into();
        let lines = apply_reads(&mut c, "app", &reads(&[r.clone()]), "timer", false).unwrap();
        assert!(lines.is_empty(), "{lines:?}");
        let s = snapshot(&c, URL).unwrap().unwrap();
        assert_eq!(
            (
                s.title.as_str(),
                s.review.as_str(),
                s.threads,
                s.open_threads
            ),
            ("<b>new</b>", "changes_requested", 3, 2)
        );
        assert_eq!(s.merged_at, None);
        r["state"] = "MERGED".into();
        r["merged_at"] = "2026-12-07T10:00:00Z".into();
        apply_reads(&mut c, "app", &reads(&[r.clone()]), "timer", false).unwrap();
        let date = |c: &Connection| snapshot(c, URL).unwrap().unwrap().merged_at;
        assert_eq!(date(&c).as_deref(), Some("2026-12-07T10:00:00Z"));
        c.execute("UPDATE prs SET merged_at = NULL", []).unwrap();
        let lines = apply_reads(&mut c, "app", &reads(&[r]), "timer", false).unwrap();
        assert!(lines.is_empty(), "{lines:?}");
        assert_eq!(date(&c).as_deref(), Some("2026-12-07T10:00:00Z"));
    }

    /// "Missing field", and the other invalid outputs.
    #[test]
    fn invalid_outputs_are_refused_as_a_whole() {
        let mut no_sha = read("fix/x");
        no_sha.as_object_mut().unwrap().remove("sha");
        let err = parse(serde_json::to_string(&[no_sha]).unwrap().as_bytes()).unwrap_err();
        assert!(err.contains("missing field sha"), "{err}");
        let mut extra = read("fix/x");
        extra["color"] = "x".into();
        assert!(parse(serde_json::to_string(&[extra]).unwrap().as_bytes()).is_err());
        let mut typed = read("fix/x");
        typed["comments"] = "3".into();
        assert!(parse(serde_json::to_string(&[typed]).unwrap().as_bytes()).is_err());
        let mut bad = read("fix/x");
        bad["state"] = "DRAFT".into();
        assert!(parse(serde_json::to_string(&[bad]).unwrap().as_bytes()).is_err());
        let mut bad = read("fix/x");
        bad["review"] = "COMMENTED".into();
        assert!(parse(serde_json::to_string(&[bad]).unwrap().as_bytes()).is_err());
        assert!(parse(b"{}").is_err());
        assert!(parse(b"[]").unwrap().is_empty());
    }

    #[test]
    fn branch_suffix() {
        assert_eq!(suffix_task("fix/empty-export-t40"), Some(40));
        assert_eq!(suffix_task("fix/$(id)-t40"), Some(40));
        assert_eq!(suffix_task("fix/issue-123"), None);
        assert_eq!(suffix_task("fix/x-t"), None);
        assert_eq!(suffix_task("fix/x-t40a"), None);
        assert_eq!(suffix_task("fix/x-t0"), None);
    }

    /// "Cloud pawn opens its PR", "PR linked" (lock), "Branch of a human".
    #[test]
    fn link_by_the_branch_suffix() {
        let mut c = db::memory();
        seed(&mut c);
        let t = task(&mut c, "a:1", "in-progress");
        db::take_lock(&mut c, &t.to_string(), 780, "pawn, session abc", "admiral")
            .unwrap()
            .unwrap();
        let mut human = read("fix/issue-123");
        human["url"] = "https://github.com/acme/app/pull/9".into();
        apply_reads(&mut c, "app", &reads(&[human]), "timer", false).unwrap();
        assert_eq!(
            state(&c, t),
            ("in-progress".into(), None),
            "branch of a human"
        );
        let branch = format!("fix/empty-export-t{t}");
        let lines = apply_reads(&mut c, "app", &reads(&[read(&branch)]), "timer", false).unwrap();
        assert_eq!(state(&c, t), ("in-review".into(), Some(URL.into())));
        let st = events(&c, t, "state");
        assert!(st.last().unwrap().contains(URL), "{st:?}");
        assert!(
            db::locks(&c).unwrap().is_empty(),
            "lock of the pawn removed"
        );
        assert!(lines.iter().any(|l| l.starts_with("link ")), "{lines:?}");
        assert_eq!(
            recorded(&lines),
            ["pr-opened"],
            "linked and first seen: one event"
        );
    }

    /// "Task already linked", "Suffix of another repo".
    #[test]
    fn no_second_link_and_no_other_repo() {
        let mut c = db::memory();
        let t = task(&mut c, "a:1", "in-review");
        let mut f = db::Fields::default();
        f.set("pr_url", "https://github.com/acme/app/pull/7");
        db::update_task(&mut c, &t.to_string(), f, "cli", None).unwrap();
        apply_reads(
            &mut c,
            "app",
            &reads(&[read(&format!("fix/retry-t{t}"))]),
            "timer",
            false,
        )
        .unwrap();
        assert_eq!(
            state(&c, t).1.as_deref(),
            Some("https://github.com/acme/app/pull/7")
        );
        let w = events(&c, t, "watch");
        assert!(w.len() == 1 && w[0].contains(URL), "{w:?}");
        let t2 = task(&mut c, "a:2", "ready");
        apply_reads(
            &mut c,
            "data",
            &reads(&[read(&format!("fix/x-t{t2}"))]),
            "timer",
            false,
        )
        .unwrap();
        assert_eq!(state(&c, t2), ("ready".into(), None), "repo data ≠ app");
    }

    fn linked(c: &mut Connection, st: &str) -> i64 {
        let t = task(c, &format!("l:{st}"), "in-review");
        let mut f = db::Fields::default();
        f.set("pr_url", URL);
        db::update_task(c, &t.to_string(), f, "cli", None).unwrap();
        if st == "paused" {
            db::pause(c, &t.to_string(), "cli", None).unwrap();
        }
        apply_reads(c, "app", &reads(&[read("fix/x")]), "timer", false).unwrap();
        t
    }

    /// "Operator merges", "Paused task", "PR closed", "Unblocker at work on the PR".
    #[test]
    fn merged_and_closed_prs() {
        let mut c = db::memory();
        let t = linked(&mut c, "in-review");
        db::take_lock(&mut c, URL, 120, "unblocker pass", "unblocker")
            .unwrap()
            .unwrap();
        let mut m = read("fix/x");
        m["state"] = "MERGED".into();
        m["merged_at"] = "2026-12-07T10:00:00Z".into();
        apply_reads(&mut c, "app", &reads(&[m.clone()]), "timer", false).unwrap();
        assert_eq!(state(&c, t).0, "merged", "written under the lock of the PR");
        assert!(events(&c, t, "state")
            .last()
            .unwrap()
            .contains("2026-12-07T10:00:00Z"));

        let mut c = db::memory();
        let t = linked(&mut c, "paused");
        apply_reads(&mut c, "app", &reads(&[m]), "timer", false).unwrap();
        assert_eq!(state(&c, t).0, "paused");
        assert!(events(&c, t, "watch")[0].starts_with("PR merged"));

        let mut c = db::memory();
        let t = linked(&mut c, "in-review");
        let mut cl = read("fix/x");
        cl["state"] = "CLOSED".into();
        apply_reads(&mut c, "app", &reads(&[cl.clone()]), "timer", false).unwrap();
        apply_reads(&mut c, "app", &reads(&[cl]), "timer", false).unwrap();
        assert_eq!(state(&c, t).0, "in-review");
        assert_eq!(
            events(&c, t, "watch"),
            [format!("PR closed without a merge: {URL}")],
            "once"
        );
    }

    fn ask(c: &mut Connection, task: Option<i64>, url: Option<&str>, by: &str) -> i64 {
        let task = task.map(|t| t.to_string());
        db::ask_question(
            c,
            task.as_deref(),
            url,
            "Merge?",
            "",
            &[],
            None,
            None,
            None,
            by,
        )
        .unwrap()
        .unwrap()
    }

    fn question_state(c: &Connection, id: i64) -> String {
        let all: Vec<String> = db::QUESTION_STATES.iter().map(|s| s.to_string()).collect();
        let list = db::questions(c, &all, None).unwrap();
        list.into_iter().find(|q| q.id == id).unwrap().state
    }

    /// "PR merged with an open question", "Question on a task without a PR reference", "Question
    /// already answered", and a closed PR.
    #[test]
    fn question_ends_with_its_pr() {
        let mut c = db::memory();
        let t = linked(&mut c, "in-review");
        let on_pr = ask(&mut c, None, Some(URL), "reviewer");
        let spelled = format!("{URL}/files");
        let other_spelling = ask(&mut c, None, Some(&spelled), "unblocker");
        let on_task = ask(&mut c, Some(t), None, "captain");
        let answered = ask(&mut c, None, Some(URL), "listener");
        db::answer_question(&mut c, answered, None, Some("yes"), "board").unwrap();
        let mut m = read("fix/x");
        m["state"] = "MERGED".into();
        let dry = apply_reads(&mut c, "app", &reads(&[m.clone()]), "timer", true).unwrap();
        assert!(
            dry.contains(&format!(
                "would withdraw question {on_pr} (PR merged: {URL})"
            )),
            "{dry:?}"
        );
        assert_eq!(question_state(&c, on_pr), "open", "dry run");
        apply_reads(&mut c, "app", &reads(&[m.clone()]), "timer", false).unwrap();
        assert_eq!(question_state(&c, on_pr), "withdrawn");
        assert_eq!(question_state(&c, other_spelling), "withdrawn");
        assert_eq!(
            question_state(&c, on_task),
            "open",
            "no ref_url: about the task"
        );
        assert_eq!(question_state(&c, answered), "answered");
        let trace = events(&c, t, "question");
        assert_eq!(
            trace.len(),
            1,
            "the question attached to the task: {trace:?}"
        );
        assert!(trace[0].contains("(PR merged)") && trace[0].contains("Merge?"));
        let by: String = c
            .query_row(
                "SELECT handled_by FROM questions WHERE id = ?1",
                [on_pr],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(by, "timer");
        let open = db::questions(&c, &["open".to_string()], None).unwrap();
        assert_eq!(open.len(), 1, "the page lists the open questions only");
        let again = apply_reads(&mut c, "app", &reads(&[m]), "timer", false).unwrap();
        assert!(!again.iter().any(|l| l.contains("withdraw")), "{again:?}");

        let mut c = db::memory();
        let t = linked(&mut c, "in-review");
        let q = ask(&mut c, None, Some(URL), "reviewer");
        let mut cl = read("fix/x");
        cl["state"] = "CLOSED".into();
        apply_reads(&mut c, "app", &reads(&[cl]), "timer", false).unwrap();
        assert_eq!(question_state(&c, q), "withdrawn");
        assert!(events(&c, t, "question")[0].contains("(PR closed without a merge)"));
    }

    /// "Question on a task without a PR reference": the question of an epic outlives the PR of
    /// its subtask.
    #[test]
    fn question_on_an_epic_outlives_the_pr_of_a_subtask() {
        let mut c = db::memory();
        seed(&mut c);
        let e = db::add_auto_epic(&mut c, "E", "cli");
        let mut f = db::Fields::default();
        f.set("fingerprint", "kid:1");
        f.set("title", "kid");
        f.set_int("parent_id", e);
        f.set("complexity", "easy");
        f.set("state", "in-review");
        f.set("pr_url", URL);
        db::add_task(&mut c, f, "cli").ok().unwrap();
        let q = ask(&mut c, Some(e), None, &format!("skipper-{e}"));
        let mut m = read("fix/x");
        m["state"] = "MERGED".into();
        apply_reads(&mut c, "app", &reads(&[m]), "timer", false).unwrap();
        assert_eq!(question_state(&c, q), "open");
    }

    /// "New head sha under a question": the author is woken without a subscription, the question
    /// stays open.
    #[test]
    fn new_commit_wakes_the_author_of_a_question() {
        let mut c = db::memory();
        linked(&mut c, "in-review");
        apply_reads(&mut c, "app", &reads(&[read("fix/x")]), "timer", false).unwrap();
        let q = ask(&mut c, None, Some(URL), "reviewer");
        ask(&mut c, None, Some(URL), "cli");
        let n = pending_count(&c);
        let mut r = read("fix/x");
        r["sha"] = "bbb".into();
        apply_reads(&mut c, "app", &reads(&[r.clone()]), "timer", false).unwrap();
        let wakes = crate::wakes::pending(&c).unwrap();
        assert_eq!(
            wakes.len(),
            n + 1,
            "the author outside the crew is not woken"
        );
        let w = wakes.last().unwrap();
        assert_eq!(
            (w.agent.as_str(), w.kind.as_str(), w.ref_url.as_deref()),
            ("reviewer", "pr-pushed", Some(URL))
        );
        assert_eq!(question_state(&c, q), "open");
        r["comments"] = 4.into();
        apply_reads(&mut c, "app", &reads(&[r]), "timer", false).unwrap();
        assert_eq!(
            pending_count(&c),
            n + 1,
            "another event of the PR wakes nobody"
        );
    }

    /// "New commit", "Nothing changed", "Review with two new threads", "Reply in an old thread",
    /// "Comment of a bot".
    #[test]
    fn events_of_a_pr_and_of_its_discussion() {
        let mut c = db::memory();
        seed(&mut c);
        let mut r = read("fix/x");
        let diff = |c: &mut Connection, r: &serde_json::Value| {
            recorded(
                &apply_reads(c, "app", &reads(std::slice::from_ref(r)), "timer", false).unwrap(),
            )
        };
        assert_eq!(diff(&mut c, &r), ["pr-opened"], "first seen open");
        let t = task(&mut c, "a:1", "in-review");
        let mut f = db::Fields::default();
        f.set("pr_url", URL);
        db::update_task(&mut c, &t.to_string(), f, "cli", None).unwrap();
        let before = db::events_of(&c, t).unwrap().len();
        assert!(diff(&mut c, &r).is_empty(), "nothing changed");
        assert_eq!(
            db::events_of(&c, t).unwrap().len(),
            before,
            "no write to the task"
        );
        r["sha"] = "bbb".into();
        assert_eq!(diff(&mut c, &r), ["pr-pushed"]);
        r["reviews"] = 1.into();
        r["threads"] = 2.into();
        r["thread_comments"] = 2.into();
        assert_eq!(diff(&mut c, &r), ["pr-reviewed", "pr-thread-opened"]);
        r["thread_comments"] = 3.into();
        assert_eq!(diff(&mut c, &r), ["pr-thread-replied"]);
        r["comments"] = 1.into();
        assert_eq!(diff(&mut c, &r), ["pr-commented"]);
        r["checks"] = "FAILURE".into();
        r["mergeable"] = "CONFLICTING".into();
        r["draft"] = true.into();
        assert_eq!(diff(&mut c, &r), ["pr-checks-failed", "pr-conflict"]);
        r["draft"] = false.into();
        r["checks"] = "SUCCESS".into();
        assert_eq!(diff(&mut c, &r), ["pr-ready", "pr-checks-passed"]);
    }

    /// `prs::mark_ready` leaves the draft of the snapshot, so the next watch sees the change and wakes the
    /// agent that owns the PR.
    // spec: pr-view / Ready for review from the row / Watch after the click
    #[test]
    fn a_draft_marked_ready_from_the_page_is_an_event_of_the_next_watch() {
        let mut c = db::memory();
        seed(&mut c);
        let epic = task(&mut c, "a:epic", "in-progress");
        c.execute(
            "UPDATE tasks SET agent = ?1 WHERE id = ?2",
            params![db::SKIPPER, epic],
        )
        .unwrap();
        let t = task(&mut c, "a:1", "in-review");
        c.execute(
            "UPDATE tasks SET parent_id = ?1, pr_url = ?2 WHERE id = ?3",
            params![epic, URL, t],
        )
        .unwrap();
        let mut r = read("fix/x");
        r["draft"] = true.into();
        r["checks"] = "SUCCESS".into();
        apply_reads(&mut c, "app", &reads(&[r.clone()]), "timer", false).unwrap();
        let registry = repos::Registry::build(
            "/",
            Some(
                serde_json::from_value(serde_json::json!({
                    "app": { "path": "/", "github": "acme/app", "status": "home", "base": "main" }
                }))
                .unwrap(),
            ),
        )
        .unwrap();
        let step = |c: &Connection| {
            let rows = crate::prs::open(c, &registry, &[]).unwrap();
            rows.iter().find(|p| p.pr == URL).unwrap().step
        };
        assert_eq!(step(&c), "read");
        let command = ["true", "{pr}"].map(String::from);
        crate::prs::mark_ready(&c, &registry, &command, URL).unwrap();
        assert_eq!(step(&c), "read", "the click writes no state");
        c.execute("DELETE FROM wakes", []).unwrap();
        r["draft"] = false.into();
        let lines = apply_reads(&mut c, "app", &reads(&[r]), "timer", false).unwrap();
        assert_eq!(recorded(&lines), ["pr-ready"]);
        assert_eq!(step(&c), "merge");
        let wakes = crate::wakes::pending(&c).unwrap();
        assert_eq!(wakes.len(), 1);
        assert_eq!(
            (wakes[0].kind.as_str(), wakes[0].agent.as_str()),
            ("pr-ready", format!("skipper-{epic}").as_str())
        );
    }

    /// "Review in the watch of the merge", "Comment of a bot after the merge", "PR reopened".
    #[test]
    fn ended_pr_records_its_end_only() {
        let mut c = db::memory();
        seed(&mut c);
        let diff = |c: &mut Connection, r: &serde_json::Value| {
            recorded(
                &apply_reads(c, "app", &reads(std::slice::from_ref(r)), "timer", false).unwrap(),
            )
        };
        let mut r = read("fix/x");
        diff(&mut c, &r);
        r["state"] = "MERGED".into();
        r["merged_at"] = "2026-12-07T10:00:00Z".into();
        r["reviews"] = 1.into();
        assert_eq!(diff(&mut c, &r), ["pr-merged"], "the end only");
        r["comments"] = 1.into();
        r["threads"] = 1.into();
        r["thread_comments"] = 2.into();
        r["checks"] = "FAILURE".into();
        assert!(diff(&mut c, &r).is_empty(), "nothing after the merge");

        let mut r = read("fix/y");
        r["url"] = "https://github.com/acme/app/pull/124".into();
        diff(&mut c, &r);
        r["state"] = "CLOSED".into();
        assert_eq!(diff(&mut c, &r), ["pr-closed"]);
        r["comments"] = 1.into();
        assert!(diff(&mut c, &r).is_empty(), "nothing after the close");
        r["state"] = "OPEN".into();
        r["sha"] = "ccc".into();
        r["comments"] = 2.into();
        assert_eq!(
            diff(&mut c, &r),
            ["pr-opened", "pr-pushed", "pr-commented"],
            "reopened: differences since the last watch only"
        );
    }

    // spec: pr-watch / No event after the end of a PR / Checks and counts of a merged PR
    // spec: pr-watch / No event after the end of a PR / PR reopened
    #[test]
    fn an_ended_pr_keeps_the_values_of_its_last_open_reading() {
        let mut c = db::memory();
        let mut watch = |r: &serde_json::Value| {
            apply_reads(
                &mut c,
                "app",
                &reads(std::slice::from_ref(r)),
                "timer",
                false,
            )
            .unwrap();
            snapshot(&c, URL).unwrap().unwrap()
        };
        let mut open = read("fix/x");
        open["checks"] = "SUCCESS".into();
        open["mergeable"] = "CONFLICTING".into();
        open["review"] = "APPROVED".into();
        for (field, n) in [
            ("comments", 4),
            ("reviews", 2),
            ("threads", 1),
            ("thread_comments", 3),
            ("open_threads", 1),
        ] {
            open[field] = n.into();
        }
        watch(&open);
        let mut light = read("fix/x");
        light["state"] = "CLOSED".into();
        light["checks"] = "NONE".into();
        light["mergeable"] = "UNKNOWN".into();
        let s = watch(&light);
        assert_eq!(
            (s.state.as_str(), s.checks.as_str(), s.review.as_str()),
            ("closed", "passed", "approved")
        );
        assert_eq!((s.conflict, s.comments, s.reviews), (true, 4, 2));
        assert_eq!((s.threads, s.thread_comments, s.open_threads), (1, 3, 1));

        // Reopened with the same discussion: nothing old comes back as an event.
        let old = s;
        let new = watch(&open);
        assert_eq!(differences(Some(&old), &new, false), ["pr-opened"]);

        light["state"] = "MERGED".into();
        light["merged_at"] = "2026-12-31T10:00:00Z".into();
        let s = watch(&light);
        assert_eq!(
            (s.state.as_str(), s.checks.as_str(), s.comments),
            ("merged", "passed", 4)
        );
        assert_eq!(s.merged_at.as_deref(), Some("2026-12-31T10:00:00Z"));
    }

    /// "Restored database": the first watch fills the snapshot and records no wake.
    #[test]
    fn first_watch_records_no_wake() {
        let mut c = db::memory();
        let t = task(&mut c, "a:1", "in-review");
        let mut f = db::Fields::default();
        f.set("pr_url", "https://github.com/acme/app/pull/0");
        db::update_task(&mut c, &t.to_string(), f, "cli", None).unwrap();
        let before = pending_count(&c);
        let list: Vec<serde_json::Value> = (0..40)
            .map(|i| {
                let mut r = read("fix/x");
                r["url"] = format!("https://github.com/acme/app/pull/{i}").into();
                if i == 0 {
                    r["state"] = "MERGED".into();
                }
                r
            })
            .collect();
        let lines = apply_reads(&mut c, "app", &reads(&list), "timer", false).unwrap();
        let n: i64 = c
            .query_row("SELECT COUNT(*) FROM prs", [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 40);
        assert!(recorded(&lines).is_empty());
        assert_eq!(pending_count(&c), before, "no wake");
        assert_eq!(state(&c, t).0, "merged", "the facts are written");
    }

    /// Two PRs with the suffix of one task in one watch: the first one is linked, the second one
    /// gets a `watch` event.
    #[test]
    fn one_link_per_task_in_one_watch() {
        let mut c = db::memory();
        let t = task(&mut c, "a:1", "in-progress");
        let mut second = read(&format!("fix/b-t{t}"));
        second["url"] = "https://github.com/acme/app/pull/124".into();
        apply_reads(
            &mut c,
            "app",
            &reads(&[read(&format!("fix/a-t{t}")), second]),
            "timer",
            false,
        )
        .unwrap();
        assert_eq!(state(&c, t), ("in-review".into(), Some(URL.into())));
        let w = events(&c, t, "watch");
        assert!(w.len() == 1 && w[0].contains("pull/124"), "{w:?}");
    }

    /// "Laptop closed during a tick", "gh is not logged in": the outage shows from the third
    /// failure in a row. The repo of the unit tests has no folder, so each `run` fails; the lift is
    /// the one of a complete watch (`tests/wakes.rs` runs a real one).
    #[test]
    fn a_failed_watch_shows_at_the_third_failure_in_a_row() {
        let mut c = db::memory();
        let paths = Paths::new(Some("/nonexistent".into()));
        let cfg: Config = serde_json::from_value(serde_json::json!({
            "default_repo_dir": "/nonexistent", "pr_watch": ["echo", "[]"],
        }))
        .unwrap();
        let tool = outage_tool("app");
        let fail = |c: &mut Connection| {
            assert!(run(&paths, &cfg, c, "timer", false).unwrap().1, "failed");
        };
        let shown = |c: &Connection| db::outages(c, false).unwrap().len();
        fail(&mut c);
        fail(&mut c);
        assert_eq!(shown(&c), 0, "2 failures");
        assert_eq!(db::outages(&c, true).unwrap()[0].reports, 2, "in --all");
        db::resolve_outage(&mut c, &tool, "timer", "next watch complete").unwrap();
        fail(&mut c);
        fail(&mut c);
        assert_eq!(shown(&c), 0, "the success starts the count again");
        fail(&mut c);
        assert_eq!(db::outages(&c, false).unwrap()[0].tool, tool, "3 in a row");
        db::report_outage(&mut c, "mcp:sentry", "401", "/mcp", "sentinel").unwrap();
        assert_eq!(shown(&c), 2, "another outage shows at its first report");
    }

    #[test]
    fn dry_run_writes_nothing() {
        let mut c = db::memory();
        let t = task(&mut c, "a:1", "in-progress");
        let lines = apply_reads(
            &mut c,
            "app",
            &reads(&[read(&format!("fix/x-t{t}"))]),
            "timer",
            true,
        )
        .unwrap();
        assert!(lines[0].starts_with("would link"), "{lines:?}");
        assert_eq!(state(&c, t), ("in-progress".into(), None));
        assert!(snapshot(&c, URL).unwrap().is_none());
    }
}
