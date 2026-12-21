//! State of the routines: scheduled tasks of the desktop app and computation of the next cron pass.
//!
//! The format read is internal to the desktop app. The folder comes from the `sessions_dir` field of
//! `local/harness.json`; without it, no state. Any read error gives an empty list.

use crate::config::expand_home;
use chrono::{DateTime, Datelike, Duration, Local, TimeZone, Timelike, Utc};
use serde::Serialize;
use serde_json::Value;
use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Number of runs kept in detail per routine (the activity feed of the page shows 50 in total).
const RUNS_KEPT: usize = 50;
/// Window of the run dates sent for the metrics (current and previous week).
const RUN_TIMES_DAYS: i64 = 15;

/// A session launched by a routine.
#[derive(Serialize, Debug, Clone)]
pub struct Run {
    /// Session id of the desktop app (`local_…`), for the `claude://` link.
    pub id: String,
    pub at: String,
    /// `completed`, `blocked`, `review_ready`… (end-of-turn summary of the desktop app).
    pub status: Option<String>,
    /// One line: what is left to do or what blocks.
    pub detail: Option<String>,
    /// One sentence: what the pass did.
    pub summary: Option<String>,
    /// True if the session waits for the operator (`blocked` or `review_ready`).
    pub attention: bool,
}

#[derive(Serialize, Debug)]
pub struct Routine {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub cron: Option<String>,
    pub last_run: Option<String>,
    pub next_run: Option<String>,
    /// The last runs, from the most recent to the oldest.
    pub runs: Vec<Run>,
    /// Dates of all runs of the last days, to count the runs per week.
    pub run_times: Vec<String>,
}

fn s(v: &Value, k: &str) -> Option<String> {
    v.get(k)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|x| !x.is_empty())
        .map(str::to_string)
}

fn read_json(p: &Path) -> Option<Value> {
    serde_json::from_str(&std::fs::read_to_string(p).ok()?).ok()
}

type Parsed = Option<(String, Run)>;

/// Session files already read, by path and modification date: only the modified
/// files are read again.
#[derive(Default)]
pub struct SessionCache(HashMap<PathBuf, (SystemTime, Parsed)>);

impl SessionCache {
    fn get(&mut self, path: &Path) -> Parsed {
        let mtime = std::fs::metadata(path).and_then(|m| m.modified()).ok()?;
        if let Some((t, v)) = self.0.get(path) {
            if *t == mtime {
                return v.clone();
            }
        }
        let v = session_of(path);
        self.0.insert(path.to_path_buf(), (mtime, v.clone()));
        v
    }
}

fn session_of(path: &Path) -> Parsed {
    let d = read_json(path)?;
    let task = s(&d, "scheduledTaskId")?;
    let id = s(&d, "sessionId")?;
    if !id.starts_with("local_")
        || id.len() > 70
        || !id[6..]
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-')
    {
        return None;
    }
    let at = Utc
        .timestamp_millis_opt(d.get("createdAt")?.as_i64()?)
        .single()?
        .to_rfc3339();
    let pts = d.get("postTurnSummary").cloned().unwrap_or(Value::Null);
    let wrap = d.get("turnWrapUp").cloned().unwrap_or(Value::Null);
    let status = s(&pts, "status_category");
    let attention = matches!(status.as_deref(), Some("blocked" | "review_ready"));
    Some((
        task,
        Run {
            id,
            at,
            status,
            detail: s(&pts, "status_detail"),
            summary: s(&wrap, "description"),
            attention,
        },
    ))
}

/// Display name: the part after the first "—" of a desktop app name, otherwise the full name.
fn display_name(raw: &str) -> String {
    match raw.split_once('—') {
        Some((_, rest)) if !rest.trim().is_empty() => rest.trim().to_string(),
        _ => raw.to_string(),
    }
}

/// Reads the scheduled tasks whose id is a routine of `known` (the routines of the registry) under
/// `root` (`*/*/scheduled-tasks.json`), and their sessions (sibling `local_*.json` files).
pub fn routines_state(root: &str, known: &[&str], cache: &mut SessionCache) -> Vec<Routine> {
    let root = expand_home(root);
    let mut tasks: Vec<Value> = Vec::new();
    let mut runs: HashMap<String, Vec<Run>> = HashMap::new();
    for a in std::fs::read_dir(&root).into_iter().flatten().flatten() {
        for b in std::fs::read_dir(a.path()).into_iter().flatten().flatten() {
            let dir = b.path();
            let Some(file) = read_json(&dir.join("scheduled-tasks.json")) else {
                continue;
            };
            if let Some(list) = file.get("scheduledTasks").and_then(Value::as_array) {
                tasks.extend(list.iter().cloned());
            }
            for f in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
                let name = f.file_name().to_string_lossy().to_string();
                if !(name.starts_with("local_") && name.ends_with(".json")) {
                    continue;
                }
                if let Some((task, run)) = cache.get(&f.path()) {
                    runs.entry(task).or_default().push(run);
                }
            }
        }
    }
    let now = Local::now();
    let since = (Utc::now() - Duration::days(RUN_TIMES_DAYS)).to_rfc3339();
    tasks
        .into_iter()
        .filter_map(|t| {
            let id = s(&t, "id")?;
            if !known.contains(&id.as_str()) {
                return None;
            }
            let enabled = t.get("enabled").and_then(Value::as_bool).unwrap_or(false);
            let cron = s(&t, "cronExpression");
            let next_run = match (&cron, enabled) {
                (Some(c), true) => cron_next(c, now).map(|d| d.to_rfc3339()),
                _ => None,
            };
            let mut list = runs.remove(&id).unwrap_or_default();
            // RFC 3339 dates in UTC sort as strings.
            list.sort_by(|a, b| b.at.cmp(&a.at));
            let run_times = list
                .iter()
                .filter(|r| r.at >= since)
                .map(|r| r.at.clone())
                .collect();
            list.truncate(RUNS_KEPT);
            Some(Routine {
                name: display_name(&s(&t, "displayName").unwrap_or_else(|| id.clone())),
                enabled,
                cron,
                last_run: s(&t, "lastRunAt").or_else(|| list.first().map(|r| r.at.clone())),
                next_run,
                runs: list,
                run_times,
                id,
            })
        })
        .collect()
}

fn cron_field(spec: &str, lo: u32, hi: u32) -> Option<BTreeSet<u32>> {
    let mut out = BTreeSet::new();
    for part in spec.split(',') {
        let (range, step) = match part.split_once('/') {
            Some((r, s)) => (r, s.parse::<u32>().ok().filter(|s| *s > 0)?),
            None => (part, 1),
        };
        let (a, b) = if range == "*" {
            (lo, hi)
        } else if let Some((a, b)) = range.split_once('-') {
            (a.parse().ok()?, b.parse().ok()?)
        } else {
            let a: u32 = range.parse().ok()?;
            (a, if part.contains('/') { hi } else { a })
        };
        if a < lo || b > hi || a > b {
            return None;
        }
        out.extend((a..=b).step_by(step as usize));
    }
    Some(out)
}

/// Next instant (full minute, local time) that satisfies the 5-field cron expression.
pub fn cron_next<Tz: TimeZone>(expr: &str, from: DateTime<Tz>) -> Option<DateTime<Tz>> {
    let f: Vec<&str> = expr.split_whitespace().collect();
    if f.len() != 5 {
        return None;
    }
    let minutes = cron_field(f[0], 0, 59)?;
    let hours = cron_field(f[1], 0, 23)?;
    let days = cron_field(f[2], 1, 31)?;
    let months = cron_field(f[3], 1, 12)?;
    let weekdays: BTreeSet<u32> = cron_field(f[4], 0, 7)?.into_iter().map(|d| d % 7).collect();
    let mut t = from.with_second(0)?.with_nanosecond(0)? + Duration::minutes(1);
    for _ in 0..(60 * 24 * 366) {
        let d_ok = days.contains(&t.day());
        let w_ok = weekdays.contains(&t.weekday().num_days_from_sunday());
        let day = if f[2] != "*" && f[4] != "*" {
            d_ok || w_ok
        } else {
            d_ok && w_ok
        };
        if day
            && months.contains(&t.month())
            && hours.contains(&t.hour())
            && minutes.contains(&t.minute())
        {
            return Some(t);
        }
        t += Duration::minutes(1);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cron_weekdays() {
        // Friday 2026-11-20 17:30 UTC → Monday 9:00.
        let from = Utc.with_ymd_and_hms(2026, 11, 20, 17, 30, 0).unwrap();
        let next = cron_next("0 9,13,17 * * 1-5", from).unwrap();
        assert_eq!(next, Utc.with_ymd_and_hms(2026, 11, 23, 9, 0, 0).unwrap());
    }

    #[test]
    fn cron_steps_and_bad() {
        let from = Utc.with_ymd_and_hms(2026, 11, 18, 9, 31, 0).unwrap();
        assert_eq!(cron_next("30 9-18 * * 1-5", from).unwrap().hour(), 10);
        assert_eq!(cron_next("*/15 * * * *", from).unwrap().minute(), 45);
        assert!(cron_next("61 * * * *", from).is_none());
        assert!(cron_next("bad", from).is_none());
    }

    #[test]
    fn runs_sorted_limited_and_flagged() {
        let root = std::env::temp_dir().join(format!("csb-routines-{}", std::process::id()));
        let dir = root.join("a").join("b");
        std::fs::create_dir_all(&dir).unwrap();
        let tasks = serde_json::json!({ "scheduledTasks": [
            { "id": "routine-sweeper", "displayName": "Crew — 🧹 Sweeper", "cronExpression": "20 10 * * 1-5", "enabled": true },
            { "id": "other", "cronExpression": "0 9 * * *", "enabled": true },
        ]});
        std::fs::write(dir.join("scheduled-tasks.json"), tasks.to_string()).unwrap();
        let base = Utc::now().timestamp_millis();
        for i in 0..(RUNS_KEPT as i64 + 2) {
            let status = if i == 0 { "blocked" } else { "completed" };
            let d = serde_json::json!({
                "sessionId": format!("local_s-{i}"), "scheduledTaskId": "routine-sweeper",
                "createdAt": base - i * 3_600_000,
                "postTurnSummary": { "status_category": status, "status_detail": format!("d{i}") },
                "turnWrapUp": { "description": format!("r{i}") },
            });
            std::fs::write(dir.join(format!("local_s-{i}.json")), d.to_string()).unwrap();
        }
        std::fs::write(
            dir.join("local_bad.json"),
            r#"{"sessionId":"local_x y","scheduledTaskId":"routine-sweeper","createdAt":1}"#,
        )
        .unwrap();
        let mut cache = SessionCache::default();
        let out = routines_state(root.to_str().unwrap(), &["routine-sweeper"], &mut cache);
        let _ = std::fs::remove_dir_all(&root);
        assert_eq!(out.len(), 1);
        let s = &out[0];
        assert_eq!(s.name, "🧹 Sweeper");
        assert_eq!(s.runs.len(), RUNS_KEPT);
        assert_eq!(s.runs[0].id, "local_s-0");
        assert!(s.runs[0].attention && !s.runs[1].attention);
        assert_eq!(s.runs[0].summary.as_deref(), Some("r0"));
        assert_eq!(
            s.run_times.len(),
            RUNS_KEPT + 2,
            "invalid id ignored, all recent runs counted"
        );
        assert!(s.next_run.is_some());
    }

    #[test]
    fn names() {
        assert_eq!(display_name("Crew — 🧹 Sweeper"), "🧹 Sweeper");
        assert_eq!(display_name("Other"), "Other");
    }
}
