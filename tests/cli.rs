//! CLI of the agents: creation, duplicate, search, update, history, concurrency, migration.

mod common;
use common::{wait_until, Root};
use serde_json::json;

#[test]
fn add_find_duplicate() {
    let r = Root::new("dup");
    let id = r.add("sentry:A-1");
    assert_eq!(id, 1);
    let out = r.run(&[
        "add",
        "--fingerprint",
        "sentry:A-1",
        "--title",
        "x",
        "--agent",
        "sentinel",
        "--complexity",
        "easy",
    ]);
    assert_eq!(out.status.code(), Some(3));
    assert!(String::from_utf8_lossy(&out.stdout).starts_with("1\tproposed\t"));
    assert_eq!(r.ok(&["find", "sentry:A-1"]).split('\t').next(), Some("1"));
    assert_eq!(r.run(&["find", "sentry:absent"]).status.code(), Some(1));
    let absent = r.run(&["find", "sentry:absent", "--json"]);
    assert_eq!(String::from_utf8_lossy(&absent.stdout).trim(), "null");
    assert_eq!(
        r.run(&["find", "sentry:absent", "--json"]).status.code(),
        Some(1)
    );
}

#[test]
fn validation_codes() {
    let r = Root::new("val");
    let not_easy = r.run(&[
        "add",
        "--fingerprint",
        "e:1",
        "--title",
        "x",
        "--agent",
        "sentinel",
    ]);
    assert_eq!(not_easy.status.code(), Some(2), "not-easy without an icon");
    let bad_agent = r.run(&[
        "add",
        "--fingerprint",
        "e:1",
        "--title",
        "x",
        "--agent",
        "nope",
    ]);
    assert_eq!(bad_agent.status.code(), Some(2));
    r.add("e:1");
    let bad_pr = r.run(&["update", "1", "--pr", "javascript:alert(1)"]);
    assert_eq!(bad_pr.status.code(), Some(2));
    assert_eq!(
        r.run(&["update", "1"]).status.code(),
        Some(2),
        "nothing to change"
    );
    assert_eq!(
        r.run(&["update", "99", "--status", "x"]).status.code(),
        Some(1)
    );
}

#[test]
fn todo_cycle_from_the_cli() {
    use std::io::Write;
    let r = Root::new("todo");
    r.add("a:1");
    let out = |author: &str, args: &[&str], input: &str| {
        let mut child = r
            .cmd_as(author)
            .args(args)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(input.as_bytes())
            .unwrap();
        child.wait_with_output().unwrap()
    };
    let msg = r.dir.join("msg.md");
    std::fs::write(&msg, "Hello team,\n\nplease review PR 17.\n").unwrap();
    let body = format!("@{}", msg.display());
    let send = [
        "todo",
        "add",
        "1",
        "--kind",
        "send",
        "--title",
        "Review request for PR 17",
        "--to",
        "#reviews",
        "--body",
        &body,
    ];
    let o = out("skipper-1", &send, "");
    assert_eq!(
        o.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&o.stderr)
    );
    let id = String::from_utf8(o.stdout).unwrap().trim().to_string();
    let again = out("skipper-1", &send, "");
    assert_eq!(again.status.code(), Some(3), "open duplicate");
    assert_eq!(String::from_utf8_lossy(&again.stdout).trim(), id);

    let kind = out(
        "skipper-1",
        &[
            "todo", "add", "1", "--kind", "review", "--title", "T", "--body", "b",
        ],
        "",
    );
    assert_eq!(kind.status.code(), Some(2));
    let err = String::from_utf8_lossy(&kind.stderr);
    assert!(
        err.contains("'review'") && err.contains("send, do"),
        "{err}"
    );
    let state = out("cli", &["todo", "list", "--state", "closed"], "");
    assert_eq!(state.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&state.stderr).contains("open, done, dropped, all"));

    let steps = "Run:\n\n```\nmake bench\n```\n";
    let o = out(
        "skipper-1",
        &[
            "todo",
            "add",
            "1",
            "--kind",
            "do",
            "--title",
            "Run the evaluation",
            "--body",
            "@-",
            "--result",
        ],
        steps,
    );
    assert_eq!(
        o.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&o.stderr)
    );
    let run = String::from_utf8(o.stdout).unwrap().trim().to_string();

    let list = r.json(&["todo", "list", "--json"]);
    assert_eq!(list.as_array().unwrap().len(), 2);
    assert_eq!(list[0]["body"], "Hello team,\n\nplease review PR 17.");
    assert_eq!(list[0]["target"], "#reviews");
    assert_eq!(list[1]["body"], "Run:\n\n```\nmake bench\n```");
    assert_eq!(list[1]["wants_result"], true);
    let line = r.ok(&["todo", "list", "--task", "a:1"]);
    assert!(
        line.starts_with(&format!(
            "{id}\topen\tsend\tskipper-1\t1\tReview request for PR 17"
        )),
        "{line}"
    );

    let done = out("skipper-1", &["todo", "done", &run], "");
    assert_eq!(done.status.code(), Some(2), "an agent does not mark done");
    let o = out(
        "cli",
        &["todo", "done", &run, "--result", "@-"],
        "bench: 71 → 74\n",
    );
    assert_eq!(
        o.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&o.stderr)
    );
    let shown = r.json(&["todo", "show", &run, "--json"]);
    assert_eq!(shown["state"], "done");
    assert_eq!(shown["result"], "bench: 71 → 74");
    assert_eq!(shown["closed_by"], "cli");
    assert!(shown["closed_at"].is_string());
    let text = r.ok(&["todo", "show", &run]);
    assert!(
        text.contains("make bench") && text.contains("Result:\nbench: 71"),
        "{text}"
    );

    let q = out(
        "skipper-1",
        &["ask", "1", "--question", "Sent?", "--todo", &run],
        "",
    );
    assert_eq!(q.status.code(), Some(2), "to-do not open");
    let q = out(
        "skipper-1",
        &["ask", "1", "--question", "Sent?", "--todo", "99"],
        "",
    );
    assert_eq!(q.status.code(), Some(1), "unknown to-do");
    let q = r.ok_as(
        "skipper-1",
        &["ask", "1", "--question", "Sent?", "--todo", &id],
    );
    let qs = r.json(&["questions", "--json"]);
    assert_eq!(qs[0]["id"].to_string(), q.trim());
    assert_eq!(qs[0]["todo_id"].to_string(), id);

    let other = out("sentinel", &["todo", "drop", &id], "");
    assert_eq!(other.status.code(), Some(2), "another agent does not drop");
    r.ok_as(
        "skipper-1",
        &["todo", "drop", &id, "--note", "sent by another team"],
    );
    assert_eq!(
        out("cli", &["todo", "drop", &id], "").status.code(),
        Some(2),
        "not open"
    );
    assert_eq!(
        out("cli", &["todo", "show", "99"], "").status.code(),
        Some(1)
    );
    assert!(r
        .json(&["todo", "list", "--json"])
        .as_array()
        .unwrap()
        .is_empty());
    let all = r.json(&["todo", "list", "--state", "all", "--json"]);
    let states: Vec<&str> = all
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["state"].as_str().unwrap())
        .collect();
    assert_eq!(states, ["dropped", "done"]);
    let events: Vec<String> = r.json(&["show", "1", "--json"])["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["kind"] == "todo")
        .map(|e| e["body"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(
        events,
        [
            format!("To do {run} done: Run the evaluation\n\nResult:\nbench: 71 → 74"),
            format!("To do {id} dropped: Review request for PR 17\n\nNote:\nsent by another team"),
        ]
    );
    let reserved = out(
        "skipper-1",
        &["event", "1", "--kind", "todo", "--body", "x"],
        "",
    );
    assert_eq!(
        reserved.status.code(),
        Some(2),
        "kind todo written by the engine only"
    );
}

#[test]
fn todo_without_a_task_needs_no_task() {
    let r = Root::new("todo-alone");
    r.add("a:1");
    let run = |args: &[&str]| r.cmd_as("cli").args(args).output().unwrap();
    let base = [
        "todo",
        "add",
        "--kind",
        "do",
        "--title",
        "Clean",
        "--body",
        "git status",
    ];
    let bare = run(&base);
    assert_eq!(bare.status.code(), Some(2));
    let err = String::from_utf8_lossy(&bare.stderr);
    assert!(err.contains("--no-task"), "{err}");
    for extra in [
        &["--no-task", "1"][..],
        &["--no-task", "--ref", "https://example.com/x"][..],
    ] {
        let o = run(&[&base[..], extra].concat());
        assert_eq!(o.status.code(), Some(2), "{extra:?}");
    }
    assert_eq!(
        r.json(&["todo", "list", "--state", "all", "--json"]),
        serde_json::json!([])
    );
    let o = run(&[&base[..], &["--no-task"]].concat());
    assert_eq!(
        o.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&o.stderr)
    );
    let id = String::from_utf8(o.stdout).unwrap().trim().to_string();
    let again = run(&[&base[..], &["--no-task"]].concat());
    assert_eq!(again.status.code(), Some(3), "open duplicate");
    let list = r.json(&["todo", "list", "--json"]);
    assert_eq!(list[0]["id"].to_string(), id);
    assert!(
        list[0]["task_id"].is_null() && list[0]["ref"].is_null(),
        "{list}"
    );
    assert!(r.ok(&["todo", "list"]).contains("Clean"));
    assert!(r.ok(&["todo", "show", &id]).contains("no task"));
    r.ok_as("cli", &["todo", "done", &id, "--result", "cleaned"]);
    let shown = r.json(&["todo", "show", &id, "--json"]);
    assert_eq!(
        (shown["state"].as_str(), shown["result"].as_str()),
        (Some("done"), Some("cleaned"))
    );
}

#[test]
fn event_edit_person_notes_only() {
    let r = Root::new("edit");
    r.add("a:1");
    r.ok_as("board", &["event", "1", "--body", "before"]);
    r.ok_as("reviewer", &["event", "1", "--body", "review"]);
    let ev = r.json(&["show", "1", "--json"])["events"].clone();
    let (note, other) = (ev[1]["id"].to_string(), ev[2]["id"].to_string());
    let code = |author: &str, args: &[&str]| {
        r.cmd_as(author)
            .args(args)
            .stdin(std::process::Stdio::null())
            .output()
            .unwrap()
            .status
            .code()
    };
    assert_eq!(
        r.ok_as("cli", &["event-edit", &note, "--body", "after"])
            .trim(),
        format!("1: note {note} edited")
    );
    assert_eq!(
        code("reviewer", &["event-edit", &note, "--body", "x"]),
        Some(2)
    );
    assert_eq!(code("test", &["event-edit", &note, "--body", "x"]), Some(2));
    assert_eq!(code("cli", &["event-edit", &other, "--body", "x"]), Some(2));
    assert_eq!(code("cli", &["event-edit", "999", "--body", "x"]), Some(1));
    assert_eq!(code("cli", &["event-edit", &note, "--body", " "]), Some(2));
    let ev = r.json(&["show", "1", "--json"])["events"].clone();
    assert_eq!(
        (ev[1]["body"].as_str(), ev[2]["body"].as_str()),
        (Some("after"), Some("review"))
    );
}

#[test]
fn update_event_show() {
    let r = Root::new("upd");
    r.add("flaky:spec/a_spec.rb");
    let go = r.ok_as(
        "cli",
        &[
            "update",
            "flaky:spec/a_spec.rb",
            "--state",
            "ready",
            "--note",
            "Go ahead.",
        ],
    );
    assert!(go.contains("\npawn: started (cloud)"), "{go}");
    r.ok(&[
        "update",
        "1",
        "--pr",
        "https://github.com/acme/app/pull/7",
        "--status",
        "PR open",
    ]);
    let out = r.run_stdin(
        &["event", "1", "--kind", "diagnosis", "--body", "@-"],
        "line 1\nline 2\n",
    );
    assert_eq!(out.status.code(), Some(0));
    r.ok(&[
        "event",
        "1",
        "--kind",
        "comment",
        "--body",
        "c",
        "--source-ref",
        "gh:1",
    ]);
    assert!(r
        .ok(&[
            "event",
            "1",
            "--kind",
            "comment",
            "--body",
            "c",
            "--source-ref",
            "gh:1"
        ])
        .contains("nothing added"));
    assert_eq!(
        r.ok(&["event", "1", "--kind", "pawn", "--body", "pawn"])
            .trim(),
        "1: event pawn added"
    );
    let t = r.json(&["show", "1", "--json"]);
    assert_eq!(t["state"], "ready");
    assert_eq!(t["pr_url"], "https://github.com/acme/app/pull/7");
    let kinds: Vec<&str> = t["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["kind"].as_str().unwrap())
        .collect();
    assert_eq!(
        kinds,
        [
            "created",
            "state",
            "pawn",
            "edit",
            "diagnosis",
            "comment",
            "pawn"
        ],
        "the go-ahead of the operator launches the pawn"
    );
    assert_eq!(t["events"][1]["body"], "proposed → ready\n\nGo ahead.");
    assert_eq!(t["events"][3]["body"], "Status, PR changed");
    assert_eq!(t["events"][4]["body"], "line 1\nline 2");
    assert_eq!(t["events"][1]["author"], "cli");
    let text = r.ok(&["show", "1"]);
    assert!(text.contains("## History") && text.contains("#1 fix: t"));
    r.ok(&["update", "1", "--pr", ""]);
    assert!(r.json(&["show", "1", "--json"])["pr_url"].is_null());
}

#[test]
fn body_file_sections() {
    let r = Root::new("body");
    let md = "## Fingerprint\ndebt:lint:Foo\n\n## Source\nlinter\n\n## Facts\n- a\n- b\n\n## Out of scope\nnothing\n";
    let out = r.run_stdin(
        &[
            "add",
            "--title",
            "chore: x",
            "--agent",
            "sweeper",
            "--complexity",
            "easy",
            "--body-file",
            "-",
        ],
        md,
    );
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let t = r.json(&["show", "debt:lint:Foo", "--json"]);
    assert_eq!(t["source"], "linter");
    assert_eq!(t["facts"], "- a\n- b");
    assert_eq!(t["out_of_scope"], "nothing");
}

#[test]
fn list_filters() {
    let r = Root::new("list");
    r.add("a:1");
    r.add("a:2");
    r.ok(&["update", "a:2", "--state", "merged"]);
    let open = r.json(&["list", "--json"]);
    assert_eq!(open.as_array().unwrap().len(), 1);
    assert_eq!(
        r.json(&["list", "--all", "--json"])
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert_eq!(
        r.json(&["list", "--state", "merged", "--json"])[0]["fingerprint"],
        "a:2"
    );
    assert_eq!(
        r.json(&["list", "--agent", "unblocker", "--json"])
            .as_array()
            .unwrap()
            .len(),
        0
    );
    assert!(r.ok(&["list"]).contains("a:1") || r.ok(&["list"]).contains("fix: t"));
}

#[test]
fn concurrent_writers() {
    let r = Root::new("conc");
    r.ok(&["init"]);
    let mut children = Vec::new();
    for i in 0..16 {
        let e = if i % 2 == 0 {
            "same:1".to_string()
        } else {
            format!("distinct:{i}")
        };
        let child = r
            .cmd()
            .args([
                "add",
                "--fingerprint",
                &e,
                "--title",
                "t",
                "--agent",
                "lookout",
                "--complexity",
                "easy",
            ])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        children.push(child);
    }
    let codes: Vec<i32> = children
        .into_iter()
        .map(|c| {
            let o = c.wait_with_output().unwrap();
            let err = String::from_utf8_lossy(&o.stderr);
            assert!(!err.contains("locked"), "database locked: {err}");
            o.status.code().unwrap()
        })
        .collect();
    assert_eq!(codes.iter().filter(|c| **c == 0).count(), 9, "{codes:?}");
    assert_eq!(codes.iter().filter(|c| **c == 3).count(), 7, "{codes:?}");
    assert_eq!(r.json(&["list", "--json"]).as_array().unwrap().len(), 9);
}

const TABLES: [&str; 22] = [
    "collect_runs",
    "events",
    "health",
    "health_closed",
    "locks",
    "memory",
    "outages",
    "outcomes",
    "passes",
    "pawn_reports",
    "prs",
    "questions",
    "reviews",
    "schedules",
    "signal_annotations",
    "signal_days",
    "signal_declines",
    "signal_families",
    "signals",
    "tasks",
    "todos",
    "wakes",
];

#[test]
fn fresh_base_has_every_table_at_version_22() {
    let r = Root::new("fresh");
    assert!(r.ok(&["init"]).contains("schema v22"));
    let c = rusqlite::Connection::open(r.dir.join("board.db")).unwrap();
    let v: i64 = c
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .unwrap();
    assert_eq!(v, 22);
    let mut stmt = c
        .prepare("SELECT name FROM sqlite_master WHERE type = 'table' ORDER BY name")
        .unwrap();
    let names: Vec<String> = stmt
        .query_map([], |row| row.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(names, TABLES);
}

#[test]
fn root_and_author_come_from_the_environment() {
    let r = Root::new("env-root");
    let out = std::process::Command::new(common::CSB)
        .args([
            "add",
            "--fingerprint",
            "env:1",
            "--title",
            "t",
            "--agent",
            "sentinel",
        ])
        .args(["--complexity", "easy"])
        .env("CSB_ROOT", &r.dir)
        .env("CSB_AGENT", "sentinel")
        .env_remove("CSB_SESSION")
        .output()
        .unwrap();
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        r.dir.join("board.db").is_file(),
        "database written under CSB_ROOT"
    );
    let t = r.json(&["show", "env:1", "--json"]);
    assert_eq!(
        t["events"][0]["author"], "sentinel",
        "author read from CSB_AGENT"
    );
}

#[test]
fn newer_schema_refused() {
    let r = Root::new("schema");
    r.ok(&["init"]);
    let c = rusqlite::Connection::open(r.dir.join("board.db")).unwrap();
    c.pragma_update(None, "user_version", 99).unwrap();
    drop(c);
    let out = r.run(&["list"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("v99"));
}

#[test]
fn launch_from_cli() {
    let r = Root::new("launch");
    r.add("l:1");
    // Spec `tasks`, "Go-ahead by the operator only": an agent launches no pawn on a proposed task.
    let mut cmd = r.cmd_as("captain");
    let refused = cmd
        .args(["launch", "l:1", "--mode", "local"])
        .output()
        .unwrap();
    assert_eq!(refused.status.code(), Some(2));
    let err = String::from_utf8_lossy(&refused.stderr);
    assert!(
        err.contains("Only the operator gives the go-ahead to a proposed task"),
        "{err}"
    );
    let refused = r
        .cmd_as("captain")
        .args(["update", "l:1", "--state", "ready"])
        .output()
        .unwrap();
    assert_eq!(refused.status.code(), Some(2));
    let t = r.json(&["show", "1", "--json"]);
    assert_eq!(t["state"], "proposed");
    assert_eq!(t["events"].as_array().unwrap().len(), 1, "nothing written");
    assert!(r.fake_calls().is_empty(), "no pawn");
    r.ok_as(
        "captain",
        &[
            "update",
            "l:1",
            "--state",
            "ignored",
            "--closed-reason",
            "wrong",
        ],
    );
    r.ok_as("cli", &["update", "l:1", "--state", "proposed"]);
    let out = r.json_as("cli", &["launch", "l:1", "--mode", "local"]);
    assert!(out["session_id"].is_string());
    common::wait_until("end of session", || {
        r.ok(&["show", "1"]).contains("Session ended, exit code 0")
    });
    assert_eq!(
        r.json(&["show", "1", "--json"])["state"],
        "ready",
        "pawn: proposed → ready"
    );
    let calls = r.fake_calls();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0]["agent"], "pawn-1");
    let stdin = calls[0]["stdin"].as_str().unwrap();
    assert!(
        stdin.contains("<task>") && !stdin.contains("show 1"),
        "the agent gets its mission, not access to the board"
    );
    let refused = r.run(&["launch", "1", "--prompt", "split in 3"]);
    assert_eq!(refused.status.code(), Some(2), "no more --prompt option");
    std::thread::sleep(std::time::Duration::from_millis(300));
    assert_eq!(r.fake_calls().len(), 1, "no \"interact\" session");
    assert!(!r.dir.join("prompts/interact.md").exists());
}

#[test]
fn events_by_operator_since_last_pass() {
    let r = Root::new("events");
    let a = r.add("ev:1");
    let epic = r.epic("Epic e", "🅰️");
    let at = |d: &str| d.to_string();
    r.ok_as(
        "board",
        &[
            "event",
            &a.to_string(),
            "--body",
            "old note",
            "--at",
            &at("2026-11-20T09:00:00Z"),
        ],
    );
    r.ok_as(
        "board",
        &[
            "event",
            &a.to_string(),
            "--body",
            "<script>x</script> redo the title",
            "--at",
            "2026-11-20T11:00:00Z",
        ],
    );
    r.ok_as(
        "operator",
        &[
            "event",
            &epic.to_string(),
            "--kind",
            "notes",
            "--body",
            "raw notes",
            "--at",
            "2026-11-20T12:00:00Z",
        ],
    );
    r.ok_as(
        "reviewer",
        &[
            "event",
            &a.to_string(),
            "--body",
            "note of the reviewer",
            "--at",
            "2026-11-20T11:30:00Z",
        ],
    );
    r.ok_as("board", &["update", &a.to_string(), "--state", "ready"]);

    let bodies = |v: &serde_json::Value| -> Vec<String> {
        v.as_array()
            .unwrap()
            .iter()
            .map(|e| e["body"].as_str().unwrap().to_string())
            .collect()
    };
    let all = r.json(&["events", "--by-operator", "--json"]);
    let mut every = bodies(&all);
    every.retain(|b| b != "Raw notes of the operator.");
    assert!(every.contains(&"old note".to_string()));
    assert!(
        !every.contains(&"note of the reviewer".to_string()),
        "agent note excluded"
    );
    assert!(
        !all.as_array().unwrap().iter().any(|e| e["kind"] == "state"),
        "state event excluded"
    );

    let since = r.json(&[
        "events",
        "--by-operator",
        "--since",
        "2026-11-20T10:00:00Z",
        "--json",
    ]);
    assert_eq!(
        bodies(&since),
        vec!["<script>x</script> redo the title", "raw notes"],
        "from the oldest to the most recent, text as is"
    );
    let first = &since[0];
    assert_eq!(first["task_id"], a);
    assert_eq!(first["task_title"], "fix: t");
    assert_eq!(first["author"], "board");
    assert_eq!(first["kind"], "note");
    assert_eq!(first["epic"], false);
    assert_eq!(since[1]["epic"], true);
    assert!(first["id"].as_i64().is_some());

    let none = r.json(&[
        "events",
        "--by-operator",
        "--since-last",
        "captain-watch",
        "--json",
    ]);
    assert!(
        bodies(&none).contains(&"old note".to_string()),
        "without a pass: all notes"
    );
    r.ok_as(
        "captain",
        &[
            "pass",
            "captain-watch",
            "--summary",
            "pass",
            "--session",
            "local_prev-1",
        ],
    );
    let after = r.json(&[
        "events",
        "--by-operator",
        "--since-last",
        "captain-watch",
        "--json",
    ]);
    assert!(bodies(&after).is_empty(), "nothing since the last pass");
    std::thread::sleep(std::time::Duration::from_millis(1100));
    r.ok_as("board", &["event", &a.to_string(), "--body", "new note"]);
    let fresh = r.json(&[
        "events",
        "--by-operator",
        "--since-last",
        "captain-watch",
        "--json",
    ]);
    assert_eq!(bodies(&fresh), vec!["new note"]);

    // The pass of the current session (launched from the page) does not count.
    let out = r
        .cmd_as("captain")
        .env("CSB_SESSION", "local_cur-1")
        .args(["pass", "captain-watch", "--summary", "in progress"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0));
    let out = r
        .cmd_as("captain")
        .env("CSB_SESSION", "local_cur-1")
        .args([
            "events",
            "--by-operator",
            "--since-last",
            "captain-watch",
            "--json",
        ])
        .output()
        .unwrap();
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(bodies(&v), vec!["new note"], "current session excluded");

    let text = r.ok(&["events", "--by-operator", "--since", "2026-11-20"]);
    assert!(text.contains("old note") && text.contains(&format!("#{a}")));
    assert_eq!(
        r.run(&["events", "--since", "yesterday"]).status.code(),
        Some(2)
    );
    assert_eq!(
        r.run(&["events", "--since-last", "Not An Agent"])
            .status
            .code(),
        Some(2)
    );
}

#[test]
fn lock_take_refuse_expire_release() {
    let r = Root::new("lock");
    let pr = "https://github.com/acme/app/pull/42";
    let unblocker = |args: &[&str]| {
        std::process::Command::new(common::CSB)
            .arg("--root")
            .arg(&r.dir)
            .args(["--author", "unblocker"])
            .args(args)
            .output()
            .unwrap()
    };
    let out = unblocker(&["lock", pr, "--note", "local pawn launched"]);
    assert_eq!(out.status.code(), Some(0));
    assert!(
        String::from_utf8_lossy(&out.stdout).starts_with(&format!("lock taken: {pr} (expires "))
    );
    let out = r.run(&["lock", pr]);
    assert_eq!(out.status.code(), Some(3), "lock already taken");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.starts_with("unblocker\t") && stdout.trim_end().ends_with("\tlocal pawn launched"),
        "{stdout}"
    );
    assert!(String::from_utf8_lossy(&out.stderr)
        .contains(&format!("lock {pr} already taken by unblocker since")));
    let list = r.json(&["locks", "--json"]);
    assert_eq!(list[0]["key"], pr);
    assert_eq!(list[0]["author"], "unblocker");
    let (at, exp) = (
        list[0]["at"].as_str().unwrap(),
        list[0]["expires_at"].as_str().unwrap(),
    );
    let t = |x: &str| chrono::DateTime::parse_from_rfc3339(x).unwrap();
    let minutes = (t(exp) - t(at)).num_minutes();
    assert_eq!(minutes, 120, "default TTL");
    assert!(r.ok(&["locks"]).starts_with(&format!("{pr}\tunblocker\t")));

    let c = rusqlite::Connection::open(r.dir.join("board.db")).unwrap();
    c.execute("UPDATE locks SET expires_at = '2000-01-01T00:00:00Z'", [])
        .unwrap();
    drop(c);
    assert_eq!(r.ok(&["locks"]), "", "expired lock missing from the list");
    r.ok(&["lock", pr, "--ttl-min", "5"]);
    assert_eq!(
        r.json(&["locks", "--json"])[0]["author"],
        "test",
        "expired lock taken again"
    );

    assert_eq!(r.ok(&["unlock", pr]).trim(), format!("lock removed: {pr}"));
    assert_eq!(r.ok(&["unlock", pr]).trim(), format!("no lock: {pr}"));
    assert_eq!(r.ok(&["locks"]), "");
    for bad in [vec!["lock", "a b"], vec!["lock", "k", "--ttl-min", "0"]] {
        assert_eq!(r.run(&bad).status.code(), Some(2), "{bad:?}");
    }
}

#[test]
fn pass_publish_and_session_from_env() {
    let r = Root::new("pass");
    assert_eq!(
        r.ok(&[
            "pass",
            "sweeper-watch",
            "--summary",
            "2 tasks proposed",
            "--session",
            "local_ab-1"
        ])
        .trim(),
        "1: pass sweeper-watch published (work)"
    );
    let out = r.run_stdin(
        &[
            "pass",
            "sweeper-watch",
            "--summary",
            "@-",
            "--session",
            "local_ab-1",
        ],
        "Done.\nTwo lines\n",
    );
    assert_eq!(out.status.code(), Some(0), "same session: update");
    // "Quiet after work": the pass keeps its outcome and its summary.
    r.ok(&[
        "pass",
        "sweeper-watch",
        "--quiet",
        "--session",
        "local_ab-1",
    ]);
    let out = r
        .cmd()
        .args(["pass", "captain-watch", "--summary", "3 proposals ranked"])
        .env(
            "CLAUDE_CODE_SESSION_ID",
            "123e4567-e89b-42d3-a456-426614174000",
        )
        .env("CLAUDE_CODE_HOST_SESSION_ID", "local_desk-1")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0));
    let out = r
        .cmd()
        .args([
            "pass",
            "listener-watch",
            "--summary",
            "nothing",
            "--session",
            "",
        ])
        .env("CSB_SESSION", "123e4567-e89b-42d3-a456-426614174000")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0));
    // "Pass with nothing to do", then "Work after quiet in one session".
    assert_eq!(
        r.ok(&[
            "pass",
            "reviewer-watch",
            "--quiet",
            "--session",
            "local_q-1"
        ])
        .trim(),
        "4: pass reviewer-watch published (quiet)"
    );
    r.ok(&[
        "pass",
        "reviewer-watch",
        "--quiet",
        "--session",
        "local_q-2",
    ]);
    r.ok(&[
        "pass",
        "reviewer-watch",
        "--summary",
        "1 question asked",
        "--session",
        "local_q-2",
    ]);
    // `--quiet` with `--summary` keeps the summary.
    r.ok(&[
        "pass",
        "reviewer-watch",
        "--quiet",
        "--summary",
        "nothing new",
        "--session",
        "local_q-3",
    ]);
    // "Neither summary nor quiet".
    let none = r.run(&["pass", "reviewer-watch"]);
    assert_eq!(none.status.code(), Some(2));
    let err = String::from_utf8_lossy(&none.stderr).to_string();
    assert!(
        err.contains("--summary") && err.contains("--quiet"),
        "{err}"
    );
    // "Old skill": the attention flag is an unknown option, nothing is published.
    let old = r.run(&[
        "pass",
        "captain-watch",
        "--summary",
        "1 decision waiting",
        "--attention",
    ]);
    assert_eq!(old.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&old.stderr).contains("--attention"));
    let c = rusqlite::Connection::open(r.dir.join("board.db")).unwrap();
    let rows: Vec<(String, String, Option<String>, String)> = c
        .prepare("SELECT agent, summary, session, outcome FROM passes ORDER BY id")
        .unwrap()
        .query_map([], |x| Ok((x.get(0)?, x.get(1)?, x.get(2)?, x.get(3)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(
        rows,
        vec![
            (
                "sweeper-watch".into(),
                "Done. Two lines".into(),
                Some("local_ab-1".into()),
                "work".into()
            ),
            (
                "captain-watch".into(),
                "3 proposals ranked".into(),
                Some("local_desk-1".into()),
                "work".into()
            ),
            (
                "listener-watch".into(),
                "nothing".into(),
                None,
                "work".into()
            ),
            (
                "reviewer-watch".into(),
                "".into(),
                Some("local_q-1".into()),
                "quiet".into()
            ),
            (
                "reviewer-watch".into(),
                "1 question asked".into(),
                Some("local_q-2".into()),
                "work".into()
            ),
            (
                "reviewer-watch".into(),
                "nothing new".into(),
                Some("local_q-3".into()),
                "quiet".into()
            ),
        ]
    );
    for bad in [
        vec!["pass", "Bad Name", "--summary", "x"],
        vec!["pass", "sweeper-watch", "--summary", " "],
        vec![
            "pass",
            "sweeper-watch",
            "--summary",
            "x",
            "--session",
            "../x",
        ],
    ] {
        assert_eq!(r.run(&bad).status.code(), Some(2), "{bad:?}");
    }
}

#[test]
fn outage_report_list_resolve() {
    let r = Root::new("outage");
    assert_eq!(r.ok(&["outage", "list"]), "");
    let out = r.ok(&[
        "outage",
        "report",
        "mcp:sentry",
        "--problem",
        "401 on search_issues",
        "--action",
        "/mcp → Sentry → Authenticate",
    ]);
    assert_eq!(out.trim(), "1: outage mcp:sentry opened");
    let unblocker = std::process::Command::new(common::CSB)
        .args([
            "--root",
            r.dir.to_str().unwrap(),
            "outage",
            "report",
            "mcp:sentry",
        ])
        .args(["--problem", "@-", "--action", "/mcp"])
        .env("CSB_AGENT", "unblocker")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    use std::io::Write;
    unblocker
        .stdin
        .as_ref()
        .unwrap()
        .write_all(b"OAuth expired\n")
        .unwrap();
    let out = unblocker.wait_with_output().unwrap();
    assert_eq!(
        String::from_utf8_lossy(&out.stdout).trim(),
        "1: outage mcp:sentry already open, report 2"
    );
    let list = r.json(&["outage", "list", "--json"]);
    assert_eq!(list.as_array().unwrap().len(), 1);
    assert_eq!(list[0]["reports"], 2);
    assert_eq!(list[0]["reporters"], "test, unblocker");
    assert_eq!(list[0]["problem"], "OAuth expired");
    for bad in [
        vec![
            "outage",
            "report",
            "Sentry",
            "--problem",
            "x",
            "--action",
            "y",
        ],
        vec!["outage", "report", "gh", "--problem", " ", "--action", "y"],
        vec!["outage", "report", "gh", "--problem", "x"],
    ] {
        assert_eq!(r.run(&bad).status.code(), Some(2), "{bad:?}");
    }
    assert_eq!(r.run(&["outage", "resolve", "gh"]).status.code(), Some(1));
    r.ok(&["outage", "resolve", "mcp:sentry", "--note", "call ok"]);
    assert_eq!(r.ok(&["outage", "list"]), "");
    let all = r.json(&["outage", "list", "--all", "--json"]);
    assert_eq!(all[0]["resolved_by"], "test");
    assert_eq!(all[0]["resolve_note"], "call ok");
}

#[test]
fn question_limits_and_duplicate() {
    let r = Root::new("ask-limits");
    r.add("e:1");
    let q500 = "q".repeat(500);
    let q501 = "q".repeat(501);
    let o120 = "€".repeat(120);
    let o121 = "€".repeat(121);
    let code = |args: &[&str]| r.run(args).status.code();
    let long = r.run(&["ask", "1", "--question", &q501]);
    assert_eq!(long.status.code(), Some(2), "501 chars");
    assert!(
        String::from_utf8_lossy(&long.stderr).contains("500 at most"),
        "the message gives the limit"
    );
    assert_eq!(
        code(&["ask", "1", "--question", "q", "--option", &o121]),
        Some(2),
        "option of 121 chars"
    );
    assert_eq!(
        code(&[
            "ask",
            "1",
            "--question",
            "q",
            "--option",
            "a",
            "--option",
            "b",
            "--option",
            "c",
            "--option",
            "d"
        ]),
        Some(2),
        "4 options"
    );
    assert_eq!(
        code(&[
            "ask",
            "1",
            "--question",
            "q",
            "--option",
            "a",
            "--recommended",
            "2"
        ]),
        Some(2),
        "recommended outside the options"
    );
    assert_eq!(
        code(&["ask", "--question", "q"]),
        Some(2),
        "neither task nor ref"
    );
    assert_eq!(
        code(&["ask", "--question", "q", "--ref", "javascript:x"]),
        Some(2)
    );
    assert_eq!(code(&["ask", "99", "--question", "q"]), Some(1));
    let id = r.ok(&[
        "ask",
        "1",
        "--question",
        &q500,
        "--option",
        &o120,
        "--option",
        "b",
        "--option",
        "c",
    ]);
    let dup = r.run(&["ask", "1", "--question", &q500]);
    assert_eq!(dup.status.code(), Some(3), "duplicate");
    assert_eq!(String::from_utf8_lossy(&dup.stdout), id);
    r.ok_as("reviewer", &["ask", "1", "--question", &q500]);
    let pr = "https://github.com/acme/app/pull/9";
    r.ok(&["ask", "--ref", pr, "--question", "no task"]);
    assert_eq!(
        code(&["ask", "--ref", pr, "--question", "no task"]),
        Some(3)
    );
    r.ok(&["ask", "--ref", &format!("{pr}0"), "--question", "no task"]);
}

/// "Question with a detail", "Detail too long", "Same question, new detail", and the detail in
/// `csb questions --json` and `csb show`.
#[test]
fn question_detail() {
    let r = Root::new("ask-detail");
    r.add("e:1");
    let pr = "https://github.com/acme/app/pull/12";
    r.ok(&["update", "1", "--pr", pr]);
    let line = "q".repeat(120);
    let six: Vec<String> = (1..=6)
        .map(|i| format!("line {i} <b>€</b> {}", "c".repeat(234)))
        .collect();
    let context = six.join("\n");
    assert_eq!(context.chars().count(), 1505);
    let file = r.dir.join("context.md");
    std::fs::write(&file, format!("{context}\n")).unwrap();
    let at = format!("@{}", file.display());
    let id = r.ok(&["ask", "--ref", pr, "--question", &line, "--detail", &at]);
    let id = id.trim();
    let list = r.json(&["questions", "--json"]);
    assert_eq!(list[0]["detail"], context, "the six lines, as written");
    assert_eq!(list[0]["question"], line);
    assert_eq!(list[0]["task_id"], 1);
    assert_eq!(list[0]["ref"], pr, "the URL of the PR is kept on the task");

    let dup = r.run(&["ask", "--ref", pr, "--question", &line, "--detail", "other"]);
    assert_eq!(dup.status.code(), Some(3), "same question, new detail");
    assert_eq!(String::from_utf8_lossy(&dup.stdout).trim(), id);
    assert_eq!(r.json(&["questions", "--json"])[0]["detail"], context);

    let long = r.run(&[
        "ask",
        "1",
        "--question",
        "Long?",
        "--detail",
        &"d".repeat(2001),
    ]);
    assert_eq!(long.status.code(), Some(2), "2001 chars");
    assert!(
        String::from_utf8_lossy(&long.stderr).contains("2000 at most"),
        "the message gives the limit"
    );
    r.ok(&[
        "ask",
        "1",
        "--question",
        "Max?",
        "--detail",
        &"€".repeat(2000),
    ]);
    let stdin = r.run_stdin(
        &["ask", "1", "--question", "Stdin?", "--detail", "@-"],
        "a\n\nb\n",
    );
    assert_eq!(stdin.status.code(), Some(0));
    let short = r.ok(&["ask", "1", "--question", "Short?"]);
    let all = r.json(&["questions", "--json"]);
    let by_text = |t: &str| {
        all.as_array()
            .unwrap()
            .iter()
            .find(|q| q["question"] == t)
            .unwrap()
            .clone()
    };
    assert_eq!(by_text("Stdin?")["detail"], "a\n\nb");
    assert_eq!(by_text("Short?")["detail"], "");

    let show = r.ok(&["show", "1"]);
    assert!(show.contains("## Open questions (4)"), "{show}");
    assert!(show.contains(&format!("question {id} · test · {line}\n{context}")));
    assert!(show.contains(&format!("question {} · test · Short?", short.trim())));
    let brief = r.ok(&["show", "1", "--brief"]);
    assert!(brief.contains(&format!("question {id} · test · {line}")));
    assert!(
        !brief.contains("line 2"),
        "the short view leaves the detail out"
    );
    let json = r.json(&["show", "1", "--json"]);
    assert_eq!(json["questions"][0]["detail"], context);
    let json = r.json(&["show", "1", "--brief", "--json"]);
    assert_eq!(json["questions"][0]["question"], line);
    assert!(json["questions"][0].get("detail").is_none());

    r.ok(&["answer", id, "--text", "ok"]);
    let ev = r.json(&["show", "1", "--json"])["events"]
        .as_array()
        .unwrap()
        .last()
        .unwrap()
        .clone();
    assert_eq!(ev["kind"], "answer");
    assert!(
        !ev["body"].as_str().unwrap().contains("line 2"),
        "the event quotes the line only"
    );
    assert_eq!(
        r.json(&["show", "1", "--json"])["questions"]
            .as_array()
            .unwrap()
            .len(),
        3
    );
}

#[test]
fn question_cycle_ask_answer_list_ack_unask() {
    let r = Root::new("ask-cycle");
    r.add("e:1");
    let pr = "https://github.com/acme/app/pull/12";
    r.ok(&["update", "1", "--pr", pr]);
    let ask = |author: &str, args: &[&str]| -> i64 {
        let mut a = vec!["ask"];
        a.extend_from_slice(args);
        r.ok_as(author, &a).trim().parse().unwrap()
    };
    let q1 = ask(
        "unblocker",
        &[
            "--ref",
            pr,
            "--question",
            "Review question Q1: <b>nil</b> → 500?",
            "--option",
            "🐛 Bug to fix",
            "--option",
            "🤷 Accept the risk",
            "--recommended",
            "1",
        ],
    );
    let q2 = ask(
        "unblocker",
        &["--ref", "https://x.test/pull/3", "--question", "Rebase?"],
    );
    let q3 = ask("sentinel", &["1", "--question", "Other"]);
    let mine = r.json(&["questions", "--by", "unblocker", "--json"]);
    assert_eq!(mine.as_array().unwrap().len(), 2);
    assert_eq!(mine[0]["id"], q1);
    assert_eq!(mine[0]["task_id"], 1, "attached to the task by the PR URL");
    assert_eq!(mine[0]["ref"], pr);
    assert_eq!(mine[0]["options"][1], "🤷 Accept the risk");
    assert_eq!(mine[0]["recommended"], 1);
    assert_eq!(mine[0]["state"], "open");
    assert!(mine[1]["task_id"].is_null());

    r.ok_as("operator", &["answer", &q1.to_string(), "--option", "1"]);
    r.ok(&[
        "answer",
        &q2.to_string(),
        "--text",
        "Yes, then\nrerun the CI.",
    ]);
    assert_eq!(
        r.run(&["answer", &q1.to_string(), "--option", "2"])
            .status
            .code(),
        Some(1),
        "already answered"
    );
    assert_eq!(
        r.run(&["answer", &q3.to_string()]).status.code(),
        Some(2),
        "neither option nor text"
    );
    let mine = r.json(&["questions", "--by", "unblocker", "--json"]);
    assert_eq!(mine[0]["state"], "answered");
    assert_eq!(mine[0]["answer"], "🐛 Bug to fix");
    assert_eq!(mine[0]["answer_option"], 1);
    assert_eq!(mine[0]["answered_by"], "operator");
    assert_eq!(mine[1]["answer"], "Yes, then\nrerun the CI.");
    assert!(mine[1]["answer_option"].is_null());
    let text = r.ok(&["questions", "--by", "unblocker"]);
    assert!(
        text.contains(&format!(
            "{q2}\tanswered\tunblocker\thttps://x.test/pull/3\tRebase?\tYes, then rerun the CI.\n"
        )),
        "{text}"
    );
    let show = r.json(&["show", "1", "--json"]);
    let ev = show["events"].as_array().unwrap().last().unwrap().clone();
    assert_eq!(ev["kind"], "answer");
    assert_eq!(
        ev["body"],
        "Question from unblocker: Review question Q1: <b>nil</b> → 500?\n\nAnswer: 🐛 Bug to fix"
    );

    assert_eq!(
        r.ok(&["ack", &q1.to_string()]),
        format!("{q1}: answer handled\n")
    );
    assert_eq!(
        r.ok(&["ack", &q1.to_string()]),
        format!("{q1}: answer already handled\n")
    );
    assert_eq!(
        r.run(&["ack", &q3.to_string()]).status.code(),
        Some(2),
        "no answer"
    );
    assert_eq!(r.run(&["ack", "99"]).status.code(), Some(1));
    let mine = r.json(&["questions", "--by", "unblocker", "--json"]);
    assert_eq!(
        mine.as_array().unwrap().len(),
        1,
        "the handled one leaves the list"
    );
    assert_eq!(mine[0]["id"], q2);

    r.ok_as("sentinel", &["unask", &q3.to_string()]);
    assert_eq!(
        r.run(&["unask", &q3.to_string()]).status.code(),
        Some(1),
        "already withdrawn"
    );
    let ev = r.json(&["show", "1", "--json"])["events"]
        .as_array()
        .unwrap()
        .last()
        .unwrap()
        .clone();
    assert_eq!(ev["kind"], "question");
    assert_eq!(
        ev["body"],
        "Question from sentinel withdrawn without an answer: Other"
    );
    assert_eq!(
        r.json(&["questions", "--state", "withdrawn", "--json"])[0]["id"],
        q3
    );
    assert_eq!(
        r.json(&["questions", "--all", "--json"])
            .as_array()
            .unwrap()
            .len(),
        3
    );
    assert_eq!(r.ok(&["questions", "--by", "sentinel"]), "");
}

/// Records a signal on a past day, as the agent `by`.
fn note(r: &Root, by: &str, fingerprint: &str, day: &str, extra: &[&str]) -> String {
    let mut args = vec![
        "signal",
        "note",
        fingerprint,
        "--title",
        "title",
        "--day",
        day,
    ];
    args.extend_from_slice(extra);
    r.ok_as(by, &args)
}

fn due(r: &Root, extra: &[&str]) -> serde_json::Value {
    let mut args = vec!["signal", "due", "--json", "--today", "2026-11-20"];
    args.extend_from_slice(extra);
    r.json(&args)
}

/// Spec `cli` "Task of a strong signal": the short view carries the linked signal, its strength
/// and its days seen; a task without a signal carries no such line.
#[test]
fn brief_view_lists_the_linked_signals() {
    let r = Root::new("brief-signals");
    let today = chrono::Utc::now().date_naive();
    for n in 0..6 {
        let day = (today - chrono::Duration::days(n)).to_string();
        note(&r, "sentinel", "sentry:STRONG", &day, &["--count", "4"]);
    }
    let id = r.add("sentry:STRONG").to_string();
    let out = r.ok(&["show", &id, "--brief"]);
    assert!(out.contains("## Signals (1)"), "{out}");
    assert!(
        out.contains("- sentry:STRONG · strength 64 · seen 6/7 days"),
        "{out}"
    );
    let j = r.json(&["show", &id, "--brief", "--json"]);
    assert_eq!(
        (&j["signals"][0]["strength"], &j["signals"][0]["seen"]),
        (&64.into(), &6.into())
    );
    let listed = r.json(&["signal", "list", "--json"]);
    assert_eq!(listed[0]["strength"], 64);
    let other = r.add("test:alone").to_string();
    let out = r.ok(&["show", &other, "--brief"]);
    assert!(!out.contains("## Signals"), "{out}");
    assert!(!r.ok(&["show", &id]).contains("## Signals"), "full view");
}

#[test]
fn signal_note_due_and_codes() {
    let r = Root::new("signals");
    for day in ["2026-11-14", "2026-11-17", "2026-11-20"] {
        note(&r, "sentinel", "sentry:IN", day, &["--count", "2"]);
    }
    for day in ["2026-11-13", "2026-11-17", "2026-11-20"] {
        note(&r, "listener", "slack:OUT", day, &[]);
    }
    note(&r, "sentinel", "sentry:IN", "2026-11-20", &["--count", "1"]);
    let d = due(&r, &[]);
    assert_eq!(d.as_array().unwrap().len(), 1, "{d}");
    assert_eq!(
        (
            &d[0]["kind"],
            &d[0]["reason"],
            &d[0]["fingerprint"],
            &d[0]["seen"]
        ),
        (
            &"signal".into(),
            &"recurrence".into(),
            &"sentry:IN".into(),
            &3.into()
        )
    );
    assert_eq!(due(&r, &["--agent", "listener"]), serde_json::json!([]));
    let show = r.json(&[
        "signal",
        "show",
        "sentry:IN",
        "--json",
        "--today",
        "2026-11-20",
    ]);
    assert_eq!(
        show["history"][0],
        serde_json::json!({"day": "2026-11-20", "count": 2})
    );
    assert_eq!(show["state"], "due");

    let code =
        |author: &str, args: &[&str]| r.cmd_as(author).args(args).output().unwrap().status.code();
    assert_eq!(
        code("cli", &["signal", "note", "x:1", "--title", "t"]),
        Some(2)
    );
    assert_eq!(
        code("sentinel", &["signal", "note", "x:1", "--title", " "]),
        Some(2)
    );
    assert_eq!(
        code(
            "sentinel",
            &[
                "signal",
                "note",
                "x:1",
                "--title",
                "t",
                "--ref",
                "javascript:x"
            ]
        ),
        Some(2)
    );
    assert_eq!(
        code(
            "sentinel",
            &["signal", "note", "x:1", "--title", "t", "--count", "0"]
        ),
        Some(2)
    );
    assert_eq!(
        code(
            "sentinel",
            &["signal", "note", "x:1", "--title", "t", "--task", "99"]
        ),
        Some(1)
    );
    assert_eq!(
        code("test", &["signal", "show", "x:1"]),
        Some(1),
        "nothing written"
    );
    assert_eq!(code("test", &["signal", "mute", "unknown"]), Some(1));

    let quiet = note(&r, "sentinel", "sentry:IN", "2026-11-20", &[]);
    assert!(!quiet.contains("muted"), "{quiet}");
    let open = r.json_as(
        "sentinel",
        &[
            "signal",
            "note",
            "sentry:IN",
            "--title",
            "t",
            "--day",
            "2026-11-20",
            "--json",
        ],
    );
    assert_eq!(
        (&open["muted"], &open["muted_at"], &open["muted_on"]),
        (
            &false.into(),
            &serde_json::Value::Null,
            &serde_json::Value::Null
        )
    );
    r.ok(&["signal", "mute", "sentry:IN"]);
    let text = note(&r, "sentinel", "sentry:IN", "2026-11-20", &["--count", "5"]);
    let today = chrono::Utc::now().date_naive().to_string();
    assert!(
        text.contains(&format!(
            "muted since {today} (signal): stop noting it, exclude it at the source"
        )),
        "{text}"
    );
    let muted = r.json_as(
        "sentinel",
        &[
            "signal",
            "note",
            "sentry:IN",
            "--title",
            "t",
            "--day",
            "2026-11-20",
            "--json",
        ],
    );
    assert_eq!(
        (&muted["muted"], &muted["muted_on"], &muted["count"]),
        (&true.into(), &"signal".into(), &5.into()),
        "{muted}"
    );
    assert!(muted["muted_at"].as_str().unwrap().starts_with(&today));
    assert_eq!(due(&r, &[]), serde_json::json!([]), "muted");
    let muted = r.json(&[
        "signal",
        "show",
        "sentry:IN",
        "--json",
        "--today",
        "2026-11-20",
    ]);
    assert_eq!(
        (&muted["state"], &muted["history"][0]["count"]),
        (&"muted".into(), &5.into())
    );
    r.ok(&["signal", "unmute", "sentry:IN"]);
    assert_eq!(due(&r, &[]).as_array().unwrap().len(), 1);

    r.add("sentry:IN");
    assert_eq!(due(&r, &[]), serde_json::json!([]), "linked open task");
    r.ok(&["update", "sentry:IN", "--state", "merged"]);
    assert_eq!(due(&r, &[]), serde_json::json!([]), "linked closed task");
    let list = r.ok(&["signal", "list", "--today", "2026-11-20"]);
    assert!(
        list.contains("\ttask\t3/7\t3/14\tstrength ") && list.contains("\tsentry:IN\t"),
        "{list}"
    );
    assert!(r
        .ok(&["signal", "list", "--today", "2026-12-20"])
        .is_empty());
    assert_eq!(
        r.json(&["signal", "list", "--all", "--json", "--today", "2026-12-20"])
            .as_array()
            .unwrap()
            .len(),
        2
    );
}

#[test]
fn signal_family_and_per_agent_threshold() {
    let r = Root::new("signal-family");
    for i in 0..4 {
        note(
            &r,
            "sentinel",
            &format!("sentry:F{i}"),
            "2026-11-18",
            &["--family", "sentry:api:403"],
        );
    }
    assert_eq!(due(&r, &[]), serde_json::json!([]), "4 fingerprints");
    note(
        &r,
        "sentinel",
        "sentry:F4",
        "2026-11-19",
        &["--family", "sentry:api:403"],
    );
    let d = due(&r, &["--agent", "sentinel"]);
    assert_eq!(d.as_array().unwrap().len(), 1, "{d}");
    assert_eq!(
        (&d[0]["kind"], &d[0]["reason"]),
        (&"family".into(), &"family".into())
    );
    assert_eq!(d[0]["members"].as_array().unwrap().len(), 5);
    r.ok(&["signal", "mute", "sentry:api:403"]);
    assert_eq!(due(&r, &[]), serde_json::json!([]), "muted family");
    let member = note(&r, "sentinel", "sentry:F4", "2026-11-19", &[]);
    assert!(
        member.contains("(family sentry:api:403): stop noting it, exclude it at the source"),
        "{member}"
    );
    let v = r.json_as(
        "sentinel",
        &[
            "signal",
            "note",
            "sentry:F4",
            "--title",
            "t",
            "--day",
            "2026-11-19",
            "--json",
        ],
    );
    assert_eq!(
        (&v["muted"], &v["muted_on"], &v["family"]),
        (&true.into(), &"family".into(), &"sentry:api:403".into()),
        "{v}"
    );
    r.ok(&["signal", "unmute", "sentry:api:403"]);

    for day in ["2026-11-19", "2026-11-20"] {
        note(&r, "reviewer", "pr:default", day, &[]);
    }
    assert!(due(&r, &[])
        .as_array()
        .unwrap()
        .iter()
        .all(|e| e["fingerprint"] != "pr:default"));
    let cfg = r.dir.join("config.json");
    let mut v: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&cfg).unwrap()).unwrap();
    v["signals"] = serde_json::json!({ "agents": { "reviewer": { "min_days": 2 } } });
    std::fs::write(&cfg, v.to_string()).unwrap();
    assert!(due(&r, &[])
        .as_array()
        .unwrap()
        .iter()
        .any(|e| e["fingerprint"] == "pr:default"));
    v["signals"] = serde_json::json!({ "min_days": 9 });
    std::fs::write(&cfg, v.to_string()).unwrap();
    assert_eq!(
        r.run(&["signal", "due"]).status.code(),
        Some(2),
        "inconsistent threshold"
    );
}

fn task_state(r: &Root, id: i64) -> String {
    r.json(&["show", &id.to_string(), "--json"])["state"]
        .as_str()
        .unwrap()
        .to_string()
}

#[test]
fn pause_and_resume_from_the_cli() {
    let r = Root::new("pause");
    let id = r.add("p:1");
    let ids = id.to_string();
    for (from, back) in [
        ("proposed", "proposed"),
        ("in-review", "in-review"),
        ("ignored", "proposed"),
    ] {
        r.ok_as("cli", &["update", &ids, "--state", from]);
        assert_eq!(
            r.ok_as("cli", &["pause", &ids]).trim(),
            format!("{id}: paused")
        );
        let t = r.json(&["show", &ids, "--json"]);
        assert_eq!(
            (&t["state"], &t["paused_from"]),
            (&"paused".into(), &from.into())
        );
        assert!(t["paused_at"].as_str().unwrap().ends_with('Z'));
        assert_eq!(
            r.ok_as("cli", &["resume", &ids]).trim(),
            format!("{id}: {back}")
        );
        assert!(r.json(&["show", &ids, "--json"])["paused_at"].is_null());
    }
    r.ok_as("cli", &["update", &ids, "--state", "paused"]);
    assert!(
        r.json(&["list", "--json"]).as_array().unwrap().is_empty(),
        "out of the list"
    );
    assert_eq!(
        r.json(&["list", "--state", "paused", "--json"])[0]["id"],
        id
    );
    assert_eq!(
        r.ok_as(
            "captain",
            &["pause", &ids, "--note", "The operator keeps it paused."]
        )
        .trim(),
        format!("{id}: pause extended")
    );
    for (by, args) in [
        ("unblocker", vec!["update", &ids, "--state", "in-progress"]),
        ("reviewer", vec!["resume", &ids]),
        ("sentinel", vec!["pause", &ids]),
    ] {
        let out = r.cmd_as(by).args(&args).output().unwrap();
        assert_eq!(out.status.code(), Some(2), "{by} {args:?}");
    }
    assert_eq!(task_state(&r, id), "paused");
    let pawn = r
        .cmd_as("unblocker")
        .args(["launch", &ids])
        .output()
        .unwrap();
    assert_eq!(
        pawn.status.code(),
        Some(2),
        "an agent does not launch a pawn on a paused task"
    );
    assert!(r.fake_calls().is_empty(), "no agent launched");
    r.ok_as("cli", &["launch", &ids]);
    assert_eq!(
        task_state(&r, id),
        "ready",
        "the launch leaves the pause, as for ignored"
    );
    assert_eq!(
        r.run(&["resume", &ids]).status.code(),
        Some(2),
        "not paused"
    );
    r.ok_as("cli", &["update", &ids, "--state", "merged"]);
    let out = r.cmd_as("cli").args(["pause", &ids]).output().unwrap();
    assert_eq!(out.status.code(), Some(2), "merged");
    let born = r.run(&[
        "add",
        "--fingerprint",
        "p:2",
        "--title",
        "t",
        "--agent",
        "sentinel",
        "--complexity",
        "easy",
        "--state",
        "paused",
    ]);
    assert_eq!(born.status.code(), Some(2), "a task is not created paused");
}

#[test]
fn signal_due_proposes_resume_after_seven_days() {
    let r = Root::new("signal-resume");
    let id = r.add("sentry:R");
    let ids = id.to_string();
    r.ok_as("cli", &["pause", &ids]);
    let db = rusqlite::Connection::open(r.dir.join("board.db")).unwrap();
    db.execute(
        "UPDATE tasks SET paused_at = '2026-11-14T08:00:00Z' WHERE id = ?1",
        [id],
    )
    .unwrap();
    for day in ["2026-11-16", "2026-11-18", "2026-11-20"] {
        note(&r, "sentinel", "sentry:R", day, &[]);
    }
    let at = |today: &str| r.json(&["signal", "due", "--json", "--today", today]);
    assert_eq!(at("2026-11-20"), serde_json::json!([]), "6 days of pause");
    let d = at("2026-11-21");
    assert_eq!(d.as_array().unwrap().len(), 1, "{d}");
    assert_eq!(
        (
            &d[0]["reason"],
            &d[0]["task_id"],
            &d[0]["paused_days"],
            &d[0]["seen_since_pause"]
        ),
        (&"resumed".into(), &id.into(), &7.into(), &3.into())
    );
    note(&r, "sentinel", "sentry:R", "2026-11-21", &["--count", "4"]);
    let show = r.json(&[
        "signal",
        "show",
        "sentry:R",
        "--json",
        "--today",
        "2026-11-21",
    ]);
    assert_eq!(
        show["history"][0]["count"], 4,
        "the registry still counts: {show}"
    );
    r.ok_as("captain", &["pause", &ids]);
    let today = db
        .query_row(
            "SELECT substr(paused_at, 1, 10) FROM tasks WHERE id = ?1",
            [id],
            |row| row.get::<_, String>(0),
        )
        .unwrap();
    assert_eq!(
        r.json(&["signal", "due", "--json"]),
        serde_json::json!([]),
        "the pause restarts from {today}"
    );
    std::fs::write(
        r.dir.join("config.json"),
        serde_json::json!({ "signals": { "resume_days": 0 } }).to_string(),
    )
    .unwrap();
    assert_eq!(
        r.run(&["signal", "due"]).status.code(),
        Some(2),
        "invalid resume_days"
    );
}

#[test]
fn closed_reason_from_the_cli() {
    let r = Root::new("reason");
    let id = r.add("pattern:1").to_string();
    for bad in [
        vec![
            "update",
            &id,
            "--state",
            "ready",
            "--closed-reason",
            "wrong",
        ],
        vec![
            "update",
            &id,
            "--state",
            "ignored",
            "--closed-reason",
            "unknown",
        ],
        vec!["update", &id, "--closed-reason", "duplicate"],
    ] {
        assert_eq!(r.run(&bad).status.code(), Some(2), "{bad:?}");
    }
    assert_eq!(r.json(&["show", &id, "--json"])["state"], "proposed");
    r.ok(&[
        "update",
        &id,
        "--state",
        "ignored",
        "--closed-reason",
        "too-big",
        "--note",
        "several PRs",
    ]);
    let t = r.json(&["show", &id, "--json"]);
    assert_eq!(t["closed_reason"], "too-big");
    let last = t["events"].as_array().unwrap().last().unwrap().clone();
    assert_eq!(
        last["body"],
        "proposed → ignored\n\nRefusal reason: too-big.\n\nseveral PRs"
    );
    assert!(r.ok(&["show", &id]).contains("Refusal reason: too-big"));
    let list = r.json(&["list", "--all", "--json"]);
    assert_eq!(list[0]["closed_reason"], "too-big");
    r.ok(&["update", &id, "--state", "proposed"]);
    assert_eq!(r.json(&["show", &id, "--json"])["closed_reason"], "");
}

#[test]
fn team_registry_drives_residents_without_recompiling() {
    let r = Root::new("registry");
    let bad = r.run(&[
        "add",
        "--fingerprint",
        "n:1",
        "--title",
        "t",
        "--agent",
        "newcomer",
        "--complexity",
        "easy",
    ]);
    assert_eq!(bad.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&bad.stderr).contains("unknown agent: newcomer"));
    let refused = r
        .cmd_as("newcomer")
        .args(["signal", "note", "n:1", "--title", "t"])
        .output()
        .unwrap();
    assert_eq!(refused.status.code(), Some(2));
    r.add_resident(serde_json::json!({
        "id": "newcomer", "icon": "🦉", "routine": "newcomer-watch",
        "notes_signals": true, "creates_tasks": true
    }));
    r.ok(&[
        "add",
        "--fingerprint",
        "n:1",
        "--title",
        "t",
        "--agent",
        "newcomer",
        "--complexity",
        "easy",
    ]);
    r.ok_as("newcomer", &["signal", "note", "n:1", "--title", "t"]);
    assert_eq!(
        r.json(&["signal", "list", "--agent", "newcomer", "--json"])[0]["fingerprint"],
        "n:1"
    );
    assert_eq!(
        r.run(&["signal", "list", "--agent", "unknown"])
            .status
            .code(),
        Some(2)
    );
    assert_eq!(
        r.json(&["list", "--agent", "newcomer", "--json"])[0]["agent"],
        "newcomer"
    );
    // The arbiter right comes from the registry: an agent without this right does not pause.
    let pause = r
        .cmd_as("newcomer")
        .args(["pause", "n:1"])
        .output()
        .unwrap();
    assert_eq!(pause.status.code(), Some(2));
    r.ok_as("captain", &["pause", "n:1"]);
}

#[test]
fn residents_registry_is_required_at_the_root() {
    let r = Root::new("registry-root");
    r.add("e:1");
    std::fs::remove_file(r.dir.join("residents.json")).unwrap();
    std::fs::create_dir_all(r.dir.join("other/x")).unwrap();
    std::fs::write(
        r.dir.join("other/x/residents.json"),
        r#"{"residents": [{"id": "solo", "icon": "🦊", "creates_tasks": true}]}"#,
    )
    .unwrap();
    let out = r.run(&["list"]);
    assert_eq!(
        out.status.code(),
        Some(2),
        "a registry in another folder is not read"
    );
    let err = String::from_utf8_lossy(&out.stderr).to_string();
    assert!(err.contains("residents.json"), "{err}");
    r.ok(&["init"]);
    std::fs::write(
        r.dir.join("local/residents.json"),
        r#"{"residents": [{"id": "solo", "icon": "🦊", "creates_tasks": true}]}"#,
    )
    .unwrap();
    r.ok(&["list"]);
    let add = |agent: &str| {
        r.run(&[
            "add",
            "--fingerprint",
            agent,
            "--title",
            "t",
            "--agent",
            agent,
            "--complexity",
            "easy",
        ])
        .status
        .code()
    };
    assert_eq!(add("solo"), Some(0));
    assert_eq!(add("sentinel"), Some(2));
}

#[test]
fn unknown_config_keys_commands_options_and_states_are_refused() {
    let r = Root::new("unknown-inputs");
    r.add("e:1");
    let cfg_path = r.dir.join("config.json");
    let cfg: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&cfg_path).unwrap()).unwrap();
    let mut c = cfg.clone();
    c["colour"] = "blue".into();
    std::fs::write(&cfg_path, c.to_string()).unwrap();
    let out = r.run(&["list"]);
    assert_eq!(out.status.code(), Some(2));
    let err = String::from_utf8_lossy(&out.stderr).to_string();
    assert!(err.contains("unknown key 'colour'"), "{err}");
    std::fs::write(&cfg_path, cfg.to_string()).unwrap();
    for args in [
        &["list", "--colour", "blue"][..],
        &["frobnicate"][..],
        &["update", "1", "--state", "finished"][..],
        &["update", "1", "--colour", "blue"][..],
        &["signal", "note", "a:b", "--title", "t", "--colour"][..],
    ] {
        let out = r.run(args);
        assert_eq!(out.status.code(), Some(2), "{args:?}");
    }
    let out = r.run(&["update", "1", "--state", "finished"]);
    let err = String::from_utf8_lossy(&out.stderr).to_string();
    for state in [
        "proposed",
        "ready",
        "in-progress",
        "in-review",
        "merged",
        "ignored",
        "paused",
    ] {
        assert!(err.contains(state), "{state} missing from {err}");
    }
}

/// Copies the test config into `local/config.json` with changed keys.
fn local_config(r: &Root, extra: serde_json::Value) {
    let mut cfg: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(r.dir.join("config.json")).unwrap()).unwrap();
    for (k, v) in extra.as_object().unwrap() {
        cfg[k] = v.clone();
    }
    std::fs::create_dir_all(r.dir.join("local")).unwrap();
    std::fs::write(r.dir.join("local/config.json"), cfg.to_string()).unwrap();
}

#[test]
fn local_config_replaces_config_json() {
    let r = Root::new("private-config");
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    local_config(&r, serde_json::json!({ "port": port }));
    let mut child = r
        .cmd()
        .args(["serve", "--idle-minutes", "0"])
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let mut line = String::new();
    std::io::BufRead::read_line(
        &mut std::io::BufReader::new(child.stdout.as_mut().unwrap()),
        &mut line,
    )
    .unwrap();
    let _ = child.kill();
    let _ = child.wait();
    assert_eq!(line.trim(), format!("http://127.0.0.1:{port}/"));

    std::fs::write(r.dir.join("local/config.json"), "{ not json").unwrap();
    let out = r.run(&["list"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("local/config.json"));
}

#[test]
fn skills_sync_exit_codes_and_help() {
    let r = Root::new("skills-cli");
    let help = r.ok(&["skills", "sync", "--help"]);
    assert!(
        help.contains("--json") && help.contains("skills_dir"),
        "{help}"
    );
    r.ok(&["skills", "sync"]);
    assert!(r.dir.join("out/routines/captain-watch.md").is_file());
    assert!(r.dir.join("out/skills/skipper/SKILL.md").is_file());
    std::fs::create_dir_all(r.dir.join("harness/skipper")).unwrap();
    let mut decl = r.test_harness();
    decl["skills_dir"] = r.dir.join("harness").display().to_string().into();
    r.set_harness(decl);
    let out = r.run(&["skills", "sync"]);
    assert_eq!(out.status.code(), Some(2), "conflict");
    assert!(String::from_utf8_lossy(&out.stderr).contains("conflict"));
}

#[test]
fn pass_lock_assembles_and_reports_an_outage() {
    use std::os::unix::fs::PermissionsExt;
    let r = Root::new("skills-lock");
    let skill = r.dir.join("local/skills/private/SKILL.md");
    std::fs::create_dir_all(skill.parent().unwrap()).unwrap();
    std::fs::write(&skill, "# Private\n").unwrap();
    std::fs::write(
        r.dir.join("local/residents.json"),
        r#"{"residents": [{"id": "sweeper", "icon": "x", "skill": "private",
            "routine": "sweeper-watch", "notes_signals": true, "creates_tasks": true}]}"#,
    )
    .unwrap();
    std::fs::set_permissions(&skill, std::fs::Permissions::from_mode(0o000)).unwrap();
    if std::fs::read(&skill).is_ok() {
        return; // root reads everything: the unreadable case does not happen.
    }
    r.ok(&["lock", "pass:sweeper-watch"]);
    let open = r.json(&["outage", "list", "--json"]);
    assert_eq!(open[0]["tool"], "csb:skills", "{open}");
    assert!(open[0]["problem"]
        .as_str()
        .unwrap()
        .contains("private/SKILL.md"));
    r.ok(&["unlock", "pass:sweeper-watch"]);

    std::fs::set_permissions(&skill, std::fs::Permissions::from_mode(0o644)).unwrap();
    r.ok(&["lock", "pass:sweeper-watch"]);
    assert_eq!(r.json(&["outage", "list", "--json"]), serde_json::json!([]));
    assert_eq!(
        std::fs::read_to_string(r.dir.join("out/skills/private/SKILL.md")).unwrap(),
        "# Private\n"
    );
    let task = r.add("o:1").to_string();
    r.ok(&["lock", &task]);
}

#[test]
fn private_template_and_vars_render_the_pawn_prompt() {
    let r = Root::new("private-template");
    r.add("g:1");
    local_config(
        &r,
        serde_json::json!({ "vars": { "person": "Pat", "board": "wrong" } }),
    );
    let refused = r.run(&["launch", "g:1", "--mode", "local"]);
    assert_eq!(refused.status.code(), Some(2));
    let err = String::from_utf8_lossy(&refused.stderr);
    assert!(
        err.contains("vars.board") && err.contains("epic_dir"),
        "{err}"
    );
    assert!(r.fake_calls().is_empty(), "no launch with a reserved name");
    local_config(&r, serde_json::json!({ "vars": { "person": "Pat" } }));
    r.ok_as("cli", &["launch", "g:1", "--mode", "local"]);
    common::wait_until("pawn of the base", || r.fake_calls().len() == 1);
    let base = r.fake_calls()[0]["stdin"].as_str().unwrap().to_string();
    assert!(base.contains("You receive a development mission"));

    std::fs::create_dir_all(r.dir.join("local/prompts")).unwrap();
    std::fs::write(
        r.dir.join("local/prompts/pawn.md"),
        "Private template for {person}.\n<task>\n{task}\n</task>\n{board}\n{unknown}\n",
    )
    .unwrap();
    r.add("g:2");
    r.ok_as("cli", &["launch", "g:2", "--mode", "local"]);
    common::wait_until("private pawn", || r.fake_calls().len() == 2);
    let private = r
        .fake_calls()
        .into_iter()
        .map(|c| c["stdin"].as_str().unwrap().to_string())
        .find(|s| s.starts_with("Private template"))
        .unwrap();
    assert!(
        private.starts_with("Private template for Pat.\n"),
        "{private}"
    );
    assert!(
        !private.contains("You receive a development mission"),
        "no line of the base"
    );
    assert!(
        private.contains(env!("CARGO_BIN_EXE_csb")),
        "{{board}} of the engine"
    );
    assert!(private.contains("{unknown}"));
}

/// The launch commands read `local/harness.json`; the others work without it.
#[test]
fn launch_reads_the_harness_declaration() {
    let r = Root::new("harness-cli");
    r.add("h:1");
    let refused = |args: &[&str], needles: &[&str]| {
        let out = r.cmd_as("cli").args(args).output().unwrap();
        let err = String::from_utf8_lossy(&out.stderr).to_string();
        assert_eq!(out.status.code(), Some(2), "{args:?}: {err}");
        for n in needles {
            assert!(err.contains(n), "{args:?}: {n} missing from {err}");
        }
    };
    r.set_harness(serde_json::Value::Null);
    r.ok(&["list"]);
    r.ok(&["show", "1"]);
    r.ok(&["skills", "sync"]);
    refused(
        &["launch", "h:1", "--mode", "local"],
        &["examples/harness/", "local/harness.json"],
    );

    let mut decl = r.test_harness();
    decl["bogus"] = "m".into();
    r.set_harness(decl);
    refused(
        &["launch", "h:1", "--mode", "local"],
        &["local/harness.json", "bogus"],
    );

    let mut decl = r.test_harness();
    decl["bin"] = "absent-csb-test".into();
    r.set_harness(decl);
    refused(
        &["launch", "h:1", "--mode", "local"],
        &["field bin of local/harness.json"],
    );

    // The former format: refused with the new place of its keys, the file intact.
    let former = serde_json::json!({
        "harness": { "bin": "x", "pawn": ["{bin}"], "session": ["{bin}"], "skipper": ["{bin}"],
                     "profiles": { "review": ["{bin}"] } },
        "harness-cloud": { "pawn": ["{bin}", "{prompt}"] }
    });
    r.set_harness(former.clone());
    let places = [
        "models",
        "permissions",
        "roles.review",
        "roles.skipper",
        "cloud.args",
    ];
    refused(&["launch", "h:1", "--mode", "local"], &places);
    let raw = std::fs::read_to_string(r.dir.join("local/harness.json")).unwrap();
    assert_eq!(raw, former.to_string(), "file not changed");

    // A name that the harness does not declare: nothing starts, no lock, no state change.
    r.set_harness(r.test_harness());
    let epic = r.epic("Project", "🧪");
    let private = r.dir.join("local/residents.json");
    let before = r.json(&["show", "1", "--json"]);
    let roles = r#"{"residents": [], "roles": {"pawn": {"model": "huge"},
                    "skipper": {"permissions": "wide"}}}"#;
    std::fs::write(&private, roles).unwrap();
    for mode in ["local", "cloud"] {
        refused(
            &["launch", "h:1", "--mode", mode],
            &["roles.pawn.model", "'huge'", "declared: none"],
        );
    }
    refused(
        &["epic", "launch", &epic.to_string()],
        &[
            "roles.skipper.permissions",
            "'wide'",
            "default, read-only, skipper",
        ],
    );
    let task = r.json(&["show", "1", "--json"]);
    assert_eq!(task["state"], before["state"], "state kept");
    assert_eq!(r.ok(&["locks", "--json"]).trim(), "[]", "no lock");
    std::fs::remove_file(&private).unwrap();
    assert!(r.fake_calls().is_empty(), "no agent launched");

    r.set_harness(r.test_harness());
    let path = r.dir.join("config.json");
    let mut cfg: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    cfg["local"] = serde_json::json!(["{claude}", "-p"]);
    std::fs::write(&path, cfg.to_string()).unwrap();
    refused(
        &["launch", "h:1", "--mode", "local"],
        &["unknown key 'local'"],
    );
    assert!(r.fake_calls().is_empty());
}

/// Specs `harness` "Cloud launch", "Order of the arguments" and "Session without a session id",
/// `team` "Model of the pawns", with a real launch of the fake agent.
#[test]
fn a_pawn_gets_its_command_from_the_harness_and_its_role() {
    let r = Root::new("pawn-command");
    let mut decl = r.test_harness();
    decl["models"] = serde_json::json!({ "strong": ["--model", "s"] });
    decl["options"] = serde_json::json!({ "name": "--name" });
    r.set_harness(decl);
    let roles =
        r#"{"residents": [], "roles": {"pawn": {"model": "strong", "args": ["{root}/x"]}}}"#;
    std::fs::write(r.dir.join("local/residents.json"), roles).unwrap();
    r.add("p:1");
    r.add("p:2");
    let call = |cloud: bool| -> serde_json::Value {
        let find = || {
            let calls = r.fake_calls().into_iter();
            let is_cloud = |c: &serde_json::Value| c["argv"].to_string().contains("\"--cloud\"");
            calls.into_iter().find(|c| is_cloud(c) == cloud)
        };
        wait_until("pawn", || find().is_some());
        find().unwrap()
    };
    let argv = |call: &serde_json::Value| -> Vec<String> {
        let argv = call["argv"].as_array().unwrap().iter();
        argv.map(|a| a.as_str().unwrap().to_string()).collect()
    };
    r.ok_as("cli", &["launch", "p:1", "--mode", "local"]);
    let pawn = call(false);
    let local = argv(&pawn);
    assert_eq!(local[..2], ["-p", "--name"]);
    assert_eq!(local[3..6], ["--model", "s", "--allowedTools"]);
    assert_eq!(local[7..], [format!("{}/x", r.dir.display())]);
    let prompt = pawn["stdin"].as_str().unwrap();
    assert!(prompt.contains("<task>"), "prompt on the standard input");
    let show = r.ok(&["show", "1"]);
    assert!(!show.contains("--resume"), "no id to resume: {show}");
    assert!(!show.contains("claude-session:"), "{show}");

    r.ok_as("cli", &["launch", "p:2", "--mode", "cloud"]);
    let pawn = call(true);
    let cloud = argv(&pawn);
    assert_eq!(cloud[..3], ["--model", "s", "--cloud"]);
    assert_eq!(cloud.len(), 4, "{cloud:?}");
    // The fake agent keeps the first 200 characters of an argument.
    assert!(prompt
        .replace('"', "")
        .starts_with(cloud[3].get(..60).unwrap()));
    assert_eq!(pawn["stdin_bytes"], 0, "nothing on the standard input");
}

/// Without `link_prefix`, the cloud pawn runs and the task gets no link.
#[test]
fn cloud_pawn_without_link_prefix_gets_no_link() {
    let r = Root::new("no-link-prefix");
    r.add("c:1");
    let mut decl = r.test_harness();
    decl["cloud"].as_object_mut().unwrap().remove("link_prefix");
    r.set_harness(decl);
    r.ok_as("cli", &["launch", "c:1", "--mode", "cloud"]);
    wait_until("end of the cloud launcher", || {
        r.ok(&["show", "1"])
            .contains("Cloud session created. Exit code 0.")
    });
    let show = r.ok(&["show", "1"]);
    assert!(!show.contains("Cloud session:"), "{show}");
    assert!(!show.contains("https://claude.ai/code/"), "{show}");
    assert!(!show.contains("Session ended"), "{show}");
    assert_eq!(r.fake_calls().len(), 1);
    assert!(
        r.ok(&["locks"]).contains("pawn, session "),
        "the pawn keeps its lock"
    );
}

/// `{memory_dir}` and `{skills_dir}` of the harness go into the template of a pawn, before `vars`.
#[test]
fn harness_dirs_render_the_pawn_template() {
    let r = Root::new("template-dirs");
    r.add("d:1");
    let mut decl = r.test_harness();
    decl["memory_dir"] = "~/.agent/memory".into();
    r.set_harness(decl);
    std::fs::create_dir_all(r.dir.join("local/prompts")).unwrap();
    std::fs::write(
        r.dir.join("local/prompts/pawn.md"),
        "Memory: `{memory_dir}/notes.md`, skills: {skills_dir}\n",
    )
    .unwrap();
    r.ok_as("cli", &["launch", "d:1", "--mode", "local"]);
    wait_until("pawn", || r.fake_calls().len() == 1);
    assert_eq!(
        r.fake_calls()[0]["stdin"],
        "Memory: `~/.agent/memory/notes.md`, skills: {skills_dir}",
        "missing field: text intact"
    );
}

#[test]
fn closed_stdout_ends_on_sigpipe_without_panic() {
    use std::os::unix::process::ExitStatusExt;
    let r = Root::new("pipe");
    let out = r.run_stdin(
        &[
            "add",
            "--fingerprint",
            "pipe:1",
            "--title",
            "x",
            "--agent",
            "sentinel",
            "--complexity",
            "easy",
            "--facts",
            "@-",
        ],
        &"f".repeat(200_000),
    );
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    for args in [&["list", "--json"][..], &["show", "1"][..]] {
        let mut child = r
            .cmd()
            .args(args)
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        drop(child.stdout.take());
        let out = child.wait_with_output().unwrap();
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(!stderr.contains("panicked"), "{args:?}: {stderr}");
        assert_eq!(
            out.status.signal(),
            Some(libc::SIGPIPE),
            "{args:?}: {stderr}"
        );
    }
}

fn code_and_err(out: &std::process::Output) -> (Option<i32>, String, String) {
    (
        out.status.code(),
        String::from_utf8_lossy(&out.stdout).to_string(),
        String::from_utf8_lossy(&out.stderr).to_string(),
    )
}

#[test]
fn agent_filter_of_list_is_closed() {
    let r = Root::new("list-agent");
    let (code, stdout, stderr) = code_and_err(&r.run(&["list", "--agent", "ghost"]));
    assert_eq!(code, Some(2));
    assert!(stdout.is_empty(), "{stdout}");
    for word in ["--agent", "'ghost'", "lookout", "reviewer", "skipper"] {
        assert!(stderr.contains(word), "{stderr}");
    }
    assert_eq!(
        r.json(&["list", "--agent", "reviewer", "--json"]),
        serde_json::json!([])
    );
    r.add_resident(serde_json::json!({
        "id": "watcher", "icon": "🦉", "notes_signals": true, "creates_tasks": true
    }));
    for fp in ["w:1", "w:2"] {
        r.ok(&[
            "add",
            "--fingerprint",
            fp,
            "--title",
            "t",
            "--agent",
            "watcher",
            "--complexity",
            "easy",
        ]);
    }
    std::fs::copy(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(common::FIXTURE_RESIDENTS),
        r.dir.join("residents.json"),
    )
    .unwrap();
    assert_eq!(
        r.json(&["list", "--agent", "watcher", "--json"])
            .as_array()
            .unwrap()
            .len(),
        2,
        "old tasks of a removed resident"
    );
    let out = r
        .cmd_as("watcher")
        .args(["event", "1", "--body", "x"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
}

#[test]
fn author_of_a_write_is_closed() {
    let r = Root::new("author");
    let id = r.add("a:1").to_string();
    let events = |r: &Root| {
        r.json(&["show", &id, "--json"])["events"]
            .as_array()
            .unwrap()
            .len()
    };
    let before = events(&r);
    let (code, _, stderr) = code_and_err(
        &r.cmd_as("lookut")
            .args(["event", &id, "--body", "seen"])
            .output()
            .unwrap(),
    );
    assert_eq!(code, Some(2));
    for word in [
        "--author",
        "'lookut'",
        "lookout",
        "pawn-40",
        "skipper-12",
        "test",
    ] {
        assert!(stderr.contains(word), "{stderr}");
    }
    assert_eq!(events(&r), before, "nothing written");
    let out = std::process::Command::new(common::CSB)
        .arg("--root")
        .arg(&r.dir)
        .env("CSB_AGENT", "skipper-12")
        .args(["event", &id, "--body", "plan"])
        .output()
        .unwrap();
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    r.ok_as("pawn-40", &["event", &id, "--body", "PR opened"]);
    local_config(
        &r,
        serde_json::json!({ "authors": ["test", "release-script"] }),
    );
    r.ok_as("release-script", &["event", &id, "--body", "deployed"]);
    let ev = r.json(&["show", &id, "--json"])["events"].clone();
    let authors: Vec<&str> = ev
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["author"].as_str().unwrap())
        .collect();
    for a in ["skipper-12", "pawn-40", "release-script"] {
        assert!(authors.contains(&a), "{authors:?}");
    }
}

#[test]
fn authors_of_the_systemd_units_are_accepted() {
    let r = Root::new("systemd-authors");
    let id = r.add("a:1").to_string();
    local_config(&r, serde_json::json!({ "authors": [] }));
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("systemd");
    let mut names: Vec<String> = Vec::new();
    for e in std::fs::read_dir(&dir).unwrap().flatten() {
        let text = std::fs::read_to_string(e.path()).unwrap();
        let words: Vec<&str> = text.split_whitespace().collect();
        for (i, w) in words.iter().enumerate() {
            if *w == "--author" {
                names.push(words[i + 1].to_string());
            }
            if let Some(v) = w.split("CSB_AGENT=").nth(1) {
                names.push(v.trim_matches('"').to_string());
            }
        }
    }
    assert!(names.iter().any(|n| n == "timer"), "{names:?}");
    for name in &names {
        let (code, _, stderr) = code_and_err(
            &r.cmd_as(name)
                .args(["event", &id, "--body", "unit"])
                .output()
                .unwrap(),
        );
        assert_eq!(code, Some(0), "{name}: {stderr}");
    }
}

#[test]
fn filters_of_questions_and_events_are_closed() {
    let r = Root::new("filters");
    let (code, _, stderr) = code_and_err(&r.run(&["questions", "--by", "lookut"]));
    assert_eq!(code, Some(2), "{stderr}");
    assert_eq!(
        r.json(&["questions", "--by", "lookout", "--json"]),
        serde_json::json!([])
    );
    let (code, stdout, stderr) =
        code_and_err(&r.run(&["events", "--since-last", "captian-routine"]));
    assert_eq!(code, Some(2));
    assert!(stdout.is_empty(), "{stdout}");
    assert!(stderr.contains("captain-watch"), "{stderr}");
    for ok in [
        "captain-watch",
        "captain",
        "skipper-3",
        "admiral",
        "collector",
        "auditor",
    ] {
        r.ok(&["events", "--since-last", ok]);
    }
}

#[test]
fn pass_agent_and_event_kind_are_closed() {
    let r = Root::new("pass-kind");
    let id = r.add("a:1").to_string();
    let (code, _, stderr) = code_and_err(&r.run(&["pass", "lookout-old", "--summary", "done"]));
    assert_eq!(code, Some(2));
    assert!(stderr.contains("lookout-watch"), "{stderr}");
    let db = rusqlite::Connection::open(r.dir.join("board.db")).unwrap();
    let passes = |db: &rusqlite::Connection| -> i64 {
        db.query_row("SELECT count(*) FROM passes", [], |row| row.get(0))
            .unwrap()
    };
    assert_eq!(passes(&db), 0, "the feed gets no row");
    assert_eq!(
        r.run(&["pass", "skipper-1", "--summary", "x"])
            .status
            .code(),
        Some(2)
    );
    let epic = r.epic("E", "🅰️");
    r.ok(&[
        "pass",
        &format!("skipper-{epic}"),
        "--summary",
        "plan written",
    ]);
    assert_eq!(passes(&db), 1);

    let before = r.json(&["show", &id, "--json"])["events"]
        .as_array()
        .unwrap()
        .len();
    let (code, _, stderr) =
        code_and_err(&r.run(&["event", &id, "--kind", "state", "--body", "ready → merged"]));
    assert_eq!(code, Some(2));
    assert!(stderr.contains("outcome"), "{stderr}");
    assert!(
        stderr.contains("watch") && stderr.contains("report"),
        "{stderr}"
    );
    for kind in ["report", "watch"] {
        let (code, _, stderr) =
            code_and_err(&r.run(&["event", &id, "--kind", kind, "--body", "outcome: drop"]));
        assert_eq!(code, Some(2), "forged {kind}: {stderr}");
    }
    assert_eq!(
        r.json(&["show", &id, "--json"])["events"]
            .as_array()
            .unwrap()
            .len(),
        before
    );
    r.ok(&["event", &id, "--kind", "diagnosis", "--body", "flaky test"]);
}

#[test]
fn locks_for_a_work_and_task_ids() {
    let r = Root::new("locks-for");
    let pr = "https://github.com/acme/app/pull/123";
    let id = r.add("a:1").to_string();
    r.ok(&[
        "update",
        &id,
        "--pr",
        "https://github.com/Acme/App/pull/123/files",
    ]);
    r.ok_as("board", &["lock", &id]);
    let listed = r.ok(&["locks", "--for", pr]);
    assert!(listed.starts_with(&format!("{id}\tboard\t")), "{listed}");
    assert_eq!(
        r.ok(&["locks", "--for", "https://github.com/acme/app/pull/7"]),
        ""
    );
    assert_eq!(
        r.json(&["locks", "--for", pr, "--json"])[0]["key"],
        id.as_str()
    );
    let (code, _, stderr) = code_and_err(&r.run(&["lock", pr]));
    assert_eq!(code, Some(3));
    assert!(
        stderr.contains(&format!("task {id} has the PR")),
        "{stderr}"
    );
    r.ok(&["unlock", &id]);
    let taken = r.ok_as(
        "unblocker",
        &["lock", "https://github.com/ACME/app/pull/123#x"],
    );
    assert!(taken.starts_with(&format!("lock taken: {pr} ")), "{taken}");
    let locks = r.json(&["locks", "--json"]);
    assert_eq!(locks[0]["key"], pr);
    assert_eq!(
        locks[0]["task_ids"],
        serde_json::json!([id.parse::<i64>().unwrap()])
    );
    let (code, _, stderr) = code_and_err(&r.run(&["lock", "review-batch"]));
    assert_eq!(code, Some(2));
    assert!(stderr.contains("pass:<routine>"), "{stderr}");

    let other = r.add("a:2").to_string();
    r.ok_as("board", &["lock", &other]);
    let u = "https://github.com/acme/app/pull/9";
    r.ok_as("unblocker", &["lock", u]);
    let (code, _, stderr) = code_and_err(&r.run(&["update", &other, "--pr", u]));
    assert_eq!(code, Some(3));
    assert!(stderr.contains(&other) && stderr.contains(u), "{stderr}");
    assert!(r.json(&["show", &other, "--json"])["pr_url"].is_null());
}

#[test]
fn update_traces_its_fields_and_event_get_reads_them() {
    let r = Root::new("edit");
    let id = r.add("edit:1").to_string();
    r.ok_as(
        "sentinel",
        &[
            "update",
            &id,
            "--follow-up",
            "J1\nJ2",
            "--status",
            "J1 created",
        ],
    );
    r.ok_as(
        "sentinel",
        &[
            "update",
            &id,
            "--follow-up",
            "J1\nJ2 done\nJ3",
            "--status",
            "J2 created",
        ],
    );
    r.ok_as("sentinel", &["update", &id, "--status", "J2 created"]);
    let t = r.json(&["show", &id, "--json"]);
    let edits: Vec<&serde_json::Value> = t["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["kind"] == "edit")
        .collect();
    assert_eq!(edits.len(), 2, "same value: no edit event");
    let last = edits[1];
    assert_eq!(last["body"], "Status, Follow-up changed");
    assert_eq!(last["before"]["follow_up"], "J1\nJ2");
    assert_eq!(last["before"]["status"], "J1 created");
    assert!(
        t["events"][0].get("before").is_none(),
        "no before outside an edit event"
    );

    // Forged edit: code 2, nothing written.
    let n = t["events"].as_array().unwrap().len();
    let out = r.run(&["event", &id, "--kind", "edit", "--body", "x"]);
    assert_eq!(out.status.code(), Some(2));
    assert_eq!(
        r.json(&["show", &id, "--json"])["events"]
            .as_array()
            .unwrap()
            .len(),
        n
    );
    // `csb event <task> --body` still adds an event.
    r.ok(&["event", &id, "--body", "still works"]);

    let eid = last["id"].as_i64().unwrap().to_string();
    let one = r.json(&["event", "get", &eid, "--json"]);
    assert_eq!(one["id"], last["id"]);
    assert_eq!(one["before"]["follow_up"], "J1\nJ2");
    let text = r.ok(&["event", "get", &eid]);
    assert!(
        text.contains("Status, Follow-up changed") && text.contains("## Before: Follow-up\nJ1\nJ2"),
        "{text}"
    );
    let created = t["events"][0]["id"].as_i64().unwrap().to_string();
    assert!(r.ok(&["event", "get", &created]).contains("Task created"));
    assert_eq!(r.run(&["event", "get", "9999"]).status.code(), Some(1));
    assert_eq!(
        r.run(&["event", "get", "9999", "--json"]).status.code(),
        Some(1)
    );
}

#[test]
fn show_brief_is_short_and_keeps_the_new_bodies() {
    let r = Root::new("brief");
    let epic = r.epic("Epic b", "🅱️");
    let id = epic.to_string();
    let me = format!("skipper-{epic}");
    for i in 0..10 {
        let body = format!("Old step {i}\n{}", "x".repeat(1024));
        let at = format!("2026-11-01T0{i}:00:00Z");
        r.ok_as(
            &me,
            &[
                "event", &id, "--kind", "progress", "--body", &body, "--at", &at,
            ],
        );
    }
    r.ok_as(&me, &["pass", &me, "--summary", "pass", "--session", ""]);
    std::thread::sleep(std::time::Duration::from_millis(1100));
    r.ok_as(
        "board",
        &["event", &id, "--body", "Operator note after the pass"],
    );
    r.ok_as(
        "admiral",
        &[
            "event",
            &id,
            "--kind",
            "comment",
            "--body",
            "New from the admiral",
        ],
    );

    let full = r.ok_as(&me, &["show", &id]);
    let brief = r.ok_as(&me, &["show", &id, "--brief"]);
    assert!(
        brief.len() * 3 < full.len(),
        "{} vs {}",
        brief.len(),
        full.len()
    );
    assert!(brief.contains("Epic b"), "fields in full");
    assert_eq!(
        brief.matches("Old step").count(),
        10,
        "one line per old event"
    );
    assert!(!brief.contains(&"x".repeat(200)), "old bodies omitted");
    assert!(
        brief.contains("Operator note after the pass") && brief.contains("New from the admiral")
    );
    let lines: Vec<&str> = brief
        .lines()
        .filter(|l| l.starts_with('#') && l.contains(" · "))
        .collect();
    assert!(
        lines[0].contains("New from the admiral") || lines[0].contains("comment"),
        "most recent first: {}",
        lines[0]
    );

    let v: serde_json::Value =
        serde_json::from_str(&r.ok_as(&me, &["show", &id, "--brief", "--json"])).unwrap();
    assert_eq!(v["brief"]["reader"], me.as_str());
    assert!(v["brief"]["last_pass"].is_string());
    let evs = v["events"].as_array().unwrap();
    let old: Vec<&serde_json::Value> = evs.iter().filter(|e| e["kind"] == "progress").collect();
    assert_eq!(old.len(), 10);
    assert!(old
        .iter()
        .all(|e| e.get("body").is_none() && e["full"] == false));
    assert!(old[0]["first_line"]
        .as_str()
        .unwrap()
        .starts_with("Old step 9"));
    assert!(evs
        .iter()
        .any(|e| e["full"] == true && e["body"] == "New from the admiral"));

    // Another reader without a pass sees every body; an unknown reader: code 2.
    let other = r.ok(&["show", &id, "--brief", "--reader", "captain-watch"]);
    assert_eq!(other.matches(&"x".repeat(1024)).count(), 10);
    assert_eq!(
        r.run(&["show", &id, "--brief", "--reader", "Nobody"])
            .status
            .code(),
        Some(2)
    );
}

#[test]
fn last_pass_prints_the_date_of_the_previous_pass() {
    let r = Root::new("last-pass");
    let out = r.run(&["last-pass", "reviewer-watch"]);
    assert_eq!(out.status.code(), Some(1), "never published");
    assert!(out.stdout.is_empty());
    assert_eq!(
        String::from_utf8_lossy(&r.run(&["last-pass", "reviewer-watch", "--json"]).stdout).trim(),
        "null"
    );
    let bad = r.run(&["last-pass", "nobody"]);
    assert_eq!(bad.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&bad.stderr).contains("'nobody'"));
    r.ok_as(
        "reviewer",
        &[
            "pass",
            "reviewer-watch",
            "--summary",
            "first",
            "--session",
            "local_one",
        ],
    );
    let first = r.ok(&["last-pass", "reviewer-watch"]).trim().to_string();
    assert!(first.ends_with('Z') && first.len() == 20, "{first}");
    std::thread::sleep(std::time::Duration::from_millis(1100));
    // A pass of the current session does not count.
    let out = r
        .cmd_as("reviewer")
        .env("CSB_SESSION", "local_two")
        .args(["pass", "reviewer-watch", "--summary", "second"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0));
    let read = |session: &str| {
        let out = r
            .cmd_as("reviewer")
            .env("CSB_SESSION", session)
            .args(["last-pass", "reviewer-watch", "--json"])
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(0));
        serde_json::from_slice::<serde_json::Value>(&out.stdout).unwrap()
    };
    let same = read("local_two");
    assert_eq!(
        (same["at"].as_str(), same["summary"].as_str()),
        (Some(first.as_str()), Some("first"))
    );
    let next = read("local_three");
    assert_eq!(next["summary"], "second");
    assert_eq!(next["session"], "local_two");
    assert_eq!(next["outcome"], "work");
    assert!(next.get("attention").is_none(), "{next}");
    assert_ne!(next["at"].as_str(), Some(first.as_str()));
    // "Quiet pass moves the cursor", "Failed pass does not move the cursor".
    std::thread::sleep(std::time::Duration::from_millis(1100));
    let out = r
        .cmd_as("reviewer")
        .env("CSB_SESSION", "local_four")
        .args(["pass", "reviewer-watch", "--quiet"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0));
    let quiet = read("local_five");
    assert_eq!(quiet["session"], "local_four");
    assert_eq!(quiet["outcome"], "quiet");
    let c = rusqlite::Connection::open(r.dir.join("board.db")).unwrap();
    c.execute_batch(
        "INSERT INTO passes (agent, at, summary, session, outcome) VALUES
           ('reviewer-watch', '2099-01-01T00:00:00Z', 'exit code 1', 'local_six', 'failed'),
           ('reviewer-watch', '2099-01-02T00:00:00Z', 'exit code 0', 'local_seven', 'silent'),
           ('reviewer-watch', '2099-01-03T00:00:00Z', 'in progress', 'local_eight', NULL);",
    )
    .unwrap();
    drop(c);
    assert_eq!(read("local_five")["session"], "local_four");
}

fn out_of(r: &Root, by: &str, args: &[&str]) -> std::process::Output {
    r.cmd_as(by).args(args).output().unwrap()
}

#[test]
fn signal_annotation_cycle() {
    let r = Root::new("annotate");
    for day in ["2026-11-18", "2026-11-19", "2026-11-20"] {
        note(&r, "lookout", "lint:A", day, &["--family", "lint"]);
    }
    let first = "No public equivalent: do not check again.";
    let out = r.ok_as(
        "lookout",
        &["signal", "annotate", "lint:A", "--body", first],
    );
    assert!(out.contains("annotation recorded (1 version(s))"), "{out}");
    assert!(r
        .ok(&["signal", "show", "lint:A"])
        .contains(&format!("lookout):\n{first}")));
    let d = due(&r, &[]);
    assert_eq!(d[0]["annotation"]["body"], first, "{d}");
    let again = r.ok_as(
        "lookout",
        &["signal", "annotate", "lint:A", "--body", first],
    );
    assert!(again.contains("same text, nothing written"), "{again}");
    let file = r.dir.join("annotation.md");
    std::fs::write(&file, "Out of scope: <script>alert(1)</script>\n").unwrap();
    let arg = format!("@{}", file.display());
    r.ok_as(
        "sentinel",
        &["signal", "annotate", "lint:A", "--body", &arg],
    );
    let show = r.ok(&["signal", "show", "lint:A"]);
    assert!(
        show.contains("2 version(s)") && show.contains("<script>"),
        "{show}"
    );
    assert!(!show.contains(first), "the current text only: {show}");
    let history = r.ok(&["signal", "show", "lint:A", "--history"]);
    assert!(
        history.contains(first) && history.contains("· lookout") && history.contains("· sentinel"),
        "{history}"
    );
    let j = r.json(&["signal", "show", "lint:A", "--json", "--history"]);
    assert_eq!(j["annotation_versions"], 2);
    assert_eq!(j["annotation_history"][1]["author"], "lookout");
    let list = r.json(&["signal", "list", "--json", "--all"]);
    assert_eq!(list[0]["annotation"]["author"], "sentinel");

    let unknown = out_of(
        &r,
        "lookout",
        &["signal", "annotate", "sentry:none", "--body", "x"],
    );
    assert_eq!(unknown.status.code(), Some(1));
    for author in ["someone", "test"] {
        let o = out_of(&r, author, &["signal", "annotate", "lint:A", "--body", "x"]);
        assert_eq!(o.status.code(), Some(2), "{author}");
    }
    let empty = out_of(
        &r,
        "lookout",
        &["signal", "annotate", "lint:A", "--body", " "],
    );
    assert_eq!(empty.status.code(), Some(2), "empty body");
    assert_eq!(
        r.json(&["signal", "show", "lint:A", "--json"])["annotation_versions"],
        2,
        "nothing written by the refusals"
    );

    r.ok_as(
        "lookout",
        &[
            "signal",
            "annotate",
            "lint",
            "--body",
            "Family of the linter.",
        ],
    );
    let fam = r.ok(&["signal", "show", "lint"]);
    assert!(
        fam.contains("member: lint:A") && fam.contains("Family of the linter."),
        "{fam}"
    );
    r.ok_as("cli", &["signal", "annotate", "lint:A", "--clear"]);
    assert!(r.json(&["signal", "list", "--json", "--all"])[0]["annotation"].is_null());
    assert!(r
        .ok(&["signal", "show", "lint:A"])
        .contains("annotation: cleared (3 version(s))"));
}

#[test]
fn memory_read_from_a_routine() {
    let r = Root::new("memory-routine");
    let text = "The operator wants one issue per module.";
    r.ok_as("captain", &["memory", "set", "note-issues", "--body", text]);
    // A session of a routine: no `--author`, the author comes from `CSB_AGENT`.
    let routine = |args: &[&str]| {
        std::process::Command::new(env!("CARGO_BIN_EXE_csb"))
            .arg("--root")
            .arg(&r.dir)
            .args(args)
            .env("CSB_AGENT", "captain-watch")
            .output()
            .unwrap()
    };
    let stdout = |args: &[&str]| {
        let o = routine(args);
        assert!(o.status.success(), "{args:?}: {o:?}");
        String::from_utf8(o.stdout).unwrap()
    };

    assert_eq!(stdout(&["memory", "get", "note-issues"]).trim(), text);
    let json = stdout(&["memory", "get", "note-issues", "--json"]);
    assert!(json.contains("\"agent\": \"captain\""), "{json}");
    assert!(stdout(&["memory", "history", "note-issues"]).contains(text));
    let listed = r.ok_as("lookout", &["memory", "list", "--agent", "captain-watch"]);
    assert!(listed.starts_with("captain\tnote-issues\t"), "{listed}");

    for args in [["memory", "get", "absent"], ["memory", "history", "absent"]] {
        let o = routine(&args);
        assert_eq!(o.status.code(), Some(1), "{args:?}");
        let err = String::from_utf8_lossy(&o.stderr);
        assert!(err.contains("no memory entry: captain absent"), "{err}");
    }

    let ghost = routine(&["memory", "get", "note-issues", "--agent", "ghost"]);
    assert_eq!(ghost.status.code(), Some(2));

    for args in [
        &["memory", "set", "x", "--body", "y"][..],
        &["memory", "rm", "note-issues"][..],
    ] {
        assert_eq!(routine(args).status.code(), Some(2), "{args:?}");
    }
    let all = r.json(&["memory", "list", "--json"]);
    assert_eq!(all.as_array().unwrap().len(), 1, "nothing written: {all}");
    assert_eq!(all[0]["body"], text);
}

#[test]
fn memory_cycle() {
    let r = Root::new("memory");
    let text = "The operator wants one issue per module.";
    r.ok_as("lookout", &["memory", "set", "note-issues", "--body", text]);
    assert_eq!(
        r.ok_as(
            "lookout",
            &["memory", "get", "note-issues", "--agent", "lookout"]
        )
        .trim(),
        text
    );
    assert_eq!(
        r.ok_as(
            "reviewer",
            &["memory", "get", "note-issues", "--agent", "lookout"]
        )
        .trim(),
        text,
        "every agent reads every memory"
    );
    let file = r.dir.join("memory.md");
    std::fs::write(&file, "One issue per repo.\nSecond line.\n").unwrap();
    let arg = format!("@{}", file.display());
    r.ok_as("lookout", &["memory", "set", "note-issues", "--body", &arg]);
    assert_eq!(
        r.ok_as("lookout", &["memory", "get", "note-issues"]),
        "One issue per repo.\nSecond line.\n"
    );
    let history = r.ok_as("lookout", &["memory", "history", "note-issues"]);
    assert!(
        history.contains(text) && history.contains("One issue per repo."),
        "{history}"
    );

    let other = out_of(
        &r,
        "reviewer",
        &["memory", "set", "x", "--agent", "lookout", "--body", "y"],
    );
    assert_eq!(other.status.code(), Some(2));
    assert_eq!(
        out_of(&r, "lookout", &["memory", "history", "x"])
            .status
            .code(),
        Some(1),
        "nothing written"
    );
    let cli = out_of(&r, "cli", &["memory", "set", "x", "--body", "y"]);
    assert_eq!(cli.status.code(), Some(2), "the operator names the agent");
    r.ok_as(
        "cli",
        &["memory", "set", "x", "--agent", "lookout", "--body", "y"],
    );

    note(&r, "sentinel", "sentry:A-1", "2026-11-20", &[]);
    let sig = out_of(
        &r,
        "lookout",
        &["memory", "set", "sentry:A-1", "--body", "y"],
    );
    assert_eq!(sig.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&sig.stderr).contains("csb signal annotate"));

    let week = [
        "memory",
        "set",
        "e",
        "--body",
        "for a week",
        "--expires",
        "7d",
        "--now",
        "2026-12-01T00:00:00Z",
    ];
    r.ok_as("lookout", &week);
    let later = ["--now", "2026-12-09T00:00:00Z"];
    let mut get = vec!["memory", "get", "e"];
    get.extend(later);
    assert_eq!(
        out_of(&r, "lookout", &get).status.code(),
        Some(1),
        "expired"
    );
    let mut hist = vec!["memory", "history", "e"];
    hist.extend(later);
    assert!(r.ok_as("lookout", &hist).contains("for a week"));

    r.ok_as(
        "sentinel",
        &[
            "memory",
            "set",
            "lint-old",
            "--body",
            "Lint rule.",
            "--now",
            "2026-10-01T00:00:00Z",
        ],
    );
    let stale = r.json(&[
        "memory",
        "list",
        "--stale",
        "--json",
        "--now",
        "2026-12-03T00:00:00Z",
    ]);
    assert_eq!(stale.as_array().unwrap().len(), 1, "{stale}");
    assert_eq!(stale[0]["key"], "lint-old");
    let text_list = r.ok(&["memory", "list", "--now", "2026-12-03T00:00:00Z"]);
    assert!(
        text_list.contains("lint-old\t2026-10-01T00:00:00Z\tstale"),
        "{text_list}"
    );
    let found = r.json(&["memory", "search", "lint", "--json"]);
    assert_eq!(found[0]["agent"], "sentinel", "{found}");

    r.ok_as("lookout", &["memory", "rm", "note-issues"]);
    assert_eq!(
        out_of(&r, "lookout", &["memory", "get", "note-issues"])
            .status
            .code(),
        Some(1)
    );
    assert!(r
        .ok_as("lookout", &["memory", "history", "note-issues"])
        .contains("(removed)"));
    assert_eq!(
        out_of(&r, "lookout", &["memory", "rm", "note-issues"])
            .status
            .code(),
        Some(1)
    );
}

#[test]
fn open_family_takes_the_note_of_a_skipper() {
    let r = Root::new("open-family");
    let cfg = r.dir.join("config.json");
    let mut v: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&cfg).unwrap()).unwrap();
    v["signals"] = serde_json::json!({ "agents": { "lookout": { "min_days": 3 } },
        "families": { "tool": { "min_days": 1, "owner": "lookout", "open": true } } });
    std::fs::write(&cfg, v.to_string()).unwrap();
    let epic = r.epic("Tools", "🔧");
    let skipper = format!("skipper-{epic}");
    note(
        &r,
        &skipper,
        "tool:make:missing-binary",
        "2026-11-20",
        &["--family", "tool:make"],
    );
    let list = r.json(&["signal", "list", "--json", "--all"]);
    assert_eq!(list[0]["agent"], "lookout", "{list}");
    note(&r, "lookout", "lint:B", "2026-11-20", &[]);
    let d = due(&r, &["--agent", "lookout"]);
    let keys: Vec<&str> = d
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["fingerprint"].as_str().unwrap())
        .collect();
    assert_eq!(
        keys,
        ["tool:make:missing-binary"],
        "family rule over the agent"
    );
    let closed = out_of(
        &r,
        &skipper,
        &[
            "signal", "note", "sentry:X", "--title", "t", "--family", "sentry",
        ],
    );
    assert_eq!(closed.status.code(), Some(2));
    assert_eq!(
        r.json(&["signal", "list", "--json", "--all"])
            .as_array()
            .unwrap()
            .len(),
        2
    );
}

/// Writes `n` open PRs into the snapshot of the PR watch, from the number `from`.
fn open_prs(r: &Root, from: i64, n: i64) {
    let db = rusqlite::Connection::open(r.dir.join("board.db")).unwrap();
    for i in from..from + n {
        db.execute(
            "INSERT INTO prs (pr_key, repo, branch, sha, state, draft, checks, conflict, comments, \
             reviews, threads, thread_comments, seen_at) VALUES (?1, 'acme/app', 'b', 's', 'open', \
             0, 'none', 0, 0, 0, 0, 0, '2026-12-18T00:00:00Z')",
            [format!("https://github.com/acme/app/pull/{i}")],
        )
        .unwrap();
    }
}

/// A simple task in `state`.
/// A task created in `state` by the operator: `add --state` launches no pawn, unlike a go-ahead.
fn task_in(r: &Root, fingerprint: &str, state: &str) -> String {
    r.ok_as(
        "cli",
        &[
            "add",
            "--fingerprint",
            fingerprint,
            "--title",
            "fix: t",
            "--agent",
            "sentinel",
            "--complexity",
            "easy",
            "--state",
            state,
        ],
    )
    .trim()
    .to_string()
}

fn locked(r: &Root, id: &str) -> bool {
    r.json(&["locks", "--json"])
        .as_array()
        .unwrap()
        .iter()
        .any(|l| l["key"] == id)
}

/// Specs `cli` "Arbiter reads the slots" and `agent-launch` "Arbiter at the limit", "Arbiter under
/// the limit", "Operator above the limit", "Subtask at the limit", with the fake claude.
#[test]
fn pr_slots_bind_the_launch_of_an_agent() {
    let r = Root::new("slots");
    let none = r.json(&["slots", "--json"]);
    assert_eq!(
        (&none["max"], &none["free"]),
        (&serde_json::Value::Null, &serde_json::Value::Null)
    );
    r.set_config("open_prs_max", 15.into());
    open_prs(&r, 1, 11);
    for f in ["busy:1", "busy:2"] {
        let id = task_in(&r, f, "in-progress");
        r.ok_as("captain", &["lock", &id, "--note", "pawn, session abc"]);
    }
    let s = r.json(&["slots", "--json"]);
    let expect = serde_json::json!({ "open": 11, "starting": 2, "used": 13, "max": 15, "free": 2 });
    assert_eq!(s, expect);
    assert_eq!(
        r.ok_as("captain", &["slots"]).trim(),
        "13 / 15 PR slots used, 2 free (11 open PRs, 2 pawns without a PR yet)"
    );
    open_prs(&r, 100, 1);
    let t40 = task_in(&r, "t:40", "ready");
    let t41 = task_in(&r, "t:41", "ready");
    r.ok_as("captain", &["launch", &t40, "--mode", "cloud"]);
    assert!(locked(&r, &t40), "the first launch starts a pawn");
    let out = r
        .cmd_as("captain")
        .args(["launch", &t41, "--mode", "cloud"])
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(3), "{err}");
    assert!(err.contains("15 / 15"), "{err}");
    assert!(!locked(&r, &t41), "no lock taken");
    assert_eq!(r.json(&["show", &t41, "--json"])["state"], "ready");
    let pawns = |r: &Root| {
        r.fake_calls()
            .iter()
            .filter(|c| c["agent"].as_str().unwrap().starts_with("pawn-"))
            .count()
    };
    wait_until("one pawn", || pawns(&r) == 1);
    r.ok_as("cli", &["launch", &t41, "--mode", "cloud"]);
    assert!(locked(&r, &t41), "the operator above the limit");
    let epic = r.epic("Slots", "🅰️").to_string();
    r.ok_as("cli", &["epic", "validate", &epic]);
    let sub = r
        .ok_as(
            &format!("skipper-{epic}"),
            &[
                "add",
                "--parent",
                &epic,
                "--fingerprint",
                "sub:13",
                "--title",
                "feat: s",
                "--complexity",
                "easy",
                "--state",
                "ready",
            ],
        )
        .trim()
        .to_string();
    assert_eq!(r.json(&["slots", "--json"])["free"], 0);
    r.ok_as(
        &format!("skipper-{epic}"),
        &["launch", &sub, "--mode", "cloud"],
    );
    assert_eq!(r.json(&["show", &sub, "--json"])["state"], "in-progress");
    wait_until("three pawns", || pawns(&r) == 3);
}

/// Spec `base-team` "Urgent task of a resident": a sensor with `creates_tasks` creates a proposed
/// task from its own finding when it cannot wait; only the operator gives the go-ahead.
#[test]
fn a_sensor_proposes_an_urgent_task() {
    let r = Root::new("urgent-task");
    let id = r
        .ok_as(
            "lookout",
            &[
                "add",
                "--agent",
                "lookout",
                "--fingerprint",
                "advisory:CVE-1",
                "--title",
                "fix(deps): patch the advisory",
                "--complexity",
                "easy",
                "--status",
                "Urgent: the advisory is exploited now and touches the login.",
            ],
        )
        .trim()
        .to_string();
    let t = r.json(&["show", &id, "--json"]);
    assert_eq!(
        (&t["state"], &t["agent"], &t["events"][0]["author"]),
        (&"proposed".into(), &"lookout".into(), &"lookout".into())
    );
    let out = r
        .cmd_as("lookout")
        .args(["update", &id, "--state", "ready"])
        .output()
        .unwrap();
    assert_eq!(
        out.status.code(),
        Some(2),
        "only the operator gives the go-ahead"
    );
    assert_eq!(r.json(&["show", &id, "--json"])["state"], "proposed");
}

/// Spec `tasks` "Go-ahead launches the pawn": the go-ahead of the operator on a proposed task
/// launches its cloud pawn at once, except on a forbidden task, a task with a PR, a task under a
/// lock or when the launch fails; `add --state ready` launches nothing.
#[test]
fn the_go_ahead_of_the_operator_launches_the_pawn() {
    let r = Root::new("go-ahead-pawn");
    let pawns = |r: &Root| {
        r.fake_calls()
            .iter()
            .filter(|c| c["agent"].as_str().unwrap().starts_with("pawn-"))
            .count()
    };
    let go = |id: &str| r.ok_as("cli", &["update", id, "--state", "ready"]);
    let state = |id: &str| r.json(&["show", id, "--json"])["state"].clone();

    let plain = r.add("go:plain").to_string();
    let out = go(&plain);
    assert!(out.contains("pawn: started (cloud)"), "{out}");
    assert!(locked(&r, &plain), "the pawn holds the lock of the task");
    wait_until("one pawn", || pawns(&r) == 1);

    let created = task_in(&r, "go:created", "ready");
    assert!(!locked(&r, &created), "add --state ready launches nothing");

    let forbidden = r
        .ok_as(
            "cli",
            &[
                "add",
                "--fingerprint",
                "go:forbidden",
                "--title",
                "fix: f",
                "--agent",
                "sentinel",
                "--complexity",
                "forbidden",
                "--icon",
                "⛔",
                "--reason",
                "Production data.",
            ],
        )
        .trim()
        .to_string();
    let out = go(&forbidden);
    assert!(
        out.contains("pawn: not started: the task is forbidden"),
        "{out}"
    );

    let with_pr = r.add("go:pr").to_string();
    r.ok(&[
        "update",
        &with_pr,
        "--pr",
        "https://github.com/acme/app/pull/77",
    ]);
    let out = go(&with_pr);
    assert!(
        out.contains("pawn: not started: the task already has a PR"),
        "{out}"
    );

    let held = r.add("go:lock").to_string();
    r.ok_as("captain", &["lock", &held, "--note", "reading it"]);
    let out = go(&held);
    assert!(out.contains("pawn: not started: the lock"), "{out}");

    let mut no_cloud = r.test_harness();
    no_cloud.as_object_mut().unwrap().remove("cloud");
    r.set_harness(no_cloud);
    let failed = r.add("go:fail").to_string();
    let out = go(&failed);
    assert!(out.contains("pawn: not started: launch failed: "), "{out}");
    for id in [&forbidden, &with_pr, &held, &failed] {
        assert_eq!(state(id), "ready", "task {id} stays ready");
    }
    assert!(!locked(&r, &failed));
    std::thread::sleep(std::time::Duration::from_millis(300));
    assert_eq!(pawns(&r), 1, "no other pawn");
}

/// Specs `tasks` "Mission of a second try" and "Task without an earlier try", and `pawn-report`
/// "Prompt names the verdict".
#[test]
fn the_mission_of_a_second_try_names_the_earlier_one() {
    let r = Root::new("second-try");
    let first = r.add("sentry:T").to_string();
    r.ok_as(
        "cli",
        &[
            "update",
            &first,
            "--state",
            "merged",
            "--pr",
            "https://github.com/acme/app/pull/123",
        ],
    );
    assert_eq!(
        r.json(&["show", &first, "--json"])["follows"],
        serde_json::Value::Null
    );
    let out = r
        .cmd_as("sentinel")
        .args(["add", "--follows", &first, "--title", "fix: t"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2), "a sensor adds no follow-up");
    let second = r
        .ok_as(
            "captain",
            &[
                "add",
                "--follows",
                &first,
                "--title",
                "fix: t again",
                "--complexity",
                "easy",
            ],
        )
        .trim()
        .to_string();
    let out = r
        .cmd_as("captain")
        .args(["add", "--follows", &first, "--title", "fix: t"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(3), "already followed");
    assert!(String::from_utf8_lossy(&out.stderr).contains(&format!("task {second}")));
    let listed = r.json(&["list", "--json"]);
    let row = listed
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["id"] == second.parse::<i64>().unwrap())
        .unwrap();
    assert_eq!(row["follows"].to_string(), first);
    let merged_day = r.json(&["show", &first, "--json"])["updated_at"]
        .as_str()
        .unwrap()[..10]
        .to_string();
    r.ok_as("cli", &["launch", &second]);
    wait_until("the pawn", || !r.fake_calls().is_empty());
    let prompt = r.fake_calls()[0]["stdin"].as_str().unwrap().to_string();
    assert!(
        prompt.contains("https://github.com/acme/app/pull/123"),
        "{prompt}"
    );
    assert!(
        prompt.contains(&format!("Outcome: merged on {merged_day}")),
        "{prompt}"
    );
    assert!(prompt.contains("## Earlier try"), "{prompt}");
    assert!(
        !prompt.contains("csb") && !prompt.to_lowercase().contains("board"),
        "{prompt}"
    );
    assert!(prompt.contains("2,000 characters at most"), "{prompt}");
    for part in [
        "what you found",
        "why you stop",
        "split it",
        "change its scope",
        "hand it to a person",
        "drop it",
    ] {
        assert!(prompt.contains(part), "{part}: {prompt}");
    }
}

/// Spec `signals` "Decline a signal" through the CLI, `declined_at` and `declines` in the reads
/// ("Never declined", "Second decline").
#[test]
fn signal_decline_by_the_cli() {
    let r = Root::new("decline");
    for day in ["2026-12-01", "2026-12-02"] {
        r.ok_as(
            "sentinel",
            &[
                "signal",
                "note",
                "sentry:APP-1",
                "--title",
                "Error",
                "--day",
                day,
            ],
        );
    }
    let list = r.json(&["signal", "list", "--all", "--json"]);
    assert_eq!(list[0]["declined_at"], serde_json::Value::Null);
    assert_eq!(list[0]["declines"], 0, "never declined");
    let out = r.ok_as(
        "captain",
        &[
            "signal",
            "decline",
            "sentry:APP-1",
            "--body",
            "Weak: 3 users, no data lost.",
        ],
    );
    assert!(out.contains("sentry:APP-1: declined at "), "{out}");
    let list = r.json(&["signal", "list", "--all", "--json"]);
    assert!(list[0]["declined_at"].is_string(), "{list}");
    assert_eq!(
        list[0]["annotation"]["body"],
        "Weak: 3 users, no data lost."
    );
    assert_eq!(list[0]["annotation"]["author"], "captain");
    assert!(list[0]["muted_at"].is_null(), "not muted");
    for args in [
        ["signal", "decline", "sentry:APP-1", "--body", ""],
        ["signal", "decline", "sentry:NONE", "--body", "x"],
    ] {
        let out = r.cmd_as("captain").args(args).output().unwrap();
        assert_eq!(out.status.code(), Some(2), "{args:?}");
    }
    r.ok_as(
        "captain",
        &["signal", "decline", "sentry:APP-1", "--body", "Still weak."],
    );
    let list = r.json(&["signal", "list", "--all", "--json"]);
    assert_eq!(list[0]["declines"], 2, "{list}");
    let shown = r.json(&["signal", "show", "sentry:APP-1", "--json"]);
    assert_eq!(shown["declines"], 2, "{shown}");
    for day in ["2026-12-03", "2026-12-04", "2026-12-05"] {
        r.ok_as(
            "sentinel",
            &[
                "signal",
                "note",
                "sentry:NEW",
                "--title",
                "Error",
                "--day",
                day,
            ],
        );
    }
    let due = r.json(&["signal", "due", "--json", "--today", "2026-12-05"]);
    let fresh = due
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["fingerprint"] == "sentry:NEW")
        .unwrap();
    assert_eq!(
        (&fresh["declined_at"], &fresh["declines"]),
        (&serde_json::Value::Null, &0.into())
    );
}

/// Spec `cli` (change `epic-write-guard`): "Author of a launched agent". A session that the engine
/// launched carries `CSB_AGENT`; a typed `--author` names the same agent.
#[test]
fn a_launched_agent_signs_with_its_own_name() {
    let r = Root::new("launched-author");
    let epic = r.epic("Plan", "🅰️").to_string();
    let sub: String = r
        .ok_as(
            &format!("skipper-{epic}"),
            &[
                "add",
                "--parent",
                &epic,
                "--fingerprint",
                "s:1",
                "--title",
                "feat: s",
                "--complexity",
                "easy",
            ],
        )
        .trim()
        .to_string();
    let launched = |agent: Option<&str>, args: &[&str]| {
        let mut c = std::process::Command::new(common::CSB);
        c.arg("--root").arg(&r.dir);
        c.env("FAKE_CLAUDE_OUT", &r.fake_out);
        for k in [
            "CSB_AGENT",
            "CSB_SESSION",
            "CLAUDE_CODE_HOST_SESSION_ID",
            "CLAUDE_CODE_SESSION_ID",
        ] {
            c.env_remove(k);
        }
        if let Some(a) = agent {
            c.env("CSB_AGENT", a);
        }
        let out = c.args(args).output().unwrap();
        (
            out.status.code(),
            String::from_utf8_lossy(&out.stderr).to_string(),
        )
    };
    // The routine of the captain in the test registry: `captain-watch`.
    let routine = Some("captain-watch");
    let (code, err) = launched(
        routine,
        &[
            "--author",
            &format!("skipper-{epic}"),
            "update",
            &sub,
            "--state",
            "ready",
        ],
    );
    assert_eq!(code, Some(2), "{err}");
    assert!(err.contains("captain-watch"), "{err}");
    assert_eq!(r.json(&["show", &sub, "--json"])["state"], "proposed");
    let (code, err) = launched(routine, &["--author", "board", "epic", "validate", &epic]);
    assert_eq!(code, Some(2), "{err}");
    let (code, err) = launched(
        routine,
        &[
            "--author",
            "captain",
            "pass",
            "captain-watch",
            "--quiet",
            "--session",
            "",
        ],
    );
    assert_eq!(code, Some(0), "routine signs with its resident: {err}");
    let skipper = format!("skipper-{epic}");
    let (code, err) = launched(
        Some(&skipper),
        &["--author", &skipper, "update", &sub, "--status", "PR open"],
    );
    assert_eq!(code, Some(0), "{err}");
    let (code, err) = launched(None, &["--author", "board", "epic", "validate", &epic]);
    assert_eq!(code, Some(0), "the shell of the operator: {err}");
    // The variable alone signs: the guard decides.
    let (code, _) = launched(Some("captain-watch"), &["update", &sub, "--status", "x"]);
    assert_eq!(code, Some(2));
    // An engine name typed by an agent gives no right on an epic.
    let (code, _) = launched(
        None,
        &[
            "--author",
            &format!("review-{sub}"),
            "update",
            &sub,
            "--status",
            "x",
        ],
    );
    assert_eq!(code, Some(2));
}

/// Change `queued-wakes-tab`: an `in-review` task with a GitHub PR.
fn in_review(r: &Root, fp: &str, pr: &str) -> i64 {
    let id = r.add(fp);
    r.ok_as(
        "cli",
        &[
            "update",
            &id.to_string(),
            "--state",
            "in-review",
            "--pr",
            pr,
        ],
    );
    id
}

/// `csb wakes ask`: "Captain hands a PR to the unblocker", "Asked twice", "Task out of review from
/// the command line", "Captain on a subtask of an epic", "Resident asks its own pass", an unknown
/// task; `csb wakes --past`: "Past bulk from the command line".
#[test]
fn wakes_ask_and_past_bulks() {
    let r = Root::new("wakes-ask");
    r.set_config(
        "pr_watch",
        serde_json::json!([
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fake-pr-watch.sh"),
            "{github}"
        ]),
    );
    let t = in_review(&r, "ask:40", "https://github.com/acme/app/pull/40");
    let code = |author: &str, args: &[&str]| -> (Option<i32>, String, String) {
        let out = r.cmd_as(author).args(args).output().unwrap();
        (
            out.status.code(),
            String::from_utf8_lossy(&out.stdout).to_string(),
            String::from_utf8_lossy(&out.stderr).to_string(),
        )
    };
    let (c, out, err) = code(
        "captain",
        &["wakes", "ask", &t.to_string(), "--pass", "unblock"],
    );
    assert_eq!(c, Some(0), "{err}");
    let first: i64 = out
        .trim()
        .strip_prefix("queued: wake ")
        .unwrap()
        .parse()
        .unwrap();
    let w = r.json(&["wakes", "--json"]);
    assert_eq!(
        (
            w[0]["agent"].as_str(),
            w[0]["kind"].as_str(),
            w[0]["id"].as_i64()
        ),
        (Some("unblocker"), Some("unblock-asked"), Some(first))
    );
    assert!(r.json(&["show", &t.to_string(), "--json"])["events"]
        .as_array()
        .unwrap()
        .iter()
        .any(|e| e["kind"] == "unblock" && e["author"] == "captain"));
    let (c, out, _) = code(
        "cli",
        &[
            "wakes",
            "ask",
            &t.to_string(),
            "--pass",
            "unblock",
            "--json",
        ],
    );
    assert_eq!(c, Some(0));
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v, serde_json::json!({ "wake_id": first, "queued": false }));
    let (c, out, _) = code(
        "cli",
        &["wakes", "ask", &t.to_string(), "--pass", "unblock"],
    );
    assert_eq!(
        (c, out.trim()),
        (Some(0), format!("already queued: wake {first}").as_str())
    );
    assert_eq!(r.json(&["wakes", "--json"]).as_array().unwrap().len(), 1);
    // Refusals: code 2 and nothing recorded, code 1 for an unknown task.
    let ready = r.add("ask:41");
    r.ok_as("cli", &["update", &ready.to_string(), "--state", "ready"]);
    let (c, _, _) = code(
        "cli",
        &["wakes", "ask", &ready.to_string(), "--pass", "review"],
    );
    assert_eq!(c, Some(2));
    let other = in_review(&r, "ask:42", "https://github.com/acme/app/pull/42");
    let (c, _, err) = code(
        "unblocker",
        &["wakes", "ask", &other.to_string(), "--pass", "unblock"],
    );
    assert_eq!(c, Some(2), "a resident does not ask its own pass");
    assert!(err.contains("captain"), "{err}");
    let (c, _, err) = code("cli", &["wakes", "ask", "999", "--pass", "unblock"]);
    assert_eq!(c, Some(1), "{err}");
    let (c, _, err) = code("cli", &["wakes", "ask", &t.to_string(), "--pass", "merge"]);
    assert_eq!(c, Some(2), "{err}");
    let e: i64 = r
        .ok_as("cli", &["epic", "add", "--title", "Plan", "--emoji", "🧭"])
        .trim()
        .parse()
        .unwrap();
    let k: i64 = r
        .ok_as(
            "cli",
            &[
                "add",
                "--parent",
                &e.to_string(),
                "--fingerprint",
                "kid:13",
                "--title",
                "feat: kid",
                "--complexity",
                "easy",
            ],
        )
        .trim()
        .parse()
        .unwrap();
    r.ok_as(
        "cli",
        &[
            "update",
            &k.to_string(),
            "--state",
            "in-review",
            "--pr",
            "https://github.com/acme/app/pull/13",
        ],
    );
    let events = r.json(&["show", &k.to_string(), "--json"])["events"]
        .as_array()
        .unwrap()
        .len();
    let (c, _, err) = code(
        "captain",
        &["wakes", "ask", &k.to_string(), "--pass", "unblock"],
    );
    assert_eq!(c, Some(2));
    assert!(err.contains(&format!("skipper-{e}")), "{err}");
    assert_eq!(
        r.json(&["show", &k.to_string(), "--json"])["events"]
            .as_array()
            .unwrap()
            .len(),
        events,
        "no event"
    );
    assert_eq!(
        r.json(&["wakes", "--json"]).as_array().unwrap().len(),
        1,
        "no wake"
    );
    // The tick delivers the request: one line per agent of the bulk.
    assert_eq!(r.ok(&["wakes", "--past"]), "no past bulk\n");
    let tick = r.cmd_as("timer").args(["tick"]).output().unwrap();
    assert_eq!(
        tick.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&tick.stdout)
    );
    let past = r.ok(&["wakes", "--past"]);
    let line: Vec<&str> = past.lines().next().unwrap().split('\t').collect();
    assert_eq!(line.len(), 5, "{past}");
    assert_eq!((line[1], line[2]), ("unblocker", "delivered"), "{past}");
    assert!(line[3].starts_with("session "), "{past}");
    assert_eq!(line[4], "unblock-asked 1");
    let bulks = r.json(&["wakes", "--past", "--json"]);
    assert_eq!(bulks[0]["agents"][0]["wakes"][0]["id"], first);
}

/// A question about a signal: who asks, what it carries, the duplicate rule and the reads.
// spec: questions / Question about a signal / Signal without a URL
// spec: questions / Question about a signal / Family
// spec: questions / Question about a signal / Unknown signal
// spec: questions / Question about a signal / Signal and task
// spec: questions / Shape of a question / Nothing to attach to
// spec: questions / No open duplicate / Question asked again on a signal
// spec: questions / No open duplicate / Other questions on the same signal
#[test]
fn question_about_a_signal() {
    let r = Root::new("ask-signal");
    r.add("e:1");
    for key in ["tool:x", "tool:y"] {
        r.ok_as(
            "lookout",
            &["signal", "note", key, "--title", "t", "--family", "tool:f"],
        );
    }
    let ask = |who: &str, args: &[&str]| r.cmd_as(who).arg("ask").args(args).output().unwrap();
    let first = ask("lookout", &["--signal", "tool:x", "--question", "Keep it?"]);
    assert_eq!(first.status.code(), Some(0));
    let id = String::from_utf8_lossy(&first.stdout).trim().to_string();
    let q = r.json(&["questions", "--json"])[0].clone();
    assert_eq!(
        (&q["signal"], &q["task_id"], &q["ref"]),
        (&json!("tool:x"), &json!(null), &json!(null))
    );
    assert!(r.ok(&["questions"]).contains("\ttool:x\tKeep it?"));

    let again = ask("lookout", &["--signal", "tool:x", "--question", "Keep it?"]);
    assert_eq!(again.status.code(), Some(3), "same author, text and signal");
    assert_eq!(String::from_utf8_lossy(&again.stdout).trim(), id);
    for (who, signal, text) in [
        ("lookout", "tool:x", "Who owns it?"),
        ("reviewer", "tool:x", "Keep it?"),
        ("lookout", "tool:y", "Keep it?"),
        ("lookout", "tool:f", "Keep it?"),
    ] {
        let out = ask(who, &["--signal", signal, "--question", text]);
        assert_eq!(out.status.code(), Some(0), "{who} {signal} {text}");
    }
    let list = r.json(&["questions", "--json"]);
    assert_eq!(list.as_array().unwrap().len(), 5);
    assert_eq!(list[4]["signal"], "tool:f", "the key of the family");

    let unknown = ask("lookout", &["--signal", "nothing:here", "--question", "q"]);
    assert_eq!(unknown.status.code(), Some(1));
    let nothing = ask("lookout", &["--question", "q"]);
    assert_eq!(nothing.status.code(), Some(2));
    let err = String::from_utf8_lossy(&nothing.stderr).to_string();
    assert!(
        err.contains("task") && err.contains("--ref") && err.contains("--signal"),
        "{err}"
    );
    assert_eq!(
        r.json(&["questions", "--json"]).as_array().unwrap().len(),
        5
    );

    let both = ask(
        "lookout",
        &["1", "--signal", "tool:x", "--question", "On 1?"],
    );
    assert_eq!(both.status.code(), Some(0));
    let q = r.json(&["questions", "--json"])[5].clone();
    assert_eq!((&q["task_id"], &q["signal"]), (&json!(1), &json!("tool:x")));
}

// spec: questions / Questions in the read of a signal / Answer read from the signal
#[test]
fn signal_show_gives_its_questions_and_their_answers() {
    let r = Root::new("ask-signal-show");
    for key in ["tool:x", "tool:y"] {
        r.ok_as(
            "lookout",
            &["signal", "note", key, "--title", "t", "--family", "tool:f"],
        );
    }
    let ask = |key: &str| {
        r.ok_as(
            "lookout",
            &["ask", "--signal", key, "--question", "Keep it?"],
        )
        .trim()
        .to_string()
    };
    let (on_signal, on_family) = (ask("tool:x"), ask("tool:f"));
    for id in [&on_signal, &on_family] {
        r.ok(&["answer", id, "--text", "Drop it"]);
    }
    for key in ["tool:x", "tool:f"] {
        let text = r.ok(&["signal", "show", key]);
        assert!(
            text.contains("Keep it?") && text.contains("Drop it"),
            "{text}"
        );
        let j = r.json(&["signal", "show", key, "--json"]);
        assert_eq!(j["questions"].as_array().unwrap().len(), 1, "{key}");
        assert_eq!(j["questions"][0]["answer"], "Drop it");
    }
    assert_eq!(
        r.json(&["signal", "show", "tool:y", "--json"])["questions"],
        json!([])
    );
}
