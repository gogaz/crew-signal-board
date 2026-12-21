mod common;

use common::{copy_dir, CSB};
use serde_json::Value;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

static N: AtomicUsize = AtomicUsize::new(0);

fn repo() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

struct Temp(PathBuf);

impl Temp {
    fn new(name: &str) -> Temp {
        let n = N.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!(
            "csb-test-examples-{name}-{}-{n}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Temp(dir)
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn csb_env(root: &Path, args: &[&str], fail: &str) -> Output {
    let path = std::env::var("PATH").unwrap_or_default();
    Command::new(CSB)
        .args(args)
        .env("CSB_ROOT", root)
        .env("HOME", root.join("home"))
        .env("PATH", format!("{}:{path}", root.join("bin").display()))
        .env("FAKE_GH_ARGS", root.join("gh-args"))
        .env("FAKE_GH_RUNS", root.join("runs.tsv"))
        .env("FAKE_GH_FAIL", fail)
        .env("FAKE_CLAUDE_OUT", root.join("fake"))
        .env_remove("CSB_AGENT")
        .env_remove("CSB_SESSION")
        .output()
        .unwrap()
}

fn csb(root: &Path, args: &[&str]) -> Output {
    csb_env(root, args, "")
}

fn ok(root: &Path, args: &[&str]) -> String {
    let out = csb(root, args);
    assert_eq!(
        out.status.code(),
        Some(0),
        "{args:?}: {}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

fn files(dir: &Path, rel: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir.join(rel)).unwrap().flatten() {
        let r = rel.join(e.file_name());
        if e.path().is_dir() {
            files(dir, &r, out);
        } else {
            out.push(r);
        }
    }
}

fn starter_files() -> Vec<PathBuf> {
    let mut out = Vec::new();
    files(&repo().join("examples/starter"), Path::new(""), &mut out);
    out.sort();
    out
}

fn git(dir: &Path, args: &[&str]) {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .unwrap();
    assert!(out.status.success(), "git {args:?}: {out:?}");
}

fn starter_root(name: &str) -> Temp {
    let t = Temp::new(name);
    let root = &t.0;
    std::fs::copy(repo().join("residents.json"), root.join("residents.json")).unwrap();
    copy_dir(&repo().join("skills"), &root.join("skills"));
    copy_dir(&repo().join("prompts"), &root.join("prompts"));
    copy_dir(
        &repo().join("examples/starter"),
        &root.join("examples/starter"),
    );
    assert!(ok(root, &["init"]).contains("files copied"));
    let app = root.join("app");
    std::fs::create_dir_all(app.join("src")).unwrap();
    std::fs::write(
        app.join("src/a.rs"),
        "// TODO one\n// FIXME two\n// TODOS no\n",
    )
    .unwrap();
    std::fs::write(app.join("b.txt"), "TODO\n").unwrap();
    std::fs::write(app.join("c.txt"), "nothing\n").unwrap();
    git(&app, &["init", "-q"]);
    git(&app, &["add", "."]);
    git(
        &app,
        &[
            "symbolic-ref",
            "refs/remotes/origin/HEAD",
            "refs/remotes/origin/main",
        ],
    );
    let cfg = serde_json::json!({ "default_repo_dir": app, "detach": "spawn" });
    std::fs::write(root.join("local/config.json"), cfg.to_string()).unwrap();
    // The starter harness runs `claude` from the PATH: the fake one stands in for it.
    std::fs::create_dir_all(root.join("fake")).unwrap();
    std::fs::create_dir_all(root.join("bin")).unwrap();
    std::os::unix::fs::symlink(repo().join("tests/fake-claude.sh"), root.join("bin/claude"))
        .unwrap();
    t
}

fn collect(root: &Path, source: &str, fail: &str) -> (Option<i32>, Value) {
    let out = csb_env(root, &["collect", source, "--json"], fail);
    let v = serde_json::from_slice(&out.stdout).unwrap_or(Value::Null);
    (out.status.code(), v[0].clone())
}

fn signals(root: &Path) -> Vec<Value> {
    let v: Value = serde_json::from_str(&ok(root, &["signal", "list", "--all", "--json"])).unwrap();
    v.as_array().unwrap().clone()
}

#[test]
fn init_copies_the_starter_into_a_missing_local_folder() {
    let t = Temp::new("init");
    let root = &t.0;
    copy_dir(
        &repo().join("examples/starter"),
        &root.join("examples/starter"),
    );
    let out = ok(root, &["init"]);
    assert!(out.contains("schema v"), "{out}");
    assert!(out.contains("files copied from"), "{out}");
    assert!(root.join("board.db").is_file());
    let expected = starter_files();
    assert!(expected.len() >= 7, "{expected:?}");
    for rel in &expected {
        assert_eq!(
            std::fs::read(root.join("local").join(rel)).unwrap(),
            std::fs::read(repo().join("examples/starter").join(rel)).unwrap(),
            "{}",
            rel.display()
        );
    }
    for script in ["todo-comments.sh", "ci-failures.sh"] {
        let mode = std::fs::metadata(root.join("local/collectors").join(script))
            .unwrap()
            .permissions()
            .mode();
        assert!(mode & 0o111 != 0, "{script} stays executable");
    }

    std::fs::write(
        root.join("local/config.json"),
        "{\"default_repo_dir\": \"/x\"}",
    )
    .unwrap();
    std::fs::remove_file(root.join("local/residents.json")).unwrap();
    let out = ok(root, &["init"]);
    assert!(out.contains("exists, the starter is not copied"), "{out}");
    assert_eq!(
        std::fs::read_to_string(root.join("local/config.json")).unwrap(),
        "{\"default_repo_dir\": \"/x\"}"
    );
    assert!(!root.join("local/residents.json").exists());
}

#[test]
fn init_without_a_starter_creates_only_the_database() {
    let t = Temp::new("init-bare");
    let root = &t.0;
    let out = ok(root, &["init"]);
    assert!(out.contains("not found"), "{out}");
    assert!(root.join("board.db").is_file());
    assert!(!root.join("local").exists());
}

#[test]
fn starter_crew_assembles_and_collects_todo_comments() {
    let t = starter_root("todo");
    let root = &t.0;
    let sync: Value = serde_json::from_str(&ok(root, &["skills", "sync", "--json"])).unwrap();
    assert!(root.join("out/skills/watcher/SKILL.md").is_file(), "{sync}");
    assert!(root.join("out/routines/watcher.md").is_file(), "{sync}");
    assert!(root.join("out/skills/captain/SKILL.md").is_file(), "{sync}");
    let link = root.join("home/.claude/skills/watcher");
    assert_eq!(
        std::fs::read_link(&link).unwrap(),
        root.join("out/skills/watcher")
    );

    let (code, rep) = collect(root, "todo-comments", "");
    assert_eq!(code, Some(0), "{rep}");
    assert_eq!(
        (&rep["seen"], &rep["new"], &rep["due"], &rep["rejected"]),
        (
            &Value::from(2),
            &Value::from(2),
            &Value::from(0),
            &Value::from(0)
        ),
        "{rep}"
    );
    assert_eq!(rep["wake"], Value::Null, "nothing due: no agent");
    let mut seen: Vec<(String, i64)> = signals(root)
        .iter()
        .map(|s| {
            assert_eq!(s["agent"], "watcher", "{s}");
            (
                s["fingerprint"].as_str().unwrap().to_string(),
                s["days"].as_array().unwrap().last().unwrap()["count"]
                    .as_i64()
                    .unwrap(),
            )
        })
        .collect();
    seen.sort();
    assert_eq!(
        seen,
        [
            ("todo-comments:b.txt".to_string(), 1),
            ("todo-comments:src/a.rs".to_string(), 2)
        ]
    );
}

const RUNS: &str = "Build\tfailure\thttps://github.com/acme/app/actions/runs/6\n\
Lint\tsuccess\thttps://github.com/acme/app/actions/runs/5\n\
Build\ttimed_out\thttps://github.com/acme/app/actions/runs/4\n\
Lint\tfailure\thttps://github.com/acme/app/actions/runs/3\n\
Build\tsuccess\thttps://github.com/acme/app/actions/runs/2\n\
Deploy \"prod\"\tfailure\thttps://github.com/acme/app/actions/runs/1\n";

fn fake_gh(root: &Path) {
    let bin = root.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let gh = bin.join("gh");
    std::fs::write(
        &gh,
        "#!/bin/sh\nprintf '%s\\n' \"$@\" > \"$FAKE_GH_ARGS\"\n\
         if [ -n \"${FAKE_GH_FAIL:-}\" ]; then echo \"$FAKE_GH_FAIL\" >&2; exit 4; fi\n\
         cat \"$FAKE_GH_RUNS\"\n",
    )
    .unwrap();
    std::fs::set_permissions(&gh, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::write(root.join("runs.tsv"), RUNS).unwrap();
}

#[test]
fn ci_failures_counts_the_failed_runs_in_a_row_of_each_workflow() {
    let t = starter_root("ci");
    let root = &t.0;
    fake_gh(root);
    let (code, rep) = collect(root, "ci-failures", "");
    assert_eq!(code, Some(0), "{rep}");
    assert_eq!(
        (&rep["seen"], &rep["rejected"]),
        (&Value::from(2), &Value::from(0)),
        "{rep}"
    );
    let args = std::fs::read_to_string(root.join("gh-args")).unwrap();
    assert!(args.starts_with("run\nlist\n--branch\nmain\n"), "{args}");

    let build: Value = serde_json::from_str(&ok(
        root,
        &["signal", "show", "ci-failures:Build", "--json"],
    ))
    .unwrap();
    assert_eq!(build["history"][0]["count"], 2, "{build}");
    assert_eq!(
        build["ref"], "https://github.com/acme/app/actions/runs/6",
        "{build}"
    );
    ok(
        root,
        &["signal", "show", "ci-failures:Deploy \"prod\"", "--json"],
    );
    assert!(
        csb(root, &["signal", "show", "ci-failures:Lint"])
            .status
            .code()
            == Some(1),
        "a green workflow gives no signal"
    );

    let (code, rep) = collect(root, "ci-failures", "gh: authentication required");
    assert_eq!(code, Some(2), "{rep}");
    assert!(
        rep["error"]
            .as_str()
            .unwrap()
            .contains("authentication required"),
        "{rep}"
    );
    let outages = ok(root, &["outage", "list"]);
    assert!(outages.contains("collect:ci-failures"), "{outages}");
}

/// One record of a session file written by teleport: a cloud assistant message.
fn record(id: &str, stop: Option<&str>, text: &str) -> String {
    serde_json::json!({
        "type": "assistant", "remoteSourced": true,
        "message": { "id": id, "stop_reason": stop,
                     "content": [{ "type": "text", "text": text }] }
    })
    .to_string()
}

/// Runs `examples/harness/claude-report.sh` with the fake `claude`, in a throwaway folder, with a
/// throwaway `CLAUDE_CONFIG_DIR`. `session`: the session file that the fake writes, if any.
fn report_script(name: &str, session: Option<&str>, cost: &str) -> (Option<i32>, String, Temp) {
    let t = Temp::new(name);
    let fake = t.0.join("fake");
    let config = t.0.join("claude");
    let work = t.0.join("work");
    for d in [&fake, &config, &work] {
        std::fs::create_dir_all(d).unwrap();
    }
    if let Some(s) = session {
        std::fs::write(fake.join("session.jsonl"), s).unwrap();
    }
    std::fs::write(fake.join("cost"), cost).unwrap();
    let out = Command::new(repo().join("examples/harness/claude-report.sh"))
        .arg(repo().join("tests/fake-claude.sh"))
        .arg("session_01FAKE")
        .current_dir(&work)
        .env("FAKE_CLAUDE_OUT", &fake)
        .env("CLAUDE_CONFIG_DIR", &config)
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    (
        out.status.code(),
        String::from_utf8_lossy(&out.stdout).to_string(),
        t,
    )
}

/// The example report script (design D8): the final answer split over two records of one message
/// id, `running`, no session file, a cost above zero.
#[test]
fn claude_report_script_reads_the_final_answer() {
    let session = [
        r#"{"type":"user","message":{"content":"x"}}"#.to_string(),
        record("msg_1", Some("end_turn"), "Run 2 of 10 finished"),
        serde_json::json!({ "type": "assistant", "message": { "id": "local", "stop_reason": "end_turn",
            "content": [{ "type": "text", "text": "local message" }] } })
        .to_string(),
        record("msg_2", None, "## Done\nThe export is fixed."),
        record("msg_2", Some("end_turn"), "outcome: pr https://github.com/acme/app/pull/123\nreason: done"),
    ]
    .join("\n");
    let (code, out, t) = report_script("report-answer", Some(&session), "0");
    assert_eq!(code, Some(0), "{out}");
    assert_eq!(
        out,
        "## Done\nThe export is fixed.\noutcome: pr https://github.com/acme/app/pull/123\nreason: done\n"
    );
    assert!(
        !t.0.join("claude/projects/fake").exists(),
        "session file and its empty folder deleted"
    );
    let calls: Vec<Value> = std::fs::read_dir(t.0.join("fake"))
        .unwrap()
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
        .map(|e| serde_json::from_str(&std::fs::read_to_string(e.path()).unwrap()).unwrap())
        .collect();
    let argv: Vec<&str> = calls[0]["argv"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a.as_str().unwrap())
        .collect();
    for a in [
        "--teleport",
        "session_01FAKE",
        "--model",
        "--session-id",
        "--output-format",
    ] {
        assert!(argv.contains(&a), "{a}: {argv:?}");
    }

    let running = [
        r#"{"type":"user"}"#.to_string(),
        record("msg_1", None, "working"),
    ]
    .join("\n");
    let (code, out, _t) = report_script("report-running", Some(&running), "0");
    assert_eq!((code, out.as_str()), (Some(0), "running\n"));

    let (code, out, _t) = report_script("report-missing", None, "0");
    assert_ne!(code, Some(0), "no session file: {out}");
    assert!(out.is_empty());

    let (code, out, t) = report_script("report-cost", Some(&session), "0.42");
    assert_ne!(code, Some(0), "cost above zero: {out}");
    assert!(out.is_empty());
    let left = std::fs::read_dir(t.0.join("claude/projects/fake"))
        .unwrap()
        .count();
    assert_eq!(left, 0, "session file deleted");
}
