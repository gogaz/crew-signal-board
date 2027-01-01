//! Wake events and the tick: the engine records an event when a fact gives work to an agent,
//! routes it to the agents it concerns, and `csb tick` launches one session per agent.
//!
//! No model decides a wake: the routing reads the registry (`wake_on`, `wake_epics`), the author
//! of the write and the epic of the task, at the write.

use crate::config::{Config, Paths};
use crate::harness::LoginCheck;
use crate::login;
use crate::residents::{self, Residents, REVIEW_ROLE};
use crate::{agents, db, AppError, Result, EXIT_LOCKED};
use chrono::{DateTime, NaiveDateTime, Utc};
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use std::os::fd::AsRawFd;

/// Kind of a request of the operator or of the owner of a task: a pass of the unblocker on a PR.
pub const UNBLOCK_ASKED: &str = "unblock-asked";
/// Kind of a request of the operator or of the owner of a task: a review pawn on a PR.
pub const REVIEW_ASKED: &str = "review-asked";
/// The asked kinds: a request, not a fact. Only these can be cancelled.
pub const ASKED: [&str; 2] = [UNBLOCK_ASKED, REVIEW_ASKED];
/// Kind of the wake that a schedule of a resident or of a skipper records: the full pass of the
/// routine. Never a value of `wake_on`: a schedule names its agent.
pub const SCHEDULED: &str = "scheduled";

/// The closed list of the kinds of wake events.
pub const KINDS: [&str; 23] = [
    "answer",
    "todo-done",
    "note",
    "comment",
    "state",
    "task-proposed",
    "pr-verdict",
    "pawn-report",
    "pr-opened",
    "pr-pushed",
    "pr-ready",
    "pr-merged",
    "pr-closed",
    "pr-checks-failed",
    "pr-checks-passed",
    "pr-conflict",
    "pr-commented",
    "pr-reviewed",
    "pr-thread-opened",
    "pr-thread-replied",
    UNBLOCK_ASKED,
    REVIEW_ASKED,
    SCHEDULED,
];

/// A pending wake stays at most this long; the next tick drops it.
pub const EXPIRY_DAYS: i64 = 3;
/// Delivered and dropped wakes are deleted after this long.
const KEEP_DAYS: i64 = 7;
/// Period of `csb-tick.timer` (`OnCalendar=*:0/2`), in minutes.
pub const TICK_PERIOD_MIN: i64 = 2;
/// The tick is late when no tick started in this many periods.
const LATE_PERIODS: i64 = 3;
/// Past wakes (delivered or dropped) that the reads give at most, the most recent first. The
/// limit may cut the oldest tick that it reaches.
pub const PAST_WAKES_MAX: usize = 50;
/// Length of the reason kept on a wake (characters).
pub const REASON_MAX: usize = 240;
/// Reason of the drop of an asked wake whose task left the review.
const NOT_IN_REVIEW: &str = "task no longer in review";

/// True for a kind of request (`unblock-asked`, `review-asked`).
pub fn is_asked(kind: &str) -> bool {
    ASKED.contains(&kind)
}

/// A wake: one event for one agent.
#[derive(Serialize, Clone, Debug)]
pub struct Wake {
    pub id: i64,
    pub agent: String,
    pub kind: String,
    pub task_id: Option<i64>,
    #[serde(rename = "ref")]
    pub ref_url: Option<String>,
    pub at: String,
    pub state: String,
    pub session: Option<String>,
    /// Deliveries to a session that the engine ended `failed`.
    pub attempts: i64,
    /// Start of the tick that delivered or dropped it.
    pub tick_at: Option<String>,
    /// Why it was dropped, or the last failure of a pending wake; empty otherwise.
    pub reason: String,
    /// The operator lifted the interval of the agent (`skip_interval`). `hold` tells the readers.
    #[serde(skip)]
    pub skip_interval: bool,
    /// The operator lifted its wait for the checks of its PR (`skip_checks`).
    #[serde(skip)]
    pub skip_checks: bool,
    /// Model that the schedule of a `scheduled` wake named when it fired.
    #[serde(skip)]
    pub model: Option<String>,
}

impl Wake {
    fn from_row(r: &rusqlite::Row) -> rusqlite::Result<Wake> {
        Ok(Wake {
            id: r.get(0)?,
            agent: r.get(1)?,
            kind: r.get(2)?,
            task_id: r.get(3)?,
            ref_url: r.get(4)?,
            at: r.get(5)?,
            state: r.get(6)?,
            session: r.get(7)?,
            attempts: r.get(8)?,
            tick_at: r.get(9)?,
            reason: r.get(10)?,
            skip_interval: r.get(11)?,
            skip_checks: r.get(12)?,
            model: r.get(13)?,
        })
    }

    /// What the prompt of the woken agent receives: kind, date, task id or PR URL. Never a text
    /// of the database.
    fn data_line(&self) -> String {
        serde_json::json!({
            "kind": self.kind,
            "at": self.at,
            "task": self.task_id,
            "pr": self.ref_url,
        })
        .to_string()
    }
}

const WAKE_SELECT: &str =
    "SELECT id, agent, kind, task_id, ref_url, at, state, session, attempts, \
     tick_at, reason, skip_interval, skip_checks, model FROM wakes";

/// True when `author` is the agent `agent`: the same name, the routine of the resident, or its id.
fn is_author(reg: &Residents, agent: &str, author: &str) -> bool {
    agent == author || reg.by_agent(author).is_some_and(|r| r.id == agent)
}

/// The epic of a task (the task itself, or its parent), if any.
fn epic_of(conn: &Connection, task: i64) -> Result<Option<db::Task>> {
    let Some(t) = db::get(conn, task)? else {
        return Ok(None);
    };
    if t.is_epic() {
        return Ok(Some(t));
    }
    match t.parent_id {
        Some(p) => Ok(db::get(conn, p)?.filter(db::Task::is_epic)),
        None => Ok(None),
    }
}

/// True for an open epic that is neither paused nor manual: the engine wakes its skipper.
fn epic_awake(e: &db::Task) -> bool {
    !e.is_closed() && !e.is_paused() && !e.is_manual()
}

/// Drops the pending wakes of `agent` in an open transaction (an epic set manual). Returns the
/// number of wakes dropped.
pub fn drop_pending(tx: &Connection, agent: &str) -> Result<usize> {
    Ok(tx.execute(
        "UPDATE wakes SET state = 'dropped', reason = 'manual epic' \
         WHERE agent = ?1 AND state = 'pending'",
        [agent],
    )?)
}

/// Agents that an event that is not addressed wakes: the skipper of the epic of the task (and the
/// subscribers with `wake_epics`), else the subscribers of the kind. Never the author.
fn routed(
    conn: &Connection,
    reg: &Residents,
    kind: &str,
    task: Option<i64>,
    author: &str,
) -> Result<Vec<String>> {
    let epic = match task {
        Some(t) => epic_of(conn, t)?,
        None => None,
    };
    let mut out = Vec::new();
    if let Some(e) = &epic {
        if epic_awake(e) {
            out.push(agents::skipper_agent(e.id));
        }
    }
    for r in &reg.residents {
        if r.wake_on.iter().any(|k| k == kind) && (epic.is_none() || r.wake_epics) {
            out.push(r.id.clone());
        }
    }
    out.retain(|a| !is_author(reg, a, author));
    Ok(out)
}

/// The agent of an addressed wake: the resident whose id or routine is `to`, or the skipper of
/// an open epic. `None` for any other author (`cli`, a script).
fn addressee(conn: &Connection, reg: &Residents, to: &str) -> Result<Option<String>> {
    if let Some(r) = reg.by_agent(to) {
        return Ok(Some(r.id.clone()));
    }
    if let Some(id) = db::skipper_epic(to) {
        if db::get(conn, id)?.is_some_and(|e| e.is_epic() && epic_awake(&e)) {
            return Ok(Some(to.to_string()));
        }
    }
    Ok(None)
}

/// Agents that an event wakes: the agents of `routed`, and for `pr-pushed` the authors of the
/// open questions that name the PR by their `ref_url`, without a subscription: only the author
/// knows whether the new commit answers its question. One wake per agent.
fn targets(
    conn: &Connection,
    reg: &Residents,
    kind: &str,
    task: Option<i64>,
    ref_url: Option<&str>,
    author: &str,
) -> Result<Vec<String>> {
    let mut out = routed(conn, reg, kind, task, author)?;
    if let ("pr-pushed", Some(pr)) = (kind, ref_url) {
        for q in db::open_questions_of_pr(conn, pr)? {
            if let Some(a) = addressee(conn, reg, &q.author)? {
                if !is_author(reg, &a, author) {
                    out.push(a);
                }
            }
        }
    }
    let mut seen = std::collections::HashSet::new();
    out.retain(|a| seen.insert(a.clone()));
    Ok(out)
}

fn insert(
    tx: &Connection,
    agents: &[String],
    kind: &str,
    task: Option<i64>,
    ref_url: Option<&str>,
) -> Result<usize> {
    debug_assert!(KINDS.contains(&kind), "unknown wake kind {kind}");
    let at = db::now();
    let mut n = 0;
    for a in agents {
        tx.execute(
            "INSERT INTO wakes (agent, kind, task_id, ref_url, at) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![a, kind, task, ref_url, at],
        )?;
        n += 1;
    }
    Ok(n)
}

/// Records an event that is not addressed, in the transaction of the write that causes it.
/// Returns the number of wakes recorded. The author of the write is never woken.
pub fn record(
    tx: &Connection,
    kind: &str,
    task: Option<i64>,
    ref_url: Option<&str>,
    author: &str,
) -> Result<usize> {
    let to = targets(tx, residents::get(), kind, task, ref_url, author)?;
    insert(tx, &to, kind, task, ref_url)
}

/// Records an event addressed to `to` (the author of a question or of a to-do), when `to` is a
/// resident or the skipper of an open epic. No subscription is needed.
pub fn record_to(
    tx: &Connection,
    kind: &str,
    task: Option<i64>,
    ref_url: Option<&str>,
    to: &str,
    author: &str,
) -> Result<usize> {
    let reg = residents::get();
    let to: Vec<String> = addressee(tx, reg, to)?
        .into_iter()
        .filter(|a| !is_author(reg, a, author))
        .collect();
    insert(tx, &to, kind, task, ref_url)
}

/// Records the `scheduled` wake of the schedule `schedule` for `agent` (a resident id or
/// `skipper-<id>`, with the epic as its task), in an open transaction. The routing and the mode
/// of the epic do not apply: a schedule is an ask. `model`: the name that the schedule carries, kept
/// here because a one-shot schedule leaves when it fires. Returns the id of the wake.
pub fn record_scheduled(
    tx: &Connection,
    agent: &str,
    task: Option<i64>,
    schedule: i64,
    model: Option<&str>,
    at: &str,
) -> Result<i64> {
    tx.execute(
        "INSERT INTO wakes (agent, kind, task_id, at, schedule_id, model) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![agent, SCHEDULED, task, at, schedule, model],
    )?;
    Ok(tx.last_insert_rowid())
}

/// The pending wake of the schedule `schedule`, if any.
pub fn pending_of_schedule(conn: &Connection, schedule: i64) -> Result<Option<i64>> {
    Ok(conn
        .query_row(
            "SELECT id FROM wakes WHERE state = 'pending' AND schedule_id = ?1 ORDER BY id LIMIT 1",
            [schedule],
            |r| r.get(0),
        )
        .optional()?)
}

/// Pending wakes, the oldest first.
pub fn pending(conn: &Connection) -> Result<Vec<Wake>> {
    let mut stmt = conn.prepare(&format!(
        "{WAKE_SELECT} WHERE state = 'pending' ORDER BY at, id"
    ))?;
    let rows = stmt.query_map([], Wake::from_row)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// `csb wakes` as text: one line per pending wake.
pub fn text(list: &[Wake]) -> String {
    if list.is_empty() {
        return "no pending wake\n".into();
    }
    let mut out = String::new();
    for w in list {
        let what = match (w.task_id, &w.ref_url) {
            (Some(t), Some(u)) => format!("#{t} {u}"),
            (Some(t), None) => format!("#{t}"),
            (None, Some(u)) => u.clone(),
            (None, None) => "-".into(),
        };
        out.push_str(&format!("{}\t{}\t{}\t{what}\n", w.at, w.agent, w.kind));
    }
    out
}

fn fmt_time(t: DateTime<Utc>) -> String {
    t.format("%Y-%m-%dT%H:%M:%SZ").to_string()
}

/// Start of the last pass of an agent: a resident by its id or its routine, a skipper by
/// `skipper-<id>`. With `seen`, only a pass that read the board: not one that the engine ended
/// `failed` with no published pass.
fn last_pass_at(conn: &Connection, agent: &str, seen: bool) -> Result<Option<String>> {
    let mut names = vec![agent.to_string()];
    if let Some(r) = residents::get().resident(agent) {
        names.push(r.routine_name().to_string());
    }
    let mut last: Option<String> = None;
    for n in names {
        let at = if seen {
            db::last_seen_at(conn, &n)?
        } else {
            db::last_session_at(conn, &n)?
        };
        if let Some(at) = at {
            if last.as_ref().is_none_or(|l| at > *l) {
                last = Some(at);
            }
        }
    }
    Ok(last)
}

/// The wakes left out by the tick that started at `tick_at`, each with its reason.
fn drop_wakes(conn: &mut Connection, dropped: &[(i64, &str)], tick_at: &str) -> Result<()> {
    if dropped.is_empty() {
        return Ok(());
    }
    db::write(conn, |tx| {
        for (id, why) in dropped {
            tx.execute(
                "UPDATE wakes SET state = 'dropped', tick_at = ?2, reason = ?3 \
                 WHERE id = ?1 AND state = 'pending'",
                params![id, tick_at, why],
            )?;
        }
        Ok(())
    })
}

/// A reason cut at `REASON_MAX` characters.
fn cut_reason(why: &str) -> String {
    why.chars().take(REASON_MAX).collect()
}

/// Writes `why` on the pending wakes whose stored reason differs (a failed launch). Writes nothing
/// when every reason is already this one: a launch that fails the same way at each tick changes
/// the database once.
pub fn note_failure(conn: &mut Connection, ids: &[i64], why: &str) -> Result<()> {
    let why = cut_reason(why);
    let mut changed = Vec::new();
    for id in ids {
        let stored: Option<String> = conn
            .query_row(
                "SELECT reason FROM wakes WHERE id = ?1 AND state = 'pending'",
                [id],
                |r| r.get(0),
            )
            .optional()?;
        if stored.is_some_and(|s| s != why) {
            changed.push(*id);
        }
    }
    if changed.is_empty() {
        return Ok(());
    }
    db::write(conn, |tx| {
        for id in &changed {
            tx.execute(
                "UPDATE wakes SET reason = ?2 WHERE id = ?1 AND state = 'pending'",
                params![id, why],
            )?;
        }
        Ok(())
    })
}

/// True when the task of an asked wake is still `in-review` with a GitHub PR URL.
fn still_in_review(conn: &Connection, w: &Wake) -> Result<bool> {
    let Some(t) = w.task_id.map(|t| db::get(conn, t)).transpose()?.flatten() else {
        return Ok(false);
    };
    Ok(t.state == "in-review" && canonical_pr(&t).is_some())
}

/// The PR URL of a task when it is a canonical GitHub PR URL.
fn canonical_pr(t: &db::Task) -> Option<String> {
    t.pr_url
        .clone()
        .filter(|u| agents::find_pr_url(u).as_deref() == Some(u.as_str()))
}

/// A wake delivered this many times to sessions that the engine ended `failed` is dropped.
const MAX_ATTEMPTS: i64 = 2;

/// Step 5 of the tick: drops the pending wakes delivered twice to sessions without a pass, those older
/// than 3 days, those whose blocker is gone (`blocker_gone`), and those older than the start of the last pass of their agent that read the board
/// (that pass saw the event; a pass that the engine ended `failed` does not count, nor a pass that
/// ran while the checks of its PR kept the wake: `may_wait_for_checks`). The dates have a
/// precision of one second: an event of the same second as the start of the pass counts as seen
/// (an epic created from the page, then its skipper launched at once). Deletes the
/// delivered and dropped wakes older than 7 days. Returns one line per dropped agent.
fn drop_stale(conn: &mut Connection, now: DateTime<Utc>, dry: bool) -> Result<Vec<String>> {
    let expiry = fmt_time(now - chrono::Duration::days(EXPIRY_DAYS));
    let mut lines = Vec::new();
    let mut ids: Vec<(i64, &str)> = Vec::new();
    let mut seen: Vec<(String, usize, &str)> = Vec::new();
    let list = pending(conn)?;
    for w in &list {
        let why = if w.attempts >= MAX_ATTEMPTS {
            Some("delivered twice to sessions without a pass")
        } else if w.at < expiry {
            Some("older than 3 days")
        } else if is_asked(&w.kind) {
            // A pass does not read a request: never "already seen".
            (!still_in_review(conn, w)?).then_some(NOT_IN_REVIEW)
        } else if w.kind == SCHEDULED {
            // A schedule asks a pass of its own: a pass of an event does not answer it.
            None
        } else if blocker_gone(conn, w)? {
            Some("no longer true on the PR")
        } else if last_pass_at(conn, &w.agent, true)?.is_some_and(|p| w.at <= p)
            && !may_wait_for_checks(conn, w)?
        {
            Some("already seen by a later pass")
        } else {
            None
        };
        if let Some(why) = why {
            ids.push((w.id, why));
            match seen.iter_mut().find(|(a, _, y)| *a == w.agent && *y == why) {
                Some(s) => s.1 += 1,
                None => seen.push((w.agent.clone(), 1, why)),
            }
        }
    }
    let verb = if dry { "would drop" } else { "dropped" };
    for (agent, n, why) in seen {
        lines.push(format!("{verb} {} of {agent}: {why}", events_word(n)));
    }
    if !dry {
        drop_wakes(conn, &ids, &fmt_time(now))?;
        let old = fmt_time(now - chrono::Duration::days(KEEP_DAYS));
        db::write(conn, |tx| {
            tx.execute(
                "DELETE FROM wakes WHERE state <> 'pending' AND at < ?1",
                [&old],
            )?;
            Ok(())
        })?;
    }
    Ok(lines)
}

/// True for a `pr-checks-failed` or `pr-conflict` wake whose PR no longer carries the blocker in the
/// snapshot, which the watch refreshed earlier in the same tick. Checks that fail again record a
/// new event. False without a snapshot of the PR.
fn blocker_gone(conn: &Connection, w: &Wake) -> Result<bool> {
    if !["pr-checks-failed", "pr-conflict"].contains(&w.kind.as_str()) {
        return Ok(false);
    }
    let Some((key, _, checks)) = snapshot_pr(conn, w)? else {
        return Ok(false);
    };
    if w.kind == "pr-checks-failed" {
        return Ok(checks != "failed");
    }
    Ok(conn.query_row(
        "SELECT conflict = 0 FROM prs WHERE pr_key = ?1",
        [&key],
        |r| r.get(0),
    )?)
}

/// A wake that the checks may have kept while a later pass ran: its agent waits for the checks
/// and it names a PR of the snapshot. That pass did not receive it, so it does not count as seen;
/// the 3-day expiry still applies.
fn may_wait_for_checks(conn: &Connection, w: &Wake) -> Result<bool> {
    Ok(waits_for_checks(&w.agent) && snapshot_pr(conn, w)?.is_some())
}

fn events_word(n: usize) -> String {
    if n == 1 {
        "1 event".into()
    } else {
        format!("{n} events")
    }
}

/// The PR of a wake in the snapshot: the PR that it names (`ref_url`) when the snapshot knows it,
/// else the PR of its task. Returns the key of the PR, its state and its checks.
fn snapshot_pr(conn: &Connection, w: &Wake) -> Result<Option<(String, String, String)>> {
    let read = |url: &str| -> Result<Option<(String, String, String)>> {
        let key = crate::repos::pr_key(url).unwrap_or_else(|| url.trim().to_string());
        Ok(conn
            .query_row(
                "SELECT pr_key, state, checks FROM prs WHERE pr_key = ?1",
                [&key],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?)
    };
    if let Some(found) = w.ref_url.as_deref().map(read).transpose()?.flatten() {
        return Ok(Some(found));
    }
    match w.task_id.map(|t| db::get(conn, t)).transpose()?.flatten() {
        Some(t) => Ok(t.pr_url.as_deref().map(read).transpose()?.flatten()),
        None => Ok(None),
    }
}

/// True when the agent is a resident with `wake_after_checks`.
fn waits_for_checks(agent: &str) -> bool {
    residents::get()
        .resident(agent)
        .is_some_and(|r| r.wake_after_checks)
}

/// The PR for which the tick keeps a wake (design D3 of `wakes-after-checks`): the agent waits for
/// the checks, the wake has a PR that the snapshot shows open with its checks `pending`, and the
/// wake is younger than `checks_wait_min` minutes, and the operator did not lift it. Computed at each tick; nothing is written.
fn kept_for(
    conn: &Connection,
    w: &Wake,
    now: DateTime<Utc>,
    wait_min: i64,
) -> Result<Option<String>> {
    if w.skip_checks
        || is_asked(&w.kind)
        || !waits_for_checks(&w.agent)
        || w.at <= fmt_time(now - chrono::Duration::minutes(wait_min))
    {
        return Ok(None);
    }
    Ok(snapshot_pr(conn, w)?
        .filter(|(_, state, checks)| state == "open" && checks == "pending")
        .map(|(key, _, _)| key))
}

/// Kept wakes of an agent: the PR key and the number of its wakes.
type Kept = Vec<(String, usize)>;

/// Splits the wakes of an agent: the ready ones, and the kept ones by PR, in the order of their
/// first wake.
fn split_kept(
    conn: &Connection,
    wakes: Vec<Wake>,
    now: DateTime<Utc>,
    wait_min: i64,
) -> Result<(Vec<Wake>, Kept)> {
    let mut ready = Vec::new();
    let mut kept: Kept = Vec::new();
    for w in wakes {
        match kept_for(conn, &w, now, wait_min)? {
            Some(key) => match kept.iter_mut().find(|(k, _)| *k == key) {
                Some(k) => k.1 += 1,
                None => kept.push((key, 1)),
            },
            None => ready.push(w),
        }
    }
    Ok((ready, kept))
}

/// The pending wakes grouped by agent, in the order of the oldest wake of each agent.
fn by_agent(list: Vec<Wake>) -> Vec<(String, Vec<Wake>)> {
    let mut out: Vec<(String, Vec<Wake>)> = Vec::new();
    for w in list {
        match out.iter_mut().find(|(a, _)| *a == w.agent) {
            Some((_, v)) => v.push(w),
            None => out.push((w.agent.clone(), vec![w])),
        }
    }
    out
}

/// What the tick does for one agent with pending wakes.
#[derive(Debug, PartialEq, Eq)]
enum Decision {
    /// Launch one session with all its events.
    Launch,
    /// Its last pass started less than `interval_min` minutes ago.
    Wait(String),
    /// The agent no longer exists, or its epic is closed or paused: drop its wakes.
    Gone(&'static str),
}

/// `scheduled`: the wakes hold a `scheduled` wake, an ask that a manual epic also serves.
fn decide(
    conn: &Connection,
    agent: &str,
    now: DateTime<Utc>,
    interval_min: i64,
    scheduled: bool,
) -> Result<Decision> {
    if let Some(id) = db::skipper_epic(agent) {
        match db::get(conn, id)? {
            Some(e) if e.is_manual() && !e.is_closed() && !e.is_paused() && scheduled => {}
            Some(e) if e.is_manual() && !e.is_closed() => return Ok(Decision::Gone("manual epic")),
            Some(e) if e.is_epic() && epic_awake(&e) => {}
            _ => return Ok(Decision::Gone("its epic is closed, paused or gone")),
        }
    } else if residents::get().resident(agent).is_none() {
        return Ok(Decision::Gone("not a resident of the registry"));
    }
    let next = fmt_time(now - chrono::Duration::minutes(interval_min));
    match last_pass_at(conn, agent, false)? {
        Some(p) if p > next => Ok(Decision::Wait(p)),
        _ => Ok(Decision::Launch),
    }
}

/// True when the operator lifted the interval of the agent whose next session takes `ready`: one of
/// these wakes carries the flag. A flag on a kept wake alone lifts nothing.
fn lifted(ready: &[Wake]) -> bool {
    ready.iter().any(|w| w.skip_interval)
}

/// Launches the session of a woken agent: a resident with `launch_events`, a skipper with
/// `launch_skipper` and the list of the kinds as its reason. `wakes` has the oldest first: the most
/// recent one that names a model gives it to the session.
fn launch(
    paths: &Paths,
    cfg: &Config,
    conn: &mut Connection,
    agent: &str,
    wakes: &[Wake],
    author: &str,
) -> Result<agents::Launched> {
    let mut kinds: Vec<&str> = Vec::new();
    for w in wakes {
        if !kinds.contains(&w.kind.as_str()) {
            kinds.push(&w.kind);
        }
    }
    let model = wakes.iter().rev().find_map(|w| w.model.as_deref());
    if let Some(epic) = db::skipper_epic(agent) {
        let reason = format!("events: {}", kinds.join(", "));
        return agents::launch_skipper(paths, cfg, conn, epic, &reason, model, author);
    }
    let resident = residents::get()
        .resident(agent)
        .ok_or_else(|| AppError::not_found(format!("no resident: {agent}")))?;
    let lines: Vec<String> = wakes.iter().map(Wake::data_line).collect();
    agents::launch_events(
        paths,
        cfg,
        conn,
        resident,
        &lines.join("\n"),
        wakes.len(),
        model,
        author,
    )
}

/// Marks the wakes `ids` delivered to `session` by the tick that started at `tick_at`. The session
/// uses up the lifted interval: every pending wake of the agent loses the flag, so a wake that a
/// failed session gives back waits for the interval again. A delivered wake also loses the lift of
/// its checks; the wakes left pending keep theirs.
pub fn deliver(conn: &mut Connection, ids: &[i64], session: &str, tick_at: &str) -> Result<()> {
    db::write(conn, |tx| {
        for id in ids {
            tx.execute(
                "UPDATE wakes SET skip_interval = 0 WHERE state = 'pending' AND skip_interval = 1 \
                 AND agent = (SELECT agent FROM wakes WHERE id = ?1)",
                [id],
            )?;
            tx.execute(
                "UPDATE wakes SET state = 'delivered', session = ?1, delivered_at = ?2, \
                 tick_at = ?2, reason = '', skip_checks = 0 WHERE id = ?3 AND state = 'pending'",
                params![session, tick_at, id],
            )?;
        }
        Ok(())
    })
}

/// The asked wakes of `wakes` that a lock on their task or its PR keeps out of the session.
fn under_lock(conn: &Connection, wakes: Vec<Wake>) -> Result<(Vec<Wake>, usize)> {
    let mut ready = Vec::new();
    let mut locked = 0;
    for w in wakes {
        if is_asked(&w.kind) && task_locked(conn, w.task_id)? {
            locked += 1;
        } else {
            ready.push(w);
        }
    }
    Ok((ready, locked))
}

/// True when a held lock covers the task or its PR.
fn task_locked(conn: &Connection, task: Option<i64>) -> Result<bool> {
    match task {
        Some(t) => Ok(!db::locks_for(conn, &t.to_string())?.is_empty()),
        None => Ok(false),
    }
}

/// Step 6 of the tick: one session per agent with pending wakes, in the order of the oldest wake.
/// The wakes kept for the checks of their PR stay pending and start nothing; the session of the
/// agent gets the other wakes only.
fn dispatch(
    paths: &Paths,
    cfg: &Config,
    conn: &mut Connection,
    author: &str,
    now: DateTime<Utc>,
    dry: bool,
    held: bool,
) -> Result<(Vec<String>, bool)> {
    let mut lines = Vec::new();
    let mut failed = false;
    let list: Vec<Wake> = pending(conn)?
        .into_iter()
        .filter(|w| w.agent != REVIEW_ROLE)
        .collect();
    for (agent, all) in by_agent(list) {
        let (wakes, kept) = split_kept(conn, all, now, cfg.wake.checks_wait_min)?;
        for (key, k) in kept {
            lines.push(format!(
                "{agent}: keeps {} for {key}: checks running",
                events_word(k)
            ));
        }
        let (wakes, locked) = under_lock(conn, wakes)?;
        if locked > 0 {
            lines.push(format!(
                "{agent}: keeps {}: lock on the task or its PR",
                events_word(locked)
            ));
        }
        if wakes.is_empty() {
            continue;
        }
        let n = events_word(wakes.len());
        if held {
            lines.push(format!("wake kept: {agent}: login outage ({n})"));
            continue;
        }
        let scheduled = wakes.iter().any(|w| w.kind == SCHEDULED);
        let interval = if lifted(&wakes) {
            0
        } else {
            cfg.wake.interval_min
        };
        match decide(conn, &agent, now, interval, scheduled)? {
            Decision::Gone(why) => {
                if dry {
                    lines.push(format!("would drop {n} of {agent}: {why}"));
                } else {
                    let ids: Vec<(i64, &str)> = wakes.iter().map(|w| (w.id, why)).collect();
                    drop_wakes(conn, &ids, &fmt_time(now))?;
                    lines.push(format!("dropped {n} of {agent}: {why}"));
                }
            }
            // The lock of the agent is read before a launch: a running agent costs no prompt.
            _ if agent_running(conn, &agent)? => {
                lines.push(format!("wake kept: {agent} is running ({n})"));
            }
            Decision::Wait(at) => lines.push(format!(
                "wake kept: {agent} passed at {at}, interval {} min ({n})",
                cfg.wake.interval_min
            )),
            Decision::Launch if dry => lines.push(format!("would wake {agent} ({n})")),
            Decision::Launch => match launch(paths, cfg, conn, &agent, &wakes, author) {
                Ok(out) => {
                    let session = out.session_id.unwrap_or_default();
                    let ids: Vec<i64> = wakes.iter().map(|w| w.id).collect();
                    deliver(conn, &ids, &session, &fmt_time(now))?;
                    lines.push(format!("woke {agent} ({n}): session {session}"));
                }
                Err(e) if e.code == EXIT_LOCKED => {
                    lines.push(format!("wake kept: {agent} is running"));
                }
                Err(e) => {
                    failed = true;
                    let ids: Vec<i64> = wakes.iter().map(|w| w.id).collect();
                    note_failure(conn, &ids, &format!("launch failed: {e}"))?;
                    lines.push(format!("wake failed: {agent} ({n}): {e}"));
                }
            },
        }
    }
    Ok((lines, failed))
}

/// Step 2 of the tick: the login check of the harness, which opens or lifts the outage of
/// `login`. A failed check fails the step. `dry`: reads the open outage, runs nothing.
fn login_step(
    paths: &Paths,
    conn: &mut Connection,
    author: &str,
    dry: bool,
) -> Result<(Vec<String>, bool)> {
    if dry {
        return Ok((Vec::new(), false));
    }
    Ok(match login::refresh(paths, conn, author)? {
        Some(LoginCheck::Failed(why)) => (vec![format!("login check failed: {why}")], true),
        _ => (Vec::new(), false),
    })
}

/// Result of a tick: one line per fact, launch and kept wake; `failed` when a step failed.
pub struct Tick {
    pub lines: Vec<String>,
    pub failed: bool,
}

/// One tick at the given time (`now` in UTC, `local` for the active hours): watch, reports,
/// pawns, reviews, drops, dispatch. A failed step does not stop the next ones.
pub fn tick_at(
    paths: &Paths,
    cfg: &Config,
    conn: &mut Connection,
    author: &str,
    now: DateTime<Utc>,
    local: NaiveDateTime,
    dry: bool,
) -> Result<Tick> {
    let mut lines = Vec::new();
    let mut failed = false;
    let mut step = |name: &str, r: Result<(Vec<String>, bool)>| match r {
        Ok((l, f)) => {
            lines.extend(l);
            failed |= f;
        }
        Err(e) => {
            lines.push(format!("{name} failed: {e}"));
            failed = true;
        }
    };
    step("watch", crate::watch::run(paths, cfg, conn, author, dry));
    step("login", login_step(paths, conn, author, dry));
    // The open outage holds every later launch of the tick: reports, pawns, reviews, wakes.
    let held = login::outage_open(conn)?;
    if !held {
        step(
            "held pawns",
            login::start_held(paths, cfg, conn, dry).map(|l| (l, false)),
        );
    }
    let active = cfg.wake.active(local);
    if active && held {
        step(
            "login",
            Ok((vec!["login outage: no launch in this tick".into()], false)),
        );
    }
    if active && !held {
        step(
            "reports",
            crate::reports::read_due(paths, cfg, conn, author, now, dry),
        );
        step(
            "pawns",
            crate::admiral::pawns(paths, cfg, conn, dry).map(|t| (t.lines, t.failed)),
        );
        step(
            "reviews",
            crate::reviews::step(paths, cfg, conn, author, now, dry),
        );
    }
    // The schedules fire in and outside the active hours: a wake that they record waits for the
    // hours like any wake, a collect or a job starts at once.
    step(
        "schedules",
        crate::schedules::step(paths, cfg, conn, author, now, &chrono::Local, dry),
    );
    step("drops", drop_stale(conn, now, dry).map(|l| (l, false)));
    if active {
        step("wakes", dispatch(paths, cfg, conn, author, now, dry, held));
    } else {
        let n = pending(conn)?.len();
        if n > 0 {
            lines.push(format!(
                "outside the active hours: {} pending",
                events_word(n)
            ));
        }
    }
    Ok(Tick { lines, failed })
}

/// Exclusive lock of the tick on `runs/tick.lock`, released when the file closes (end of the
/// process included). `None` when another tick holds it.
fn tick_lock(paths: &Paths) -> Result<Option<std::fs::File>> {
    std::fs::create_dir_all(paths.runs())?;
    let f = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(paths.runs().join("tick.lock"))?;
    // SAFETY: `f` is an open descriptor that we own; flock reads no memory.
    let rc = unsafe { libc::flock(f.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
    if rc == 0 {
        return Ok(Some(f));
    }
    let err = std::io::Error::last_os_error();
    if err.raw_os_error() == Some(libc::EWOULDBLOCK) {
        Ok(None)
    } else {
        Err(err.into())
    }
}

/// Writes the start time of the tick in the file it locks: one line, ISO 8601 UTC. The database is
/// not touched: the version of the page does not change at each tick.
fn write_tick_time(f: &std::fs::File, now: DateTime<Utc>) -> Result<()> {
    use std::io::{Seek, Write};
    let mut f = f;
    f.set_len(0)?;
    f.seek(std::io::SeekFrom::Start(0))?;
    f.write_all(format!("{}\n", fmt_time(now)).as_bytes())?;
    Ok(())
}

/// The start time of the last tick that was not a dry run, from `runs/tick.lock`.
pub fn last_tick(paths: &Paths) -> Option<String> {
    let text = std::fs::read_to_string(paths.runs().join("tick.lock")).ok()?;
    let at = text.trim();
    DateTime::parse_from_rfc3339(at).ok()?;
    Some(at.to_string())
}

/// What the page and the CLI say about the tick: its period, the last tick, whether it is late,
/// whether the active hours hold now. No time of the next tick.
#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
pub struct TickInfo {
    pub period_min: i64,
    pub last_at: Option<String>,
    pub late: bool,
    pub active: bool,
}

/// The tick state at `now`: late when no tick started in the last `LATE_PERIODS` periods.
pub fn tick_info(
    paths: &Paths,
    cfg: &Config,
    now: DateTime<Utc>,
    local: NaiveDateTime,
) -> TickInfo {
    let last_at = last_tick(paths);
    let window = chrono::Duration::minutes(TICK_PERIOD_MIN * LATE_PERIODS);
    let late = last_at
        .as_deref()
        .and_then(|a| DateTime::parse_from_rfc3339(a).ok())
        .is_none_or(|t| now - t.with_timezone(&Utc) > window);
    TickInfo {
        period_min: TICK_PERIOD_MIN,
        last_at,
        late,
        active: cfg.wake.active(local),
    }
}

/// `csb tick [--dry-run]`: code 3 when another tick runs, 2 when a step failed.
pub fn run(
    paths: &Paths,
    cfg: &Config,
    author: &str,
    dry: bool,
    now: Option<DateTime<Utc>>,
) -> Result<u8> {
    let now = now.unwrap_or_else(Utc::now);
    let _lock = if dry {
        None
    } else {
        match tick_lock(paths)? {
            Some(l) => {
                write_tick_time(&l, now)?;
                Some(l)
            }
            None => {
                return Err(AppError {
                    code: EXIT_LOCKED,
                    message: "another tick is running (runs/tick.lock): nothing done".into(),
                })
            }
        }
    };
    let mut conn = db::open(&paths.db())?;
    let local = now.with_timezone(&chrono::Local).naive_local();
    let t = tick_at(paths, cfg, &mut conn, author, now, local, dry)?;
    for l in &t.lines {
        println!("{l}");
    }
    Ok(if t.failed { crate::EXIT_USAGE } else { 0 })
}

/// A pass that the operator or the owner of a task asks on the PR of the task.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pass {
    /// A session of the resident whose `pr_pass` is `unblock`.
    Unblock,
    /// A review pawn on the head sha, launched by the tick step "reviews".
    Review,
}

impl Pass {
    /// The values of `--pass`, also the kinds of the task events of a request.
    pub const NAMES: [&'static str; 2] = ["unblock", "review"];

    pub fn parse(value: &str) -> Result<Pass> {
        crate::one_of("--pass", value, &Self::NAMES)?;
        Ok(if value == "review" {
            Pass::Review
        } else {
            Pass::Unblock
        })
    }

    /// The name of the pass: the kind of its task event.
    pub fn name(self) -> &'static str {
        match self {
            Pass::Unblock => "unblock",
            Pass::Review => "review",
        }
    }

    /// The kind of its wake.
    pub fn kind(self) -> &'static str {
        match self {
            Pass::Unblock => UNBLOCK_ASKED,
            Pass::Review => REVIEW_ASKED,
        }
    }

    fn of_kind(kind: &str) -> Option<Pass> {
        match kind {
            UNBLOCK_ASKED => Some(Pass::Unblock),
            REVIEW_ASKED => Some(Pass::Review),
            _ => None,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Pass::Unblock => "Unblock",
            Pass::Review => "Review",
        }
    }
}

/// The answer of a request: the id of the pending wake, and false when it was already queued.
#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
pub struct Asked {
    pub wake_id: i64,
    pub queued: bool,
}

/// The agent and the PR URL of a request on the task `t`: code 2 for an epic, a task out of
/// review or without a GitHub PR URL, a review on a repo without a review profile or on a PR that
/// the watch does not know; code 1 without the `unblock` resident.
fn asked_target(conn: &Connection, t: &db::Task, pass: Pass) -> Result<(String, String)> {
    if t.is_epic() {
        return Err(AppError::usage(format!(
            "task {} is an epic: its PRs are on its subtasks",
            t.id
        )));
    }
    if t.state != "in-review" {
        return Err(AppError::usage(format!(
            "task {} is not in review ({})",
            t.id, t.state
        )));
    }
    let pr = canonical_pr(t).ok_or_else(|| {
        AppError::usage(format!(
            "task {} has no GitHub PR URL (https://github.com/<o>/<r>/pull/<n>)",
            t.id
        ))
    })?;
    match pass {
        Pass::Unblock => {
            let r = residents::get().pr_pass(pass.name()).ok_or_else(|| {
                AppError::not_found(format!(
                    "no resident in the registry for unblock (field pr_pass of {})",
                    residents::FILE
                ))
            })?;
            Ok((r.id.clone(), pr))
        }
        Pass::Review => {
            crate::reviews::asked_target(conn, t)?;
            Ok((REVIEW_ROLE.to_string(), pr))
        }
    }
}

/// Who may ask a pass on the task `t`: the operator, the skipper of its epic for a subtask (the
/// guard of the epics), an `arbiter` resident for a task outside an epic. Code 2 otherwise, with
/// the owner named.
fn check_owner(conn: &Connection, t: &db::Task, author: &str) -> Result<()> {
    if db::is_operator(author) {
        return Ok(());
    }
    if db::epic_of(conn, t)?.is_some() {
        return db::check_epic_writer(conn, t, author, db::Write::Update);
    }
    let reg = residents::get();
    if reg.by_agent(author).is_some_and(|r| r.arbiter) {
        return Ok(());
    }
    let owners: Vec<&str> = reg
        .residents
        .iter()
        .filter(|r| r.arbiter)
        .map(|r| r.id.as_str())
        .collect();
    Err(AppError::usage(format!(
        "{author} does not ask a pass on task {}: only the operator and the owner of the task do, \
         an arbiter ({}). Leave a comment instead: csb event {} --kind comment --body \"…\".",
        t.id,
        if owners.is_empty() {
            "none in the registry".to_string()
        } else {
            owners.join(", ")
        },
        t.id
    )))
}

/// A request on the PR of the task `task` (👊, 👅, `csb wakes ask`): one pending wake of the asked
/// kind, for the `unblock` resident or the role `review`, and one task event signed by `author`.
/// A pending request of the same kind on the task records nothing and answers its id. Launches
/// nothing.
pub fn ask(conn: &mut Connection, task: i64, pass: Pass, author: &str) -> Result<Asked> {
    let t = db::get(conn, task)?
        .ok_or_else(|| AppError::not_found(format!("task not found: {task}")))?;
    let (agent, pr) = asked_target(conn, &t, pass)?;
    check_owner(conn, &t, author)?;
    db::write(conn, |tx| {
        let queued: Option<i64> = tx
            .query_row(
                "SELECT id FROM wakes WHERE state = 'pending' AND kind = ?1 AND task_id = ?2 \
                 ORDER BY id LIMIT 1",
                params![pass.kind(), t.id],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(id) = queued {
            return Ok(Asked {
                wake_id: id,
                queued: false,
            });
        }
        tx.execute(
            "INSERT INTO wakes (agent, kind, task_id, ref_url, at) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![agent, pass.kind(), t.id, pr, db::now()],
        )?;
        let id = tx.last_insert_rowid();
        let body = format!("{} asked: queued.", pass.label());
        db::add_event(tx, t.id, pass.name(), &body, author, None, None)?;
        db::touch(tx, t.id)?;
        Ok(Asked {
            wake_id: id,
            queued: true,
        })
    })
}

/// Cancels a pending request: deletes the wake (no tick dropped it, so it belongs to no bulk) and
/// adds an event to its task. Code 1 for an unknown id, code 2 for a fact or a wake that is no
/// longer pending.
pub fn cancel(conn: &mut Connection, id: i64, author: &str) -> Result<Option<i64>> {
    db::write(conn, |tx| {
        let w = tx
            .query_row(
                &format!("{WAKE_SELECT} WHERE id = ?1"),
                [id],
                Wake::from_row,
            )
            .optional()?
            .ok_or_else(|| AppError::not_found(format!("wake not found: {id}")))?;
        let Some(pass) = Pass::of_kind(&w.kind) else {
            return Err(AppError::usage(format!(
                "wake {id} is a {} event, not a request: only {} wakes are cancelled",
                w.kind,
                ASKED.join(" and ")
            )));
        };
        if w.state != "pending" {
            return Err(AppError::usage(format!(
                "wake {id} is no longer pending ({})",
                w.state
            )));
        }
        tx.execute("DELETE FROM wakes WHERE id = ?1", [id])?;
        if let Some(t) = w.task_id {
            if db::get(tx, t)?.is_some() {
                let body = format!("{} request cancelled from the board.", pass.label());
                db::add_event(tx, t, pass.name(), &body, author, None, None)?;
                db::touch(tx, t)?;
            }
        }
        Ok(w.task_id)
    })
}

/// The pending wake `id` whose hold the operator lifts. Code 1 for an unknown id, code 2 for a wake
/// that is no longer pending or a `review-asked` wake, which has no interval and no checks.
fn liftable(tx: &Connection, id: i64) -> Result<Wake> {
    let w = tx
        .query_row(
            &format!("{WAKE_SELECT} WHERE id = ?1"),
            [id],
            Wake::from_row,
        )
        .optional()?
        .ok_or_else(|| AppError::not_found(format!("wake not found: {id}")))?;
    if w.state != "pending" {
        return Err(AppError::usage(format!(
            "wake {id} is no longer pending ({})",
            w.state
        )));
    }
    if w.kind == REVIEW_ASKED {
        return Err(AppError::usage(format!(
            "wake {id} is a {REVIEW_ASKED} request: a review waits for no interval and no checks"
        )));
    }
    Ok(w)
}

/// Lifts the interval of the agent of the pending wake `id` for its next session: sets the flag on
/// every pending wake of this agent, and answers the agent. Launches nothing. Refusals: `liftable`.
/// The page only: no command, so an agent cannot lift its own limit.
pub fn skip_interval(conn: &mut Connection, id: i64) -> Result<String> {
    db::write(conn, |tx| {
        let w = liftable(tx, id)?;
        tx.execute(
            "UPDATE wakes SET skip_interval = 1 WHERE state = 'pending' AND agent = ?1 \
             AND skip_interval = 0",
            [&w.agent],
        )?;
        Ok(w.agent)
    })
}

/// Lifts the wait for the checks of the PR of the pending wake `id`: sets the flag on the pending
/// wakes of its agent on this PR, and answers the agent. Launches nothing. Refusals: `liftable`,
/// and code 2 for a wake without a PR of the snapshot. The page only, like `skip_interval`.
pub fn skip_checks(conn: &mut Connection, id: i64) -> Result<String> {
    db::write(conn, |tx| {
        let w = liftable(tx, id)?;
        let Some((pr, _, _)) = snapshot_pr(tx, &w)? else {
            return Err(AppError::usage(format!(
                "wake {id} has no PR that the watch knows: it waits for no checks"
            )));
        };
        for x in pending(tx)? {
            if x.agent == w.agent
                && !x.skip_checks
                && snapshot_pr(tx, &x)?.is_some_and(|(key, _, _)| key == pr)
            {
                tx.execute("UPDATE wakes SET skip_checks = 1 WHERE id = ?1", [x.id])?;
            }
        }
        Ok(w.agent)
    })
}

/// The pending `review-asked` wakes, the oldest first: the tick step "reviews" serves them.
pub fn asked_reviews(conn: &Connection) -> Result<Vec<Wake>> {
    let mut stmt = conn.prepare(&format!(
        "{WAKE_SELECT} WHERE state = 'pending' AND kind = ?1 ORDER BY at, id"
    ))?;
    let rows = stmt.query_map([REVIEW_ASKED], Wake::from_row)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// A pending wake and why the next tick would keep it: `hours`, `running`, `interval`, `lock`,
/// `reviews`, `checks`, or empty. Computed at the read, never stored, with no time.
#[derive(Serialize, Clone, Debug)]
pub struct Held {
    #[serde(flatten)]
    pub wake: Wake,
    pub hold: &'static str,
}

/// True when the lock of the agent is taken: `pass:<routine>` of a resident, the lock of the epic
/// of a skipper.
fn agent_running(conn: &Connection, agent: &str) -> Result<bool> {
    if let Some(epic) = db::skipper_epic(agent) {
        return db::lock_held(conn, &agents::epic_lock_key(epic));
    }
    match residents::get().resident(agent) {
        Some(r) => db::lock_held(conn, &agents::pass_lock_key(r.routine_name())),
        None => Ok(false),
    }
}

/// The pending wakes with their hold, grouped by agent in the order of the oldest wake of each
/// agent, as the tick takes them. The tests of the tick, in the order of the spec: no write.
pub fn holds(
    conn: &Connection,
    cfg: &Config,
    now: DateTime<Utc>,
    local: NaiveDateTime,
) -> Result<Vec<Held>> {
    let active = cfg.wake.active(local);
    let held = login::outage_open(conn)?;
    let next = fmt_time(now - chrono::Duration::minutes(cfg.wake.interval_min));
    let mut out = Vec::new();
    for (agent, wakes) in by_agent(pending(conn)?) {
        let review = agent == REVIEW_ROLE;
        let (running, interval) = if !active || review {
            (false, false)
        } else {
            (
                agent_running(conn, &agent)?,
                last_pass_at(conn, &agent, false)?.is_some_and(|p| p > next),
            )
        };
        // The wakes that the next session would take, as in `dispatch`.
        let lift = if interval {
            let (ready, _) = split_kept(conn, wakes.clone(), now, cfg.wake.checks_wait_min)?;
            lifted(&under_lock(conn, ready)?.0)
        } else {
            false
        };
        for w in wakes {
            let hold = if !active {
                "hours"
            } else if held {
                "login"
            } else if review {
                if task_locked(conn, w.task_id)? {
                    "lock"
                } else if crate::reviews::busy_for(conn, cfg, w.ref_url.as_deref())? {
                    "reviews"
                } else {
                    ""
                }
            } else if running {
                "running"
            } else if interval && !lift && !w.skip_interval {
                // A wake with the flag that a lock or its checks keep says so below.
                "interval"
            } else if is_asked(&w.kind) && task_locked(conn, w.task_id)? {
                "lock"
            } else if kept_for(conn, &w, now, cfg.wake.checks_wait_min)?.is_some() {
                "checks"
            } else {
                ""
            };
            out.push(Held { wake: w, hold });
        }
    }
    Ok(out)
}

/// The delivered wakes whose session still works: its pass has no outcome and its agent still holds
/// its lock (a session killed without an end leaves its pass open). Without the scheduled passes,
/// which name no PR, and without the reviews, whose state is in `reviews`.
pub fn at_work(conn: &Connection) -> Result<Vec<Wake>> {
    let list: Vec<Wake> = {
        let mut stmt = conn.prepare(&format!(
            "{WAKE_SELECT} WHERE state = 'delivered' AND kind <> ?1 AND agent <> ?2 \
             AND session IN (SELECT p.session FROM passes p WHERE p.outcome IS NULL) \
             ORDER BY at, id"
        ))?;
        let rows = stmt.query_map([SCHEDULED, REVIEW_ROLE], Wake::from_row)?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    let mut out = Vec::new();
    for w in list {
        if agent_running(conn, &w.agent)? {
            out.push(w);
        }
    }
    Ok(out)
}

/// The state of the crew, the first that applies: `asleep`, `off`, `awake`, `held` or `idle`. No
/// time in it: the version of `/api/board` follows it (`Crew::tag`).
#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
pub struct Crew {
    pub state: &'static str,
    /// Why, in one closed word: `tick`, `hours`, `running`, `login`, `slots`, `wakes`, or empty.
    pub reason: &'static str,
    /// Keys of the held locks when the state is `awake`: who runs.
    pub running: Vec<String>,
    /// Distinct holds of the pending wakes when the reason is `wakes`.
    pub holds: Vec<&'static str>,
}

impl Crew {
    fn new(state: &'static str, reason: &'static str) -> Crew {
        Crew {
            state,
            reason,
            running: Vec::new(),
            holds: Vec::new(),
        }
    }

    /// The part of the version of the board, made of closed words and one count (it goes in an
    /// ETag). The count is enough for `running`: between two writes, a lock can only expire.
    pub fn tag(&self) -> String {
        format!(
            "{}.{}.{}.{}",
            self.state,
            self.reason,
            self.running.len(),
            self.holds.join(".")
        )
    }
}

/// True when a `ready` task waits for a pawn that needs a PR slot: a simple task without a PR that
/// is not forbidden. A subtask of an epic takes no slot into account (`agents::check_slots`).
fn pawn_waits(conn: &Connection) -> Result<bool> {
    Ok(conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM tasks WHERE state = 'ready' AND parent_id IS NULL \
         AND agent <> ?1 AND complexity <> 'forbidden' AND trim(coalesce(pr_url, '')) = '')",
        [db::SKIPPER],
        |r| r.get(0),
    )?)
}

/// The state of the crew at `now` (`local` for the active hours). `held`: the result of `holds` at
/// the same time. Runs at each poll of the page: one file and a few small queries, no process, no
/// write.
pub fn crew(
    paths: &Paths,
    cfg: &Config,
    conn: &Connection,
    now: DateTime<Utc>,
    local: NaiveDateTime,
    held: &[Held],
) -> Result<Crew> {
    let tick = tick_info(paths, cfg, now, local);
    if tick.late {
        return Ok(Crew::new("asleep", "tick"));
    }
    if !tick.active {
        return Ok(Crew::new("off", "hours"));
    }
    let running = db::held_keys(conn, &fmt_time(now))?;
    if !running.is_empty() {
        return Ok(Crew {
            running,
            ..Crew::new("awake", "running")
        });
    }
    if login::outage_open(conn)? {
        return Ok(Crew::new("held", "login"));
    }
    if db::slots(conn, cfg.open_prs_max)?.full() && pawn_waits(conn)? {
        return Ok(Crew::new("held", "slots"));
    }
    let mut words: Vec<&'static str> = Vec::new();
    for h in held {
        if h.hold.is_empty() {
            // The next tick delivers it: nothing is held back.
            return Ok(Crew::new("idle", ""));
        }
        if !words.contains(&h.hold) {
            words.push(h.hold);
        }
    }
    if words.is_empty() {
        return Ok(Crew::new("idle", ""));
    }
    Ok(Crew {
        holds: words,
        ..Crew::new("held", "wakes")
    })
}

/// A wake of a bulk: the data of its event.
#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
pub struct BulkWake {
    pub id: i64,
    pub kind: String,
    pub task_id: Option<i64>,
    #[serde(rename = "ref")]
    pub ref_url: Option<String>,
    pub at: String,
}

/// The wakes of one agent in a bulk, with one result: `delivered` to a session (and the outcome of
/// its pass when one exists), or `dropped` with a reason.
#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
pub struct BulkAgent {
    pub agent: String,
    pub result: String,
    pub session: Option<String>,
    pub outcome: Option<String>,
    pub reason: String,
    pub wakes: Vec<BulkWake>,
}

/// A bulk: the wakes that one tick delivered or dropped, which share its start time.
#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
pub struct Bulk {
    pub tick_at: String,
    pub agents: Vec<BulkAgent>,
}

/// The bulks of the `PAST_WAKES_MAX` most recent past wakes, the most recent bulk first. The
/// limit cuts the oldest tick when it falls inside it. No table of ticks: a tick that delivered
/// and dropped nothing has no bulk.
pub fn bulks(conn: &Connection) -> Result<Vec<Bulk>> {
    let mut rows: Vec<Wake> = {
        let mut stmt = conn.prepare(&format!(
            "{WAKE_SELECT} WHERE tick_at IS NOT NULL AND state <> 'pending' \
             ORDER BY tick_at DESC, id DESC LIMIT ?1"
        ))?;
        let rows = stmt.query_map([PAST_WAKES_MAX as i64], Wake::from_row)?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    // Inside a tick, the wakes keep the order of their ids.
    rows.sort_by(|a, b| b.tick_at.cmp(&a.tick_at).then(a.id.cmp(&b.id)));
    let mut out: Vec<Bulk> = Vec::new();
    for w in rows {
        let tick_at = w.tick_at.clone().unwrap_or_default();
        if out.last().is_none_or(|b| b.tick_at != tick_at) {
            out.push(Bulk {
                tick_at,
                agents: Vec::new(),
            });
        }
        let Some(bulk) = out.last_mut() else {
            continue;
        };
        let delivered = w.state == "delivered";
        let reason = if delivered {
            String::new()
        } else {
            w.reason.clone()
        };
        let session = if delivered { w.session.clone() } else { None };
        let entry = bulk.agents.iter_mut().find(|e| {
            e.agent == w.agent && e.result == w.state && e.session == session && e.reason == reason
        });
        let one = BulkWake {
            id: w.id,
            kind: w.kind.clone(),
            task_id: w.task_id,
            ref_url: w.ref_url.clone(),
            at: w.at.clone(),
        };
        match entry {
            Some(e) => e.wakes.push(one),
            None => {
                let outcome = match &session {
                    Some(s) => conn
                        .query_row("SELECT outcome FROM passes WHERE session = ?1", [s], |r| {
                            r.get::<_, Option<String>>(0)
                        })
                        .optional()?
                        .flatten(),
                    None => None,
                };
                bulk.agents.push(BulkAgent {
                    agent: w.agent.clone(),
                    result: w.state.clone(),
                    session,
                    outcome,
                    reason,
                    wakes: vec![one],
                });
            }
        }
    }
    Ok(out)
}

/// `csb wakes --past` as text: one line per agent of a bulk, the most recent bulk first: the time
/// of the tick, the agent, the result, the session or the reason, the kinds with their count.
pub fn text_past(list: &[Bulk]) -> String {
    if list.is_empty() {
        return "no past bulk\n".into();
    }
    let mut out = String::new();
    for b in list {
        for a in &b.agents {
            let mut kinds: Vec<(&str, usize)> = Vec::new();
            for w in &a.wakes {
                match kinds.iter_mut().find(|(k, _)| *k == w.kind) {
                    Some(k) => k.1 += 1,
                    None => kinds.push((&w.kind, 1)),
                }
            }
            let kinds: Vec<String> = kinds.iter().map(|(k, n)| format!("{k} {n}")).collect();
            let what = match (&a.session, a.reason.is_empty()) {
                (Some(s), _) => format!("session {s}"),
                (None, false) => a.reason.clone(),
                (None, true) => "-".into(),
            };
            out.push_str(&format!(
                "{}\t{}\t{}\t{what}\t{}\n",
                b.tick_at,
                a.agent,
                a.result,
                kinds.join(", ")
            ));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn task(c: &mut Connection, fp: &str, author: &str) -> i64 {
        let mut f = db::Fields::default();
        f.set("fingerprint", fp);
        f.set("title", "t");
        f.set("agent", "sentinel");
        f.set("complexity", "easy");
        f.set("state", "ready");
        db::add_task(c, f, author).ok().unwrap()
    }

    fn of(c: &Connection, agent: &str) -> Vec<Wake> {
        pending(c)
            .unwrap()
            .into_iter()
            .filter(|w| w.agent == agent)
            .collect()
    }

    fn write(c: &mut Connection, f: impl FnOnce(&Connection) -> Result<usize>) -> usize {
        db::write(c, |tx| f(tx)).unwrap()
    }

    #[test]
    fn kinds_are_closed_and_unique() {
        let mut k = KINDS.to_vec();
        k.sort();
        k.dedup();
        assert_eq!(k.len(), KINDS.len());
    }

    /// "Answer from the page", "Resident without a subscription", "Author outside the crew".
    #[test]
    fn addressed_events_wake_their_author_only() {
        let mut c = db::memory();
        let t = task(&mut c, "a:1", "cli");
        let q = |c: &mut Connection, by: &str| {
            db::ask_question(
                c,
                Some(&t.to_string()),
                None,
                "Q?",
                "",
                &[],
                None,
                None,
                None,
                by,
            )
            .unwrap()
            .unwrap()
        };
        let q7 = q(&mut c, "reviewer");
        db::answer_question(&mut c, q7, None, Some("yes"), "board").unwrap();
        let w = of(&c, "reviewer");
        assert_eq!(w.len(), 1);
        assert_eq!((w[0].kind.as_str(), w[0].task_id), ("answer", Some(t)));
        let by_routine = q(&mut c, "routine-sentinel");
        db::answer_question(&mut c, by_routine, None, Some("ok"), "board").unwrap();
        assert_eq!(of(&c, "sentinel").len(), 1, "routine → resident id");
        let before = pending(&c).unwrap().len();
        let qc = q(&mut c, "cli");
        db::answer_question(&mut c, qc, None, Some("ok"), "board").unwrap();
        assert_eq!(
            pending(&c).unwrap().len(),
            before,
            "author outside the crew"
        );
    }

    #[test]
    fn a_done_todo_wakes_its_author() {
        let mut c = db::memory();
        let t = task(&mut c, "a:1", "cli");
        let id = db::todo_add(
            &mut c,
            &db::NewTodo {
                task: Some(&t.to_string()),
                ref_url: None,
                kind: "send",
                title: "Send",
                target: "",
                body: "Hello",
                wants_result: false,
                no_task: false,
                force: false,
            },
            "listener",
        )
        .unwrap()
        .unwrap();
        db::todo_done(&mut c, id, Some("sent"), "board").unwrap();
        let w = of(&c, "listener");
        assert_eq!((w.len(), w[0].kind.as_str()), (1, "todo-done"));
    }

    #[test]
    fn a_done_standalone_todo_wakes_its_author() {
        let mut c = db::memory();
        let id = db::todo_add(
            &mut c,
            &db::NewTodo {
                task: None,
                ref_url: None,
                kind: "do",
                title: "Clean",
                target: "",
                body: "git status",
                wants_result: false,
                no_task: true,
                force: false,
            },
            "listener",
        )
        .unwrap()
        .unwrap();
        db::todo_done(&mut c, id, None, "board").unwrap();
        let w = of(&c, "listener");
        assert_eq!((w.len(), w[0].kind.as_str()), (1, "todo-done"));
        assert_eq!((w[0].task_id, w[0].ref_url.as_deref()), (None, None));
    }

    fn registry_with(subs: &[(&str, &[&str], bool)]) -> Residents {
        let mut r = Residents::fixture();
        for (id, kinds, epics) in subs {
            let res = r.residents.iter_mut().find(|x| x.id == *id).unwrap();
            res.wake_on = kinds.iter().map(|k| k.to_string()).collect();
            res.wake_epics = *epics;
        }
        r
    }

    fn targets_with(
        reg: &Residents,
        c: &Connection,
        kind: &str,
        task: Option<i64>,
        author: &str,
    ) -> Vec<String> {
        routed(c, reg, kind, task, author).unwrap()
    }

    fn epic_with_kid(c: &mut Connection) -> (i64, i64) {
        let e = db::add_auto_epic(c, "E", "cli");
        db::update_task(c, &e.to_string(), state_f("ready"), "cli", None).unwrap();
        let mut f = db::Fields::default();
        f.set("fingerprint", "kid:1");
        f.set("title", "kid");
        f.set_int("parent_id", e);
        f.set("complexity", "easy");
        let k = db::add_task(c, f, "cli").ok().unwrap();
        (e, k)
    }

    fn state_f(s: &str) -> db::Fields {
        let mut f = db::Fields::default();
        f.set("state", s);
        f
    }

    /// "PR of a subtask merged", "Paused epic", "New proposal", "Nobody subscribes", "Captain
    /// proposes a task", "Skipper moves its subtask".
    #[test]
    fn routing_by_epic_subscription_and_author() {
        let mut c = db::memory();
        let (e, k) = epic_with_kid(&mut c);
        let reg = registry_with(&[("captain", &["pr-merged", "task-proposed"], false)]);
        let skipper = format!("skipper-{e}");
        assert_eq!(
            targets_with(&reg, &c, "pr-merged", Some(k), "timer"),
            std::slice::from_ref(&skipper),
            "skipper of the epic, captain without wake_epics left out"
        );
        let reg2 = registry_with(&[("captain", &["pr-merged"], true)]);
        assert_eq!(
            targets_with(&reg2, &c, "pr-merged", Some(k), "timer"),
            [skipper.clone(), "captain".to_string()]
        );
        assert!(targets_with(&reg, &c, "state", Some(k), &skipper).is_empty());
        let t = task(&mut c, "simple:1", "cli");
        assert_eq!(
            targets_with(&reg, &c, "task-proposed", Some(t), "lookout"),
            ["captain"]
        );
        assert!(targets_with(&reg, &c, "task-proposed", Some(t), "captain").is_empty());
        assert!(targets_with(&reg, &c, "task-proposed", Some(t), "captain-test").is_empty());
        assert!(targets_with(&reg, &c, "pr-thread-replied", Some(t), "timer").is_empty());
        db::pause(&mut c, &e.to_string(), "cli", None).unwrap();
        assert!(
            targets_with(&reg, &c, "pr-merged", Some(k), "timer").is_empty(),
            "paused epic"
        );
    }

    /// "New head sha under a question", "Author already subscribed".
    #[test]
    fn pr_pushed_wakes_the_author_of_an_open_question_once() {
        const PR: &str = "https://github.com/acme/app/pull/123";
        let mut c = db::memory();
        let ask = |c: &mut Connection, by: &str| {
            db::ask_question(c, None, Some(PR), "Merge?", "", &[], None, None, None, by)
                .unwrap()
                .unwrap()
        };
        let q = ask(&mut c, "reviewer");
        ask(&mut c, "cli");
        let to = |reg: &Residents, c: &Connection, kind: &str, pr: &str| {
            targets(c, reg, kind, None, Some(pr), "timer").unwrap()
        };
        let none = registry_with(&[]);
        assert_eq!(to(&none, &c, "pr-pushed", PR), ["reviewer"]);
        assert!(
            to(&none, &c, "pr-commented", PR).is_empty(),
            "pr-pushed only"
        );
        assert!(to(&none, &c, "pr-pushed", "https://github.com/acme/app/pull/9").is_empty());
        let subscribed = registry_with(&[("reviewer", &["pr-pushed"], false)]);
        assert_eq!(
            to(&subscribed, &c, "pr-pushed", PR),
            ["reviewer"],
            "one wake, not two"
        );
        assert!(
            targets(&c, &none, "pr-pushed", None, Some(PR), "reviewer")
                .unwrap()
                .is_empty(),
            "never the author of the write"
        );
        db::withdraw_question(&mut c, q, "reviewer").unwrap();
        assert!(
            to(&none, &c, "pr-pushed", PR).is_empty(),
            "open questions only"
        );
    }

    /// The installed registry (fixture, no `wake_on`): the writers of `db.rs` record the skipper
    /// wakes, and nothing for a simple task.
    #[test]
    fn writers_record_their_events() {
        let mut c = db::memory();
        let (e, k) = epic_with_kid(&mut c);
        let skipper = format!("skipper-{e}");
        let n0 = of(&c, &skipper).len();
        db::update_task(&mut c, &k.to_string(), state_f("ready"), "cli", None).unwrap();
        let w = of(&c, &skipper);
        assert_eq!(w.len(), n0 + 1);
        assert_eq!(w.last().unwrap().kind, "state");
        db::update_task(&mut c, &k.to_string(), state_f("proposed"), &skipper, None).unwrap();
        assert_eq!(
            of(&c, &skipper).len(),
            n0 + 1,
            "never the author of the write"
        );
        db::add_event_to(
            &mut c,
            &k.to_string(),
            "note",
            "Keep it short.",
            "board",
            None,
            None,
        )
        .unwrap();
        assert_eq!(of(&c, &skipper).last().unwrap().kind, "note");
        let n = of(&c, &skipper).len();
        db::engine_event(
            &mut c,
            &k.to_string(),
            "note",
            "agent note",
            "lookout",
            None,
            None,
        )
        .unwrap();
        assert_eq!(of(&c, &skipper).len(), n, "a note of an agent wakes nobody");
        let t = task(&mut c, "simple:1", "cli");
        let all = pending(&c).unwrap().len();
        db::update_task(&mut c, &t.to_string(), state_f("proposed"), "cli", None).unwrap();
        assert_eq!(pending(&c).unwrap().len(), all, "nobody subscribes");
        let url = "https://github.com/acme/app/pull/5";
        let mut f = db::Fields::default();
        f.set("pr_url", url);
        db::update_task(&mut c, &k.to_string(), f, "cli", None).unwrap();
        // Spec `pr-review`, "Gaps on a subtask": the verdict wakes the skipper of the epic.
        c.execute(
            "INSERT INTO reviews (pr_key, sha, task_id, session, launched_at) \
             VALUES (?1, 'abcdef1', ?2, 's', '2026-12-01T00:00:00Z')",
            params![url, k],
        )
        .unwrap();
        let id = c.last_insert_rowid();
        crate::reviews::finish(&mut c, id, "verdict: gaps\nreason: r", Utc::now()).unwrap();
        let last = of(&c, &skipper).pop().unwrap();
        assert_eq!(
            (last.kind.as_str(), last.ref_url.as_deref()),
            ("pr-verdict", Some(url))
        );
    }

    /// Spec `wake-events`: "Manual epic", "Question of the skipper of a manual epic", "Pending
    /// wake at the switch", "Back to automatic"; a resident with `wake_epics` is still woken.
    #[test]
    fn a_manual_epic_wakes_no_skipper() {
        let mut c = db::memory();
        let (e, k) = epic_with_kid(&mut c);
        let skipper = format!("skipper-{e}");
        let mut f = db::Fields::default();
        f.set("pr_url", "https://github.com/acme/app/pull/5");
        db::update_task(&mut c, &k.to_string(), f, "cli", None).unwrap();
        let q = db::ask_question(
            &mut c,
            Some(&k.to_string()),
            None,
            "Split?",
            "",
            &[],
            None,
            None,
            None,
            &skipper,
        )
        .unwrap()
        .unwrap();
        db::add_event_to(&mut c, &k.to_string(), "note", "n1", "board", None, None).unwrap();
        db::add_event_to(&mut c, &k.to_string(), "note", "n2", "board", None, None).unwrap();
        assert!(of(&c, &skipper).len() >= 2, "two pending wakes");
        db::set_skipper_mode(&mut c, &e.to_string(), "manual", "board").unwrap();
        assert!(of(&c, &skipper).is_empty(), "dropped at the switch");
        let dropped: i64 = c
            .query_row(
                "SELECT count(*) FROM wakes WHERE agent = ?1 AND state = 'dropped'",
                [&skipper],
                |r| r.get(0),
            )
            .unwrap();
        assert!(dropped >= 2, "kept as dropped, not deleted");
        // A gaps verdict on the PR of the subtask: the `verdict` event, no wake.
        c.execute(
            "INSERT INTO reviews (pr_key, sha, task_id, session, launched_at) \
             VALUES ('https://github.com/acme/app/pull/5', 'abcdef1', ?1, 's', \
             '2026-12-01T00:00:00Z')",
            [k],
        )
        .unwrap();
        let id = c.last_insert_rowid();
        crate::reviews::finish(&mut c, id, "verdict: gaps\nreason: r", Utc::now()).unwrap();
        assert!(db::events_of(&c, k)
            .unwrap()
            .iter()
            .any(|ev| ev.kind == "verdict"));
        db::engine_update(&mut c, &k.to_string(), state_f("merged"), "timer", None).unwrap();
        db::answer_question(&mut c, q, None, Some("yes"), "board").unwrap();
        assert!(of(&c, &skipper).is_empty(), "no wake for a manual epic");
        assert!(db::events_of(&c, k)
            .unwrap()
            .iter()
            .any(|ev| ev.kind == "answer"));
        let reg = registry_with(&[("captain", &["pr-merged"], true)]);
        assert_eq!(
            targets_with(&reg, &c, "pr-merged", Some(k), "timer"),
            ["captain"],
            "a resident with wake_epics is still woken"
        );
        db::set_skipper_mode(&mut c, &e.to_string(), "auto", "board").unwrap();
        assert!(of(&c, &skipper).is_empty(), "no wake for the missed events");
        db::add_event_to(&mut c, &k.to_string(), "note", "n3", "board", None, None).unwrap();
        assert_eq!(of(&c, &skipper).len(), 1, "the next event records one");
    }

    /// A pending wake of the skipper of a manual epic (written by hand) is dropped with the reason
    /// "manual epic".
    #[test]
    fn decide_drops_the_wakes_of_a_manual_epic() {
        let mut c = db::memory();
        let (e, _) = epic_with_kid(&mut c);
        db::set_skipper_mode(&mut c, &e.to_string(), "manual", "board").unwrap();
        let skipper = format!("skipper-{e}");
        assert_eq!(
            decide(&c, &skipper, Utc::now(), 10, false).unwrap(),
            Decision::Gone("manual epic")
        );
    }

    /// "Write refused": a state change refused with code 2 records nothing.
    #[test]
    fn a_refused_write_records_nothing() {
        let mut c = db::memory();
        let (e, k) = epic_with_kid(&mut c);
        let before = pending(&c).unwrap().len();
        let mut f = state_f("ready");
        f.set("closed_reason", "duplicate");
        let err = db::update_task(&mut c, &k.to_string(), f, "cli", None).unwrap_err();
        assert_eq!(err.code, 2);
        assert_eq!(pending(&c).unwrap().len(), before);
        let _ = e;
    }

    #[test]
    fn an_epic_task_proposed_goes_to_its_skipper() {
        let mut c = db::memory();
        let (e, _) = epic_with_kid(&mut c);
        let skipper = format!("skipper-{e}");
        let kinds: Vec<String> = of(&c, &skipper).into_iter().map(|w| w.kind).collect();
        assert!(kinds.contains(&"task-proposed".to_string()), "{kinds:?}");
    }

    fn at(s: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
    }

    fn put_wake(c: &mut Connection, agent: &str, when: &str) {
        write(c, |tx| {
            Ok(tx.execute(
                "INSERT INTO wakes (agent, kind, task_id, at) VALUES (?1, 'pr-merged', NULL, ?2)",
                params![agent, when],
            )?)
        });
    }

    fn put_pass(c: &mut Connection, agent: &str, when: &str) {
        write(c, |tx| {
            Ok(tx.execute(
                "INSERT INTO passes (agent, at, summary) VALUES (?1, ?2, 'pass')",
                params![agent, when],
            )?)
        });
    }

    /// "Idle agent", "Burst of merges".
    #[test]
    fn interval_from_the_start_of_the_last_pass() {
        let mut c = db::memory();
        put_pass(&mut c, "captain-test", "2026-12-07T09:00:00Z");
        put_wake(&mut c, "captain", "2026-12-07T10:01:00Z");
        assert_eq!(
            decide(&c, "captain", at("2026-12-07T10:02:00Z"), 10, false).unwrap(),
            Decision::Launch,
            "idle: the tick of 10:02 launches"
        );
        put_pass(&mut c, "captain", "2026-12-07T10:02:00Z");
        for m in 3..=9 {
            if m % 2 == 1 || m == 4 {
                put_wake(&mut c, "captain", &format!("2026-12-07T10:0{m}:00Z"));
            }
        }
        for tick in ["10:04", "10:06", "10:08", "10:10"] {
            let d = decide(
                &c,
                "captain",
                at(&format!("2026-12-07T{tick}:00Z")),
                10,
                false,
            )
            .unwrap();
            assert!(matches!(d, Decision::Wait(_)), "{tick}: {d:?}");
        }
        assert_eq!(
            decide(&c, "captain", at("2026-12-07T10:12:00Z"), 10, false).unwrap(),
            Decision::Launch
        );
        let groups = by_agent(of(&c, "captain"));
        assert_eq!(groups.len(), 1, "one session for all the events");
    }

    /// "Scheduled pass between the event and the tick", "Event during a pass", "Timer stopped for
    /// a week".
    #[test]
    fn stale_wakes_are_dropped() {
        let mut c = db::memory();
        put_wake(&mut c, "reviewer", "2026-12-07T10:02:00Z");
        put_pass(&mut c, "routine-reviewer", "2026-12-07T10:05:00Z");
        put_wake(&mut c, "unblocker", "2026-12-07T10:06:00Z");
        put_pass(&mut c, "unblocker", "2026-12-07T10:05:00Z");
        put_wake(&mut c, "captain", "2026-11-30T10:00:00Z");
        put_wake(&mut c, "captain", "2026-12-06T10:00:00Z");
        let lines = drop_stale(&mut c, at("2026-12-07T10:10:00Z"), false).unwrap();
        assert!(of(&c, "reviewer").is_empty(), "seen by the pass of 10:05");
        assert_eq!(of(&c, "unblocker").len(), 1, "recorded during the pass");
        assert_eq!(of(&c, "captain").len(), 1, "the wake of a week ago dropped");
        assert!(
            lines
                .iter()
                .any(|l| l == "dropped 1 event of captain: older than 3 days"),
            "{lines:?}"
        );
    }

    // spec: wake-events / Blocker gone before the delivery / Fixed by the pass that ran
    // spec: wake-events / Blocker gone before the delivery / Checks still red
    // spec: wake-events / Blocker gone before the delivery / Conflict solved
    // spec: wake-events / Blocker gone before the delivery / Other facts of a green PR
    #[test]
    fn a_blocker_gone_before_the_delivery_is_dropped() {
        let mut c = db::memory();
        let t = review_task(&mut c, "a:40");
        let now = at("2026-12-07T10:30:00Z");
        put_pass(&mut c, "routine-unblocker", "2026-12-07T10:05:00Z");
        let kinds = ["pr-checks-failed", "pr-conflict", "pr-reviewed", "answer"];
        let ids = kinds.map(|k| put(&mut c, "unblocker", k, Some(t), "2026-12-07T10:06:00Z"));
        let states = |c: &Connection| ids.map(|id| row(c, id).state);
        // No snapshot of the PR: nothing says that the blocker is gone.
        assert!(drop_stale(&mut c, now, false).unwrap().is_empty());
        c.execute(
            "INSERT INTO prs (pr_key, repo, branch, sha, state, draft, checks, conflict, \
             comments, reviews, threads, thread_comments, seen_at) \
             VALUES (?1, 'app', 'b', 's', 'open', 0, 'failed', 1, 0, 0, 0, 0, 'x')",
            [PR40],
        )
        .unwrap();
        assert!(drop_stale(&mut c, now, false).unwrap().is_empty());
        assert_eq!(states(&c), ["pending"; 4], "still red, still in conflict");

        c.execute("UPDATE prs SET checks = 'passed'", []).unwrap();
        let lines = drop_stale(&mut c, now, false).unwrap();
        assert_eq!(
            lines,
            ["dropped 1 event of unblocker: no longer true on the PR"]
        );
        assert_eq!(states(&c), ["dropped", "pending", "pending", "pending"]);
        assert_eq!(row(&c, ids[0]).reason, "no longer true on the PR");

        c.execute("UPDATE prs SET conflict = 0", []).unwrap();
        drop_stale(&mut c, now, false).unwrap();
        assert_eq!(states(&c), ["dropped", "dropped", "pending", "pending"]);
    }

    #[test]
    fn dry_drop_writes_nothing() {
        let mut c = db::memory();
        put_wake(&mut c, "captain", "2026-11-30T10:00:00Z");
        let lines = drop_stale(&mut c, at("2026-12-07T10:10:00Z"), true).unwrap();
        assert_eq!(lines, ["would drop 1 event of captain: older than 3 days"]);
        assert_eq!(of(&c, "captain").len(), 1);
    }

    #[test]
    fn gone_agents_lose_their_wakes() {
        let c = db::memory();
        assert_eq!(
            decide(&c, "ghost", at("2026-12-07T10:00:00Z"), 10, false).unwrap(),
            Decision::Gone("not a resident of the registry")
        );
        assert!(matches!(
            decide(&c, "skipper-99", at("2026-12-07T10:00:00Z"), 10, false).unwrap(),
            Decision::Gone(_)
        ));
    }

    /// "Hostile title": the data line carries the id, never a text of the database.
    #[test]
    fn data_lines_hold_no_text() {
        let w = Wake {
            id: 1,
            agent: "captain".into(),
            kind: "pawn-report".into(),
            task_id: Some(40),
            ref_url: None,
            at: "2026-12-07T10:00:00Z".into(),
            state: "pending".into(),
            session: None,
            attempts: 0,
            tick_at: None,
            reason: String::new(),
            skip_interval: false,
            skip_checks: false,
            model: None,
        };
        let v: serde_json::Value = serde_json::from_str(&w.data_line()).unwrap();
        assert_eq!(v["task"], 40);
        assert_eq!(v.as_object().unwrap().len(), 4);
    }

    /// "Event in the evening": no session outside the active hours; the first tick after 09:00
    /// on Tuesday delivers the wake.
    #[test]
    fn event_in_the_evening_waits_for_the_morning() {
        let dir = std::env::temp_dir().join(format!("csb-tick-hours-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let paths = Paths::new(Some(dir.clone()));
        let cfg: Config = serde_json::from_value(serde_json::json!({
            "default_repo_dir": dir,
            "pr_watch": ["echo", "[]"],
            "wake": { "days": ["mon", "tue", "wed", "thu", "fri"], "from": "09:00", "to": "19:00" },
        }))
        .unwrap();
        let local = |s: &str| NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M").unwrap();
        let mut c = db::memory();
        put_wake(&mut c, "captain", "2026-12-07T23:00:00Z");
        let t = tick_at(
            &paths,
            &cfg,
            &mut c,
            "timer",
            at("2026-12-07T23:02:00Z"),
            local("2026-12-07 23:02"),
            false,
        )
        .unwrap();
        assert!(!t.lines.iter().any(|l| l.contains("wake")), "{:?}", t.lines);
        assert!(
            t.lines
                .contains(&"outside the active hours: 1 event pending".to_string()),
            "{:?}",
            t.lines
        );
        assert_eq!(of(&c, "captain").len(), 1);
        let t = tick_at(
            &paths,
            &cfg,
            &mut c,
            "timer",
            at("2026-12-08T09:02:00Z"),
            local("2026-12-08 09:02"),
            true,
        )
        .unwrap();
        assert!(
            t.lines
                .contains(&"would wake captain (1 event)".to_string()),
            "{:?}",
            t.lines
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn one_tick_at_a_time() {
        let dir = std::env::temp_dir().join(format!("csb-tick-lock-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let p = Paths::new(Some(dir.clone()));
        let first = tick_lock(&p).unwrap();
        assert!(first.is_some());
        assert!(tick_lock(&p).unwrap().is_none(), "held");
        drop(first);
        assert!(tick_lock(&p).unwrap().is_some(), "released with the file");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    // Change `queued-wakes-tab`: asked wakes, reasons, bulks, holds, the last tick.

    const PR40: &str = "https://github.com/acme/app/pull/40";

    /// An `in-review` task that carries `PR40`.
    fn review_task(c: &mut Connection, fp: &str) -> i64 {
        let t = task(c, fp, "cli");
        let mut f = state_f("in-review");
        f.set("pr_url", PR40);
        db::update_task(c, &t.to_string(), f, "cli", None).unwrap();
        t
    }

    /// A temporary root and a config: the fake watch answers no PR, `wake` adds keys.
    fn root(name: &str, wake: serde_json::Value) -> (std::path::PathBuf, Paths, Config) {
        let dir = std::env::temp_dir().join(format!("csb-asked-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let paths = Paths::new(Some(dir.clone()));
        let cfg: Config = serde_json::from_value(serde_json::json!({
            "default_repo_dir": dir,
            "pr_watch": ["echo", "[]"],
            "wake": wake,
        }))
        .unwrap();
        (dir, paths, cfg)
    }

    fn local(s: &str) -> NaiveDateTime {
        NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M").unwrap()
    }

    /// Every column of every wake. The root of these tests has no PR watch that runs (its repo
    /// has no folder): the watch reports its outage, so the tests compare the table of the wakes.
    fn dump(c: &Connection) -> Vec<String> {
        c.prepare(&format!("{WAKE_SELECT} ORDER BY id"))
            .unwrap()
            .query_map([], Wake::from_row)
            .unwrap()
            .map(|w| format!("{:?}", w.unwrap()))
            .collect()
    }

    /// A wake written by hand at a given date.
    fn put(c: &mut Connection, agent: &str, kind: &str, task: Option<i64>, when: &str) -> i64 {
        write(c, |tx| {
            Ok(tx.execute(
                "INSERT INTO wakes (agent, kind, task_id, ref_url, at) VALUES (?1, ?2, ?3, ?4, ?5)",
                params![agent, kind, task, task.map(|_| PR40), when],
            )?)
        });
        c.last_insert_rowid()
    }

    fn row(c: &Connection, id: i64) -> Wake {
        c.query_row(
            &format!("{WAKE_SELECT} WHERE id = ?1"),
            [id],
            Wake::from_row,
        )
        .unwrap()
    }

    /// Spec `wake-events`: "Asked kind in the list".
    #[test]
    fn the_asked_kinds_are_in_the_list() {
        for k in ASKED {
            assert!(KINDS.contains(&k), "{k}");
        }
        assert!(is_asked("unblock-asked") && !is_asked("pr-merged"));
    }

    /// "Click on 👊", "Two clicks before the tick", "Cancel before the tick", "Cancel of a fact".
    #[test]
    fn a_click_queues_one_wake_and_a_cancel_removes_it() {
        let mut c = db::memory();
        let t = review_task(&mut c, "a:40");
        let first = ask(&mut c, t, Pass::Unblock, "board").unwrap();
        assert!(first.queued);
        let w = of(&c, "unblocker");
        assert_eq!(w.len(), 1);
        assert_eq!(
            (w[0].kind.as_str(), w[0].task_id, w[0].ref_url.as_deref()),
            (UNBLOCK_ASKED, Some(t), Some(PR40))
        );
        let again = ask(&mut c, t, Pass::Unblock, "board").unwrap();
        assert_eq!((again.wake_id, again.queued), (first.wake_id, false));
        assert_eq!(of(&c, "unblocker").len(), 1, "one wake");
        let evs = db::events_of(&c, t).unwrap();
        let asked: Vec<_> = evs.iter().filter(|e| e.kind == "unblock").collect();
        assert_eq!(asked.len(), 1, "one event for the first click");
        assert_eq!(
            (asked[0].body.as_str(), asked[0].author.as_str()),
            ("Unblock asked: queued.", "board")
        );
        // A fact cannot be cancelled; an unknown id is code 1.
        let fact = put(
            &mut c,
            "captain",
            "pr-merged",
            Some(t),
            "2026-12-07T10:00:00Z",
        );
        assert_eq!(cancel(&mut c, fact, "board").unwrap_err().code, 2);
        assert_eq!(row(&c, fact).state, "pending");
        assert_eq!(cancel(&mut c, 9999, "board").unwrap_err().code, 1);
        assert_eq!(cancel(&mut c, first.wake_id, "board").unwrap(), Some(t));
        assert!(of(&c, "unblocker").is_empty(), "deleted");
        assert!(db::events_of(&c, t)
            .unwrap()
            .iter()
            .any(|e| e.kind == "unblock" && e.body == "Unblock request cancelled from the board."));
        assert_eq!(cancel(&mut c, first.wake_id, "board").unwrap_err().code, 1);
    }

    /// "Task out of review", "Registry without the right" (code 1 without the resident is in the
    /// server tests): the checks of the task write nothing.
    #[test]
    fn a_task_out_of_review_is_refused() {
        let mut c = db::memory();
        let t = task(&mut c, "a:41", "cli");
        let err = ask(&mut c, t, Pass::Unblock, "board").unwrap_err();
        assert_eq!(err.code, 2, "{}", err.message);
        assert_eq!(
            ask(&mut c, 999, Pass::Unblock, "board").unwrap_err().code,
            1
        );
        let mut f = state_f("in-review");
        f.set("pr_url", "https://example.com/pull/1");
        db::update_task(&mut c, &t.to_string(), f, "cli", None).unwrap();
        assert_eq!(ask(&mut c, t, Pass::Unblock, "board").unwrap_err().code, 2);
        assert!(pending(&c).unwrap().iter().all(|w| !is_asked(&w.kind)));
        assert_eq!(Pass::parse("merge").unwrap_err().code, 2);
    }

    /// "Captain hands a PR to the unblocker", "Resident asks its own pass", "Captain on a subtask
    /// of an epic", "Skipper asks for its subtask".
    #[test]
    fn only_the_operator_and_the_owner_ask() {
        let mut c = db::memory();
        let t = review_task(&mut c, "a:40");
        let a = ask(&mut c, t, Pass::Unblock, "captain").unwrap();
        assert!(a.queued);
        assert!(db::events_of(&c, t)
            .unwrap()
            .iter()
            .any(|e| e.kind == "unblock" && e.author == "captain"));
        let t2 = {
            let x = task(&mut c, "a:42", "cli");
            let mut f = state_f("in-review");
            f.set("pr_url", "https://github.com/acme/app/pull/42");
            db::update_task(&mut c, &x.to_string(), f, "cli", None).unwrap();
            x
        };
        let before = pending(&c).unwrap().len();
        let err = ask(&mut c, t2, Pass::Unblock, "unblocker").unwrap_err();
        assert_eq!(err.code, 2);
        assert!(err.message.contains("captain"), "{}", err.message);
        assert_eq!(pending(&c).unwrap().len(), before, "nothing recorded");
        let (e, k) = epic_with_kid(&mut c);
        let mut f = state_f("in-review");
        f.set("pr_url", "https://github.com/acme/app/pull/13");
        db::update_task(&mut c, &k.to_string(), f, "cli", None).unwrap();
        let events = db::events_of(&c, k).unwrap().len();
        let err = ask(&mut c, k, Pass::Unblock, "captain").unwrap_err();
        assert_eq!(err.code, 2);
        assert!(
            err.message.contains(&format!("skipper-{e}")),
            "{}",
            err.message
        );
        assert_eq!(db::events_of(&c, k).unwrap().len(), events, "no event");
        let skipper = format!("skipper-{e}");
        assert!(ask(&mut c, k, Pass::Unblock, &skipper).unwrap().queued);
        let sk = of(&c, &skipper);
        assert!(
            sk.iter().all(|w| !is_asked(&w.kind)),
            "the skipper gets no wake"
        );
    }

    /// "Expired wake", "Request before a scheduled pass", "PR merged before the tick".
    #[test]
    fn drops_keep_their_tick_and_reason() {
        let mut c = db::memory();
        let t = review_task(&mut c, "a:40");
        let old = put(&mut c, "captain", "pr-merged", None, "2026-12-03T10:00:00Z");
        let asked = put(
            &mut c,
            "unblocker",
            UNBLOCK_ASKED,
            Some(t),
            "2026-12-07T10:02:00Z",
        );
        put_pass(&mut c, "routine-unblocker", "2026-12-07T10:03:00Z");
        drop_stale(&mut c, at("2026-12-07T10:04:00Z"), false).unwrap();
        let o = row(&c, old);
        assert_eq!(
            (o.state.as_str(), o.tick_at.as_deref(), o.reason.as_str()),
            ("dropped", Some("2026-12-07T10:04:00Z"), "older than 3 days")
        );
        assert_eq!(
            row(&c, asked).state,
            "pending",
            "a pass does not read a request"
        );
        db::update_task(&mut c, &t.to_string(), state_f("merged"), "cli", None).unwrap();
        let lines = drop_stale(&mut c, at("2026-12-07T10:06:00Z"), false).unwrap();
        let a = row(&c, asked);
        assert_eq!(
            (a.state.as_str(), a.reason.as_str()),
            ("dropped", NOT_IN_REVIEW)
        );
        assert!(
            lines.contains(&"dropped 1 event of unblocker: task no longer in review".to_string()),
            "{lines:?}"
        );
    }

    /// The tick with an injected clock, a dry run: the lines of the wakes step.
    fn dry_tick(
        paths: &Paths,
        cfg: &Config,
        c: &mut Connection,
        now: &str,
        at_local: &str,
    ) -> Vec<String> {
        tick_at(paths, cfg, c, "timer", at(now), local(at_local), true)
            .unwrap()
            .lines
    }

    /// "Click two minutes after a pass", "Click with an idle agent", "Click merged with other
    /// events", "Request before a scheduled pass", "Agent running", "Pawn on the PR".
    #[test]
    fn an_asked_wake_follows_the_rules_of_every_wake() {
        let (dir, paths, cfg) = root("rules", serde_json::json!({}));
        let mut c = db::memory();
        let t = review_task(&mut c, "a:40");
        put_pass(&mut c, "routine-unblocker", "2026-12-07T09:58:00Z");
        put(
            &mut c,
            "unblocker",
            UNBLOCK_ASKED,
            Some(t),
            "2026-12-07T10:01:00Z",
        );
        for m in ["02", "04", "06"] {
            let l = dry_tick(
                &paths,
                &cfg,
                &mut c,
                &format!("2026-12-07T10:{m}:00Z"),
                "2026-12-07 10:00",
            );
            assert!(
                l.iter()
                    .any(|x| x.starts_with("wake kept: unblocker passed at")),
                "10:{m}: {l:?}"
            );
        }
        let l = dry_tick(
            &paths,
            &cfg,
            &mut c,
            "2026-12-07T10:08:00Z",
            "2026-12-07 10:08",
        );
        assert!(
            l.contains(&"would wake unblocker (1 event)".to_string()),
            "{l:?}"
        );
        for m in ["10:30", "10:31", "10:32"] {
            put(
                &mut c,
                "unblocker",
                "pr-pushed",
                Some(t),
                &format!("2026-12-07T{m}:00Z"),
            );
        }
        let l = dry_tick(
            &paths,
            &cfg,
            &mut c,
            "2026-12-07T11:02:00Z",
            "2026-12-07 11:02",
        );
        assert!(
            l.contains(&"would wake unblocker (4 events)".to_string()),
            "{l:?}"
        );
        db::take_lock(&mut c, PR40, 60, "pawn", "sentinel")
            .unwrap()
            .unwrap();
        let l = dry_tick(
            &paths,
            &cfg,
            &mut c,
            "2026-12-07T11:02:00Z",
            "2026-12-07 11:02",
        );
        assert!(
            l.contains(&"unblocker: keeps 1 event: lock on the task or its PR".to_string())
                && l.contains(&"would wake unblocker (3 events)".to_string()),
            "{l:?}"
        );
        db::take_lock(&mut c, "pass:routine-unblocker", 60, "pass", "unblocker")
            .unwrap()
            .unwrap();
        let l = dry_tick(
            &paths,
            &cfg,
            &mut c,
            "2026-12-07T11:02:00Z",
            "2026-12-07 11:02",
        );
        assert!(
            l.iter()
                .any(|x| x.starts_with("wake kept: unblocker is running")),
            "{l:?}"
        );
        assert_eq!(of(&c, "unblocker").len(), 4, "all pending");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// "Request before a scheduled pass": no tick drops the request; the tick of 10:14 wakes.
    #[test]
    fn a_request_outlives_a_scheduled_pass() {
        let (dir, paths, cfg) = root("scheduled", serde_json::json!({}));
        let mut c = db::memory();
        let t = review_task(&mut c, "a:40");
        put(
            &mut c,
            "unblocker",
            UNBLOCK_ASKED,
            Some(t),
            "2026-12-07T10:02:00Z",
        );
        put_pass(&mut c, "routine-unblocker", "2026-12-07T10:03:00Z");
        for m in ["04", "06", "08", "10", "12"] {
            let l = dry_tick(
                &paths,
                &cfg,
                &mut c,
                &format!("2026-12-07T10:{m}:00Z"),
                "2026-12-07 10:00",
            );
            assert!(!l.iter().any(|x| x.contains("drop")), "10:{m}: {l:?}");
            assert!(
                !l.iter().any(|x| x.starts_with("would wake")),
                "10:{m}: {l:?}"
            );
        }
        let l = dry_tick(
            &paths,
            &cfg,
            &mut c,
            "2026-12-07T10:14:00Z",
            "2026-12-07 10:14",
        );
        assert!(
            l.contains(&"would wake unblocker (1 event)".to_string()),
            "{l:?}"
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// "Click in the evening": no session at 22:02, the first tick after 09:00 on Tuesday.
    #[test]
    fn a_click_in_the_evening_waits_for_the_morning() {
        let hours = serde_json::json!({ "days": ["mon", "tue", "wed", "thu", "fri"],
                                        "from": "09:00", "to": "19:00" });
        let (dir, paths, cfg) = root("evening", hours);
        let mut c = db::memory();
        let t = review_task(&mut c, "a:40");
        put(
            &mut c,
            "unblocker",
            UNBLOCK_ASKED,
            Some(t),
            "2026-12-07T22:00:00Z",
        );
        let l = dry_tick(
            &paths,
            &cfg,
            &mut c,
            "2026-12-07T22:02:00Z",
            "2026-12-07 22:02",
        );
        assert!(!l.iter().any(|x| x.contains("would wake")), "{l:?}");
        let h = holds(
            &c,
            &cfg,
            at("2026-12-07T22:02:00Z"),
            local("2026-12-07 22:02"),
        )
        .unwrap();
        assert_eq!(h[0].hold, "hours");
        let l = dry_tick(
            &paths,
            &cfg,
            &mut c,
            "2026-12-08T09:02:00Z",
            "2026-12-08 09:02",
        );
        assert!(
            l.contains(&"would wake unblocker (1 event)".to_string()),
            "{l:?}"
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// "Hold of the interval", "Hold of a lock on the PR", "Nothing holds", "Hold of the
    /// reviews", "Agent running".
    #[test]
    fn the_hold_of_each_pending_wake() {
        let (dir, _paths, cfg) = root("holds", serde_json::json!({}));
        let mut c = db::memory();
        let t = review_task(&mut c, "a:40");
        let now = at("2026-12-07T10:04:00Z");
        let day = local("2026-12-07 10:04");
        let hold = |c: &Connection, id: i64| -> &'static str {
            holds(c, &cfg, now, day)
                .unwrap()
                .into_iter()
                .find(|h| h.wake.id == id)
                .unwrap()
                .hold
        };
        let cap = put(&mut c, "captain", "pr-merged", None, "2026-12-07T10:00:00Z");
        put_pass(&mut c, "captain-test", "2026-12-07T09:00:00Z");
        assert_eq!(hold(&c, cap), "", "nothing holds");
        let asked = put(
            &mut c,
            "unblocker",
            UNBLOCK_ASKED,
            Some(t),
            "2026-12-07T10:01:00Z",
        );
        let pushed = put(
            &mut c,
            "unblocker",
            "pr-pushed",
            Some(t),
            "2026-12-07T10:01:00Z",
        );
        put_pass(&mut c, "routine-unblocker", "2026-12-07T10:00:00Z");
        assert_eq!(hold(&c, asked), "interval");
        c.execute("DELETE FROM passes WHERE agent = 'routine-unblocker'", [])
            .unwrap();
        db::take_lock(&mut c, PR40, 60, "pawn", "sentinel")
            .unwrap()
            .unwrap();
        assert_eq!((hold(&c, asked), hold(&c, pushed)), ("lock", ""));
        db::take_lock(&mut c, "pass:routine-unblocker", 60, "pass", "unblocker")
            .unwrap()
            .unwrap();
        assert_eq!(hold(&c, pushed), "running");
        db::release_lock_if(&mut c, PR40, "pawn").unwrap();
        let review = put(
            &mut c,
            REVIEW_ROLE,
            REVIEW_ASKED,
            Some(t),
            "2026-12-07T10:02:00Z",
        );
        assert_eq!(hold(&c, review), "", "the role has no pass and no interval");
        for (n, url) in [
            (1, "https://github.com/acme/app/pull/1"),
            (2, "https://github.com/acme/app/pull/2"),
        ] {
            c.execute(
                "INSERT INTO reviews (pr_key, sha, session, launched_at) VALUES (?1, ?2, ?3, ?4)",
                params![
                    url,
                    format!("sha{n}"),
                    format!("s{n}"),
                    "2026-12-07T10:00:00Z"
                ],
            )
            .unwrap();
        }
        assert_eq!(hold(&c, review), "reviews", "the cap of 2 is reached");
        let h = holds(&c, &cfg, now, day).unwrap();
        let order: Vec<&str> = h.iter().map(|x| x.wake.agent.as_str()).collect();
        assert_eq!(
            order,
            ["captain", "unblocker", "unblocker", "review"],
            "by agent"
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// "Interval lifted" (every pending wake of the agent), "Other agent", a repeated request,
    /// "Wake delivered in the meantime", "Review".
    #[test]
    fn a_lift_covers_the_pending_wakes_of_its_agent() {
        let mut c = db::memory();
        let t = review_task(&mut c, "a:40");
        let when = "2026-12-07T10:01:00Z";
        let old = put(&mut c, "unblocker", "pr-pushed", Some(t), when);
        deliver(&mut c, &[old], "sess-0001-aaaa", "2026-12-07T10:02:00Z").unwrap();
        let asked = put(&mut c, "unblocker", UNBLOCK_ASKED, Some(t), when);
        let fact = put(&mut c, "unblocker", "pr-pushed", Some(t), when);
        let cap = put(&mut c, "captain", "pr-merged", None, when);
        let review = put(&mut c, REVIEW_ROLE, REVIEW_ASKED, Some(t), when);
        let before = dump(&c);
        let code = |c: &mut Connection, id: i64| skip_interval(c, id).unwrap_err();
        assert_eq!(code(&mut c, 999).code, crate::EXIT_NOT_FOUND);
        let e = code(&mut c, old);
        assert_eq!(e.code, crate::EXIT_USAGE);
        assert!(e.message.contains("no longer pending"), "{}", e.message);
        assert_eq!(code(&mut c, review).code, crate::EXIT_USAGE);
        assert_eq!(dump(&c), before, "a refusal writes nothing");

        assert_eq!(skip_interval(&mut c, fact).unwrap(), "unblocker");
        let flags = [old, asked, fact, cap, review].map(|id| row(&c, id).skip_interval);
        assert_eq!(flags, [false, true, true, false, false]);
        let once = dump(&c);
        skip_interval(&mut c, asked).unwrap();
        assert_eq!(dump(&c), once, "a repeated request changes nothing");
    }

    /// "Interval lifted", "Other agent", "Evening": the tick and the hold follow the same rule. An
    /// event recorded after the request joins; a lock on the PR still holds the request.
    #[test]
    fn a_lifted_interval_holds_no_longer() {
        let (dir, paths, cfg) = root(
            "lift",
            serde_json::json!({ "from": "09:00", "to": "19:00" }),
        );
        let mut c = db::memory();
        let t = review_task(&mut c, "a:40");
        put_pass(&mut c, "routine-unblocker", "2026-12-07T10:00:00Z");
        put_pass(&mut c, "captain-test", "2026-12-07T10:00:00Z");
        let when = "2026-12-07T10:01:00Z";
        let asked = put(&mut c, "unblocker", UNBLOCK_ASKED, Some(t), when);
        put(&mut c, "captain", "pr-merged", None, when);
        let (now, day) = ("2026-12-07T10:06:00Z", "2026-12-07 10:06");
        let of_holds = |c: &Connection, day: &str| -> Vec<(String, &'static str)> {
            holds(c, &cfg, at(now), local(day))
                .unwrap()
                .into_iter()
                .map(|h| (h.wake.agent, h.hold))
                .collect()
        };
        let pair = |a: &str, h: &'static str| (a.to_string(), h);
        let held = [pair("unblocker", "interval"), pair("captain", "interval")];
        assert_eq!(of_holds(&c, day), held);
        skip_interval(&mut c, asked).unwrap();

        // A lock keeps the only wake with the flag: the event recorded since still waits.
        put(&mut c, "unblocker", "pr-pushed", Some(t), when);
        db::take_lock(&mut c, PR40, 60, "pawn", "sentinel")
            .unwrap()
            .unwrap();
        assert_eq!(
            of_holds(&c, day),
            [
                pair("unblocker", "lock"),
                pair("unblocker", "interval"),
                pair("captain", "interval")
            ]
        );
        let l = dry_tick(&paths, &cfg, &mut c, now, day);
        assert!(!l.iter().any(|x| x.starts_with("would wake")), "{l:?}");
        db::release_lock_if(&mut c, PR40, "pawn").unwrap();

        assert_eq!(
            of_holds(&c, day),
            [
                pair("unblocker", ""),
                pair("unblocker", ""),
                pair("captain", "interval")
            ]
        );
        let l = dry_tick(&paths, &cfg, &mut c, now, day);
        assert!(l.contains(&"would wake unblocker (2 events)".to_string()));
        assert!(
            l.iter()
                .any(|x| x.starts_with("wake kept: captain passed at")),
            "{l:?}"
        );

        let evening = "2026-12-07 22:00";
        assert!(of_holds(&c, evening).iter().all(|(_, h)| *h == "hours"));
        let l = dry_tick(&paths, &cfg, &mut c, now, evening);
        assert!(!l.iter().any(|x| x.starts_with("would wake")), "{l:?}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// "Checks lifted for one PR", "Wake without a PR": the flag on the wakes of the agent on the PR,
    /// by its URL or by its task, and on no other wake. The delivery clears it on what it delivers.
    #[test]
    fn a_lift_of_the_checks_covers_one_pr_of_one_agent() {
        let mut c = db::memory();
        let t = review_task(&mut c, "a:40");
        for url in [PR40, "https://github.com/acme/app/pull/41"] {
            c.execute(
                "INSERT INTO prs (pr_key, repo, branch, sha, state, draft, checks, conflict, \
                 comments, reviews, threads, thread_comments, seen_at) \
                 VALUES (?1, 'app', 'b', 's', 'open', 0, 'pending', 0, 0, 0, 0, 0, 'x')",
                [url],
            )
            .unwrap();
        }
        let when = "2026-12-07T10:01:00Z";
        let by_url = put(&mut c, "unblocker", "pr-commented", Some(t), when);
        let by_task = put(&mut c, "unblocker", "pr-reviewed", Some(t), when);
        let other_pr = put(&mut c, "unblocker", "pr-commented", None, when);
        c.execute("UPDATE wakes SET ref_url = NULL WHERE id = ?1", [by_task])
            .unwrap();
        c.execute(
            "UPDATE wakes SET ref_url = 'https://github.com/acme/app/pull/41' WHERE id = ?1",
            [other_pr],
        )
        .unwrap();
        let no_pr = put(&mut c, "unblocker", "answer", None, when);
        let cap = put(&mut c, "captain", "pr-commented", Some(t), when);
        let review = put(&mut c, REVIEW_ROLE, REVIEW_ASKED, Some(t), when);
        let before = dump(&c);
        for (id, code) in [
            (999, crate::EXIT_NOT_FOUND),
            (no_pr, crate::EXIT_USAGE),
            (review, crate::EXIT_USAGE),
        ] {
            assert_eq!(skip_checks(&mut c, id).unwrap_err().code, code, "{id}");
        }
        assert_eq!(dump(&c), before, "a refusal writes nothing");

        assert_eq!(skip_checks(&mut c, by_url).unwrap(), "unblocker");
        let flags = |c: &Connection| {
            [by_url, by_task, other_pr, no_pr, cap, review].map(|id| row(c, id).skip_checks)
        };
        assert_eq!(flags(&c), [true, true, false, false, false, false]);
        assert!(!row(&c, by_url).skip_interval, "the interval stays");
        let once = dump(&c);
        skip_checks(&mut c, by_task).unwrap();
        assert_eq!(dump(&c), once, "a repeated request changes nothing");

        deliver(&mut c, &[by_url], "sess-0001-aaaa", "2026-12-07T10:06:00Z").unwrap();
        assert_eq!(flags(&c), [false, true, false, false, false, false]);
        let e = skip_checks(&mut c, by_url).unwrap_err();
        assert!(e.message.contains("no longer pending"), "{}", e.message);
    }

    /// Requirement "Lifted interval used once": the delivery clears the flag of the delivered wakes
    /// and of the wakes left pending, not the one of another agent.
    #[test]
    fn a_delivery_uses_up_the_lift() {
        let mut c = db::memory();
        let when = "2026-12-07T10:01:00Z";
        let taken = put(&mut c, "unblocker", "pr-pushed", None, when);
        let left = put(&mut c, "unblocker", "pr-commented", None, when);
        let cap = put(&mut c, "captain", "pr-merged", None, when);
        skip_interval(&mut c, taken).unwrap();
        skip_interval(&mut c, cap).unwrap();
        deliver(&mut c, &[taken], "sess-0001-aaaa", "2026-12-07T10:06:00Z").unwrap();
        let flags = [taken, left, cap].map(|id| row(&c, id).skip_interval);
        assert_eq!(flags, [false, false, true]);
        assert_eq!(row(&c, left).state, "pending");
    }

    /// "Wake kept during a long pass" (no write between two ticks), "Launch refused" (one write).
    #[test]
    fn a_kept_wake_costs_no_write() {
        let (dir, paths, cfg) = root("nowrite", serde_json::json!({}));
        let mut c = db::memory();
        put(&mut c, "captain", "pr-merged", None, "2026-12-07T10:00:00Z");
        let run = |c: &mut Connection, now: &str| {
            tick_at(
                &paths,
                &cfg,
                c,
                "timer",
                at(now),
                local("2026-12-07 10:00"),
                false,
            )
            .unwrap()
        };
        // No harness declaration in the root: the launch of the captain fails.
        let first = run(&mut c, "2026-12-07T10:02:00Z");
        assert!(first.failed, "{:?}", first.lines);
        let w = &of(&c, "captain")[0];
        assert!(w.reason.starts_with("launch failed"), "{}", w.reason);
        let n = dump(&c);
        let second = run(&mut c, "2026-12-07T10:04:00Z");
        assert!(second.failed);
        assert_eq!(dump(&c), n, "the same reason is not written again");
        db::take_lock(&mut c, "pass:captain-test", 60, "pass", "captain")
            .unwrap()
            .unwrap();
        let n = dump(&c);
        for m in ["06", "08"] {
            let t = run(&mut c, &format!("2026-12-07T10:{m}:00Z"));
            assert!(
                t.lines
                    .iter()
                    .any(|l| l.starts_with("wake kept: captain is running")),
                "{:?}",
                t.lines
            );
        }
        assert_eq!(dump(&c), n, "no write while the agent runs");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// "One tick, two agents", "Outcome of the session", "Old bulk"; "Session killed".
    #[test]
    fn a_bulk_is_the_wakes_of_one_tick() {
        let mut c = db::memory();
        let a = put(&mut c, "captain", "pr-merged", None, "2026-12-07T10:00:00Z");
        let b = put(&mut c, "captain", "note", None, "2026-12-07T10:01:00Z");
        let d = put(&mut c, "skipper-12", "state", None, "2026-12-07T10:01:00Z");
        deliver(&mut c, &[a, b], "sess-0001-aaaa", "2026-12-07T10:02:00Z").unwrap();
        drop_wakes(
            &mut c,
            &[(d, "its epic is closed, paused or gone")],
            "2026-12-07T10:02:00Z",
        )
        .unwrap();
        c.execute(
            "INSERT INTO passes (agent, at, summary, session, outcome) \
             VALUES ('captain-test', '2026-12-07T10:02:00Z', 'done', 'sess-0001-aaaa', 'work')",
            [],
        )
        .unwrap();
        let e = put(&mut c, "captain", "answer", None, "2026-12-07T10:05:00Z");
        deliver(&mut c, &[e], "sess-0002-bbbb", "2026-12-07T10:06:00Z").unwrap();
        let list = bulks(&c).unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(
            list[0].tick_at, "2026-12-07T10:06:00Z",
            "the most recent first"
        );
        let first = &list[1];
        assert_eq!(first.agents.len(), 2);
        let cap = &first.agents[0];
        assert_eq!(
            (
                cap.agent.as_str(),
                cap.result.as_str(),
                cap.session.as_deref(),
                cap.outcome.as_deref(),
                cap.wakes.len()
            ),
            (
                "captain",
                "delivered",
                Some("sess-0001-aaaa"),
                Some("work"),
                2
            )
        );
        let sk = &first.agents[1];
        assert_eq!(
            (sk.agent.as_str(), sk.result.as_str(), sk.reason.as_str()),
            (
                "skipper-12",
                "dropped",
                "its epic is closed, paused or gone"
            )
        );
        assert_eq!(
            list[0].agents[0].outcome, None,
            "no pass carries the session"
        );
        let text = text_past(&list);
        assert!(
            text.contains("2026-12-07T10:02:00Z\tcaptain\tdelivered\tsession sess-0001-aaaa\tpr-merged 1, note 1"),
            "{text}"
        );
        // A session ended `failed` puts its wake back: no tick time, a reason that names it.
        c.execute(
            "INSERT INTO passes (agent, at, summary, session) \
             VALUES ('captain-test', '2026-12-07T10:06:00Z', 'x', 'sess-0002-bbbb')",
            [],
        )
        .unwrap();
        db::finish_pass(&mut c, "sess-0002-bbbb", "killed", db::PassOutcome::Failed).unwrap();
        let w = row(&c, e);
        assert_eq!(
            (w.state.as_str(), w.tick_at.as_deref(), w.reason.as_str()),
            ("pending", None, "session sess-000 failed, to deliver again")
        );
        assert_eq!(bulks(&c).unwrap().len(), 1, "the bulk of 10:06 is gone");
        // "Old bulk": the next tick deletes the wakes of an event of 8 days ago.
        drop_stale(&mut c, at("2026-12-15T10:02:00Z"), false).unwrap();
        assert!(bulks(&c)
            .unwrap()
            .iter()
            .all(|b| b.tick_at != "2026-12-07T10:02:00Z"));
    }

    /// "Last 50 past wakes": three ticks of 30, 30 and 5 wakes give the 50 most recent, the
    /// most recent first; the limit cuts the middle tick, the oldest tick is gone.
    #[test]
    fn the_past_holds_the_50_most_recent_wakes() {
        let mut c = db::memory();
        let ticks = [
            ("2026-12-07T10:02:00Z", 30),
            ("2026-12-07T10:04:00Z", 30),
            ("2026-12-07T10:06:00Z", 5),
        ];
        for (tick, n) in ticks {
            let ids: Vec<i64> = (0..n)
                .map(|_| put(&mut c, "captain", "note", None, "2026-12-07T10:00:00Z"))
                .collect();
            deliver(&mut c, &ids, &format!("sess-{tick}"), tick).unwrap();
        }
        let list = bulks(&c).unwrap();
        let count = |b: &Bulk| b.agents.iter().map(|a| a.wakes.len()).sum::<usize>();
        let shape: Vec<(&str, usize)> = list
            .iter()
            .map(|b| (b.tick_at.as_str(), count(b)))
            .collect();
        assert_eq!(
            shape,
            [
                ("2026-12-07T10:06:00Z", 5),
                ("2026-12-07T10:04:00Z", 30),
                ("2026-12-07T10:02:00Z", 15)
            ]
        );
        assert_eq!(PAST_WAKES_MAX, 50);
        let cut = &list[2].agents[0].wakes;
        assert!(cut.windows(2).all(|w| w[0].id < w[1].id), "ids in order");
        assert_eq!(cut[0].id, 16, "the 15 most recent wakes of the cut tick");
    }

    /// "Quiet tick": a tick that finds no pending wake writes nothing and leaves no bulk.
    #[test]
    fn a_quiet_tick_writes_nothing() {
        let (dir, paths, cfg) = root("quiet", serde_json::json!({}));
        let mut c = db::memory();
        let n = dump(&c);
        tick_at(
            &paths,
            &cfg,
            &mut c,
            "timer",
            at("2026-12-07T10:02:00Z"),
            local("2026-12-07 10:02"),
            false,
        )
        .unwrap();
        assert_eq!(dump(&c), n);
        assert!(bulks(&c).unwrap().is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// "Timer enabled", "Timer never enabled", "Timer stopped", "Dry run"; the constant follows
    /// `OnCalendar` of the timer.
    #[test]
    fn the_last_tick_is_a_file() {
        let (dir, paths, cfg) = root("last-tick", serde_json::json!({}));
        let day = local("2026-12-07 10:03");
        let info = tick_info(&paths, &cfg, at("2026-12-07T10:03:10Z"), day);
        assert_eq!((info.last_at.as_deref(), info.late), (None, true), "never");
        run(
            &paths,
            &cfg,
            "timer",
            false,
            Some(at("2026-12-07T10:02:00Z")),
        )
        .unwrap();
        let info = tick_info(&paths, &cfg, at("2026-12-07T10:03:10Z"), day);
        assert_eq!(
            info,
            TickInfo {
                period_min: 2,
                last_at: Some("2026-12-07T10:02:00Z".into()),
                late: false,
                active: true
            }
        );
        run(
            &paths,
            &cfg,
            "timer",
            true,
            Some(at("2026-12-07T10:20:00Z")),
        )
        .unwrap();
        assert_eq!(
            last_tick(&paths).as_deref(),
            Some("2026-12-07T10:02:00Z"),
            "dry run"
        );
        assert!(
            tick_info(&paths, &cfg, at("2026-12-07T10:22:00Z"), day).late,
            "stopped"
        );
        let timer = include_str!("../systemd/csb-tick.timer");
        assert!(
            timer.contains(&format!("OnCalendar=*:0/{TICK_PERIOD_MIN}")),
            "{timer}"
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// "Wakes step meets the role": the wakes step leaves a `review-asked` wake alone.
    #[test]
    fn the_wakes_step_leaves_the_review_role_alone() {
        let (dir, paths, cfg) = root("role", serde_json::json!({}));
        let mut c = db::memory();
        let t = review_task(&mut c, "a:40");
        let id = put(
            &mut c,
            REVIEW_ROLE,
            REVIEW_ASKED,
            Some(t),
            "2026-12-07T10:01:00Z",
        );
        let t = tick_at(
            &paths,
            &cfg,
            &mut c,
            "timer",
            at("2026-12-07T10:02:00Z"),
            local("2026-12-07 10:02"),
            false,
        )
        .unwrap();
        assert!(
            !t.lines.iter().any(|l| l.contains("not a resident")),
            "{:?}",
            t.lines
        );
        assert_eq!(row(&c, id).state, "pending");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    fn crew_at(paths: &Paths, cfg: &Config, c: &Connection, now: &str, day: &str) -> Crew {
        let held = holds(c, cfg, at(now), local(day)).unwrap();
        crew(paths, cfg, c, at(now), local(day), &held).unwrap()
    }

    fn tick_file(paths: &Paths, at: &str) {
        std::fs::create_dir_all(paths.runs()).unwrap();
        std::fs::write(paths.runs().join("tick.lock"), format!("{at}\n")).unwrap();
    }

    /// `n` open PRs in the snapshot.
    fn full_slots(c: &Connection, n: i64) {
        for i in 1..=n {
            c.execute(
                "INSERT OR REPLACE INTO prs (pr_key, repo, branch, sha, state, draft, checks, conflict, \
                 comments, reviews, threads, thread_comments, seen_at) \
                 VALUES (?1, 'acme/app', 'b', 's', 'open', 0, 'none', 0, 0, 0, 0, 0, 'x')",
                [format!("https://github.com/acme/app/pull/{i}")],
            )
            .unwrap();
        }
    }

    /// Spec `crew-state`, "State of the crew": "Timer stopped", "Evening", "Pawn at work",
    /// "Nothing waits".
    #[test]
    fn the_crew_has_one_state() {
        let (dir, paths, cfg) = root(
            "crew",
            serde_json::json!({ "from": "08:00", "to": "20:00" }),
        );
        let mut c = db::memory();
        let (now, day, night) = (
            "2026-12-07T10:03:00Z",
            "2026-12-07 10:03",
            "2026-12-07 22:03",
        );
        assert_eq!(crew_at(&paths, &cfg, &c, now, day).state, "asleep", "never");
        tick_file(&paths, "2026-12-07T09:56:00Z");
        for hour in [day, night] {
            let k = crew_at(&paths, &cfg, &c, now, hour);
            assert_eq!((k.state, k.reason), ("asleep", "tick"), "{hour}");
        }
        tick_file(&paths, "2026-12-07T10:02:00Z");
        let idle = crew_at(&paths, &cfg, &c, now, day);
        assert_eq!((idle.state, idle.reason), ("idle", ""));
        let t = task(&mut c, "a:1", "cli");
        // Written by SQL: `take_lock` reads the real clock.
        c.execute(
            "INSERT INTO locks (key, author, at, expires_at, note) \
             VALUES (?1, 'captain', '2026-12-07T10:00:00Z', '2026-12-07T10:05:00Z', 'pawn')",
            [t.to_string()],
        )
        .unwrap();
        let awake = crew_at(&paths, &cfg, &c, now, day);
        assert_eq!((awake.state, awake.reason), ("awake", "running"));
        assert_eq!(awake.running, [t.to_string()], "it names who runs");
        assert_ne!(awake.tag(), idle.tag());
        assert_eq!(crew_at(&paths, &cfg, &c, now, night).state, "off");
        // The lock expires without a write: the state and its tag change.
        let after = "2026-12-07T10:06:00Z";
        let k = crew_at(&paths, &cfg, &c, after, day);
        assert_eq!((k.state, k.tag()), ("idle", idle.tag()));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Spec `crew-state`, "Work held back": "No free slot", "Slots full with nothing to launch",
    /// "Harness logged out", the held wakes, and the order of the causes.
    #[test]
    fn a_held_crew_names_its_cause() {
        let (dir, paths, mut cfg) = root("crew-held", serde_json::json!({}));
        cfg.open_prs_max = Some(15);
        let mut c = db::memory();
        let day = "2026-12-07 10:03";
        let see = |c: &Connection| crew_at(&paths, &cfg, c, "2026-12-07T10:03:00Z", day);
        let why = |c: &Connection| (see(c).state, see(c).reason);
        tick_file(&paths, "2026-12-07T10:02:00Z");
        full_slots(&c, 15);
        assert_eq!(why(&c), ("idle", ""), "slots full, nothing to launch");

        // Every pending wake is held (interval), then one is not.
        put(&mut c, "captain", "pr-merged", None, "2026-12-07T10:01:00Z");
        put_pass(&mut c, "captain-test", "2026-12-07T10:00:00Z");
        assert_eq!(why(&c), ("held", "wakes"));
        assert_eq!(see(&c).holds, ["interval"]);
        let free = put(&mut c, "sentinel", "note", None, "2026-12-07T10:01:00Z");
        assert_eq!(why(&c), ("idle", ""), "the next tick delivers one");
        c.execute("DELETE FROM wakes WHERE id = ?1", [free])
            .unwrap();

        // Tasks that no pawn of a slot takes: forbidden, with a PR.
        let t = task(&mut c, "a:1", "cli");
        let set = |c: &Connection, col: &str, v: Option<&str>| {
            c.execute(
                &format!("UPDATE tasks SET {col} = ?1 WHERE id = ?2"),
                params![v, t],
            )
            .unwrap();
        };
        set(&c, "complexity", Some("forbidden"));
        assert_eq!(why(&c), ("held", "wakes"), "forbidden");
        set(&c, "complexity", Some("easy"));
        set(&c, "pr_url", Some("https://github.com/acme/app/pull/1"));
        assert_eq!(why(&c), ("held", "wakes"), "it has its PR");
        set(&c, "pr_url", None);
        assert_eq!(why(&c), ("held", "slots"), "before the wakes");
        c.execute("DELETE FROM prs WHERE pr_key LIKE '%/15'", [])
            .unwrap();
        assert_eq!(why(&c), ("held", "wakes"), "a slot is free");

        db::report_outage(&mut c, login::TOOL, "logged out", "log in", "timer").unwrap();
        full_slots(&c, 15);
        assert_eq!(why(&c), ("held", "login"), "before the slots");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
