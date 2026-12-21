//! `csb outcome` and `csb report` through the CLI, on a test database and fixed days.

mod common;

use common::Root;
use serde_json::Value;

fn db(r: &Root) -> rusqlite::Connection {
    rusqlite::Connection::open(r.dir.join("board.db")).unwrap()
}

/// Creates a task with a PR, moves it to `merged` and dates its merge.
fn merged(r: &Root, fingerprint: &str, title: &str, pr: u32, at: &str) -> i64 {
    let url = format!("https://github.com/acme/app/pull/{pr}");
    let id: i64 = r
        .ok(&[
            "add",
            "--fingerprint",
            fingerprint,
            "--title",
            title,
            "--agent",
            "sentinel",
            "--complexity",
            "easy",
            "--state",
            "in-review",
            "--pr",
            &url,
        ])
        .trim()
        .parse()
        .unwrap();
    r.ok(&["update", &id.to_string(), "--state", "merged"]);
    db(r)
        .execute(
            "UPDATE events SET at = ?1 WHERE task_id = ?2 AND kind = 'state'",
            rusqlite::params![at, id],
        )
        .unwrap();
    id
}

fn note(r: &Root, fingerprint: &str, day: &str, extra: &[&str]) {
    let mut args = vec![
        "signal",
        "note",
        fingerprint,
        "--title",
        "Error 500",
        "--day",
        day,
    ];
    args.extend_from_slice(extra);
    r.ok_as("sentinel", &args);
}

fn outcome(r: &Root, today: &str) -> Value {
    r.json(&["outcome", "--json", "--today", today])
}

fn result_of(v: &Value, id: i64) -> (String, bool) {
    let o = v["results"]
        .as_array()
        .unwrap()
        .iter()
        .find(|o| o["task_id"] == id)
        .unwrap();
    (
        o["result"].as_str().unwrap().to_string(),
        o["changed"].as_bool().unwrap(),
    )
}

#[test]
fn help_and_empty_base() {
    let r = Root::new("outcome-empty");
    for cmd in ["collect", "outcome", "report"] {
        assert_eq!(r.run(&[cmd, "--help"]).status.code(), Some(0), "{cmd}");
    }
    let v = outcome(&r, "2026-11-20");
    assert_eq!(v["results"], serde_json::json!([]));
    assert_eq!(v["rules"]["grace_days"], 2);
    let md = r.ok(&["report", "--week", "--today", "2026-11-20"]);
    assert!(
        md.starts_with("# Summary from 16 November 2026 to 20 November 2026"),
        "{md}"
    );
    assert_eq!(
        r.run(&["report", "--since", "2030-01-01"]).status.code(),
        Some(2)
    );
}

#[test]
fn outcome_cycle_by_the_cli() {
    let r = Root::new("outcome");
    let gone = merged(
        &r,
        "sentry:GONE",
        "fix: error gone",
        1,
        "2026-11-02T10:00:00Z",
    );
    let back = merged(
        &r,
        "sentry:BACK",
        "fix: error that comes back",
        2,
        "2026-11-02T10:00:00Z",
    );
    let none = merged(
        &r,
        "perf:none",
        "perf: no signal",
        3,
        "2026-11-02T10:00:00Z",
    );
    note(&r, "sentry:GONE", "2026-11-01", &[]);
    note(&r, "sentry:GONE", "2026-11-03", &[]);
    note(
        &r,
        "other:BACK",
        "2026-11-01",
        &["--task", &back.to_string()],
    );

    let v = outcome(&r, "2026-11-11");
    for id in [gone, back, none] {
        assert_eq!(result_of(&v, id), ("pending".into(), false));
    }
    assert_eq!(v["counts"]["pending"], 3);

    let v = outcome(&r, "2026-11-12");
    assert_eq!(result_of(&v, gone), ("confirmed".into(), true));
    assert_eq!(result_of(&v, back), ("confirmed".into(), true));
    assert_eq!(result_of(&v, none), ("no-proof".into(), true));
    let v = outcome(&r, "2026-11-12");
    assert!(
        v["results"]
            .as_array()
            .unwrap()
            .iter()
            .all(|o| o["changed"] == false),
        "second pass: nothing changes"
    );
    let n: i64 = db(&r)
        .query_row("SELECT count(*) FROM outcomes", [], |x| x.get(0))
        .unwrap();
    assert_eq!(n, 3);

    note(&r, "other:BACK", "2026-11-16", &[]);
    let v = outcome(&r, "2026-11-16");
    assert_eq!(result_of(&v, back), ("persistent".into(), true));
    assert_eq!(v["closed"], serde_json::json!([]), "{v}");
    outcome(&r, "2026-11-17");
    let qs = r.json(&["questions", "--by", "auditor", "--json"]);
    assert_eq!(qs, serde_json::json!([]), "no question of the auditor");
    let show = r.json(&["show", &back.to_string(), "--json"]);
    assert_eq!(show["state"], "merged");
    let events = show["events"].as_array().unwrap();
    assert_eq!(
        events
            .iter()
            .filter(|e| e["kind"] == "outcome" && e["author"] == "auditor")
            .count(),
        1
    );

    // Spec `signals` "The fix did not hold": the signal goes back to the due list.
    note(&r, "other:BACK", "2026-11-17", &[]);
    note(&r, "other:BACK", "2026-11-18", &[]);
    let due = r.json(&["signal", "due", "--json", "--today", "2026-11-18"]);
    let entry = due
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["fingerprint"] == "other:BACK")
        .unwrap_or_else(|| panic!("{due}"));
    assert_eq!(
        (&entry["reason"], &entry["task_id"]),
        (&"persistent".into(), &back.into())
    );

    // Spec `tasks` "Second try after a merge": the arbiter adds a follow-up task.
    let second: i64 = r
        .ok_as(
            "captain",
            &[
                "add",
                "--follows",
                &back.to_string(),
                "--title",
                "fix: error that comes back, second try",
                "--complexity",
                "easy",
                "--state",
                "ready",
            ],
        )
        .trim()
        .parse()
        .unwrap();
    let t = r.json(&["show", &second.to_string(), "--json"]);
    assert_eq!(
        (&t["fingerprint"], &t["follows"], &t["agent"], &t["state"]),
        (
            &"sentry:BACK#2".into(),
            &back.into(),
            &"sentinel".into(),
            &"ready".into()
        )
    );
    let text = r.ok(&["show", &second.to_string()]);
    assert!(text.contains("## Earlier try"), "{text}");
    assert!(
        text.contains("https://github.com/acme/app/pull/2"),
        "{text}"
    );
    assert!(text.contains("Outcome: merged on 2026-11-02"), "{text}");
    let due = r.json(&["signal", "due", "--json", "--today", "2026-11-18"]);
    assert!(
        due.as_array()
            .unwrap()
            .iter()
            .all(|e| e["fingerprint"] != "other:BACK"),
        "the second try at work: {due}"
    );
    let shown = r.json(&[
        "signal",
        "show",
        "other:BACK",
        "--json",
        "--today",
        "2026-11-18",
    ]);
    assert_eq!(shown["linked_task"], second);
    let first = r.json(&["show", &back.to_string(), "--json"]);
    assert_eq!(
        (&first["state"], &first["followed_by"]),
        (&"merged".into(), &second.into())
    );

    let md = r.ok(&["report", "--week", "--today", "2026-11-04"]);
    assert!(md.contains("## Merged PRs: 3"), "{md}");
    assert!(
        md.contains("- [fix: error gone](https://github.com/acme/app/pull/1)"),
        "{md}"
    );
    let md = r.ok(&["report", "--since", "2026-11-09", "--today", "2026-11-19"]);
    assert!(md.contains("- Confirmed: [fix: error gone]"), "{md}");
    assert!(
        md.contains("- Not confirmed: [fix: error that comes back]"),
        "{md}"
    );
    let j = r.json(&[
        "report",
        "--json",
        "--since",
        "2026-11-09",
        "--today",
        "2026-11-19",
    ]);
    assert_eq!(j["confirmed"].as_array().unwrap().len(), 1);
    assert_eq!(j["persistent"].as_array().unwrap().len(), 1);
}
