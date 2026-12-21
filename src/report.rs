//! `csb report`: the summary of a period in Markdown, to paste as is in a message.
//!
//! Period: the current ISO week (from Monday to today, UTC days), or `--since <day>`.
//! Content: merged PRs (even if reopened since), effect confirmed or not after the merge (`outcomes`), decreasing
//! signal counts, refused proposals by reason. The text names no agent and no board term.

use crate::config::Paths;
use crate::outcome::{self, CONFIRMED, PERSISTENT};
use crate::signals::{parse_day, today as utc_today};
use crate::{db, Result};
use chrono::{Datelike, Duration, NaiveDate};
use rusqlite::Connection;
use serde::Serialize;
use std::collections::BTreeMap;

/// Arguments of `csb report`.
#[derive(clap::Args, Debug)]
pub struct Args {
    /// The current ISO week, from Monday to today (default).
    #[arg(long, conflicts_with = "since")]
    pub week: bool,
    /// From this UTC day (YYYY-MM-DD), until today.
    #[arg(long)]
    pub since: Option<String>,
    /// The summary data in JSON, without the text.
    #[arg(long)]
    pub json: bool,
    /// Reference UTC day (tests).
    #[arg(long, hide = true)]
    pub today: Option<String>,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct MergedPr {
    pub task_id: i64,
    pub title: String,
    pub pr_url: Option<String>,
    pub merged_at: String,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct Verified {
    pub task_id: i64,
    pub title: String,
    pub pr_url: Option<String>,
    pub result: String,
    pub result_at: String,
}

/// A signal whose count decreases over the period.
#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct Decrease {
    pub fingerprint: String,
    pub title: String,
    pub from_day: String,
    pub from_count: i64,
    pub to_day: String,
    pub to_count: i64,
}

#[derive(Serialize, Debug)]
pub struct Summary {
    pub from: String,
    pub to: String,
    pub merged: Vec<MergedPr>,
    pub confirmed: Vec<Verified>,
    pub persistent: Vec<Verified>,
    pub decreasing: Vec<Decrease>,
    pub refused: i64,
    /// Refusals by reason (`closed_reason`, `no-reason` without a reason).
    pub reasons: BTreeMap<String, i64>,
}

fn in_period(at: &str, from: &str, to: &str) -> bool {
    let day = at.get(..10).unwrap_or("");
    day >= from && day <= to
}

/// Monday of the ISO week of `today`.
pub fn week_start(today: NaiveDate) -> NaiveDate {
    today - Duration::days(today.weekday().num_days_from_monday() as i64)
}

/// Gathers the summary from `from` to `to` included (UTC days).
pub fn summary(conn: &Connection, from: NaiveDate, to: NaiveDate) -> Result<Summary> {
    let (f, t) = (from.to_string(), to.to_string());
    let last = outcome::merge_events(conn)?;
    let mut merged: Vec<MergedPr> = db::list(conn, &[], true, None, db::Scope::All)?
        .into_iter()
        .filter_map(|task| {
            let at = match last.get(&task.id) {
                Some(at) => at.clone(),
                None if task.state == "merged" => task.created_at.clone(),
                None => return None,
            };
            in_period(&at, &f, &t).then_some(MergedPr {
                task_id: task.id,
                title: task.title,
                pr_url: task.pr_url,
                merged_at: at,
            })
        })
        .collect();
    merged.sort_by(|a, b| (&a.merged_at, a.task_id).cmp(&(&b.merged_at, b.task_id)));

    let mut stmt = conn.prepare(
        "SELECT o.task_id, t.title, t.pr_url, o.result, o.result_at FROM outcomes o \
         JOIN tasks t ON t.id = o.task_id WHERE o.result IN (?1, ?2) ORDER BY o.result_at, o.id",
    )?;
    let verified: Vec<Verified> = stmt
        .query_map([CONFIRMED, PERSISTENT], |r| {
            Ok(Verified {
                task_id: r.get(0)?,
                title: r.get(1)?,
                pr_url: r.get(2)?,
                result: r.get(3)?,
                result_at: r.get(4)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?
        .into_iter()
        .filter(|v| in_period(&v.result_at, &f, &t))
        .collect();
    let (confirmed, persistent) = verified.into_iter().partition(|v| v.result == CONFIRMED);

    let mut refused = 0;
    let mut reasons: BTreeMap<String, i64> = BTreeMap::new();
    let mut stmt = conn.prepare(
        "SELECT t.id, t.closed_reason, max(e.at) FROM tasks t JOIN events e ON e.task_id = t.id \
         WHERE t.state = 'ignored' AND e.kind = 'state' AND e.body LIKE '%→ ignored%' GROUP BY t.id",
    )?;
    for row in stmt.query_map([], |r| {
        Ok((
            r.get::<_, String>(1)?,
            r.get::<_, Option<String>>(2)?.unwrap_or_default(),
        ))
    })? {
        let (reason, at) = row?;
        if in_period(&at, &f, &t) {
            refused += 1;
            let r = if reason.is_empty() {
                "no-reason".to_string()
            } else {
                reason
            };
            *reasons.entry(r).or_default() += 1;
        }
    }

    Ok(Summary {
        from: f.clone(),
        to: t.clone(),
        merged,
        confirmed,
        persistent,
        decreasing: decreasing(conn, &f, &t)?,
        refused,
        reasons,
    })
}

/// Fingerprint, title and days (day, count) of a signal, in day order.
type SignalDays = (String, String, Vec<(String, i64)>);

/// Signals seen during the period whose last count is lower than the first. The first
/// count is the last one known on the first day of the period or before; else the first one of the
/// period.
fn decreasing(conn: &Connection, from: &str, to: &str) -> Result<Vec<Decrease>> {
    let mut stmt = conn.prepare(
        "SELECT s.id, s.fingerprint, s.title, d.day, d.count FROM signal_days d \
         JOIN signals s ON s.id = d.signal_id WHERE d.day <= ?1 ORDER BY s.id, d.day",
    )?;
    let mut by: BTreeMap<i64, SignalDays> = BTreeMap::new();
    for row in stmt.query_map([to], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, String>(3)?,
            r.get::<_, i64>(4)?,
        ))
    })? {
        let (id, e, title, day, count) = row?;
        by.entry(id)
            .or_insert_with(|| (e, title, Vec::new()))
            .2
            .push((day, count));
    }
    let mut out = Vec::new();
    for (e, title, days) in by.into_values() {
        let Some(last) = days.iter().rev().find(|(d, _)| d.as_str() >= from) else {
            continue;
        };
        let first = days
            .iter()
            .rev()
            .find(|(d, _)| d.as_str() <= from)
            .or_else(|| days.iter().find(|(d, _)| d.as_str() >= from));
        if let Some(first) = first.filter(|f| f.0 < last.0 && f.1 > last.1) {
            out.push(Decrease {
                fingerprint: e,
                title,
                from_day: first.0.clone(),
                from_count: first.1,
                to_day: last.0.clone(),
                to_count: last.1,
            });
        }
    }
    out.sort_by(|a, b| {
        (b.from_count - b.to_count)
            .cmp(&(a.from_count - a.to_count))
            .then(a.fingerprint.cmp(&b.fingerprint))
    });
    Ok(out)
}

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

/// "23 November 2026", or the given text if it is not a day.
fn long_day(day: &str) -> String {
    match parse_day(day.get(..10).unwrap_or("")) {
        Ok(d) => format!("{} {} {}", d.day(), MONTHS[d.month0() as usize], d.year()),
        Err(_) => day.to_string(),
    }
}

fn reason_label(r: &str) -> &str {
    match r {
        "duplicate" => "Duplicate of existing work",
        "too-complex" => "Too complex for the benefit",
        "too-big" => "Too big for a single PR",
        "out-of-scope" => "Out of the team's scope",
        "wrong" => "Wrong finding",
        "no-value" => "No real benefit",
        "other" => "Other reason",
        "no-reason" => "No reason given",
        other => other,
    }
}

/// A list line: the title, linked to its PR when it exists. `[` and `]` of the title are
/// escaped to keep the link whole.
fn linked(title: &str, url: Option<&str>) -> String {
    let t = title.replace('[', "\\[").replace(']', "\\]");
    match url.filter(|u| u.starts_with("https://") || u.starts_with("http://")) {
        Some(u) => format!("[{t}]({u})"),
        None => t,
    }
}

/// The summary in Markdown.
pub fn markdown(s: &Summary) -> String {
    let mut out = format!(
        "# Summary from {} to {}\n\n## Merged PRs: {}\n\n",
        long_day(&s.from),
        long_day(&s.to),
        s.merged.len()
    );
    if s.merged.is_empty() {
        out.push_str("No PR merged in the period.\n");
    }
    for m in &s.merged {
        out.push_str(&format!("- {}\n", linked(&m.title, m.pr_url.as_deref())));
    }
    out.push_str("\n## Effect checked after the merge\n\n");
    if s.confirmed.is_empty() && s.persistent.is_empty() {
        out.push_str("No effect checked in the period.\n");
    }
    for v in &s.confirmed {
        out.push_str(&format!(
            "- Confirmed: {}. The tracked problem no longer returns.\n",
            linked(&v.title, v.pr_url.as_deref())
        ));
    }
    for v in &s.persistent {
        out.push_str(&format!(
            "- Not confirmed: {}. The tracked problem returns after the merge (seen on {}).\n",
            linked(&v.title, v.pr_url.as_deref()),
            long_day(&v.result_at)
        ));
    }
    out.push_str("\n## Decreasing counts\n\n");
    if s.decreasing.is_empty() {
        out.push_str("No decreasing count in the period.\n");
    }
    for d in &s.decreasing {
        out.push_str(&format!(
            "- {}: {} on {}, {} on {}.\n",
            d.title,
            d.from_count,
            long_day(&d.from_day),
            d.to_count,
            long_day(&d.to_day)
        ));
    }
    out.push_str(&format!("\n## Refused proposals: {}\n\n", s.refused));
    if s.refused == 0 {
        out.push_str("No proposal refused in the period.\n");
    }
    let mut reasons: Vec<(&String, &i64)> = s.reasons.iter().collect();
    reasons.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
    for (r, n) in reasons {
        out.push_str(&format!("- {}: {n}\n", reason_label(r)));
    }
    out
}

pub fn run(paths: &Paths, args: Args, _author: &str) -> Result<u8> {
    let today = match args.today.as_deref() {
        Some(d) => parse_day(d)?,
        None => utc_today(),
    };
    let from = match args.since.as_deref() {
        Some(d) => parse_day(d)?,
        None => week_start(today),
    };
    if from > today {
        return Err(crate::AppError::usage(format!(
            "--since {from}: after today ({today})"
        )));
    }
    let conn = db::open(&paths.db())?;
    let s = summary(&conn, from, today)?;
    if args.json {
        println!("{}", serde_json::to_string_pretty(&s)?);
    } else {
        print!("{}", markdown(&s));
    }
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{outcome::Rules, signals};
    use rusqlite::params;

    fn d(s: &str) -> NaiveDate {
        parse_day(s).unwrap()
    }

    fn task(c: &mut Connection, e: &str, title: &str, pr: Option<&str>) -> i64 {
        let mut f = db::Fields::default();
        f.set("fingerprint", e);
        f.set("title", title);
        f.set("agent", "sentinel");
        f.set("complexity", "easy");
        if let Some(p) = pr {
            f.set("pr_url", p);
        }
        db::add_task(c, f, "t").ok().unwrap()
    }

    fn set(c: &mut Connection, id: i64, state: &str, reason: Option<&str>, at: &str) {
        let mut f = db::Fields::default();
        f.set("state", state);
        if let Some(r) = reason {
            f.set("closed_reason", r);
        }
        db::update_task(c, &id.to_string(), f, "t", None).unwrap();
        c.execute(
            "UPDATE events SET at = ?1 WHERE task_id = ?2 AND kind = 'state' AND body LIKE ?3",
            params![at, id, format!("%→ {state}%")],
        )
        .unwrap();
    }

    fn see(c: &mut Connection, e: &str, day: &str, count: i64) {
        signals::note(
            c,
            &signals::Note {
                fingerprint: e,
                title: &format!("Violations of module {e}"),
                ref_url: None,
                family: None,
                count,
                task: None,
                day: d(day),
                // Backlog signals: the outcome loop and the report read them like the others.
                backlog: true,
            },
            "sentinel",
        )
        .unwrap();
    }

    #[test]
    fn week_of_a_test_base() {
        assert_eq!(week_start(d("2026-11-26")), d("2026-11-23"));
        assert_eq!(week_start(d("2026-11-23")), d("2026-11-23"));
        let mut c = db::memory();
        let a = task(
            &mut c,
            "sentry:A",
            "fix: [x] error",
            Some("https://github.com/o/r/pull/1"),
        );
        let b = task(&mut c, "perf:b", "perf: slow query", None);
        let old = task(&mut c, "old", "fix: old one", None);
        let p = task(&mut c, "sentry:P", "fix: persists", None);
        let r1 = task(&mut c, "r1", "refusal 1", None);
        let r2 = task(&mut c, "r2", "refusal 2", None);
        let r3 = task(&mut c, "r3", "old refusal", None);
        set(&mut c, a, "merged", None, "2026-11-24T09:00:00Z");
        set(&mut c, b, "merged", None, "2026-11-23T00:30:00Z");
        set(&mut c, old, "merged", None, "2026-11-10T09:00:00Z");
        set(&mut c, p, "merged", None, "2026-11-12T09:00:00Z");
        set(
            &mut c,
            r1,
            "ignored",
            Some("duplicate"),
            "2026-11-25T09:00:00Z",
        );
        set(&mut c, r2, "ignored", None, "2026-11-25T10:00:00Z");
        set(&mut c, r3, "ignored", Some("wrong"), "2026-11-20T09:00:00Z");
        see(&mut c, "sentry:P", "2026-11-16", 1);
        see(&mut c, "item:a", "2026-11-20", 40);
        see(&mut c, "item:a", "2026-11-24", 35);
        see(&mut c, "item:a", "2026-11-26", 31);
        see(&mut c, "item:b", "2026-11-24", 5);
        see(&mut c, "item:b", "2026-11-25", 9);
        see(&mut c, "item:c", "2026-11-25", 3);
        outcome::evaluate(&mut c, &Rules::default(), d("2026-11-24")).unwrap();
        let s = summary(&c, d("2026-11-23"), d("2026-11-26")).unwrap();
        let ids: Vec<i64> = s.merged.iter().map(|m| m.task_id).collect();
        assert_eq!(ids, vec![b, a]);
        assert_eq!(s.confirmed.len(), 0);
        assert_eq!(
            (s.persistent.len(), s.persistent[0].task_id),
            (1, p),
            "persistent seen on the 24th"
        );
        assert_eq!(s.decreasing.len(), 1);
        assert_eq!(
            (s.decreasing[0].from_count, s.decreasing[0].to_count),
            (40, 31)
        );
        assert_eq!(s.refused, 2);
        let md = markdown(&s);
        assert!(
            md.starts_with("# Summary from 23 November 2026 to 26 November 2026\n"),
            "{md}"
        );
        assert!(
            md.contains("- [fix: \\[x\\] error](https://github.com/o/r/pull/1)\n"),
            "{md}"
        );
        assert!(md.contains("- perf: slow query\n"), "{md}");
        assert!(!md.contains("old one"), "{md}");
        assert!(md.contains("Not confirmed: fix: persists."), "{md}");
        assert!(
            md.contains(
                "- Violations of module item:a: 40 on 20 November 2026, 31 on 26 November 2026.\n"
            ),
            "{md}"
        );
        assert!(
            md.contains("- Duplicate of existing work: 1\n- No reason given: 1\n"),
            "{md}"
        );
        for jargon in ["pawn", "resident", "signal", "sentinel", "auditor"] {
            assert!(!md.to_lowercase().contains(jargon), "{jargon}: {md}");
        }
        let empty = summary(&c, d("2026-11-02"), d("2026-11-03")).unwrap();
        let md = markdown(&empty);
        assert!(md.contains("No PR merged in the period."), "{md}");
        assert!(md.contains("## Refused proposals: 0"), "{md}");
    }
}
