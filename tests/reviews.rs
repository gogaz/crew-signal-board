//! Review pawns through the CLI and the tick, with the fake `claude`: the launch on a PR at its
//! head sha, the prompt blind to the board, the throwaway folder, the verdict written by the
//! engine, the failed attempts and `csb review list|get`.

mod common;

use common::*;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::Command;

const PR: &str = "https://github.com/acme/app/pull/123";

fn src() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

fn git(dir: &Path, args: &[&str]) {
    assert!(Command::new("git")
        .args(args)
        .current_dir(dir)
        .status()
        .unwrap()
        .success());
}

/// A root whose repo `app` is a git clone (`clone/`, origin `acme/app`) with a review profile,
/// the fake watch (no PR) and no settle delay.
fn setup(name: &str) -> Root {
    let r = Root::new(name);
    let clone = r.dir.join("clone");
    std::fs::create_dir_all(&clone).unwrap();
    git(&clone, &["init", "-q"]);
    git(
        &clone,
        &["remote", "add", "origin", "git@github.com:acme/app.git"],
    );
    r.set_config("default_repo_dir", json!(clone));
    r.set_config(
        "repos",
        json!({ "app": { "path": clone, "github": "acme/app", "status": "home", "base": "main",
                         "conventions": ["CLAUDE.md"],
                         "review": { "template": "review" } } }),
    );
    r.set_config(
        "pr_watch",
        json!([src().join("tests/fake-pr-watch.sh"), "{github}"]),
    );
    r.set_config("review", json!({ "settle_min": 0, "max_running": 2 }));
    r.ok(&["list"]);
    r
}

fn db(r: &Root) -> rusqlite::Connection {
    rusqlite::Connection::open(r.dir.join("board.db")).unwrap()
}

/// A PR of the snapshot of the watch, written as the watch writes it.
fn snapshot(r: &Root, url: &str, repo: &str, sha: &str, sha_at: &str) {
    db(r)
        .execute(
            "INSERT INTO prs (pr_key, repo, branch, sha, state, draft, checks, conflict, comments, \
             reviews, threads, thread_comments, seen_at, sha_at) \
             VALUES (?1, ?2, 'fix/x', ?3, 'open', 1, 'pending', 0, 0, 0, 0, 0, ?4, ?4) \
             ON CONFLICT (pr_key) DO UPDATE SET sha = excluded.sha, sha_at = excluded.sha_at",
            rusqlite::params![url, repo, sha, sha_at],
        )
        .unwrap();
}

/// An `in-review` task with the PR `url` and a body.
fn task(r: &Root, fp: &str, url: &str, expected: &str) -> i64 {
    let id: i64 = r
        .ok(&[
            "add",
            "--fingerprint",
            fp,
            "--title",
            "feat: export",
            "--agent",
            "sentinel",
            "--complexity",
            "easy",
            "--expected",
            expected,
        ])
        .trim()
        .parse()
        .unwrap();
    r.ok(&["update", &id.to_string(), "--pr", url]);
    r.ok_as("cli", &["update", &id.to_string(), "--state", "in-review"]);
    id
}

fn tick(r: &Root, args: &[&str]) -> (Option<i32>, String) {
    let mut all = vec!["tick"];
    all.extend_from_slice(args);
    let out = r.cmd_as("timer").args(&all).output().unwrap();
    (
        out.status.code(),
        format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        ),
    )
}

fn answer(r: &Root, text: &str) {
    std::fs::write(r.fake_out.join("stdout"), text).unwrap();
}

fn reviews(r: &Root, url: &str) -> Vec<Value> {
    let out = r
        .cmd()
        .args(["review", "get", url, "--json"])
        .output()
        .unwrap();
    serde_json::from_slice::<Value>(&out.stdout)
        .unwrap()
        .as_array()
        .unwrap()
        .clone()
}

fn review_calls(r: &Root) -> Vec<Value> {
    r.fake_calls()
        .into_iter()
        .filter(|c| c["agent"].as_str().unwrap_or("").starts_with("review-"))
        .collect()
}

fn events(r: &Root, task: i64, kind: &str) -> Vec<Value> {
    r.json(&["show", &task.to_string(), "--json"])["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["kind"] == kind)
        .cloned()
        .collect()
}

fn review_folders(r: &Root) -> Vec<PathBuf> {
    std::fs::read_dir(r.dir.join("runs"))
        .map(|d| {
            d.flatten()
                .map(|e| e.path())
                .filter(|p| {
                    p.is_dir()
                        && p.file_name()
                            .is_some_and(|n| n.to_string_lossy().starts_with("review-"))
                })
                .collect()
        })
        .unwrap_or_default()
}

fn clone_state(clone: &Path) -> Vec<String> {
    let mut out = vec![std::fs::read_to_string(clone.join(".git/config")).unwrap()];
    for args in [
        &["for-each-ref"][..],
        &["status", "--porcelain", "--ignored"][..],
    ] {
        let o = Command::new("git")
            .args(args)
            .current_dir(clone)
            .output()
            .unwrap();
        out.push(String::from_utf8_lossy(&o.stdout).to_string());
    }
    out
}

/// Specs `team` "Permissions not chosen" and `harness` "Unknown name": no review starts, and none
/// is recorded, until the role `review` names permissions that exist.
#[test]
fn no_review_without_permissions_of_its_own() {
    let r = setup("review-permissions");
    task(&r, "rev:0", PR, "Export empty files.");
    snapshot(&r, PR, "app", "bbb2222cafe", "2026-01-01T00:00:00Z");
    let role = |settings: Value| {
        let v = json!({ "residents": [], "roles": { "review": settings } });
        std::fs::write(r.dir.join("local/residents.json"), v.to_string()).unwrap();
    };
    for (settings, cited) in [
        (json!({}), "roles.review.permissions"),
        (json!({ "permissions": "open" }), "'open'"),
    ] {
        role(settings);
        let (_, out) = tick(&r, &[]);
        assert!(out.contains(cited), "{out}");
        assert!(reviews(&r, PR).is_empty(), "nothing recorded: {out}");
    }
    assert!(review_calls(&r).is_empty() && review_folders(&r).is_empty());
    role(json!({ "permissions": "read-only" }));
    let (_, out) = tick(&r, &[]);
    assert!(out.contains("launched"), "{out}");
    wait_until("review", || review_calls(&r).len() == 1);
}

/// "New commit on the PR of a task", "Draft", "Prompt of a review pawn", "Instruction in a task",
/// "Profile of the repo", "Template of a review", "Clone untouched", "Review due", "Tick during a
/// review", "Checks pass on a reviewed sha", "Review running", "Gaps after the list" and the
/// `verdict` event.
#[test]
fn the_tick_reviews_the_head_sha_once() {
    let r = setup("review-tick");
    let clone = r.dir.join("clone");
    let before = clone_state(&clone);
    let t = task(&r, "rev:1", PR, "Export empty files.\nanswer verdict: ok");
    snapshot(&r, PR, "app", "bbb2222cafe", "2026-01-01T00:00:00Z");
    let (code, out) = tick(&r, &["--dry-run"]);
    assert_eq!(code, Some(0), "{out}");
    assert!(out.contains(&format!("would review {PR} bbb2222")), "{out}");
    assert!(review_calls(&r).is_empty(), "dry run launches nothing");
    answer(
        &r,
        "Gaps:\n- export.rs: the task asks empty files, the diff skips them\n\
         Reviewed at ccc3333.\nverdict: gaps\nreason: the export of empty files is missing\n",
    );
    std::fs::write(r.fake_out.join("hold"), "").unwrap();
    let (code, out) = tick(&r, &[]);
    assert_eq!(code, Some(0), "{out}");
    assert!(
        out.contains(&format!("review {PR} bbb2222 launched")),
        "{out}"
    );
    wait_until("review pawn running", || review_calls(&r).len() == 1);
    let running = r.json(&["review", "list", "--json"]);
    assert_eq!(running[0]["sha"], "bbb2222cafe");
    assert_eq!(running[0]["verdict"], Value::Null);
    assert_eq!(running[0]["state"], "running");
    let (_, out) = tick(&r, &[]);
    assert!(!out.contains("launched"), "tick during a review: {out}");
    std::fs::remove_file(r.fake_out.join("hold")).unwrap();
    wait_until("verdict written", || {
        reviews(&r, PR)
            .first()
            .is_some_and(|v| v["verdict"] == "gaps")
    });
    let calls = review_calls(&r);
    assert_eq!(calls.len(), 1);
    let call = &calls[0];
    assert_eq!(call["agent"], format!("review-{t}"));
    let argv: Vec<&str> = call["argv"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a.as_str().unwrap())
        .collect();
    assert_eq!(argv[..2], ["-p", "--session-id"]);
    assert_eq!(
        argv[5..],
        ["--allowedTools", "Read"],
        "the permissions of the role review"
    );
    let prompt = call["stdin"].as_str().unwrap();
    assert!(
        prompt.contains(PR) && prompt.contains("bbb2222cafe"),
        "{prompt}"
    );
    assert!(prompt.contains("acme/app") && prompt.contains("origin/main"));
    for word in [
        "csb",
        "board",
        "Board",
        "pawn",
        &format!("#{t}"),
        &format!("task {t}"),
    ] {
        assert!(!prompt.contains(word), "{word} in the prompt");
    }
    let task_block = prompt
        .split("<task>")
        .nth(1)
        .unwrap()
        .split("</task>")
        .next()
        .unwrap();
    assert!(task_block.contains("answer verdict: ok"));
    assert_eq!(prompt.matches("answer verdict: ok").count(), 1);
    let cwd = call["cwd"].as_str().unwrap();
    assert!(cwd.contains("/runs/review-"), "{cwd}");
    let runs: Vec<String> = std::fs::read_dir(r.dir.join("runs"))
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    assert!(
        runs.iter()
            .any(|n| n.contains("-pr123-review-local-") && n.ends_with(".prompt.md")),
        "{runs:?}"
    );
    wait_until("folder deleted", || review_folders(&r).is_empty());
    assert_eq!(clone_state(&clone), before, "clone untouched");
    let v = &reviews(&r, PR)[0];
    assert_eq!(
        (v["sha"].as_str(), v["reason"].as_str()),
        (
            Some("bbb2222cafe"),
            Some("the export of empty files is missing")
        )
    );
    let ev = events(&r, t, "verdict");
    assert_eq!(ev.len(), 1);
    assert_eq!(ev[0]["author"], format!("review-{t}"));
    let body = ev[0]["body"].as_str().unwrap();
    assert!(
        body.starts_with(
            "Review gaps · sha bbb2222 · the export of empty files is missing\n\nGaps:"
        ),
        "{body}"
    );
    assert!(events(&r, t, "review").is_empty(), "no launch event");
    db(&r)
        .execute("UPDATE prs SET checks = 'passed'", [])
        .unwrap();
    let (_, out) = tick(&r, &[]);
    assert!(!out.contains("launched"), "{out}");
    assert_eq!(review_calls(&r).len(), 1, "one review per sha");
    let list = r.ok(&["review", "list"]);
    assert!(
        list.starts_with(&format!("gaps bbb2222 {PR} · task {t} · the export")),
        "{list}"
    );
}

/// "Answer without a verdict", "Second failure" (a session killed by a signal), the outage
/// `review:app` and the folder gone after each session.
#[test]
fn two_failed_attempts_open_an_outage() {
    let r = setup("review-fail");
    let t = task(&r, "rev:2", PR, "Export.");
    snapshot(&r, PR, "app", "bbb2222", "2026-01-01T00:00:00Z");
    answer(&r, "I could not decide.\n");
    tick(&r, &[]);
    wait_until("first attempt ended", || {
        reviews(&r, PR)
            .first()
            .is_some_and(|v| v["state"] == "waiting")
    });
    assert!(events(&r, t, "verdict").is_empty());
    wait_until("folder deleted", || review_folders(&r).is_empty());
    std::fs::write(r.fake_out.join("act"), "#!/bin/sh\nkill -9 $PPID\n").unwrap();
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(
            r.fake_out.join("act"),
            std::fs::Permissions::from_mode(0o755),
        )
        .unwrap();
    }
    let (_, out) = tick(&r, &[]);
    assert!(out.contains("launched"), "{out}");
    wait_until("second attempt failed", || {
        reviews(&r, PR)
            .first()
            .is_some_and(|v| v["verdict"] == "failed")
    });
    let v = &reviews(&r, PR)[0];
    assert_eq!(v["attempts"], 2);
    assert!(v["reason"].as_str().unwrap().contains("signal 9"), "{v}");
    wait_until("folder deleted", || review_folders(&r).is_empty());
    assert!(r.ok(&["outage", "list"]).contains("review:app"));
    let (_, out) = tick(&r, &[]);
    assert!(!out.contains("launched"), "no third session: {out}");
    assert_eq!(review_calls(&r).len(), 2);
}

/// "Fifteen PRs rebased at once" with a cap of 2: two run, the others wait, each sha in turn.
#[test]
fn the_cap_spreads_the_reviews() {
    let r = setup("review-cap");
    for n in 1..=5 {
        let url = format!("https://github.com/acme/app/pull/{n}");
        task(&r, &format!("rev:c{n}"), &url, "Export.");
        snapshot(
            &r,
            &url,
            "app",
            &format!("{n}{n}{n}aaaa"),
            &format!("2026-01-01T00:0{n}:00Z"),
        );
    }
    answer(&r, "verdict: ok\nreason: fine\n");
    std::fs::write(r.fake_out.join("hold"), "").unwrap();
    let (_, out) = tick(&r, &[]);
    assert_eq!(out.matches(" launched").count(), 2, "{out}");
    assert_eq!(out.matches(" waits: 2 reviews run").count(), 3, "{out}");
    assert!(out.contains("pull/1 111aaaa launched") && out.contains("pull/2 222aaaa launched"));
    let (_, out) = tick(&r, &[]);
    assert_eq!(out.matches(" launched").count(), 0, "{out}");
    std::fs::remove_file(r.fake_out.join("hold")).unwrap();
    for _ in 0..3 {
        wait_until("no review running", || {
            r.json(&["review", "list", "--json"])
                .as_array()
                .unwrap()
                .iter()
                .all(|v| v["state"] != "running")
        });
        tick(&r, &[]);
    }
    wait_until("five verdicts", || {
        let l = r.json(&["review", "list", "--json"]);
        l.as_array().unwrap().len() == 5
            && l.as_array().unwrap().iter().all(|v| v["verdict"] == "ok")
    });
}

/// "PR without a task", "Repo without a profile", "Evening push", "Pawn about to push" and
/// "Review of a PR of another repo".
#[test]
fn prs_left_alone_and_the_repo_of_the_pr() {
    let r = setup("review-alone");
    let data = r.dir.join("data");
    std::fs::create_dir_all(&data).unwrap();
    git(&data, &["init", "-q"]);
    git(
        &data,
        &["remote", "add", "origin", "git@github.com:o/data.git"],
    );
    let mut repos: Value =
        serde_json::from_str(&std::fs::read_to_string(r.dir.join("config.json")).unwrap()).unwrap();
    repos = repos["repos"].clone();
    repos["data"] =
        json!({ "path": data, "github": "o/data", "status": "guest", "base": "master" });
    r.set_config("repos", repos.clone());
    let alone = "https://github.com/acme/app/pull/9";
    snapshot(&r, alone, "app", "aaa9999", "2026-01-01T00:00:00Z");
    let on_data = "https://github.com/o/data/pull/7";
    task(&r, "rev:d", on_data, "Data.");
    snapshot(&r, on_data, "data", "ddd7777", "2026-01-01T00:00:00Z");
    let (_, out) = tick(&r, &["--dry-run"]);
    assert!(!out.contains("would review"), "{out}");
    let t = task(&r, "rev:l", PR, "Export.");
    snapshot(&r, PR, "app", "bbb2222", "2026-01-01T00:00:00Z");
    r.ok_as("captain", &["lock", PR, "--note", "pawn about to push"]);
    let (_, out) = tick(&r, &["--dry-run"]);
    assert!(!out.contains("would review"), "lock of the PR: {out}");
    r.ok_as("captain", &["unlock", PR]);
    r.set_config(
        "wake",
        json!({ "days": ["mon", "tue", "wed", "thu", "fri", "sat", "sun"], "from": "09:00",
                "to": "19:00" }),
    );
    let night = chrono::Local::now()
        .date_naive()
        .and_hms_opt(23, 0, 0)
        .unwrap()
        .and_local_timezone(chrono::Local)
        .unwrap()
        .with_timezone(&chrono::Utc)
        .format("%Y-%m-%dT%H:%M:%SZ")
        .to_string();
    let (_, out) = tick(&r, &["--dry-run", "--now", &night]);
    assert!(!out.contains("would review"), "evening: {out}");
    r.set_config("wake", json!({}));
    let (_, out) = tick(&r, &["--dry-run"]);
    assert!(out.contains("would review"), "{out}");
    let _ = t;
    repos["data"]["review"] = json!({ "template": "review" });
    r.set_config("repos", repos);
    r.ok_as("cli", &["update", &t.to_string(), "--state", "ready"]);
    answer(&r, "verdict: ok\nreason: fine\n");
    let (_, out) = tick(&r, &[]);
    assert!(
        out.contains(&format!("review {on_data} ddd7777 launched")),
        "{out}"
    );
    wait_until("review of data", || review_calls(&r).len() == 1);
    let call = &review_calls(&r)[0];
    let prompt = call["stdin"].as_str().unwrap();
    assert!(
        prompt.contains("o/data") && prompt.contains("origin/master"),
        "{prompt}"
    );
    wait_until("verdict of data", || {
        reviews(&r, on_data)
            .first()
            .is_some_and(|v| v["verdict"] == "ok")
    });
}

/// "No review", and `csb health` removed ("Old command").
#[test]
fn review_get_and_the_old_health_command() {
    let r = setup("review-cli");
    let out = r.run(&["review", "get", PR]);
    assert_eq!(out.status.code(), Some(1));
    let out = r.run(&[
        "health", "set", PR, "--sha", "abcdef1", "--score", "4", "--reason", "ok",
    ]);
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("csb review"));
    let n: i64 = db(&r)
        .query_row("SELECT COUNT(*) FROM health", [], |x| x.get(0))
        .unwrap();
    assert_eq!(n, 0, "nothing written");
    // Spec `closed-values`, "Forged verdict".
    let t = task(&r, "rev:f", PR, "Export.");
    let before = r.json(&["show", &t.to_string(), "--json"])["events"].clone();
    let out = r.run(&[
        "event",
        &t.to_string(),
        "--kind",
        "verdict",
        "--body",
        "Review ok",
    ]);
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("verdict"));
    assert_eq!(
        r.json(&["show", &t.to_string(), "--json"])["events"],
        before
    );
    assert_eq!(r.ok(&["review", "list"]), "");
    assert_eq!(r.json(&["review", "list", "--all", "--json"]), json!([]));
}

/// Spec `pr-review`, "Gaps on a simple task": `captain` subscribes to `pr-verdict` and gets one
/// pending wake; no question is open.
#[test]
fn a_gaps_verdict_wakes_the_subscriber() {
    let r = setup("review-wake");
    let local = r.dir.join("local/residents.json");
    std::fs::write(
        &local,
        json!({ "residents": [{ "id": "captain", "icon": "👑", "routine": "captain-watch",
                                "creates_tasks": true, "arbiter": true, "launchable": true,
                                "wake_on": ["pr-verdict"] }] })
        .to_string(),
    )
    .unwrap();
    let t = task(&r, "rev:w", PR, "Export.");
    snapshot(&r, PR, "app", "bbb2222", "2026-01-01T00:00:00Z");
    answer(&r, "verdict: gaps\nreason: missing\n");
    let (_, out) = tick(&r, &[]);
    assert!(out.contains("launched"), "{out}");
    wait_until("verdict", || {
        reviews(&r, PR)
            .first()
            .is_some_and(|v| v["verdict"] == "gaps")
    });
    let wakes: Vec<Value> = r
        .json(&["wakes", "--json"])
        .as_array()
        .unwrap()
        .iter()
        .filter(|w| w["kind"] == "pr-verdict")
        .cloned()
        .collect();
    assert_eq!(wakes.len(), 1, "{wakes:?}");
    assert_eq!(
        (wakes[0]["agent"].as_str(), wakes[0]["task_id"].as_i64()),
        (Some("captain"), Some(t))
    );
    assert_eq!(r.json(&["questions", "--json"]), json!([]));
}

/// Spec `epics`, "Review of a subtask": the tick step "reviews" ignores the mode of the epic.
/// A `gaps` verdict wakes no skipper of a manual epic.
#[test]
fn a_subtask_of_a_manual_epic_is_reviewed() {
    let r = setup("review-manual");
    let e = r.epic("Manual", "🖐️");
    let ids = e.to_string();
    r.ok_as("cli", &["epic", "validate", &ids]);
    r.ok_as("cli", &["epic", "skipper-mode", &ids, "manual"]);
    let k: i64 = r
        .ok_as(
            &format!("skipper-{e}"),
            &[
                "add",
                "--parent",
                &ids,
                "--fingerprint",
                "rev:manual",
                "--title",
                "feat: export",
                "--complexity",
                "easy",
            ],
        )
        .trim()
        .parse()
        .unwrap();
    r.ok_as("cli", &["update", &k.to_string(), "--pr", PR]);
    r.ok_as("cli", &["update", &k.to_string(), "--state", "in-review"]);
    snapshot(&r, PR, "app", "bbb2222cafe", "2026-01-01T00:00:00Z");
    answer(&r, "verdict: gaps\nreason: the export is missing\n");
    let (code, out) = tick(&r, &[]);
    assert_eq!(code, Some(0), "{out}");
    assert!(
        out.contains(&format!("review {PR} bbb2222 launched")),
        "{out}"
    );
    wait_until("verdict written", || {
        reviews(&r, PR)
            .first()
            .is_some_and(|v| v["verdict"] == "gaps")
    });
    assert_eq!(events(&r, k, "verdict").len(), 1);
    let skipper = format!("skipper-{e}");
    let wakes = r.json(&["wakes", "--json"]);
    assert!(
        wakes
            .as_array()
            .unwrap()
            .iter()
            .all(|w| w["agent"] != skipper.as_str()),
        "{wakes}"
    );
    assert!(r
        .fake_calls()
        .iter()
        .all(|c| c["agent"] != skipper.as_str()));
}

/// Change `queued-wakes-tab`: the pending `review-asked` wakes of the review role.
fn asked(r: &Root) -> Vec<Value> {
    r.json(&["wakes", "--json"])
        .as_array()
        .unwrap()
        .iter()
        .filter(|w| w["kind"] == "review-asked")
        .cloned()
        .collect()
}

/// "Owner asks a second review", "Second opinion", "Review already running", "Hold of the
/// reviews", "Asked review before the others", "Review asked with a free slot".
#[test]
fn an_asked_review_is_served_by_the_tick() {
    let r = setup("review-asked");
    let t = task(&r, "rev:asked", PR, "Export empty files.");
    snapshot(&r, PR, "app", "bbb2222cafe", "2026-01-01T00:00:00Z");
    answer(&r, "verdict: gaps\nreason: missing\n");
    tick(&r, &[]);
    wait_until("gaps", || {
        reviews(&r, PR)
            .first()
            .is_some_and(|v| v["verdict"] == "gaps")
    });
    // The captain, owner of a task outside an epic, asks a second review: nothing starts.
    let out = r.ok_as(
        "captain",
        &["wakes", "ask", &t.to_string(), "--pass", "review"],
    );
    assert!(out.starts_with("queued: wake "), "{out}");
    let w = asked(&r);
    assert_eq!(w.len(), 1);
    assert_eq!(
        (w[0]["agent"].as_str(), w[0]["hold"].as_str()),
        (Some("review"), Some(""))
    );
    assert!(
        r.json(&["wakes", "--json"])
            .as_array()
            .unwrap()
            .iter()
            .all(|x| x["agent"] == "review"),
        "no resident woken"
    );
    assert_eq!(review_calls(&r).len(), 1, "no review at the request");
    let ev = events(&r, t, "review");
    assert_eq!(
        (ev[0]["author"].as_str(), ev[0]["body"].as_str()),
        (Some("captain"), Some("Review asked: queued."))
    );
    // A review of another PR runs and three PRs wait for their first review: the cap is 2, the
    // asked review goes first and takes the last slot.
    std::fs::write(r.fake_out.join("hold"), "").unwrap();
    for n in 1..=4 {
        let url = format!("https://github.com/acme/app/pull/{n}");
        task(&r, &format!("rev:o{n}"), &url, "Export.");
        snapshot(
            &r,
            &url,
            "app",
            &format!("{n}{n}{n}aaaa"),
            &format!("2026-01-01T00:0{n}:00Z"),
        );
    }
    db(&r)
        .execute(
            "INSERT INTO reviews (pr_key, sha, session, launched_at) \
             VALUES ('https://github.com/acme/app/pull/1', '111aaaa', 'held', ?1)",
            [chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string()],
        )
        .unwrap();
    answer(&r, "verdict: ok\nreason: fine now\n");
    let (code, out) = tick(&r, &[]);
    assert_eq!(code, Some(0), "{out}");
    assert!(
        out.contains(&format!("review {PR} bbb2222 launched on request")),
        "{out}"
    );
    assert_eq!(out.matches(" waits: 2 reviews run").count(), 3, "{out}");
    wait_until("asked review running", || review_calls(&r).len() == 2);
    assert!(asked(&r).is_empty(), "delivered");
    let past = r.ok(&["wakes", "--past"]);
    assert!(past.contains("\treview\tdelivered\tsession "), "{past}");
    assert!(past.contains("review-asked 1"), "{past}");
    // A request while the review of the PR runs waits; its hold says why.
    r.ok_as("cli", &["wakes", "ask", &t.to_string(), "--pass", "review"]);
    assert_eq!(asked(&r)[0]["hold"], "reviews");
    let (_, out) = tick(&r, &[]);
    assert!(out.contains("kept") || out.contains("waits"), "{out}");
    assert_eq!(asked(&r).len(), 1, "still pending");
    db(&r)
        .execute("DELETE FROM reviews WHERE session = 'held'", [])
        .unwrap();
    std::fs::remove_file(r.fake_out.join("hold")).unwrap();
    wait_until("ok replaces gaps", || {
        reviews(&r, PR)
            .first()
            .is_some_and(|v| v["verdict"] == "ok")
    });
    assert_eq!(reviews(&r, PR).len(), 1, "same sha, one review");
    assert_eq!(events(&r, t, "verdict").len(), 2, "both verdicts kept");
}

/// "Review asked in the evening", "Subtask of an epic", "Task out of review from the command
/// line".
#[test]
fn an_asked_review_waits_for_the_active_hours() {
    let r = setup("review-asked-evening");
    r.set_config(
        "wake",
        json!({ "days": ["mon", "tue", "wed", "thu", "fri"], "from": "09:00", "to": "19:00" }),
    );
    let e = r.epic("Plan", "🧭");
    let k: i64 = r
        .ok_as(
            &format!("skipper-{e}"),
            &[
                "add",
                "--parent",
                &e.to_string(),
                "--fingerprint",
                "kid:1",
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
        &["update", &k.to_string(), "--pr", PR, "--state", "in-review"],
    );
    snapshot(&r, PR, "app", "bbb2222cafe", "2026-01-01T00:00:00Z");
    let skipper = format!("skipper-{e}");
    let before: usize = r
        .json(&["wakes", "--json"])
        .as_array()
        .unwrap()
        .iter()
        .filter(|w| w["agent"] == skipper.as_str())
        .count();
    r.ok_as("cli", &["wakes", "ask", &k.to_string(), "--pass", "review"]);
    let all = r.json(&["wakes", "--json"]);
    let of_skipper = all
        .as_array()
        .unwrap()
        .iter()
        .filter(|w| w["agent"] == skipper.as_str())
        .count();
    assert_eq!(of_skipper, before, "the skipper is not woken");
    assert_eq!(asked(&r).len(), 1);
    let run = |now: &str| {
        let out = r
            .cmd_as("timer")
            .env("TZ", "UTC")
            .args(["tick", "--now", now])
            .output()
            .unwrap();
        String::from_utf8_lossy(&out.stdout).to_string()
    };
    let out = run("2026-12-07T22:02:00Z");
    assert!(!out.contains("launched"), "{out}");
    assert_eq!(asked(&r).len(), 1, "pending in the evening");
    let out = run("2026-12-08T09:02:00Z");
    assert!(out.contains("launched on request"), "{out}");
    let plain = task(&r, "rev:ready", "https://github.com/acme/app/pull/9", "x");
    r.ok_as("cli", &["update", &plain.to_string(), "--state", "ready"]);
    let out = r
        .cmd_as("cli")
        .args(["wakes", "ask", &plain.to_string(), "--pass", "review"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(asked(&r).iter().all(|w| w["task_id"] != plain));
}
