//! `csb epic candidates`: the material of a milestone, computed without a model.
//!
//! Six sections, each with its total and at most `MAX` entries, the strongest first:
//! due families outside backlogs, `too-big` refusals, `too-complex` refusals (count at refusal and count of
//! today), backlogs by family, resumed tasks, open epics. The agent that proposes milestones reads this
//! output and nothing else: it stays short.

use crate::config::SignalRules;
use crate::signals::{self, Registry};
use crate::{db, Result};
use chrono::{Duration, NaiveDate};
use rusqlite::Connection;
use serde::Serialize;
use serde_json::{json, Value};
use std::cmp::Reverse;
use std::collections::BTreeMap;

/// Entries at most per section.
pub const MAX: usize = 10;
/// Members shown of a due family.
const MEMBERS_SHOWN: usize = 5;
/// Biggest members shown of a backlog.
const TOP_MEMBERS: usize = 3;
pub const TOO_BIG: &str = "too-big";
pub const TOO_COMPLEX: &str = "too-complex";

/// Arguments of `csb epic candidates`.
#[derive(clap::Args, Debug)]
pub struct Args {
    #[arg(long)]
    pub json: bool,
    /// Reference UTC day (tests).
    #[arg(long, hide = true)]
    pub today: Option<String>,
}

#[derive(Serialize, Debug)]
pub struct Rubric {
    pub total: usize,
    pub entries: Vec<Value>,
}

fn capped(mut v: Vec<Value>) -> Rubric {
    let total = v.len();
    v.truncate(MAX);
    Rubric { total, entries: v }
}

#[derive(Serialize, Debug)]
pub struct Candidates {
    pub today: String,
    pub families_due: Rubric,
    pub refused_too_big: Rubric,
    pub refused_too_complex: Rubric,
    pub backlogs: Rubric,
    pub resumed: Rubric,
    pub epics: Rubric,
}

/// Days of each signal, the whole history until `today`: id → day → count.
fn all_days(conn: &Connection, today: NaiveDate) -> Result<BTreeMap<i64, BTreeMap<String, i64>>> {
    let mut stmt = conn.prepare("SELECT signal_id, day, count FROM signal_days WHERE day <= ?1")?;
    let mut out: BTreeMap<i64, BTreeMap<String, i64>> = BTreeMap::new();
    let rows = stmt.query_map([today.to_string()], |r| {
        Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get(2)?))
    })?;
    for row in rows {
        let (id, day, count) = row?;
        out.entry(id).or_default().insert(day, count);
    }
    Ok(out)
}

/// Last count known on day `day` or before, if it falls in `[from, day]`.
fn count_at(days: &BTreeMap<String, i64>, from: &str, day: &str) -> Option<i64> {
    days.range(..=day.to_string())
        .next_back()
        .filter(|(d, _)| d.as_str() >= from)
        .map(|(_, c)| *c)
}

/// Count of a key on day `day`: a family (sum of the members seen in the window that ends on
/// `day`), else a signal (its last known count). `None` without a signal or family with this key.
fn key_count(
    reg: &Registry,
    days: &BTreeMap<i64, BTreeMap<String, i64>>,
    key: &str,
    day: NaiveDate,
    window: i64,
) -> Option<i64> {
    let to = day.to_string();
    let from = (day - Duration::days(window - 1)).to_string();
    let empty = BTreeMap::new();
    let of = |id: i64| days.get(&id).unwrap_or(&empty);
    let members: Vec<_> = reg
        .signals
        .iter()
        .filter(|v| v.signal.family == key)
        .collect();
    if !members.is_empty() {
        return Some(
            members
                .iter()
                .filter_map(|v| count_at(of(v.signal.id), &from, &to))
                .sum(),
        );
    }
    let v = reg.signals.iter().find(|v| v.signal.fingerprint == key)?;
    Some(count_at(of(v.signal.id), "", &to).unwrap_or(0))
}

fn last_count(v: &signals::SignalView) -> i64 {
    v.days.last().map(|d| d.count).unwrap_or(0)
}

fn due_families(reg: &Registry) -> Vec<Value> {
    let mut out: Vec<(i64, i64, Value)> = Vec::new();
    for f in reg
        .families
        .iter()
        .filter(|f| f.state == "due" && f.pause.is_none())
    {
        let from = (reg.today - Duration::days(f.thresholds.window_days - 1)).to_string();
        let mut members: Vec<&signals::SignalView> = reg
            .signals
            .iter()
            .filter(|v| v.signal.family == f.family && v.days.iter().any(|d| d.day >= from))
            .collect();
        members.sort_by_key(|v| (Reverse(last_count(v)), Reverse(v.seen)));
        let total: i64 = members.iter().map(|v| last_count(v)).sum();
        let shown: Vec<Value> = members
            .iter()
            .take(MEMBERS_SHOWN)
            .map(|v| {
                json!({ "fingerprint": v.signal.fingerprint, "title": v.signal.title,
                        "ref": v.signal.ref_url, "count": last_count(v), "seen": v.seen,
                        "last_day": v.signal.last_day })
            })
            .collect();
        out.push((
            total,
            f.active,
            json!({ "family": f.family, "agent": f.agent, "active": f.active,
                    "window": f.thresholds.window_days, "count": total,
                    "members_total": members.len(), "members": shown }),
        ));
    }
    out.sort_by(|a, b| {
        (b.0, b.1)
            .cmp(&(a.0, a.1))
            .then_with(|| a.2["family"].as_str().cmp(&b.2["family"].as_str()))
    });
    out.into_iter().map(|(_, _, v)| v).collect()
}

/// Date and note of the last move of a task to `ignored`. The note is the text that follows the
/// first line, without the "Refusal reason" paragraph.
fn refusal(conn: &Connection, id: i64) -> Result<(String, String)> {
    let last = db::events_of(conn, id)?.into_iter().rev().find(|e| {
        e.kind == "state"
            && e.body
                .lines()
                .next()
                .is_some_and(|l| l.trim_end().ends_with("→ ignored"))
    });
    Ok(match last {
        Some(e) => {
            let note = e
                .body
                .split("\n\n")
                .skip(1)
                .filter(|p| !p.starts_with("Refusal reason"))
                .collect::<Vec<_>>()
                .join("\n\n");
            (e.at, note)
        }
        None => (String::new(), String::new()),
    })
}

fn refused(conn: &Connection, reason: &str) -> Result<Vec<(db::Task, String, String)>> {
    let mut out = Vec::new();
    for t in db::list(conn, &["ignored".to_string()], true, None, db::Scope::All)? {
        if t.closed_reason == reason {
            let (at, note) = refusal(conn, t.id)?;
            out.push((t, at, note));
        }
    }
    out.sort_by(|a, b| b.1.cmp(&a.1).then(b.0.id.cmp(&a.0.id)));
    Ok(out)
}

fn too_big(conn: &Connection) -> Result<Vec<Value>> {
    Ok(refused(conn, TOO_BIG)?
        .into_iter()
        .map(|(t, at, note)| {
            json!({ "task_id": t.id, "title": t.title, "fingerprint": t.fingerprint,
                    "agent": t.agent, "refused_at": at, "note": note })
        })
        .collect())
}

fn too_complex(
    conn: &Connection,
    reg: &Registry,
    rules: &SignalRules,
    days: &BTreeMap<i64, BTreeMap<String, i64>>,
) -> Result<Vec<Value>> {
    let mut out: Vec<(bool, f64, Value)> = Vec::new();
    for (t, at, note) in refused(conn, TOO_COMPLEX)? {
        let window = reg
            .families
            .iter()
            .find(|f| f.family == t.fingerprint)
            .map(|f| f.thresholds.window_days)
            .unwrap_or(rules.window_days);
        let day = signals::parse_day(at.get(..10).unwrap_or("")).ok();
        let then = day.and_then(|d| key_count(reg, days, &t.fingerprint, d, window));
        let now = key_count(reg, days, &t.fingerprint, reg.today, window);
        let doubled = matches!((then, now), (Some(a), Some(b)) if a > 0 && b >= 2 * a);
        let ratio = match (then, now) {
            (Some(a), Some(b)) if a > 0 => b as f64 / a as f64,
            _ => 0.0,
        };
        out.push((
            doubled,
            ratio,
            json!({ "task_id": t.id, "title": t.title, "fingerprint": t.fingerprint,
                    "agent": t.agent, "refused_at": at, "note": note,
                    "count_at_refusal": then, "count_today": now, "double": doubled }),
        ));
    }
    out.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.total_cmp(&a.1)));
    Ok(out.into_iter().map(|(_, _, v)| v).collect())
}

fn backlogs(reg: &Registry) -> Vec<Value> {
    let mut out: Vec<(i64, Value)> = Vec::new();
    for f in reg.families.iter().filter(|f| f.backlog && !f.muted) {
        let from = (reg.today - Duration::days(f.thresholds.window_days - 1)).to_string();
        let members: Vec<&signals::SignalView> = reg
            .signals
            .iter()
            .filter(|v| v.signal.family == f.family)
            .collect();
        let mut totals: BTreeMap<&str, i64> = BTreeMap::new();
        for v in &members {
            for d in v.days.iter().filter(|d| d.day >= from) {
                *totals.entry(&d.day).or_default() += d.count;
            }
        }
        let (Some((first_day, first)), Some((last_day, last))) =
            (totals.first_key_value(), totals.last_key_value())
        else {
            continue;
        };
        let mut on_last: Vec<(&signals::SignalView, i64)> = members
            .iter()
            .filter_map(|v| {
                v.days
                    .iter()
                    .find(|d| d.day == *last_day)
                    .map(|d| (*v, d.count))
            })
            .collect();
        on_last.sort_by(|a, b| {
            b.1.cmp(&a.1)
                .then(a.0.signal.fingerprint.cmp(&b.0.signal.fingerprint))
        });
        let top: Vec<Value> = on_last
            .iter()
            .take(TOP_MEMBERS)
            .map(|(v, c)| json!({ "fingerprint": v.signal.fingerprint, "title": v.signal.title, "count": c }))
            .collect();
        out.push((
            *last,
            json!({ "family": f.family, "agent": f.agent, "count": last, "day": last_day,
                    "window": f.thresholds.window_days,
                    "trend": { "first_day": first_day, "first": first,
                               "last_day": last_day, "last": last },
                    "members": on_last.len(), "top": top,
                    "linked_task": f.linked_task, "task_state": f.task_state }),
        ));
    }
    out.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| a.1["family"].as_str().cmp(&b.1["family"].as_str()))
    });
    out.into_iter().map(|(_, v)| v).collect()
}

fn resumes(reg: &Registry) -> Vec<Value> {
    let mut out: Vec<Value> = signals::due(reg, None)
        .into_iter()
        .filter(|e| e["reason"] == "resumed")
        .map(|e| {
            let key = e["fingerprint"].as_str().or(e["family"].as_str());
            json!({ "kind": e["kind"], "key": key, "title": e["title"], "agent": e["agent"],
                    "task_id": e["task_id"], "paused_at": e["paused_at"],
                    "paused_days": e["paused_days"], "seen_since_pause": e["seen_since_pause"] })
        })
        .collect();
    let rank = |e: &Value| {
        (
            e["seen_since_pause"].as_i64().unwrap_or(0),
            e["paused_days"].as_i64().unwrap_or(0),
        )
    };
    out.sort_by_key(|e| Reverse(rank(e)));
    out
}

fn epics(conn: &Connection) -> Result<Vec<Value>> {
    db::epics(conn, false)?
        .into_iter()
        .map(|e| {
            Ok(json!({ "task_id": e.id, "emoji": e.emoji, "title": e.title,
                       "fingerprint": e.fingerprint, "state": e.state, "origin": e.origin,
                       "creator": db::creator(conn, e.id)?, "created_at": e.created_at }))
        })
        .collect()
}

/// Gathers the six sections for `today`.
pub fn gather(conn: &Connection, rules: &SignalRules, today: NaiveDate) -> Result<Candidates> {
    let reg = signals::compute(conn, rules, today)?;
    let days = all_days(conn, today)?;
    Ok(Candidates {
        today: today.to_string(),
        families_due: capped(due_families(&reg)),
        refused_too_big: capped(too_big(conn)?),
        refused_too_complex: capped(too_complex(conn, &reg, rules, &days)?),
        backlogs: capped(backlogs(&reg)),
        resumed: capped(resumes(&reg)),
        epics: capped(epics(conn)?),
    })
}

fn s(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => "-".into(),
        v => v.to_string(),
    }
}

/// Text output: one heading per section with its total, then one line per entry.
pub fn text(c: &Candidates) -> String {
    let mut out = format!("Milestone candidates, {}\n", c.today);
    let mut section = |name: &str, r: &Rubric, line: &dyn Fn(&Value) -> String| {
        out.push_str(&format!(
            "\n## {name}: {} (shown: {})\n",
            r.total,
            r.entries.len()
        ));
        for e in &r.entries {
            out.push_str(&line(e));
            out.push('\n');
        }
    };
    section("Due families", &c.families_due, &|e| {
        let members: Vec<String> = e["members"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or(&[])
            .iter()
            .map(|m| format!("{} ({})", s(&m["fingerprint"]), s(&m["count"])))
            .collect();
        format!(
            "- {} · {} · {} fingerprints over {} days · count {} · {}",
            s(&e["family"]),
            s(&e["agent"]),
            s(&e["active"]),
            s(&e["window"]),
            s(&e["count"]),
            members.join(", ")
        )
    });
    section("Refused too-big", &c.refused_too_big, &|e| {
        format!(
            "- task {} · {} · {} · refused on {} · {}",
            s(&e["task_id"]),
            s(&e["fingerprint"]),
            s(&e["title"]),
            s(&e["refused_at"]).get(..10).unwrap_or("-"),
            s(&e["note"]).replace('\n', " ")
        )
    });
    section("Refused too-complex", &c.refused_too_complex, &|e| {
        format!(
            "- task {} · {} · count at refusal {} · today {} · {}",
            s(&e["task_id"]),
            s(&e["fingerprint"]),
            s(&e["count_at_refusal"]),
            s(&e["count_today"]),
            if e["double"] == true {
                "doubled"
            } else {
                "not doubled"
            }
        )
    });
    section("Backlogs", &c.backlogs, &|e| {
        let top: Vec<String> = e["top"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or(&[])
            .iter()
            .map(|m| format!("{} ({})", s(&m["fingerprint"]), s(&m["count"])))
            .collect();
        format!(
            "- {} · {} on {} · {} → {} over {} days · {} members · {}{}",
            s(&e["family"]),
            s(&e["count"]),
            s(&e["day"]),
            s(&e["trend"]["first"]),
            s(&e["trend"]["last"]),
            s(&e["window"]),
            s(&e["members"]),
            top.join(", "),
            match e["linked_task"].as_i64() {
                Some(t) => format!(" · task {t} ({})", s(&e["task_state"])),
                None => String::new(),
            }
        )
    });
    section("Resumed", &c.resumed, &|e| {
        format!(
            "- {} · task {} paused for {} days · seen {} days since",
            s(&e["key"]),
            s(&e["task_id"]),
            s(&e["paused_days"]),
            s(&e["seen_since_pause"])
        )
    });
    section("Open epics", &c.epics, &|e| {
        format!(
            "- {} {} · {} · {} · {} · created by {}",
            s(&e["task_id"]),
            s(&e["emoji"]),
            s(&e["state"]),
            s(&e["fingerprint"]),
            s(&e["title"]),
            s(&e["creator"])
        )
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::params;

    fn d(s: &str) -> NaiveDate {
        signals::parse_day(s).unwrap()
    }

    fn see(c: &mut Connection, e: &str, fam: &str, day: &str, count: i64, backlog: bool) {
        signals::note(
            c,
            &signals::Note {
                fingerprint: e,
                title: "title",
                ref_url: None,
                family: Some(fam),
                count,
                task: None,
                day: d(day),
                backlog,
            },
            "sentinel",
        )
        .unwrap();
    }

    fn task(c: &mut Connection, e: &str, agent: &str, by: &str) -> i64 {
        let mut f = db::Fields::default();
        f.set("fingerprint", e);
        f.set("title", format!("refactor: {e}"));
        f.set("agent", agent);
        f.set("complexity", "not-easy");
        f.set("complexity_icon", "🧭");
        db::add_task(c, f, by).ok().unwrap()
    }

    fn refuse(c: &mut Connection, id: i64, reason: &str, note: &str, at: &str) {
        let mut f = db::Fields::default();
        f.set("state", "ignored");
        f.set("closed_reason", reason);
        db::update_task(c, &id.to_string(), f, "board", Some(note)).unwrap();
        c.execute(
            "UPDATE events SET at = ?1 WHERE task_id = ?2 AND kind = 'state'",
            params![at, id],
        )
        .unwrap();
    }

    #[test]
    fn stocks_capped_and_ranked() {
        let mut c = db::memory();
        for n in 1..=12 {
            for (day, count) in [("2026-11-18", 10 * n), ("2026-11-20", 10 * n - 1)] {
                see(
                    &mut c,
                    &format!("debt:{n}:a"),
                    &format!("debt:{n:02}"),
                    day,
                    count,
                    true,
                );
                see(
                    &mut c,
                    &format!("debt:{n}:b"),
                    &format!("debt:{n:02}"),
                    day,
                    n,
                    true,
                );
            }
        }
        see(&mut c, "debt:1:c", "debt:01", "2026-11-20", 5, true);
        let out = gather(&c, &SignalRules::default(), d("2026-11-20")).unwrap();
        assert_eq!((out.backlogs.total, out.backlogs.entries.len()), (12, MAX));
        let first = &out.backlogs.entries[0];
        assert_eq!(first["family"], "debt:12");
        assert_eq!(first["count"], 119 + 12);
        assert_eq!(
            (&first["trend"]["first"], &first["trend"]["last"]),
            (&json!(132), &json!(131))
        );
        assert_eq!(first["members"], 2);
        assert!(out.families_due.entries.is_empty(), "backlog: never due");
        let one = out
            .backlogs
            .entries
            .iter()
            .find(|e| e["family"] == "debt:01");
        assert!(one.is_none(), "outside the 10 biggest");
        let all =
            backlogs(&signals::compute(&c, &SignalRules::default(), d("2026-11-20")).unwrap());
        let one = all.iter().find(|e| e["family"] == "debt:01").unwrap();
        let top: Vec<&str> = one["top"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| m["fingerprint"].as_str().unwrap())
            .collect();
        assert_eq!(top, ["debt:1:a", "debt:1:c", "debt:1:b"]);
        assert_eq!(one["members"], 3);
    }

    #[test]
    fn due_families_refusals_resumes_and_epics() {
        let mut c = db::memory();
        for n in 1..=5 {
            see(
                &mut c,
                &format!("sentry:{n}"),
                "sentry:api:x",
                "2026-11-19",
                n,
                false,
            );
        }
        for n in 1..=4 {
            see(&mut c, &format!("err:{n}"), "err:y", "2026-11-01", 1, false);
        }
        let complex = task(&mut c, "err:y", "sentinel", "sentinel");
        refuse(
            &mut c,
            complex,
            TOO_COMPLEX,
            "Not now.",
            "2026-11-02T09:00:00Z",
        );
        for n in 1..=4 {
            see(&mut c, &format!("err:{n}"), "err:y", "2026-11-20", 2, false);
        }
        see(&mut c, "err:5", "err:y", "2026-11-20", 1, false);
        let calm = task(&mut c, "sentry:9", "sentinel", "sentinel");
        see(&mut c, "sentry:9", "", "2026-11-01", 6, false);
        refuse(&mut c, calm, TOO_COMPLEX, "", "2026-11-02T09:00:00Z");
        see(&mut c, "sentry:9", "", "2026-11-20", 7, false);
        let big = task(&mut c, "debt:big", "sentinel", "sentinel");
        refuse(
            &mut c,
            big,
            TOO_BIG,
            "Three PRs at least.",
            "2026-11-10T09:00:00Z",
        );
        let other = task(&mut c, "other", "sentinel", "sentinel");
        refuse(&mut c, other, "wrong", "", "2026-11-10T09:00:00Z");
        let epic = task(&mut c, "milestone:1", db::SKIPPER, "cartographer");

        let out = gather(&c, &SignalRules::default(), d("2026-11-20")).unwrap();
        let fams: Vec<&str> = out
            .families_due
            .entries
            .iter()
            .map(|e| e["family"].as_str().unwrap())
            .collect();
        assert_eq!(fams, ["sentry:api:x"], "err:y has a linked task");
        let f = &out.families_due.entries[0];
        assert_eq!((&f["count"], &f["members_total"]), (&json!(15), &json!(5)));
        assert_eq!(f["members"][0]["fingerprint"], "sentry:5");

        assert_eq!(out.refused_too_big.total, 1);
        let b = &out.refused_too_big.entries[0];
        assert_eq!(
            (&b["task_id"], &b["note"], &b["refused_at"]),
            (
                &json!(big),
                &json!("Three PRs at least."),
                &json!("2026-11-10T09:00:00Z")
            )
        );

        let tc = &out.refused_too_complex.entries;
        assert_eq!(out.refused_too_complex.total, 2);
        assert_eq!(
            (
                &tc[0]["task_id"],
                &tc[0]["count_at_refusal"],
                &tc[0]["count_today"],
                &tc[0]["double"]
            ),
            (&json!(complex), &json!(4), &json!(9), &json!(true)),
            "the family doubled: first"
        );
        assert_eq!(
            (
                &tc[1]["count_at_refusal"],
                &tc[1]["count_today"],
                &tc[1]["double"]
            ),
            (&json!(6), &json!(7), &json!(false))
        );

        assert_eq!(out.epics.total, 1);
        assert_eq!(
            (
                &out.epics.entries[0]["task_id"],
                &out.epics.entries[0]["creator"]
            ),
            (&json!(epic), &json!("cartographer"))
        );
        assert_eq!(out.resumed.total, 0);

        let paused = task(&mut c, "sentry:p", "sentinel", "sentinel");
        for day in ["2026-11-18", "2026-11-19", "2026-11-20"] {
            see(&mut c, "sentry:p", "", day, 1, false);
        }
        db::pause(&mut c, &paused.to_string(), "board", None).unwrap();
        c.execute(
            "UPDATE tasks SET paused_at = '2026-11-01T00:00:00Z' WHERE id = ?1",
            [paused],
        )
        .unwrap();
        let out = gather(&c, &SignalRules::default(), d("2026-11-20")).unwrap();
        assert_eq!(out.resumed.total, 1);
        assert_eq!(
            (
                &out.resumed.entries[0]["key"],
                &out.resumed.entries[0]["seen_since_pause"]
            ),
            (&json!("sentry:p"), &json!(3))
        );
        let t = text(&out);
        assert!(t.contains("## Resumed: 1 (shown: 1)"), "{t}");
        assert!(t.contains("· doubled"), "{t}");
    }
}
