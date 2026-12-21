//! Report of a pawn: its final answer, copied character for character into the history of its
//! task, with the outcome that its last `outcome:` line gives. No model reads or rewrites it.
//!
//! A local pawn: `agent-run` reads its log at the end. A cloud pawn: the tick runs the `report`
//! argv of `harness-cloud` at the reading times of `pawn_report.read_at_min`, in a throwaway git
//! folder under `runs/`, until an answer carries an outcome.

use crate::collect::execute;
use crate::config::{expand_home, Config, Paths};
use crate::harness;
use crate::{agents, db, repos, AppError, Result};
use chrono::{DateTime, Utc};
use rusqlite::{params, Connection};
use std::collections::HashMap;

use std::process::{Command, Stdio};
use std::time::Duration;

/// Outcomes that a pawn writes on its `outcome:` line.
pub const OUTCOMES: [&str; 4] = ["pr", "blocked", "replan", "drop"];
/// Outcomes that send a task without a PR back to `proposed`.
const BACK_TO_PROPOSED: [&str; 3] = ["blocked", "replan", "drop"];
/// The text of a report event is cut at this length (characters).
pub const TEXT_MAX: usize = 4000;
/// Length of the `reason:` line kept (characters): the verdict of a pawn that opens no PR. The
/// reason goes in the report event before the answer, so a cut answer keeps it whole.
pub const REASON_MAX: usize = 2000;
/// Readings of cloud reports per tick: a tick stays short.
const READS_PER_TICK: usize = 2;
/// Timeout of the `report` argv.
const READ_TIMEOUT: Duration = Duration::from_secs(120);
/// Tool of the outage of a failed reading.
pub const OUTAGE: &str = "pawn-report";

/// The outcome line of an answer and the reason line that follows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outcome {
    pub kind: String,
    /// URL of `outcome: pr <URL>`.
    pub url: Option<String>,
    pub reason: String,
}

/// A line without its Markdown marks around: `**outcome:** drop` reads as `outcome: drop`.
pub fn bare(line: &str) -> String {
    line.trim()
        .trim_matches(|c| c == '`' || c == '*' || c == '_')
        .replace("**", "")
        .trim()
        .to_string()
}

/// The last line of `text` that starts with `outcome:`, and the first `reason:` line after it.
/// `None` without such a line or with an outcome outside `OUTCOMES`.
pub fn parse(text: &str) -> Option<Outcome> {
    let lines: Vec<String> = text.lines().map(bare).collect();
    let i = lines
        .iter()
        .rposition(|l| l.to_ascii_lowercase().starts_with("outcome:"))?;
    let value = lines[i]["outcome:".len()..].trim();
    let mut words = value.split_whitespace();
    let kind = words.next()?.to_ascii_lowercase();
    if !OUTCOMES.contains(&kind.as_str()) {
        return None;
    }
    let url = (kind == "pr")
        .then(|| {
            words
                .next()
                .map(|u| u.trim_matches(|c| c == '<' || c == '>').to_string())
        })
        .flatten();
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
    Some(Outcome { kind, url, reason })
}

/// What a report records: an outcome read in the answer, or the end of the readings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Final {
    Read(Outcome),
    /// Every reading answered `running`.
    Silent,
    /// The answer has no `outcome:` line.
    Unknown,
}

impl Final {
    fn name(&self) -> &str {
        match self {
            Final::Read(o) => &o.kind,
            Final::Silent => "silent",
            Final::Unknown => "unknown",
        }
    }
}

/// Creates the report row of a launch (once per launch). Returns its id.
pub fn open(conn: &mut Connection, task: i64, launch: i64, session: &str) -> Result<i64> {
    db::write(conn, |tx| {
        tx.execute(
            "INSERT OR IGNORE INTO pawn_reports (task_id, launch_id, session) VALUES (?1, ?2, ?3)",
            params![task, launch, session],
        )?;
        Ok(tx.query_row(
            "SELECT id FROM pawn_reports WHERE launch_id = ?1",
            [launch],
            |r| r.get(0),
        )?)
    })
}

/// Records the answer of a local pawn: its outcome, or `unknown` without an `outcome:` line.
pub fn record_answer(conn: &mut Connection, report: i64, text: &str) -> Result<()> {
    let result = match parse(text) {
        Some(o) => Final::Read(o),
        None => Final::Unknown,
    };
    record(conn, report, &result, text)
}

/// First `TEXT_MAX` characters of the answer.
fn cut(text: &str) -> String {
    match text.char_indices().nth(TEXT_MAX) {
        Some((i, _)) => text[..i].to_string(),
        None => text.to_string(),
    }
}

/// Body of the `report` event: the outcome and the reason, then the answer as printed.
fn body(result: &Final, text: &str) -> String {
    let mut out = format!("Pawn report: outcome {}.", result.name());
    match result {
        Final::Read(o) => {
            if let Some(u) = &o.url {
                out.push_str(&format!(" PR: {u}"));
            }
            if !o.reason.is_empty() {
                out.push_str(&format!("\nReason: {}", o.reason));
            }
        }
        Final::Silent => out.push_str("\nThe session printed no final answer."),
        Final::Unknown => out.push_str("\nThe answer has no outcome line."),
    }
    if !text.is_empty() {
        out.push_str("\n\n");
        out.push_str(&cut(text));
    }
    out
}

/// True when `url` is a PR of the repo of the task `t`.
pub(crate) fn same_repo(t: &db::Task, url: &str) -> bool {
    let reg = repos::get();
    match (reg.for_pr_url(url), reg.resolve(&t.repo)) {
        (Some((k, _)), Ok((key, _))) => k == key,
        _ => false,
    }
}

/// Writes the report of a launch, in one transaction: the `report` event, the outcome, the end
/// of the pawn lock, the return to `proposed` (blocked, replan, drop) or the link of the PR (pr),
/// and the `pawn-report` wake event. The author is the pawn (`pawn-<id>`). Asks no question and
/// launches nothing.
pub fn record(conn: &mut Connection, report: i64, result: &Final, text: &str) -> Result<()> {
    db::write(conn, |tx| {
        let task: i64 = tx.query_row(
            "SELECT task_id FROM pawn_reports WHERE id = ?1",
            [report],
            |r| r.get(0),
        )?;
        let t = db::get(tx, task)?
            .ok_or_else(|| AppError::not_found(format!("task not found: {task}")))?;
        let author = format!("{}-{task}", agents::Kind::Pawn.name());
        db::add_event(tx, task, "report", &body(result, text), &author, None, None)?;
        let event = tx.last_insert_rowid();
        db::touch(tx, task)?;
        tx.execute(
            "UPDATE pawn_reports SET outcome = ?1, event_id = ?2, reads = reads + 1, \
             last_read = ?3 WHERE id = ?4",
            params![result.name(), event, db::now(), report],
        )?;
        db::release_pawn_lock(tx, task)?;
        let at_work = ["ready", "in-progress"].contains(&t.state.as_str());
        if let Final::Read(o) = result {
            if BACK_TO_PROPOSED.contains(&o.kind.as_str()) && at_work {
                let mut f = db::Fields::default();
                f.set("state", "proposed");
                let mut note = format!("Pawn report: {}.", o.kind);
                if !o.reason.is_empty() {
                    note.push_str(&format!(" Reason: {}", o.reason));
                }
                db::update_fact(tx, &task.to_string(), f, &author, Some(&note))?;
            }
            if let Some(url) = o.url.as_deref().filter(|_| o.kind == "pr") {
                if t.pr_url.is_none() && same_repo(&t, url) {
                    let key = repos::pr_key(url).unwrap_or_else(|| url.to_string());
                    let note = format!("PR named by the pawn report: {key}");
                    crate::watch::link(tx, &t, &key, &author, &note)?;
                }
            }
        }
        crate::wakes::record(tx, "pawn-report", Some(task), None, &author)?;
        Ok(())
    })
}

/// A report of a cloud launch that waits for its reading.
#[derive(Debug, Clone)]
struct Due {
    id: i64,
    task: i64,
    session: String,
    launched: DateTime<Utc>,
    last_read: Option<DateTime<Utc>>,
}

fn parse_time(s: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(s)
        .ok()
        .map(|d| d.with_timezone(&Utc))
}

/// Reports without an outcome whose task has no PR.
fn waiting(conn: &Connection) -> Result<Vec<Due>> {
    let mut stmt = conn.prepare(
        "SELECT r.id, r.task_id, r.session, e.at, r.last_read FROM pawn_reports r \
         JOIN events e ON e.id = r.launch_id JOIN tasks t ON t.id = r.task_id \
         WHERE r.outcome IS NULL AND t.pr_url IS NULL ORDER BY e.at, r.id",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, i64>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, String>(3)?,
            r.get::<_, Option<String>>(4)?,
        ))
    })?;
    let mut out = Vec::new();
    for row in rows {
        let (id, task, session, at, last) = row?;
        let Some(launched) = parse_time(&at) else {
            continue;
        };
        out.push(Due {
            id,
            task,
            session,
            launched,
            last_read: last.as_deref().and_then(parse_time),
        });
    }
    Ok(out)
}

/// The reading time due at `now`, if any: the first item of `read_at_min` above the age of the
/// last reading, when the launch has reached it. A late tick runs one reading, not one per
/// missed time. Returns the time and true for the last one.
fn due_time(d: &Due, read_at: &[i64], now: DateTime<Utc>) -> Option<(i64, bool)> {
    let age = (now - d.launched).num_minutes();
    let last_age = d.last_read.map(|l| (l - d.launched).num_minutes());
    let next = *read_at.iter().find(|m| last_age.is_none_or(|a| **m > a))?;
    let last = *read_at.last()?;
    (age >= next).then_some((next, age >= last))
}

/// What a reading answered.
#[derive(Debug, PartialEq, Eq)]
enum Answer {
    Running,
    Text(String),
}

/// Runs the `report` argv for a session, in a throwaway folder that is deleted afterwards.
fn read_once(
    paths: &Paths,
    argv: &[String],
    values: &HashMap<&str, String>,
    t: &db::Task,
    session: &str,
) -> std::result::Result<Answer, String> {
    let (_, repo) = repos::get().resolve(&t.repo).map_err(|e| e.message)?;
    let (url, objects) = agents::clone_of(&expand_home(&repo.path))?;
    let clean: Vec<char> = session
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect();
    let sid8: String = clean[clean.len().saturating_sub(8)..].iter().collect();
    let dir = paths.runs().join(format!("report-{sid8}"));
    let result = agents::prepare_folder(&dir, &url, &objects).and_then(|()| {
        let argv: Vec<String> = argv.iter().map(|a| agents::render(a, values)).collect();
        let (program, args) = argv.split_first().ok_or("empty report argv")?;
        let program = harness::find_bin(
            program,
            "harness-cloud.report",
            &paths.root,
            std::env::var_os("PATH"),
        )
        .map_err(|e| e.message)?;
        let mut cmd = Command::new(program);
        cmd.args(args).current_dir(&dir).stdin(Stdio::null());
        let exec = execute(cmd, READ_TIMEOUT);
        if let Some(e) = exec.error {
            return Err(e);
        }
        if exec.code != Some(0) {
            let err = String::from_utf8_lossy(&exec.stderr);
            let last = err.lines().last().unwrap_or("").trim().to_string();
            return Err(format!(
                "report argv exited with code {}: {last}",
                exec.code.map(|c| c.to_string()).unwrap_or_default()
            ));
        }
        let text = String::from_utf8_lossy(&exec.stdout)
            .trim_end_matches(['\n', '\r'])
            .to_string();
        if text.trim().is_empty() {
            return Err("report argv printed nothing".into());
        }
        Ok(if text.trim() == "running" {
            Answer::Running
        } else {
            Answer::Text(text)
        })
    });
    let _ = std::fs::remove_dir_all(&dir);
    result
}

/// Notes a reading that recorded no report: the next reading time applies.
fn count_reading(conn: &mut Connection, report: i64, now: DateTime<Utc>) -> Result<()> {
    let at = now.format("%Y-%m-%dT%H:%M:%SZ").to_string();
    db::write(conn, |tx| {
        tx.execute(
            "UPDATE pawn_reports SET reads = reads + 1, last_read = ?1 WHERE id = ?2",
            params![at, report],
        )?;
        Ok(())
    })
}

/// Step 3 of the tick: reads the due reports of the cloud pawns, 2 at most. Without a `report`
/// argv, reads nothing. A failed reading opens the outage `pawn-report` and does not count.
pub fn read_due(
    paths: &Paths,
    cfg: &Config,
    conn: &mut Connection,
    author: &str,
    now: DateTime<Utc>,
    dry: bool,
) -> Result<(Vec<String>, bool)> {
    let mut lines = Vec::new();
    let Some(h) = harness::load_optional(paths)? else {
        return Ok((lines, false));
    };
    let Some(cloud) = h.cloud.as_ref() else {
        return Ok((lines, false));
    };
    let Some(argv) = cloud.report.as_ref().filter(|a| !a.is_empty()) else {
        return Ok((lines, false));
    };
    let read_at = &cfg.pawn_report.read_at_min;
    let mut failed = false;
    let mut done = 0;
    for d in waiting(conn)? {
        if done >= READS_PER_TICK {
            break;
        }
        let Some((minutes, last)) = due_time(&d, read_at, now) else {
            continue;
        };
        done += 1;
        if dry {
            lines.push(format!(
                "would read the report of task {} ({minutes} min)",
                d.task
            ));
            continue;
        }
        let Some(t) = db::get(conn, d.task)? else {
            continue;
        };
        let bin = harness::find_bin(
            cloud.bin_or(&h.harness),
            "harness-cloud.bin",
            &paths.root,
            std::env::var_os("PATH"),
        )
        .map(|p| p.display().to_string())
        .unwrap_or_else(|_| cloud.bin_or(&h.harness).to_string());
        let values: HashMap<&str, String> = [
            ("session", d.session.clone()),
            ("bin", bin),
            ("root", paths.root.display().to_string()),
        ]
        .into_iter()
        .collect();
        match read_once(paths, argv, &values, &t, &d.session) {
            Err(e) => {
                failed = true;
                let problem = format!("Reading of the report of task {} failed: {e}", d.task);
                db::report_outage(
                    conn,
                    OUTAGE,
                    &problem,
                    "Run the report argv of harness-cloud (local/harness.json) by hand on the \
                     session, fix the harness, then mark the outage fixed.",
                    author,
                )?;
                lines.push(format!("report failed: task {}: {e}", d.task));
            }
            Ok(answer) => {
                let _ = db::resolve_outage(conn, OUTAGE, author, "next reading complete");
                let result = match &answer {
                    Answer::Text(text) => parse(text).map(Final::Read),
                    Answer::Running => None,
                };
                let text = match &answer {
                    Answer::Text(t) => t.as_str(),
                    Answer::Running => "",
                };
                let result = match (result, last, &answer) {
                    (Some(r), _, _) => Some(r),
                    (None, true, Answer::Running) => Some(Final::Silent),
                    (None, true, Answer::Text(_)) => Some(Final::Unknown),
                    (None, false, _) => None,
                };
                match result {
                    Some(r) => {
                        record(conn, d.id, &r, text)?;
                        lines.push(format!(
                            "report of task {}: outcome {} ({minutes} min)",
                            d.task,
                            r.name()
                        ));
                    }
                    None => {
                        count_reading(conn, d.id, now)?;
                        lines.push(format!(
                            "report of task {}: still at work ({minutes} min)",
                            d.task
                        ));
                    }
                }
            }
        }
    }
    Ok((lines, failed))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// "Outcome after the report".
    #[test]
    fn the_last_outcome_line_and_its_reason() {
        let mut text = String::new();
        for i in 0..10 {
            text.push_str(&format!("Line {i} of the report, outcome: none here\n"));
        }
        text.push_str("outcome: drop\nreason: already fixed\n");
        assert_eq!(
            parse(&text),
            Some(Outcome {
                kind: "drop".into(),
                url: None,
                reason: "already fixed".into()
            })
        );
        let pr = parse("outcome: blocked\nreason: x\n\n**outcome:** pr https://github.com/acme/app/pull/123\nreason: done").unwrap();
        assert_eq!(pr.kind, "pr");
        assert_eq!(
            pr.url.as_deref(),
            Some("https://github.com/acme/app/pull/123")
        );
        assert_eq!(parse("no outcome line"), None);
        assert_eq!(parse("outcome: maybe"), None, "outside the four outcomes");
        // Spec `pawn-report` "Long reason": 2,500 characters, the first 2,000 kept.
        let long = format!("outcome: replan\nreason: {}", "x".repeat(2500));
        assert_eq!(parse(&long).unwrap().reason.len(), REASON_MAX);
        assert_eq!(REASON_MAX, 2000);
    }

    fn due(launched: &str, last: Option<&str>) -> Due {
        Due {
            id: 1,
            task: 40,
            session: "session_X".into(),
            launched: parse_time(launched).unwrap(),
            last_read: last.and_then(parse_time),
        }
    }

    /// "No PR after thirty minutes", "Tick stopped during a reading time", "Default reading
    /// times" (last time).
    #[test]
    fn reading_times() {
        let r = [30, 90, 180, 360, 720];
        let at = |s: &str| parse_time(s).unwrap();
        let d = due("2026-12-07T10:00:00Z", None);
        assert_eq!(due_time(&d, &r, at("2026-12-07T10:29:00Z")), None);
        assert_eq!(
            due_time(&d, &r, at("2026-12-07T10:31:00Z")),
            Some((30, false))
        );
        let read = due("2026-12-07T10:00:00Z", Some("2026-12-07T10:31:00Z"));
        assert_eq!(due_time(&read, &r, at("2026-12-07T11:20:00Z")), None);
        assert_eq!(
            due_time(&read, &r, at("2026-12-07T13:20:00Z")),
            Some((90, false)),
            "one reading at 200 minutes, not two"
        );
        let late = due("2026-12-07T10:00:00Z", Some("2026-12-07T13:20:00Z"));
        assert_eq!(due_time(&late, &r, at("2026-12-07T14:00:00Z")), None);
        let end = due("2026-12-07T10:00:00Z", Some("2026-12-07T16:00:00Z"));
        assert_eq!(
            due_time(&end, &r, at("2026-12-07T22:00:00Z")),
            Some((720, true))
        );
    }

    fn task(c: &mut Connection, fp: &str, parent: Option<i64>) -> i64 {
        let mut f = db::Fields::default();
        f.set("fingerprint", fp);
        f.set("title", "t");
        f.set("complexity", "easy");
        match parent {
            Some(p) => f.set_int("parent_id", p),
            None => f.set("agent", "sentinel"),
        }
        f.set("state", "ready");
        let id = db::add_task(c, f, "cli").ok().unwrap();
        let mut s = db::Fields::default();
        s.set("state", "in-progress");
        db::engine_update(c, &id.to_string(), s, "admiral", None).unwrap();
        id
    }

    /// A launch of a pawn on `task`: its event, its lock, its report row.
    fn launch(c: &mut Connection, task: i64) -> i64 {
        let launch = db::write(c, |tx| {
            db::add_event(tx, task, "pawn", "Agent launched", "admiral", None, None)?;
            Ok(tx.last_insert_rowid())
        })
        .unwrap();
        let note = format!("{}abc", db::PAWN_LOCK_NOTE);
        db::take_lock(c, &task.to_string(), 780, &note, "admiral")
            .unwrap()
            .unwrap();
        open(c, task, launch, "session_X").unwrap()
    }

    fn last(c: &Connection, task: i64, kind: &str) -> String {
        db::events_of(c, task)
            .unwrap()
            .into_iter()
            .rev()
            .find(|e| e.kind == kind)
            .map(|e| e.body)
            .unwrap_or_default()
    }

    fn outcome(c: &Connection, report: i64) -> Option<String> {
        c.query_row(
            "SELECT outcome FROM pawn_reports WHERE id = ?1",
            [report],
            |r| r.get(0),
        )
        .unwrap()
    }

    /// "Task already fixed", and the end of the lock.
    #[test]
    fn a_drop_sends_the_task_back_to_proposed() {
        let mut c = db::memory();
        let t = task(&mut c, "a:1", None);
        let r = launch(&mut c, t);
        let text = "Done: nothing.\noutcome: drop\nreason: already fixed by another PR";
        record_answer(&mut c, r, text).unwrap();
        let task = db::get(&c, t).unwrap().unwrap();
        assert_eq!(task.state, "proposed");
        let st = last(&c, t, "state");
        assert!(
            st.contains("drop") && st.contains("already fixed by another PR"),
            "{st}"
        );
        assert!(last(&c, t, "report").ends_with(text), "exact copy");
        assert_eq!(outcome(&c, r).as_deref(), Some("drop"));
        assert!(
            db::locks(&c).unwrap().is_empty(),
            "lock of the pawn removed"
        );
        assert!(db::questions(&c, &["open".to_string()], None)
            .unwrap()
            .is_empty());
        let report = db::events_of(&c, t)
            .unwrap()
            .into_iter()
            .find(|e| e.kind == "report")
            .unwrap();
        assert_eq!(report.author, format!("pawn-{t}"));
    }

    /// "Subtask of an epic": the skipper is woken.
    #[test]
    fn a_replan_of_a_subtask_wakes_its_skipper() {
        let mut c = db::memory();
        let e = db::add_auto_epic(&mut c, "E", "cli");
        let mut f = db::Fields::default();
        f.set("state", "ready");
        db::update_task(&mut c, &e.to_string(), f, "cli", None).unwrap();
        let k = task(&mut c, "k:1", Some(e));
        let r = launch(&mut c, k);
        record_answer(&mut c, r, "outcome: replan\nreason: the plan is wrong").unwrap();
        assert_eq!(db::get(&c, k).unwrap().unwrap().state, "proposed");
        let skipper = format!("skipper-{e}");
        let kinds: Vec<String> = crate::wakes::pending(&c)
            .unwrap()
            .into_iter()
            .filter(|w| w.agent == skipper)
            .map(|w| w.kind)
            .collect();
        assert!(kinds.contains(&"pawn-report".to_string()), "{kinds:?}");
    }

    /// "Pawn ignored the branch suffix", "URL outside the registry", "Local pawn" without an
    /// outcome line.
    #[test]
    fn a_pr_named_by_the_report_is_linked_in_its_repo_only() {
        let mut c = db::memory();
        let t = task(&mut c, "a:1", None);
        let r = launch(&mut c, t);
        let url = "https://github.com/acme/app/pull/123";
        record_answer(&mut c, r, &format!("outcome: pr {url}\nreason: done")).unwrap();
        let task = db::get(&c, t).unwrap().unwrap();
        assert_eq!(
            (task.state.as_str(), task.pr_url.as_deref()),
            ("in-review", Some(url))
        );

        let t2 = self::task(&mut c, "a:2", None);
        let r2 = launch(&mut c, t2);
        record_answer(
            &mut c,
            r2,
            "outcome: pr https://github.com/other/repo/pull/9",
        )
        .unwrap();
        let task = db::get(&c, t2).unwrap().unwrap();
        assert_eq!((task.state.as_str(), task.pr_url), ("in-progress", None));
        assert_eq!(outcome(&c, r2).as_deref(), Some("pr"));

        let t3 = self::task(&mut c, "a:3", None);
        let r3 = launch(&mut c, t3);
        record_answer(&mut c, r3, "fake claude done").unwrap();
        assert_eq!(outcome(&c, r3).as_deref(), Some("unknown"));
        assert_eq!(db::get(&c, t3).unwrap().unwrap().state, "in-progress");
    }

    #[test]
    fn silent_and_unknown_keep_the_state() {
        let mut c = db::memory();
        let t = task(&mut c, "a:1", None);
        let r = launch(&mut c, t);
        record(&mut c, r, &Final::Silent, "").unwrap();
        assert_eq!(db::get(&c, t).unwrap().unwrap().state, "in-progress");
        assert!(last(&c, t, "report").starts_with("Pawn report: outcome silent."));
        assert!(db::locks(&c).unwrap().is_empty());
    }

    #[test]
    fn report_body_keeps_the_text_and_cuts_it() {
        let text = "## Done\n- a `x` <script>alert(1)</script>\nhttps://example.test/a\n";
        let b = body(
            &Final::Read(Outcome {
                kind: "drop".into(),
                url: None,
                reason: "already fixed".into(),
            }),
            text,
        );
        assert!(b.starts_with("Pawn report: outcome drop.\nReason: already fixed\n\n"));
        assert!(b.ends_with(text), "exact copy");
        let long = "ü".repeat(TEXT_MAX + 10);
        assert_eq!(
            body(&Final::Unknown, &long)
                .split("\n\n")
                .nth(1)
                .unwrap()
                .chars()
                .count(),
            TEXT_MAX
        );
    }

    /// An answer of 5,000 characters is cut, and its long reason stays whole in the event.
    #[test]
    fn a_long_reason_stays_whole_when_the_answer_is_cut() {
        let reason = format!("found {}", "r".repeat(1500));
        let answer = format!(
            "{}\noutcome: replan\nreason: {reason}\n",
            "a".repeat(5000 - reason.len() - 26)
        );
        assert_eq!(answer.chars().count(), 5000);
        let o = parse(&answer).unwrap();
        assert_eq!(o.reason, reason);
        let b = body(&Final::Read(o), &answer);
        assert!(
            b.contains(&format!("\nReason: {reason}\n\n")),
            "the reason whole"
        );
        assert!(!b.ends_with(&format!("{reason}\n")), "the answer is cut");
    }
}
