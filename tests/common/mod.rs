//! Shared tools of the integration tests: throwaway root, call of `csb`.
#![allow(dead_code)]

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

pub const CSB: &str = env!("CARGO_BIN_EXE_csb");
/// Test template of the skipper: all the variables, without text of the base.
pub const SKIPPER_TEMPLATE: &str = "Skipper of the epic {id}, reason: {reason}.\nBoard: {board}\n\
    Skill: {skill}\nWork: {epic_dir}\nRepo: {default_repo_dir}\nRoot: {root}\n";
/// Test registry of the repo, copied into the throwaway roots (`residents.json`).
pub const FIXTURE_RESIDENTS: &str = "tests/fixtures/residents.json";
/// Fixtures of the repo (registry, skills, routines and neutral collectors).
pub const FIXTURES: &str = "tests/fixtures";
static N: AtomicUsize = AtomicUsize::new(0);

/// Copies the files of `from` into `to`, recursively.
pub fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap().flatten() {
        let dst = to.join(e.file_name());
        if e.path().is_dir() {
            copy_dir(&e.path(), &dst);
        } else {
            std::fs::copy(e.path(), dst).unwrap();
        }
    }
}

/// Throwaway root: copied prompts, test registry (`FIXTURE_RESIDENTS`) and its skills, test config with `detach: spawn`, `local/harness.json` with the
/// fake claude (`Root::set_harness` changes it). The default
/// repo `app` (`acme/app`, base `main`) is declared in `repos`: the root is not a
/// git clone. `Root::implicit` removes the key. The default author `test` is a name of the config
/// key `authors`.
pub struct Root {
    pub dir: PathBuf,
    pub fake_out: PathBuf,
}

impl Root {
    pub fn new(name: &str) -> Root {
        let n = N.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!("csb-test-{name}-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("prompts")).unwrap();
        let src = Path::new(env!("CARGO_MANIFEST_DIR"));
        for f in [
            "pawn.md",
            "pass.md",
            "wake.md",
            "wake-events.md",
            "collect.md",
            "routine.md",
            "review.md",
        ] {
            std::fs::copy(src.join("prompts").join(f), dir.join("prompts").join(f)).unwrap();
        }
        let fake_out = dir.join("fake");
        std::fs::create_dir_all(&fake_out).unwrap();
        let cfg = serde_json::json!({
            "default_repo_dir": dir,
            "detach": "spawn",
            "repos": { "app": { "path": dir, "github": "acme/app", "status": "home",
                                 "base": "main" } },
            "authors": ["test"],
            // No test reaches the real `gh`: the defaults of both keys call it.
            "pr_watch": [src.join("tests/fake-pr-watch.sh"), "{github}"],
            "pr_ready": [src.join("tests/fake-pr-ready.sh"), "{pr}"],
        });
        std::fs::write(dir.join("config.json"), cfg.to_string()).unwrap();
        let root = Root { dir, fake_out };
        root.set_harness(root.test_harness());
        let dir = root.dir.clone();
        let routines = dir.join("routines");
        std::fs::create_dir_all(&routines).unwrap();
        std::fs::copy(src.join(FIXTURE_RESIDENTS), dir.join("residents.json")).unwrap();
        std::fs::write(dir.join("prompts/skipper.md"), SKIPPER_TEMPLATE).unwrap();
        copy_dir(&src.join(FIXTURES).join("skills"), &dir.join("skills"));
        root
    }

    /// Test declaration: the fake claude for `bin`, a cloud with the prefix of the example.
    pub fn test_harness(&self) -> serde_json::Value {
        let src = Path::new(env!("CARGO_MANIFEST_DIR"));
        serde_json::json!({
            "bin": src.join("tests/fake-claude.sh"),
            "args": ["-p"],
            "options": { "session_id": "--session-id", "name": "--name", "worktree": "--worktree" },
            "permissions": {
                "default": ["--allowedTools", "Bash({board} *)"],
                "skipper": ["--allowedTools", "Bash({board} *)", "Edit(/{epic_dir}/**)"],
                "read-only": ["--allowedTools", "Read"],
            },
            "cloud": {
                "args": ["--cloud"],
                "link_prefix": "https://claude.ai/code/",
                "report": src.join("tests/fake-report.sh"),
            },
            "sessions_dir": self.dir.join("desktop"),
        })
    }

    /// Writes `local/harness.json`; `Value::Null` deletes it.
    pub fn set_harness(&self, decl: serde_json::Value) {
        let path = self.dir.join("local/harness.json");
        if decl.is_null() {
            let _ = std::fs::remove_file(&path);
            return;
        }
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, decl.to_string()).unwrap();
    }

    /// Removes `repos` from the config: the registry has only the implicit repo `main`, read from git.
    pub fn implicit(&self) {
        let path = self.dir.join("config.json");
        let mut cfg: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        cfg.as_object_mut().unwrap().remove("repos");
        std::fs::write(&path, cfg.to_string()).unwrap();
    }

    pub fn cmd(&self) -> Command {
        self.cmd_as("test")
    }

    pub fn cmd_as(&self, author: &str) -> Command {
        let mut c = Command::new(CSB);
        c.arg("--root").arg(&self.dir).arg("--author").arg(author);
        c.env("FAKE_CLAUDE_OUT", &self.fake_out);
        c.env_remove("CSB_AGENT");
        for k in [
            "CSB_SESSION",
            "CLAUDE_CODE_HOST_SESSION_ID",
            "CLAUDE_CODE_SESSION_ID",
        ] {
            c.env_remove(k);
        }
        c
    }

    pub fn run(&self, args: &[&str]) -> Output {
        self.run_stdin(args, "")
    }

    pub fn run_stdin(&self, args: &[&str], input: &str) -> Output {
        let mut child = self
            .cmd()
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(input.as_bytes())
            .unwrap();
        child.wait_with_output().unwrap()
    }

    /// Runs the command and checks the exit code; returns stdout.
    pub fn ok(&self, args: &[&str]) -> String {
        let out = self.run(args);
        assert_eq!(
            out.status.code(),
            Some(0),
            "{args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap()
    }

    /// The fake agents publish a quiet pass before they end, as the contract asks. Without it, the
    /// engine gives the wakes of the session back.
    pub fn agents_publish(&self) {
        use std::os::unix::fs::PermissionsExt;
        let path = self.fake_out.join("act");
        let root = self.dir.display();
        let body = format!("#!/bin/sh\n{CSB} --root {root} pass \"$CSB_AGENT\" --quiet\n");
        std::fs::write(&path, body).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    /// Like `ok`, with an author other than `test`.
    pub fn ok_as(&self, author: &str, args: &[&str]) -> String {
        let out = self.cmd_as(author).args(args).output().unwrap();
        assert_eq!(
            out.status.code(),
            Some(0),
            "{args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap()
    }

    pub fn json(&self, args: &[&str]) -> serde_json::Value {
        serde_json::from_str(&self.ok(args)).unwrap()
    }

    /// Like `json`, with an author other than `test`.
    pub fn json_as(&self, author: &str, args: &[&str]) -> serde_json::Value {
        serde_json::from_str(&self.ok_as(author, args)).unwrap()
    }

    /// Records written by the fake claude.
    pub fn fake_calls(&self) -> Vec<serde_json::Value> {
        let mut out = Vec::new();
        for e in std::fs::read_dir(&self.fake_out).unwrap().flatten() {
            let p = e.path();
            if p.extension().is_some_and(|x| x == "json") {
                let mut v: serde_json::Value =
                    serde_json::from_str(&std::fs::read_to_string(&p).unwrap()).unwrap();
                v["stdin"] = std::fs::read_to_string(format!("{}.stdin", p.display()))
                    .unwrap_or_default()
                    .into();
                out.push(v);
            }
        }
        out
    }

    /// Sets a top-level key of the test config (`config.json`).
    pub fn set_config(&self, key: &str, value: serde_json::Value) {
        let path = self.dir.join("config.json");
        let mut cfg: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        cfg[key] = value;
        std::fs::write(&path, cfg.to_string()).unwrap();
    }

    /// Adds a resident to the registry of the root (`residents.json`).
    pub fn add_resident(&self, resident: serde_json::Value) {
        let path = self.dir.join("residents.json");
        let mut residents: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        residents["residents"]
            .as_array_mut()
            .unwrap()
            .push(resident);
        std::fs::write(&path, residents.to_string()).unwrap();
    }

    /// Creates an epic by hand (manual), as the operator (`cli`), and returns its id.
    pub fn manual_epic(&self, title: &str, emoji: &str) -> i64 {
        self.ok_as("cli", &["epic", "add", "--title", title, "--emoji", emoji])
            .trim()
            .parse()
            .unwrap()
    }

    /// Creates an epic by hand, sets it automatic, and returns its id: the fixture of the tests
    /// of the engine.
    pub fn epic(&self, title: &str, emoji: &str) -> i64 {
        let id = self.manual_epic(title, emoji);
        self.ok_as("cli", &["epic", "skipper-mode", &id.to_string(), "auto"]);
        id
    }

    /// Adds a minimal easy task and returns its id.
    pub fn add(&self, fingerprint: &str) -> i64 {
        self.ok(&[
            "add",
            "--fingerprint",
            fingerprint,
            "--title",
            "fix: t",
            "--agent",
            "sentinel",
            "--complexity",
            "easy",
        ])
        .trim()
        .parse()
        .unwrap()
    }
}

impl Drop for Root {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// Waits until a condition becomes true (10 s at most).
pub fn wait_until(what: &str, mut f: impl FnMut() -> bool) {
    for _ in 0..100 {
        if f() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    panic!("timeout: {what}");
}
