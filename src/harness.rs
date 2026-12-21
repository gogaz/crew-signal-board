//! Declaration of the harness that launches the agents: `local/harness.json`, and nowhere else.
//!
//! Two entries: `harness` (local agents) and `harness-cloud` (cloud pawns, optional). The engine
//! knows neither the name nor the paths of a tool: it reads the binary, the argument lists and the
//! folders here. The repo ships examples in `examples/harness/`.

use crate::config::{expand_home, Paths};
use crate::{AppError, Result};
use serde::{Deserialize, Serialize};
use std::ffi::OsString;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Folder of the shipped examples, to copy to `local/harness.json`.
pub const EXAMPLES: &str = "examples/harness/";
/// Path of the file, relative to the root, for the messages.
pub const FILE: &str = "local/harness.json";

#[derive(Deserialize, Serialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Harness {
    pub harness: Local,
    #[serde(rename = "harness-cloud", default)]
    pub cloud: Option<Cloud>,
}

/// Entry `harness`: local agents, detached with a log.
#[derive(Deserialize, Serialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Local {
    /// Name in the `PATH` or path (`~/` allowed, relative to the board root).
    pub bin: String,
    /// argv of a local pawn (with a worktree).
    pub pawn: Vec<String>,
    /// argv of a session without a worktree: resident pass, outage, wake.
    pub session: Vec<String>,
    /// argv of a skipper pass (`{epic_dir}`: its work folder).
    #[serde(default)]
    pub skipper: Option<Vec<String>>,
    /// Folder where `csb skills sync` links the assembled skills.
    #[serde(default)]
    pub skills_dir: Option<String>,
    /// Memory folder of the agents, given to the skills and the templates (`{memory_dir}`).
    #[serde(default)]
    pub memory_dir: Option<String>,
    /// Folder where csb reads the state of the routines.
    #[serde(default)]
    pub sessions_dir: Option<String>,
    /// Named argument lists of a local session without a worktree, with the variables of
    /// `session`: a review profile of a repo names one.
    #[serde(default)]
    pub profiles: std::collections::BTreeMap<String, Vec<String>>,
    /// Login of the harness: the check that csb runs, the command that the operator runs.
    #[serde(default)]
    pub login: Option<Login>,
}

/// Entry `harness.login`. Both lists accept `{bin}`. csb runs `check` and never runs `command`.
#[derive(Deserialize, Serialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Login {
    /// argv that exits with code 0 when the harness is logged in.
    #[serde(default)]
    pub check: Vec<String>,
    /// argv that the operator runs in a terminal to log in.
    #[serde(default)]
    pub command: Vec<String>,
}

/// Longest run of the login check before csb kills it.
pub const LOGIN_TIMEOUT: Duration = Duration::from_secs(30);

/// Result of the login check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoginCheck {
    Passed,
    /// The first line of the output, the exit code, or the timeout.
    Failed(String),
}

impl Local {
    /// `argv` with `{bin}` replaced by `bin`.
    fn with_bin(argv: &[String], bin: &Path) -> Vec<String> {
        let bin = bin.display().to_string();
        argv.iter().map(|a| a.replace("{bin}", &bin)).collect()
    }

    /// The login command as one line for a shell, `{bin}` resolved; None without a login entry.
    pub fn login_command(&self, bin: &Path) -> Option<String> {
        let login = self.login.as_ref()?;
        Some(
            Self::with_bin(&login.command, bin)
                .iter()
                .map(|a| crate::agents::shell_quote(a))
                .collect::<Vec<_>>()
                .join(" "),
        )
    }

    /// Runs the login check without a shell, killed after `timeout`. None without a login entry.
    pub fn check_login(&self, bin: &Path, cwd: &Path, timeout: Duration) -> Option<LoginCheck> {
        let login = self.login.as_ref()?;
        let argv = Self::with_bin(&login.check, bin);
        Some(run_check(&argv, cwd, timeout))
    }
}

/// Runs `argv` with its output captured, killed after `timeout`.
fn run_check(argv: &[String], cwd: &Path, timeout: Duration) -> LoginCheck {
    let Some((program, args)) = argv.split_first() else {
        return LoginCheck::Failed("empty check list".into());
    };
    let child = Command::new(program)
        .args(args)
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn();
    let mut child = match child {
        Ok(c) => c,
        Err(e) => return LoginCheck::Failed(format!("{program}: {e}")),
    };
    let read = |pipe: Option<Box<dyn Read + Send>>| {
        std::thread::spawn(move || {
            let mut text = String::new();
            if let Some(mut p) = pipe {
                let _ = p.read_to_string(&mut text);
            }
            text
        })
    };
    let out = read(
        child
            .stdout
            .take()
            .map(|p| Box::new(p) as Box<dyn Read + Send>),
    );
    let err = read(
        child
            .stderr
            .take()
            .map(|p| Box::new(p) as Box<dyn Read + Send>),
    );
    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break Some(s),
            Ok(None) if start.elapsed() >= timeout => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(50)),
            Err(e) => return LoginCheck::Failed(format!("{program}: {e}")),
        }
    };
    let Some(status) = status else {
        return LoginCheck::Failed(format!("timeout after {} s", timeout.as_secs()));
    };
    if status.success() {
        return LoginCheck::Passed;
    }
    // The error output first: it says why; the standard output often holds a JSON state.
    let text = format!(
        "{}\n{}",
        err.join().unwrap_or_default(),
        out.join().unwrap_or_default()
    );
    let first = text
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty() && !matches!(*l, "{" | "}" | "[" | "]"))
        .unwrap_or("")
        .chars()
        .take(300)
        .collect::<String>();
    let code = status
        .code()
        .map_or_else(|| "a signal".to_string(), |c| format!("code {c}"));
    LoginCheck::Failed(if first.is_empty() {
        format!("exit {code}")
    } else {
        format!("exit {code}: {first}")
    })
}

impl Local {
    /// The named list `name`, or code 2 that cites `profiles.<name>` of the file: name not
    /// declared, or empty list.
    pub fn profile(&self, name: &str) -> Result<&Vec<String>> {
        match self.profiles.get(name) {
            Some(list) if !list.is_empty() => Ok(list),
            Some(_) => Err(AppError::usage(format!(
                "empty argument list: profiles.{name} of {FILE}"
            ))),
            None => Err(AppError::usage(format!(
                "profiles.{name} of {FILE} is not declared (named lists: {})",
                if self.profiles.is_empty() {
                    "none".to_string()
                } else {
                    self.profiles.keys().cloned().collect::<Vec<_>>().join(", ")
                }
            ))),
        }
    }
}

/// Entry `harness-cloud`: cloud pawn under a pseudo-terminal, which returns a session link.
#[derive(Deserialize, Serialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Cloud {
    pub pawn: Vec<String>,
    /// Cloud binary; absent: the one of the `harness` entry.
    #[serde(default)]
    pub bin: Option<String>,
    /// Start of the session link searched in the log; absent: no link is searched.
    #[serde(default)]
    pub link_prefix: Option<String>,
    /// Not empty: the cloud mode is disabled, with this reason.
    #[serde(default)]
    pub disabled_reason: String,
    /// argv that prints the final answer of a cloud session (`{session}`), or `running`. Absent:
    /// no report of a cloud pawn is read.
    #[serde(default)]
    pub report: Option<Vec<String>>,
}

/// Variables of the `report` argument list.
pub const REPORT_VARS: [&str; 3] = ["bin", "root", "session"];

impl Cloud {
    /// Binary of the cloud pawns: `bin`, else the one of the `harness` entry.
    pub fn bin_or<'a>(&'a self, local: &'a Local) -> &'a str {
        self.bin.as_deref().unwrap_or(&local.bin)
    }
}

/// Variables of `ARGV_VARS` that only the launch of a skipper replaces.
pub const SKIPPER_ARGV_VARS: [&str; 2] = ["epic_dir", "default_repo_dir"];

/// Variables of the argument lists, replaced at each launch (`agents::prepare`). The keys of
/// `vars`, `{skills_dir}` and `{memory_dir}` are replaced in the templates only.
pub const ARGV_VARS: [&str; 9] = [
    "bin",
    "session_id",
    "name",
    "worktree",
    "board",
    "root",
    "prompt",
    "epic_dir",
    "default_repo_dir",
];

pub fn path(paths: &Paths) -> PathBuf {
    paths.local_dir().join("harness.json")
}

/// Reads the declaration; a missing or invalid file exits with code 2.
pub fn load(paths: &Paths) -> Result<Harness> {
    load_optional(paths)?.ok_or_else(|| {
        AppError::usage(format!(
            "{} not found: copy a file from {EXAMPLES} to {FILE}, then adapt it",
            path(paths).display()
        ))
    })
}

/// Like `load`, without an error for a missing file.
pub fn load_optional(paths: &Paths) -> Result<Option<Harness>> {
    let path = path(paths);
    match std::fs::read_to_string(&path) {
        Ok(raw) => parse(&raw, &path).map(Some),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(AppError::usage(format!("read {}: {e}", path.display()))),
    }
}

/// Reads and checks the text of a declaration; `path` is for the messages.
pub fn parse(raw: &str, path: &Path) -> Result<Harness> {
    let h: Harness = serde_json::from_str(raw)
        .map_err(|e| AppError::usage(format!("{} invalid: {e}", path.display())))?;
    if let Some(bad) = h
        .harness
        .profiles
        .keys()
        .find(|k| !crate::repos::valid_name(k))
    {
        return Err(AppError::usage(format!(
            "{}, harness.profiles: invalid name '{bad}' (lowercase letters, digits and -)",
            path.display()
        )));
    }
    if let Some(login) = &h.harness.login {
        for (name, list) in [("check", &login.check), ("command", &login.command)] {
            if list.is_empty() {
                return Err(AppError::usage(format!(
                    "{}, harness.login.{name}: missing or empty argument list",
                    path.display()
                )));
            }
        }
    }
    if let Some(prefix) = h.cloud.as_ref().and_then(|c| c.link_prefix.as_deref()) {
        if !prefix.starts_with("https://") {
            return Err(AppError::usage(format!(
                "{}, harness-cloud.link_prefix: an https:// link only ({prefix})",
                path.display()
            )));
        }
    }
    Ok(h)
}

impl Harness {
    /// State of the cloud mode for the page: enabled, or the reason it is off.
    pub fn cloud_enabled(&self) -> std::result::Result<&Cloud, String> {
        match &self.cloud {
            None => Err(format!("No harness-cloud entry in {FILE}.")),
            Some(c) if !c.disabled_reason.trim().is_empty() => Err(c.disabled_reason.clone()),
            Some(c) => Ok(c),
        }
    }
}

impl Local {
    /// Variables `{skills_dir}` and `{memory_dir}` of the skills and the templates, when the field exists.
    pub fn dir_values(&self) -> Vec<(&'static str, String)> {
        [
            ("skills_dir", &self.skills_dir),
            ("memory_dir", &self.memory_dir),
        ]
        .into_iter()
        .filter_map(|(k, v)| v.clone().map(|v| (k, v)))
        .collect()
    }
}

/// Folder variables of an optional declaration.
pub fn dir_values(h: Option<&Harness>) -> Vec<(&'static str, String)> {
    h.map(|h| h.harness.dir_values()).unwrap_or_default()
}

fn is_executable(p: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    p.metadata()
        .map(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        .unwrap_or(false)
}

/// Finds the binary `bin`: a path (with `/`, `~/` allowed, relative to `root`), else a name
/// searched in `path_var`. `field` names the field in the error message.
pub fn find_bin(
    bin: &str,
    field: &str,
    root: &Path,
    path_var: Option<OsString>,
) -> Result<PathBuf> {
    let missing = || {
        AppError::usage(format!(
            "command not found: {bin} (field {field} of {FILE})"
        ))
    };
    if bin.is_empty() {
        return Err(missing());
    }
    if bin.contains('/') {
        let p = expand_home(bin);
        let p = if p.is_absolute() { p } else { root.join(p) };
        return if is_executable(&p) {
            Ok(p)
        } else {
            Err(missing())
        };
    }
    path_var
        .iter()
        .flat_map(std::env::split_paths)
        .map(|dir| dir.join(bin))
        .find(|p| is_executable(p))
        .ok_or_else(missing)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("csb-harness-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    const MINIMAL: &str = r#"{"harness": {"bin": "x", "pawn": ["{bin}"], "session": ["{bin}"]}}"#;

    #[test]
    fn every_shipped_example_is_valid() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join(EXAMPLES);
        let mut n = 0;
        for e in std::fs::read_dir(&dir).unwrap().flatten() {
            let path = e.path();
            if path.extension().is_none_or(|x| x != "json") {
                continue;
            }
            let raw = std::fs::read_to_string(&path).unwrap();
            let h = parse(&raw, &path).unwrap_or_else(|e| panic!("{}", e.message));
            assert!(!h.harness.pawn.is_empty() && !h.harness.session.is_empty());
            let lists = [&h.harness.pawn, &h.harness.session]
                .into_iter()
                .chain(h.harness.skipper.as_ref())
                .chain(h.harness.profiles.values())
                .chain(h.harness.login.iter().flat_map(|l| [&l.check, &l.command]))
                .chain(h.cloud.as_ref().map(|c| &c.pawn));
            for list in lists {
                assert_eq!(list[0], "{bin}", "{}", path.display());
                assert!(
                    !list.iter().any(|a| a == "--model" || a.contains("mcp__")),
                    "no model, no third-party tool: {}",
                    path.display()
                );
            }
            n += 1;
        }
        assert!(n >= 1, "no example in {}", dir.display());
        let starter = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/starter/harness.json");
        let raw = std::fs::read_to_string(&starter).unwrap();
        parse(&raw, &starter).unwrap_or_else(|e| panic!("{}", e.message));
        assert_eq!(
            raw,
            std::fs::read_to_string(dir.join("claude-code.json")).unwrap(),
            "the starter harness is the Claude Code example"
        );
    }

    /// Spec `harness`, "Shipped example": `profiles.review` names no model and allows no write
    /// tool.
    #[test]
    fn the_example_carries_a_read_only_review_list() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join(EXAMPLES)
            .join("claude-code.json");
        let h = parse(&std::fs::read_to_string(&path).unwrap(), &path).unwrap();
        let list = h.harness.profile("review").unwrap();
        assert_eq!(list[0], "{bin}");
        assert!(!list.iter().any(|a| a == "--model"), "{list:?}");
        for write in [
            "Edit",
            "Write",
            "NotebookEdit",
            "git push",
            "git commit",
            "gh pr comment",
        ] {
            assert!(!list.iter().any(|a| a.contains(write)), "{write}: {list:?}");
        }
        assert!(list.iter().any(|a| a == "--allowedTools"), "{list:?}");
    }

    /// Spec `harness`, "List of a review profile" and "Name not declared".
    #[test]
    fn named_lists_are_read_by_name() {
        let raw = r#"{"harness": {"bin": "x", "pawn": ["{bin}"], "session": ["{bin}"],
            "profiles": {"review": ["{bin}", "-p", "--session-id", "{session_id}"], "empty": []}}}"#;
        let h = parse(raw, Path::new("h.json")).unwrap();
        assert_eq!(
            h.harness.profile("review").unwrap(),
            &["{bin}", "-p", "--session-id", "{session_id}"]
        );
        let err = h.harness.profile("light").unwrap_err();
        assert_eq!(err.code, 2);
        assert!(
            err.message.contains("profiles.light of local/harness.json"),
            "{}",
            err.message
        );
        assert!(h
            .harness
            .profile("empty")
            .unwrap_err()
            .message
            .contains("profiles.empty"));
        let bad = r#"{"harness": {"bin": "x", "pawn": ["{bin}"], "session": ["{bin}"],
            "profiles": {"Big List": ["{bin}"]}}}"#;
        assert_eq!(parse(bad, Path::new("h.json")).unwrap_err().code, 2);
    }

    /// The declaration of the operator, when it exists: it parses without launching anything.
    #[test]
    fn the_private_declaration_parses() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(FILE);
        let Ok(raw) = std::fs::read_to_string(&path) else {
            return;
        };
        let h = parse(&raw, &path).unwrap_or_else(|e| panic!("{}", e.message));
        assert!(!h.harness.pawn.is_empty() && !h.harness.session.is_empty());
    }

    /// Spec `harness`, "Report argv": the shipped example names its script with `{session}`.
    #[test]
    fn the_example_reads_the_report_with_its_script() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join(EXAMPLES);
        let path = dir.join("claude-code.json");
        let h = parse(&std::fs::read_to_string(&path).unwrap(), &path).unwrap();
        let report = h.cloud.unwrap().report.unwrap();
        assert_eq!(report[0], "examples/harness/claude-report.sh");
        assert!(report.iter().any(|a| a == "{session}"), "{report:?}");
        assert!(is_executable(&dir.join("claude-report.sh")));
    }

    /// Spec `harness`, "Example declares the login".
    #[test]
    fn the_example_declares_the_login() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join(EXAMPLES)
            .join("claude-code.json");
        let h = parse(&std::fs::read_to_string(&path).unwrap(), &path).unwrap();
        let login = h.harness.login.as_ref().unwrap();
        assert_eq!(login.check, ["{bin}", "auth", "status"]);
        assert_eq!(login.command, ["{bin}", "auth", "login"]);
        assert_eq!(
            h.harness
                .login_command(Path::new("/home/op/.local/bin/claude"))
                .unwrap(),
            "/home/op/.local/bin/claude auth login"
        );
        assert_eq!(
            h.harness
                .login_command(Path::new("/home/o p/claude"))
                .unwrap(),
            "'/home/o p/claude' auth login",
            "each argument quoted for a shell"
        );
        assert!(parse(MINIMAL, Path::new("h"))
            .unwrap()
            .harness
            .login
            .is_none());
    }

    /// Spec `harness`, "Incomplete login entry".
    #[test]
    fn an_incomplete_login_entry_is_refused() {
        for login in [
            r#"{"check": ["{bin}", "auth", "status"]}"#,
            r#"{"check": ["{bin}"], "command": []}"#,
        ] {
            let raw = format!(
                r#"{{"harness": {{"bin": "x", "pawn": ["{{bin}}"], "session": ["{{bin}}"], "login": {login}}}}}"#
            );
            let err = parse(&raw, Path::new("/r/local/harness.json")).unwrap_err();
            assert_eq!(err.code, 2, "{login}");
            assert!(
                err.message.contains("harness.login.command"),
                "{}",
                err.message
            );
        }
        let raw = r#"{"harness": {"bin": "x", "pawn": ["{bin}"], "session": ["{bin}"],
            "login": {"check": ["{bin}"], "command": ["{bin}"], "url": "u"}}}"#;
        assert!(parse(raw, Path::new("h"))
            .unwrap_err()
            .message
            .contains("url"));
    }

    /// Spec `harness`, "Login of the harness" and "Check that hangs": exit code, first line of the
    /// error output, timeout, no shell.
    #[test]
    fn the_login_check_reads_the_exit_code() {
        let dir = temp("login");
        let argv = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let quick = Duration::from_secs(5);
        assert_eq!(run_check(&argv(&["true"]), &dir, quick), LoginCheck::Passed);
        assert_eq!(
            run_check(
                &argv(&["sh", "-c", "echo '{'; echo 'Not logged in' >&2; exit 1"]),
                &dir,
                quick
            ),
            LoginCheck::Failed("exit code 1: Not logged in".into())
        );
        assert_eq!(
            run_check(&argv(&["false"]), &dir, quick),
            LoginCheck::Failed("exit code 1".into())
        );
        assert_eq!(
            run_check(&argv(&["echo ok; true"]), &dir, quick),
            LoginCheck::Failed("echo ok; true: No such file or directory (os error 2)".into()),
            "no shell"
        );
        let start = Instant::now();
        assert_eq!(
            run_check(&argv(&["sleep", "5"]), &dir, Duration::from_millis(300)),
            LoginCheck::Failed("timeout after 0 s".into())
        );
        assert!(
            start.elapsed() < Duration::from_secs(3),
            "killed at the timeout"
        );
        assert_eq!(LOGIN_TIMEOUT, Duration::from_secs(30));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn argv_vars_are_engine_vars() {
        for v in REPORT_VARS {
            assert!(crate::agents::ENGINE_VARS.contains(&v), "{v}");
        }
        for v in ARGV_VARS {
            assert!(crate::agents::ENGINE_VARS.contains(&v), "{v}");
        }
    }

    #[test]
    fn missing_file_names_the_examples() {
        let dir = temp("absent");
        let p = Paths::new(Some(dir.clone()));
        assert!(load_optional(&p).unwrap().is_none());
        let err = load(&p).unwrap_err();
        assert_eq!(err.code, 2);
        assert!(err.message.contains(EXAMPLES), "{}", err.message);
        assert!(err.message.contains(FILE), "{}", err.message);
        std::fs::create_dir_all(dir.join("local")).unwrap();
        std::fs::write(dir.join("local/harness.json"), MINIMAL).unwrap();
        let h = load(&p).unwrap();
        assert!(h.cloud.is_none(), "no cloud entry");
        assert_eq!(
            h.cloud_enabled().unwrap_err(),
            format!("No harness-cloud entry in {FILE}.")
        );
        std::fs::write(dir.join("harness.json"), "{}").unwrap();
        assert!(load(&p).is_ok(), "a harness.json at the root is not read");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn unknown_field_is_refused_with_the_path() {
        let path = Path::new("/r/local/harness.json");
        for (bad, field) in [
            (
                r#"{"harness": {"bin": "x", "pawn": [], "session": [], "model": "m"}}"#,
                "model",
            ),
            (
                r#"{"harness": {"bin": "x", "pawn": [], "session": []}, "harness-cloud": {"pawn": [], "link": ""}}"#,
                "link",
            ),
            (
                r#"{"harness": {"bin": "x", "pawn": [], "session": []}, "other": 1}"#,
                "other",
            ),
        ] {
            let err = parse(bad, path).unwrap_err();
            assert_eq!(err.code, 2, "{bad}");
            assert!(
                err.message.contains("/r/local/harness.json"),
                "{}",
                err.message
            );
            assert!(err.message.contains(field), "{}", err.message);
        }
        assert_eq!(parse("{", path).unwrap_err().code, 2);
        assert_eq!(
            parse(r#"{"harness": {"bin": "x"}}"#, path)
                .unwrap_err()
                .code,
            2
        );
    }

    #[test]
    fn link_prefix_is_https_only() {
        let path = Path::new("h.json");
        let with = |prefix: &str| {
            format!(
                r#"{{"harness": {{"bin": "x", "pawn": [], "session": []}},
                    "harness-cloud": {{"pawn": ["{{bin}}"], "link_prefix": "{prefix}"}}}}"#
            )
        };
        for bad in ["http://example.test/s/", "javascript:alert(1)//", ""] {
            let err = parse(&with(bad), path).unwrap_err();
            assert_eq!(err.code, 2, "{bad}");
            assert!(err.message.contains("link_prefix"), "{}", err.message);
        }
        let h = parse(&with("https://example.test/s/"), path).unwrap();
        assert!(h.cloud_enabled().is_ok());
        let off = r#"{"harness": {"bin": "x", "pawn": [], "session": []},
                      "harness-cloud": {"pawn": ["{bin}"], "disabled_reason": "quota reached"}}"#;
        assert_eq!(
            parse(off, path).unwrap().cloud_enabled().unwrap_err(),
            "quota reached"
        );
    }

    #[test]
    fn dir_values_only_for_present_fields() {
        let h = parse(MINIMAL, Path::new("h")).unwrap();
        assert!(dir_values(Some(&h)).is_empty());
        assert!(dir_values(None).is_empty());
        let h = parse(
            r#"{"harness": {"bin": "x", "pawn": [], "session": [], "memory_dir": "~/.agent/memory"}}"#,
            Path::new("h"),
        )
        .unwrap();
        assert_eq!(
            dir_values(Some(&h)),
            vec![("memory_dir", "~/.agent/memory".to_string())]
        );
    }

    #[test]
    fn bin_from_path_home_or_root() {
        // Under the project root (in `target/`), so under the home folder: the `~/` test
        // uses a real file.
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join(format!("csb-harness-bin-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let bin_dir = dir.join("bin");
        std::fs::create_dir_all(&bin_dir).unwrap();
        let exe = bin_dir.join("agent-cli");
        std::fs::write(&exe, "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::write(bin_dir.join("plain"), "").unwrap();
        let path_var = Some(std::env::join_paths([Path::new("/nowhere"), &bin_dir]).unwrap());
        let root = Path::new("/root-dir");
        assert_eq!(
            find_bin("agent-cli", "bin", root, path_var.clone()).unwrap(),
            exe,
            "binary from the PATH"
        );
        assert_eq!(
            find_bin(&exe.display().to_string(), "bin", root, None).unwrap(),
            exe
        );
        assert_eq!(
            find_bin("bin/agent-cli", "bin", &dir, None).unwrap(),
            exe,
            "path relative to the root"
        );
        let home = PathBuf::from(std::env::var_os("HOME").unwrap());
        if let Ok(rel) = exe.strip_prefix(&home) {
            let tilde = format!("~/{}", rel.display());
            assert_eq!(find_bin(&tilde, "bin", root, None).unwrap(), exe);
        }
        assert_eq!(expand_home("~/a/b"), home.join("a/b"), "path with ~/");
        for (bin, field) in [
            ("absent", "bin"),
            ("plain", "bin"),
            ("~/absent/agent-cli", "bin"),
            ("", "harness-cloud.bin"),
        ] {
            let err = find_bin(bin, field, root, path_var.clone()).unwrap_err();
            assert_eq!(err.code, 2, "{bin}");
            assert!(
                err.message.contains(&format!("field {field} of {FILE}")),
                "{}",
                err.message
            );
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
