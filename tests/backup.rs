//! `csb backup`: run, restore, status with the fake command `tests/fake-backup.sh`. No git,
//! no network.

mod common;
use common::Root;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

fn fake() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fake-backup.sh")
}

/// Puts `backup` in the test config of `r`.
fn with_backup(r: &Root, backup: serde_json::Value) {
    let path = r.dir.join("config.json");
    let mut cfg: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    cfg["backup"] = backup;
    std::fs::write(path, cfg.to_string()).unwrap();
}

/// Backup of `r` by the fake command, which copies the dump into `<root>/dest/board.sql`.
fn with_fake(r: &Root) -> PathBuf {
    let dest = r.dir.join("dest");
    std::fs::create_dir_all(&dest).unwrap();
    let copy = dest.join("board.sql");
    with_backup(
        r,
        serde_json::json!({ "command": [fake(), "{file}", copy] }),
    );
    copy
}

fn calls(copy: &Path) -> usize {
    std::fs::read_to_string(format!("{}.calls", copy.display()))
        .map(|s| s.lines().count())
        .unwrap_or(0)
}

fn flag(copy: &Path, name: &str) -> PathBuf {
    PathBuf::from(format!("{}.{name}", copy.display()))
}

fn dump(r: &Root) -> PathBuf {
    r.dir.join("backup/board.sql")
}

fn stderr(out: &std::process::Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

fn outages(r: &Root) -> Vec<serde_json::Value> {
    r.json(&["outage", "list", "--json"])
        .as_array()
        .unwrap()
        .clone()
}

#[test]
fn without_command_nothing_is_written() {
    let r = Root::new("bk-none");
    r.add("e:1");
    let out = r.ok(&["backup", "run"]);
    assert!(out.contains("No backup configured"), "{out}");
    assert!(!r.dir.join("backup").exists(), "no file written");
    assert!(outages(&r).is_empty(), "no outage");
    let status = r.run(&["backup", "status"]);
    assert_eq!(status.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&status.stdout).contains("Command: none"));

    with_backup(
        &r,
        serde_json::json!({ "remote": "git@example.invalid:o/r.git" }),
    );
    for args in [["backup", "run"], ["backup", "status"]] {
        let old = r.run(&args);
        assert_eq!(old.status.code(), Some(2), "{args:?}");
        assert!(stderr(&old).contains("`remote`"), "{}", stderr(&old));
    }
    with_backup(
        &r,
        serde_json::json!({ "command": [fake()], "timeout_s": 0 }),
    );
    assert_eq!(r.run(&["backup", "run"]).status.code(), Some(2));
}

#[test]
fn run_copies_the_dump_only_when_changed() {
    let r = Root::new("bk-run");
    let copy = with_fake(&r);
    assert_eq!(
        r.run(&["backup", "run"]).status.code(),
        Some(1),
        "no database"
    );
    r.add("e:1");
    assert!(r.ok(&["backup", "run"]).contains("Backed up (1 tasks"));
    assert_eq!(calls(&copy), 1);
    let sql = std::fs::read_to_string(dump(&r)).unwrap();
    assert_eq!(std::fs::read_to_string(&copy).unwrap(), sql);
    let mode = std::fs::metadata(dump(&r)).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
    assert!(r.ok(&["backup", "run"]).contains("Nothing to back up"));
    assert_eq!(calls(&copy), 1, "command not run without a change");
    assert_eq!(std::fs::read_to_string(dump(&r)).unwrap(), sql);
    let status = r.ok(&["backup", "status"]);
    assert!(status.contains("up to date"), "{status}");
    assert!(!status.contains("Last successful backup: none"));

    r.ok(&["update", "1", "--status", "progress"]);
    assert!(r.ok(&["backup", "status"]).contains("unsaved changes"));
    r.ok(&["backup", "run"]);
    assert_eq!(calls(&copy), 2);
    assert!(std::fs::read_to_string(&copy)
        .unwrap()
        .contains("'progress'"));
}

#[test]
fn argv_without_shell_and_absolute_file() {
    let r = Root::new("bk-argv");
    let copy = r.dir.join("copy.sql");
    let spaced = "a text  with spaces; $(echo no)";
    with_backup(
        &r,
        serde_json::json!({ "command": [fake(), "{file}", copy, spaced], "timeout_s": 60 }),
    );
    r.add("e:1");
    r.ok(&["backup", "run"]);
    let raw = std::fs::read(flag(&copy, "args")).unwrap();
    let args: Vec<String> = raw
        .split(|b| *b == 0)
        .filter(|a| !a.is_empty())
        .map(|a| String::from_utf8(a.to_vec()).unwrap())
        .collect();
    assert_eq!(args.len(), 3, "{args:?}");
    assert_eq!(
        Path::new(&args[0]),
        std::fs::canonicalize(dump(&r)).unwrap()
    );
    assert!(Path::new(&args[0]).is_absolute());
    assert_eq!(args[2], spaced, "a single argument, without a shell");
}

#[test]
fn failure_opens_outage_and_next_run_retries() {
    let r = Root::new("bk-fail");
    let copy = with_fake(&r);
    r.add("e:1");
    std::fs::write(flag(&copy, "fail"), "").unwrap();
    let out = r.run(&["backup", "run"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(
        stderr(&out).contains("destination unavailable"),
        "{}",
        stderr(&out)
    );
    assert!(!stderr(&out).contains("first line"), "last line only");
    let open = outages(&r);
    assert_eq!(open.len(), 1);
    assert_eq!(open[0]["tool"], "csb:backup");
    assert!(open[0]["problem"]
        .as_str()
        .unwrap()
        .contains("destination unavailable"));
    assert!(!r.dir.join("backup/board.sql.ok").exists());
    assert!(r
        .ok(&["backup", "status"])
        .contains("Last successful backup: none"));

    assert_eq!(r.run(&["backup", "run"]).status.code(), Some(2));
    assert_eq!(calls(&copy), 2, "run again without a database change");
    assert_eq!(outages(&r)[0]["reports"], 2, "same outage updated");

    std::fs::remove_file(flag(&copy, "fail")).unwrap();
    assert!(r.ok(&["backup", "run"]).contains("Backed up"));
    assert_eq!(calls(&copy), 3, "run again after the failure");
    assert!(outages(&r).is_empty(), "outage resolved by the success");
    assert_eq!(
        std::fs::read_to_string(&copy).unwrap(),
        std::fs::read_to_string(dump(&r)).unwrap()
    );
}

#[test]
fn timeout_kills_the_command() {
    let r = Root::new("bk-slow");
    let copy = r.dir.join("copy.sql");
    with_backup(
        &r,
        serde_json::json!({ "command": [fake(), "{file}", copy], "timeout_s": 1 }),
    );
    std::fs::write(flag(&copy, "slow"), "").unwrap();
    r.add("e:1");
    let start = std::time::Instant::now();
    let out = r.run(&["backup", "run"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(start.elapsed() < std::time::Duration::from_secs(15));
    assert!(
        stderr(&out).contains("timeout exceeded"),
        "{}",
        stderr(&out)
    );
    assert!(!copy.exists());
    assert_eq!(outages(&r)[0]["tool"], "csb:backup");
}

#[test]
fn run_refuses_empty_over_full() {
    let full = Root::new("bk-full");
    with_fake(&full);
    full.add("e:1");
    full.ok(&["backup", "run"]);
    let r = Root::new("bk-empty");
    let copy = with_fake(&r);
    r.ok(&["init"]);
    std::fs::create_dir_all(r.dir.join("backup")).unwrap();
    std::fs::copy(dump(&full), dump(&r)).unwrap();
    let before = std::fs::read_to_string(dump(&r)).unwrap();
    let out = r.run(&["backup", "run"]);
    assert_eq!(out.status.code(), Some(2), "{}", stderr(&out));
    assert_eq!(std::fs::read_to_string(dump(&r)).unwrap(), before);
    assert_eq!(calls(&copy), 0, "command not run");
    r.ok(&["backup", "run", "--force"]);
    assert_eq!(calls(&copy), 1);
    assert!(!std::fs::read_to_string(dump(&r))
        .unwrap()
        .contains("INSERT INTO \"tasks\""));
}

#[test]
fn restore_loads_a_file_and_keeps_local_aside() {
    let src = Root::new("bk-src");
    with_fake(&src);
    src.add("e:1");
    let hostile = "the apostrophe's\n<script>alert(1)</script>\n-- not a comment;";
    src.ok(&["update", "1", "--facts", hostile, "--note", "n"]);
    src.add("e:2");
    let pr = "https://github.com/acme/app/pull/1";
    rusqlite::Connection::open(src.dir.join("board.db"))
        .unwrap()
        .execute_batch(&format!(
            "INSERT INTO health (pr_url, sha, score, reason, detail, author, at) VALUES \
             ('{pr}', 'abcdef1', 2, 'to review', '', 'reviewer', '2026-12-01T08:00:00Z');
             INSERT INTO reviews (pr_key, sha, task_id, session, launched_at, ended_at, verdict, \
             reason, detail) VALUES ('{pr}', 'abcdef1', 1, 's', '2026-12-10T08:00:00Z', \
             '2026-12-10T08:10:00Z', 'gaps', 'empty export missing', 'the answer');"
        ))
        .unwrap();
    src.ok_as(
        "sentinel",
        &[
            "signal",
            "note",
            "sentry:Q1",
            "--title",
            "seen",
            "--family",
            "fam:b",
            "--count",
            "4",
        ],
    );
    src.ok(&["signal", "mute", "fam:b"]);
    for text in ["First knowledge.", "Second knowledge."] {
        src.ok_as(
            "sentinel",
            &["signal", "annotate", "sentry:Q1", "--body", text],
        );
    }
    src.ok_as(
        "sentinel",
        &[
            "memory",
            "set",
            "note-issues",
            "--body",
            "One issue per module.",
        ],
    );
    src.ok_as("sentinel", &["memory", "set", "gone", "--body", "removed"]);
    src.ok_as("sentinel", &["memory", "rm", "gone"]);
    for title in ["Send the review request", "Run the evaluation"] {
        src.ok(&[
            "todo", "add", "1", "--kind", "send", "--title", title, "--body", hostile,
        ]);
    }
    src.ok_as("cli", &["todo", "done", "2", "--result", "ok"]);
    src.ok(&["backup", "run"]);
    let todos = src.json(&["todo", "list", "--state", "all", "--json"]);
    let expected = src.json(&["list", "--all", "--json"]);
    let signals = src.json(&["signal", "list", "--all", "--json"]);
    let annotations = src.json(&["signal", "show", "sentry:Q1", "--history", "--json"]);
    let memory = src.json(&["memory", "list", "--json"]);
    assert_eq!(memory.as_array().unwrap().len(), 1);
    let file = dump(&src);
    let file = file.to_str().unwrap();

    let dst = Root::new("bk-dst");
    assert!(dst
        .ok(&["backup", "restore", file])
        .contains("Restored: 2 tasks"));
    assert_eq!(dst.json(&["list", "--all", "--json"]), expected);
    assert_eq!(dst.json(&["show", "1", "--json"])["facts"], hostile);
    let score: String = rusqlite::Connection::open(dst.dir.join("board.db"))
        .unwrap()
        .query_row("SELECT reason FROM health", [], |x| x.get(0))
        .unwrap();
    assert_eq!(score, "to review", "old health scores backed up");
    let review = &dst.json(&["review", "get", pr, "--json"])[0];
    assert_eq!(
        (review["verdict"].as_str(), review["detail"].as_str()),
        (Some("gaps"), Some("the answer")),
        "reviews backed up"
    );
    assert_eq!(
        dst.json(&["signal", "list", "--all", "--json"]),
        signals,
        "signal registry backed up, muted family included"
    );
    assert_eq!(
        dst.json(&["signal", "show", "sentry:Q1", "--history", "--json"])["annotation_history"],
        annotations["annotation_history"],
        "annotations and their history backed up"
    );
    assert_eq!(annotations["annotation_versions"], 2);
    assert_eq!(
        dst.json(&["memory", "list", "--json"]),
        memory,
        "memory backed up"
    );
    assert!(dst
        .ok_as("sentinel", &["memory", "history", "gone"])
        .contains("(removed)"));
    assert_eq!(
        dst.json(&["todo", "list", "--state", "all", "--json"]),
        todos,
        "to-dos backed up, open and done"
    );
    assert_eq!(todos.as_array().unwrap().len(), 2);
    assert!(dst
        .ok(&["backup", "restore", file])
        .contains("Nothing to restore"));

    dst.add("e:local");
    assert_eq!(dst.run(&["backup", "restore", file]).status.code(), Some(2));
    assert_eq!(
        dst.json(&["list", "--all", "--json"])
            .as_array()
            .unwrap()
            .len(),
        3
    );
    assert!(dst
        .ok(&["backup", "restore", file, "--force"])
        .contains("Restored: 2 tasks"));
    assert_eq!(dst.run(&["find", "e:local"]).status.code(), Some(1));
    let aside: Vec<_> = std::fs::read_dir(dst.dir.join("backup"))
        .unwrap()
        .flatten()
        .filter(|e| {
            e.file_name()
                .to_string_lossy()
                .starts_with("board-before-restore-")
        })
        .collect();
    assert_eq!(aside.len(), 1);
    let copy = rusqlite::Connection::open(aside[0].path()).unwrap();
    let n: i64 = copy
        .query_row("SELECT count(*) FROM tasks", [], |r| r.get(0))
        .unwrap();
    assert_eq!(n, 3);
}

#[test]
fn restore_refuses_missing_and_hostile_files() {
    let r = Root::new("bk-bad");
    r.add("e:1");
    let before = r.json(&["list", "--all", "--json"]);
    let missing = r.dir.join("absent.sql");
    assert_eq!(
        r.run(&["backup", "restore", missing.to_str().unwrap()])
            .status
            .code(),
        Some(2)
    );
    let target = r.dir.join("attached.db");
    let hostile = r.dir.join("hostile.sql");
    std::fs::write(
        &hostile,
        format!("ATTACH '{}' AS y; CREATE TABLE y.t (a);", target.display()),
    )
    .unwrap();
    for force in [false, true] {
        let mut args = vec!["backup", "restore", hostile.to_str().unwrap()];
        if force {
            args.push("--force");
        }
        assert_eq!(r.run(&args).status.code(), Some(2), "{args:?}");
    }
    assert!(!target.exists());
    assert_eq!(r.json(&["list", "--all", "--json"]), before);
    assert!(!r.dir.join("backup").exists(), "no copy: nothing replaced");
}
