//! Schedules: a target that the tick fires at a time rule, a cron expression of 5 fields in the
//! local time of the machine, or one date (a one-shot schedule, deleted after it fires).
//!
//! A schedule of a resident or of a skipper records one `scheduled` wake, which the wakes step
//! delivers under the common rules. A schedule of a collector or of a job starts a process in its
//! own unit; the tick does not wait for it and reads its end at a later tick.
//!
//! The reason of a schedule is data of the operator or of a skipper: no prompt carries it.

use crate::config::{Config, Detach, Paths};
use crate::{collect, db, harness, residents, wakes, AppError, Result};
use chrono::{DateTime, Datelike, Duration, NaiveDate, NaiveDateTime, TimeZone, Timelike, Utc};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::os::fd::AsRawFd;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// The closed list of the targets of a schedule.
pub const TARGET_KINDS: [&str; 4] = ["resident", "skipper", "collector", "job"];
/// The targets that start a session of the harness.
const AGENT_KINDS: [&str; 2] = ["resident", "skipper"];
/// Length of the reason of a schedule (characters).
pub const REASON_MAX: usize = 500;
/// One-shot schedules that the skipper of an epic may keep pending for its epic.
pub const SKIPPER_PENDING_MAX: i64 = 3;
/// A missed cron run fires at the next tick when its minute is younger than this.
pub const MISSED_MAX_MIN: i64 = 60;
/// Cron of the schedules that the migration to v17 creates: the time of the collect timer.
pub const MIGRATION_CRON: &str = "0 8 * * 1-5";
/// Reason of the schedules that the migration to v17 creates.
pub const MIGRATION_REASON: &str = "created by the migration";
/// Reason of the same schedules on a new database (`csb init`).
pub const INIT_REASON: &str = "created by csb init";
/// Refusal of two time rules, or of none for a creation.
const ONE_RULE: &str =
    "a schedule takes one time rule: --cron \"<5 fields>\" or --at <date>, not both";
/// Timeout of a collect started by a schedule, like `TimeoutStartSec` of `csb-collect.service`.
const COLLECT_TIMEOUT_S: u64 = 3 * 3600;
/// A process whose run file is younger than this and that holds no lock yet is starting.
const START_GRACE_S: i64 = 60;
/// Length of the detail of a result (characters).
const DETAIL_MAX: usize = 240;
/// Days that the search of a cron minute reads at most (a 29 February comes back within 8 years).
const SEARCH_DAYS: i64 = 366 * 8;

fn usage(m: impl Into<String>) -> AppError {
    AppError::usage(m)
}

fn fmt_utc(t: DateTime<Utc>) -> String {
    t.format("%Y-%m-%dT%H:%M:%SZ").to_string()
}

fn parse_utc(s: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(s)
        .ok()
        .map(|d| d.with_timezone(&Utc))
}

fn local_of<Tz: TimeZone>(t: DateTime<Utc>, tz: &Tz) -> NaiveDateTime {
    t.with_timezone(tz).naive_local()
}

/// The UTC date of a local minute; in a gap of the clock change, the minute one hour later.
fn utc_of<Tz: TimeZone>(n: NaiveDateTime, tz: &Tz) -> Option<DateTime<Utc>> {
    tz.from_local_datetime(&n)
        .earliest()
        .or_else(|| tz.from_local_datetime(&(n + Duration::hours(1))).earliest())
        .map(|d| d.with_timezone(&Utc))
}

// ---------------------------------------------------------------------------------------------
// Cron

/// The fields of a cron expression: name, lowest and highest value.
const FIELDS: [(&str, u32, u32); 5] = [
    ("minute", 0, 59),
    ("hour", 0, 23),
    ("day of month", 1, 31),
    ("month", 1, 12),
    ("day of week", 0, 7),
];
const FORMS: &str = "forms of a field: *, 5, 1-5, 1,3, */15, 9-17/2";
const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];
/// Names of the days, from Sunday (0).
const DAYS: [&str; 7] = [
    "Sunday",
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
];

/// A cron expression of 5 fields: one bit per allowed value of each field.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cron {
    minutes: u64,
    hours: u64,
    days: u64,
    months: u64,
    /// Bit 0 is Sunday; 7 in the expression is read as 0.
    weekdays: u64,
    /// The field starts with `*`: the day rule reads both day fields with "and".
    days_star: bool,
    weekdays_star: bool,
}

fn number(s: &str, lo: u32, hi: u32) -> std::result::Result<u32, String> {
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
        return Err(format!("'{s}' is not a number"));
    }
    let n: u32 = s.parse().map_err(|_| format!("'{s}' is too large"))?;
    if n < lo || n > hi {
        return Err(format!("{n} is outside {lo}-{hi}"));
    }
    Ok(n)
}

/// The bits of one field: a list of `*`, `n`, `a-b`, `*/n` or `a-b/n`.
fn field(f: &str, lo: u32, hi: u32) -> std::result::Result<u64, String> {
    let mut mask = 0u64;
    for part in f.split(',') {
        let (base, step) = match part.split_once('/') {
            Some((b, s)) => (b, Some(number(s, 1, 60)?)),
            None => (part, None),
        };
        let (a, b) = if base == "*" {
            (lo, hi)
        } else if let Some((x, y)) = base.split_once('-') {
            let (x, y) = (number(x, lo, hi)?, number(y, lo, hi)?);
            if x > y {
                return Err(format!("the range {x}-{y} goes down"));
            }
            (x, y)
        } else {
            if step.is_some() {
                return Err(format!(
                    "'{part}': a step follows * or a range (*/n, a-b/n)"
                ));
            }
            let n = number(base, lo, hi)?;
            (n, n)
        };
        for v in (a..=b).step_by(step.unwrap_or(1) as usize) {
            mask |= 1 << v;
        }
    }
    Ok(mask)
}

/// The values of a mask, in order.
fn values(mask: u64, lo: u32, hi: u32) -> Vec<u32> {
    (lo..=hi).filter(|v| mask & (1 << v) != 0).collect()
}

/// Runs of consecutive values: `[1, 2, 3, 5]` → `[(1, 3), (5, 5)]`.
fn runs(v: &[u32]) -> Vec<(u32, u32)> {
    let mut out: Vec<(u32, u32)> = Vec::new();
    for &x in v {
        match out.last_mut() {
            Some(r) if r.1 + 1 == x => r.1 = x,
            _ => out.push((x, x)),
        }
    }
    out
}

/// "Monday to Friday", "Monday, Wednesday": a run of 3 or more is a range.
fn listed(v: &[u32], name: impl Fn(u32) -> String) -> String {
    let mut parts = Vec::new();
    for (a, b) in runs(v) {
        if b >= a + 2 {
            parts.push(format!("{} to {}", name(a), name(b)));
        } else {
            for x in a..=b {
                parts.push(name(x));
            }
        }
    }
    parts.join(", ")
}

impl Cron {
    /// Parses 5 fields. Code 2 for anything else, with the field named.
    pub fn parse(text: &str) -> Result<Cron> {
        let parts: Vec<&str> = text.split_whitespace().collect();
        if parts.len() != 5 {
            return Err(usage(format!(
                "cron '{text}': 5 fields expected (minute hour day-of-month month day-of-week), \
                 got {}; no seconds, no names, no @daily",
                parts.len()
            )));
        }
        let mut masks = [0u64; 5];
        for (i, (f, (name, lo, hi))) in parts.iter().zip(FIELDS).enumerate() {
            masks[i] = field(f, lo, hi).map_err(|why| {
                usage(format!(
                    "cron '{text}': field {name} ('{f}'): {why}; {FORMS}"
                ))
            })?;
        }
        let mut weekdays = masks[4];
        if weekdays & (1 << 7) != 0 {
            weekdays |= 1;
        }
        Ok(Cron {
            minutes: masks[0],
            hours: masks[1],
            days: masks[2],
            months: masks[3],
            weekdays: weekdays & 0x7f,
            days_star: parts[2].starts_with('*'),
            weekdays_star: parts[4].starts_with('*'),
        })
    }

    /// The day rule: when both day fields are restricted, one match is enough.
    pub fn matches_day(&self, d: NaiveDate) -> bool {
        if self.months & (1 << d.month()) == 0 {
            return false;
        }
        let dom = self.days & (1 << d.day()) != 0;
        let dow = self.weekdays & (1 << d.weekday().num_days_from_sunday()) != 0;
        if self.days_star || self.weekdays_star {
            dom && dow
        } else {
            dom || dow
        }
    }

    /// True when the minute `t` (seconds ignored) matches.
    #[cfg(test)]
    pub fn matches(&self, t: NaiveDateTime) -> bool {
        self.matches_day(t.date())
            && self.hours & (1 << t.hour()) != 0
            && self.minutes & (1 << t.minute()) != 0
    }

    /// The minutes of a matching day, in order: (hour, minute).
    fn times(&self) -> Vec<(u32, u32)> {
        let mut out = Vec::new();
        for h in values(self.hours, 0, 23) {
            for m in values(self.minutes, 0, 59) {
                out.push((h, m));
            }
        }
        out
    }

    /// True when every run falls in the active hours: each time of day, and each day of the week.
    /// A rule on the day of month alone falls on any day of the week: only its times count.
    fn inside(&self, w: &crate::config::Wake) -> bool {
        let free = |mask: u64, lo: u32, hi: u32| values(mask, lo, hi).len() as u32 == hi - lo + 1;
        let by_date = !free(self.days, 1, 31) && free(self.weekdays, 0, 6);
        self.times()
            .iter()
            .all(|(h, m)| w.active_minute(h * 60 + m))
            && (by_date
                || values(self.weekdays, 0, 6)
                    .iter()
                    .all(|d| w.active_day(((d + 6) % 7) as usize)))
    }

    /// The last matching minute `m` with `after < m <= upto`.
    pub fn prev_match(&self, after: NaiveDateTime, upto: NaiveDateTime) -> Option<NaiveDateTime> {
        let upto = upto.with_second(0)?.with_nanosecond(0)?;
        let times = self.times();
        let mut d = upto.date();
        for _ in 0..SEARCH_DAYS {
            if d < after.date() {
                return None;
            }
            if self.matches_day(d) {
                for (h, m) in times.iter().rev() {
                    let t = d.and_hms_opt(*h, *m, 0)?;
                    if t > upto {
                        continue;
                    }
                    return (t > after).then_some(t);
                }
            }
            d = d.pred_opt()?;
        }
        None
    }

    /// The first matching minute after `t`.
    pub fn next_after(&self, t: NaiveDateTime) -> Option<NaiveDateTime> {
        let times = self.times();
        let mut d = t.date();
        for _ in 0..SEARCH_DAYS {
            if self.matches_day(d) {
                for (h, m) in &times {
                    let c = d.and_hms_opt(*h, *m, 0)?;
                    if c > t {
                        return Some(c);
                    }
                }
            }
            d = d.succ_opt()?;
        }
        None
    }

    /// The rule in words: "Monday to Friday, at 09:55, 11:55, 13:55, 15:55, 17:55".
    pub fn words(&self) -> String {
        let all = |mask: u64, lo: u32, hi: u32| values(mask, lo, hi).len() as u32 == hi - lo + 1;
        let dows = values(self.weekdays, 0, 6);
        // Monday first, Sunday last.
        let mut week: Vec<u32> = dows.iter().map(|d| (d + 6) % 7).collect();
        week.sort();
        let dow_text = listed(&week, |d| DAYS[((d + 1) % 7) as usize].to_string());
        let dom_text = format!(
            "day {} of the month",
            listed(&values(self.days, 1, 31), |d| d.to_string())
        );
        let dom_free = all(self.days, 1, 31);
        let dow_free = all(self.weekdays, 0, 6);
        let mut day = match (dom_free, dow_free) {
            (true, true) => "every day".to_string(),
            (true, false) => dow_text,
            (false, true) => dom_text,
            (false, false) if self.days_star || self.weekdays_star => {
                format!("{dom_text}, when a {dow_text}")
            }
            (false, false) => format!("{dom_text}, or each {dow_text}"),
        };
        if !all(self.months, 1, 12) {
            let m = listed(&values(self.months, 1, 12), |m| {
                MONTHS[(m - 1) as usize].to_string()
            });
            day.push_str(&format!(", in {m}"));
        }
        let times = self.times();
        let time = if times.len() <= 12 {
            let t: Vec<String> = times
                .iter()
                .map(|(h, m)| format!("{h:02}:{m:02}"))
                .collect();
            format!("at {}", t.join(", "))
        } else if all(self.minutes, 0, 59) && all(self.hours, 0, 23) {
            "every minute".to_string()
        } else {
            let mins = listed(&values(self.minutes, 0, 59), |m| format!("{m:02}"));
            let hours = if all(self.hours, 0, 23) {
                "of every hour".to_string()
            } else {
                format!(
                    "of the hours {}",
                    listed(&values(self.hours, 0, 23), |h| format!("{h:02}"))
                )
            };
            format!("at minute {mins} {hours}")
        };
        format!("{day}, {time}")
    }
}

// ---------------------------------------------------------------------------------------------
// Store

/// A schedule: its target, its time rule (`cron` or `at`), its state and its last result.
#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
pub struct Schedule {
    pub id: i64,
    pub target_kind: String,
    pub target: String,
    pub cron: Option<String>,
    /// UTC date of a one-shot schedule.
    pub at: Option<String>,
    pub enabled: bool,
    pub reason: String,
    pub author: String,
    pub created_at: String,
    pub last_fired_at: Option<String>,
    /// `fired`, `kept`, `failed` or `skipped`.
    pub last_result: Option<String>,
    pub last_detail: String,
    /// UTC date of the last change of the rule, or of the last enabling: no cron minute before it
    /// is due. Internal to the due rule: no read shows it.
    #[serde(skip)]
    pub start_at: Option<String>,
    /// Name of a model of the harness for the runs of this schedule; `None`: the one of the agent.
    pub model: Option<String>,
}

const SELECT: &str = "SELECT id, target_kind, target, cron, at, enabled, reason, author, \
     created_at, last_fired_at, last_result, last_detail, start_at, \
     model FROM schedules";

impl Schedule {
    fn from_row(r: &rusqlite::Row) -> rusqlite::Result<Schedule> {
        Ok(Schedule {
            id: r.get(0)?,
            target_kind: r.get(1)?,
            target: r.get(2)?,
            cron: r.get(3)?,
            at: r.get(4)?,
            enabled: r.get::<_, i64>(5)? != 0,
            reason: r.get(6)?,
            author: r.get(7)?,
            created_at: r.get(8)?,
            last_fired_at: r.get(9)?,
            last_result: r.get(10)?,
            last_detail: r.get(11)?,
            start_at: r.get(12)?,
            model: r.get(13)?,
        })
    }

    /// The agent that a wake of this schedule addresses: the resident, or `skipper-<epic>`.
    pub fn agent(&self) -> Option<String> {
        match self.target_kind.as_str() {
            "resident" => Some(self.target.clone()),
            "skipper" => Some(format!("skipper-{}", self.target)),
            _ => None,
        }
    }

    /// `resident captain`, `skipper 12`, `collector patterns`, `job cleanup`.
    pub fn label(&self) -> String {
        format!("{} {}", self.target_kind, self.target)
    }

    fn epic(&self) -> Option<i64> {
        (self.target_kind == "skipper")
            .then(|| self.target.parse().ok())
            .flatten()
    }

    fn one_shot(&self) -> bool {
        self.at.is_some()
    }
}

/// A schedule as the reads give it: the next run computed at the read, the rule in cron (or the
/// date) and in words, the agent of a resident or a skipper.
#[derive(Serialize, Clone, Debug)]
pub struct View {
    #[serde(flatten)]
    pub schedule: Schedule,
    /// UTC date of the next run; `None` for a disabled schedule.
    pub next_run: Option<String>,
    pub rule: String,
    pub words: String,
    pub agent: Option<String>,
}

pub fn get(conn: &Connection, id: i64) -> Result<Option<Schedule>> {
    Ok(conn
        .query_row(&format!("{SELECT} WHERE id = ?1"), [id], Schedule::from_row)
        .optional()?)
}

fn get_known(conn: &Connection, id: i64) -> Result<Schedule> {
    get(conn, id)?.ok_or_else(|| AppError::not_found(format!("schedule not found: {id}")))
}

/// Every schedule, by id.
pub fn all(conn: &Connection) -> Result<Vec<Schedule>> {
    let mut stmt = conn.prepare(&format!("{SELECT} ORDER BY id"))?;
    let rows = stmt.query_map([], Schedule::from_row)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// The next run of a schedule at `now`, as a UTC date.
pub fn next_run<Tz: TimeZone>(s: &Schedule, now: DateTime<Utc>, tz: &Tz) -> Option<String> {
    if !s.enabled {
        return None;
    }
    if let Some(at) = &s.at {
        return Some(at.clone());
    }
    let cron = Cron::parse(s.cron.as_deref()?).ok()?;
    let next = cron.next_after(local_of(now, tz))?;
    utc_of(next, tz).map(fmt_utc)
}

/// The view of a schedule at `now`.
pub fn view<Tz: TimeZone>(s: Schedule, now: DateTime<Utc>, tz: &Tz) -> View {
    let (rule, words) = match (&s.cron, &s.at) {
        (Some(c), _) => (
            c.clone(),
            Cron::parse(c).map(|c| c.words()).unwrap_or_default(),
        ),
        (None, Some(at)) => {
            let w = parse_utc(at)
                .map(|t| {
                    local_of(t, tz)
                        .format("once, on %Y-%m-%d at %H:%M")
                        .to_string()
                })
                .unwrap_or_default();
            (at.clone(), w)
        }
        (None, None) => (String::new(), String::new()),
    };
    View {
        next_run: next_run(&s, now, tz),
        agent: s.agent(),
        rule,
        words,
        schedule: s,
    }
}

/// The schedules for the reads: the enabled ones first, the next run first; `all` adds the
/// disabled ones; `target` keeps one target (`kind:name`).
pub fn list<Tz: TimeZone>(
    conn: &Connection,
    target: Option<&str>,
    include_disabled: bool,
    now: DateTime<Utc>,
    tz: &Tz,
) -> Result<Vec<View>> {
    let filter = target.map(parse_target).transpose()?;
    let mut out: Vec<View> = all(conn)?
        .into_iter()
        .filter(|s| include_disabled || s.enabled)
        .filter(|s| {
            filter
                .as_ref()
                .is_none_or(|(k, n)| s.target_kind == *k && s.target == *n)
        })
        .map(|s| view(s, now, tz))
        .collect();
    out.sort_by(|a, b| {
        b.schedule
            .enabled
            .cmp(&a.schedule.enabled)
            .then_with(|| match (&a.next_run, &b.next_run) {
                (Some(x), Some(y)) => x.cmp(y),
                (Some(_), None) => std::cmp::Ordering::Less,
                (None, Some(_)) => std::cmp::Ordering::Greater,
                (None, None) => std::cmp::Ordering::Equal,
            })
            .then(a.schedule.id.cmp(&b.schedule.id))
    });
    Ok(out)
}

/// `--target <kind>:<name>`: code 2 for another form or an unknown kind.
pub fn parse_target(t: &str) -> Result<(String, String)> {
    let (k, n) = t
        .split_once(':')
        .filter(|(_, n)| !n.is_empty())
        .ok_or_else(|| {
            usage(format!(
                "--target: '{t}' is not <kind>:<name> (resident:captain, skipper:12, \
             collector:patterns, job:cleanup)"
            ))
        })?;
    crate::one_of("--target kind", k, &TARGET_KINDS)?;
    Ok((k.to_string(), n.to_string()))
}

/// The text of `csb schedule list`: one line per schedule: id, target, rule, next run, last run
/// and result, reason.
pub fn text(list: &[View]) -> String {
    if list.is_empty() {
        return "no schedule\n".into();
    }
    let mut out = String::new();
    for v in list {
        let s = &v.schedule;
        let state = if s.enabled { "" } else { " (disabled)" };
        let model = s.model.as_ref().map(|m| format!(" (model {m})"));
        let last = match (&s.last_fired_at, &s.last_result) {
            (Some(at), Some(r)) => format!("{at} {r}"),
            _ => "-".into(),
        };
        out.push_str(&format!(
            "{}\t{}{}{state}\t{}\t{}\t{last}\t{}\n",
            s.id,
            s.label(),
            model.unwrap_or_default(),
            v.rule,
            v.next_run.as_deref().unwrap_or("-"),
            s.reason.replace(['\t', '\n'], " ")
        ));
    }
    out
}

/// `csb schedule show`: one schedule with the detail of its last result.
pub fn show_text(v: &View) -> String {
    let s = &v.schedule;
    let mut out = format!(
        "schedule {}: {}{}\nrule: {} ({})\nnext run: {}\nlast run: {} {}\n",
        s.id,
        s.label(),
        if s.enabled { "" } else { " (disabled)" },
        v.rule,
        v.words,
        v.next_run.as_deref().unwrap_or("-"),
        s.last_fired_at.as_deref().unwrap_or("-"),
        s.last_result.as_deref().unwrap_or("-"),
    );
    if let Some(m) = &s.model {
        out.push_str(&format!("model: {m}\n"));
    }
    if !s.last_detail.is_empty() {
        out.push_str(&format!("detail: {}\n", s.last_detail));
    }
    out.push_str(&format!(
        "author: {} on {}\nreason: {}\n",
        s.author, s.created_at, s.reason
    ));
    out
}

/// A schedule to write.
#[derive(Clone, Debug, Default)]
pub struct New {
    pub kind: String,
    pub target: String,
    pub cron: Option<String>,
    pub at: Option<String>,
    pub reason: String,
    pub enabled: bool,
    pub model: Option<String>,
}

/// `--at`: a local date and time `YYYY-MM-DDTHH:MM`, or an RFC 3339 date. Code 2 for another form.
fn read_at<Tz: TimeZone>(text: &str, tz: &Tz) -> Result<DateTime<Utc>> {
    let t = text.trim();
    if let Ok(d) = DateTime::parse_from_rfc3339(t) {
        return Ok(d.with_timezone(&Utc));
    }
    let n = NaiveDateTime::parse_from_str(t, "%Y-%m-%dT%H:%M").map_err(|_| {
        usage(format!(
            "--at: '{t}' is not a date: a local date and time 2026-12-22T09:00, or an \
             RFC 3339 date 2026-12-22T09:00:00+01:00"
        ))
    })?;
    utc_of(n, tz).ok_or_else(|| usage(format!("--at: '{t}' is not a local time")))
}

/// The date of `read_at`. Code 2 also for a date that is not after `now`.
pub fn parse_at<Tz: TimeZone>(text: &str, now: DateTime<Utc>, tz: &Tz) -> Result<DateTime<Utc>> {
    let at = read_at(text, tz)?;
    if at <= now {
        return Err(usage(format!(
            "--at: {} is in the past: a one-shot schedule asks a date to come",
            text.trim()
        )));
    }
    Ok(at)
}

/// Code 2 unless the author may add (or remove) a schedule of this target: the operator any
/// schedule; `skipper-<E>` the one-shot schedules of its own epic.
fn check_writer(author: &str, kind: &str, target: &str, one_shot: bool) -> Result<()> {
    if db::is_operator(author) {
        return Ok(());
    }
    if let Some(e) = db::skipper_epic(author) {
        if kind == "skipper" && target == e.to_string() && one_shot {
            return Ok(());
        }
        return Err(usage(format!(
            "{author} writes only the one-shot schedules of its own epic (--skipper {e} --at \
             <date>): a recurring wake and another target are decisions of the operator"
        )));
    }
    Err(usage(format!(
        "{author} does not write a schedule: only the operator, and the skipper of an epic for a \
         one-shot schedule of its epic (csb schedule add --skipper <id> --at <date>)"
    )))
}

/// Code 2 for an author other than the operator.
fn operator_only(author: &str, what: &str) -> Result<()> {
    if db::is_operator(author) {
        Ok(())
    } else {
        Err(usage(format!(
            "{author} does not {what} a schedule: only the operator (board, operator, cli)"
        )))
    }
}

/// The target exists: a resident of the registry, an open epic, a declared source, a job of the
/// config. Code 2 otherwise, with the target named.
fn check_target(paths: &Paths, cfg: &Config, conn: &Connection, kind: &str, t: &str) -> Result<()> {
    match kind {
        "resident" => {
            let reg = residents::get();
            if reg.resident(t).is_none() {
                let ids: Vec<&str> = reg.residents.iter().map(|r| r.id.as_str()).collect();
                return Err(crate::refused("--resident", t, &ids));
            }
        }
        "skipper" => {
            let id: i64 = t
                .parse()
                .map_err(|_| usage(format!("--skipper: '{t}' is not an epic id")))?;
            match db::get(conn, id)? {
                Some(e) if e.is_epic() && !e.is_closed() => {}
                Some(e) if e.is_epic() => {
                    return Err(usage(format!(
                        "--skipper {id}: the epic is closed ({}): it asks no wake",
                        e.state
                    )))
                }
                Some(_) => return Err(usage(format!("--skipper {id}: task {id} is not an epic"))),
                None => return Err(usage(format!("--skipper {id}: no epic {id}"))),
            }
        }
        "collector" => {
            let names = collect::declared(paths)?;
            if !names.iter().any(|n| n == t) {
                return Err(crate::refused("--collector", t, &names));
            }
        }
        "job" => {
            if !cfg.jobs.contains_key(t) {
                if cfg.jobs.is_empty() {
                    return Err(usage(format!(
                        "--job: unknown job '{t}': the config declares no job (key jobs of \
                         config.json)"
                    )));
                }
                let names: Vec<&str> = cfg.jobs.keys().map(String::as_str).collect();
                return Err(crate::refused("--job", t, &names));
            }
        }
        _ => crate::one_of("target kind", kind, &TARGET_KINDS)?,
    }
    Ok(())
}

/// Code 2 for a model on a collector or a job, or for a name that the harness does not declare.
fn check_model(paths: &Paths, kind: &str, model: &str) -> Result<()> {
    if !AGENT_KINDS.contains(&kind) {
        return Err(usage(format!(
            "--model: a schedule of a {kind} takes no model, only one of a resident or a skipper"
        )));
    }
    harness::load(paths)?.model_named(model, "--model")?;
    Ok(())
}

/// Code 2 for a resident or a skipper with a run outside the active hours: its session would wait
/// for the next active hour. A collector and a job start no session: any hour.
fn check_active<Tz: TimeZone>(
    wake: &crate::config::Wake,
    kind: &str,
    cron: Option<&Cron>,
    at: Option<DateTime<Utc>>,
    tz: &Tz,
) -> Result<()> {
    let inside =
        cron.is_none_or(|c| c.inside(wake)) && at.is_none_or(|a| wake.active(local_of(a, tz)));
    if inside || !AGENT_KINDS.contains(&kind) {
        return Ok(());
    }
    Err(usage(format!(
        "{}: outside the active hours ({}, local time): no session of a {kind} starts then. Pick a \
         time inside them",
        if cron.is_some() { "--cron" } else { "--at" },
        wake.words()
    )))
}

/// The checks of the values that a creation and an edit write: the length of the reason, a time rule
/// that parses, a date to come, the active hours of an agent. Returns the rule as the table stores
/// it: the cron or the UTC date, neither for an edit that keeps its rule. The caller refuses two
/// rules. Code 2 for a refusal.
fn check_values<Tz: TimeZone>(
    wake: &crate::config::Wake,
    kind: &str,
    (cron, at): (Option<&str>, Option<&str>),
    reason: &str,
    now: DateTime<Utc>,
    tz: &Tz,
) -> Result<(Option<String>, Option<String>)> {
    if reason.chars().count() > REASON_MAX {
        return Err(usage(format!(
            "reason of a schedule: {REASON_MAX} characters at most"
        )));
    }
    let cron = cron.map(str::trim);
    let rule = cron.map(Cron::parse).transpose()?;
    let at = at.map(|a| parse_at(a, now, tz)).transpose()?;
    check_active(wake, kind, rule.as_ref(), at, tz)?;
    Ok((cron.map(str::to_string), at.map(fmt_utc)))
}

/// Writes a schedule (`csb schedule add`, `POST /api/schedules`). Code 2 for a second target or
/// time rule, a cron that does not parse, a date in the past, an unknown target, a run of an agent
/// outside the active hours, an unknown model or a model that a skipper sets, an author that may not
/// write it, or a fourth pending schedule of the skipper of an epic. Returns its id.
#[allow(clippy::too_many_arguments)]
pub fn add<Tz: TimeZone>(
    paths: &Paths,
    cfg: &Config,
    conn: &mut Connection,
    new: &New,
    author: &str,
    now: DateTime<Utc>,
    tz: &Tz,
) -> Result<i64> {
    crate::one_of("target kind", &new.kind, &TARGET_KINDS)?;
    if new.cron.is_some() == new.at.is_some() {
        return Err(usage(ONE_RULE));
    }
    check_writer(author, &new.kind, &new.target, new.at.is_some())?;
    let rule = (new.cron.as_deref(), new.at.as_deref());
    let (cron, at) = check_values(&cfg.wake, &new.kind, rule, &new.reason, now, tz)?;
    check_target(paths, cfg, conn, &new.kind, &new.target)?;
    if let Some(model) = &new.model {
        if !db::is_operator(author) {
            return Err(usage(format!(
                "{author} chooses no model: the cost of a run is a decision of the operator"
            )));
        }
        check_model(paths, &new.kind, model)?;
    }
    db::write(conn, |tx| {
        if db::skipper_epic(author).is_some() {
            let pending: i64 = tx.query_row(
                "SELECT COUNT(*) FROM schedules WHERE target_kind = 'skipper' AND target = ?1 \
                 AND at IS NOT NULL",
                [&new.target],
                |r| r.get(0),
            )?;
            if pending >= SKIPPER_PENDING_MAX {
                return Err(usage(format!(
                    "limit: {SKIPPER_PENDING_MAX} pending one-shot schedules for the epic {}; \
                     remove one first (csb schedule rm <id>)",
                    new.target
                )));
            }
        }
        tx.execute(
            "INSERT INTO schedules (target_kind, target, cron, at, enabled, reason, author, \
             created_at, model) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                new.kind,
                new.target,
                cron,
                at,
                new.enabled as i64,
                new.reason,
                author,
                fmt_utc(now),
                new.model
            ],
        )?;
        Ok(tx.last_insert_rowid())
    })
}

/// The new values of a schedule; `None` keeps the value.
#[derive(Clone, Debug, Default)]
pub struct Edit {
    pub cron: Option<String>,
    pub at: Option<String>,
    pub reason: Option<String>,
    /// Empty: back to the model of the agent.
    pub model: Option<String>,
}

/// Changes the time rule, the reason and the model of a schedule, with the checks of `add`: the
/// operator only. An unchanged rule is not checked again: its date may be past; an unchanged model
/// neither. A changed rule starts at `now` (`start_at`); a new model moves no start.
/// Code 1 for an unknown id: the tick may have fired and deleted it.
#[allow(clippy::too_many_arguments)]
pub fn edit<Tz: TimeZone>(
    paths: &Paths,
    wake: &crate::config::Wake,
    conn: &mut Connection,
    id: i64,
    new: &Edit,
    author: &str,
    now: DateTime<Utc>,
    tz: &Tz,
) -> Result<()> {
    operator_only(author, "edit")?;
    if new.cron.is_some() && new.at.is_some() {
        return Err(usage(ONE_RULE));
    }
    db::write(conn, |tx| {
        let s = get_known(tx, id)?;
        let cron = new
            .cron
            .as_deref()
            .filter(|c| s.cron.as_deref() != Some(c.trim()));
        let at = new
            .at
            .as_deref()
            .filter(|a| s.at.is_none() || read_at(a, tz).ok().map(fmt_utc) != s.at);
        let reason = new.reason.as_deref().unwrap_or(&s.reason);
        let rule = check_values(wake, &s.target_kind, (cron, at), reason, now, tz)?;
        let (cron, at, start_at) = match rule {
            (None, None) => (s.cron.clone(), s.at.clone(), s.start_at.clone()),
            (cron, at) => (cron, at, Some(fmt_utc(now))),
        };
        let model = match new.model.as_deref() {
            None => s.model,
            Some("") => None,
            Some(m) if s.model.as_deref() == Some(m) => s.model,
            Some(m) => {
                check_model(paths, &s.target_kind, m)?;
                Some(m.to_string())
            }
        };
        tx.execute(
            "UPDATE schedules SET cron = ?2, at = ?3, reason = ?4, start_at = ?5, model = ?6 \
             WHERE id = ?1",
            params![id, cron, at, reason, start_at, model],
        )?;
        Ok(())
    })
}

/// Removes a schedule: the operator, or the skipper of an epic for a one-shot schedule of its
/// epic. Code 1 for an unknown id.
pub fn remove(conn: &mut Connection, id: i64, author: &str) -> Result<()> {
    let s = get_known(conn, id)?;
    check_writer(author, &s.target_kind, &s.target, s.one_shot())?;
    db::write(conn, |tx| {
        tx.execute("DELETE FROM schedules WHERE id = ?1", [id])?;
        Ok(())
    })
}

/// Enables or disables a schedule: the operator only. A schedule that becomes enabled starts at
/// `now` (`start_at`). Returns true when the state changed.
pub fn set_enabled(
    conn: &mut Connection,
    id: i64,
    on: bool,
    author: &str,
    now: DateTime<Utc>,
) -> Result<bool> {
    operator_only(author, if on { "enable" } else { "disable" })?;
    get_known(conn, id)?;
    db::write(conn, |tx| {
        Ok(tx.execute(
            "UPDATE schedules SET enabled = ?2, start_at = CASE WHEN ?2 THEN ?3 ELSE start_at END \
             WHERE id = ?1 AND enabled <> ?2",
            params![id, on as i64, fmt_utc(now)],
        )? > 0)
    })
}

/// Deletes the schedules of the skipper of an epic, in the write that closes it.
pub fn delete_of_epic(tx: &Connection, epic: i64) -> Result<usize> {
    Ok(tx.execute(
        "DELETE FROM schedules WHERE target_kind = 'skipper' AND target = ?1",
        [epic.to_string()],
    )?)
}

/// The enabled schedules whose target no longer exists, each with the reason.
pub fn orphans(paths: &Paths, cfg: &Config, conn: &Connection) -> Result<Vec<(Schedule, String)>> {
    let mut out = Vec::new();
    for s in all(conn)?.into_iter().filter(|s| s.enabled) {
        if let Some(why) = gone(paths, cfg, conn, &s)? {
            out.push((s, why));
        }
    }
    Ok(out)
}

/// Why the target of a schedule no longer exists, or `None`.
fn gone(paths: &Paths, cfg: &Config, conn: &Connection, s: &Schedule) -> Result<Option<String>> {
    let t = &s.target;
    Ok(match s.target_kind.as_str() {
        "resident" => residents::get()
            .resident(t)
            .is_none()
            .then(|| format!("resident {t} is no longer in the registry")),
        "skipper" => {
            let open = match s.epic() {
                Some(e) => db::get(conn, e)?.is_some_and(|e| e.is_epic() && !e.is_closed()),
                None => false,
            };
            (!open).then(|| format!("epic {t} is closed or gone"))
        }
        "collector" => (!collect::declared(paths)?.iter().any(|n| n == t))
            .then(|| format!("source {t} is no longer declared")),
        "job" => (!cfg.jobs.contains_key(t))
            .then(|| format!("job {t} is no longer declared in the key jobs")),
        other => Some(format!("unknown target kind {other}")),
    })
}

/// A one-shot schedule of a resident or of a skipper that is not due yet: the "Waiting" block of
/// the "Activity & events" tab shows it as a planned wake.
#[derive(Serialize, Clone, Debug)]
pub struct Planned {
    pub schedule_id: i64,
    pub agent: String,
    pub kind: &'static str,
    pub task_id: Option<i64>,
    pub at: String,
    pub reason: String,
}

pub fn planned(conn: &Connection, now: DateTime<Utc>) -> Result<Vec<Planned>> {
    let now = fmt_utc(now);
    let mut out: Vec<Planned> = all(conn)?
        .into_iter()
        .filter(|s| s.enabled && s.at.as_deref().is_some_and(|a| a > now.as_str()))
        .filter_map(|s| {
            Some(Planned {
                schedule_id: s.id,
                agent: s.agent()?,
                kind: wakes::SCHEDULED,
                task_id: s.epic(),
                at: s.at.clone()?,
                reason: s.reason.clone(),
            })
        })
        .collect();
    out.sort_by(|a, b| a.at.cmp(&b.at).then(a.schedule_id.cmp(&b.schedule_id)));
    Ok(out)
}

// ---------------------------------------------------------------------------------------------
// Due rule and firing

/// What the tick does with a schedule.
#[derive(Debug, PartialEq, Eq)]
pub enum Due {
    No,
    Fire,
    /// The last matched minute is older than `MISSED_MAX_MIN`: a missed run.
    Skip(NaiveDateTime),
}

/// The due rule at `now`: a cron schedule is due when one of its minutes falls after its last
/// firing (or its creation), after its `start_at`, and up to now, and fires when that minute is
/// younger than 60 minutes; a one-shot schedule is due once its date is past, however late.
pub fn due<Tz: TimeZone>(s: &Schedule, now: DateTime<Utc>, tz: &Tz) -> Due {
    if !s.enabled {
        return Due::No;
    }
    if let Some(at) = &s.at {
        return match parse_utc(at) {
            Some(a) if a <= now => Due::Fire,
            _ => Due::No,
        };
    }
    let Some(cron) = s.cron.as_deref().and_then(|c| Cron::parse(c).ok()) else {
        return Due::No;
    };
    let Some(start) = parse_utc(s.last_fired_at.as_deref().unwrap_or(&s.created_at)) else {
        return Due::No;
    };
    let start = start.max(s.start_at.as_deref().and_then(parse_utc).unwrap_or(start));
    let (a, b) = (local_of(start, tz), local_of(now, tz));
    match cron.prev_match(a, b) {
        None => Due::No,
        Some(m) if b - m < Duration::minutes(MISSED_MAX_MIN) => Due::Fire,
        Some(m) => Due::Skip(m),
    }
}

/// The result of a firing: one of `fired`, `kept`, `failed`, and a short detail.
#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
pub struct Fired {
    pub result: &'static str,
    pub detail: String,
}

fn fired(result: &'static str, detail: impl Into<String>) -> Fired {
    let detail: String = detail.into();
    Fired {
        result,
        detail: detail.chars().take(DETAIL_MAX).collect(),
    }
}

/// Writes the result of a firing at `now`. A one-shot schedule that the tick fired or kept is
/// deleted; one that failed stays, disabled, with its result.
fn record_result(tx: &Connection, s: &Schedule, f: &Fired, now: &str, by_tick: bool) -> Result<()> {
    if by_tick && s.one_shot() && f.result != "failed" {
        tx.execute("DELETE FROM schedules WHERE id = ?1", [s.id])?;
        return Ok(());
    }
    let disable = by_tick && s.one_shot();
    tx.execute(
        "UPDATE schedules SET last_fired_at = ?2, last_result = ?3, last_detail = ?4, \
         enabled = CASE WHEN ?5 THEN 0 ELSE enabled END WHERE id = ?1",
        params![s.id, now, f.result, f.detail, disable],
    )?;
    Ok(())
}

/// Fires a schedule now and writes its result: a wake for a resident or a skipper, a process for
/// a collector or a job. `by_tick`: the tick fired it (a one-shot schedule then leaves);
/// `csb schedule run` keeps its rule and its row.
pub fn fire(
    paths: &Paths,
    cfg: &Config,
    conn: &mut Connection,
    s: &Schedule,
    author: &str,
    now: DateTime<Utc>,
    by_tick: bool,
) -> Result<Fired> {
    let at = fmt_utc(now);
    if let Some(why) = gone(paths, cfg, conn, s)? {
        let f = fired("failed", why);
        db::write(conn, |tx| record_result(tx, s, &f, &at, by_tick))?;
        return Ok(f);
    }
    if let Some(agent) = s.agent() {
        return db::write(conn, |tx| {
            let f = match wakes::pending_of_schedule(tx, s.id)? {
                Some(w) => fired("kept", format!("wake {w} still pending")),
                None => {
                    let model = s.model.as_deref();
                    let w = wakes::record_scheduled(tx, &agent, s.epic(), s.id, model, &at)?;
                    fired("fired", format!("wake {w} recorded for {agent}"))
                }
            };
            record_result(tx, s, &f, &at, by_tick)?;
            Ok(f)
        });
    }
    let (argv, timeout_s) = if s.target_kind == "collector" {
        let exe = std::env::current_exe()?;
        let argv = vec![
            exe.display().to_string(),
            "--root".into(),
            paths.root.display().to_string(),
            "--author".into(),
            author.to_string(),
            "collect".into(),
            s.target.clone(),
        ];
        (argv, COLLECT_TIMEOUT_S)
    } else {
        // `gone` checked that the job exists.
        let job = cfg
            .jobs
            .get(&s.target)
            .ok_or_else(|| usage(format!("job {} is not declared", s.target)))?;
        (job.argv.clone(), job.timeout_s)
    };
    reap_one(paths, conn, s.id)?;
    let f = start(paths, cfg, s.id, argv, timeout_s, now);
    db::write(conn, |tx| record_result(tx, s, &f, &at, by_tick))?;
    Ok(f)
}

/// `csb schedule run`, "Run now": fires the schedule as the tick would, without changing its rule
/// and keeping a one-shot schedule. The operator only.
pub fn run_now(
    paths: &Paths,
    cfg: &Config,
    conn: &mut Connection,
    id: i64,
    author: &str,
    now: DateTime<Utc>,
) -> Result<Fired> {
    operator_only(author, "run")?;
    let s = get_known(conn, id)?;
    fire(paths, cfg, conn, &s, author, now, false)
}

/// Step "schedules" of the tick: reads the end of the processes of former firings, then fires each
/// due schedule once, or marks a missed run `skipped`. `dry`: prints what it would do, writes
/// nothing. A schedule that fails does not stop the others.
pub fn step<Tz: TimeZone>(
    paths: &Paths,
    cfg: &Config,
    conn: &mut Connection,
    author: &str,
    now: DateTime<Utc>,
    tz: &Tz,
    dry: bool,
) -> Result<(Vec<String>, bool)> {
    let mut lines = Vec::new();
    let mut failed = false;
    if !dry {
        lines.extend(reap(paths, conn)?);
    }
    for s in all(conn)? {
        match due(&s, now, tz) {
            Due::No => {}
            Due::Skip(m) => {
                let detail = format!(
                    "missed run of {}: the tick did not run within {MISSED_MAX_MIN} minutes",
                    m.format("%Y-%m-%d %H:%M")
                );
                if dry {
                    lines.push(format!("would skip schedule {} ({})", s.id, s.label()));
                    continue;
                }
                let f = fired("skipped", detail);
                db::write(conn, |tx| record_result(tx, &s, &f, &fmt_utc(now), true))?;
                lines.push(format!("schedule {} ({}): skipped", s.id, s.label()));
            }
            Due::Fire if dry => {
                lines.push(format!("would fire schedule {} ({})", s.id, s.label()));
            }
            Due::Fire => match fire(paths, cfg, conn, &s, author, now, true) {
                Ok(f) => {
                    failed |= f.result == "failed";
                    lines.push(format!(
                        "schedule {} ({}): {}: {}",
                        s.id,
                        s.label(),
                        f.result,
                        f.detail
                    ));
                }
                Err(e) => {
                    failed = true;
                    lines.push(format!("schedule {} ({}) failed: {e}", s.id, s.label()));
                }
            },
        }
    }
    Ok((lines, failed))
}

// ---------------------------------------------------------------------------------------------
// Process of a collector or of a job

/// What the tick hands to `csb schedule-exec`: the argv, its timeout, the log.
#[derive(Serialize, Deserialize, Debug)]
struct RunSpec {
    schedule: i64,
    argv: Vec<String>,
    timeout_s: u64,
    started_at: String,
    log: String,
}

/// The end of a process, written by `csb schedule-exec`.
#[derive(Serialize, Deserialize, Debug)]
struct End {
    code: Option<i32>,
    detail: String,
}

fn run_file(paths: &Paths, id: i64) -> PathBuf {
    paths.runs().join(format!("schedule-{id}.json"))
}

fn end_file(paths: &Paths, id: i64) -> PathBuf {
    paths.runs().join(format!("schedule-{id}.end"))
}

fn lock_file(paths: &Paths, id: i64) -> PathBuf {
    paths.runs().join(format!("schedule-{id}.lock"))
}

fn open_lock(path: &Path) -> Result<std::fs::File> {
    Ok(std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path)?)
}

/// `flock` on the file: `blocking` waits for it. True when the lock is taken.
fn flock(f: &std::fs::File, blocking: bool) -> Result<bool> {
    let op = if blocking {
        libc::LOCK_EX
    } else {
        libc::LOCK_EX | libc::LOCK_NB
    };
    // SAFETY: `f` is an open descriptor that we own; flock reads no memory.
    let rc = unsafe { libc::flock(f.as_raw_fd(), op) };
    if rc == 0 {
        return Ok(true);
    }
    let err = std::io::Error::last_os_error();
    if err.raw_os_error() == Some(libc::EWOULDBLOCK) {
        Ok(false)
    } else {
        Err(err.into())
    }
}

/// True while the process of the former firing runs: its `schedule-exec` holds the lock, or its
/// run file is younger than `START_GRACE_S` without an end (the process is starting).
fn running(paths: &Paths, id: i64) -> Result<bool> {
    let run = run_file(paths, id);
    if !run.exists() {
        return Ok(false);
    }
    let f = open_lock(&lock_file(paths, id))?;
    if !flock(&f, false)? {
        return Ok(true);
    }
    drop(f);
    if end_file(paths, id).exists() {
        return Ok(false);
    }
    let started = std::fs::read_to_string(&run)
        .ok()
        .and_then(|t| serde_json::from_str::<RunSpec>(&t).ok())
        .and_then(|r| parse_utc(&r.started_at));
    Ok(started.is_some_and(|s| Utc::now() - s < Duration::seconds(START_GRACE_S)))
}

/// Reads the end of the former process of the schedule `id` when it is over: writes its result
/// (`fired` for exit code 0, `failed` otherwise) and removes its files. Returns the line of the
/// tick, if any.
fn reap_one(paths: &Paths, conn: &mut Connection, id: i64) -> Result<Option<String>> {
    if !run_file(paths, id).exists() || running(paths, id)? {
        return Ok(None);
    }
    let end: Option<End> = std::fs::read_to_string(end_file(paths, id))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok());
    let f = match end {
        Some(e) if e.code == Some(0) => fired("fired", e.detail),
        Some(e) => fired("failed", e.detail),
        None => fired("failed", "the process ended without a result"),
    };
    db::write(conn, |tx| {
        tx.execute(
            "UPDATE schedules SET last_result = ?2, last_detail = ?3 WHERE id = ?1",
            params![id, f.result, f.detail],
        )?;
        Ok(())
    })?;
    for p in [
        run_file(paths, id),
        end_file(paths, id),
        lock_file(paths, id),
    ] {
        let _ = std::fs::remove_file(p);
    }
    Ok(Some(format!("schedule {id}: ended: {}", f.detail)))
}

/// Reads the end of every former process that is over.
fn reap(paths: &Paths, conn: &mut Connection) -> Result<Vec<String>> {
    let mut ids = Vec::new();
    for e in std::fs::read_dir(paths.runs())
        .into_iter()
        .flatten()
        .flatten()
    {
        let name = e.file_name().to_string_lossy().to_string();
        if let Some(id) = name
            .strip_prefix("schedule-")
            .and_then(|r| r.strip_suffix(".json"))
            .and_then(|n| n.parse::<i64>().ok())
        {
            ids.push(id);
        }
    }
    ids.sort();
    let mut lines = Vec::new();
    for id in ids {
        lines.extend(reap_one(paths, conn, id)?);
    }
    Ok(lines)
}

/// Starts the process of a firing in its own unit, unless the former one still runs (`kept`).
fn start(
    paths: &Paths,
    cfg: &Config,
    id: i64,
    argv: Vec<String>,
    timeout_s: u64,
    now: DateTime<Utc>,
) -> Fired {
    let go = || -> Result<Fired> {
        if running(paths, id)? {
            return Ok(fired("kept", "the former run is not over"));
        }
        std::fs::create_dir_all(paths.runs())?;
        let _ = std::fs::remove_file(end_file(paths, id));
        let spec = RunSpec {
            schedule: id,
            argv,
            timeout_s,
            started_at: fmt_utc(now),
            log: paths
                .runs()
                .join(format!("schedule-{id}.log"))
                .display()
                .to_string(),
        };
        let run = run_file(paths, id);
        std::fs::write(&run, serde_json::to_string(&spec)?)?;
        match detach(paths, cfg, id, &run) {
            Ok(Some(unit)) => Ok(fired("fired", format!("started in the unit {unit}"))),
            Ok(None) => Ok(fired("fired", "started")),
            Err(e) => {
                let _ = std::fs::remove_file(&run);
                Ok(fired("failed", format!("start failed: {e}")))
            }
        }
    };
    go().unwrap_or_else(|e| fired("failed", format!("start failed: {e}")))
}

/// Detaches `csb schedule-exec`: a transient systemd unit whose name carries the schedule id
/// (default), or a process in its own group (tests, `detach: spawn`). No shell.
fn detach(paths: &Paths, cfg: &Config, id: i64, run: &Path) -> Result<Option<String>> {
    let exe = std::env::current_exe()?;
    let args: Vec<String> = vec![
        "--root".into(),
        paths.root.display().to_string(),
        "schedule-exec".into(),
        run.display().to_string(),
    ];
    match cfg.detach {
        Detach::SystemdRun => {
            let unit = format!("csb-schedule-{id}-{}", crate::agents::random_hex(2)?);
            let mut argv: Vec<String> = ["--user", "--collect", "--quiet", "--unit", &unit]
                .map(String::from)
                .to_vec();
            if let Some(p) = std::env::var_os("PATH") {
                argv.push(format!("--setenv=PATH={}", p.to_string_lossy()));
            }
            argv.push("--".into());
            argv.push(exe.display().to_string());
            argv.extend(args);
            let status = Command::new("systemd-run")
                .args(&argv)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .status()
                .map_err(|e| usage(format!("systemd-run: {e}")))?;
            if !status.success() {
                return Err(usage(format!("systemd-run failed ({status})")));
            }
            Ok(Some(unit))
        }
        Detach::Spawn => {
            let mut child = Command::new(&exe)
                .args(&args)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .process_group(0)
                .spawn()
                .map_err(|e| usage(format!("launch of schedule-exec: {e}")))?;
            // Collects the exit code so that no zombie stays in a long process (the server).
            std::thread::spawn(move || child.wait());
            Ok(None)
        }
    }
}

fn kill_group(pid: u32) {
    // SAFETY: kill accesses no memory; `-pid` targets the group created by `process_group(0)`,
    // whose leader is the command.
    unsafe {
        libc::kill(-(pid as libc::pid_t), libc::SIGKILL);
    }
}

/// Runs an argv in its own group, without a shell, from `cwd`, its output in `log`; stops the
/// whole group at `timeout`. The end: the exit code, or why there is none.
fn execute(argv: &[String], cwd: &Path, log: &Path, timeout: std::time::Duration) -> End {
    let Some((program, args)) = argv.split_first() else {
        return End {
            code: None,
            detail: "empty argv".into(),
        };
    };
    let out = match std::fs::File::create(log) {
        Ok(f) => f,
        Err(e) => {
            return End {
                code: None,
                detail: format!("log {}: {e}", log.display()),
            }
        }
    };
    let err = match out.try_clone() {
        Ok(f) => f,
        Err(e) => {
            return End {
                code: None,
                detail: format!("log: {e}"),
            }
        }
    };
    let mut child = match Command::new(program)
        .args(args)
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(out)
        .stderr(err)
        .process_group(0)
        .spawn()
    {
        Ok(c) => c,
        Err(e) => {
            return End {
                code: None,
                detail: format!("launch of {program} failed: {e}"),
            }
        }
    };
    let pid = child.id();
    let deadline = std::time::Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(s)) => {
                return match s.code() {
                    Some(c) => End {
                        code: Some(c),
                        detail: format!("exit code {c}"),
                    },
                    None => End {
                        code: None,
                        detail: "stopped by a signal".into(),
                    },
                }
            }
            Ok(None) if std::time::Instant::now() >= deadline => {
                kill_group(pid);
                let _ = child.wait();
                return End {
                    code: None,
                    detail: format!("timeout after {} s: stopped", timeout.as_secs()),
                };
            }
            Ok(None) => std::thread::sleep(std::time::Duration::from_millis(100)),
            Err(e) => {
                kill_group(pid);
                let _ = child.wait();
                return End {
                    code: None,
                    detail: format!("wait for the command: {e}"),
                };
            }
        }
    }
}

/// `csb schedule-exec <run file>` (internal): holds the lock of the schedule, runs the argv of the
/// run file from the root, then writes its end for the next tick.
pub fn exec(paths: &Paths, run: &Path) -> Result<()> {
    let spec: RunSpec = serde_json::from_str(&std::fs::read_to_string(run)?)?;
    let lock = open_lock(&lock_file(paths, spec.schedule))?;
    flock(&lock, true)?;
    let end = execute(
        &spec.argv,
        &paths.root,
        Path::new(&spec.log),
        std::time::Duration::from_secs(spec.timeout_s),
    );
    let path = end_file(paths, spec.schedule);
    let tmp = path.with_extension("end.tmp");
    std::fs::write(&tmp, serde_json::to_string(&end)?)?;
    std::fs::rename(&tmp, &path)?;
    drop(lock);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(s: &str) -> NaiveDateTime {
        NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M").unwrap()
    }

    fn utc(s: &str) -> DateTime<Utc> {
        Utc.from_utc_datetime(&t(s))
    }

    fn cron(s: &str) -> Cron {
        Cron::parse(s).unwrap()
    }

    /// Every minute of one day that matches.
    fn day(c: &Cron, d: &str) -> Vec<String> {
        let start = t(&format!("{d} 00:00"));
        (0..1440)
            .map(|m| start + Duration::minutes(m))
            .filter(|x| c.matches(*x))
            .map(|x| x.format("%H:%M").to_string())
            .collect()
    }

    /// Spec `schedules`, "Step in a range": 2026-12-21 is a Monday.
    #[test]
    fn a_step_in_a_range_matches_every_second_hour() {
        let c = cron("0 9-17/2 * * 1-5");
        let want = ["09:00", "11:00", "13:00", "15:00", "17:00"];
        for d in ["2026-12-21", "2026-12-23", "2026-12-25"] {
            assert_eq!(day(&c, d), want, "{d}");
        }
        assert!(day(&c, "2026-12-26").is_empty(), "Saturday");
        assert!(day(&c, "2026-12-27").is_empty(), "Sunday");
        assert_eq!(
            c.words(),
            "Monday to Friday, at 09:00, 11:00, 13:00, 15:00, 17:00"
        );
    }

    #[test]
    fn each_form_of_a_field() {
        assert_eq!(day(&cron("* * * * *"), "2026-12-21").len(), 1440, "*");
        assert_eq!(day(&cron("7 3 * * *"), "2026-12-21"), ["03:07"], "number");
        assert_eq!(
            day(&cron("0 1-3 * * *"), "2026-12-21"),
            ["01:00", "02:00", "03:00"],
            "range"
        );
        assert_eq!(
            day(&cron("0,30 6,18 * * *"), "2026-12-21"),
            ["06:00", "06:30", "18:00", "18:30"],
            "list"
        );
        assert_eq!(
            day(&cron("*/20 0 * * *"), "2026-12-21"),
            ["00:00", "00:20", "00:40"],
            "step"
        );
        assert_eq!(
            day(&cron("10-30/10 4 * * *"), "2026-12-21"),
            ["04:10", "04:20", "04:30"],
            "step in a range"
        );
        // Month and day of month.
        assert_eq!(day(&cron("0 9 22 12 *"), "2026-12-22"), ["09:00"]);
        assert!(day(&cron("0 9 22 11 *"), "2026-12-22").is_empty());
        // 0 and 7 are Sunday; 2026-12-27 is a Sunday.
        assert_eq!(day(&cron("0 9 * * 0"), "2026-12-27"), ["09:00"]);
        assert_eq!(day(&cron("0 9 * * 7"), "2026-12-27"), ["09:00"]);
        assert!(day(&cron("0 9 * * 7"), "2026-12-26").is_empty());
    }

    /// When both day fields are restricted, one match is enough; with one `*`, both must match.
    #[test]
    fn the_day_of_month_or_the_day_of_week() {
        // The 1st (Friday 2027-01-01) or each Monday.
        let c = cron("0 9 1 * 1");
        assert!(c.matches_day(NaiveDate::from_ymd_opt(2027, 1, 1).unwrap()));
        assert!(c.matches_day(NaiveDate::from_ymd_opt(2026, 12, 21).unwrap()));
        assert!(!c.matches_day(NaiveDate::from_ymd_opt(2026, 12, 22).unwrap()));
        // Day of month restricted alone.
        let c = cron("0 9 1 * *");
        assert!(!c.matches_day(NaiveDate::from_ymd_opt(2026, 12, 21).unwrap()));
        assert!(c.matches_day(NaiveDate::from_ymd_opt(2027, 1, 1).unwrap()));
        // A step on the day of week starts with `*`: both fields must match.
        let c = cron("0 9 1 * */2");
        assert!(!c.matches_day(NaiveDate::from_ymd_opt(2027, 1, 1).unwrap()));
    }

    /// Spec `schedules`, "Name of a day", "Six fields", and the other forms refused.
    #[test]
    fn other_forms_are_refused_with_the_field() {
        let e = Cron::parse("0 9 * * mon").unwrap_err();
        assert_eq!(e.code, crate::EXIT_USAGE);
        assert!(
            e.message.contains("field day of week ('mon')"),
            "{}",
            e.message
        );
        let e = Cron::parse("0 0 9 * * 1").unwrap_err();
        assert!(e.message.contains("5 fields expected"), "{}", e.message);
        for (bad, name) in [
            ("60 * * * *", "minute"),
            ("* 24 * * *", "hour"),
            ("* * 0 * *", "day of month"),
            ("* * * 13 *", "month"),
            ("* * * jan *", "month"),
            ("* * * * 8", "day of week"),
            ("5/2 * * * *", "minute"),
            ("*/0 * * * *", "minute"),
            ("9-3 * * * *", "minute"),
            ("1,,2 * * * *", "minute"),
            ("* * L * *", "day of month"),
            ("* * ? * *", "day of month"),
        ] {
            let e = Cron::parse(bad).unwrap_err();
            assert!(
                e.message.contains(&format!("field {name} ")),
                "{bad}: {}",
                e.message
            );
        }
        assert!(Cron::parse("@daily").is_err());
    }

    #[test]
    fn previous_and_next_minute() {
        let c = cron("0 9-17/2 * * 1-5");
        // Friday 17:00 → Monday 09:00.
        assert_eq!(
            c.next_after(t("2026-12-25 18:00")),
            Some(t("2026-12-28 09:00"))
        );
        assert_eq!(
            c.prev_match(t("2026-12-25 00:00"), t("2026-12-28 08:00")),
            Some(t("2026-12-25 17:00"))
        );
        assert_eq!(
            c.prev_match(t("2026-12-25 17:00"), t("2026-12-28 08:00")),
            None,
            "the window starts after the last match"
        );
    }

    fn sched(cron: Option<&str>, at: Option<&str>, created: &str, last: Option<&str>) -> Schedule {
        Schedule {
            id: 3,
            target_kind: "resident".into(),
            target: "captain".into(),
            cron: cron.map(str::to_string),
            at: at.map(str::to_string),
            enabled: true,
            reason: String::new(),
            author: "cli".into(),
            created_at: created.into(),
            last_fired_at: last.map(str::to_string),
            last_result: None,
            last_detail: String::new(),
            start_at: None,
            model: None,
        }
    }

    /// Spec `schedules`, "Minute matched since the last tick", "Disabled schedule", "Tick stopped
    /// for a weekend", "Short stop", "Date reached", "One-shot schedule three days late".
    #[test]
    fn the_due_rule_and_the_missed_runs() {
        let s = sched(
            Some("0 10 * * *"),
            None,
            "2026-12-01T00:00:00Z",
            Some("2026-12-21T09:59:00Z"),
        );
        assert_eq!(due(&s, utc("2026-12-21 09:59"), &Utc), Due::No);
        assert_eq!(due(&s, utc("2026-12-21 10:01"), &Utc), Due::Fire);
        let mut off = s.clone();
        off.enabled = false;
        assert_eq!(due(&off, utc("2026-12-21 10:01"), &Utc), Due::No);
        // Fired at 10:01: the next tick finds nothing.
        let mut after = s.clone();
        after.last_fired_at = Some("2026-12-21T10:01:00Z".into());
        assert_eq!(due(&after, utc("2026-12-21 10:03"), &Utc), Due::No);

        let weekend = sched(
            Some("0 9-17/2 * * 1-5"),
            None,
            "2026-12-01T00:00:00Z",
            Some("2026-12-24T18:00:00Z"),
        );
        assert_eq!(
            due(&weekend, utc("2026-12-28 08:00"), &Utc),
            Due::Skip(t("2026-12-25 17:00"))
        );
        let short = sched(
            Some("0 9-17/2 * * 1-5"),
            None,
            "2026-12-01T00:00:00Z",
            Some("2026-12-21T08:50:00Z"),
        );
        assert_eq!(due(&short, utc("2026-12-21 09:20"), &Utc), Due::Fire);
        // Never fired: the window starts at the creation.
        let new = sched(Some("0 10 * * *"), None, "2026-12-21T09:30:00Z", None);
        assert_eq!(due(&new, utc("2026-12-21 10:01"), &Utc), Due::Fire);

        let once = sched(
            None,
            Some("2026-12-22T09:00:00Z"),
            "2026-12-01T00:00:00Z",
            None,
        );
        assert_eq!(due(&once, utc("2026-12-22 08:59"), &Utc), Due::No);
        assert_eq!(due(&once, utc("2026-12-22 09:01"), &Utc), Due::Fire);
        let late = sched(
            None,
            Some("2026-12-19T09:00:00Z"),
            "2026-12-01T00:00:00Z",
            None,
        );
        assert_eq!(due(&late, utc("2026-12-22 09:00"), &Utc), Due::Fire);
    }

    /// The local time of the machine: a cron at 09:00 in UTC+1 is due at 08:00 UTC.
    #[test]
    fn the_cron_reads_the_local_time() {
        let tz = chrono::FixedOffset::east_opt(3600).unwrap();
        let s = sched(Some("0 9 * * *"), None, "2026-12-21T07:00:00Z", None);
        assert_eq!(due(&s, utc("2026-12-21 07:59"), &tz), Due::No);
        assert_eq!(due(&s, utc("2026-12-21 08:01"), &tz), Due::Fire);
        assert_eq!(
            next_run(&s, utc("2026-12-21 07:00"), &tz).as_deref(),
            Some("2026-12-21T08:00:00Z")
        );
        let at = parse_at("2026-12-22T09:00", utc("2026-12-21 07:00"), &tz).unwrap();
        assert_eq!(fmt_utc(at), "2026-12-22T08:00:00Z");
        let at = parse_at("2026-12-22T09:00:00+00:00", utc("2026-12-21 07:00"), &tz).unwrap();
        assert_eq!(fmt_utc(at), "2026-12-22T09:00:00Z");
        assert!(parse_at("2020-01-01T09:00", utc("2026-12-21 07:00"), &tz).is_err());
        assert!(parse_at("tomorrow", utc("2026-12-21 07:00"), &tz).is_err());
    }

    #[test]
    fn words_of_a_rule() {
        assert_eq!(cron("0 8 * * 1-5").words(), "Monday to Friday, at 08:00");
        assert_eq!(cron("30 7 * * *").words(), "every day, at 07:30");
        assert_eq!(
            cron("0 9 1,15 * *").words(),
            "day 1, 15 of the month, at 09:00"
        );
        assert_eq!(
            cron("0 9 * 1 0,6").words(),
            "Saturday, Sunday, in January, at 09:00"
        );
        assert_eq!(cron("* * * * *").words(), "every day, every minute");
        assert_eq!(
            cron("*/15 9-17 * * *").words(),
            "every day, at minute 00, 15, 30, 45 of the hours 09 to 17"
        );
    }
    /// Specs "Date of an agent inside the active hours", "Cron of an agent inside the active
    /// hours" and "Collectors and jobs at any hour".
    #[test]
    fn a_schedule_of_an_agent_stays_in_the_active_hours() {
        let tz = chrono::FixedOffset::east_opt(3600).unwrap();
        let week: crate::config::Wake = serde_json::from_value(serde_json::json!({
            "days": ["mon", "tue", "wed", "thu", "fri"], "from": "09:00", "to": "19:00" }))
        .unwrap();
        let date = |w: &crate::config::Wake, kind: &str, t: &str| {
            let at = parse_at(t, utc("2026-12-21 07:00"), &tz).unwrap();
            check_active(w, kind, None, Some(at), &tz)
        };
        // 2026-12-22 is a Tuesday, 2026-12-26 a Saturday.
        assert!(date(&week, "skipper", "2026-12-22T09:00").is_ok());
        assert!(date(&week, "skipper", "2026-12-22T18:59").is_ok());
        for t in ["2026-12-22T08:59", "2026-12-22T19:00", "2026-12-26T10:00"] {
            let e = date(&week, "skipper", t).unwrap_err();
            assert_eq!(e.code, crate::EXIT_USAGE);
            assert!(
                e.message
                    .contains("mon, tue, wed, thu, fri, from 09:00 to 19:00"),
                "{}",
                e.message
            );
        }
        // 18:30 UTC is 19:30 here: the hours are local.
        assert!(date(&week, "resident", "2026-12-22T18:30:00Z").is_err());
        let always = crate::config::Wake::default();
        assert!(date(&always, "skipper", "2026-12-26T03:00").is_ok());

        let rule = |kind: &str, c: &str| check_active(&week, kind, Some(&cron(c)), None, &tz);
        for c in ["0 9-17/2 * * 1-5", "0 10 1 * *", "0 10 1 * 1-5"] {
            assert!(rule("resident", c).is_ok(), "{c}");
        }
        for c in [
            "0 9-21/4 * * 1-5",
            "0 10 * * *",
            "0 10 * * 0",
            "0 10 1 * 6",
            "0 20 1 * *",
        ] {
            assert!(rule("resident", c).is_err(), "{c}");
        }
        for kind in ["collector", "job"] {
            assert!(rule(kind, "0 8 * * *").is_ok(), "{kind}");
            assert!(date(&week, kind, "2026-12-26T03:00").is_ok(), "{kind}");
        }
    }

    /// A database with the schedule 3 of a target, `0 11 * * *`, last fired on 2026-12-20.
    fn one(kind: &str, target: &str) -> Connection {
        let c = db::memory();
        c.execute(
            "INSERT INTO schedules (id, target_kind, target, cron, reason, author, created_at, \
             last_fired_at, last_result) VALUES (3, ?1, ?2, '0 11 * * *', 'old', 'cli', \
             '2026-12-01T00:00:00Z', '2026-12-20T11:00:00Z', 'fired')",
            [kind, target],
        )
        .unwrap();
        c
    }

    fn values(cron: Option<&str>, at: Option<&str>, reason: Option<&str>) -> Edit {
        Edit {
            cron: cron.map(str::to_string),
            at: at.map(str::to_string),
            reason: reason.map(str::to_string),
            model: None,
        }
    }

    /// A root without a harness: an edit without a model never reads it.
    fn none() -> Paths {
        Paths::new(Some("/nonexistent".into()))
    }

    fn edited(c: &mut Connection, new: &Edit, now: &str) -> Result<Schedule> {
        edit(
            &none(),
            &crate::config::Wake::default(),
            c,
            3,
            new,
            "board",
            utc(now),
            &Utc,
        )?;
        get_known(c, 3)
    }

    /// Spec `schedules`, "Date moved", "Cron replaced by a date", "Refused rule", "Reason only".
    #[test]
    fn an_edit_changes_the_rule_and_the_reason_only() {
        let c = &mut one("skipper", "12");
        let was = get_known(c, 3).unwrap();
        let now = "2026-12-21 09:30";
        // A date in place of the cron, then another date.
        let s = edited(c, &values(None, Some("2026-12-22T09:00"), None), now).unwrap();
        let want = Schedule {
            cron: None,
            at: Some("2026-12-22T09:00:00Z".into()),
            start_at: Some("2026-12-21T09:30:00Z".into()),
            ..was.clone()
        };
        assert_eq!(s, want);
        let s = edited(c, &values(None, Some("2026-12-23T10:00"), Some("new")), now).unwrap();
        let want = Schedule {
            at: Some("2026-12-23T10:00:00Z".into()),
            reason: "new".into(),
            ..want
        };
        assert_eq!(s, want);
        // Refusals: each one keeps the rule and the reason.
        let long = "x".repeat(REASON_MAX + 1);
        for (new, why) in [
            (values(Some("0 9 * * mon"), None, Some("no")), "day of week"),
            (values(Some(""), None, Some("no")), "5 fields expected"),
            (
                values(None, Some("2026-12-20T09:00"), Some("no")),
                "in the past",
            ),
            (values(None, Some("tomorrow"), Some("no")), "is not a date"),
            (
                values(Some("0 9 * * *"), Some("2026-12-23T10:00"), Some("no")),
                "one time rule",
            ),
            (values(None, None, Some(&long)), "characters at most"),
        ] {
            let e = edited(c, &new, now).unwrap_err();
            assert_eq!(e.code, crate::EXIT_USAGE);
            assert!(e.message.contains(why), "{why}: {}", e.message);
            assert_eq!(get_known(c, 3).unwrap(), want, "{why}");
        }
        // Disabled, its date past: the reason changes, with or without the unchanged date.
        c.execute("UPDATE schedules SET enabled = 0", []).unwrap();
        let late = "2026-12-29 09:00";
        for (at, reason) in [(None, "a"), (Some("2026-12-23T10:00"), "b")] {
            let s = edited(c, &values(None, at, Some(reason)), late).unwrap();
            let want = Schedule {
                enabled: false,
                reason: reason.into(),
                ..want.clone()
            };
            assert_eq!(s, want);
        }
    }

    /// An edit obeys the active hours of a creation; an unchanged rule is not checked again.
    #[test]
    fn an_edit_stays_in_the_active_hours() {
        let wake: crate::config::Wake = serde_json::from_value(serde_json::json!({
                "days": ["mon", "tue", "wed", "thu", "fri"], "from": "09:00", "to": "19:00" }))
        .unwrap();
        let now = utc("2026-12-21 09:30");
        let c = &mut one("resident", "captain");
        let mut run = |new: &Edit| edit(&none(), &wake, c, 3, new, "board", now, &Utc);
        for new in [
            values(Some("0 20 * * 1-5"), None, None),
            values(None, Some("2026-12-26T10:00"), None),
        ] {
            let e = run(&new).unwrap_err();
            assert!(e.message.contains("from 09:00 to 19:00"), "{}", e.message);
        }
        assert!(run(&values(Some("0 10 * * 1-5"), None, None)).is_ok());
        // The cron of every day came before the active hours: the reason still changes.
        let c = &mut one("resident", "captain");
        let same = values(Some(" 0 11 * * * "), None, Some("new"));
        edit(&none(), &wake, c, 3, &same, "board", now, &Utc).unwrap();
        assert_eq!(get_known(c, 3).unwrap().reason, "new");
        let c = &mut one("job", "sweep");
        let night = values(Some("0 3 * * *"), None, None);
        assert!(edit(&none(), &wake, c, 3, &night, "board", now, &Utc).is_ok());
    }

    #[test]
    fn only_the_operator_edits_a_known_schedule() {
        let c = &mut one("skipper", "12");
        let was = get_known(c, 3).unwrap();
        let new = values(None, None, Some("new"));
        let (wake, now) = (crate::config::Wake::default(), utc("2026-12-21 09:30"));
        for author in ["skipper-12", "captain"] {
            let e = edit(&none(), &wake, c, 3, &new, author, now, &Utc).unwrap_err();
            assert_eq!(e.code, crate::EXIT_USAGE);
            assert!(e.message.contains("only the operator"), "{}", e.message);
        }
        assert_eq!(get_known(c, 3).unwrap(), was);
        let e = edit(&none(), &wake, c, 4, &new, "board", now, &Utc).unwrap_err();
        assert_eq!(e.code, crate::EXIT_NOT_FOUND);
    }

    /// Spec `schedules`, "New time already past today", "Reason changed just before the tick".
    #[test]
    fn a_new_rule_starts_at_its_edit() {
        let c = &mut one("resident", "captain");
        let s = edited(
            c,
            &values(Some("0 9 * * *"), None, None),
            "2026-12-21 09:30",
        )
        .unwrap();
        assert_eq!(s.last_fired_at.as_deref(), Some("2026-12-20T11:00:00Z"));
        assert_eq!(due(&s, utc("2026-12-21 09:32"), &Utc), Due::No);
        assert_eq!(
            next_run(&s, utc("2026-12-21 09:32"), &Utc).as_deref(),
            Some("2026-12-22T09:00:00Z")
        );
        assert_eq!(due(&s, utc("2026-12-22 09:01"), &Utc), Due::Fire);

        let c = &mut one("resident", "captain");
        let s = edited(c, &values(None, None, Some("new")), "2026-12-21 11:01").unwrap();
        assert_eq!(s.start_at, None);
        assert_eq!(due(&s, utc("2026-12-21 11:02"), &Utc), Due::Fire);
        // The firing is later than the start: once only.
        let mut s = edited(
            c,
            &values(Some("0 12 * * *"), None, None),
            "2026-12-21 11:30",
        )
        .unwrap();
        assert_eq!(due(&s, utc("2026-12-21 12:01"), &Utc), Due::Fire);
        s.last_fired_at = Some("2026-12-21T12:01:00Z".into());
        assert_eq!(due(&s, utc("2026-12-21 12:03"), &Utc), Due::No);
    }

    /// Spec `schedules`, "Schedule enabled after its time": 2026-12-22 is a Tuesday.
    #[test]
    fn an_enabled_schedule_starts_at_its_enabling() {
        let c = &mut one("collector", "patterns");
        c.execute(
            "UPDATE schedules SET cron = '0 10 * * 1-5', enabled = 0, last_fired_at = NULL",
            [],
        )
        .unwrap();
        assert!(set_enabled(c, 3, true, "board", utc("2026-12-22 10:30")).unwrap());
        // Enabled already: the start stays.
        assert!(!set_enabled(c, 3, true, "board", utc("2026-12-22 11:30")).unwrap());
        let s = get_known(c, 3).unwrap();
        assert_eq!(s.start_at.as_deref(), Some("2026-12-22T10:30:00Z"));
        assert_eq!(due(&s, utc("2026-12-22 10:32"), &Utc), Due::No);
        assert_eq!(
            next_run(&s, utc("2026-12-22 10:32"), &Utc).as_deref(),
            Some("2026-12-23T10:00:00Z")
        );
        assert_eq!(due(&s, utc("2026-12-23 10:01"), &Utc), Due::Fire);
    }
}
