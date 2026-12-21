//! `csb outcome`: after a task is merged, tells whether its signal is gone or persists.
//!
//! The merge day M is the UTC day of the last `state` event that moves the task to `merged`
//! (without that event: its creation, for a task created already merged). Its signals are the ones
//! the registry links to it (`signals.task_id`, else the same fingerprint, else a family with the same key).
//! Outcome, with G = `grace_days` and C = `calm_days`:
//! - `persistent`: a linked signal is seen on a day after M + G, at any time;
//! - `confirmed`: today is after M + G + C, and no linked signal is seen after M + G;
//! - `no-proof`: today is after M + G + C, and no signal is linked;
//! - `pending` otherwise: nothing is written.
//!
//! One `outcomes` row per merge; a second pass writes only the outcomes that change. A new
//! `persistent` writes an `outcome` event in the name of the `auditor` role and asks nothing: the
//! signal goes back to the due list (`signals`, reason `persistent`), and the arbiter declines it or
//! adds a follow-up task. A task that has a follow-up keeps its outcome; its signals go to the
//! last task of its chain.

use crate::config::{Config, Paths};
use crate::residents::AUDITOR_ROLE;
use crate::signals::{parse_day, today as utc_today};
use crate::{db, signals, AppError, Result};
use chrono::{Duration, NaiveDate};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

pub const CONFIRMED: &str = "confirmed";
pub const PERSISTENT: &str = "persistent";
pub const NO_PROOF: &str = "no-proof";
/// Computed outcome, never stored: the window is not over.
pub const PENDING: &str = "pending";
/// Options of the question that an older check after a merge asked: the first pass
/// after the upgrade closes such a question without effect.
const OLD_OPTIONS: [&str; 2] = ["Reopen", "Ignore"];
/// Why such a question is withdrawn.
const OLD_REASON: &str =
    "the check after a merge no longer asks: a signal back after a merge goes back to the due list";
/// States that tell that a proposal was accepted.
const WORK: [&str; 4] = ["ready", "in-progress", "in-review", "merged"];

/// Settings of `config.json`, key `outcome`.
#[derive(Deserialize, Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct Rules {
    /// Days after the merge when the signal can still be seen (deployment, late data).
    pub grace_days: i64,
    /// Days without the signal, after the grace, that confirm the effect.
    pub calm_days: i64,
}

impl Default for Rules {
    fn default() -> Self {
        Rules {
            grace_days: 2,
            calm_days: 7,
        }
    }
}

impl Rules {
    pub fn check(&self) -> Result<()> {
        if !(0..=30).contains(&self.grace_days) || !(1..=60).contains(&self.calm_days) {
            return Err(AppError::usage(format!(
                "config.json, outcome: grace_days from 0 to 30, calm_days from 1 to 60 ({self:?})"
            )));
        }
        Ok(())
    }

    fn label(&self) -> String {
        format!("grace={},calm={}", self.grace_days, self.calm_days)
    }
}

/// Arguments of `csb outcome`.
#[derive(clap::Args, Debug)]
pub struct Args {
    #[arg(long)]
    pub json: bool,
    /// Reference UTC day (tests).
    #[arg(long, hide = true)]
    pub today: Option<String>,
}

/// A merged task and the date of its merge.
pub struct Merge {
    pub task: db::Task,
    pub merged_at: String,
    pub day: NaiveDate,
}

/// Date of the last move to `merged` of each task, from its `state` events. A task
/// reopened since then keeps its date.
pub fn merge_events(conn: &Connection) -> Result<BTreeMap<i64, String>> {
    let mut stmt = conn.prepare(
        "SELECT task_id, at, body FROM events WHERE kind = 'state' AND body LIKE '%→ merged%' \
         ORDER BY at, id",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
        ))
    })?;
    let mut out = BTreeMap::new();
    for row in rows {
        let (id, at, body) = row?;
        if body
            .lines()
            .next()
            .is_some_and(|l| l.trim_end().ends_with(" → merged"))
        {
            out.insert(id, at);
        }
    }
    Ok(out)
}

/// The `merged` tasks, with the date and the UTC day of their merge.
pub fn merges(conn: &Connection) -> Result<Vec<Merge>> {
    let last = merge_events(conn)?;
    let tasks = db::list(conn, &["merged".to_string()], true, None, db::Scope::All)?;
    Ok(tasks
        .into_iter()
        .filter_map(|t| {
            let at = last
                .get(&t.id)
                .cloned()
                .unwrap_or_else(|| t.created_at.clone());
            let day = parse_day(at.get(..10).unwrap_or("")).ok()?;
            Some(Merge {
                task: t,
                merged_at: at,
                day,
            })
        })
        .collect())
}

/// Signals linked to a task: their fingerprints, and each day seen with a fingerprint seen that day.
#[derive(Default)]
struct Linked {
    fingerprints: Vec<String>,
    days: BTreeMap<NaiveDate, String>,
}

/// Signals linked to each task, by the registry rule (`signals::linked_task`).
fn linked(conn: &Connection) -> Result<BTreeMap<i64, Linked>> {
    let mut stmt =
        conn.prepare("SELECT id, fingerprint, family, task_id FROM signals ORDER BY id")?;
    let sigs: Vec<(i64, String, String, Option<i64>)> = stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut days = conn.prepare("SELECT day FROM signal_days WHERE signal_id = ?1")?;
    let mut out: BTreeMap<i64, Linked> = BTreeMap::new();
    for (id, fingerprint, family, task_id) in sigs {
        let Some(t) = signals::linked_task(conn, task_id, &[&fingerprint, &family])? else {
            continue;
        };
        let l = out.entry(t.id).or_default();
        for d in days.query_map([id], |r| r.get::<_, String>(0))? {
            if let Ok(d) = parse_day(&d?) {
                l.days.entry(d).or_insert_with(|| fingerprint.clone());
            }
        }
        l.fingerprints.push(fingerprint);
    }
    Ok(out)
}

/// Outcome of a merge on day `today`, with its detail.
fn judge(
    merged: NaiveDate,
    linked: Option<&Linked>,
    rules: &Rules,
    today: NaiveDate,
) -> (&'static str, String) {
    let grace_end = merged + Duration::days(rules.grace_days);
    let calm_end = grace_end + Duration::days(rules.calm_days);
    let elapsed = today > calm_end;
    match linked {
        Some(l) => {
            if let Some((d, e)) = l.days.iter().find(|(d, _)| **d > grace_end && **d <= today) {
                return (
                    PERSISTENT,
                    format!(
                        "Signal `{e}` seen again on {d}, {} day(s) after the merge of {merged} (grace: {} day(s)).",
                        (*d - merged).num_days(),
                        rules.grace_days
                    ),
                );
            }
            if elapsed {
                (
                    CONFIRMED,
                    format!(
                        "Signal absent from {} to {calm_end} (merged on {merged}).",
                        grace_end + Duration::days(1)
                    ),
                )
            } else {
                (PENDING, format!("Window open until {calm_end}."))
            }
        }
        None if elapsed => (NO_PROOF, "No signal linked to the task.".into()),
        None => (
            PENDING,
            format!("Window open until {calm_end}, no linked signal yet."),
        ),
    }
}

/// Date of an outcome: now, or the reference day of a test (midnight UTC).
fn stamp(today: NaiveDate) -> String {
    if today == utc_today() {
        db::now()
    } else {
        format!("{today}T00:00:00Z")
    }
}

/// Outcome of a merged task for this pass.
#[derive(Serialize, Debug, Clone)]
pub struct Outcome {
    pub task_id: i64,
    pub title: String,
    pub agent: String,
    pub merged_at: String,
    pub result: &'static str,
    /// Outcome stored before this pass.
    pub previous: Option<String>,
    pub changed: bool,
    pub detail: String,
    pub fingerprints: Vec<String>,
}

/// What a pass did.
#[derive(Serialize, Debug)]
pub struct Pass {
    pub today: String,
    pub rules: Rules,
    pub counts: BTreeMap<&'static str, usize>,
    pub results: Vec<Outcome>,
    /// Old "Reopen or Ignore" questions closed without effect by this pass (ids).
    pub closed: Vec<i64>,
}

/// Closes without effect the questions "Reopen or Ignore" of the `auditor` from before the
/// upgrade: an open one is withdrawn, an answered one handled. No task changes.
fn close_old_questions(conn: &mut Connection) -> Result<Vec<i64>> {
    let states = ["open".to_string(), "answered".to_string()];
    let mut out = Vec::new();
    for q in db::questions(conn, &states, Some(AUDITOR_ROLE))? {
        if q.options != OLD_OPTIONS {
            continue;
        }
        if q.state == "open" {
            db::write(conn, |tx| {
                db::withdraw_question_in(tx, q.id, AUDITOR_ROLE, Some(OLD_REASON)).map(|_| ())
            })?;
        } else {
            db::handle_question(conn, q.id, AUDITOR_ROLE)?;
        }
        out.push(q.id);
    }
    Ok(out)
}

/// Writes the outcome of a merge if it changes. A new `persistent` also writes the event.
/// Returns the outcome stored before, and true if the row changed.
fn store(
    conn: &mut Connection,
    m: &Merge,
    result: &str,
    detail: &str,
    fingerprints: &str,
    rules: &Rules,
    today: NaiveDate,
) -> Result<(Option<String>, bool)> {
    db::write(conn, |tx| {
        let prev: Option<String> = tx
            .query_row(
                "SELECT result FROM outcomes WHERE task_id = ?1 AND merged_at = ?2",
                params![m.task.id, m.merged_at],
                |r| r.get(0),
            )
            .optional()?;
        if prev.as_deref() == Some(result) {
            return Ok((prev, false));
        }
        tx.execute(
            "INSERT INTO outcomes (task_id, merged_at, rule, fingerprint, result, result_at, detail) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7) ON CONFLICT (task_id, merged_at) DO UPDATE SET \
             rule = excluded.rule, fingerprint = excluded.fingerprint, result = excluded.result, \
             result_at = excluded.result_at, detail = excluded.detail",
            params![
                m.task.id,
                m.merged_at,
                rules.label(),
                fingerprints,
                result,
                stamp(today),
                detail
            ],
        )?;
        if result == PERSISTENT {
            let body = format!("Outcome after the merge: persistent.\n\n{detail}");
            db::add_event(tx, m.task.id, "outcome", &body, AUDITOR_ROLE, None, None)?;
            db::touch(tx, m.task.id)?;
        }
        Ok((prev, true))
    })
}

/// A full pass: the old questions closed, then the outcome of each merged task without a
/// follow-up, and a pass in the activity feed when an outcome changes.
pub fn evaluate(conn: &mut Connection, rules: &Rules, today: NaiveDate) -> Result<Pass> {
    let closed = close_old_questions(conn)?;
    let links = linked(conn)?;
    let mut results = Vec::new();
    for m in merges(conn)?
        .into_iter()
        .filter(|m| m.task.followed_by.is_none())
    {
        let l = links.get(&m.task.id);
        let (result, detail) = judge(m.day, l, rules, today);
        let fingerprints: Vec<String> = l.map(|l| l.fingerprints.clone()).unwrap_or_default();
        let (previous, changed) = if result == PENDING {
            let prev: Option<String> = conn
                .query_row(
                    "SELECT result FROM outcomes WHERE task_id = ?1 AND merged_at = ?2",
                    params![m.task.id, m.merged_at],
                    |r| r.get(0),
                )
                .optional()?;
            (prev, false)
        } else {
            store(
                conn,
                &m,
                result,
                &detail,
                &fingerprints.join(", "),
                rules,
                today,
            )?
        };
        results.push(Outcome {
            task_id: m.task.id,
            title: m.task.title.clone(),
            agent: m.task.agent.clone(),
            merged_at: m.merged_at.clone(),
            result,
            previous,
            changed,
            detail,
            fingerprints,
        });
    }
    let mut counts: BTreeMap<&'static str, usize> = [CONFIRMED, PERSISTENT, NO_PROOF, PENDING]
        .into_iter()
        .map(|r| (r, 0))
        .collect();
    for o in &results {
        *counts.entry(o.result).or_default() += 1;
    }
    let changed: Vec<&Outcome> = results.iter().filter(|o| o.changed).collect();
    if !changed.is_empty() {
        let fresh = |r: &str| changed.iter().filter(|o| o.result == r).count();
        let summary = format!(
            "Outcomes after merge: {} confirmed, {} persistent, {} no proof; {} pending.",
            fresh(CONFIRMED),
            fresh(PERSISTENT),
            fresh(NO_PROOF),
            counts[PENDING]
        );
        db::publish_pass(
            conn,
            AUDITOR_ROLE,
            &summary,
            None,
            Some(db::PassOutcome::Work),
        )?;
    }
    Ok(Pass {
        today: today.to_string(),
        rules: *rules,
        counts,
        results,
        closed,
    })
}

pub fn run(paths: &Paths, args: Args, _author: &str) -> Result<u8> {
    let cfg = Config::load(paths)?;
    let today = match args.today.as_deref() {
        Some(d) => parse_day(d)?,
        None => utc_today(),
    };
    let mut conn = db::open(&paths.db())?;
    let pass = evaluate(&mut conn, &cfg.outcome, today)?;
    if args.json {
        println!("{}", serde_json::to_string_pretty(&pass)?);
        return Ok(0);
    }
    for o in &pass.results {
        println!(
            "{}\t{}{}\t{}",
            o.task_id,
            o.result,
            if o.changed { " (new)" } else { "" },
            o.title
        );
    }
    println!(
        "{} confirmed, {} persistent, {} no proof, {} pending; {} old question(s) closed.",
        pass.counts[CONFIRMED],
        pass.counts[PERSISTENT],
        pass.counts[NO_PROOF],
        pass.counts[PENDING],
        pass.closed.len()
    );
    Ok(0)
}

/// Stats of an agent, for the "Outcomes" tab.
#[derive(Serialize, Default, Debug, Clone, PartialEq)]
pub struct AgentStats {
    pub agent: String,
    /// All tasks of the agent.
    pub proposed: i64,
    /// Tasks moved to work (ready, in-progress, in-review or merged) at least once.
    pub accepted: i64,
    pub merged: i64,
    /// Median delay from creation to merge, in days.
    pub median_days: Option<f64>,
    pub confirmed: i64,
    pub persistent: i64,
    pub no_proof: i64,
    /// Merged tasks without an outcome for their last merge.
    pub pending: i64,
    /// `ignored` tasks.
    pub refused: i64,
    /// Refusals by reason (`closed_reason`, `no-reason` without a reason).
    pub reasons: BTreeMap<String, i64>,
}

fn days_between(from: &str, to: &str) -> Option<f64> {
    let a = chrono::DateTime::parse_from_rfc3339(from).ok()?;
    let b = chrono::DateTime::parse_from_rfc3339(to).ok()?;
    Some((b - a).num_minutes().max(0) as f64 / 1440.0)
}

fn median(mut v: Vec<f64>) -> Option<f64> {
    if v.is_empty() {
        return None;
    }
    v.sort_by(|a, b| a.total_cmp(b));
    let n = v.len();
    let m = if n % 2 == 1 {
        v[n / 2]
    } else {
        (v[n / 2 - 1] + v[n / 2]) / 2.0
    };
    Some((m * 10.0).round() / 10.0)
}

/// Last stored outcome of each task: (merge date, outcome).
pub fn latest(conn: &Connection) -> Result<BTreeMap<i64, (String, String)>> {
    let mut stmt =
        conn.prepare("SELECT task_id, merged_at, result FROM outcomes ORDER BY merged_at, id")?;
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
        ))
    })?;
    let mut out = BTreeMap::new();
    for row in rows {
        let (id, at, result) = row?;
        out.insert(id, (at, result));
    }
    Ok(out)
}

/// Stats per agent, served by `/api/board` (`results`), the agents in the order of their id.
pub fn stats(conn: &Connection, rules: &Rules) -> Result<Value> {
    let tasks = db::list(conn, &[], true, None, db::Scope::All)?;
    let mut reached = BTreeSet::new();
    let mut stmt = conn.prepare("SELECT task_id, body FROM events WHERE kind = 'state'")?;
    for row in stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))? {
        let (id, body) = row?;
        let to = body
            .lines()
            .next()
            .and_then(|l| l.rsplit(" → ").next())
            .unwrap_or("");
        if WORK.contains(&to.trim()) {
            reached.insert(id);
        }
    }
    let merged: BTreeMap<i64, String> = merges(conn)?
        .into_iter()
        .map(|m| (m.task.id, m.merged_at))
        .collect();
    let results = latest(conn)?;
    let mut by: BTreeMap<String, (AgentStats, Vec<f64>)> = BTreeMap::new();
    for t in &tasks {
        let (s, delays) = by.entry(t.agent.clone()).or_default();
        s.agent = t.agent.clone();
        s.proposed += 1;
        if WORK.contains(&t.state.as_str()) || reached.contains(&t.id) {
            s.accepted += 1;
        }
        if t.state == "ignored" {
            s.refused += 1;
            let r = if t.closed_reason.is_empty() {
                "no-reason"
            } else {
                &t.closed_reason
            };
            *s.reasons.entry(r.to_string()).or_default() += 1;
        }
        let current = merged.get(&t.id);
        if let Some(at) = current {
            s.merged += 1;
            delays.extend(days_between(&t.created_at, at));
        }
        match (results.get(&t.id), current) {
            (Some((at, _)), Some(cur)) if at != cur => s.pending += 1,
            (Some((_, r)), _) => match r.as_str() {
                CONFIRMED => s.confirmed += 1,
                PERSISTENT => s.persistent += 1,
                NO_PROOF => s.no_proof += 1,
                _ => {}
            },
            (None, Some(_)) => s.pending += 1,
            (None, None) => {}
        }
    }
    let agents: Vec<AgentStats> = by
        .into_values()
        .map(|(mut s, d)| {
            s.median_days = median(d);
            s
        })
        .collect();
    Ok(json!({ "rules": rules, "agents": agents }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(s: &str) -> NaiveDate {
        parse_day(s).unwrap()
    }

    fn task(c: &mut Connection, fingerprint: &str, agent: &str) -> i64 {
        let mut f = db::Fields::default();
        f.set("fingerprint", fingerprint);
        f.set("title", format!("fix: {fingerprint}"));
        f.set("agent", agent);
        f.set("complexity", "easy");
        db::add_task(c, f, "t").ok().unwrap()
    }

    fn set_state(c: &mut Connection, id: i64, state: &str) {
        let mut f = db::Fields::default();
        f.set("state", state);
        db::update_task(c, &id.to_string(), f, "cli", None).unwrap();
    }

    /// Moves the task to `merged` with an event dated on the given day.
    fn merge_on(c: &mut Connection, id: i64, day: &str) {
        set_state(c, id, "merged");
        c.execute(
            "UPDATE events SET at = ?1 WHERE task_id = ?2 AND kind = 'state' AND body LIKE '%→ merged'",
            params![format!("{day}T10:00:00Z"), id],
        )
        .unwrap();
    }

    fn see(c: &mut Connection, e: &str, fam: Option<&str>, day: &str, task: Option<&str>) {
        signals::note(
            c,
            &signals::Note {
                fingerprint: e,
                title: "t",
                ref_url: None,
                family: fam,
                count: 1,
                task,
                day: d(day),
                backlog: false,
            },
            "sentinel",
        )
        .unwrap();
    }

    fn result_of(p: &Pass, id: i64) -> &'static str {
        p.results.iter().find(|o| o.task_id == id).unwrap().result
    }

    fn rows(c: &Connection) -> i64 {
        c.query_row("SELECT count(*) FROM outcomes", [], |r| r.get(0))
            .unwrap()
    }

    #[test]
    fn confirmed_pending_and_no_proof() {
        let mut c = db::memory();
        let a = task(&mut c, "sentry:A", "sentinel");
        let b = task(&mut c, "perf:b", "sentinel");
        see(&mut c, "sentry:A", None, "2026-11-08", None);
        see(&mut c, "sentry:A", None, "2026-11-11", None);
        merge_on(&mut c, a, "2026-11-10");
        merge_on(&mut c, b, "2026-11-10");
        let r = Rules::default();
        let p = evaluate(&mut c, &r, d("2026-11-19")).unwrap();
        assert_eq!(result_of(&p, a), PENDING, "window until the 19th");
        assert_eq!(result_of(&p, b), PENDING);
        assert_eq!(rows(&c), 0, "nothing written while pending");
        let p = evaluate(&mut c, &r, d("2026-11-20")).unwrap();
        assert_eq!(result_of(&p, a), CONFIRMED, "seen during the grace only");
        assert_eq!(result_of(&p, b), NO_PROOF);
        assert_eq!(rows(&c), 2);
        assert!(db::events_of(&c, a)
            .unwrap()
            .iter()
            .all(|e| e.kind != "outcome"));
    }

    /// Spec `outcome` "Signal back after a merge": one event, no question, the task stays merged.
    #[test]
    fn persistent_writes_one_event_and_no_question() {
        let mut c = db::memory();
        let a = task(&mut c, "sentry:P", "sentinel");
        merge_on(&mut c, a, "2026-11-10");
        see(&mut c, "sentry:P", None, "2026-11-13", None);
        let r = Rules::default();
        let p = evaluate(&mut c, &r, d("2026-11-13")).unwrap();
        assert_eq!(result_of(&p, a), PERSISTENT, "before the end of the window");
        for day in ["2026-11-14", "2026-11-25"] {
            let p = evaluate(&mut c, &r, d(day)).unwrap();
            assert_eq!(result_of(&p, a), PERSISTENT);
            assert!(!p.results[0].changed, "idempotent");
        }
        assert_eq!(rows(&c), 1);
        assert_eq!(db::get(&c, a).unwrap().unwrap().state, "merged");
        let qs = db::questions(&c, &[], Some(AUDITOR_ROLE)).unwrap();
        assert!(qs.is_empty(), "no question of the auditor");
        let ev: Vec<_> = db::events_of(&c, a)
            .unwrap()
            .into_iter()
            .filter(|e| e.kind == "outcome")
            .collect();
        assert_eq!(ev.len(), 1);
        assert_eq!(ev[0].author, AUDITOR_ROLE);
        assert!(ev[0].body.contains("`sentry:P` seen again on 2026-11-13"));
    }

    #[test]
    fn confirmed_turns_persistent_when_the_signal_returns() {
        let mut c = db::memory();
        let a = task(&mut c, "sentry:R", "sentinel");
        see(&mut c, "sentry:R", None, "2026-11-01", None);
        merge_on(&mut c, a, "2026-11-02");
        let r = Rules::default();
        assert_eq!(
            result_of(&evaluate(&mut c, &r, d("2026-11-12")).unwrap(), a),
            CONFIRMED
        );
        see(&mut c, "sentry:R", None, "2026-11-20", None);
        let p = evaluate(&mut c, &r, d("2026-11-20")).unwrap();
        assert_eq!(result_of(&p, a), PERSISTENT);
        assert_eq!(p.results[0].previous.as_deref(), Some(CONFIRMED));
        assert_eq!(rows(&c), 1, "same row, updated");
    }

    #[test]
    fn linked_by_task_id_or_by_family() {
        let mut c = db::memory();
        let fam = task(&mut c, "debt:lint:x", "sweeper");
        let by_id = task(&mut c, "other:fingerprint", "sentinel");
        see(&mut c, "item:x:a", Some("debt:lint:x"), "2026-11-15", None);
        see(&mut c, "item:x:b", Some("debt:lint:x"), "2026-11-01", None);
        see(
            &mut c,
            "sentry:L",
            None,
            "2026-11-01",
            Some(&by_id.to_string()),
        );
        merge_on(&mut c, fam, "2026-11-05");
        merge_on(&mut c, by_id, "2026-11-05");
        let p = evaluate(&mut c, &Rules::default(), d("2026-11-20")).unwrap();
        assert_eq!(result_of(&p, fam), PERSISTENT, "family member seen again");
        let o = p.results.iter().find(|o| o.task_id == fam).unwrap();
        assert_eq!(o.fingerprints, vec!["item:x:a", "item:x:b"]);
        assert_eq!(result_of(&p, by_id), CONFIRMED, "linked by --task");
    }

    #[test]
    fn rules_from_config() {
        let mut c = db::memory();
        let a = task(&mut c, "sentry:Q", "sentinel");
        let b = task(&mut c, "sentry:I", "sentinel");
        merge_on(&mut c, a, "2026-11-10");
        merge_on(&mut c, b, "2026-11-10");
        see(&mut c, "sentry:Q", None, "2026-11-11", None);
        see(&mut c, "sentry:I", None, "2026-11-11", None);
        let strict = Rules {
            grace_days: 0,
            calm_days: 3,
        };
        let p = evaluate(&mut c, &strict, d("2026-11-11")).unwrap();
        assert_eq!(result_of(&p, a), PERSISTENT, "grace of 0 days");
        assert_eq!(result_of(&p, b), PERSISTENT);
        let s = stats(&c, &strict).unwrap();
        let sentinel = &s["agents"][0];
        assert_eq!(
            (sentinel["merged"].as_i64(), sentinel["persistent"].as_i64()),
            (Some(2), Some(2))
        );
        assert!(Rules {
            grace_days: -1,
            calm_days: 7
        }
        .check()
        .is_err());
        assert!(serde_json::from_str::<Rules>(r#"{"grace": 2}"#).is_err());
    }

    /// Spec `outcome` "Question from before the upgrade": an open and an answered "Reopen or
    /// Ignore" question of the auditor close at the first pass; the tasks keep their state.
    #[test]
    fn old_questions_close_without_effect() {
        let mut c = db::memory();
        let a = task(&mut c, "sentry:O", "sentinel");
        let b = task(&mut c, "sentry:N", "sentinel");
        merge_on(&mut c, a, "2026-11-10");
        merge_on(&mut c, b, "2026-11-10");
        let options = OLD_OPTIONS.map(String::from);
        let ask = |c: &mut Connection, t: i64| {
            db::ask_question(
                c,
                Some(&t.to_string()),
                None,
                &format!("The signal of task {t} returns after its merge. Reopen the task?"),
                "",
                &options,
                None,
                None,
                AUDITOR_ROLE,
            )
            .unwrap()
            .unwrap()
        };
        let open = ask(&mut c, a);
        let answered = ask(&mut c, b);
        db::answer_question(&mut c, answered, Some(1), None, "board").unwrap();
        let other = db::ask_question(
            &mut c,
            Some(&a.to_string()),
            None,
            "Another question?",
            "",
            &[],
            None,
            None,
            AUDITOR_ROLE,
        )
        .unwrap()
        .unwrap();
        let p = evaluate(&mut c, &Rules::default(), d("2026-11-11")).unwrap();
        assert_eq!(p.closed, vec![open, answered]);
        let states: Vec<(i64, String)> = db::questions(&c, &[], Some(AUDITOR_ROLE))
            .unwrap()
            .into_iter()
            .map(|q| (q.id, q.state))
            .collect();
        assert_eq!(states, vec![(other, "open".to_string())], "{states:?}");
        assert_eq!(db::get(&c, a).unwrap().unwrap().state, "merged");
        assert_eq!(
            db::get(&c, b).unwrap().unwrap().state,
            "merged",
            "Reopen not applied"
        );
        let p = evaluate(&mut c, &Rules::default(), d("2026-11-12")).unwrap();
        assert!(p.closed.is_empty(), "closed once");
    }

    /// Spec `signals` "Second try merged": the follow-up takes the signals of the first task of
    /// its chain; the first task keeps its outcome.
    #[test]
    fn follow_up_gets_the_signals_of_its_chain() {
        let mut c = db::memory();
        let a = task(&mut c, "sentry:F", "sentinel");
        see(&mut c, "sentry:F", None, "2026-11-01", None);
        merge_on(&mut c, a, "2026-11-02");
        see(&mut c, "sentry:F", None, "2026-11-06", None);
        let r = Rules::default();
        assert_eq!(
            result_of(&evaluate(&mut c, &r, d("2026-11-06")).unwrap(), a),
            PERSISTENT
        );
        let mut f = db::Fields::default();
        f.set("title", "fix: second try");
        f.set("complexity", "easy");
        let b = match db::add_follow_up(&mut c, &a.to_string(), f, "board") {
            Ok(b) => b,
            Err(db::AddError::Other(e)) => panic!("{}", e.message),
            Err(db::AddError::Duplicate(t)) => panic!("duplicate {}", t.id),
        };
        merge_on(&mut c, b, "2026-11-10");
        see(&mut c, "sentry:F", None, "2026-11-14", None);
        let p = evaluate(&mut c, &r, d("2026-11-14")).unwrap();
        assert_eq!(result_of(&p, b), PERSISTENT, "the second try");
        let o = p.results.iter().find(|o| o.task_id == b).unwrap();
        assert_eq!(o.fingerprints, vec!["sentry:F"]);
        assert!(
            p.results.iter().all(|o| o.task_id != a),
            "the first try keeps its stored outcome"
        );
        assert_eq!(latest(&c).unwrap()[&a].1, PERSISTENT);
    }

    #[test]
    fn stats_per_agent() {
        let mut c = db::memory();
        let a = task(&mut c, "a", "sentinel");
        let b = task(&mut c, "b", "sentinel");
        let x = task(&mut c, "x", "sentinel");
        let y = task(&mut c, "y", "sentinel");
        task(&mut c, "z", "sentinel");
        task(&mut c, "o", "listener");
        set_state(&mut c, a, "ready");
        merge_on(&mut c, a, "2026-11-12");
        merge_on(&mut c, b, "2026-11-14");
        c.execute(
            "UPDATE tasks SET created_at = '2026-11-10T10:00:00Z' WHERE id IN (?1, ?2)",
            params![a, b],
        )
        .unwrap();
        let mut f = db::Fields::default();
        f.set("state", "ignored");
        f.set("closed_reason", "duplicate");
        db::update_task(&mut c, &x.to_string(), f, "board", None).unwrap();
        set_state(&mut c, y, "ignored");
        evaluate(&mut c, &Rules::default(), d("2026-11-22")).unwrap();
        let s = stats(&c, &Rules::default()).unwrap();
        let agents = s["agents"].as_array().unwrap();
        assert_eq!(agents.len(), 2);
        let sentinel: AgentStats = AgentStats {
            agent: "sentinel".into(),
            proposed: 5,
            accepted: 2,
            merged: 2,
            median_days: Some(3.0),
            confirmed: 0,
            persistent: 0,
            no_proof: 1,
            pending: 1,
            refused: 2,
            reasons: [("duplicate".to_string(), 1), ("no-reason".to_string(), 1)]
                .into_iter()
                .collect(),
        };
        assert_eq!(agents[1], serde_json::to_value(&sentinel).unwrap());
        assert_eq!(s["rules"]["calm_days"], 7);
    }
}
