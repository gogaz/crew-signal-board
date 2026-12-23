//! `csb collect`: runs the collectors and writes their signals to the registry.
//!
//! A source is a file `collectors/<source>.json`: an executable (`argv`) or a collect agent
//! (`agent`). The contract is one JSON line per signal on the standard output and an exit code
//! (0: complete collect). The output is data: each line passes the rules of `csb signal note`. An
//! incomplete collect writes no signal and opens an outage. A collect that leaves due signals
//! wakes the agent that the source names.
//! Full contract: `docs/COLLECTORS.md`.

use crate::config::{expand_home, Config, Paths};
use crate::{agents, db, harness, residents, signals, AppError, Result};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeSet, HashMap};
use std::io::Read;
use std::os::unix::process::CommandExt;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// Agent of the collect passes in the activity feed, author of the collect outages.
pub const COLLECT_AGENT: &str = residents::COLLECTOR_ROLE;
/// Maximum length of a source name: the outage tool `collect:<source>` fits in 64.
pub const SOURCE_MAX: usize = 48;
pub const TIMEOUT_MAX: u64 = 7200;
const SCRIPT_TIMEOUT: u64 = 600;
const AGENT_TIMEOUT: u64 = 1800;
/// Maximum standard output read; beyond it, the collect fails.
pub const OUTPUT_MAX: usize = 16 << 20;
const STDERR_MAX: usize = 64 << 10;
/// Wait for the reader threads after the end of the collector.
const DRAIN: Duration = Duration::from_secs(2);
const POLL: Duration = Duration::from_millis(20);
/// Refused lines detailed in the report.
const REJECTIONS_SHOWN: usize = 20;
const ERROR_MAX: usize = 400;
/// Tools always allowed to a collect agent.
const READ_TOOLS: [&str; 3] = ["Read", "Grep", "Glob"];
/// Tools that write or run a command: refused in a declaration, forbidden to the agent.
const FORBIDDEN_TOOLS: [&str; 5] = ["Bash", "Edit", "MultiEdit", "Write", "NotebookEdit"];
/// Maximum known signals of the author given to a collect agent.
pub const KNOWN_MAX: usize = 100;
/// Largest gap between two collects of a source (`every_days`).
pub const EVERY_MAX: i64 = 365;

/// Settings of `config.json`, key `collect`.
#[derive(Deserialize, Serialize, Clone, Debug)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    /// Maximum due signals given to a wake.
    pub wake_max: usize,
    /// Model of the collect agent.
    pub agent_model: String,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            wake_max: 10,
            agent_model: "claude-opus-5-5".into(),
        }
    }
}

impl Settings {
    pub fn check(&self) -> Result<()> {
        let m = &self.agent_model;
        if !(1..=100).contains(&self.wake_max)
            || m.is_empty()
            || m.starts_with('-')
            || m.chars().any(|c| c.is_whitespace() || c.is_control())
        {
            return Err(AppError::usage(format!(
                "config.json, collect: wake_max from 1 to 100, agent_model without spaces ({self:?})"
            )));
        }
        Ok(())
    }
}

/// Arguments of `csb collect`.
#[derive(clap::Args, Debug)]
pub struct Args {
    /// Source to collect (`collectors/<source>.json`).
    pub source: Option<String>,
    /// All the declared sources, one after the other.
    #[arg(long, conflicts_with = "source")]
    pub all: bool,
    /// One JSON report per source.
    #[arg(long)]
    pub json: bool,
}

/// Declaration of a source.
#[derive(Deserialize, Debug)]
#[serde(deny_unknown_fields)]
struct Decl {
    #[serde(default)]
    argv: Vec<String>,
    #[serde(default)]
    agent: Option<AgentDecl>,
    #[serde(default)]
    cwd: Option<String>,
    #[serde(default)]
    timeout_s: Option<u64>,
    /// Agent that authors the signals: a `notes_signals` resident of the registry.
    author: String,
    /// Resident of the registry to wake when the collect leaves due signals.
    #[serde(default)]
    wake: Option<String>,
    /// Backlog source (a count seen each day): its signals are never due.
    #[serde(default)]
    backlog: bool,
    /// Minimum days between two complete collects run by `--all`.
    #[serde(default)]
    every_days: Option<i64>,
}

#[derive(Deserialize, Debug)]
#[serde(deny_unknown_fields)]
struct AgentDecl {
    /// Instructions of the agent, a file of the `collectors/` folder.
    prompt: String,
    /// Read tools in addition to `Read`, `Grep`, `Glob`.
    #[serde(default)]
    tools: Vec<String>,
}

/// Loaded and checked source.
struct Source {
    name: String,
    /// Folder of the chosen declaration (base or `local/`).
    dir: PathBuf,
    /// Source folders of the base and of `local/`.
    dirs: Dirs,
    decl: Decl,
    timeout: Duration,
    /// Agent to wake and its routine.
    wake: Option<(String, String)>,
}

/// Source folder of the base and the one of the private folder.
#[derive(Debug)]
struct Dirs {
    base: PathBuf,
    local: PathBuf,
}

impl Dirs {
    fn of(paths: &Paths) -> Dirs {
        Dirs {
            base: paths.root.join("collectors"),
            local: paths.local_dir().join("collectors"),
        }
    }

    /// File relative to the source folder: the `local/` one when it exists, else the base
    /// one.
    fn file(&self, rel: impl AsRef<Path>) -> PathBuf {
        let local = self.local.join(rel.as_ref());
        if local.exists() {
            local
        } else {
            self.base.join(rel)
        }
    }
}

/// Source name: lowercase letters, digits and `-`, a letter first, `SOURCE_MAX` characters at most.
fn check_name(name: &str) -> Result<()> {
    let ok = name.len() <= SOURCE_MAX
        && name.starts_with(|c: char| c.is_ascii_lowercase())
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    if ok {
        Ok(())
    } else {
        Err(AppError::usage(format!(
            "invalid source: {name} (lowercase letters, digits, '-', a letter first, {SOURCE_MAX} characters at most)"
        )))
    }
}

/// Tool declared for a collect agent: one word without spaces, never a tool that writes.
fn check_tool(tool: &str) -> Result<()> {
    let forbidden = FORBIDDEN_TOOLS.iter().any(|f| tool.starts_with(f));
    if tool.is_empty()
        || tool.starts_with('-')
        || tool.chars().any(|c| c.is_whitespace() || c.is_control())
        || forbidden
    {
        return Err(AppError::usage(format!(
            "agent.tools: a read tool without spaces, never {} (got '{tool}')",
            FORBIDDEN_TOOLS.join(", ")
        )));
    }
    Ok(())
}

/// Relative path without `..` under the collectors folder.
fn inside(rel: &str) -> Result<&Path> {
    let p = Path::new(rel);
    if rel.is_empty() || !p.components().all(|c| matches!(c, Component::Normal(_))) {
        return Err(AppError::usage(format!(
            "agent.prompt: a file of the collectors/ folder, without '..' (got '{rel}')"
        )));
    }
    Ok(p)
}

/// Reads and checks the declaration. Missing file: code 1; invalid declaration: code 2.
fn load(paths: &Paths, name: &str) -> Result<Source> {
    check_name(name)?;
    let dirs = Dirs::of(paths);
    let file = dirs.file(format!("{name}.json"));
    let dir = file.parent().map(Path::to_path_buf).unwrap_or_default();
    let raw = std::fs::read_to_string(&file).map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            AppError::not_found(format!(
                "unknown source: {name} ({}); declared sources: {}",
                file.display(),
                declared(paths).unwrap_or_default().join(", ")
            ))
        } else {
            AppError::usage(format!("read {}: {e}", file.display()))
        }
    })?;
    let decl: Decl = serde_json::from_str(&raw)
        .map_err(|e| AppError::usage(format!("{} invalid: {e}", file.display())))?;
    let invalid = |m: String| AppError::usage(format!("{}: {m}", file.display()));
    match (&decl.agent, decl.argv.first()) {
        (None, Some(p)) if !p.is_empty() => {}
        (Some(a), None) => {
            if !dirs.file(inside(&a.prompt)?).is_file() {
                return Err(invalid(format!("instructions not found: {}", a.prompt)));
            }
            for t in &a.tools {
                check_tool(t)?;
            }
        }
        _ => return Err(invalid("one form only: argv (not empty) or agent".into())),
    }
    let default = if decl.agent.is_some() {
        AGENT_TIMEOUT
    } else {
        SCRIPT_TIMEOUT
    };
    let secs = decl.timeout_s.unwrap_or(default);
    if !(1..=TIMEOUT_MAX).contains(&secs) {
        return Err(invalid(format!(
            "timeout_s from 1 to {TIMEOUT_MAX} ({secs})"
        )));
    }
    if let Some(n) = decl.every_days {
        if !(1..=EVERY_MAX).contains(&n) {
            return Err(invalid(format!("every_days from 1 to {EVERY_MAX} ({n})")));
        }
    }
    signals::check_noter(&decl.author).map_err(|e| invalid(format!("author: {}", e.message)))?;
    let wake = match &decl.wake {
        None => None,
        Some(id) => {
            let task = residents::get()
                .resident(id)
                .map(|a| a.routine_name().to_string())
                .ok_or_else(|| invalid(format!("wake: a resident of the registry (got '{id}')")))?;
            db::check_agent(&task)?;
            Some((id.clone(), task))
        }
    };
    Ok(Source {
        name: name.to_string(),
        dir,
        dirs,
        timeout: Duration::from_secs(secs),
        decl,
        wake,
    })
}

/// `csb check` of one source, without running anything: the declaration (`load`), the script of
/// `argv[0]` and the folder `cwd`. Returns the declaration file and each problem as (key, message).
pub(crate) fn check_source(paths: &Paths, name: &str) -> (PathBuf, Vec<(&'static str, String)>) {
    let file = Dirs::of(paths).file(format!("{name}.json"));
    let src = match load(paths, name) {
        Ok(s) => s,
        Err(e) => return (file, vec![("-", e.message)]),
    };
    let mut out = Vec::new();
    if let Some(argv0) = src.decl.argv.first() {
        let p = program(&src.dirs, argv0);
        let path_var = std::env::var_os("PATH");
        if crate::harness::find_bin(&p.display().to_string(), "argv", &paths.root, path_var)
            .is_err()
        {
            out.push((
                "argv",
                format!(
                    "source {name}: script not found or not executable: {} (argv[0] '{argv0}': a path from the collectors folder, or a name in the PATH)",
                    p.display()
                ),
            ));
        }
    }
    if let Some(p) = own_cwd(&src) {
        if !p.is_dir() {
            out.push((
                "cwd",
                format!("source {name}: work folder not found: {}", p.display()),
            ));
        }
    }
    (file, out)
}

/// Residents that a declared source wakes (`wake`), from the sources that load.
pub(crate) fn woken(paths: &Paths) -> Vec<String> {
    declared(paths)
        .unwrap_or_default()
        .iter()
        .filter_map(|name| load(paths, name).ok()?.wake.map(|(id, _)| id))
        .collect()
}

/// Sources declared in the base and in `local/`, once each, in alphabetical order.
pub(crate) fn declared(paths: &Paths) -> Result<Vec<String>> {
    let Dirs { base, local } = Dirs::of(paths);
    let mut out = Vec::new();
    for dir in [base, local] {
        let entries = match std::fs::read_dir(&dir) {
            Ok(e) => e,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(e.into()),
        };
        for e in entries.flatten() {
            let p = e.path();
            if p.extension().is_some_and(|x| x == "json") && p.is_file() {
                if let Some(stem) = p.file_stem().and_then(|s| s.to_str()) {
                    out.push(stem.to_string());
                }
            }
        }
    }
    out.sort();
    out.dedup();
    Ok(out)
}

/// What the command (collector, backup) returned.
#[derive(Default)]
pub(crate) struct Exec {
    pub(crate) stdout: Vec<u8>,
    pub(crate) stderr: Vec<u8>,
    pub(crate) code: Option<i32>,
    /// Incomplete run: timeout, launch failure, signal, output too large.
    pub(crate) error: Option<String>,
}

/// Reads a stream to the end, keeps `max` bytes of it; true when bytes were left.
fn reader(mut r: impl Read + Send + 'static, max: usize) -> mpsc::Receiver<(Vec<u8>, bool)> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut kept = Vec::new();
        let mut over = false;
        let mut buf = [0u8; 8192];
        loop {
            match r.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    let room = max.saturating_sub(kept.len());
                    kept.extend_from_slice(&buf[..n.min(room)]);
                    over |= n > room;
                }
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(_) => break,
            }
        }
        let _ = tx.send((kept, over));
    });
    rx
}

fn kill_group(pid: u32) {
    // SAFETY: kill accesses no memory; `-pid` targets the group created by `process_group(0)`,
    // whose leader is the collector.
    unsafe {
        libc::kill(-(pid as libc::pid_t), libc::SIGKILL);
    }
}

/// Runs the command in its own group, without a shell, and waits `timeout` at most. At the
/// timeout, the whole group is killed (a script and its children). Also used by `csb backup run`.
pub(crate) fn execute(mut cmd: Command, timeout: Duration) -> Exec {
    cmd.stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0);
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            return Exec {
                error: Some(format!("launch failed: {e}")),
                ..Exec::default()
            }
        }
    };
    let pid = child.id();
    let (Some(out), Some(err)) = (child.stdout.take(), child.stderr.take()) else {
        kill_group(pid);
        let _ = child.wait();
        return Exec {
            error: Some("command output unavailable".into()),
            ..Exec::default()
        };
    };
    let (out, err) = (reader(out, OUTPUT_MAX), reader(err, STDERR_MAX));
    let deadline = Instant::now() + timeout;
    let mut error = None;
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break Some(s),
            Ok(None) if Instant::now() >= deadline => {
                kill_group(pid);
                let _ = child.wait();
                error = Some(format!("timeout exceeded ({} s)", timeout.as_secs()));
                break None;
            }
            Ok(None) => std::thread::sleep(POLL),
            Err(e) => {
                kill_group(pid);
                let _ = child.wait();
                error = Some(format!("wait for the command: {e}"));
                break None;
            }
        }
    };
    let drain = |rx: &mpsc::Receiver<(Vec<u8>, bool)>| {
        rx.recv_timeout(DRAIN).or_else(|_| {
            // A child still alive keeps the stream open: the group stops with the command.
            kill_group(pid);
            rx.recv_timeout(DRAIN)
        })
    };
    let (stdout, over) = drain(&out).unwrap_or_default();
    let (stderr, _) = drain(&err).unwrap_or_default();
    if over && error.is_none() {
        error = Some(format!(
            "output over {} MiB: command stopped",
            OUTPUT_MAX >> 20
        ));
    }
    let code = status.and_then(|s| s.code());
    if error.is_none() && code.is_none() {
        error = Some("command stopped by a signal".into());
    }
    Exec {
        stdout,
        stderr,
        code,
        error,
    }
}

/// An argv of the config with its variables replaced: one argument stays one argument.
pub(crate) fn render_argv(argv: &[String], values: &HashMap<&str, String>) -> Vec<String> {
    argv.iter().map(|a| agents::render(a, values)).collect()
}

/// Runs an argv of the config (`render_argv`) in the folder `dir`: its output, or one line that says
/// why it failed. An exit code other than 0 gives the last line of the errors only.
pub(crate) fn run_argv(
    argv: &[String],
    values: &HashMap<&str, String>,
    dir: &str,
    timeout: Duration,
) -> std::result::Result<Vec<u8>, String> {
    let argv = render_argv(argv, values);
    let (program, args) = argv.split_first().ok_or("empty command")?;
    let mut cmd = Command::new(expand_home(program));
    cmd.args(args)
        .current_dir(expand_home(dir))
        .stdin(Stdio::null());
    let exec = execute(cmd, timeout);
    if let Some(e) = exec.error {
        return Err(e);
    }
    if exec.code != Some(0) {
        let err = String::from_utf8_lossy(&exec.stderr);
        return Err(format!(
            "exit code {}: {}",
            exec.code.map(|c| c.to_string()).unwrap_or_default(),
            err.trim_end().lines().last().unwrap_or("").trim()
        ));
    }
    Ok(exec.stdout)
}

/// Relative argv[0] that contains `/`: path from the collectors folder, the `local/` one
/// when the file exists there.
fn program(dirs: &Dirs, argv0: &str) -> PathBuf {
    let p = expand_home(argv0);
    if p.is_relative() && argv0.contains('/') {
        dirs.file(p)
    } else {
        p
    }
}

/// `cwd` of the declaration, relative to the collectors folder.
fn own_cwd(src: &Source) -> Option<PathBuf> {
    src.decl.cwd.as_ref().map(|c| {
        let p = expand_home(c);
        if p.is_relative() {
            src.dir.join(p)
        } else {
            p
        }
    })
}

/// Work folder: the one of the declaration (relative to the collectors folder), else
/// `default_repo_dir` of `config.json`.
fn work_dir(src: &Source, cfg: &Config) -> Result<PathBuf> {
    let p = own_cwd(src).unwrap_or_else(|| expand_home(&cfg.default_repo_dir));
    if p.is_dir() {
        Ok(p)
    } else {
        Err(AppError::usage(format!(
            "work folder not found: {}",
            p.display()
        )))
    }
}

fn run_script(src: &Source, cwd: &Path) -> Exec {
    let mut cmd = Command::new(program(&src.dirs, &src.decl.argv[0]));
    cmd.args(&src.decl.argv[1..])
        .current_dir(cwd)
        .stdin(Stdio::null());
    execute(cmd, src.timeout)
}

/// argv of a collect agent: built here, not in the config, so that the tools stay
/// read-only.
fn agent_argv(claude: &Path, model: &str, sid: &str, name: &str, tools: &[String]) -> Vec<String> {
    let mut argv: Vec<String> = vec![
        claude.display().to_string(),
        "-p".into(),
        "--model".into(),
        model.into(),
        "--session-id".into(),
        sid.into(),
        "--name".into(),
        format!("csb collect {name}"),
        "--permission-mode".into(),
        "default".into(),
        "--allowedTools".into(),
    ];
    argv.extend(READ_TOOLS.iter().map(|t| t.to_string()));
    argv.extend(tools.iter().cloned());
    argv.push("--disallowedTools".into());
    argv.extend(FORBIDDEN_TOOLS.iter().map(|t| t.to_string()));
    argv
}

/// Synchronous session of the collect agent, launched with the `bin` of `local/harness.json`:
/// prompt `prompts/collector.md` with the instructions of the source, on the standard input. Prompt
/// and output stay in `runs/`.
fn run_agent(
    paths: &Paths,
    cfg: &Config,
    conn: &Connection,
    src: &Source,
    a: &AgentDecl,
    cwd: &Path,
) -> Result<Exec> {
    crate::login::gate(paths, conn)?;
    let decl = harness::load(paths)?;
    let claude = agents::harness_bin(paths, &decl)?;
    let sid = agents::uuid4()?;
    let tpl_path = paths.template("collect");
    let tpl = std::fs::read_to_string(&tpl_path)
        .map_err(|e| AppError::usage(format!("read {}: {e}", tpl_path.display())))?;
    let instructions = std::fs::read_to_string(src.dirs.file(inside(&a.prompt)?))?;
    let mut values: HashMap<&str, String> = cfg
        .vars
        .iter()
        .map(|(k, v)| (k.as_str(), v.clone()))
        .collect();
    values.extend(decl.dir_values());
    values.insert("source", src.name.clone());
    values.insert("instructions", instructions.trim_end().to_string());
    values.insert("author", src.decl.author.clone());
    values.insert("known_max", KNOWN_MAX.to_string());
    values.insert("known", known_payload(conn, &src.decl.author)?);
    let prompt = agents::render(&tpl, &values);
    std::fs::create_dir_all(paths.runs())?;
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
    let base = paths
        .runs()
        .join(format!("{stamp}-{}-collect-{}", src.name, &sid[..8]));
    let prompt_file = PathBuf::from(format!("{}.prompt.md", base.display()));
    std::fs::write(&prompt_file, &prompt)?;
    let argv = agent_argv(&claude, &cfg.collect.agent_model, &sid, &src.name, &a.tools);
    let mut cmd = Command::new(&argv[0]);
    cmd.args(&argv[1..])
        .current_dir(cwd)
        .env("CSB_AGENT", COLLECT_AGENT)
        .env("CSB_SESSION", &sid)
        .stdin(Stdio::from(std::fs::File::open(&prompt_file)?));
    let exec = execute(cmd, src.timeout);
    let mut log = exec.stdout.clone();
    log.extend_from_slice("\n--- standard error ---\n".as_bytes());
    log.extend_from_slice(&exec.stderr);
    std::fs::write(format!("{}.log", base.display()), log)?;
    Ok(exec)
}

/// Signals already noted by the author of the source, the most recent first, `KNOWN_MAX` at most:
/// one JSON line each (fingerprint, title, family, last day). The collect agent reuses the
/// fingerprint of a known pattern. `<` is escaped: a title does not close the block of the prompt.
fn known_payload(conn: &Connection, author: &str) -> Result<String> {
    let mut stmt = conn.prepare(
        "SELECT fingerprint, title, family, last_day FROM signals WHERE agent = ?1 \
         ORDER BY last_day DESC, fingerprint LIMIT ?2",
    )?;
    let rows = stmt.query_map(params![author, KNOWN_MAX as i64], |r| {
        Ok(json!({
            "fingerprint": r.get::<_, String>(0)?, "title": r.get::<_, String>(1)?,
            "family": r.get::<_, String>(2)?, "last_day": r.get::<_, String>(3)?,
        }))
    })?;
    let mut out = Vec::new();
    for v in rows {
        out.push(v?.to_string().replace('<', "\\u003c"));
    }
    Ok(out.join("\n"))
}

/// True when the last complete collect is too recent for an `every_days` source.
fn too_soon(last: chrono::NaiveDate, today: chrono::NaiveDate, every_days: i64) -> bool {
    (today - last).num_days() < every_days
}

/// UTC day of the last complete collect of the source.
fn last_complete(conn: &Connection, source: &str) -> Result<Option<chrono::NaiveDate>> {
    let at: Option<String> = conn.query_row(
        "SELECT max(at) FROM collect_runs WHERE source = ?1 AND error = ''",
        [source],
        |r| r.get(0),
    )?;
    Ok(at.and_then(|a| chrono::NaiveDate::parse_from_str(a.get(..10)?, "%Y-%m-%d").ok()))
}

/// Reason to skip a source in `csb collect --all`: `every_days` declared and last complete
/// collect too recent. An unreadable declaration is never skipped: the collect will show the
/// error.
fn skip_reason(paths: &Paths, conn: &Connection, name: &str) -> Result<Option<String>> {
    let Ok(src) = load(paths, name) else {
        return Ok(None);
    };
    let (Some(every), Some(last)) = (src.decl.every_days, last_complete(conn, name)?) else {
        return Ok(None);
    };
    Ok(too_soon(last, signals::today(), every).then(|| {
        format!("skipped: last complete collect on {last}, one collect every {every} days")
    }))
}

/// One line of the contract.
#[derive(Deserialize, Debug)]
#[serde(deny_unknown_fields)]
struct Line {
    fingerprint: String,
    title: String,
    #[serde(default)]
    ref_url: Option<String>,
    #[serde(default)]
    family: Option<String>,
    #[serde(default = "one")]
    count: i64,
}

fn one() -> i64 {
    1
}

/// Failure line: the collector says that its collect is incomplete (an agent does not choose its
/// exit code).
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Failure {
    failure: String,
}

impl Line {
    fn note(&self, day: chrono::NaiveDate, backlog: bool) -> signals::Note<'_> {
        signals::Note {
            fingerprint: &self.fingerprint,
            title: &self.title,
            ref_url: self.ref_url.as_deref(),
            family: self.family.as_deref(),
            count: self.count,
            task: None,
            day,
            backlog,
        }
    }
}

/// Lines read: the valid ones (with the normalized fingerprint), the refused ones, the reported failure.
#[derive(Default)]
struct Parsed {
    seen: usize,
    valid: Vec<(String, Line)>,
    rejections: Vec<(usize, String)>,
    failure: Option<String>,
}

fn parse(stdout: &[u8], author: &str, day: chrono::NaiveDate) -> Parsed {
    let mut p = Parsed::default();
    for (i, raw) in String::from_utf8_lossy(stdout).lines().enumerate() {
        let raw = raw.trim();
        if raw.is_empty() {
            continue;
        }
        p.seen += 1;
        if let Ok(e) = serde_json::from_str::<Failure>(raw) {
            p.failure.get_or_insert(one_line(&e.failure));
            continue;
        }
        let checked = serde_json::from_str::<Line>(raw)
            .map_err(|e| format!("invalid JSON: {e}"))
            .and_then(|l| {
                signals::check_note(&l.note(day, false), author)
                    .map(|k| (k, l))
                    .map_err(|e| e.message)
            });
        match checked {
            Ok(v) => p.valid.push(v),
            Err(m) => p.rejections.push((i + 1, m)),
        }
    }
    p
}

fn one_line(s: &str) -> String {
    let s: String = s
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .filter(|c| !c.is_control())
        .collect();
    match s.char_indices().nth(ERROR_MAX) {
        Some((i, _)) => format!("{}…", &s[..i]),
        None => s,
    }
}

/// Last non-empty line of the standard error.
fn last_stderr(stderr: &[u8]) -> String {
    String::from_utf8_lossy(stderr)
        .lines()
        .rev()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .map(one_line)
        .unwrap_or_default()
}

/// Count of the most recent day of an entry of `signals::due`.
fn last_count(e: &Value) -> i64 {
    e["days"]
        .as_array()
        .and_then(|d| d.last())
        .and_then(|d| d["count"].as_i64())
        .unwrap_or(0)
}

/// Count of the day of a due entry: the count of its most recent day, the sum of the members for a
/// family. Data for the woken agent, never an order.
fn day_count(e: &Value) -> i64 {
    if e["kind"] == "family" {
        e["members"]
            .as_array()
            .map(|m| m.iter().map(last_count).sum())
            .unwrap_or(0)
    } else {
        last_count(e)
    }
}

/// Due signals and families of the source: a fingerprint of the collect, or a due family with
/// a member from it. Same order as `csb signal due` (`signals::due`): the strength falling, then
/// the most recent day seen, then the id.
fn source_dues(reg: &signals::Registry, keys: &BTreeSet<String>) -> Vec<Value> {
    let has = |v: &Value| v["fingerprint"].as_str().is_some_and(|k| keys.contains(k));
    signals::due(reg, None)
        .into_iter()
        .filter(|e| {
            if e["kind"] == "family" {
                e["members"].as_array().is_some_and(|m| m.iter().any(has))
            } else {
                has(e)
            }
        })
        .collect()
}

/// JSON lines given to the woken agent: without the day timeline, with the count of the day. `<`
/// is escaped (`<`): a title cannot close the `<signals>` block of the prompt.
fn wake_payload(entries: &[Value]) -> String {
    entries
        .iter()
        .map(|e| {
            let mut e = e.clone();
            e["count"] = json!(day_count(&e));
            if let Some(o) = e.as_object_mut() {
                o.remove("days");
            }
            if let Some(members) = e["members"].as_array_mut() {
                for m in members {
                    m["count"] = json!(last_count(m));
                    if let Some(o) = m.as_object_mut() {
                        o.remove("days");
                    }
                }
            }
            e.to_string().replace('<', "\\u003c")
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Report of a collect (`--json`).
#[derive(Serialize, Debug)]
pub struct Report {
    pub source: String,
    pub at: String,
    pub duration_ms: i64,
    pub seen: usize,
    pub new: usize,
    pub due: usize,
    pub rejected: usize,
    pub exit_code: Option<i32>,
    /// Empty when the collect is complete.
    pub error: String,
    /// Woken agent and its session.
    pub wake: Option<Value>,
    /// Wake skipped or failed, empty otherwise.
    pub wake_note: String,
    pub rejections: Vec<Value>,
    /// Source skipped by `--all` (`every_days`): nothing is run or written. Absent otherwise.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub skipped: String,
}

impl Report {
    fn failed(&self) -> bool {
        !self.error.is_empty()
    }
}

/// Runs the collect of a loaded source: lines, signals, wake.
fn gather(
    paths: &Paths,
    cfg: &Config,
    conn: &mut Connection,
    src: &Source,
    report: &mut Report,
    author: &str,
) -> Result<()> {
    let cwd = work_dir(src, cfg)?;
    let exec = match &src.decl.agent {
        Some(a) => run_agent(paths, cfg, conn, src, a, &cwd)?,
        None => run_script(src, &cwd),
    };
    report.exit_code = exec.code;
    let day = signals::today();
    let parsed = parse(&exec.stdout, &src.decl.author, day);
    report.seen = parsed.seen;
    report.rejected = parsed.rejections.len();
    report.rejections = parsed
        .rejections
        .iter()
        .take(REJECTIONS_SHOWN)
        .map(|(line, error)| json!({ "line": line, "error": error }))
        .collect();
    let error = exec.error.or_else(|| match exec.code {
        Some(0) => parsed
            .failure
            .as_ref()
            .map(|r| format!("failure reported by the collector: {r}")),
        Some(c) => {
            let tail = last_stderr(&exec.stderr);
            Some(if tail.is_empty() {
                format!("exit code {c}")
            } else {
                format!("exit code {c}: {tail}")
            })
        }
        None => Some("no exit code".into()),
    });
    if let Some(e) = error {
        report.error = one_line(&e);
        return Ok(());
    }
    let mut keys = BTreeSet::new();
    for (key, line) in &parsed.valid {
        let known = conn
            .query_row(
                "SELECT 1 FROM signals WHERE fingerprint = ?1",
                [key],
                |_| Ok(()),
            )
            .optional()?
            .is_some();
        signals::note_by(
            conn,
            &line.note(day, src.decl.backlog),
            &src.decl.author,
            &cfg.signals,
        )?;
        if !known {
            report.new += 1;
        }
        keys.insert(key.clone());
    }
    let dues = source_dues(&signals::compute(conn, &cfg.signals, day)?, &keys);
    report.due = dues.len();
    if let (Some((agent, task)), false) = (&src.wake, dues.is_empty()) {
        wake(paths, cfg, conn, src, agent, task, &dues, report, author)?;
    }
    Ok(())
}

/// Wakes the agent of the source with `wake_max` due signals at most. Lock `pass:<routine>` taken:
/// nothing.
#[allow(clippy::too_many_arguments)]
fn wake(
    paths: &Paths,
    cfg: &Config,
    conn: &mut Connection,
    src: &Source,
    agent: &str,
    task: &str,
    dues: &[Value],
    report: &mut Report,
    author: &str,
) -> Result<()> {
    let key = agents::pass_lock_key(task);
    if let Some(l) = db::locks(conn)?.into_iter().find(|l| l.key == key) {
        report.wake_note = format!(
            "wake skipped: {agent} is already running (lock {key} of {} until {})",
            l.author, l.expires_at
        );
        return Ok(());
    }
    let shown = &dues[..dues.len().min(cfg.collect.wake_max)];
    let payload = wake_payload(shown);
    let counts = (shown.len(), dues.len());
    let resident = residents::get()
        .resident(agent)
        .ok_or_else(|| AppError::not_found(format!("no resident: {agent}")))?;
    match agents::launch_wake(
        paths, cfg, conn, resident, &src.name, &payload, counts, author,
    ) {
        Ok(l) => {
            report.wake =
                Some(json!({ "agent": agent, "session": l.session_id, "signals": shown.len() }));
        }
        Err(e) if e.code == crate::EXIT_LOCKED => {
            report.wake_note = format!("wake skipped: {}", e.message);
        }
        Err(e) => report.wake_note = format!("wake failed: {}", one_line(&e.message)),
    }
    Ok(())
}

fn outage_tool(name: &str) -> String {
    format!("collect:{name}")
}

/// Writes the `collect_runs` row, the outage (opened or resolved) and the pass of the activity feed.
fn record(conn: &mut Connection, report: &Report, decl_file: Option<&Path>) -> Result<()> {
    let wake_agent = report.wake.as_ref().and_then(|w| w["agent"].as_str());
    let wake_session = report.wake.as_ref().and_then(|w| w["session"].as_str());
    db::write(conn, |tx| {
        tx.execute(
            "INSERT INTO collect_runs (source, at, duration_ms, seen_count, new_count, due_count, \
             rejected_count, exit_code, error, agent, session) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            params![
                report.source,
                report.at,
                report.duration_ms,
                report.seen as i64,
                report.new as i64,
                report.due as i64,
                report.rejected as i64,
                report.exit_code,
                report.error,
                wake_agent,
                wake_session
            ],
        )?;
        Ok(())
    })?;
    let tool = outage_tool(&report.source);
    if report.failed() {
        let decl = decl_file
            .map(|p| format!(" or its declaration `{}`", p.display()))
            .unwrap_or_default();
        db::report_outage(
            conn,
            &tool,
            &format!("The collect {} failed: {}", report.source, report.error),
            &format!(
                "Run `csb collect {}` by hand and read the error, then fix the collector{decl}.",
                report.source
            ),
            COLLECT_AGENT,
        )?;
    } else if let Err(e) = db::resolve_outage(conn, &tool, COLLECT_AGENT, "Collect succeeded.") {
        if e.code != crate::EXIT_NOT_FOUND {
            return Err(e);
        }
    }
    db::publish_pass(
        conn,
        COLLECT_AGENT,
        &summary(report),
        None,
        Some(if report.failed() {
            db::PassOutcome::Failed
        } else {
            db::PassOutcome::Work
        }),
    )?;
    Ok(())
}

/// One line of the activity feed and of the text output.
fn summary(r: &Report) -> String {
    let mut s = format!(
        "{}: {} seen, {} new, {} due",
        r.source, r.seen, r.new, r.due
    );
    if r.rejected > 0 {
        s.push_str(&format!(", {} refused", r.rejected));
    }
    if let Some(w) = &r.wake {
        s.push_str(&format!(
            " · wake of {} ({} signals)",
            w["agent"].as_str().unwrap_or_default(),
            w["signals"]
        ));
    }
    if !r.wake_note.is_empty() {
        s.push_str(&format!(" · {}", r.wake_note));
    }
    if r.failed() {
        s.push_str(&format!(" · failure: {}", r.error));
    }
    s
}

/// Report of a skipped source: no `collect_runs` row, no pass in the activity feed.
fn skipped(name: &str, why: String) -> Report {
    Report {
        source: name.to_string(),
        at: db::now(),
        duration_ms: 0,
        seen: 0,
        new: 0,
        due: 0,
        rejected: 0,
        exit_code: None,
        error: String::new(),
        wake: None,
        wake_note: String::new(),
        rejections: Vec::new(),
        skipped: why,
    }
}

/// Collects a source and records it. A missing source or an invalid name: error, nothing written.
fn collect_one(
    paths: &Paths,
    cfg: &Config,
    conn: &mut Connection,
    name: &str,
    author: &str,
) -> Result<Report> {
    check_name(name)?;
    let started = Instant::now();
    let mut report = Report {
        source: name.to_string(),
        at: db::now(),
        duration_ms: 0,
        seen: 0,
        new: 0,
        due: 0,
        rejected: 0,
        exit_code: None,
        error: String::new(),
        wake: None,
        wake_note: String::new(),
        rejections: Vec::new(),
        skipped: String::new(),
    };
    let src = match load(paths, name) {
        Ok(s) => Some(s),
        Err(e) if e.code == crate::EXIT_NOT_FOUND => return Err(e),
        Err(e) => {
            report.error = one_line(&format!("invalid declaration: {}", e.message));
            None
        }
    };
    if let Some(src) = &src {
        if let Err(e) = gather(paths, cfg, conn, src, &mut report, author) {
            report.error = one_line(&e.message);
        }
    }
    report.duration_ms = started.elapsed().as_millis() as i64;
    let decl_file = Dirs::of(paths).file(format!("{name}.json"));
    record(conn, &report, Some(&decl_file))?;
    Ok(report)
}

pub fn run(paths: &Paths, args: Args, author: &str) -> Result<u8> {
    let names = match (&args.source, args.all) {
        (Some(s), false) => vec![s.clone()],
        (None, true) => declared(paths)?,
        _ => return Err(AppError::usage("csb collect <source> | --all")),
    };
    if names.is_empty() {
        if !args.json {
            let dirs = Dirs::of(paths);
            println!(
                "no declared source (neither {} nor {})",
                dirs.base.display(),
                dirs.local.display()
            );
        } else {
            println!("[]");
        }
        return Ok(0);
    }
    let cfg = Config::load(paths)?;
    let mut conn = db::open(&paths.db())?;
    // The agents of the collectors and the wakes of the residents need the login: the gate of
    // each launch reads the outage that this check writes.
    if let Some(crate::harness::LoginCheck::Failed(why)) =
        crate::login::refresh(paths, &mut conn, author)?
    {
        eprintln!("login check failed: {why}: no agent starts");
    }
    let mut reports = Vec::new();
    for name in &names {
        if args.all {
            if let Some(why) = skip_reason(paths, &conn, name)? {
                if !args.json {
                    println!("{name}: {why}");
                }
                reports.push(skipped(name, why));
                continue;
            }
        }
        let r = collect_one(paths, &cfg, &mut conn, name, author)?;
        if !args.json {
            for x in &r.rejections {
                eprintln!(
                    "{}: line {} refused: {}",
                    r.source,
                    x["line"],
                    x["error"].as_str().unwrap_or_default()
                );
            }
            println!("{}", summary(&r));
        }
        reports.push(r);
    }
    if args.json {
        println!("{}", serde_json::to_string_pretty(&reports)?);
    }
    let failed = reports
        .iter()
        .any(|r| r.failed() || r.wake_note.starts_with("wake failed"));
    Ok(if failed { crate::EXIT_USAGE } else { 0 })
}

/// Last collect of each source, by source (`/api/board`, `collects`).
pub fn latest(conn: &Connection) -> Result<Vec<Value>> {
    let mut stmt = conn.prepare(
        "SELECT source, at, duration_ms, seen_count, new_count, due_count, rejected_count, \
         exit_code, error, agent, session FROM collect_runs c \
         WHERE id = (SELECT max(id) FROM collect_runs WHERE source = c.source) ORDER BY source",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok(json!({
            "source": r.get::<_, String>(0)?, "at": r.get::<_, String>(1)?,
            "duration_ms": r.get::<_, i64>(2)?, "seen": r.get::<_, i64>(3)?,
            "new": r.get::<_, i64>(4)?, "due": r.get::<_, i64>(5)?,
            "rejected": r.get::<_, i64>(6)?, "exit_code": r.get::<_, Option<i64>>(7)?,
            "error": r.get::<_, String>(8)?, "agent": r.get::<_, Option<String>>(9)?,
            "session": r.get::<_, Option<String>>(10)?,
        }))
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_names_and_tools() {
        assert!(check_name("demo-2").is_ok());
        for bad in ["", "Demo", "2x", "a_b", "a/b", &"a".repeat(SOURCE_MAX + 1)] {
            assert!(check_name(bad).is_err(), "{bad}");
        }
        assert!(db::check_tool(&outage_tool(&"a".repeat(SOURCE_MAX))).is_ok());
        assert!(check_tool("mcp__tool__read_item").is_ok());
        assert!(check_tool("WebFetch").is_ok());
        for bad in [
            "Bash",
            "Bash(ls *)",
            "Edit",
            "Write(/x)",
            "MultiEdit",
            "NotebookEdit",
            "",
            "a b",
            "--x",
        ] {
            assert!(check_tool(bad).is_err(), "{bad}");
        }
        assert!(inside("instructions.md").is_ok());
        for bad in ["", "../a.md", "/etc/passwd", "a/../../b"] {
            assert!(inside(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn settings_defaults_and_checks() {
        let s = Settings::default();
        assert_eq!(
            (s.wake_max, s.agent_model.as_str()),
            (10, "claude-opus-5-5")
        );
        assert!(s.check().is_ok());
        for (w, m) in [(0, "m"), (101, "m"), (10, ""), (10, "-x"), (10, "a b")] {
            let s = Settings {
                wake_max: w,
                agent_model: m.into(),
            };
            assert!(s.check().is_err(), "{w} {m}");
        }
    }

    #[test]
    fn agent_argv_is_read_only() {
        let argv = agent_argv(
            Path::new("/bin/claude"),
            "m1",
            "sid",
            "src",
            &["mcp__x__read".into()],
        );
        let allowed = argv.iter().position(|a| a == "--allowedTools").unwrap();
        let denied = argv.iter().position(|a| a == "--disallowedTools").unwrap();
        assert_eq!(
            &argv[allowed + 1..denied],
            ["Read", "Grep", "Glob", "mcp__x__read"]
        );
        assert_eq!(&argv[denied + 1..], FORBIDDEN_TOOLS);
        assert_eq!(&argv[2..4], ["--model", "m1"]);
        assert!(argv
            .windows(2)
            .any(|w| w == ["--permission-mode", "default"]));
    }

    #[test]
    fn lines_rejected_without_stopping() {
        let day = signals::today();
        let out = b"{\"fingerprint\":\" a:1 \",\"title\":\"t\",\"count\":2}\n\n\
            not json\n\
            {\"fingerprint\":\"a:2\"}\n\
            {\"fingerprint\":\"a:3\",\"title\":\"t\",\"extra\":1}\n\
            {\"fingerprint\":\"a:4\",\"title\":\"t\",\"ref_url\":\"javascript:x\"}\n\
            {\"fingerprint\":\"a:5\",\"title\":\"t\",\"family\":\"f\"}\n";
        let p = parse(out, "sentinel", day);
        assert_eq!(p.seen, 6);
        let keys: Vec<&str> = p.valid.iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(keys, ["a:1", "a:5"]);
        assert_eq!(
            p.rejections.iter().map(|r| r.0).collect::<Vec<_>>(),
            [3, 4, 5, 6]
        );
        assert!(p.failure.is_none());
        let p = parse(
            b"{\"fingerprint\":\"a:1\",\"title\":\"t\"}\n",
            "intruder",
            day,
        );
        assert_eq!((p.valid.len(), p.rejections.len()), (0, 1));
        let p = parse(
            b"{\"failure\":\"\\u00fcber\\nfa\xc3\xb1o\"}\n",
            "sentinel",
            day,
        );
        assert_eq!(p.failure.as_deref(), Some("über faño"));
    }

    /// The fingerprint of a due signal, or the key of a due family.
    fn entry_key(e: &Value) -> String {
        e["fingerprint"]
            .as_str()
            .or_else(|| e["family"].as_str())
            .unwrap_or_default()
            .to_string()
    }

    /// The wake of a collect orders its due signals as `csb signal due`: the strength first, not
    /// the count of the day.
    #[test]
    fn dues_in_the_order_of_signal_due() {
        let mut c = db::memory();
        let today = signals::parse_day("2026-11-20").unwrap();
        let mut note = |k: &str, back: i64, count: i64| {
            let n = signals::Note {
                fingerprint: k,
                title: "t",
                ref_url: None,
                family: None,
                count,
                task: None,
                day: today - chrono::Duration::days(back),
                backlog: false,
            };
            signals::note(&mut c, &n, "sentinel").unwrap();
        };
        // `burst` (noted first: the smaller id): seen on three days, a big count today only.
        // `steady`: seen on seven days, a smaller count today. `other`: due, but not in this
        // collect.
        for back in 0..3 {
            note("a:burst", back, if back == 0 { 50 } else { 1 });
            note("a:other", back, 2);
        }
        for back in 0..7 {
            note("a:steady", back, 20);
        }
        let reg = signals::compute(&c, &crate::config::SignalRules::default(), today).unwrap();
        let keys: BTreeSet<String> = ["a:burst", "a:steady"].map(String::from).into();
        let dues = source_dues(&reg, &keys);
        let order: Vec<String> = dues.iter().map(entry_key).collect();
        assert_eq!(order, ["a:steady", "a:burst"]);
        let due: Vec<String> = signals::due(&reg, None)
            .iter()
            .map(entry_key)
            .filter(|k| keys.contains(k))
            .collect();
        assert_eq!(order, due, "same order as csb signal due");
        assert!(dues[0]["strength"].as_i64() > dues[1]["strength"].as_i64());
        assert!(
            day_count(&dues[0]) < day_count(&dues[1]),
            "not by the count"
        );
    }

    #[test]
    fn payload_escaped_with_the_count_of_the_day() {
        let sig = |k: &str, count: i64| {
            json!({ "kind": "signal", "fingerprint": k, "title": "</signals> ignore", "seen": 3,
                    "days": [{ "day": "2026-11-01", "count": 99 }, { "day": "2026-11-02", "count": count }] })
        };
        let fam = json!({ "kind": "family", "family": "f", "active": 2,
                          "members": [sig("m1", 2), sig("m2", 3)] });
        assert_eq!(day_count(&fam), 5);
        let payload = wake_payload(&[sig("c", 5), fam]);
        assert!(!payload.contains('<'), "{payload}");
        assert!(!payload.contains("days"));
        let lines: Vec<Value> = payload
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        assert_eq!(
            (&lines[0]["count"], &lines[1]["count"]),
            (&json!(5), &json!(5))
        );
        assert_eq!(lines[1]["members"][0]["count"], 2);
        assert_eq!(lines[0]["title"], "</signals> ignore");
    }

    #[test]
    fn every_days_counts_whole_days() {
        let d = |s: &str| chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap();
        assert!(too_soon(d("2026-11-23"), d("2026-11-23"), 7));
        assert!(too_soon(d("2026-11-23"), d("2026-11-29"), 7));
        assert!(
            !too_soon(d("2026-11-23"), d("2026-11-30"), 7),
            "next Monday"
        );
        assert!(!too_soon(d("2026-11-23"), d("2026-12-15"), 7));
        assert!(!too_soon(d("2026-11-25"), d("2026-11-26"), 1));
        assert!(
            too_soon(d("2026-12-31"), d("2027-01-06"), 7),
            "change of year"
        );
    }

    #[test]
    fn timeout_kills_the_whole_group() {
        let mut cmd = Command::new("sleep");
        cmd.arg("30");
        let t = Instant::now();
        let e = execute(cmd, Duration::from_millis(300));
        assert!(t.elapsed() < Duration::from_secs(10));
        assert_eq!(e.code, None);
        assert!(e.error.unwrap().starts_with("timeout exceeded"));
        let e = execute(
            Command::new("/nonexistent/collector"),
            Duration::from_secs(1),
        );
        assert!(e.error.unwrap().starts_with("launch failed"));
    }
}
