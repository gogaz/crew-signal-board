//! Text rendering of a task, for `csb show`, `csb list` and the prompts.

use crate::db::{self, Event, Outage, Task, Todo};

/// A full task with its history, as readable text.
pub fn task_text(t: &Task, events: &[Event]) -> String {
    let mut out = vec![fields_text(t), "\n## History".into()];
    for e in events {
        out.push(format!(
            "\n--- {} · {} · {}\n{}",
            e.at, e.kind, e.author, e.body
        ));
    }
    out.join("\n")
}

/// Length of the first line of an event in the short view.
const FIRST_LINE_MAX: usize = 160;

/// First non-empty line of a body, cut at `FIRST_LINE_MAX` characters with `…`.
fn first_line(body: &str) -> String {
    let line = body
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("");
    if line.chars().count() > FIRST_LINE_MAX {
        let cut: String = line.chars().take(FIRST_LINE_MAX - 1).collect();
        format!("{cut}…")
    } else {
        line.to_string()
    }
}

/// The short view of a task (`csb show --brief`): the fields in full, then one line per event, the
/// most recent first. An event of `db::full_in_brief` keeps its full body under its line.
pub fn brief_text(t: &Task, events: &[Event], since: Option<&str>) -> String {
    let mut out = vec![fields_text(t), format!("\n## History ({})", events.len())];
    let mut after_body = false;
    for e in events.iter().rev() {
        let head = format!("#{} · {} · {} · {}", e.id, e.at, e.kind, e.author);
        if db::full_in_brief(e, since) {
            out.push(format!("\n{head}\n{}", e.body));
            after_body = true;
        } else {
            let gap = if after_body { "\n" } else { "" };
            out.push(format!("{gap}{head} · {}", first_line(&e.body)));
            after_body = false;
        }
    }
    out.join("\n")
}

/// The signals linked to a task in its short view: one line per signal, with its fingerprint, its
/// strength and its days seen out of its window.
pub fn linked_signals_text(list: &[crate::signals::SignalView]) -> String {
    let mut out = vec![format!("\n## Signals ({})", list.len())];
    for v in list {
        out.push(format!(
            "- {} · strength {} · seen {}/{} days · {}",
            v.signal.fingerprint, v.strength, v.seen, v.thresholds.window_days, v.state
        ));
    }
    out.join("\n")
}

/// The same signals in JSON: fingerprint, strength, days seen, window and state.
pub fn linked_signals_json(list: &[crate::signals::SignalView]) -> serde_json::Value {
    list.iter()
        .map(|v| {
            serde_json::json!({ "fingerprint": v.signal.fingerprint, "strength": v.strength,
                "seen": v.seen, "window": v.thresholds.window_days, "state": v.state })
        })
        .collect()
}

/// The events of the short view in JSON, the most recent first: `first_line` and `full` on each,
/// `body` only on a full event. `csb event get <id>` reads the rest.
pub fn brief_events_json(events: &[Event], since: Option<&str>) -> serde_json::Value {
    events
        .iter()
        .rev()
        .map(|e| {
            let full = db::full_in_brief(e, since);
            let mut v = serde_json::json!({ "id": e.id, "task_id": e.task_id, "at": e.at,
                "author": e.author, "kind": e.kind, "first_line": first_line(&e.body), "full": full });
            if full {
                v["body"] = e.body.clone().into();
            }
            v
        })
        .collect()
}

/// The open questions of a task, for `csb show`: one line per question, then its detail unless
/// `brief`.
pub fn questions_text(list: &[db::Question], brief: bool) -> String {
    let mut out = vec![format!("\n## Open questions ({})", list.len())];
    for q in list {
        out.push(format!("question {} · {} · {}", q.id, q.author, q.question));
        if !brief && !q.detail.is_empty() {
            out.push(format!("{}\n", q.detail));
        }
    }
    out.join("\n")
}

/// The open questions of a task in JSON; the short view leaves the detail out.
pub fn questions_json(list: &[db::Question], brief: bool) -> serde_json::Value {
    list.iter()
        .map(|q| {
            let mut v = serde_json::to_value(q).unwrap_or_default();
            if brief {
                if let Some(o) = v.as_object_mut() {
                    o.remove("detail");
                }
            }
            v
        })
        .collect()
}

/// One event in full, for `csb event get`: its head, its body, then the old value of each field of
/// an `edit` event.
pub fn event_text(e: &Event) -> String {
    let mut out = vec![
        format!("Event #{} of task #{}", e.id, e.task_id),
        format!("{} · {} · {}", e.at, e.kind, e.author),
    ];
    if let Some(r) = &e.source_ref {
        out.push(format!("Reference: {r}"));
    }
    out.push(String::new());
    out.push(e.body.clone());
    if let Some(serde_json::Value::Object(before)) = &e.before {
        for (col, label) in db::TRACED {
            if let Some(v) = before.get(col) {
                let old = v
                    .as_str()
                    .map(str::to_string)
                    .unwrap_or_else(|| v.to_string());
                let old = if old.is_empty() {
                    "(empty)".to_string()
                } else {
                    old
                };
                out.push(format!("\n## Before: {label}\n{old}"));
            }
        }
    }
    out.join("\n")
}

/// The head and the fields of a task, without its history.
fn fields_text(t: &Task) -> String {
    let mut out = vec![
        format!("#{} {}", t.id, t.title),
        format!(
            "state {}{} · agent {} · {} {} {}",
            t.state,
            if t.investigation {
                " (investigation)"
            } else {
                ""
            },
            t.agent,
            t.complexity,
            t.complexity_icon,
            t.complexity_reason
        )
        .trim_end()
        .to_string(),
    ];
    if t.is_manual() {
        out.push(format!("skipper mode: {}", t.skipper_mode));
    }
    if let Some(at) = &t.closing_at {
        out.push(format!("closing: asked {at}"));
    }
    let repo = crate::repos::get().label(&t.repo).unwrap_or_default();
    let meta = [
        ("Repo", repo.as_str()),
        ("PR", t.pr_url.as_deref().unwrap_or("")),
        ("GitHub issue", t.gh_issue.as_deref().unwrap_or("")),
        ("Refusal reason", &t.closed_reason),
        ("Created", &t.created_at),
        ("Updated", &t.updated_at),
    ];
    for (label, v) in meta {
        if !v.is_empty() {
            out.push(format!("{label}: {v}"));
        }
    }
    let sections = [
        ("Summary", &t.summary),
        ("Status", &t.status),
        ("Fingerprint", &t.fingerprint),
        ("Source", &t.source),
        ("Facts", &t.facts),
        ("Expected", &t.expected),
        ("Limits", &t.limits),
        ("Out of scope", &t.out_of_scope),
        ("Ranking", &t.ranking),
        ("Follow-up", &t.follow_up),
    ];
    for (label, v) in sections {
        if !v.is_empty() {
            out.push(format!("\n## {label}\n{v}"));
        }
    }
    out.join("\n")
}

/// The mission of an epic subtask, for the pawn: the work fields and the dated notes
/// of the operator, without agent, fingerprint, authors or other events, so that the pawn sees neither the epic, nor the
/// skipper, nor the board.
pub fn mission_text(t: &Task, events: &[Event]) -> String {
    let mut out = vec![t.title.clone()];
    if let Some(pr) = &t.pr_url {
        out.push(format!("PR: {pr}"));
    }
    let sections = [
        ("Summary", &t.summary),
        ("Status", &t.status),
        ("Source", &t.source),
        ("Facts", &t.facts),
        ("Expected", &t.expected),
        ("Limits", &t.limits),
        ("Out of scope", &t.out_of_scope),
    ];
    for (label, v) in sections {
        if !v.is_empty() {
            out.push(format!("\n## {label}\n{v}"));
        }
    }
    let notes: Vec<&Event> = events
        .iter()
        .filter(|e| e.kind == "note" && db::skipper_epic(&e.author).is_none())
        .collect();
    if !notes.is_empty() {
        out.push("\n## Notes".into());
        for e in notes {
            out.push(format!("\n--- {}\n{}", e.at, e.body));
        }
    }
    out.join("\n")
}

/// The earlier try of a follow-up task: its title, its outcome with the date, and its PR. `with_id`
/// adds the id of the task (`csb show`); the mission of a pawn leaves it out.
pub fn earlier_try_text(e: &db::EarlierTry, with_id: bool) -> String {
    let id = if with_id {
        format!("task #{}: ", e.id)
    } else {
        String::new()
    };
    let day = e.at.get(..10).unwrap_or(&e.at);
    let mut out = vec![
        "\n## Earlier try".to_string(),
        format!("This task follows an earlier try: {id}{}", e.title),
        format!("Outcome: {} on {day}", e.state),
    ];
    if let Some(pr) = &e.pr_url {
        out.push(format!("PR: {pr}"));
    }
    out.join("\n")
}

/// An epic and its subtasks (open and closed), for `csb show`.
pub fn epic_children_text(children: &[Task]) -> String {
    let mut out = vec![format!("\n## Subtasks ({})", children.len())];
    for c in children {
        let pr = c.pr_url.as_deref().unwrap_or("-");
        out.push(format!("#{}\t{}\t{pr}\t{}", c.id, c.state, c.title));
    }
    out.join("\n")
}

/// An open outage as readable text, for the `outage.md` prompt.
pub fn outage_text(o: &Outage) -> String {
    [
        format!("Outage #{}: {}", o.id, o.tool),
        format!("Problem: {}", o.problem),
        format!("Proposed action: {}", o.action),
        format!("Reporters: {} ({} reports)", o.reporters, o.reports),
        format!("First report: {}", o.first_seen),
        format!("Last report: {}", o.last_seen),
    ]
    .join("\n")
}

/// A to-do as readable text, for `csb todo show`: its head, its body, then its result.
pub fn todo_text(t: &Todo) -> String {
    let on = match (t.task_id, &t.ref_url) {
        (Some(id), _) => format!("task {id}"),
        (None, Some(u)) => u.clone(),
        (None, None) => "no task".into(),
    };
    let mut out = vec![
        format!("To do #{}: {}", t.id, t.title),
        format!(
            "{} · {} · {on} · by {} · {}",
            t.kind, t.state, t.author, t.created_at
        ),
    ];
    if !t.target.is_empty() {
        out.push(format!("To: {}", t.target));
    }
    if t.wants_result {
        out.push("Expects a result.".into());
    }
    out.push(String::new());
    out.push(t.body.clone());
    if let (Some(by), Some(at)) = (&t.closed_by, &t.closed_at) {
        out.push(String::new());
        out.push(format!("{} by {by} on {at}", t.state));
        if !t.result.is_empty() {
            let label = if t.state == "done" { "Result" } else { "Note" };
            out.push(format!("{label}:\n{}", t.result));
        }
    }
    out.join("\n")
}

/// Annotation of a signal or a family for `signal show`: the current text and the number of
/// versions; `all`: every version with its author and date. Empty without any version.
pub fn annotation_text(
    current: Option<&crate::signals::Annotation>,
    versions: &[crate::signals::Annotation],
    all: bool,
) -> String {
    if versions.is_empty() {
        return String::new();
    }
    let mut out = match current {
        Some(a) => format!(
            "annotation ({} version(s), {} · {}):\n{}\n",
            versions.len(),
            a.at,
            a.author,
            a.body
        ),
        None => format!("annotation: cleared ({} version(s))\n", versions.len()),
    };
    if all {
        for a in versions {
            let body = if a.body.is_empty() {
                "(cleared)"
            } else {
                &a.body
            };
            out.push_str(&format!("\n--- {} · {}\n{body}\n", a.at, a.author));
        }
    }
    out
}

/// Mark of a memory entry: stale, or its expiry.
fn memory_mark(e: &crate::memory::Entry) -> String {
    match (&e.expires_at, e.stale, e.expired) {
        (_, true, _) => "stale".into(),
        (Some(x), _, true) => format!("expired {x}"),
        (Some(x), _, false) => format!("expires {x}"),
        (None, false, _) => "-".into(),
    }
}

/// One line per memory entry: agent, key, date, mark, first line of the text.
pub fn memory_list_text(list: &[crate::memory::Entry]) -> String {
    list.iter()
        .map(|e| {
            format!(
                "{}\t{}\t{}\t{}\t{}\n",
                e.agent,
                e.key,
                e.at,
                memory_mark(e),
                first_line(&e.body)
            )
        })
        .collect()
}

/// Every version of a memory entry, the most recent first.
pub fn memory_history_text(list: &[crate::memory::Entry]) -> String {
    list.iter()
        .map(|e| {
            let body = if e.body.is_empty() {
                "(removed)"
            } else {
                &e.body
            };
            format!("--- {} · {} · {}\n{body}\n", e.at, e.author, memory_mark(e))
        })
        .collect()
}

fn pr_number(url: &str) -> Option<&str> {
    let n = url.split("/pull/").nth(1)?;
    let end = n.find(|c: char| !c.is_ascii_digit()).unwrap_or(n.len());
    (end > 0).then(|| &n[..end])
}

fn pad(s: &str, width: usize) -> String {
    let n = s.chars().count();
    format!("{s}{}", " ".repeat(width.saturating_sub(n)))
}

/// Aligned table for `csb list`.
/// One line per event: date, task, author, kind, first line of the body.
pub fn events_table(rows: &[crate::db::EventRow]) -> String {
    let mut out = String::new();
    for r in rows {
        let e = &r.event;
        let first: String = e
            .body
            .lines()
            .next()
            .unwrap_or("")
            .chars()
            .take(90)
            .collect();
        out.push_str(&format!(
            "{}  #{:<4}  {}  {}  {first}\n",
            e.at,
            e.task_id,
            pad(&e.author, 11),
            pad(&e.kind, 9)
        ));
    }
    out
}

pub fn list_table(tasks: &[Task]) -> String {
    let mut out = format!(
        "{:>4}  {}  {}  {}  {}  title\n",
        "id",
        pad("state", 11),
        pad("agent", 11),
        pad("cx", 9),
        pad("pr", 7)
    );
    for t in tasks {
        let pr = match t.pr_url.as_deref() {
            Some(u) => pr_number(u)
                .map(|n| format!("#{n}"))
                .unwrap_or_else(|| "link".into()),
            None => "-".into(),
        };
        let state = format!("{}{}", t.state, if t.investigation { "*" } else { "" });
        let title: String = t.title.chars().take(90).collect();
        let title = match crate::repos::get().label(&t.repo) {
            Some(l) => format!("[{l}] {title}"),
            None => title,
        };
        out.push_str(&format!(
            "{:>4}  {}  {}  {}  {}  {title}\n",
            t.id,
            pad(&state, 11),
            pad(&t.agent, 11),
            pad(&t.complexity, 9),
            pad(&pr, 7)
        ));
    }
    if tasks.iter().any(|t| t.investigation) {
        out.push_str("(* investigation)\n");
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn pr_number() {
        assert_eq!(
            super::pr_number("https://github.com/o/r/pull/123/files"),
            Some("123")
        );
        assert_eq!(super::pr_number("https://example.com"), None);
    }
}
