//! Declaration of the harness that launches the agents: `local/harness.json`, and nowhere else.
//!
//! The file gives the binary, the name of each option, the named models and permissions, and the
//! folders. The engine builds the commands (`agents.rs`): it knows neither the name nor the paths
//! of a tool. The repo ships examples in `examples/harness/`.

use crate::config::{expand_home, Paths};
use crate::residents::{self, Settings, REVIEW_ROLE};
use crate::{AppError, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Folder of the shipped examples, to copy to `local/harness.json`.
pub const EXAMPLES: &str = "examples/harness/";
/// Path of the file, relative to the root, for the messages.
pub const FILE: &str = "local/harness.json";
/// Name of the model and of the permissions of an agent that names none.
pub const DEFAULT: &str = "default";

/// Named argument lists (`models`, `permissions`).
pub type Lists = BTreeMap<String, Vec<String>>;

#[derive(Deserialize, Serialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Harness {
    /// Name in the `PATH` or path (`~/` allowed, relative to the board root).
    pub bin: String,
    /// Arguments of every local launch, right after the binary.
    pub args: Vec<String>,
    #[serde(default)]
    pub options: Options,
    /// Without `default`, an agent that names no model gets no model argument.
    #[serde(default)]
    pub models: Lists,
    /// `default` is required.
    pub permissions: Lists,
    #[serde(default)]
    pub cloud: Option<Cloud>,
    /// Login of the harness: the check that csb runs, the command that the operator runs.
    #[serde(default)]
    pub login: Option<Login>,
    /// Folder where `csb skills sync` links the assembled skills.
    #[serde(default)]
    pub skills_dir: Option<String>,
    /// Memory folder of the agents, given to the skills and the templates (`{memory_dir}`).
    #[serde(default)]
    pub memory_dir: Option<String>,
    /// Folder where csb reads the state of the routines.
    #[serde(default)]
    pub sessions_dir: Option<String>,
}

/// The option of the harness that receives each value of the engine. A value without an option is
/// not passed.
#[derive(Deserialize, Serialize, Clone, Debug, Default)]
#[serde(deny_unknown_fields)]
pub struct Options {
    #[serde(default)]
    pub session_id: Option<String>,
    #[serde(default)]
    pub name: Option<String>,
    /// Local pawn only.
    #[serde(default)]
    pub worktree: Option<String>,
}

/// Entry `cloud`: cloud pawn under a pseudo-terminal, which returns a session link.
#[derive(Deserialize, Serialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Cloud {
    /// Arguments between the model and the prompt.
    pub args: Vec<String>,
    /// Cloud binary; absent: the one of the file.
    #[serde(default)]
    pub bin: Option<String>,
    /// Start of the session link searched in the log; absent: no link is searched.
    #[serde(default)]
    pub link_prefix: Option<String>,
    /// Not empty: the cloud mode is disabled, with this reason.
    #[serde(default)]
    pub disabled_reason: String,
    /// Script that prints the final answer of a cloud session, or `running`; its arguments are the
    /// binary and the session. Absent: no report of a cloud pawn is read.
    #[serde(default)]
    pub report: Option<String>,
}

/// Entry `login`: two argument lists of `bin`. csb runs `check` and never runs `command`.
#[derive(Deserialize, Serialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Login {
    /// Exits with code 0 when the harness is logged in.
    #[serde(default)]
    pub check: Vec<String>,
    /// What the operator runs in a terminal to log in.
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

impl Harness {
    /// The login command as one line for a shell; None without a login entry.
    pub fn login_command(&self, bin: &Path) -> Option<String> {
        let login = self.login.as_ref()?;
        let mut line = crate::agents::shell_quote(&bin.display().to_string());
        for arg in &login.command {
            line.push(' ');
            line.push_str(&crate::agents::shell_quote(arg));
        }
        Some(line)
    }

    /// Runs the login check without a shell, killed after `timeout`. None without a login entry.
    pub fn check_login(&self, bin: &Path, cwd: &Path, timeout: Duration) -> Option<LoginCheck> {
        let login = self.login.as_ref()?;
        Some(run_check(bin, &login.check, cwd, timeout))
    }
}

/// Runs `program` with its output captured, killed after `timeout`.
fn run_check(program: &Path, args: &[String], cwd: &Path, timeout: Duration) -> LoginCheck {
    let child = Command::new(program)
        .args(args)
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn();
    let mut child = match child {
        Ok(c) => c,
        Err(e) => return LoginCheck::Failed(format!("{}: {e}", program.display())),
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
            Err(e) => return LoginCheck::Failed(format!("{}: {e}", program.display())),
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

impl Harness {
    /// Model arguments of the agent `who`: the list that it names, else `models.default`, else none.
    pub fn model_of(&self, who: &str, s: &Settings) -> Result<&[String]> {
        match &s.model {
            None => Ok(self.models.get(DEFAULT).map_or(&[], Vec::as_slice)),
            Some(name) => self.model_named(name, &format!("{who}.model of residents.json")),
        }
    }

    /// Model arguments of the list `name`; `key` says in a refusal who names it.
    pub fn model_named(&self, name: &str, key: &str) -> Result<&[String]> {
        named(&self.models, "models", name, key)
    }

    /// Permission arguments of the agent `who`: the list that it names, else
    /// `permissions.default`. A review never takes `default` in place of a missing name.
    pub fn permissions_of(&self, who: &str, s: &Settings) -> Result<&[String]> {
        if s.permissions.is_none() && who == residents::role_key(REVIEW_ROLE) {
            return Err(AppError::usage(NO_REVIEW_PERMISSIONS));
        }
        let name = s.permissions.as_deref().unwrap_or(DEFAULT);
        let key = format!("{who}.permissions of residents.json");
        named(&self.permissions, "permissions", name, &key)
    }

    /// Binary of the cloud pawns and its field: `cloud.bin`, else the one of the file.
    pub fn cloud_bin<'a>(&'a self, cloud: &'a Cloud) -> (&'a str, &'static str) {
        match &cloud.bin {
            Some(bin) => (bin, "cloud.bin"),
            None => (&self.bin, "bin"),
        }
    }
}

/// Why a review pawn does not start without permissions of its own.
pub const NO_REVIEW_PERMISSIONS: &str =
    "roles.review.permissions of residents.json is missing: name a read-only list of permissions \
     of local/harness.json. A review pawn never takes the default permissions in its place";

/// The list `name` of `lists`, or code 2 that cites `key` and the declared names.
fn named<'a>(lists: &'a Lists, field: &str, name: &str, key: &str) -> Result<&'a [String]> {
    lists.get(name).map(Vec::as_slice).ok_or_else(|| {
        let known: Vec<&str> = lists.keys().map(String::as_str).collect();
        AppError::usage(format!(
            "{key}: '{name}' is not declared in {field} of {FILE} (declared: {})",
            if known.is_empty() {
                "none".to_string()
            } else {
                known.join(", ")
            }
        ))
    })
}

/// Variables of the permissions and of the `args` of an agent, replaced at each launch
/// (`agents::prepare`). The keys of `vars`, `{skills_dir}` and `{memory_dir}` are replaced in the
/// templates only.
pub const ARGV_VARS: [&str; 4] = ["board", "root", "epic_dir", "default_repo_dir"];

/// Variables of `ARGV_VARS` that only the launch of a skipper replaces.
pub const SKIPPER_ARGV_VARS: [&str; 2] = ["epic_dir", "default_repo_dir"];

/// Variables of the former format: csb now puts these values in place itself.
const FORMER_VARS: [&str; 6] = ["bin", "session_id", "name", "worktree", "prompt", "session"];

/// `{word}` of lower-case letters, digits and `_` in an argument.
pub fn words(arg: &str) -> Vec<&str> {
    arg.split('{')
        .skip(1)
        .filter_map(|part| part.split_once('}').map(|(w, _)| w))
        .filter(|w| {
            !w.is_empty()
                && w.chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
        })
        .collect()
}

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
    let bad = |what: String| AppError::usage(format!("{}{what}", path.display()));
    let value: Value = serde_json::from_str(raw).map_err(|e| bad(format!(" invalid: {e}")))?;
    if let Some(moved) = former_keys(&value) {
        return Err(bad(format!(
            " has the former format. New place of each key: {}. See {EXAMPLES}claude-code.json",
            moved.join("; ")
        )));
    }
    let h: Harness = serde_json::from_value(value).map_err(|e| bad(format!(" invalid: {e}")))?;
    h.check().map_err(|e| bad(format!(", {e}")))?;
    Ok(h)
}

/// The keys of the former format (entries `harness` and `harness-cloud`), each with its new place;
/// None for another file.
fn former_keys(file: &Value) -> Option<Vec<String>> {
    let mut out = Vec::new();
    for entry in ["harness", "harness-cloud"] {
        let Some(v) = file.get(entry) else { continue };
        let Some(keys) = v.as_object() else {
            out.push(format!("{entry} → the top of the file"));
            continue;
        };
        for (key, value) in keys {
            let place = match (entry, key.as_str()) {
                ("harness", "pawn") => {
                    "args, options, models and permissions, named by roles.pawn of residents.json"
                        .to_string()
                }
                ("harness", "session") => "args, options, models and permissions: default, or \
                                           the names that a resident of residents.json carries"
                    .to_string(),
                ("harness", "skipper") => "models and permissions, named by roles.skipper of \
                                           residents.json, and roles.skipper.args"
                    .to_string(),
                ("harness", "profiles") => {
                    let names = value.as_object().into_iter().flat_map(|p| p.keys());
                    out.extend(names.map(|n| {
                        format!(
                            "harness.profiles.{n} → models and permissions, named by \
                             roles.review of residents.json (remove review.harness of each repo \
                             in config.json)"
                        )
                    }));
                    continue;
                }
                ("harness", "login") => "login, without {bin}".to_string(),
                ("harness", "bin" | "skills_dir" | "memory_dir" | "sessions_dir") => key.clone(),
                ("harness-cloud", "pawn") => {
                    "cloud.args, without {bin}, the model and {prompt}".to_string()
                }
                ("harness-cloud", "report") => {
                    "cloud.report, the path of the script alone".to_string()
                }
                ("harness-cloud", "bin" | "link_prefix" | "disabled_reason") => {
                    format!("cloud.{key}")
                }
                _ => "none, remove it".to_string(),
            };
            out.push(format!("{entry}.{key} → {place}"));
        }
        if keys.is_empty() {
            out.push(format!("{entry} → none, remove it"));
        }
    }
    (!out.is_empty()).then_some(out)
}

impl Harness {
    /// Refuses what the types let through: a bad or missing name, an empty list or option, a
    /// variable where csb replaces none, a link prefix outside `https://`.
    fn check(&self) -> std::result::Result<(), String> {
        for (field, lists) in [("models", &self.models), ("permissions", &self.permissions)] {
            if let Some(bad) = lists.keys().find(|k| !crate::repos::valid_name(k)) {
                return Err(format!(
                    "{field}: invalid name '{bad}' (lowercase letters, digits and -)"
                ));
            }
            if let Some((name, _)) = lists.iter().find(|(_, list)| list.is_empty()) {
                return Err(format!("{field}.{name}: empty argument list"));
            }
        }
        if !self.permissions.contains_key(DEFAULT) {
            return Err("permissions.default: missing".into());
        }
        let options = [
            ("session_id", &self.options.session_id),
            ("name", &self.options.name),
            ("worktree", &self.options.worktree),
        ];
        for (key, option) in options {
            if option.as_ref().is_some_and(|o| o.trim().is_empty()) {
                return Err(format!("options.{key}: empty; remove it to pass no value"));
            }
        }
        let mut lists: Vec<(String, &Vec<String>)> = vec![("args".into(), &self.args)];
        lists.extend(self.models.iter().map(|(n, l)| (format!("models.{n}"), l)));
        if let Some(c) = &self.cloud {
            lists.push(("cloud.args".into(), &c.args));
        }
        if let Some(l) = &self.login {
            lists.push(("login.check".into(), &l.check));
            lists.push(("login.command".into(), &l.command));
        }
        for (field, list) in lists {
            if list.is_empty() {
                return Err(format!("{field}: missing or empty argument list"));
            }
            let mut found = list.iter().flat_map(|a| words(a));
            if let Some(w) = found.find(|w| ARGV_VARS.contains(w) || FORMER_VARS.contains(w)) {
                return Err(format!(
                    "{field}: no variable is replaced here (got {{{w}}}); only permissions and \
                     the args of an agent take one"
                ));
            }
        }
        match self.cloud.as_ref().and_then(|c| c.link_prefix.as_deref()) {
            Some(p) if !p.starts_with("https://") => {
                Err(format!("cloud.link_prefix: an https:// link only ({p})"))
            }
            _ => Ok(()),
        }
    }

    /// State of the cloud mode for the page: enabled, or the reason it is off.
    pub fn cloud_enabled(&self) -> std::result::Result<&Cloud, String> {
        match &self.cloud {
            None => Err(format!("No cloud entry in {FILE}.")),
            Some(c) if !c.disabled_reason.trim().is_empty() => Err(c.disabled_reason.clone()),
            Some(c) => Ok(c),
        }
    }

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
    h.map(Harness::dir_values).unwrap_or_default()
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

    const MINIMAL: &str = r#"{"bin": "x", "args": ["-p"], "permissions": {"default": ["-s"]}}"#;

    /// `MINIMAL` with the keys of `more`.
    fn with(more: Value) -> String {
        let mut v: Value = serde_json::from_str(MINIMAL).unwrap();
        for (k, x) in more.as_object().unwrap() {
            v[k] = x.clone();
        }
        v.to_string()
    }

    fn refusal(raw: &str) -> String {
        let err = parse(raw, Path::new("/r/local/harness.json")).unwrap_err();
        assert_eq!(err.code, 2, "{raw}");
        assert!(
            err.message.contains("/r/local/harness.json"),
            "{}",
            err.message
        );
        err.message
    }

    fn example() -> Harness {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join(EXAMPLES)
            .join("claude-code.json");
        parse(&std::fs::read_to_string(&path).unwrap(), &path).unwrap()
    }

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
            assert!(h.models.is_empty(), "no model: {}", path.display());
            for word in ["--model", "mcp__", "/home/"] {
                assert!(!raw.contains(word), "{word}: {}", path.display());
            }
            n += 1;
        }
        assert!(n >= 1, "no example in {}", dir.display());
        let starter = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/starter/harness.json");
        assert_eq!(
            std::fs::read_to_string(starter).unwrap(),
            std::fs::read_to_string(dir.join("claude-code.json")).unwrap(),
            "the starter harness is the Claude Code example"
        );
    }

    // spec: harness / Shipped example / Sub-agent in the background
    #[test]
    fn the_example_waits_35_minutes_for_the_background_work() {
        let args = example().args;
        let at = args.iter().position(|a| a == "--settings").unwrap();
        let settings: Value = serde_json::from_str(&args[at + 1]).unwrap();
        let ms = &settings["env"]["CLAUDE_CODE_PRINT_BG_WAIT_CEILING_MS"];
        assert_eq!(ms, &(35 * 60 * 1000).to_string());
    }

    /// The permissions of the reviews in the example allow no write tool.
    #[test]
    fn the_example_carries_read_only_permissions() {
        let list = &example().permissions["read-only"];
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

    /// Spec `harness`, "Named models and permissions": the named list, else `default`, else no
    /// model; an unknown name cites its place and the declared names.
    #[test]
    fn models_and_permissions_are_read_by_name() {
        let settings = |model: Option<&str>, permissions: Option<&str>| Settings {
            model: model.map(String::from),
            permissions: permissions.map(String::from),
            args: Vec::new(),
        };
        let raw = with(serde_json::json!({
            "models": {"default": ["-m", "a"], "strong": ["-m", "b"]},
            "permissions": {"default": ["-s"], "read-only": ["-r"]}
        }));
        let h = parse(&raw, Path::new("h")).unwrap();
        let none = settings(None, None);
        assert_eq!(h.model_of("captain", &none).unwrap(), ["-m", "a"]);
        assert_eq!(h.permissions_of("captain", &none).unwrap(), ["-s"]);
        let own = settings(Some("strong"), Some("read-only"));
        assert_eq!(h.model_of("captain", &own).unwrap(), ["-m", "b"]);
        assert_eq!(h.permissions_of("roles.review", &own).unwrap(), ["-r"]);
        let bad = settings(Some("huge"), Some("open"));
        let err = h.model_of("roles.pawn", &bad).unwrap_err();
        assert_eq!(err.code, 2);
        for word in ["roles.pawn.model", "'huge'", "default, strong"] {
            assert!(err.message.contains(word), "{word}: {}", err.message);
        }
        let err = h.permissions_of("captain", &bad).unwrap_err();
        for word in ["captain.permissions", "'open'", "default, read-only"] {
            assert!(err.message.contains(word), "{word}: {}", err.message);
        }
        // Spec `team`, "Permissions not chosen".
        let err = h.permissions_of("roles.review", &none).unwrap_err();
        assert_eq!(err.code, 2);
        assert!(
            err.message.contains("roles.review.permissions"),
            "{}",
            err.message
        );
        // Spec `harness`, "No model declared".
        let h = parse(MINIMAL, Path::new("h")).unwrap();
        assert!(h.model_of("captain", &none).unwrap().is_empty());
        let err = h.model_of("captain", &own).unwrap_err();
        assert!(err.message.contains("declared: none"), "{}", err.message);
    }

    /// Spec `harness`, "Former format refused": each former key that the file carries, with its
    /// new place.
    #[test]
    fn the_former_format_is_refused_with_the_new_places() {
        let raw = r#"{"harness": {"bin": "x", "session": ["{bin}"], "sessions_dir": "~/s",
                                  "profiles": {"review": ["{bin}"], "light": ["{bin}"]}},
                      "harness-cloud": {"pawn": ["{bin}"], "report": ["r", "{session}"]}}"#;
        let message = refusal(raw);
        for word in [
            "harness.bin → bin",
            "harness.session → args, options, models and permissions",
            "harness.sessions_dir → sessions_dir",
            "harness.profiles.review → models and permissions, named by roles.review",
            "harness.profiles.light → ",
            "remove review.harness",
            "harness-cloud.pawn → cloud.args",
            "harness-cloud.report → cloud.report",
        ] {
            assert!(message.contains(word), "{word}: {message}");
        }
        for absent in ["harness.skipper", "harness.login", "harness-cloud.bin"] {
            assert!(!message.contains(absent), "{absent}: {message}");
        }
        let message = refusal(r#"{"harness-cloud": {"pawn": ["{bin}"]}}"#);
        assert!(message.contains("cloud.args"), "{message}");
        assert!(refusal(r#"{"harness": {}}"#).contains("former format"));
    }

    /// Spec `harness`, "Report argv": the shipped example names its script, which is executable.
    #[test]
    fn the_example_reads_the_report_with_its_script() {
        let report = example().cloud.unwrap().report.unwrap();
        assert_eq!(report, "examples/harness/claude-report.sh");
        assert!(is_executable(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join(report)
        ));
    }

    /// Spec `harness`, "Example declares the login".
    #[test]
    fn the_example_declares_the_login() {
        let h = example();
        let login = h.login.as_ref().unwrap();
        assert_eq!(login.check, ["auth", "status"]);
        assert_eq!(login.command, ["auth", "login"]);
        assert_eq!(
            h.login_command(Path::new("/home/op/.local/bin/claude"))
                .unwrap(),
            "/home/op/.local/bin/claude auth login"
        );
        assert_eq!(
            h.login_command(Path::new("/home/o p/claude")).unwrap(),
            "'/home/o p/claude' auth login",
            "each argument quoted for a shell"
        );
        assert!(parse(MINIMAL, Path::new("h")).unwrap().login.is_none());
    }

    /// Spec `harness`, "Incomplete login entry".
    #[test]
    fn an_incomplete_login_entry_is_refused() {
        for login in [
            serde_json::json!({"check": ["auth", "status"]}),
            serde_json::json!({"check": ["auth"], "command": []}),
        ] {
            let message = refusal(&with(serde_json::json!({ "login": login })));
            assert!(message.contains("login.command"), "{message}");
        }
        let login = serde_json::json!({"check": ["a"], "command": ["b"], "url": "u"});
        assert!(refusal(&with(serde_json::json!({ "login": login }))).contains("url"));
    }

    /// Spec `harness`, "Login of the harness" and "Check that hangs": exit code, first line of the
    /// error output, timeout, no shell.
    #[test]
    fn the_login_check_reads_the_exit_code() {
        let dir = temp("login");
        let argv = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let quick = Duration::from_secs(5);
        assert_eq!(
            run_check(Path::new("true"), &[], &dir, quick),
            LoginCheck::Passed
        );
        assert_eq!(
            run_check(
                Path::new("sh"),
                &argv(&["-c", "echo '{'; echo 'Not logged in' >&2; exit 1"]),
                &dir,
                quick
            ),
            LoginCheck::Failed("exit code 1: Not logged in".into())
        );
        assert_eq!(
            run_check(Path::new("false"), &[], &dir, quick),
            LoginCheck::Failed("exit code 1".into())
        );
        assert_eq!(
            run_check(Path::new("echo ok; true"), &[], &dir, quick),
            LoginCheck::Failed("echo ok; true: No such file or directory (os error 2)".into()),
            "no shell"
        );
        let start = Instant::now();
        assert_eq!(
            run_check(
                Path::new("sleep"),
                &argv(&["5"]),
                &dir,
                Duration::from_millis(300)
            ),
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
            format!("No cloud entry in {FILE}.")
        );
        std::fs::write(dir.join("harness.json"), "{}").unwrap();
        assert!(load(&p).is_ok(), "a harness.json at the root is not read");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn words_of_an_argument() {
        assert_eq!(
            words("Bash({board} *) {sesion_id} {a-b} {} {X}"),
            ["board", "sesion_id"]
        );
        assert_eq!(words("Edit(/{epic_dir}/**)"), ["epic_dir"]);
        assert!(words(r#"{"remote":{"id":"env_1"}}"#).is_empty(), "JSON");
    }

    /// Spec `harness`, "Declaration file" and "Options of the engine": the error names the file and
    /// the field.
    #[test]
    fn a_bad_declaration_is_refused_with_its_field() {
        let json = |v: Value| with(v);
        for (raw, field) in [
            (json(serde_json::json!({"model": "m"})), "model"),
            (
                json(serde_json::json!({"options": {"model": "-m"}})),
                "model",
            ),
            (
                json(serde_json::json!({"options": {"name": ""}})),
                "options.name",
            ),
            (
                json(serde_json::json!({"cloud": {"args": ["-c"], "link": ""}})),
                "link",
            ),
            (json(serde_json::json!({"cloud": {}})), "args"),
            (
                json(serde_json::json!({"cloud": {"args": []}})),
                "cloud.args",
            ),
            (json(serde_json::json!({"args": []})), "args"),
            (json(serde_json::json!({"args": ["{bin}", "-p"]})), "{bin}"),
            (
                json(serde_json::json!({"models": {"default": ["{board}"]}})),
                "models.default",
            ),
            (
                json(serde_json::json!({"cloud": {"args": ["-c", "{prompt}"]}})),
                "cloud.args",
            ),
            (
                json(serde_json::json!({"models": {"Big One": ["-m"]}})),
                "'Big One'",
            ),
            (
                json(serde_json::json!({"models": {"light": []}})),
                "models.light",
            ),
            (
                json(serde_json::json!({"permissions": {"read": ["-r"]}})),
                "permissions.default",
            ),
            (r#"{"bin": "x", "args": ["-p"]}"#.into(), "permissions"),
            (
                r#"{"bin": "x", "permissions": {"default": ["-s"]}}"#.into(),
                "args",
            ),
            (
                r#"{"args": ["-p"], "permissions": {"default": ["-s"]}}"#.into(),
                "bin",
            ),
            ("{".into(), "invalid"),
        ] {
            let message = refusal(&raw);
            assert!(message.contains(field), "{raw}: {message}");
        }
    }

    #[test]
    fn link_prefix_is_https_only() {
        let cloud = |prefix: &str| {
            with(serde_json::json!({"cloud": {"args": ["-c"], "link_prefix": prefix}}))
        };
        for bad in ["http://example.test/s/", "javascript:alert(1)//", ""] {
            assert!(refusal(&cloud(bad)).contains("link_prefix"), "{bad}");
        }
        let h = parse(&cloud("https://example.test/s/"), Path::new("h")).unwrap();
        assert!(h.cloud_enabled().is_ok());
        let off = with(
            serde_json::json!({"cloud": {"args": ["-c"], "disabled_reason": "quota reached"}}),
        );
        assert_eq!(
            parse(&off, Path::new("h"))
                .unwrap()
                .cloud_enabled()
                .unwrap_err(),
            "quota reached"
        );
    }

    #[test]
    fn dir_values_only_for_present_fields() {
        let h = parse(MINIMAL, Path::new("h")).unwrap();
        assert!(dir_values(Some(&h)).is_empty());
        assert!(dir_values(None).is_empty());
        let raw = with(serde_json::json!({"memory_dir": "~/.agent/memory"}));
        let h = parse(&raw, Path::new("h")).unwrap();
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
            ("", "cloud.bin"),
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
