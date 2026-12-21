//! Signal registry: each agent notes what it sees; csb counts the days and decides.
//!
//! A signal is seen on a day (UTC) with a count. It becomes due when it is seen on `min_days`
//! distinct days out of the last `window_days`; a family becomes due when `family_min`
//! fingerprints of the family are active in the window. A muted signal, or a signal linked to a
//! task, is never due, except when the linked task is paused (`paused`) for `resume_days` days:
//! the signal then proposes to resume it (`reason: resumed`). A declined signal counts only the
//! days after its decline (`reason: declined`). A closed linked task stops holding the signal when
//! it is `ignored` and a decline came after its close, or `merged` with a `persistent` outcome
//! (`reason: persistent`): the arbiter then adds a follow-up task or declines the signal.
//!
//! A backlog signal (a debt count seen each day, noted by a `backlog` collect) is never due,
//! neither the signal nor its family: its state is `backlog`.

use crate::config::{SignalRules, Thresholds};
use crate::{db, residents};
use crate::{AppError, Result};
use chrono::{Duration, NaiveDate};
use rusqlite::{params, Connection, OptionalExtension, Row};
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

pub const TITLE_MAX: usize = 240;
pub const KEY_MAX: usize = 300;
pub const REF_MAX: usize = 1024;
pub const COUNT_MAX: i64 = 1_000_000;
/// Days shown by the page and by `list` without `--all`.
pub const HISTORY_DAYS: i64 = 14;
/// Day lines copied into the `Facts` of a task created from a signal.
const FACT_DAYS: usize = 60;
/// Weight of the days seen in the strength of a signal: the share of the window.
const STRENGTH_DAYS: f64 = 40.0;
/// Weight of the rank of its intensity among the signals of its own source.
const STRENGTH_RANK: f64 = 60.0;

/// Source of a signal: its fingerprint up to the first `:`.
pub fn source_of(fingerprint: &str) -> &str {
    fingerprint.split(':').next().unwrap_or(fingerprint)
}

/// Strength from 0 to 100: `days` seen out of `window` days, and the rank share (0 to 1) of its
/// intensity in its source, the sum divided by one plus its `declines`. A signal not seen in the
/// window has the strength 0.
pub fn strength_of(days: i64, window: i64, rank_share: f64, declines: i64) -> i64 {
    if days <= 0 || window <= 0 {
        return 0;
    }
    let share = days.min(window) as f64 / window as f64;
    let base = STRENGTH_DAYS * share + STRENGTH_RANK * rank_share.clamp(0.0, 1.0);
    (base / (1 + declines.max(0)) as f64).round() as i64
}

pub fn today() -> NaiveDate {
    chrono::Utc::now().date_naive()
}

pub fn parse_day(s: &str) -> Result<NaiveDate> {
    NaiveDate::parse_from_str(s.trim(), "%Y-%m-%d")
        .map_err(|_| AppError::usage(format!("invalid day: {s} (YYYY-MM-DD)")))
}

fn day_str(d: NaiveDate) -> String {
    d.format("%Y-%m-%d").to_string()
}

/// First day of a window of `n` days that ends today.
fn since(today: NaiveDate, n: i64) -> String {
    day_str(today - Duration::days(n - 1))
}

#[derive(Serialize, Clone, Debug)]
pub struct Signal {
    pub id: i64,
    pub fingerprint: String,
    pub agent: String,
    pub title: String,
    #[serde(rename = "ref")]
    pub ref_url: Option<String>,
    pub family: String,
    pub first_day: String,
    pub last_day: String,
    pub task_id: Option<i64>,
    pub muted_at: Option<String>,
    pub muted_by: Option<String>,
    /// Backlog signal: never due, neither by recurrence nor by family.
    pub backlog: bool,
}

const SIGNAL_SELECT: &str = "SELECT id, fingerprint, agent, title, ref_url, family, first_day, \
    last_day, task_id, muted_at, muted_by, backlog FROM signals";

impl Signal {
    fn from_row(r: &Row) -> rusqlite::Result<Signal> {
        Ok(Signal {
            id: r.get(0)?,
            fingerprint: r.get(1)?,
            agent: r.get(2)?,
            title: r.get(3)?,
            ref_url: r.get(4)?,
            family: r.get(5)?,
            first_day: r.get(6)?,
            last_day: r.get(7)?,
            task_id: r.get(8)?,
            muted_at: r.get(9)?,
            muted_by: r.get(10)?,
            backlog: r.get::<_, i64>(11)? != 0,
        })
    }
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
pub struct Day {
    pub day: String,
    pub count: i64,
}

/// A note of an agent: what it saw, on the day it saw it.
pub struct Note<'a> {
    pub fingerprint: &'a str,
    pub title: &'a str,
    pub ref_url: Option<&'a str>,
    /// `Some("")` clears the family; `None` keeps it.
    pub family: Option<&'a str>,
    pub count: i64,
    pub task: Option<&'a str>,
    pub day: NaiveDate,
    /// Note of a backlog collect: marks the signal, an ordinary note does not clear the mark.
    pub backlog: bool,
}

fn one_line(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Fingerprint or family key: one line without a control character, `KEY_MAX` characters at most.
fn check_key(what: &str, k: &str, allow_empty: bool) -> Result<String> {
    let k = k.trim();
    let n = k.chars().count();
    if (n == 0 && !allow_empty) || n > KEY_MAX || k.chars().any(char::is_control) {
        return Err(AppError::usage(format!(
            "{what}: one line of 1 to {KEY_MAX} characters ({n})"
        )));
    }
    Ok(k.to_string())
}

/// Agents that note signals: the `notes_signals` residents of the registry.
pub fn check_noter(agent: &str) -> Result<()> {
    let residents = residents::get();
    if residents.is_noter(agent) {
        return Ok(());
    }
    Err(AppError::usage(format!(
        "agent of a signal: {} (got '{agent}')",
        residents.noters().join(", ")
    )))
}

/// Values of a note, checked.
struct Checked {
    fingerprint: String,
    family: Option<String>,
    title: String,
    ref_url: Option<String>,
    day: String,
}

/// Checks a note without writing anything (same rules as `note`), and returns the normalized fingerprint.
pub fn check_note(n: &Note, author: &str) -> Result<String> {
    Ok(validate(n, author)?.fingerprint)
}

fn validate(n: &Note, author: &str) -> Result<Checked> {
    check_noter(author).map_err(|_| {
        AppError::usage(format!(
            "signal note: the author is the agent that saw the signal (--author {}), not '{author}'",
            residents::get().noters().join(" | ")
        ))
    })?;
    validate_fields(n)
}

/// Agent of a note: the author, a `notes_signals` resident. For a family that a rule of the config
/// opens (`signals.families.<name>.open`), any agent of the board and the operator may note it,
/// and the agent is the owner of the rule.
fn note_agent(conn: &Connection, n: &Note, author: &str, rules: &SignalRules) -> Result<String> {
    let family = n.family.map(str::trim).unwrap_or("");
    let Some(owner) = rules.open_owner(family) else {
        validate(n, author)?;
        return Ok(author.to_string());
    };
    if db::is_operator(author) || db::is_board_agent(conn, author)? {
        return Ok(owner.to_string());
    }
    Err(AppError::usage(format!(
        "signal note: the family {family} is open to the agents of the board and the operator ({}), \
         not '{author}'",
        db::board_agent_forms().join(", ")
    )))
}

fn validate_fields(n: &Note) -> Result<Checked> {
    let fingerprint = check_key("fingerprint", n.fingerprint, false)?;
    let family = n
        .family
        .map(|f| check_key("--family", f, true))
        .transpose()?;
    let title = one_line(n.title);
    let len = title.chars().count();
    if len == 0 || len > TITLE_MAX {
        return Err(AppError::usage(format!(
            "--title: one line of 1 to {TITLE_MAX} characters ({len})"
        )));
    }
    let ref_url = n.ref_url.map(str::trim).filter(|u| !u.is_empty());
    if let Some(u) = ref_url {
        if !(u.starts_with("https://") || u.starts_with("http://"))
            || u.contains(char::is_whitespace)
            || u.len() > REF_MAX
        {
            return Err(AppError::usage(format!(
                "--ref: an http(s) URL without spaces, {REF_MAX} characters at most"
            )));
        }
    }
    if !(1..=COUNT_MAX).contains(&n.count) {
        return Err(AppError::usage(format!(
            "--count: from 1 to {COUNT_MAX} ({})",
            n.count
        )));
    }
    if n.day > today() {
        return Err(AppError::usage(format!(
            "day in the future: {}",
            day_str(n.day)
        )));
    }
    Ok(Checked {
        fingerprint,
        family,
        title,
        ref_url: ref_url.map(str::to_string),
        day: day_str(n.day),
    })
}

/// `note` with the default rules (no open family).
#[cfg(test)]
pub fn note(conn: &mut Connection, n: &Note, author: &str) -> Result<(Signal, i64)> {
    note_by(conn, n, author, &SignalRules::default())
}

/// Notes a seen signal. Two notes on the same day keep the highest count. The agent of the signal
/// is its first author, or the owner of an open family (`note_agent`). Returns the signal and the
/// count of the day.
pub fn note_by(
    conn: &mut Connection,
    n: &Note,
    author: &str,
    rules: &SignalRules,
) -> Result<(Signal, i64)> {
    let agent = note_agent(conn, n, author, rules)?;
    let Checked {
        fingerprint,
        family,
        title,
        ref_url,
        day,
    } = validate_fields(n)?;
    db::write(conn, |tx| {
        let task_id = n
            .task
            .map(|t| db::resolve(tx, t))
            .transpose()?
            .map(|t| t.id);
        let id: i64 = tx.query_row(
            "INSERT INTO signals (fingerprint, agent, title, ref_url, family, first_day, last_day, task_id, backlog) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6, ?7, ?9) \
             ON CONFLICT (fingerprint) DO UPDATE SET title = excluded.title, \
             ref_url = coalesce(excluded.ref_url, signals.ref_url), \
             family = CASE WHEN ?8 THEN excluded.family ELSE signals.family END, \
             first_day = min(signals.first_day, excluded.first_day), \
             last_day = max(signals.last_day, excluded.last_day), \
             task_id = coalesce(excluded.task_id, signals.task_id), \
             backlog = max(signals.backlog, excluded.backlog) RETURNING id",
            params![
                fingerprint,
                agent,
                title,
                ref_url,
                family.as_deref().unwrap_or(""),
                day,
                task_id,
                family.is_some(),
                n.backlog
            ],
            |r| r.get(0),
        )?;
        let count: i64 = tx.query_row(
            "INSERT INTO signal_days (signal_id, day, count) VALUES (?1, ?2, ?3) \
             ON CONFLICT (signal_id, day) DO UPDATE SET count = max(signal_days.count, excluded.count) \
             RETURNING count",
            params![id, day, n.count],
            |r| r.get(0),
        )?;
        let s = tx.query_row(
            &format!("{SIGNAL_SELECT} WHERE id = ?1"),
            [id],
            Signal::from_row,
        )?;
        Ok((s, count))
    })
}

fn all(conn: &Connection) -> Result<Vec<Signal>> {
    let mut stmt = conn.prepare(&format!("{SIGNAL_SELECT} ORDER BY last_day DESC, id DESC"))?;
    let rows = stmt.query_map([], Signal::from_row)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Days of each signal since `from` (included): id → day → count.
fn days_since(conn: &Connection, from: &str) -> Result<BTreeMap<i64, BTreeMap<String, i64>>> {
    let mut stmt = conn.prepare("SELECT signal_id, day, count FROM signal_days WHERE day >= ?1")?;
    let mut out: BTreeMap<i64, BTreeMap<String, i64>> = BTreeMap::new();
    let rows = stmt.query_map([from], |r| {
        Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get(2)?))
    })?;
    for row in rows {
        let (id, day, count) = row?;
        out.entry(id).or_default().insert(day, count);
    }
    Ok(out)
}

/// The full history of a signal, the most recent day first.
fn history(conn: &Connection, id: i64) -> Result<Vec<Day>> {
    let mut stmt =
        conn.prepare("SELECT day, count FROM signal_days WHERE signal_id = ?1 ORDER BY day DESC")?;
    let rows = stmt.query_map([id], |r| {
        Ok(Day {
            day: r.get(0)?,
            count: r.get(1)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// The mute that covers a signal: on the signal itself, else on its family.
#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
pub struct Mute {
    /// `signal` or `family`.
    pub on: &'static str,
    /// The fingerprint of the signal, or the key of the family.
    pub key: String,
    pub at: String,
}

impl Mute {
    /// The line of `csb signal note` for a muted signal: what the sensor does next.
    pub fn line(&self) -> String {
        let on = match self.on {
            "family" => format!("family {}", self.key),
            _ => "signal".to_string(),
        };
        format!(
            "muted since {} ({on}): stop noting it, exclude it at the source",
            day_of(&self.at)
        )
    }
}

/// The mute of a signal (`Some`) or of its family, `None` when neither is muted. A read.
pub fn mute_of(conn: &Connection, s: &Signal) -> Result<Option<Mute>> {
    if let Some(at) = &s.muted_at {
        return Ok(Some(Mute {
            on: "signal",
            key: s.fingerprint.clone(),
            at: at.clone(),
        }));
    }
    if s.family.is_empty() {
        return Ok(None);
    }
    let at: Option<String> = conn
        .query_row(
            "SELECT muted_at FROM signal_families WHERE family = ?1",
            [&s.family],
            |r| r.get(0),
        )
        .optional()?;
    Ok(at.map(|at| Mute {
        on: "family",
        key: s.family.clone(),
        at,
    }))
}

fn muted_families(conn: &Connection) -> Result<BTreeSet<String>> {
    let mut stmt = conn.prepare("SELECT family FROM signal_families")?;
    let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Linked task: the task `task_id`, else the first task whose fingerprint is in `keys`; then the
/// last task of its chain of tries (a follow-up of a follow-up…). An epic made from one of the
/// keys (fingerprint `epic:<key>`, `create_epic`) wins when it is more recent than that task.
pub(crate) fn linked_task(
    conn: &Connection,
    task_id: Option<i64>,
    keys: &[&str],
) -> Result<Option<db::Task>> {
    let mut found = task_id.map(|id| db::get(conn, id)).transpose()?.flatten();
    for k in keys.iter().filter(|k| !k.is_empty()) {
        if found.is_some() {
            break;
        }
        found = db::find(conn, k)?;
    }
    let found = found.map(|t| db::chain_end(conn, t)).transpose()?;
    let mut epic: Option<db::Task> = None;
    for k in keys.iter().filter(|k| !k.is_empty()) {
        if let Some(e) = db::find(conn, &epic_key(k))? {
            if epic.as_ref().is_none_or(|x| e.id > x.id) {
                epic = Some(e);
            }
        }
    }
    Ok(match (found, epic) {
        (Some(t), Some(e)) if e.id > t.id => Some(e),
        (Some(t), _) => Some(t),
        (None, e) => e,
    })
}

/// Fingerprint of the epic made from a signal or a family key.
pub fn epic_key(key: &str) -> String {
    format!("epic:{key}")
}

/// The last decline of a key (`csb signal decline`): its date and the number of declines.
struct Declined {
    at: String,
    count: i64,
}

/// The last decline of each key, with its count.
fn declines(conn: &Connection) -> Result<BTreeMap<String, Declined>> {
    let mut stmt = conn.prepare("SELECT key, at, count FROM signal_declines")?;
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            Declined {
                at: r.get(1)?,
                count: r.get(2)?,
            },
        ))
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// The declines that lower the strength: none for a signal or a family back after a merge
/// (`persistent`), the crew took it since its declines (design D4).
fn penalty(declines: i64, freed: Option<&Freed>) -> i64 {
    match freed {
        Some(f) if f.reason == "persistent" => 0,
        _ => declines,
    }
}

/// UTC day of a date `YYYY-MM-DDTHH:MM:SSZ`.
fn day_of(at: &str) -> String {
    at.get(..10).unwrap_or("").to_string()
}

/// A closed linked task that no longer keeps the signal from being due: a `merged` task whose
/// check after the merge says `persistent`, or an `ignored` task closed before a decline.
#[derive(Serialize, Clone, Debug)]
pub struct Freed {
    /// `persistent` (seen again after the merge) or `declined` (declined after the close).
    pub reason: &'static str,
    pub task_id: i64,
    /// State of the closed task: `merged` or `ignored`.
    pub task_state: String,
    /// Date of its close.
    pub closed_at: String,
}

/// What the rule counts for a signal or a family: its link, the day after which a seen day counts
/// (a decline, a merge plus the grace), and the closed task that no longer holds it.
struct Rule {
    link: Link,
    after: Option<String>,
    freed: Option<Freed>,
}

/// Date of the merge of a `merged` task whose stored outcome for this merge is `persistent`.
fn persistent_merge(conn: &Connection, t: &db::Task) -> Result<Option<String>> {
    let merged_at = db::entered_at(conn, t, "merged")?;
    let result: Option<String> = conn
        .query_row(
            "SELECT result FROM outcomes WHERE task_id = ?1 AND merged_at = ?2",
            params![t.id, merged_at],
            |r| r.get(0),
        )
        .optional()?;
    Ok((result.as_deref() == Some(crate::outcome::PERSISTENT)).then_some(merged_at))
}

/// The rule of a signal or a family with its linked task, its pause and its last decline. A
/// decline counts only from the day after it. An `ignored` task frees the signal after a decline
/// newer than its close; a `merged` task frees it when its outcome is `persistent`, from the day
/// after the merge day plus the grace days. Any other linked task keeps its effect.
fn rule_of(
    conn: &Connection,
    task: Option<&db::Task>,
    pause: Option<&Pause>,
    declined: Option<&str>,
    rules: &SignalRules,
) -> Result<Rule> {
    let decline_day = declined.map(day_of);
    let held = |link| Rule {
        link,
        after: None,
        freed: None,
    };
    let Some(t) = task else {
        return Ok(Rule {
            link: Link::None,
            after: decline_day,
            freed: None,
        });
    };
    let freed = |reason, closed_at: &str| Freed {
        reason,
        task_id: t.id,
        task_state: t.state.clone(),
        closed_at: closed_at.to_string(),
    };
    match t.state.as_str() {
        "ignored" => {
            let closed = db::entered_at(conn, t, "ignored")?;
            Ok(match declined {
                Some(d) if d >= closed.as_str() => Rule {
                    link: Link::None,
                    after: decline_day,
                    freed: Some(freed("declined", &closed)),
                },
                _ => held(Link::Task),
            })
        }
        "merged" => {
            let Some(merged) = persistent_merge(conn, t)? else {
                return Ok(held(Link::Task));
            };
            let grace_end = parse_day(&day_of(&merged))
                .map(|d| day_str(d + Duration::days(rules.grace_days)))
                .unwrap_or_default();
            let (reason, after) = match (declined, decline_day) {
                (Some(d), Some(day)) if d >= merged.as_str() => ("declined", grace_end.max(day)),
                _ => ("persistent", grace_end),
            };
            Ok(Rule {
                link: Link::None,
                after: Some(after),
                freed: Some(freed(reason, &merged)),
            })
        }
        _ => Ok(held(link_of(task, pause, rules))),
    }
}

/// Days of `days` from `from` to `to` (included) and after the day `after` (excluded).
fn seen_after(days: &BTreeMap<String, i64>, from: &str, to: &str, after: Option<&str>) -> i64 {
    days.range(from.to_string()..=to.to_string())
        .filter(|(d, _)| after.is_none_or(|a| d.as_str() > a))
        .count() as i64
}

/// Sum of the counts of `days` from `from` to `to` (included) and after the day `after` (excluded).
fn count_after(days: &BTreeMap<String, i64>, from: &str, to: &str, after: Option<&str>) -> i64 {
    days.range(from.to_string()..=to.to_string())
        .filter(|(d, _)| after.is_none_or(|a| d.as_str() > a))
        .map(|(_, n)| n)
        .sum()
}

/// Intensity of a signal: its count over the days that count, divided by these days.
fn intensity(volume: i64, counted: i64) -> f64 {
    if counted <= 0 {
        0.0
    } else {
        volume as f64 / counted as f64
    }
}

/// Rank share of `x` in `pool` (which holds `x`): the part with a lower value, plus half of the
/// part with the same value. One half when every value is the same.
fn rank_share(pool: &[f64], x: f64) -> f64 {
    if pool.is_empty() {
        return 0.0;
    }
    let lower = pool.iter().filter(|m| **m < x).count() as f64;
    let same = pool.iter().filter(|m| **m == x).count() as f64;
    (lower + same / 2.0) / pool.len() as f64
}

/// Strength of each signal: the days that count over the window, then the rank share of its
/// intensity among the signals of its source seen in the window, divided by one plus its declines.
/// An intensity is only compared with intensities of the same source.
fn set_strengths(signals: &mut [SignalView], volumes: &[i64]) {
    let intensities: Vec<f64> = signals
        .iter()
        .zip(volumes)
        .map(|(v, n)| intensity(*n, v.counted))
        .collect();
    let mut pools: BTreeMap<&str, Vec<f64>> = BTreeMap::new();
    for (v, x) in signals.iter().zip(&intensities) {
        if v.seen > 0 {
            pools
                .entry(source_of(&v.signal.fingerprint))
                .or_default()
                .push(*x);
        }
    }
    let strengths: Vec<i64> = signals
        .iter()
        .zip(&intensities)
        .map(|(v, x)| {
            let pool = pools
                .get(source_of(&v.signal.fingerprint))
                .map(Vec::as_slice)
                .unwrap_or(&[]);
            strength_of(
                v.counted,
                v.thresholds.window_days,
                rank_share(pool, *x),
                v.declines,
            )
        })
        .collect();
    for (v, s) in signals.iter_mut().zip(strengths) {
        v.strength = s;
    }
}

/// Paused linked task: pause date, days since the pause, days on which the signal (or a member
/// of the family) was seen since the pause.
#[derive(Serialize, Clone, Debug)]
pub struct Pause {
    pub task_id: i64,
    pub paused_at: String,
    pub days: i64,
    pub seen: i64,
}

/// Link of a signal with a task, for the rule.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Link {
    None,
    Task,
    /// Task paused for at least `resume_days` days: its resume can be proposed.
    Resumable,
}

/// State of a signal or a family. A backlog is never due. A linked task makes it `task`, except
/// a task paused for long enough: the signal becomes due again if the rule passes.
fn state_of(muted: bool, backlog: bool, link: Link, passes: bool) -> &'static str {
    if muted {
        "muted"
    } else if backlog {
        "backlog"
    } else if link == Link::Task || (link == Link::Resumable && !passes) {
        "task"
    } else if passes {
        "due"
    } else {
        "weak"
    }
}

/// Pause of the linked task, with the count of days seen since the pause (`ids`: the signal, or
/// the members of the family).
fn pause_of(
    conn: &Connection,
    task: Option<&db::Task>,
    ids: &[i64],
    today: NaiveDate,
) -> Result<Option<Pause>> {
    let Some(t) = task.filter(|t| t.is_paused()) else {
        return Ok(None);
    };
    let at = t.paused_at.clone().unwrap_or_default();
    let Ok(day) = parse_day(at.get(..10).unwrap_or("")) else {
        return Ok(None);
    };
    let (from, to) = (day_str(day), day_str(today));
    let mut seen = BTreeSet::new();
    let mut stmt = conn
        .prepare("SELECT day FROM signal_days WHERE signal_id = ?1 AND day >= ?2 AND day <= ?3")?;
    for id in ids {
        let rows = stmt.query_map(params![id, from, to], |r| r.get::<_, String>(0))?;
        for d in rows {
            seen.insert(d?);
        }
    }
    Ok(Some(Pause {
        task_id: t.id,
        paused_at: at,
        days: (today - day).num_days(),
        seen: seen.len() as i64,
    }))
}

fn link_of(task: Option<&db::Task>, pause: Option<&Pause>, rules: &SignalRules) -> Link {
    match (task, pause) {
        (None, _) => Link::None,
        (Some(_), Some(p)) if p.days >= rules.resume_days => Link::Resumable,
        (Some(_), _) => Link::Task,
    }
}

#[derive(Serialize, Clone, Debug)]
pub struct SignalView {
    #[serde(flatten)]
    pub signal: Signal,
    /// `weak`, `due`, `backlog`, `task` or `muted`.
    pub state: &'static str,
    /// Days seen in the window of the agent.
    pub seen: i64,
    /// Days seen in the last 14 days.
    pub seen14: i64,
    pub thresholds: Thresholds,
    pub family_muted: bool,
    pub linked_task: Option<i64>,
    pub task_state: Option<String>,
    /// Pause of the linked task, if it is `paused`.
    pub pause: Option<Pause>,
    /// Recent days (window and 14 days), from the oldest to the most recent.
    pub days: Vec<Day>,
    /// Current annotation (`csb signal annotate`), none when absent or cleared.
    pub annotation: Option<Annotation>,
    /// Date of the last decline of the signal or of its family, none without a decline.
    pub declined_at: Option<String>,
    /// Declines that lower the strength: of the fingerprint plus of the family key, 0 when the
    /// signal is back after a merge (`persistent`).
    pub declines: i64,
    /// Days that count for the rule: the days of the window after a decline or a merge.
    pub counted: i64,
    /// Closed linked task that no longer keeps the signal from being due.
    pub freed: Option<Freed>,
    /// From 0 to 100: the days that count and the rank of its intensity in its source, divided by
    /// one plus its declines.
    pub strength: i64,
}

#[derive(Serialize, Clone, Debug)]
pub struct FamilyView {
    pub family: String,
    /// Agent of the most recently seen member.
    pub agent: String,
    pub state: &'static str,
    /// At least one member is a backlog: the family is never due.
    pub backlog: bool,
    /// Fingerprints seen in the window of the agent.
    pub active: i64,
    pub thresholds: Thresholds,
    pub muted: bool,
    pub linked_task: Option<i64>,
    pub task_state: Option<String>,
    /// Pause of the linked task, if it is `paused`.
    pub pause: Option<Pause>,
    /// Fingerprints of the members, the most recent first.
    pub members: Vec<String>,
    /// Current annotation of the family key, none when absent or cleared.
    pub annotation: Option<Annotation>,
    /// Date of the last decline of the family key, none without a decline.
    pub declined_at: Option<String>,
    /// Declines of the family key, 0 when the family is back after a merge (`persistent`).
    pub declines: i64,
    /// Fingerprints that count for the rule: active after a decline or a merge.
    pub counted: i64,
    /// Closed linked task that no longer keeps the family from being due.
    pub freed: Option<Freed>,
    /// The highest strength of its members.
    pub strength: i64,
}

pub struct Registry {
    pub today: NaiveDate,
    pub signals: Vec<SignalView>,
    pub families: Vec<FamilyView>,
}

fn seen_in(days: &BTreeMap<String, i64>, from: &str, to: &str) -> i64 {
    days.range(from.to_string()..=to.to_string()).count() as i64
}

/// Reads the registry and applies the rule, for `today`.
pub fn compute(conn: &Connection, rules: &SignalRules, today: NaiveDate) -> Result<Registry> {
    let widest = rules.widest_window(HISTORY_DAYS);
    let to = day_str(today);
    let mut days = days_since(conn, &since(today, widest))?;
    let muted = muted_families(conn)?;
    let mut notes = annotations(conn)?;
    let declined = declines(conn)?;
    let mut signals = Vec::new();
    // Count of each signal over the days that count, in the order of `signals`.
    let mut volumes = Vec::new();
    for s in all(conn)? {
        let t = rules.for_signal(&s.agent, &s.family);
        let mine: BTreeMap<String, i64> = days
            .remove(&s.id)
            .unwrap_or_default()
            .into_iter()
            .filter(|(d, _)| *d <= to)
            .collect();
        let from = since(today, t.window_days);
        let seen = seen_in(&mine, &from, &to);
        let seen14 = seen_in(&mine, &since(today, HISTORY_DAYS), &to);
        let task = linked_task(conn, s.task_id, &[&s.fingerprint, &s.family])?;
        let family_muted = !s.family.is_empty() && muted.contains(&s.family);
        let pause = pause_of(conn, task.as_ref(), &[s.id], today)?;
        // The decline of the signal, or of its family: the most recent one.
        let mine_declined: Vec<&Declined> = [&s.fingerprint, &s.family]
            .iter()
            .filter(|k| !k.is_empty())
            .filter_map(|k| declined.get(k.as_str()))
            .collect();
        let declined_at = mine_declined.iter().map(|d| &d.at).max().cloned();
        // A family key equal to the fingerprint names one row: count it once.
        let declines: i64 = if s.family == s.fingerprint {
            mine_declined.first().map_or(0, |d| d.count)
        } else {
            mine_declined.iter().map(|d| d.count).sum()
        };
        let rule = rule_of(
            conn,
            task.as_ref(),
            pause.as_ref(),
            declined_at.as_deref(),
            rules,
        )?;
        let counted = seen_after(&mine, &from, &to, rule.after.as_deref());
        volumes.push(count_after(&mine, &from, &to, rule.after.as_deref()));
        let state = state_of(
            s.muted_at.is_some() || family_muted,
            s.backlog,
            rule.link,
            counted >= t.min_days,
        );
        signals.push(SignalView {
            state,
            seen,
            seen14,
            thresholds: t,
            family_muted,
            linked_task: task.as_ref().map(|t| t.id),
            task_state: task.map(|t| t.state),
            pause,
            days: mine
                .into_iter()
                .map(|(day, count)| Day { day, count })
                .collect(),
            annotation: notes.remove(&s.fingerprint),
            declined_at,
            declines: penalty(declines, rule.freed.as_ref()),
            counted,
            freed: rule.freed,
            strength: 0,
            signal: s,
        });
    }
    set_strengths(&mut signals, &volumes);
    let families = families(conn, rules, today, &signals, &muted, &mut notes, &declined)?;
    Ok(Registry {
        today,
        signals,
        families,
    })
}

fn families(
    conn: &Connection,
    rules: &SignalRules,
    today: NaiveDate,
    signals: &[SignalView],
    muted: &BTreeSet<String>,
    notes: &mut BTreeMap<String, Annotation>,
    declined: &BTreeMap<String, Declined>,
) -> Result<Vec<FamilyView>> {
    let mut groups: BTreeMap<&str, Vec<&SignalView>> = BTreeMap::new();
    for v in signals.iter().filter(|v| !v.signal.family.is_empty()) {
        groups.entry(&v.signal.family).or_default().push(v);
    }
    let mut out = Vec::new();
    for (family, members) in groups {
        // `signals` is sorted from the most recent to the oldest: the first member gives the agent.
        let agent = members[0].signal.agent.clone();
        let t = rules.for_signal(&agent, family);
        let from = since(today, t.window_days);
        let active = members
            .iter()
            .filter(|m| m.days.iter().any(|d| d.day >= from))
            .count() as i64;
        let task = linked_task(conn, None, &[family])?;
        let is_muted = muted.contains(family);
        let ids: Vec<i64> = members.iter().map(|m| m.signal.id).collect();
        let pause = pause_of(conn, task.as_ref(), &ids, today)?;
        let declined_at = declined.get(family).map(|d| d.at.clone());
        let declines = declined.get(family).map_or(0, |d| d.count);
        let rule = rule_of(
            conn,
            task.as_ref(),
            pause.as_ref(),
            declined_at.as_deref(),
            rules,
        )?;
        let counted = match rule.after.as_deref() {
            None => active,
            Some(after) => members
                .iter()
                .filter(|m| {
                    m.days
                        .iter()
                        .any(|d| d.day >= from && d.day.as_str() > after)
                })
                .count() as i64,
        };
        let backlog = members.iter().any(|m| m.signal.backlog);
        out.push(FamilyView {
            family: family.to_string(),
            state: state_of(is_muted, backlog, rule.link, counted >= t.family_min),
            backlog,
            agent,
            active,
            thresholds: t,
            muted: is_muted,
            linked_task: task.as_ref().map(|t| t.id),
            task_state: task.map(|t| t.state),
            pause,
            members: members
                .iter()
                .map(|m| m.signal.fingerprint.clone())
                .collect(),
            annotation: notes.remove(family),
            declined_at,
            declines: penalty(declines, rule.freed.as_ref()),
            counted,
            freed: rule.freed,
            strength: members.iter().map(|m| m.strength).max().unwrap_or(0),
        });
    }
    Ok(out)
}

fn signal_entry(v: &SignalView) -> Value {
    json!({ "fingerprint": v.signal.fingerprint, "agent": v.signal.agent, "title": v.signal.title,
            "ref": v.signal.ref_url, "family": v.signal.family, "seen": v.seen,
            "seen14": v.seen14, "state": v.state, "days": v.days, "annotation": v.annotation,
            "declined_at": v.declined_at, "declines": v.declines, "counted": v.counted,
            "strength": v.strength })
}

/// Why a signal or a family is due again, besides its rule.
struct Why<'a> {
    pause: Option<&'a Pause>,
    freed: Option<&'a Freed>,
    declined_at: Option<&'a str>,
}

/// Adds to a due entry its reason: `resumed` and its pause, `persistent` or `declined` and the
/// closed task, `declined` after a decline, or the reason of its rule.
fn with_reason(e: &mut Value, why: Why, reason: &str) {
    e["declined_at"] = json!(why.declined_at);
    match (why.pause, why.freed) {
        (Some(p), _) => {
            e["reason"] = json!("resumed");
            e["task_id"] = json!(p.task_id);
            e["paused_at"] = json!(p.paused_at);
            e["paused_days"] = json!(p.days);
            e["seen_since_pause"] = json!(p.seen);
        }
        (None, Some(f)) => {
            e["reason"] = json!(f.reason);
            e["task_id"] = json!(f.task_id);
            e["task_state"] = json!(f.task_state);
            e["closed_at"] = json!(f.closed_at);
        }
        (None, None) if why.declined_at.is_some() => e["reason"] = json!("declined"),
        (None, None) => e["reason"] = json!(reason),
    }
}

/// Due signals and families, without a linked task and not muted, or whose linked task is paused
/// for `resume_days` days (`reason: resumed`), or whose closed task no longer holds them
/// (`reason: persistent` or `declined`, with `task_id`). A declined signal counts only the days
/// after its decline (`reason: declined`). A member of a due family is returned only in its
/// family. Each entry has `reason`, `declined_at` and `strength`. The order (design D3): the
/// strongest first, then the most recent day seen, then the id (the lowest id of the members for a
/// family).
pub fn due(reg: &Registry, agent: Option<&str>) -> Vec<Value> {
    let keep = |s: &str| agent.is_none_or(|x| x == s);
    let due_fams: Vec<&FamilyView> = reg
        .families
        .iter()
        .filter(|f| f.state == "due" && keep(&f.agent))
        .collect();
    let in_due_family = |v: &SignalView| due_fams.iter().any(|f| f.family == v.signal.family);
    // (strength, last day seen, id, entry)
    let mut out: Vec<(i64, String, i64, Value)> = due_fams
        .iter()
        .map(|f| {
            let from = since(reg.today, f.thresholds.window_days);
            let all: Vec<&SignalView> = reg
                .signals
                .iter()
                .filter(|v| v.signal.family == f.family)
                .collect();
            let members: Vec<Value> = all
                .iter()
                .filter(|v| v.days.iter().any(|d| d.day >= from))
                .map(|v| signal_entry(v))
                .collect();
            let mut e = json!({ "kind": "family", "family": f.family,
                    "agent": f.agent, "active": f.active, "counted": f.counted,
                    "window": f.thresholds.window_days,
                    "threshold": f.thresholds.family_min, "members": members,
                    "annotation": f.annotation, "declines": f.declines,
                    "strength": f.strength });
            let why = Why {
                pause: f.pause.as_ref(),
                freed: f.freed.as_ref(),
                declined_at: f.declined_at.as_deref(),
            };
            with_reason(&mut e, why, "family");
            let last = all
                .iter()
                .map(|v| v.signal.last_day.clone())
                .max()
                .unwrap_or_default();
            let id = all.iter().map(|v| v.signal.id).min().unwrap_or(0);
            (f.strength, last, id, e)
        })
        .collect();
    let singles = reg
        .signals
        .iter()
        .filter(|v| v.state == "due" && keep(&v.signal.agent) && !in_due_family(v));
    out.extend(singles.map(|v| {
        let mut e = signal_entry(v);
        e["kind"] = json!("signal");
        let why = Why {
            pause: v.pause.as_ref(),
            freed: v.freed.as_ref(),
            declined_at: v.declined_at.as_deref(),
        };
        with_reason(&mut e, why, "recurrence");
        e["window"] = json!(v.thresholds.window_days);
        e["threshold"] = json!(v.thresholds.min_days);
        (v.strength, v.signal.last_day.clone(), v.signal.id, e)
    }));
    out.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| b.1.cmp(&a.1))
            .then(a.2.cmp(&b.2))
    });
    out.into_iter().map(|(_, _, _, e)| e).collect()
}

/// Signals linked to a task: by `--task`, by the registry rule (`linked_task`), by the fingerprint
/// of the task, or by its family key. The strongest first.
pub fn of_task<'a>(reg: &'a Registry, task: &db::Task) -> Vec<&'a SignalView> {
    let fp = task.fingerprint.as_str();
    let mut out: Vec<&SignalView> = reg
        .signals
        .iter()
        .filter(|v| {
            v.signal.task_id == Some(task.id)
                || v.linked_task == Some(task.id)
                || (!fp.is_empty() && (v.signal.fingerprint == fp || v.signal.family == fp))
        })
        .collect();
    out.sort_by(|a, b| {
        b.strength
            .cmp(&a.strength)
            .then_with(|| b.signal.last_day.cmp(&a.signal.last_day))
    });
    out
}

/// Signals seen in the last 14 days (`all`: all), of one agent or of all.
pub fn list<'a>(reg: &'a Registry, agent: Option<&str>, all: bool) -> Vec<&'a SignalView> {
    reg.signals
        .iter()
        .filter(|v| (all || v.seen14 > 0) && agent.is_none_or(|s| s == v.signal.agent))
        .collect()
}

/// Page view: the signals of the last 14 days (`history_days`), the families that have at least two members among
/// them or that are due, and the earlier versions of their annotations (key → versions, the most
/// recent first, the current one excluded).
pub fn board(conn: &Connection, reg: &Registry) -> Result<Value> {
    let shown = list(reg, None, false);
    let families: Vec<&FamilyView> = reg
        .families
        .iter()
        .filter(|f| {
            f.state == "due" || shown.iter().filter(|v| v.signal.family == f.family).count() >= 2
        })
        .collect();
    let mut earlier: BTreeMap<String, Vec<Annotation>> = BTreeMap::new();
    let keys = shown
        .iter()
        .filter(|v| v.annotation.is_some())
        .map(|v| v.signal.fingerprint.as_str())
        .chain(
            families
                .iter()
                .filter(|f| f.annotation.is_some())
                .map(|f| f.family.as_str()),
        );
    for k in keys {
        let versions: Vec<Annotation> = annotation_history(conn, k)?.into_iter().skip(1).collect();
        if !versions.is_empty() {
            earlier.insert(k.to_string(), versions);
        }
    }
    Ok(
        json!({ "today": day_str(reg.today), "history_days": HISTORY_DAYS, "signals": shown,
               "families": families, "annotations": earlier }),
    )
}

/// A signal by its fingerprint, with its full history.
pub fn show(
    conn: &Connection,
    reg: &Registry,
    fingerprint: &str,
) -> Result<(SignalView, Vec<Day>)> {
    let v = reg
        .signals
        .iter()
        .find(|v| v.signal.fingerprint == fingerprint.trim())
        .cloned()
        .ok_or_else(|| AppError::not_found(format!("signal not found: {fingerprint}")))?;
    let h = history(conn, v.signal.id)?;
    Ok((v, h))
}

/// Target of an action: a signal (id) or a family (key).
pub enum Target {
    Signal(i64),
    Family(String),
}

/// A key of the CLI: a signal fingerprint, else a known family key (code 1 otherwise).
pub fn resolve(conn: &Connection, key: &str) -> Result<Target> {
    let key = key.trim();
    let id: Option<i64> = conn
        .query_row(
            "SELECT id FROM signals WHERE fingerprint = ?1",
            [key],
            |r| r.get(0),
        )
        .optional()?;
    if let Some(id) = id {
        return Ok(Target::Signal(id));
    }
    family(conn, key)
}

/// A known family by its key (code 1 otherwise).
pub fn family(conn: &Connection, key: &str) -> Result<Target> {
    let known: bool = conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM signals WHERE family = ?1 AND family <> '')",
        [key.trim()],
        |r| r.get(0),
    )?;
    if !known {
        return Err(AppError::not_found(format!(
            "neither signal nor family: {key}"
        )));
    }
    Ok(Target::Family(key.trim().to_string()))
}

/// Mutes (`on`) or unmutes a signal or a family. Returns the name of the target.
pub fn set_muted(conn: &mut Connection, target: &Target, on: bool, author: &str) -> Result<String> {
    let at = db::now();
    db::write(conn, |tx| match target {
        Target::Signal(id) => {
            let n = if on {
                tx.execute(
                    "UPDATE signals SET muted_at = ?1, muted_by = ?2 WHERE id = ?3",
                    params![at, author, id],
                )?
            } else {
                tx.execute(
                    "UPDATE signals SET muted_at = NULL, muted_by = NULL WHERE id = ?1",
                    [id],
                )?
            };
            if n == 0 {
                return Err(AppError::not_found(format!("signal not found: {id}")));
            }
            let e: String =
                tx.query_row("SELECT fingerprint FROM signals WHERE id = ?1", [id], |r| {
                    r.get(0)
                })?;
            Ok(format!("signal {e}"))
        }
        Target::Family(f) => {
            if on {
                tx.execute(
                    "INSERT INTO signal_families (family, muted_at, muted_by) VALUES (?1, ?2, ?3) \
                     ON CONFLICT (family) DO UPDATE SET muted_at = excluded.muted_at, \
                     muted_by = excluded.muted_by",
                    params![f, at, author],
                )?;
            } else {
                tx.execute("DELETE FROM signal_families WHERE family = ?1", [f])?;
            }
            Ok(format!("family {f}"))
        }
    })
}

/// Annotation of a signal or a family: what an agent knows about it. One text, replaced by the next
/// version; every version stays in `signal_annotations`.
pub const ANNOTATION_MAX: usize = 2000;

/// One version of an annotation. An empty body clears it.
#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
pub struct Annotation {
    pub body: String,
    pub author: String,
    pub at: String,
}

/// Current annotation of each key, without the cleared ones.
fn annotations(conn: &Connection) -> Result<BTreeMap<String, Annotation>> {
    let mut stmt = conn.prepare(
        "SELECT a.key, a.body, a.author, a.at FROM signal_annotations a \
         WHERE a.id = (SELECT b.id FROM signal_annotations b WHERE b.key = a.key \
                       ORDER BY b.at DESC, b.id DESC LIMIT 1) AND a.body <> ''",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            Annotation {
                body: r.get(1)?,
                author: r.get(2)?,
                at: r.get(3)?,
            },
        ))
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Every version of the annotation of a key, the most recent first (cleared versions included).
pub fn annotation_history(conn: &Connection, key: &str) -> Result<Vec<Annotation>> {
    let mut stmt = conn.prepare(
        "SELECT body, author, at FROM signal_annotations WHERE key = ?1 ORDER BY at DESC, id DESC",
    )?;
    let rows = stmt.query_map([key.trim()], |r| {
        Ok(Annotation {
            body: r.get(0)?,
            author: r.get(1)?,
            at: r.get(2)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Authors of an annotation: an agent of the board (a resident, `skipper-<id>` of an existing epic)
/// or the operator (`board`, `operator`, `cli`). Code 2 otherwise.
fn check_annotator(conn: &Connection, author: &str) -> Result<()> {
    if db::is_operator(author) || db::is_board_agent(conn, author)? {
        return Ok(());
    }
    let mut valid = db::board_agent_forms();
    valid.extend(["board", "operator", "cli"].map(String::from));
    Err(crate::refused("signal annotate: author", author, &valid))
}

/// Records a new version of the annotation of a signal (fingerprint) or a family (key): an empty
/// body clears it. Returns false, and writes nothing, when the text equals the current one.
/// Code 2 for an author or a size refused, code 1 for a key that is neither a signal nor a family.
pub fn annotate(conn: &mut Connection, key: &str, body: &str, author: &str) -> Result<bool> {
    check_annotator(conn, author)?;
    let body = check_annotation(body)?;
    resolve(conn, key)?;
    let key = key.trim();
    let at = db::now();
    db::write(conn, |tx| annotate_in(tx, key, body, author, &at))
}

/// The text of an annotation, trimmed: `ANNOTATION_MAX` characters at most (code 2).
fn check_annotation(body: &str) -> Result<&str> {
    let body = body.trim();
    let n = body.chars().count();
    if n > ANNOTATION_MAX {
        return Err(AppError::usage(format!(
            "annotation: {ANNOTATION_MAX} characters at most ({n}); a longer text is a document, \
             link it"
        )));
    }
    Ok(body)
}

/// Writes a new version of the annotation in an open transaction; false when the text is the
/// current one.
fn annotate_in(tx: &Connection, key: &str, body: &str, author: &str, at: &str) -> Result<bool> {
    let current: String = tx
        .query_row(
            "SELECT body FROM signal_annotations WHERE key = ?1 ORDER BY at DESC, id DESC LIMIT 1",
            [key],
            |r| r.get(0),
        )
        .optional()?
        .unwrap_or_default();
    if current == body {
        return Ok(false);
    }
    tx.execute(
        "INSERT INTO signal_annotations (key, body, author, at) VALUES (?1, ?2, ?3, ?4)",
        params![key, body, author, at],
    )?;
    Ok(true)
}

/// Declines a signal (fingerprint) or a family (key): "not now". Records the date of the decline,
/// which replaces an earlier one, adds one to the count of its declines, and writes the text as the annotation of the key, in one
/// transaction. Only the days seen after the day of the decline count for the due rule; a decline
/// after the close of a linked `ignored` task frees the signal from it. A decline does not mute.
/// Authors of an annotation; code 2 for an empty text, a text too long or an unknown key. Returns
/// the date of the decline.
pub fn decline(conn: &mut Connection, key: &str, body: &str, author: &str) -> Result<String> {
    decline_at(conn, key, body, author, &db::now())
}

/// `decline` at a given date (tests).
pub fn decline_at(
    conn: &mut Connection,
    key: &str,
    body: &str,
    author: &str,
    at: &str,
) -> Result<String> {
    check_annotator(conn, author)?;
    let body = check_annotation(body)?;
    if body.is_empty() {
        return Err(AppError::usage(
            "signal decline: empty --body; say why not now (it becomes the annotation)",
        ));
    }
    resolve(conn, key).map_err(|e| {
        AppError::usage(format!(
            "signal decline: {}; give the fingerprint of a signal or the key of a family",
            e.message
        ))
    })?;
    let key = key.trim();
    db::write(conn, |tx| {
        tx.execute(
            "INSERT INTO signal_declines (key, at, author, count) VALUES (?1, ?2, ?3, 1) \
             ON CONFLICT (key) DO UPDATE SET at = excluded.at, author = excluded.author, \
             count = signal_declines.count + 1",
            params![key, at, author],
        )?;
        annotate_in(tx, key, body, author, at)?;
        Ok(at.to_string())
    })
}

fn days_line(days: &[Day]) -> String {
    days.iter()
        .map(|d| format!("{} ({})", d.day, d.count))
        .collect::<Vec<_>>()
        .join(", ")
}

/// Creates the `ready` task of a signal or a family (fingerprint of the signal, or key of the
/// family), with the source and the day history in `Facts`, then links it to the signal: the click
/// of the operator is the go-ahead. When the linked task is closed, the new task is its follow-up
/// (`db::add_follow_up`). An open or paused linked task: code 3.
pub fn create_task(
    conn: &mut Connection,
    rules: &SignalRules,
    target: &Target,
    author: &str,
) -> Result<i64> {
    let reg = compute(conn, rules, today())?;
    let mut f = db::Fields::default();
    let key: String;
    let linked: Option<i64>;
    let signal_id = match target {
        Target::Signal(id) => {
            let v = reg
                .signals
                .iter()
                .find(|v| v.signal.id == *id)
                .ok_or_else(|| AppError::not_found(format!("signal not found: {id}")))?;
            let h = history(conn, *id)?;
            let lines: Vec<String> = h
                .iter()
                .take(FACT_DAYS)
                .map(|d| format!("- {}: {}", d.day, d.count))
                .collect();
            key = v.signal.fingerprint.clone();
            linked = v.linked_task;
            f.set("title", v.signal.title.clone());
            f.set("agent", v.signal.agent.clone());
            f.set("source", v.signal.ref_url.clone().unwrap_or_default());
            f.set(
                "facts",
                format!(
                    "Signal registry: `{}`, noted by {}.\nSeen {} days out of the last {} \
                     (threshold {}), {} days out of the last {HISTORY_DAYS}.\n\nDays seen (UTC, \
                     count of the day):\n{}",
                    v.signal.fingerprint,
                    v.signal.agent,
                    v.seen,
                    v.thresholds.window_days,
                    v.thresholds.min_days,
                    v.seen14,
                    lines.join("\n")
                ),
            );
            f.set(
                "summary",
                format!(
                    "Signal seen {} days out of the last {} (signal registry).",
                    v.seen, v.thresholds.window_days
                ),
            );
            Some(*id)
        }
        Target::Family(family) => {
            key = family.clone();
            let fam = reg
                .families
                .iter()
                .find(|x| x.family == *key)
                .ok_or_else(|| AppError::not_found(format!("family not found: {key}")))?;
            let members: Vec<&SignalView> = reg
                .signals
                .iter()
                .filter(|v| v.signal.family == *key)
                .collect();
            let lines: Vec<String> = members
                .iter()
                .map(|v| {
                    format!(
                        "- `{}` — {} — seen {} days out of {HISTORY_DAYS}: {}",
                        v.signal.fingerprint,
                        v.signal.title,
                        v.seen14,
                        days_line(&v.days.iter().rev().cloned().collect::<Vec<_>>())
                    )
                })
                .collect();
            let refs: Vec<String> = members
                .iter()
                .filter_map(|v| v.signal.ref_url.clone())
                .collect();
            linked = fam.linked_task;
            f.set("title", format!("Family {key}: {} signals", members.len()));
            f.set("agent", fam.agent.clone());
            f.set("source", refs.join("\n"));
            f.set(
                "facts",
                format!(
                    "Signal registry: family `{key}`, {} active fingerprints in the last {} \
                     days (threshold {}).\n\n{}",
                    fam.active,
                    fam.thresholds.window_days,
                    fam.thresholds.family_min,
                    lines.join("\n")
                ),
            );
            f.set(
                "summary",
                format!(
                    "{} fingerprints of the same family seen in the last {} days (signal registry).",
                    fam.active, fam.thresholds.window_days
                ),
            );
            None
        }
    };
    f.set("status", "Created from the signal registry: ready.");
    f.set("state", "ready");
    f.set("complexity", "not-easy");
    f.set("complexity_icon", "📡");
    f.set(
        "complexity_reason",
        "Recurring signal: the cause is not known yet.",
    );
    f.set_int("investigation", 1);
    let linked = open_linked(conn, linked)?;
    // After a closed epic made from the signal, the next try follows the last task of the key.
    let linked = match linked {
        Some(t) if t.is_epic() => db::find(conn, &key)?
            .map(|t| db::chain_end(conn, t))
            .transpose()?,
        other => other,
    };
    let added = match linked {
        Some(t) => db::add_follow_up(conn, &t.id.to_string(), f, author),
        None => {
            f.set("fingerprint", key);
            db::add_task(conn, f, author)
        }
    };
    let id = match added {
        Ok(id) => id,
        Err(db::AddError::Duplicate(t)) => {
            return Err(AppError::duplicate(format!(
                "a task already has this fingerprint: task {} ({})",
                t.id, t.title
            )))
        }
        Err(db::AddError::Other(e)) => return Err(e),
    };
    if let Some(sid) = signal_id {
        db::write(conn, |tx| {
            tx.execute(
                "UPDATE signals SET task_id = ?1 WHERE id = ?2",
                params![id, sid],
            )?;
            Ok(())
        })?;
    }
    Ok(id)
}

/// The linked task `id`: code 3 when it is open or paused (a task or an epic already carries the
/// signal), the task when it is closed, `None` without one.
fn open_linked(conn: &Connection, id: Option<i64>) -> Result<Option<db::Task>> {
    match id.map(|id| db::get(conn, id)).transpose()?.flatten() {
        Some(t) if !t.is_closed() => {
            let what = if t.is_epic() { "an epic" } else { "a task" };
            Err(AppError::duplicate(format!(
                "the signal already has {what}: task {} ({}, {})",
                t.id, t.state, t.title
            )))
        }
        other => Ok(other),
    }
}

/// Creates the epic of a signal or a family, as the operator makes one by hand (`db::add_epic`:
/// manual skipper mode, origin `operator`, `proposed`), author `board` or another operator name.
/// Its title is the title of the signal (or `Family <key>: <n> signals`), its source the link of
/// the signal, its fingerprint `epic:<key>`; the notes of the operator carry the key and the
/// annotation. The signal points to the epic (`signals.task_id`); a family finds it by its
/// fingerprint (`linked_task`). Code 3 when an open or paused task or epic carries the signal.
/// The caller launches the first skipper pass.
pub fn create_epic(
    conn: &mut Connection,
    rules: &SignalRules,
    target: &Target,
    author: &str,
) -> Result<i64> {
    let reg = compute(conn, rules, today())?;
    let (key, title, source, linked, signal_id) = match target {
        Target::Signal(id) => {
            let v = reg
                .signals
                .iter()
                .find(|v| v.signal.id == *id)
                .ok_or_else(|| AppError::not_found(format!("signal not found: {id}")))?;
            (
                v.signal.fingerprint.clone(),
                v.signal.title.clone(),
                v.signal.ref_url.clone().unwrap_or_default(),
                v.linked_task,
                Some(*id),
            )
        }
        Target::Family(family) => {
            let fam = reg
                .families
                .iter()
                .find(|x| x.family == *family)
                .ok_or_else(|| AppError::not_found(format!("family not found: {family}")))?;
            let n = reg
                .signals
                .iter()
                .filter(|v| v.signal.family == *family)
                .count();
            (
                family.clone(),
                format!("Family {family}: {n} signals"),
                String::new(),
                fam.linked_task,
                None,
            )
        }
    };
    open_linked(conn, linked)?;
    let annotation = annotations(conn)?
        .remove(&key)
        .map(|a| a.body)
        .unwrap_or_else(|| "The signal has no annotation.".to_string());
    let notes = format!("Epic made from the signal `{key}`.\n\n{annotation}");
    let id = match db::add_epic_with_key(conn, &epic_key(&key), &title, &source, &notes, author) {
        Ok(id) => id,
        Err(db::AddError::Duplicate(t)) => {
            return Err(AppError::duplicate(format!(
                "an epic was already made from this signal: task {} ({}, {})",
                t.id, t.state, t.title
            )))
        }
        Err(db::AddError::Other(e)) => return Err(e),
    };
    if let Some(sid) = signal_id {
        db::write(conn, |tx| {
            tx.execute(
                "UPDATE signals SET task_id = ?1 WHERE id = ?2",
                params![id, sid],
            )?;
            Ok(())
        })?;
    }
    Ok(id)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mem() -> Connection {
        db::memory()
    }

    fn d(s: &str) -> NaiveDate {
        parse_day(s).unwrap()
    }

    fn put(c: &mut Connection, e: &str, fam: Option<&str>, day: &str, count: i64, by: &str) {
        note(
            c,
            &Note {
                fingerprint: e,
                title: "title",
                ref_url: None,
                family: fam,
                count,
                task: None,
                day: d(day),
                backlog: false,
            },
            by,
        )
        .unwrap();
    }

    fn state(c: &Connection, today: &str, e: &str) -> &'static str {
        let reg = compute(c, &SignalRules::default(), d(today)).unwrap();
        reg.signals
            .iter()
            .find(|v| v.signal.fingerprint == e)
            .unwrap()
            .state
    }

    fn due_keys(c: &Connection, rules: &SignalRules, today: &str) -> Vec<String> {
        let reg = compute(c, rules, d(today)).unwrap();
        due(&reg, None)
            .iter()
            .map(|v| {
                format!(
                    "{}:{}",
                    v["reason"].as_str().unwrap(),
                    v["fingerprint"].as_str().or(v["family"].as_str()).unwrap()
                )
            })
            .collect()
    }

    #[test]
    fn three_days_out_of_seven_with_edges() {
        let mut c = mem();
        for day in ["2026-11-14", "2026-11-17", "2026-11-20"] {
            put(&mut c, "in", None, day, 1, "sentinel");
        }
        for day in ["2026-11-13", "2026-11-17", "2026-11-20"] {
            put(&mut c, "out", None, day, 1, "sentinel");
        }
        for day in ["2026-11-19", "2026-11-20"] {
            put(&mut c, "two", None, day, 9, "sentinel");
        }
        assert_eq!(state(&c, "2026-11-20", "in"), "due", "day D-6 included");
        assert_eq!(state(&c, "2026-11-20", "out"), "weak", "day D-7 excluded");
        assert_eq!(state(&c, "2026-11-20", "two"), "weak", "two days");
        assert_eq!(
            due_keys(&c, &SignalRules::default(), "2026-11-20"),
            ["recurrence:in"]
        );
        assert_eq!(state(&c, "2026-11-21", "in"), "weak", "out of the window");
    }

    #[test]
    fn same_day_keeps_the_highest_count() {
        let mut c = mem();
        let day = day_str(today());
        put(&mut c, "a", None, &day, 4, "sentinel");
        put(&mut c, "a", None, &day, 2, "listener");
        put(&mut c, "a", None, &day, 3, "sentinel");
        let reg = compute(&c, &SignalRules::default(), today()).unwrap();
        let (v, h) = show(&c, &reg, "a").unwrap();
        assert_eq!(h, vec![Day { day, count: 4 }]);
        assert_eq!(
            v.signal.agent, "sentinel",
            "the first author keeps the signal"
        );
    }

    #[test]
    fn note_rejects_bad_input() {
        let mut c = mem();
        let ok = Note {
            fingerprint: "x:1",
            title: "t",
            ref_url: None,
            family: None,
            count: 1,
            task: None,
            day: today(),
            backlog: false,
        };
        assert_eq!(note(&mut c, &ok, "cli").unwrap_err().code, 2);
        assert_eq!(note(&mut c, &ok, "captain").unwrap_err().code, 2);
        for bad in [
            Note {
                fingerprint: " ",
                ..ok
            },
            Note { title: "", ..ok },
            Note {
                ref_url: Some("javascript:x"),
                ..ok
            },
            Note { count: 0, ..ok },
            Note {
                fingerprint: "a\u{7}b",
                ..ok
            },
            Note {
                day: today() + Duration::days(1),
                ..ok
            },
        ] {
            assert_eq!(note(&mut c, &bad, "sentinel").unwrap_err().code, 2);
        }
        assert_eq!(
            note(
                &mut c,
                &Note {
                    task: Some("missing"),
                    ..ok
                },
                "sentinel"
            )
            .unwrap_err()
            .code,
            1
        );
        assert!(all(&c).unwrap().is_empty());
    }

    #[test]
    fn family_of_five() {
        let mut c = mem();
        for i in 0..4 {
            put(
                &mut c,
                &format!("sentry:{i}"),
                Some("sentry:api:403"),
                "2026-11-18",
                1,
                "sentinel",
            );
        }
        put(
            &mut c,
            "sentry:old",
            Some("sentry:api:403"),
            "2026-11-10",
            1,
            "sentinel",
        );
        assert!(
            due_keys(&c, &SignalRules::default(), "2026-11-20").is_empty(),
            "4 active"
        );
        put(
            &mut c,
            "sentry:4",
            Some("sentry:api:403"),
            "2026-11-20",
            1,
            "sentinel",
        );
        for day in ["2026-11-16", "2026-11-19"] {
            put(&mut c, "sentry:4", None, day, 1, "sentinel");
        }
        let reg = compute(&c, &SignalRules::default(), d("2026-11-20")).unwrap();
        let out = due(&reg, Some("sentinel"));
        assert_eq!(
            out.len(),
            1,
            "the due member is returned only in its family"
        );
        assert_eq!(out[0]["reason"], "family");
        assert_eq!(out[0]["members"].as_array().unwrap().len(), 5);
        assert!(due(&reg, Some("listener")).is_empty());
    }

    #[test]
    fn linked_task_open_or_closed_is_not_due() {
        let mut c = mem();
        for day in ["2026-11-18", "2026-11-19", "2026-11-20"] {
            put(&mut c, "sentry:A", None, day, 1, "sentinel");
            put(&mut c, "sentry:B", None, day, 1, "sentinel");
            put(&mut c, "sentry:C", Some("fam:c"), day, 1, "sentinel");
        }
        let mut f = db::Fields::default();
        f.set("fingerprint", "sentry:A");
        f.set("title", "t");
        f.set("agent", "sentinel");
        f.set("complexity", "easy");
        let a = db::add_task(&mut c, f.clone(), "t").ok().unwrap();
        f.set("fingerprint", "fam:c");
        db::add_task(&mut c, f.clone(), "t").ok().unwrap();
        f.set("fingerprint", "other");
        f.set("state", "ignored");
        let other = db::add_task(&mut c, f, "t").ok().unwrap();
        assert_eq!(state(&c, "2026-11-20", "sentry:A"), "task");
        assert_eq!(
            state(&c, "2026-11-20", "sentry:C"),
            "task",
            "through the family"
        );
        let mut s = db::Fields::default();
        s.set("state", "merged");
        db::update_task(&mut c, &a.to_string(), s, "t", None).unwrap();
        assert_eq!(state(&c, "2026-11-20", "sentry:A"), "task", "closed");
        put(&mut c, "sentry:B", None, "2026-11-20", 1, "sentinel");
        note(
            &mut c,
            &Note {
                fingerprint: "sentry:B",
                title: "t",
                ref_url: None,
                family: None,
                count: 1,
                task: Some(&other.to_string()),
                day: d("2026-11-20"),
                backlog: false,
            },
            "sentinel",
        )
        .unwrap();
        assert_eq!(
            state(&c, "2026-11-20", "sentry:B"),
            "task",
            "through --task"
        );
        assert!(due_keys(&c, &SignalRules::default(), "2026-11-20").is_empty());
    }

    fn paused_task(c: &mut Connection, fingerprint: &str, paused_at: &str) -> i64 {
        let mut f = db::Fields::default();
        f.set("fingerprint", fingerprint);
        f.set("title", "t");
        f.set("agent", "sentinel");
        f.set("complexity", "easy");
        f.set("state", "ignored");
        let id = db::add_task(c, f, "t").ok().unwrap();
        db::pause(c, &id.to_string(), "board", None).unwrap();
        c.execute(
            "UPDATE tasks SET paused_at = ?1 WHERE id = ?2",
            params![paused_at, id],
        )
        .unwrap();
        id
    }

    #[test]
    fn paused_task_proposes_its_resume_after_seven_days() {
        let mut c = mem();
        let id = paused_task(&mut c, "sentry:P", "2026-11-14T10:00:00Z");
        for day in ["2026-11-10", "2026-11-16", "2026-11-18", "2026-11-20"] {
            put(&mut c, "sentry:P", None, day, 1, "sentinel");
        }
        let rules = SignalRules::default();
        assert_eq!(
            state(&c, "2026-11-20", "sentry:P"),
            "task",
            "6 days of pause"
        );
        assert!(due_keys(&c, &rules, "2026-11-20").is_empty());
        put(&mut c, "sentry:P", None, "2026-11-21", 2, "sentinel");
        assert_eq!(
            state(&c, "2026-11-21", "sentry:P"),
            "due",
            "7 days of pause"
        );
        let reg = compute(&c, &rules, d("2026-11-21")).unwrap();
        let out = due(&reg, None);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0]["reason"], "resumed");
        assert_eq!(out[0]["task_id"], id);
        assert_eq!(out[0]["paused_days"], 7);
        assert_eq!(out[0]["seen_since_pause"], 4, "days seen since the pause");
        assert_eq!(out[0]["paused_at"], "2026-11-14T10:00:00Z");
        let quiet = SignalRules {
            min_days: 5,
            ..SignalRules::default()
        };
        assert!(
            due_keys(&c, &quiet, "2026-11-21").is_empty(),
            "the rule must pass"
        );
        let longer = SignalRules {
            resume_days: 10,
            ..SignalRules::default()
        };
        assert!(
            due_keys(&c, &longer, "2026-11-21").is_empty(),
            "resume_days"
        );
        db::pause(&mut c, &id.to_string(), "captain", None).unwrap();
        assert!(
            due_keys(&c, &rules, "2026-11-21").is_empty(),
            "the pause restarts from today"
        );
        db::resume(&mut c, &id.to_string(), "captain", None).unwrap();
        assert_eq!(state(&c, "2026-11-21", "sentry:P"), "task", "task resumed");
    }

    #[test]
    fn paused_family_proposes_its_resume() {
        let mut c = mem();
        let id = paused_task(&mut c, "fam:p", "2026-11-01T00:00:00Z");
        for n in 1..=5 {
            put(
                &mut c,
                &format!("sentry:F{n}"),
                Some("fam:p"),
                "2026-11-20",
                1,
                "sentinel",
            );
        }
        let reg = compute(&c, &SignalRules::default(), d("2026-11-20")).unwrap();
        let out = due(&reg, None);
        assert_eq!(out.len(), 1, "{out:?}");
        assert_eq!(
            (&out[0]["kind"], &out[0]["reason"], &out[0]["task_id"]),
            (&json!("family"), &json!("resumed"), &json!(id))
        );
        assert_eq!(out[0]["seen_since_pause"], 1);
    }

    #[test]
    fn muted_signal_and_family_still_count() {
        let mut c = mem();
        for day in ["2026-11-18", "2026-11-19"] {
            put(&mut c, "a", None, day, 1, "reviewer");
            put(&mut c, "b", Some("fam"), day, 1, "reviewer");
        }
        let tgt = resolve(&c, "a").unwrap();
        set_muted(&mut c, &tgt, true, "board").unwrap();
        let tgt = resolve(&c, "fam").unwrap();
        set_muted(&mut c, &tgt, true, "board").unwrap();
        put(&mut c, "a", None, "2026-11-20", 1, "reviewer");
        put(&mut c, "b", None, "2026-11-20", 1, "reviewer");
        let reg = compute(&c, &SignalRules::default(), d("2026-11-20")).unwrap();
        assert!(reg
            .signals
            .iter()
            .all(|v| v.state == "muted" && v.seen == 3));
        assert!(due(&reg, None).is_empty());
        let tgt = resolve(&c, "a").unwrap();
        set_muted(&mut c, &tgt, false, "board").unwrap();
        set_muted(&mut c, &Target::Family("fam".into()), false, "board").unwrap();
        assert_eq!(
            due_keys(&c, &SignalRules::default(), "2026-11-20"),
            ["recurrence:a", "recurrence:b"]
        );
        assert_eq!(resolve(&c, "unknown").err().unwrap().code, 1);
    }

    #[test]
    fn a_note_tells_the_mute_of_the_signal_or_its_family() {
        let mut c = mem();
        put(&mut c, "a", None, "2026-11-18", 1, "reviewer");
        put(&mut c, "b", Some("fam"), "2026-11-18", 1, "reviewer");
        let sig = |c: &mut Connection, e: &str| {
            let (s, _) = note(
                c,
                &Note {
                    fingerprint: e,
                    title: "seen",
                    ref_url: None,
                    family: None,
                    count: 1,
                    task: None,
                    day: d("2026-11-19"),
                    backlog: false,
                },
                "reviewer",
            )
            .unwrap();
            mute_of(c, &s).unwrap()
        };
        assert_eq!(sig(&mut c, "a"), None);
        assert_eq!(sig(&mut c, "b"), None);
        let tgt = resolve(&c, "a").unwrap();
        set_muted(&mut c, &tgt, true, "board").unwrap();
        set_muted(&mut c, &Target::Family("fam".into()), true, "board").unwrap();
        let a = sig(&mut c, "a").unwrap();
        assert_eq!((a.on, a.key.as_str()), ("signal", "a"));
        assert!(a
            .line()
            .ends_with("(signal): stop noting it, exclude it at the source"));
        let b = sig(&mut c, "b").unwrap();
        assert_eq!((b.on, b.key.as_str()), ("family", "fam"));
        assert!(b.line().starts_with("muted since 20"), "{}", b.line());
        assert!(b.line().contains("(family fam)"), "{}", b.line());
        set_muted(&mut c, &Target::Family("fam".into()), false, "board").unwrap();
        assert_eq!(sig(&mut c, "b"), None);
    }

    fn put_backlog(c: &mut Connection, e: &str, fam: &str, day: &str, count: i64) {
        note(
            c,
            &Note {
                fingerprint: e,
                title: "debt",
                ref_url: None,
                family: Some(fam),
                count,
                task: None,
                day: d(day),
                backlog: true,
            },
            "sentinel",
        )
        .unwrap();
    }

    #[test]
    fn stock_is_never_due_nor_its_family() {
        let mut c = mem();
        for day in ["2026-11-18", "2026-11-19", "2026-11-20"] {
            for n in 1..=5 {
                put_backlog(&mut c, &format!("debt:{n}"), "debt:module", day, 10 + n);
            }
        }
        put(&mut c, "debt:1", None, "2026-11-20", 1, "sentinel");
        let reg = compute(&c, &SignalRules::default(), d("2026-11-20")).unwrap();
        assert!(reg
            .signals
            .iter()
            .all(|v| v.state == "backlog" && v.signal.backlog && v.seen == 3));
        let fam = &reg.families[0];
        assert_eq!((fam.state, fam.backlog, fam.active), ("backlog", true, 5));
        assert!(due(&reg, None).is_empty(), "neither signal nor family");
        let (_, h) = show(&c, &reg, "debt:3").unwrap();
        assert_eq!(h[0].count, 13, "the count of the day stays");

        let id = paused_task(&mut c, "debt:2", "2026-11-01T00:00:00Z");
        let reg = compute(&c, &SignalRules::default(), d("2026-11-20")).unwrap();
        let v = reg
            .signals
            .iter()
            .find(|v| v.signal.fingerprint == "debt:2")
            .unwrap();
        assert_eq!((v.state, v.linked_task), ("backlog", Some(id)), "no resume");
        assert!(due(&reg, None).is_empty());

        set_muted(&mut c, &Target::Family("debt:module".into()), true, "board").unwrap();
        assert_eq!(state(&c, "2026-11-20", "debt:4"), "muted");
    }

    #[test]
    fn per_agent_override() {
        let mut c = mem();
        for day in ["2026-11-19", "2026-11-20"] {
            put(&mut c, "s", None, day, 1, "sentinel");
            put(&mut c, "h", None, day, 1, "listener");
        }
        let rules: SignalRules =
            serde_json::from_str(r#"{"agents": {"sentinel": {"min_days": 2}}}"#).unwrap();
        assert_eq!(due_keys(&c, &rules, "2026-11-20"), ["recurrence:s"]);
    }

    fn epic(c: &mut Connection) -> String {
        let id = db::add_epic(c, "Tools", "", "", "", "board").ok().unwrap();
        format!("skipper-{id}")
    }

    #[test]
    fn annotation_is_kept_on_the_signal_replaced_and_traced() {
        let mut c = mem();
        for day in ["2026-11-18", "2026-11-19", "2026-11-20"] {
            put(&mut c, "lint:A", Some("lint"), day, 1, "tracker");
        }
        let text = "No public equivalent: do not check again.";
        assert!(annotate(&mut c, "lint:A", text, "tracker").unwrap());
        assert!(
            !annotate(&mut c, " lint:A ", &format!("{text}\n"), "tracker").unwrap(),
            "same text: no version"
        );
        let reg = compute(&c, &SignalRules::default(), d("2026-11-20")).unwrap();
        let out = due(&reg, Some("tracker"));
        assert_eq!(out[0]["annotation"]["body"], text, "{out:?}");
        assert_eq!(out[0]["annotation"]["author"], "tracker");
        let skipper = epic(&mut c);
        assert!(annotate(&mut c, "lint:A", "Out of scope.", &skipper).unwrap());
        let h = annotation_history(&c, "lint:A").unwrap();
        assert_eq!(
            h.iter()
                .map(|a| (a.body.as_str(), a.author.as_str()))
                .collect::<Vec<_>>(),
            [("Out of scope.", skipper.as_str()), (text, "tracker")]
        );
        assert!(annotate(&mut c, "lint", "Family of the linter.", "board").unwrap());
        let reg = compute(&c, &SignalRules::default(), d("2026-11-20")).unwrap();
        assert_eq!(
            reg.signals[0].annotation.as_ref().unwrap().body,
            "Out of scope."
        );
        let b = board(&c, &reg).unwrap();
        assert_eq!(
            b["annotations"]["lint:A"][0]["body"], text,
            "earlier versions"
        );
        assert!(b["annotations"].get("lint").is_none(), "one version only");
        assert!(annotate(&mut c, "lint:A", "", "cli").unwrap(), "cleared");
        assert!(!annotate(&mut c, "lint:A", " ", "cli").unwrap());
        let reg = compute(&c, &SignalRules::default(), d("2026-11-20")).unwrap();
        assert!(reg.signals[0].annotation.is_none());
        assert_eq!(annotation_history(&c, "lint:A").unwrap().len(), 3);
        let err = annotate(&mut c, "sentry:none", "x", "tracker").unwrap_err();
        assert_eq!(err.code, 1, "unknown key");
        for author in ["test", "skipper-999", "pawn-3"] {
            let err = annotate(&mut c, "lint:A", "x", author).unwrap_err();
            assert_eq!(err.code, 2, "{author}");
            assert!(err.message.contains("tracker"), "{}", err.message);
        }
        let long = "x".repeat(ANNOTATION_MAX + 1);
        assert_eq!(
            annotate(&mut c, "lint:A", &long, "tracker")
                .unwrap_err()
                .code,
            2
        );
        assert!(annotate(&mut c, "lint:A", &long[1..], "tracker").unwrap());
        assert_eq!(annotation_history(&c, "lint:A").unwrap().len(), 4);
    }

    fn tool_rules() -> SignalRules {
        serde_json::from_str(
            r#"{"agents": {"tracker": {"min_days": 3}},
                "families": {"tool": {"min_days": 1, "family_min": 2, "owner": "tracker", "open": true}}}"#,
        )
        .unwrap()
    }

    fn tool_note<'a>(fingerprint: &'a str, family: &'a str) -> Note<'a> {
        Note {
            fingerprint,
            title: "make looks for a missing shell",
            ref_url: None,
            family: Some(family),
            count: 1,
            task: None,
            day: d("2026-11-20"),
            backlog: false,
        }
    }

    #[test]
    fn family_rule_overrides_the_agent() {
        let mut c = mem();
        let rules = tool_rules();
        note_by(
            &mut c,
            &tool_note("tool:pnpm:install", "tool:pnpm"),
            "tracker",
            &rules,
        )
        .unwrap();
        put(&mut c, "lint:B", None, "2026-11-20", 1, "tracker");
        assert_eq!(
            due_keys(&c, &rules, "2026-11-20"),
            ["recurrence:tool:pnpm:install"]
        );
        note_by(
            &mut c,
            &tool_note("tool:pnpm:lock", "tool:pnpm"),
            "tracker",
            &rules,
        )
        .unwrap();
        let keys = due_keys(&c, &rules, "2026-11-20");
        assert_eq!(keys, ["family:tool:pnpm"], "family_min 2 of the rule");
    }

    #[test]
    fn open_family_takes_any_agent_and_records_the_owner() {
        let mut c = mem();
        let rules = tool_rules();
        let skipper = epic(&mut c);
        let (s, _) = note_by(
            &mut c,
            &tool_note("tool:make:zsh", "tool:make"),
            &skipper,
            &rules,
        )
        .unwrap();
        assert_eq!(s.agent, "tracker", "the owner of the rule");
        let (s, _) = note_by(
            &mut c,
            &tool_note("tool:mcp:list", "tool:mcp"),
            "board",
            &rules,
        )
        .unwrap();
        assert_eq!(s.agent, "tracker", "the operator notes it too");
        for (author, family) in [
            (skipper.as_str(), "sentry"),
            ("test", "tool:make"),
            ("skipper-999", "tool:make"),
        ] {
            let err = note_by(&mut c, &tool_note("x:1", family), author, &rules).unwrap_err();
            assert_eq!(err.code, 2, "{author} {family}");
        }
        assert_eq!(all(&c).unwrap().len(), 2, "nothing written");
    }

    #[test]
    fn create_task_links_and_refuses_twice() {
        let mut c = mem();
        let day = day_str(today());
        note(
            &mut c,
            &Note {
                fingerprint: "sentry:Z",
                title: "fix: z",
                ref_url: Some("https://example.com/z"),
                family: Some("fam:z"),
                count: 7,
                task: None,
                day: today(),
                backlog: false,
            },
            "sentinel",
        )
        .unwrap();
        put(&mut c, "sentry:Y", Some("fam:z"), &day, 1, "listener");
        let rules = SignalRules::default();
        let tgt = resolve(&c, "sentry:Z").unwrap();
        let id = create_task(&mut c, &rules, &tgt, "board").unwrap();
        let t = db::get(&c, id).unwrap().unwrap();
        assert_eq!(
            (t.state.as_str(), t.agent.as_str(), t.source.as_str()),
            ("ready", "sentinel", "https://example.com/z"),
            "the click of the operator is the go-ahead"
        );
        assert!(t.facts.contains(&format!("- {day}: 7")), "{}", t.facts);
        let reg = compute(&c, &rules, today()).unwrap();
        let v = reg
            .signals
            .iter()
            .find(|v| v.signal.fingerprint == "sentry:Z")
            .unwrap();
        assert_eq!((v.state, v.signal.task_id), ("task", Some(id)));
        let tgt = resolve(&c, "sentry:Z").unwrap();
        assert_eq!(
            create_task(&mut c, &rules, &tgt, "board").unwrap_err().code,
            3
        );
        let tgt = resolve(&c, "fam:z").unwrap();
        let fam = create_task(&mut c, &rules, &tgt, "board").unwrap();
        let ft = db::get(&c, fam).unwrap().unwrap();
        assert_eq!(
            (ft.fingerprint.as_str(), ft.agent.as_str()),
            ("fam:z", "listener")
        );
        assert!(ft.facts.contains("`sentry:Y`"));
    }

    #[test]
    fn epic_from_a_signal_then_a_task_after_its_close() {
        let mut c = mem();
        put(
            &mut c,
            "sentry:W",
            None,
            &today().to_string(),
            2,
            "sentinel",
        );
        let rules = SignalRules::default();
        let tgt = resolve(&c, "sentry:W").unwrap();
        assert_eq!(
            create_epic(&mut c, &rules, &tgt, "captain")
                .unwrap_err()
                .code,
            2,
            "only the operator"
        );
        let epic = create_epic(&mut c, &rules, &tgt, "board").unwrap();
        let e = db::get(&c, epic).unwrap().unwrap();
        assert!(e.is_epic() && e.fingerprint == "epic:sentry:W");
        assert_eq!(
            create_epic(&mut c, &rules, &tgt, "board").unwrap_err().code,
            3
        );
        assert_eq!(
            create_task(&mut c, &rules, &tgt, "board").unwrap_err().code,
            3
        );
        let mut f = db::Fields::default();
        f.set("state", "ignored");
        db::update_task(&mut c, &epic.to_string(), f, "board", None).unwrap();
        let id = create_task(&mut c, &rules, &tgt, "board").unwrap();
        let t = db::get(&c, id).unwrap().unwrap();
        assert_eq!(
            (t.fingerprint.as_str(), t.state.as_str()),
            ("sentry:W", "ready")
        );
        let reg = compute(&c, &rules, today()).unwrap();
        assert_eq!(
            reg.signals[0].linked_task,
            Some(id),
            "the task after the epic"
        );
    }

    /// A task of `fingerprint` in `state` (through `proposed`, so that the close has its event).
    fn task_in(c: &mut Connection, fingerprint: &str, state: &str) -> i64 {
        let mut f = db::Fields::default();
        f.set("fingerprint", fingerprint);
        f.set("title", "t");
        f.set("agent", "sentinel");
        f.set("complexity", "easy");
        let id = db::add_task(c, f, "t").ok().unwrap();
        let mut s = db::Fields::default();
        s.set("state", state);
        db::update_task(c, &id.to_string(), s, "captain", None).unwrap();
        id
    }

    /// Dates the last `state` event of a task at `at`.
    fn closed_on(c: &Connection, id: i64, at: &str) {
        c.execute(
            "UPDATE events SET at = ?1 WHERE id = (SELECT max(id) FROM events \
             WHERE task_id = ?2 AND kind = 'state')",
            params![at, id],
        )
        .unwrap();
    }

    fn due_json(c: &Connection, rules: &SignalRules, today: &str) -> Vec<Value> {
        due(&compute(c, rules, d(today)).unwrap(), None)
    }

    /// Spec `signals` "Arbiter declines a due signal", "Second decline", "No text", "Unknown key".
    #[test]
    fn decline_records_the_date_and_the_annotation() {
        let mut c = mem();
        for day in ["2026-11-18", "2026-11-19", "2026-11-20"] {
            put(&mut c, "sentry:APP-1", None, day, 1, "sentinel");
        }
        let at = decline(
            &mut c,
            "sentry:APP-1",
            "Weak: 3 users, no data lost.",
            "captain",
        )
        .unwrap();
        let reg = compute(&c, &SignalRules::default(), today()).unwrap();
        let (v, _) = show(&c, &reg, "sentry:APP-1").unwrap();
        assert_eq!(v.declined_at.as_deref(), Some(at.as_str()));
        assert_eq!(v.declines, 1, "a first decline");
        let a = v.annotation.unwrap();
        assert_eq!(
            (a.body.as_str(), a.author.as_str()),
            ("Weak: 3 users, no data lost.", "captain")
        );
        assert!(v.signal.muted_at.is_none(), "a decline does not mute");
        let again = decline_at(
            &mut c,
            "sentry:APP-1",
            "Still weak.",
            "board",
            "2030-01-01T00:00:00Z",
        )
        .unwrap();
        let reg = compute(&c, &SignalRules::default(), today()).unwrap();
        let (v, _) = show(&c, &reg, "sentry:APP-1").unwrap();
        assert_eq!(
            v.declined_at.as_deref(),
            Some(again.as_str()),
            "date replaced"
        );
        assert_eq!(v.declines, 2, "a second decline");
        let before = annotation_history(&c, "sentry:APP-1").unwrap().len();
        for (key, body, author) in [
            ("sentry:APP-1", "", "captain"),
            ("sentry:APP-1", "  ", "captain"),
            ("sentry:NONE", "x", "captain"),
            ("sentry:APP-1", "x", "test"),
        ] {
            let err = decline(&mut c, key, body, author).unwrap_err();
            assert_eq!(err.code, 2, "{key} {body:?} {author}: {}", err.message);
        }
        assert_eq!(
            annotation_history(&c, "sentry:APP-1").unwrap().len(),
            before
        );
        let n: i64 = c
            .query_row("SELECT count(*) FROM signal_declines", [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 1, "nothing recorded by the refusals");
        let count: i64 = c
            .query_row("SELECT count FROM signal_declines", [], |r| r.get(0))
            .unwrap();
        assert_eq!(count, 2, "the refusals leave the count");
    }

    /// Spec `signals` "Declined yesterday", "It comes back", "It stops".
    #[test]
    fn a_declined_signal_counts_the_days_after_its_decline() {
        let mut c = mem();
        for day in [
            "2026-11-15",
            "2026-11-16",
            "2026-11-17",
            "2026-11-18",
            "2026-11-19",
        ] {
            put(&mut c, "a", None, day, 1, "sentinel");
        }
        let rules = SignalRules::default();
        decline_at(&mut c, "a", "Not now.", "captain", "2026-11-19T18:00:00Z").unwrap();
        put(&mut c, "a", None, "2026-11-20", 1, "sentinel");
        assert!(
            due_keys(&c, &rules, "2026-11-20").is_empty(),
            "declined yesterday"
        );
        assert_eq!(state(&c, "2026-11-20", "a"), "weak");
        for day in ["2026-11-21", "2026-11-22"] {
            put(&mut c, "a", None, day, 1, "sentinel");
        }
        let out = due_json(&c, &rules, "2026-11-22");
        assert_eq!(out.len(), 1, "{out:?}");
        assert_eq!(
            (
                &out[0]["reason"],
                &out[0]["declined_at"],
                &out[0]["counted"]
            ),
            (
                &json!("declined"),
                &json!("2026-11-19T18:00:00Z"),
                &json!(3)
            )
        );
        assert!(
            due_keys(&c, &rules, "2026-11-29").is_empty(),
            "it stops: never seen in the window"
        );
        put(&mut c, "b", None, "2026-11-01", 1, "sentinel");
        decline_at(&mut c, "b", "Not now.", "captain", "2026-11-10T00:00:00Z").unwrap();
        assert!(
            due_keys(&c, &rules, "2026-11-20").is_empty(),
            "declined 10 days ago, unseen"
        );
    }

    /// Spec `signals` "Declined family": three new fingerprints, `family_min` 5.
    #[test]
    fn a_declined_family_counts_the_fingerprints_seen_after_it() {
        let mut c = mem();
        for n in 1..=5 {
            put(
                &mut c,
                &format!("f:{n}"),
                Some("fam"),
                "2026-11-15",
                1,
                "sentinel",
            );
        }
        let rules = SignalRules::default();
        assert_eq!(due_keys(&c, &rules, "2026-11-18"), ["family:fam"]);
        decline_at(
            &mut c,
            "fam",
            "Known noise.",
            "captain",
            "2026-11-18T09:00:00Z",
        )
        .unwrap();
        for n in 6..=8 {
            put(
                &mut c,
                &format!("f:{n}"),
                Some("fam"),
                "2026-11-19",
                1,
                "sentinel",
            );
        }
        let reg = compute(&c, &rules, d("2026-11-20")).unwrap();
        let fam = reg.families.iter().find(|f| f.family == "fam").unwrap();
        assert_eq!((fam.active, fam.counted, fam.state), (8, 3, "weak"));
        assert_eq!(fam.declined_at.as_deref(), Some("2026-11-18T09:00:00Z"));
        assert!(due(&reg, None).is_empty());
        for n in 9..=10 {
            put(
                &mut c,
                &format!("f:{n}"),
                Some("fam"),
                "2026-11-20",
                1,
                "sentinel",
            );
        }
        let out = due_json(&c, &rules, "2026-11-20");
        assert_eq!(
            (&out[0]["kind"], &out[0]["reason"], &out[0]["counted"]),
            (&json!("family"), &json!("declined"), &json!(5))
        );
    }

    /// Spec `signals` "Task sent back to the memory", "Ignored without a decline", "Merged task".
    #[test]
    fn a_decline_after_the_close_frees_the_signal_from_an_ignored_task() {
        let mut c = mem();
        let rules = SignalRules::default();
        for day in ["2026-11-10", "2026-11-11", "2026-11-12"] {
            put(&mut c, "sentry:I", None, day, 1, "sentinel");
            put(&mut c, "sentry:M", None, day, 1, "sentinel");
            put(&mut c, "sentry:K", None, day, 1, "sentinel");
        }
        let ignored = task_in(&mut c, "sentry:I", "ignored");
        closed_on(&c, ignored, "2026-11-12T10:00:00Z");
        let kept = task_in(&mut c, "sentry:K", "ignored");
        closed_on(&c, kept, "2026-11-12T10:00:00Z");
        let merged = task_in(&mut c, "sentry:M", "merged");
        closed_on(&c, merged, "2026-11-12T10:00:00Z");
        decline_at(
            &mut c,
            "sentry:I",
            "Back to the memory.",
            "captain",
            "2026-11-12T11:00:00Z",
        )
        .unwrap();
        decline_at(
            &mut c,
            "sentry:K",
            "Before the close.",
            "captain",
            "2026-11-12T09:00:00Z",
        )
        .unwrap();
        decline_at(
            &mut c,
            "sentry:M",
            "Not now.",
            "captain",
            "2026-11-12T11:00:00Z",
        )
        .unwrap();
        for day in ["2026-11-13", "2026-11-14", "2026-11-15"] {
            for k in ["sentry:I", "sentry:M", "sentry:K"] {
                put(&mut c, k, None, day, 1, "sentinel");
            }
        }
        let out = due_json(&c, &rules, "2026-11-15");
        assert_eq!(out.len(), 1, "{out:?}");
        assert_eq!(
            (
                &out[0]["fingerprint"],
                &out[0]["reason"],
                &out[0]["task_id"]
            ),
            (&json!("sentry:I"), &json!("declined"), &json!(ignored))
        );
        assert_eq!(out[0]["task_state"], "ignored");
        assert_eq!(
            state(&c, "2026-11-15", "sentry:K"),
            "task",
            "declined before the close"
        );
        assert_eq!(state(&c, "2026-11-15", "sentry:M"), "task", "merged task");
        let fresh = task_in(&mut c, "sentry:Z", "ignored");
        put(&mut c, "sentry:Z", None, "2026-11-15", 1, "sentinel");
        assert_eq!(
            state(&c, "2026-11-15", "sentry:Z"),
            "task",
            "ignored, never declined"
        );
        assert!(db::get(&c, fresh).unwrap().is_some());
    }

    /// A merged task whose outcome for its last merge is `persistent`.
    fn persistent_task(c: &mut Connection, fingerprint: &str, merged_at: &str) -> i64 {
        let id = task_in(c, fingerprint, "merged");
        closed_on(c, id, merged_at);
        c.execute(
            "INSERT INTO outcomes (task_id, merged_at, rule, result, result_at) \
             VALUES (?1, ?2, 'grace=2,calm=7', 'persistent', ?2)",
            params![id, merged_at],
        )
        .unwrap();
        id
    }

    /// Spec `signals` "The fix did not hold" and "Declined after it came back".
    #[test]
    fn a_persistent_merge_sends_the_signal_back_to_the_due_list() {
        let mut c = mem();
        let rules = SignalRules::default();
        let id = persistent_task(&mut c, "sentry:H", "2026-11-08T10:00:00Z");
        for day in [
            "2026-11-07",
            "2026-11-10",
            "2026-11-14",
            "2026-11-16",
            "2026-11-18",
            "2026-11-20",
        ] {
            put(&mut c, "sentry:H", None, day, 1, "sentinel");
        }
        let out = due_json(&c, &rules, "2026-11-20");
        assert_eq!(out.len(), 1, "{out:?}");
        assert_eq!(
            (&out[0]["reason"], &out[0]["task_id"], &out[0]["counted"]),
            (&json!("persistent"), &json!(id), &json!(4))
        );
        let tight = SignalRules {
            grace_days: 9,
            ..SignalRules::default()
        };
        assert!(
            due_keys(&c, &tight, "2026-11-20").is_empty(),
            "only the days after the merge day plus the grace"
        );
        decline_at(
            &mut c,
            "sentry:H",
            "The rest is noise.",
            "captain",
            "2026-11-20T12:00:00Z",
        )
        .unwrap();
        put(&mut c, "sentry:H", None, "2026-11-21", 1, "sentinel");
        assert!(
            due_keys(&c, &rules, "2026-11-21").is_empty(),
            "declined after it came back"
        );
        for day in ["2026-11-22", "2026-11-23"] {
            put(&mut c, "sentry:H", None, day, 1, "sentinel");
        }
        let out = due_json(&c, &rules, "2026-11-23");
        assert_eq!(
            (&out[0]["reason"], &out[0]["task_id"]),
            (&json!("declined"), &json!(id))
        );
        let plain = task_in(&mut c, "sentry:Q", "merged");
        put(&mut c, "sentry:Q", None, "2026-11-23", 1, "sentinel");
        assert_eq!(
            state(&c, "2026-11-23", "sentry:Q"),
            "task",
            "merged without an outcome"
        );
        assert!(db::get(&c, plain).unwrap().is_some());
    }

    fn strength(c: &Connection, today: &str, e: &str) -> i64 {
        let reg = compute(c, &SignalRules::default(), d(today)).unwrap();
        reg.signals
            .iter()
            .find(|v| v.signal.fingerprint == e)
            .unwrap()
            .strength
    }

    /// The day `n` days before `day`.
    fn before(day: &str, n: i64) -> String {
        day_str(d(day) - Duration::days(n))
    }

    /// Spec `signals` "Steady and alone in its source", "Not seen in the window".
    #[test]
    fn strength_of_a_steady_signal_and_of_an_old_one() {
        let mut c = mem();
        for n in 0..7 {
            put(
                &mut c,
                "tool:a",
                None,
                &before("2026-11-20", n),
                1,
                "sentinel",
            );
        }
        put(&mut c, "old:b", None, "2026-11-10", 9, "sentinel");
        assert_eq!(strength(&c, "2026-11-20", "tool:a"), 70);
        assert_eq!(strength(&c, "2026-11-20", "old:b"), 0);
        assert_eq!(source_of("sentry:api:403"), "sentry");
        assert_eq!(source_of("plain"), "plain");
    }

    /// Spec `signals` "Loud source against a steady one".
    #[test]
    fn a_loud_source_does_not_outrank_a_steady_one() {
        let mut c = mem();
        for n in [0, 3] {
            put(
                &mut c,
                "perf:A",
                None,
                &before("2026-11-20", n),
                150_000,
                "sentinel",
            );
        }
        for n in 0..6 {
            put(
                &mut c,
                "tool:B",
                None,
                &before("2026-11-20", n),
                1,
                "sentinel",
            );
        }
        let (a, b) = (
            strength(&c, "2026-11-20", "perf:A"),
            strength(&c, "2026-11-20", "tool:B"),
        );
        assert!(b > a, "A {a}, B {b}");
        assert_eq!((a, b), (41, 64));
    }

    /// Spec `signals` "Rank inside a source".
    #[test]
    fn strength_rises_with_the_rank_inside_a_source() {
        let mut c = mem();
        for (k, n) in [
            ("sentry:1", 1),
            ("sentry:5", 5),
            ("sentry:20", 20),
            ("sentry:400", 400),
        ] {
            for day in 0..3 {
                put(&mut c, k, None, &before("2026-11-20", day), n, "sentinel");
            }
        }
        let s: Vec<i64> = ["sentry:1", "sentry:5", "sentry:20", "sentry:400"]
            .iter()
            .map(|k| strength(&c, "2026-11-20", k))
            .collect();
        assert_eq!(s, [25, 40, 55, 70]);
    }

    /// Spec `signals` "Family": the highest strength of its members.
    #[test]
    fn a_family_takes_the_strength_of_its_strongest_member() {
        let mut c = mem();
        for (k, days) in [("a:1", 1), ("b:1", 3), ("c:1", 2)] {
            for n in 0..days {
                put(
                    &mut c,
                    k,
                    Some("fam"),
                    &before("2026-11-20", n),
                    1,
                    "sentinel",
                );
            }
        }
        let reg = compute(&c, &SignalRules::default(), d("2026-11-20")).unwrap();
        let of = |k: &str| {
            reg.signals
                .iter()
                .find(|v| v.signal.fingerprint == k)
                .unwrap()
                .strength
        };
        assert_eq!((of("a:1"), of("b:1"), of("c:1")), (36, 47, 41));
        let fam = reg.families.iter().find(|f| f.family == "fam").unwrap();
        assert_eq!(fam.strength, 47);
    }

    /// Spec `signals` "Declined yesterday", and a `persistent` merge.
    #[test]
    fn a_decline_and_a_merge_cut_the_days_of_the_strength() {
        let mut c = mem();
        for n in 1..=6 {
            put(&mut c, "x:a", None, &before("2026-11-20", n), 1, "sentinel");
        }
        decline_at(&mut c, "x:a", "Not now.", "captain", "2026-11-19T09:00:00Z").unwrap();
        put(&mut c, "x:a", None, "2026-11-20", 1, "sentinel");
        let reg = compute(&c, &SignalRules::default(), d("2026-11-20")).unwrap();
        let (v, _) = show(&c, &reg, "x:a").unwrap();
        // One day of seven, alone in its source, declined once: (6 + 30) / 2.
        assert_eq!((v.seen, v.counted, v.declines, v.strength), (7, 1, 1, 18));
        // Merged on the 14th, grace of 2 days: only the 17th and after count.
        persistent_task(&mut c, "y:b", "2026-11-14T10:00:00Z");
        for n in 0..7 {
            put(&mut c, "y:b", None, &before("2026-11-20", n), 1, "sentinel");
        }
        let reg = compute(&c, &SignalRules::default(), d("2026-11-20")).unwrap();
        let (v, _) = show(&c, &reg, "y:b").unwrap();
        assert_eq!((v.counted, v.strength), (4, 53));
    }

    /// Spec `signals` "Order of the due list" and "Same strength".
    #[test]
    fn the_due_list_comes_strongest_first() {
        let mut c = mem();
        for (k, days) in [("a:3", 3), ("b:6", 6), ("c:4", 4)] {
            for n in 0..days {
                put(&mut c, k, None, &before("2026-11-20", n), 1, "sentinel");
            }
        }
        for n in 1..=3 {
            put(
                &mut c,
                "d:old",
                None,
                &before("2026-11-20", n),
                1,
                "sentinel",
            );
        }
        let out = due_json(&c, &SignalRules::default(), "2026-11-20");
        let got: Vec<(&str, i64)> = out
            .iter()
            .map(|e| {
                (
                    e["fingerprint"].as_str().unwrap(),
                    e["strength"].as_i64().unwrap(),
                )
            })
            .collect();
        assert_eq!(
            got,
            [("b:6", 64), ("c:4", 53), ("a:3", 47), ("d:old", 47)],
            "same strength: the one seen today first"
        );
    }

    /// Spec `signals` "Strength of a signal": the weights and the divisor of the declines.
    #[test]
    fn strength_of_weighs_the_days_the_rank_and_the_declines() {
        assert_eq!(strength_of(7, 7, 0.5, 0), 70);
        assert_eq!(strength_of(7, 7, 0.5, 1), 35);
        assert_eq!(strength_of(7, 7, 0.5, 2), 23);
        assert_eq!(strength_of(0, 7, 1.0, 0), 0, "no day");
        assert_eq!(strength_of(7, 7, 1.0, 0), 100);
        assert_eq!(rank_share(&[1.0], 1.0), 0.5, "alone in its source");
        assert_eq!(
            rank_share(&[1.0, 1.0, 1.0], 1.0),
            0.5,
            "every count the same"
        );
        assert_eq!(rank_share(&[1.0, 3.0], 3.0), 0.75);
    }

    /// Spec `signals` "Source where every count is the same".
    #[test]
    fn a_flat_source_gives_half_of_the_rank_to_each_signal() {
        let mut c = mem();
        for (k, days) in [("alert:5", 5), ("alert:3", 3), ("alert:1", 1)] {
            for n in 0..days {
                put(&mut c, k, None, &before("2026-11-20", n), 1, "sentinel");
            }
        }
        let s: Vec<i64> = ["alert:5", "alert:3", "alert:1"]
            .iter()
            .map(|k| strength(&c, "2026-11-20", k))
            .collect();
        assert_eq!(s, [59, 47, 36]);
    }

    /// Spec `signals` "Same count over the window, another intensity": the only two signals of
    /// their source.
    #[test]
    fn the_rank_compares_the_count_per_day_seen() {
        let mut c = mem();
        for n in 0..6 {
            put(&mut c, "x:A", None, &before("2026-11-20", n), 1, "sentinel");
        }
        for n in 0..2 {
            put(&mut c, "x:B", None, &before("2026-11-20", n), 3, "sentinel");
        }
        assert_eq!(
            (
                strength(&c, "2026-11-20", "x:B"),
                strength(&c, "2026-11-20", "x:A")
            ),
            (56, 49)
        );
    }

    fn view<'a>(reg: &'a Registry, e: &str) -> &'a SignalView {
        reg.signals
            .iter()
            .find(|v| v.signal.fingerprint == e)
            .unwrap()
    }

    /// Spec `signals` "Penalty of a declined signal": "Declined once", "Declined twice", "Signal
    /// and family declined".
    #[test]
    fn each_decline_divides_the_strength() {
        let mut c = mem();
        for n in 0..7 {
            put(
                &mut c,
                "one:a",
                None,
                &before("2026-11-20", n),
                1,
                "sentinel",
            );
            put(
                &mut c,
                "two:a",
                None,
                &before("2026-11-20", n),
                1,
                "sentinel",
            );
        }
        let at = "2026-11-13T09:00:00Z";
        decline_at(&mut c, "one:a", "Not now.", "captain", at).unwrap();
        decline_at(&mut c, "two:a", "Not now.", "captain", at).unwrap();
        decline_at(&mut c, "two:a", "Still not.", "captain", at).unwrap();
        let reg = compute(&c, &SignalRules::default(), d("2026-11-20")).unwrap();
        let (one, two) = (view(&reg, "one:a"), view(&reg, "two:a"));
        assert_eq!((one.counted, one.declines, one.strength), (7, 1, 35));
        assert_eq!((two.counted, two.declines, two.strength), (7, 2, 23));
        put(&mut c, "f:1", Some("fam"), "2026-11-20", 1, "sentinel");
        decline_at(&mut c, "f:1", "Not now.", "captain", at).unwrap();
        decline_at(&mut c, "fam", "Known noise.", "captain", at).unwrap();
        let reg = compute(&c, &SignalRules::default(), d("2026-11-20")).unwrap();
        let fam = reg.families.iter().find(|f| f.family == "fam").unwrap();
        assert_eq!((view(&reg, "f:1").declines, fam.declines), (2, 1));
        // A signal whose family key is its own fingerprint: one row, counted once.
        put(
            &mut c,
            "self:1",
            Some("self:1"),
            "2026-11-20",
            1,
            "sentinel",
        );
        decline_at(&mut c, "self:1", "Not now.", "captain", at).unwrap();
        let reg = compute(&c, &SignalRules::default(), d("2026-11-20")).unwrap();
        assert_eq!(view(&reg, "self:1").declines, 1);
    }

    /// Spec `signals` "Back after a merge", "Declined again after the merge", "Never declined".
    #[test]
    fn a_signal_back_after_a_merge_takes_no_penalty() {
        let mut c = mem();
        let rules = SignalRules::default();
        put(&mut c, "sentry:H", None, "2026-11-07", 1, "sentinel");
        put(&mut c, "sentry:N", None, "2026-11-20", 1, "sentinel");
        for at in ["2026-11-07T10:00:00Z", "2026-11-07T11:00:00Z"] {
            decline_at(&mut c, "sentry:H", "Not now.", "captain", at).unwrap();
        }
        persistent_task(&mut c, "sentry:H", "2026-11-08T10:00:00Z");
        for day in [
            "2026-11-10",
            "2026-11-14",
            "2026-11-16",
            "2026-11-18",
            "2026-11-20",
        ] {
            put(&mut c, "sentry:H", None, day, 1, "sentinel");
        }
        let out = due_json(&c, &rules, "2026-11-20");
        assert_eq!(out.len(), 1, "{out:?}");
        assert_eq!(
            (&out[0]["reason"], &out[0]["declines"]),
            (&json!("persistent"), &json!(0))
        );
        let reg = compute(&c, &rules, d("2026-11-20")).unwrap();
        let n = view(&reg, "sentry:N");
        assert_eq!(
            (n.declined_at.as_deref(), n.declines),
            (None, 0),
            "never declined"
        );
        decline_at(
            &mut c,
            "sentry:H",
            "The rest is noise.",
            "captain",
            "2026-11-20T12:00:00Z",
        )
        .unwrap();
        for day in ["2026-11-21", "2026-11-22", "2026-11-23"] {
            put(&mut c, "sentry:H", None, day, 1, "sentinel");
        }
        let out = due_json(&c, &rules, "2026-11-23");
        assert_eq!(
            (&out[0]["reason"], &out[0]["declines"]),
            (&json!("declined"), &json!(3))
        );
    }

    /// Spec `signals` "Second try at work", and `create_task` on a closed or an open task.
    #[test]
    fn a_follow_up_takes_the_link_of_the_signal() {
        let mut c = mem();
        let rules = SignalRules::default();
        let first = persistent_task(&mut c, "sentry:S", "2026-11-01T10:00:00Z");
        let today = day_str(today());
        let days: Vec<String> = (0..3)
            .map(|n| day_str(super::today() - Duration::days(n)))
            .collect();
        for day in &days {
            put(&mut c, "sentry:S", None, day, 1, "sentinel");
        }
        let reg = compute(&c, &rules, super::today()).unwrap();
        assert_eq!(due(&reg, None)[0]["reason"], "persistent", "{today}");
        let tgt = resolve(&c, "sentry:S").unwrap();
        let id = create_task(&mut c, &rules, &tgt, "board").unwrap();
        let t = db::get(&c, id).unwrap().unwrap();
        assert_eq!(
            (t.fingerprint.as_str(), t.state.as_str(), t.follows),
            ("sentry:S#2", "ready", Some(first))
        );
        let reg = compute(&c, &rules, super::today()).unwrap();
        assert!(due(&reg, None).is_empty(), "the second try at work");
        let (v, _) = show(&c, &reg, "sentry:S").unwrap();
        assert_eq!((v.linked_task, v.state), (Some(id), "task"));
        let tgt = resolve(&c, "sentry:S").unwrap();
        let err = create_task(&mut c, &rules, &tgt, "board").unwrap_err();
        assert_eq!(err.code, 3, "open task: {}", err.message);
        let first_task = db::get(&c, first).unwrap().unwrap();
        assert_eq!(first_task.followed_by, Some(id));
        assert_eq!(first_task.state, "merged");
    }
}
