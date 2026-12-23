//! Launch of the agents: prompt, argv, detach, and supervision by `csb agent-run`.

use crate::config::{expand_home, Config, Detach, Paths};
use crate::harness::{self, Harness};
use crate::residents::{self, Resident, Residents, Settings};
use crate::{db, repos, text, uploads, AppError, Result};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::io::{Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A pawn that works on the task.
    Pawn,
    /// A resident pass launched by hand from the page.
    Pass,
    /// A pass of the skipper of an epic.
    Skipper,
    /// A pass of a resident woken by a collect, with its due signals.
    Wake,
    /// A pass of a resident woken by the tick, with its wake events.
    Events,
    /// A review pawn: one PR at one head sha, blind to the board (`reviews.rs`).
    Review,
}

impl Kind {
    pub const ALL: [Kind; 6] = [
        Kind::Pawn,
        Kind::Pass,
        Kind::Skipper,
        Kind::Wake,
        Kind::Events,
        Kind::Review,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Kind::Pawn => "pawn",
            Kind::Pass => "pass",
            Kind::Skipper => "skipper",
            Kind::Wake => "wake",
            Kind::Events => "wake-events",
            Kind::Review => "review",
        }
    }
}

/// Everything that `csb agent-run` needs, written to `runs/<base>.json`.
#[derive(Serialize, Deserialize, Debug)]
pub struct Run {
    /// Absent for a session without a task: no task event is written.
    #[serde(default)]
    pub task_id: Option<i64>,
    /// Id of the routine of a resident launched by hand: pass and lock to close at the end.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub routine: Option<String>,
    /// Epic of a skipper pass: pass and lock to close at the end.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub epic: Option<i64>,
    /// Summary of the pass at launch. The end of the session does not read it: a pass without an
    /// outcome is a session that published nothing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started: Option<String>,
    pub kind: String,
    pub mode: String,
    pub session_id: String,
    pub argv: Vec<String>,
    pub cwd: String,
    pub stdin: Option<PathBuf>,
    pub log: PathBuf,
    pub author: String,
    pub agent_env: String,
    /// Start of the cloud session link searched in the log; absent: no search.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link_prefix: Option<String>,
    /// Id of the `pawn` launch event: key of the report of the pawn (`pawn_reports`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub launch_event: Option<i64>,
    /// PR key of a review pawn.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pr: Option<String>,
    /// Id of the `reviews` row of a review pawn.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review: Option<i64>,
}

#[derive(Serialize, Debug)]
pub struct Launched {
    pub session_id: Option<String>,
    pub log: String,
    pub unit: Option<String>,
}

pub fn random_bytes(n: usize) -> Result<Vec<u8>> {
    let mut buf = vec![0u8; n];
    std::fs::File::open("/dev/urandom")?.read_exact(&mut buf)?;
    Ok(buf)
}

pub fn random_hex(n: usize) -> Result<String> {
    Ok(random_bytes(n)?
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect())
}

/// Id of a session whose harness takes no session id: csb alone knows it. It has no hyphen, so the
/// page sees that it is no UUID to resume.
fn internal_id() -> Result<String> {
    random_hex(18)
}

pub fn uuid4() -> Result<String> {
    let mut b = random_bytes(16)?;
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    let h: String = b.iter().map(|x| format!("{x:02x}")).collect();
    Ok(format!(
        "{}-{}-{}-{}-{}",
        &h[0..8],
        &h[8..12],
        &h[12..16],
        &h[16..20],
        &h[20..32]
    ))
}

/// Variables that the engine gives to the templates: a key of `vars` with the same name is refused
/// (`config::check_vars`).
pub const ENGINE_VARS: [&str; 35] = [
    "agent",
    "author",
    "base_branch",
    "board",
    "branch_suffix",
    "closing",
    "conventions",
    "default_repo_dir",
    "epic_dir",
    "events",
    "file",
    "github",
    "guest_note",
    "id",
    "images",
    "instructions",
    "known",
    "known_max",
    "memory_dir",
    "mode",
    "n",
    "pr",
    "reason",
    "repos",
    "root",
    "routine",
    "sha",
    "signals",
    "skill",
    "skills_dir",
    "skipper_mode",
    "source",
    "task",
    "total",
    "uploads",
];

/// Variables of `vars` (config). `config::check_vars` refuses a name of the engine.
pub fn user_values(vars: &BTreeMap<String, String>) -> HashMap<&str, String> {
    vars.iter().map(|(k, v)| (k.as_str(), v.clone())).collect()
}

/// The variables that the templates put in a data block, with the tag of the block.
const DATA_BLOCKS: [(&str, &str); 5] = [
    ("task", "task"),
    ("instructions", "instructions"),
    ("known", "known-signals"),
    ("signals", "signals"),
    ("events", "events"),
];

/// `value` with each closing tag `</tag` written `<\/tag`, in any case and with or without spaces.
fn seal(value: &str, tag: &str) -> String {
    let mut parts = value.split("</");
    let mut out = parts.next().unwrap_or_default().to_string();
    for part in parts {
        let closes = part
            .trim_start()
            .get(..tag.len())
            .is_some_and(|w| w.eq_ignore_ascii_case(tag));
        out.push_str(if closes { "<\\/" } else { "</" });
        out.push_str(part);
    }
    out
}

/// Replaces `{name}` with its value, in one pass: a value is never read again. A value of a data
/// block (`DATA_BLOCKS`) cannot close its block.
pub fn render(template: &str, values: &HashMap<&str, String>) -> String {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(start) = rest.find('{') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        let end = after.find('}');
        let key = end.map(|e| &after[..e]);
        match key.and_then(|k| values.get(k).map(|v| (k, v))) {
            Some((k, v)) => {
                match DATA_BLOCKS.iter().find(|(name, _)| *name == k) {
                    Some((_, tag)) => out.push_str(&seal(v, tag)),
                    None => out.push_str(v),
                }
                rest = &after[k.len() + 1..];
            }
            None => {
                out.push('{');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

pub fn shell_quote(s: &str) -> String {
    if !s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || "/._-+=:@".contains(c))
    {
        s.to_string()
    } else {
        format!("'{}'", s.replace('\'', "'\\''"))
    }
}

/// The `csb` command to give to the agents (with `--root` outside the default root).
pub fn board_cmd(paths: &Paths) -> String {
    let exe = std::env::current_exe()
        .map(|p| p.display().to_string())
        .unwrap_or_else(|_| "csb".into());
    if paths.default_root {
        shell_quote(&exe)
    } else {
        format!(
            "{} --root {}",
            shell_quote(&exe),
            shell_quote(&paths.root.display().to_string())
        )
    }
}

/// Binary of the harness, searched in the `PATH` of the process when `bin` is a name.
pub fn harness_bin(paths: &Paths, h: &Harness) -> Result<PathBuf> {
    harness::find_bin(&h.bin, "bin", &paths.root, std::env::var_os("PATH"))
}

/// What an agent works on: a task, a resident pass, or an epic.
#[derive(Clone, Copy, Debug)]
enum Source<'a> {
    Task(i64),
    Routine(&'a str),
    Epic(i64),
    /// A PR key, with the task that carries it (author of the verdict).
    Pr(&'a str, i64),
}

/// `<slug>#<n>` and `<n>` of a PR key `https://github.com/<slug>/pull/<n>`.
fn pr_parts(key: &str) -> (String, String) {
    let rest = key.strip_prefix("https://github.com/").unwrap_or(key);
    let parts: Vec<&str> = rest.split('/').collect();
    let n = parts.get(3).copied().unwrap_or_default().to_string();
    let slug = format!(
        "{}/{}",
        parts.first().copied().unwrap_or_default(),
        parts.get(1).copied().unwrap_or_default()
    );
    (slug, n)
}

impl Source<'_> {
    fn tag(self) -> String {
        match self {
            Source::Task(id) => format!("t{id}"),
            Source::Routine(id) => id.to_string(),
            Source::Epic(id) => format!("e{id}"),
            Source::Pr(key, _) => format!("pr{}", pr_parts(key).1),
        }
    }

    fn name(self, kind: Kind) -> String {
        match self {
            Source::Task(id) => format!("csb #{id} {}", kind.name()),
            Source::Routine(id) => format!("csb {id}"),
            Source::Epic(id) => format!("csb epic #{id} skipper"),
            Source::Pr(key, _) => {
                let (slug, n) = pr_parts(key);
                format!("csb review {slug}#{n}")
            }
        }
    }

    fn worktree(self, sid8: &str) -> String {
        match self {
            Source::Task(id) => format!("csb-{id}-{sid8}"),
            Source::Routine(id) => format!("{id}-{sid8}"),
            Source::Epic(id) => format!("csb-e{id}-{sid8}"),
            Source::Pr(key, _) => format!("csb-pr{}-{sid8}", pr_parts(key).1),
        }
    }
}

/// Prompt and run file written, ready to detach.
struct Prepared {
    sid: String,
    run_file: PathBuf,
    prompt_file: PathBuf,
    log: PathBuf,
}

/// What the harness declaration and the settings of the agent give to a launch.
struct Template {
    /// Binary and its field in `local/harness.json`, for the error message.
    bin: String,
    bin_field: &'static str,
    /// Arguments right after the binary.
    args: Vec<String>,
    /// Options that receive the values of the engine: none for the cloud.
    options: harness::Options,
    /// Model, permissions and arguments of the agent, variables not replaced: none for the cloud.
    agent_args: Vec<String>,
    /// Start of the session link searched in the log of a cloud pawn.
    link_prefix: Option<String>,
    /// Variables `{skills_dir}` and `{memory_dir}`.
    dirs: Vec<(&'static str, String)>,
    /// Name of the prompt template, when it is not the name of the kind (review profile).
    prompt: Option<String>,
}

/// Local launch of the agent `who` (a resident id, or `roles.<role>`). `model`: the name that a
/// schedule chose, before the one of the agent. Code 2 for a name that the harness does not declare.
fn local_template(h: &Harness, who: &str, s: &Settings, model: Option<&str>) -> Result<Template> {
    let mut agent_args = match model {
        Some(name) => h.model_named(name, "model of the schedule")?,
        None => h.model_of(who, s)?,
    }
    .to_vec();
    agent_args.extend_from_slice(h.permissions_of(who, s)?);
    agent_args.extend_from_slice(&s.args);
    Ok(Template {
        bin: h.bin.clone(),
        bin_field: "bin",
        args: h.args.clone(),
        options: harness::Options {
            worktree: None,
            ..h.options.clone()
        },
        agent_args,
        link_prefix: None,
        dirs: h.dir_values(),
        prompt: None,
    })
}

/// Local launch of an engine role.
fn role_template(h: &Harness, reg: &Residents, role: &str) -> Result<Template> {
    local_template(
        h,
        &residents::role_key(role),
        &reg.role_settings(role),
        None,
    )
}

/// Launch of a pawn. The cloud takes the model of the role `pawn` only: the options, the
/// permissions and the arguments of a local session do not fit it.
fn pawn_template(h: &Harness, reg: &Residents, mode: &str) -> Result<Template> {
    let role = residents::PAWN_ROLE;
    match mode {
        "local" => Ok(Template {
            options: h.options.clone(),
            ..role_template(h, reg, role)?
        }),
        "cloud" => {
            let cloud = h
                .cloud_enabled()
                .map_err(|reason| AppError::usage(format!("cloud mode disabled: {reason}")))?;
            let (bin, bin_field) = h.cloud_bin(cloud);
            let model = h.model_of(&residents::role_key(role), &reg.role_settings(role))?;
            Ok(Template {
                bin: bin.to_string(),
                bin_field,
                args: [model, &cloud.args].concat(),
                options: harness::Options::default(),
                agent_args: Vec::new(),
                link_prefix: cloud.link_prefix.clone(),
                dirs: h.dir_values(),
                prompt: None,
            })
        }
        _ => Err(AppError::usage("mode: local or cloud")),
    }
}

/// Launch of a review pawn: the role `review`, and the template of the review profile.
fn review_template(
    h: &Harness,
    reg: &Residents,
    profile: &repos::ReviewProfile,
) -> Result<Template> {
    Ok(Template {
        prompt: Some(profile.template.clone()),
        ..role_template(h, reg, residents::REVIEW_ROLE)?
    })
}

impl Template {
    /// The command, in its fixed order: binary, arguments, options, then the model, the
    /// permissions and the arguments of the agent. No shell. `values`: the variables of the last
    /// part. The options come before it: an option that takes several values never swallows them.
    fn argv(
        &self,
        bin: &Path,
        sid: &str,
        name: &str,
        worktree: &str,
        values: &HashMap<&str, String>,
    ) -> Vec<String> {
        let mut argv = vec![bin.display().to_string()];
        argv.extend(self.args.iter().cloned());
        for (option, value) in [
            (&self.options.session_id, sid),
            (&self.options.name, name),
            (&self.options.worktree, worktree),
        ] {
            if let Some(option) = option {
                argv.extend([option.clone(), value.to_string()]);
            }
        }
        argv.extend(self.agent_args.iter().map(|a| render(a, values)));
        argv
    }
}

/// Renders `prompts/<kind>.md` with `values`, writes the prompt and the run file to `runs/`.
#[allow(clippy::too_many_arguments)]
fn prepare(
    paths: &Paths,
    cfg: &Config,
    tpl: &Template,
    source: Source,
    kind: Kind,
    mode: &str,
    author: &str,
    mut values: HashMap<&str, String>,
    started: Option<&str>,
    cwd: &str,
) -> Result<Prepared> {
    // Every session of the harness starts here, before any lock or trace: the login outage holds
    // them all.
    if paths.db().is_file() {
        crate::login::gate(paths, &db::open(&paths.db())?)?;
    }
    let bin = harness::find_bin(
        &tpl.bin,
        tpl.bin_field,
        &paths.root,
        std::env::var_os("PATH"),
    )?;
    let cloud = mode == "cloud";
    let sid = if cloud || tpl.options.session_id.is_some() {
        uuid4()?
    } else {
        internal_id()?
    };
    let sid8 = &sid[..8];
    std::fs::create_dir_all(paths.runs())?;
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
    let base = paths.runs().join(format!(
        "{stamp}-{}-{}-{mode}-{sid8}",
        source.tag(),
        kind.name()
    ));
    let with_ext = |ext: &str| PathBuf::from(format!("{}.{ext}", base.display()));

    crate::skills::before_launch(paths, &cfg.vars, &tpl.dirs, residents::get())?;
    let template_path = paths.template(tpl.prompt.as_deref().unwrap_or(kind.name()));
    let template = std::fs::read_to_string(&template_path)
        .map_err(|e| AppError::usage(format!("read {}: {e}", template_path.display())))?;
    let board = board_cmd(paths);
    values.insert("mode", mode.to_string());
    values.insert("board", board.clone());
    values.insert("skill", paths.skill().display().to_string());
    values.insert("uploads", paths.uploads().display().to_string());
    let mut with_vars = user_values(&cfg.vars);
    with_vars.extend(tpl.dirs.iter().map(|(k, v)| (*k, v.clone())));
    with_vars.extend(values.iter().map(|(k, v)| (*k, v.clone())));
    let prompt_text = render(&template, &with_vars);
    let prompt_file = with_ext("prompt.md");
    std::fs::write(&prompt_file, &prompt_text)?;

    let mut argv_values: HashMap<&str, String> = harness::SKIPPER_ARGV_VARS
        .into_iter()
        .filter_map(|k| values.get(k).map(|v| (k, v.clone())))
        .collect();
    argv_values.insert("board", board);
    argv_values.insert("root", paths.root.display().to_string());
    let mut argv = tpl.argv(
        &bin,
        &sid,
        &source.name(kind),
        &source.worktree(sid8),
        &argv_values,
    );
    if cloud {
        argv.push(prompt_text);
    }
    let log = with_ext("log");
    let (task_id, routine, epic) = match source {
        Source::Task(id) => (Some(id), None, None),
        Source::Routine(id) => (None, Some(id.to_string()), None),
        Source::Epic(id) => (None, None, Some(id)),
        // A review pawn adds no event to its task: only its verdict does.
        Source::Pr(..) => (None, None, None),
    };
    let agent_env = match source {
        Source::Task(id) | Source::Pr(_, id) => {
            format!("{}-{id}", kind.name())
        }
        Source::Routine(id) => id.to_string(),
        Source::Epic(id) => skipper_agent(id),
    };
    let pr = match source {
        Source::Pr(key, _) => Some(key.to_string()),
        _ => None,
    };
    let run = Run {
        task_id,
        routine,
        epic,
        started: started.map(str::to_string),
        kind: kind.name().into(),
        mode: mode.into(),
        session_id: sid.clone(),
        argv,
        cwd: cwd.to_string(),
        stdin: (!cloud).then(|| prompt_file.clone()),
        log: log.clone(),
        author: author.into(),
        agent_env,
        link_prefix: tpl.link_prefix.clone(),
        launch_event: None,
        pr,
        review: None,
    };
    let run_file = with_ext("json");
    std::fs::write(&run_file, serde_json::to_string_pretty(&run)?)?;
    Ok(Prepared {
        sid,
        run_file,
        prompt_file,
        log,
    })
}

/// Launches a pawn on a task: writes the prompt and the run file, the event, then detaches.
/// A pawn launch that the operator or an agent asks (`csb launch`, the pawn button of the page).
/// A `ready` subtask of an epic moves to `in-progress`, as in the admiral round: the launch works
/// the same on a manual epic, where the engine launches no pawn. An agent that launches the pawn of
/// a simple task is bound by the PR slots (`check_slots`); the operator and a subtask are not.
/// Only the operator launches a pawn on a proposed simple task: the launch gives the go-ahead
/// (`db::check_go_ahead`).
pub fn launch_asked(
    paths: &Paths,
    cfg: &Config,
    conn: &mut Connection,
    task_id: i64,
    mode: &str,
    author: &str,
) -> Result<Launched> {
    if let Some(t) = db::get(conn, task_id)? {
        db::check_go_ahead(&t, "ready", author)?;
    }
    check_slots(cfg, conn, task_id, author)?;
    let out = launch(paths, cfg, conn, task_id, mode, author)?;
    let t = db::get(conn, task_id)?;
    if t.is_some_and(|t| t.parent_id.is_some() && t.state == "ready") {
        let mut f = db::Fields::default();
        f.set("state", "in-progress");
        let note = format!("Pawn launched by {author}, mode {mode}.");
        db::engine_update(conn, &task_id.to_string(), f, author, Some(&note))?;
    }
    Ok(out)
}

/// The pawn that a go-ahead of the operator starts, or why none started. The task stays `ready`
/// either way: nothing is rolled back.
#[derive(Serialize, Debug, Default)]
pub struct GoAhead {
    pub started: bool,
    /// Why no pawn started; empty when one started.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub reason: String,
    #[serde(flatten)]
    pub launched: Option<Launched>,
}

impl GoAhead {
    fn no(reason: impl Into<String>) -> GoAhead {
        GoAhead {
            reason: reason.into(),
            ..GoAhead::default()
        }
    }

    /// One line for the CLI: `pawn: started …` or `pawn: not started: <reason>`.
    pub fn line(&self) -> String {
        match &self.launched {
            Some(l) => format!("pawn: started (cloud), log {}", l.log),
            None => format!("pawn: not started: {}", self.reason),
        }
    }
}

/// The go-ahead of the operator on a simple task launches its pawn at once, in cloud mode, through
/// `launch_asked` (the operator is never refused by the PR slots). No pawn for a task that is not
/// `ready`, a `forbidden` task, an epic or a subtask (their own rules), a task that already has a
/// PR, or a task that a lock holds. A launch error goes into `reason` (and to the task, as
/// `launch` writes it): the task stays `ready`.
pub fn launch_on_go_ahead(
    paths: &Paths,
    cfg: &Config,
    conn: &mut Connection,
    task_id: i64,
    author: &str,
) -> Result<GoAhead> {
    let t = db::get(conn, task_id)?
        .ok_or_else(|| AppError::not_found(format!("task not found: {task_id}")))?;
    if t.is_epic() || t.parent_id.is_some() {
        return Ok(GoAhead::no(
            "an epic and its subtasks follow their own rules",
        ));
    }
    if t.state != "ready" {
        return Ok(GoAhead::no(format!("the task is {}, not ready", t.state)));
    }
    if t.complexity == "forbidden" {
        return Ok(GoAhead::no("the task is forbidden"));
    }
    if t.pr_url.as_deref().is_some_and(|u| !u.trim().is_empty()) {
        return Ok(GoAhead::no("the task already has a PR"));
    }
    if let Some(l) = db::locks_for(conn, &t.id.to_string())?.first() {
        return Ok(GoAhead::no(format!(
            "the lock {} of {} holds the task",
            l.key, l.author
        )));
    }
    if crate::login::outage_open(conn)? {
        crate::login::hold_pawn(conn, t.id, author)?;
        return Ok(GoAhead::no(crate::login::HELD));
    }
    Ok(
        match launch_asked(paths, cfg, conn, t.id, "cloud", author) {
            Ok(l) => GoAhead {
                started: true,
                reason: String::new(),
                launched: Some(l),
            },
            Err(e) => GoAhead::no(format!("launch failed: {}", e.message)),
        },
    )
}

/// Refuses with code 3, before any lock or write, the launch of an agent on a simple task when no
/// PR slot is free (`db::slots`). The operator (`board`, `operator`, `cli`) and a subtask of an
/// epic pass.
fn check_slots(cfg: &Config, conn: &Connection, task_id: i64, author: &str) -> Result<()> {
    if db::is_operator(author) {
        return Ok(());
    }
    let t = db::get(conn, task_id)?
        .ok_or_else(|| AppError::not_found(format!("task not found: {task_id}")))?;
    if t.parent_id.is_some() || t.is_epic() {
        return Ok(());
    }
    let s = db::slots(conn, cfg.open_prs_max)?;
    if !s.full() {
        return Ok(());
    }
    Err(AppError {
        code: crate::EXIT_LOCKED,
        message: format!(
            "no free PR slot: {} / {} used ({} open PRs, {} pawns without a PR yet). Task {} \
             stays as it is; launch it once a PR is merged or closed",
            s.used,
            s.max.unwrap_or_default(),
            s.open,
            s.starting,
            t.id
        ),
    })
}

pub fn launch(
    paths: &Paths,
    cfg: &Config,
    conn: &mut Connection,
    task_id: i64,
    mode: &str,
    author: &str,
) -> Result<Launched> {
    let kind = Kind::Pawn;
    let tpl = pawn_template(&harness::load(paths)?, residents::get(), mode)?;
    let t = db::get(conn, task_id)?
        .ok_or_else(|| AppError::not_found(format!("task not found: {task_id}")))?;
    if t.is_paused() {
        db::check_pause_author(conn, author, &t)?;
    }
    let events = db::events_of(conn, t.id)?;
    let mut values: HashMap<&str, String> = HashMap::new();
    values.insert("id", t.id.to_string());
    values.insert("branch_suffix", branch_suffix(t.id));
    let mut task = if t.parent_id.is_some() {
        text::mission_text(&t, &events)
    } else {
        text::task_text(&t, &events)
    };
    if let Some(e) = db::earlier_try(conn, &t)? {
        task.push('\n');
        task.push_str(&text::earlier_try_text(&e, false));
    }
    let images = images_note(paths, mode, &[&task]);
    values.insert("task", task);
    values.insert("images", images);
    let cwd = repo_values(&t, &mut values)?;
    let source = Source::Task(t.id);
    let Prepared {
        sid,
        run_file,
        prompt_file,
        log,
    } = prepare(
        paths, cfg, &tpl, source, kind, mode, author, values, None, &cwd,
    )?;
    let sid8 = &sid[..8];
    let key = t.id.to_string();
    let ttl = if mode == "cloud" {
        cfg.pawn_report.lock_ttl_min()
    } else {
        PAWN_LOCK_TTL_MIN
    };
    if let Err(held) = db::take_lock(conn, &key, ttl, &pawn_lock_note(&sid), author)? {
        return Err(AppError {
            code: crate::EXIT_LOCKED,
            message: format!(
                "a pawn is already running on the task {}: {}. Once it is over: csb unlock {}",
                t.id,
                held.message(),
                t.id
            ),
        });
    }

    let local = mode == "local";
    let mut lines = vec![format!("Agent launched from the board, mode {mode}.")];
    let resumable = local && tpl.options.session_id.is_some();
    if resumable {
        lines.push(format!(
            "- session: `{sid}` · resume: `claude --resume {sid}`"
        ));
    } else if local {
        lines.push(format!("- session: `{sid}`"));
    } else {
        lines.push(
            "- the cloud session link comes in another event as soon as the CLI shows it".into(),
        );
    }
    if tpl.options.worktree.is_some() {
        lines.push(format!("- worktree: `{}`", source.worktree(sid8)));
    }
    lines.push(format!("- log: `{}`", log.display()));
    lines.push(format!("- prompt: `{}`", prompt_file.display()));
    let source_ref = resumable.then(|| format!("claude-session:{sid}"));
    let launch_event = db::write(conn, |tx| {
        db::add_event(
            tx,
            t.id,
            kind.name(),
            &lines.join("\n"),
            author,
            None,
            source_ref.as_deref(),
        )?;
        db::touch(tx, t.id)?;
        Ok(tx.last_insert_rowid())
    })?;
    set_launch_event(&run_file, launch_event)?;

    let unit = match detach(paths, cfg, &run_file, sid8) {
        Ok(u) => u,
        Err(e) => {
            db::release_lock_if(conn, &key, &pawn_lock_note(&sid))?;
            let body = format!("Launch failed: {e}");
            db::engine_event(
                conn,
                &t.id.to_string(),
                kind.name(),
                &body,
                author,
                None,
                None,
            )?;
            return Err(e);
        }
    };
    if ["proposed", "ignored", db::PAUSED].contains(&t.state.as_str()) {
        let mut f = db::Fields::default();
        f.set("state", "ready");
        db::engine_update(
            conn,
            &t.id.to_string(),
            f,
            author,
            Some("Agent launched from the board."),
        )?;
    }
    Ok(Launched {
        session_id: local.then_some(sid),
        log: log.display().to_string(),
        unit,
    })
}

/// Values of the repo of the task for the template: `{github}`, `{base_branch}`, `{conventions}`
/// and `{guest_note}` (empty at home). Returns the path of the repo, work folder of the agent.
fn repo_values(t: &db::Task, values: &mut HashMap<&str, String>) -> Result<String> {
    let (_, repo) = repos::get().resolve(&t.repo)?;
    fill_repo(repo, values)
}

/// Code 2 when the slug or the base branch is missing: the implicit repo could not read them in git.
fn fill_repo(repo: &repos::Repo, values: &mut HashMap<&str, String>) -> Result<String> {
    values.insert("github", repo.need_github()?.to_string());
    values.insert("base_branch", repo.need_base()?.to_string());
    values.insert("conventions", repo.conventions_text());
    values.insert("guest_note", guest_note(repo));
    Ok(repo.path.clone())
}

/// Instructions of a guest repo, empty at home: the operator is not a maintainer of it.
fn guest_note(repo: &repos::Repo) -> String {
    if !repo.is_guest() {
        return String::new();
    }
    format!(
        "\n\n## Guest repo 🧳\n\n\
         You are a guest in `{github}`: the operator is not a maintainer of it. The operator does \
         only what was asked there.\n\n\
         - First read {conv} and follow the conventions of this repo (language, style, tests, \
         branches, PR description), even when they differ from those of the default repo.\n\
         - Make the requested change, and nothing else: no refactor, no debt, no performance, no \
         cleanup, no dependency update that the mission does not ask for, even an obvious one.\n\
         - What you notice on the way goes in your report, never in the diff.",
        github = repo.github(),
        conv = repo.conventions_text()
    )
}

pub const PAWN_LOCK_TTL_MIN: i64 = 8 * 60;

fn pawn_lock_note(sid: &str) -> String {
    format!("{}{sid}", db::PAWN_LOCK_NOTE)
}

/// End of the branch name of the pawn of a task: the PR watch links the PR by it.
pub fn branch_suffix(task: i64) -> String {
    format!("-t{task}")
}

/// Writes the id of the launch event into the run file, read again by `agent-run`.
fn set_launch_event(run_file: &Path, id: i64) -> Result<()> {
    let mut run: Run = serde_json::from_str(&std::fs::read_to_string(run_file)?)?;
    run.launch_event = Some(id);
    std::fs::write(run_file, serde_json::to_string_pretty(&run)?)?;
    Ok(())
}

/// Line of the prompt about the images pasted in the page, empty if the text cites none. A local
/// agent reads them under the root; a cloud agent does not see them.
fn images_note(paths: &Paths, mode: &str, texts: &[&str]) -> String {
    if !texts.iter().any(|t| uploads::cites_image(t)) {
        return String::new();
    }
    if mode == "cloud" {
        "The cited images `![image](uploads/<file>)` stay on another machine: you cannot read \
         them. If an image matters for the mission, say so in your report."
            .into()
    } else {
        format!(
            "The cited images `![image](uploads/<file>)` are the files `{}/<file>`: \
             read them with your Read tool.",
            paths.uploads().display()
        )
    }
}

/// Key of the lock that prevents two passes of the same routine launched by hand.
pub fn pass_lock_key(routine: &str) -> String {
    format!("pass:{routine}")
}

fn pass_lock_note(sid: &str) -> String {
    format!("manual launch, session {sid}")
}

/// Launches by hand a pass of `resident`: a local session that reads and follows its routine,
/// `out/routines/<routine>.md`, which the assembly of `prepare` writes. The lock `pass:<routine>` prevents a second launch while the session
/// runs; a pass enters the activity feed.
pub fn launch_pass(
    paths: &Paths,
    cfg: &Config,
    conn: &mut Connection,
    resident: &Resident,
    author: &str,
) -> Result<Launched> {
    let routine = resident.routine_name();
    let file = paths.routine_prompt(routine);
    let tpl = local_template(
        &harness::load(paths)?,
        &resident.id,
        &resident.settings(),
        None,
    )?;
    let mut values: HashMap<&str, String> = HashMap::new();
    values.insert("file", file.display().to_string());
    let p = prepare(
        paths,
        cfg,
        &tpl,
        Source::Routine(routine),
        Kind::Pass,
        "local",
        author,
        values,
        None,
        &cfg.default_repo_dir,
    )?;
    let unit = start_pass(
        paths,
        cfg,
        conn,
        routine,
        author,
        &p,
        db::PASS_STARTED,
        None,
    )?;
    Ok(Launched {
        session_id: Some(p.sid),
        log: p.log.display().to_string(),
        unit,
    })
}

/// Wakes `resident`, after a collect that left due signals: template
/// `prompts/wake.md` (`{file}`, `{source}`, `{signals}`, `{n}`, `{total}`). `signals` is data (JSON
/// lines), put in the `<signals>` block of the template. Same lock `pass:<routine>` as a launch by
/// hand: refusal (code 3) if the routine is already running.
#[allow(clippy::too_many_arguments)]
pub fn launch_wake(
    paths: &Paths,
    cfg: &Config,
    conn: &mut Connection,
    resident: &Resident,
    source: &str,
    signals: &str,
    counts: (usize, usize),
    author: &str,
) -> Result<Launched> {
    let routine = resident.routine_name();
    let file = paths.routine_prompt(routine);
    let tpl = local_template(
        &harness::load(paths)?,
        &resident.id,
        &resident.settings(),
        None,
    )?;
    let mut values: HashMap<&str, String> = HashMap::new();
    values.insert("file", file.display().to_string());
    values.insert("source", source.to_string());
    values.insert("signals", signals.to_string());
    values.insert("n", counts.0.to_string());
    values.insert("total", counts.1.to_string());
    let started = format!(
        "Woken by the collect {source}: {} due signal(s), in progress.",
        counts.0
    );
    let p = prepare(
        paths,
        cfg,
        &tpl,
        Source::Routine(routine),
        Kind::Wake,
        "local",
        author,
        values,
        Some(&started),
        &cfg.default_repo_dir,
    )?;
    let unit = start_pass(paths, cfg, conn, routine, author, &p, &started, None)?;
    Ok(Launched {
        session_id: Some(p.sid),
        log: p.log.display().to_string(),
        unit,
    })
}

/// Wakes `resident` with its wake events, from the tick: template
/// `prompts/wake-events.md` (`{file}`, `{events}`, `{n}`). `events` is data (JSON lines with a
/// kind, a date, a task id or a PR URL), put in the `<events>` block of the template. Same lock
/// `pass:<routine>` as a launch by hand: refusal (code 3) if the routine is already running.
/// `model`: the name that a schedule chose.
#[allow(clippy::too_many_arguments)]
pub fn launch_events(
    paths: &Paths,
    cfg: &Config,
    conn: &mut Connection,
    resident: &Resident,
    events: &str,
    n: usize,
    model: Option<&str>,
    author: &str,
) -> Result<Launched> {
    let routine = resident.routine_name();
    let file = paths.routine_prompt(routine);
    let tpl = local_template(
        &harness::load(paths)?,
        &resident.id,
        &resident.settings(),
        model,
    )?;
    let mut values: HashMap<&str, String> = HashMap::new();
    values.insert("file", file.display().to_string());
    values.insert("events", events.to_string());
    values.insert("n", n.to_string());
    let started = format!("Woken by the tick: {n} event(s), in progress.");
    let p = prepare(
        paths,
        cfg,
        &tpl,
        Source::Routine(routine),
        Kind::Events,
        "local",
        author,
        values,
        Some(&started),
        &cfg.default_repo_dir,
    )?;
    let unit = start_pass(paths, cfg, conn, routine, author, &p, &started, None)?;
    Ok(Launched {
        session_id: Some(p.sid),
        log: p.log.display().to_string(),
        unit,
    })
}

/// Trace written by `start_pass` once the lock is taken (event on a task).
type Trace<'a> = dyn Fn(&mut Connection) -> Result<()> + 'a;

/// Lock `pass:<routine>`, pass "in progress" in the activity feed, then detach. A detach failure
/// releases the lock and says so in the activity feed. `before_detach` writes one more trace,
/// once the lock is taken.
#[allow(clippy::too_many_arguments)]
fn start_pass(
    paths: &Paths,
    cfg: &Config,
    conn: &mut Connection,
    routine: &str,
    author: &str,
    p: &Prepared,
    started: &str,
    before_detach: Option<&Trace<'_>>,
) -> Result<Option<String>> {
    let key = pass_lock_key(routine);
    let note = pass_lock_note(&p.sid);
    if let Err(held) = db::take_lock(conn, &key, db::LOCK_TTL_MIN, &note, author)? {
        return Err(AppError {
            code: crate::EXIT_LOCKED,
            message: format!("{routine} is already running: {}", held.message()),
        });
    }
    db::publish_pass(conn, routine, started, Some(&p.sid), None)?;
    if let Some(trace) = before_detach {
        trace(conn)?;
    }
    match detach(paths, cfg, &p.run_file, &p.sid[..8]) {
        Ok(u) => Ok(u),
        Err(e) => {
            db::finish_pass(
                conn,
                &p.sid,
                &format!("Launch failed: {e}"),
                db::PassOutcome::Failed,
            )?;
            db::release_lock_if(conn, &key, &note)?;
            Err(e)
        }
    }
}

/// A review pawn prepared: prompt and run file written, throwaway folder built, not detached.
pub struct ReviewLaunch {
    pub sid: String,
    pub log: PathBuf,
    pub folder: PathBuf,
    run_file: PathBuf,
}

/// What a review pawn reads: the PR, its head sha and the text of its task.
pub struct ReviewOf<'a> {
    pub pr: &'a str,
    pub sha: &'a str,
    pub task_id: i64,
    pub task: String,
}

/// Prepares a review pawn of `repo`: the role `review`, the template of its review profile, the
/// values `{pr}`, `{sha}`, `{task}` and those of the repo of the PR, and the throwaway folder
/// `runs/review-<sid8>/` that borrows the objects of the clone (the clone is only read). The
/// caller writes the session on the `reviews` row (`set_review_row`), then detaches.
pub fn prepare_review(
    paths: &Paths,
    cfg: &Config,
    repo: &repos::Repo,
    profile: &repos::ReviewProfile,
    of: ReviewOf<'_>,
    author: &str,
) -> Result<ReviewLaunch> {
    let tpl = review_template(&harness::load(paths)?, residents::get(), profile)?;
    let mut values: HashMap<&str, String> = HashMap::new();
    values.insert("pr", of.pr.to_string());
    values.insert("sha", of.sha.to_string());
    values.insert("task", of.task);
    fill_repo(repo, &mut values)?;
    let (url, objects) = clone_of(&expand_home(&repo.path)).map_err(AppError::usage)?;
    let source = Source::Pr(of.pr, of.task_id);
    let p = prepare(
        paths,
        cfg,
        &tpl,
        source,
        Kind::Review,
        "local",
        author,
        values,
        None,
        &repo.path,
    )?;
    let folder = paths.runs().join(format!("review-{}", &p.sid[..8]));
    prepare_folder(&folder, &url, &objects).map_err(AppError::usage)?;
    let mut run: Run = serde_json::from_str(&std::fs::read_to_string(&p.run_file)?)?;
    run.cwd = folder.display().to_string();
    std::fs::write(&p.run_file, serde_json::to_string_pretty(&run)?)?;
    Ok(ReviewLaunch {
        sid: p.sid,
        log: p.log,
        folder,
        run_file: p.run_file,
    })
}

/// Writes the id of the `reviews` row into the run file of a review pawn.
pub fn set_review_row(l: &ReviewLaunch, row: i64) -> Result<()> {
    let mut run: Run = serde_json::from_str(&std::fs::read_to_string(&l.run_file)?)?;
    run.review = Some(row);
    std::fs::write(&l.run_file, serde_json::to_string_pretty(&run)?)?;
    Ok(())
}

/// Detaches a prepared review pawn.
pub fn detach_review(paths: &Paths, cfg: &Config, l: &ReviewLaunch) -> Result<Option<String>> {
    detach(paths, cfg, &l.run_file, &l.sid[..8])
}

/// Deletes the throwaway folder of a review pawn: only a `review-*` folder of `runs/`.
pub fn remove_review_folder(paths: &Paths, folder: &Path) {
    let inside = folder.parent() == Some(paths.runs().as_path())
        && folder
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.starts_with("review-"));
    if inside {
        let _ = std::fs::remove_dir_all(folder);
    }
}

/// End of a review pawn: the verdict of its answer, or a failed attempt; the folder goes.
fn finish_review(paths: &Paths, run: &Run, answer: Option<&str>, why: &str) -> Result<()> {
    if run.kind != Kind::Review.name() {
        return Ok(());
    }
    remove_review_folder(paths, Path::new(&run.cwd));
    let Some(row) = run.review else {
        return Ok(());
    };
    let mut conn = db::open(&paths.db())?;
    crate::reviews::end(&mut conn, row, &run.session_id, answer, why, &run.author)
}

/// How a session ended: its exit code, the signal that killed it, the result of a unit stopped
/// before `agent-run` ended, or the error of a launch that failed.
enum End {
    Code(String),
    Signal(i32),
    Unit(String),
    LaunchFailed(String),
}

impl End {
    /// How the session ended, for the end event and the `.end` file: "exit code 1", "killed by
    /// signal 9", "unit stopped (oom-kill)".
    fn label(&self) -> String {
        match self {
            End::Code(code) => format!("exit code {code}"),
            End::Signal(n) => format!("killed by signal {n}"),
            End::Unit(result) => format!("unit stopped ({result})"),
            End::LaunchFailed(e) => format!("launch failed: {e}"),
        }
    }

    /// Summary and outcome of the pass of a session that published nothing. `what` names the
    /// session ("Session", "Skipper pass").
    fn pass(&self, what: &str) -> (String, db::PassOutcome) {
        match self {
            End::Code(code) => (
                format!("{what} ended, exit code {code}, no pass published."),
                db::PassOutcome::of_exit(code),
            ),
            End::Signal(n) => (
                format!("{what} killed by signal {n}, no pass published."),
                db::PassOutcome::Failed,
            ),
            End::Unit(result) => (
                format!("Unit stopped ({result}) before the end, no pass published."),
                db::PassOutcome::Failed,
            ),
            End::LaunchFailed(e) => (format!("Launch failed: {e}"), db::PassOutcome::Failed),
        }
    }
}

/// `runs/<base>.end`: written by `agent-run` after its last board write. `agent-end` does nothing
/// when it exists.
fn end_file(run_file: &Path) -> PathBuf {
    run_file.with_extension("end")
}

/// End of the session of a routine: if the agent published no pass, the activity feed says so
/// (`silent` for the exit code 0, `failed` otherwise). Removes its lock.
fn finish_pass(paths: &Paths, run: &Run, routine: &str, end: &End, login: bool) -> Result<()> {
    let mut conn = db::open(&paths.db())?;
    let (summary, outcome) = end.pass("Session");
    db::finish_pass_after(&mut conn, &run.session_id, &summary, outcome, login)?;
    db::release_lock_if(
        &mut conn,
        &pass_lock_key(routine),
        &pass_lock_note(&run.session_id),
    )?;
    Ok(())
}

/// Agent of a skipper: author of its writes and of its passes in the activity feed.
pub fn skipper_agent(epic: i64) -> String {
    format!("skipper-{epic}")
}

/// Key of the lock that prevents two passes of the skipper of the same epic: the id of the epic,
/// a task.
pub fn epic_lock_key(epic: i64) -> String {
    epic.to_string()
}

fn epic_lock_note(sid: &str) -> String {
    format!("skipper pass, session {sid}")
}

/// Launches a pass of the skipper of the epic `epic_id`: a local session that follows the template
/// `prompts/skipper.md`, rendered once. The lock `<id>` of the epic prevents a second
/// pass while the first one runs; a pass `skipper-<id>` enters the activity feed. `reason` says why
/// the skipper passes; it enters the template (`{reason}`).
/// `{skipper_mode}` of the skipper template: empty for an automatic epic, one sentence for a
/// manual epic.
pub fn skipper_mode_line(epic: &db::Task) -> String {
    if !epic.is_manual() {
        return String::new();
    }
    format!(
        " Manual epic: the engine launches no pawn for the epic {}. Launch the pawn of a subtask \
         only when the operator asks. The board refuses your questions and to-dos on this epic: \
         write what you need from the operator in the history of the epic.",
        epic.id
    )
}

/// `{closing}` of the skipper template: one sentence for an epic in the closing phase, empty
/// otherwise. The reason of the operator stays out of it: the skipper reads it as a note of the
/// operator, in the history of the epic.
pub fn closing_line(epic: &db::Task) -> String {
    if epic.closing_at.is_none() {
        return String::new();
    }
    format!(
        " Closing phase: the operator asked to close the epic {}; the reason is the last note \
         \"Closing asked\" in its history. End your closing work, then close the epic, or ask the \
         operator to keep it open with your arguments.",
        epic.id
    )
}

/// Launches a pass of the skipper of the epic `epic_id`. `model`: the name that a schedule chose.
pub fn launch_skipper(
    paths: &Paths,
    cfg: &Config,
    conn: &mut Connection,
    epic_id: i64,
    reason: &str,
    model: Option<&str>,
    author: &str,
) -> Result<Launched> {
    let epic = db::get(conn, epic_id)?
        .ok_or_else(|| AppError::not_found(format!("epic not found: {epic_id}")))?;
    if !epic.is_epic() {
        return Err(AppError::usage(format!("task {epic_id} is not an epic")));
    }
    if epic.is_closed() {
        return Err(AppError::usage(format!(
            "epic {epic_id} is closed ({})",
            epic.state
        )));
    }
    if epic.is_paused() {
        return Err(AppError::usage(format!(
            "epic {epic_id} is paused: resume it first"
        )));
    }
    let source = paths.template(Kind::Skipper.name());
    if !source.is_file() {
        return Err(AppError::not_found(format!(
            "skipper template not found: {}",
            source.display()
        )));
    }
    let role = residents::SKIPPER_ROLE;
    let tpl = local_template(
        &harness::load(paths)?,
        &residents::role_key(role),
        &residents::get().role_settings(role),
        model,
    )?;
    let workdir = paths.epic_dir(epic_id);
    std::fs::create_dir_all(&workdir)?;
    let mut values: HashMap<&str, String> = HashMap::new();
    values.insert("id", epic_id.to_string());
    values.insert("reason", reason.to_string());
    values.insert("epic_dir", workdir.display().to_string());
    values.insert(
        "default_repo_dir",
        expand_home(&cfg.default_repo_dir).display().to_string(),
    );
    values.insert("repos", repos::get().prompt_lines());
    values.insert("root", paths.root.display().to_string());
    values.insert("skipper_mode", skipper_mode_line(&epic));
    values.insert("closing", closing_line(&epic));
    let started = format!("Skipper pass launched ({reason}), in progress.");
    let p = prepare(
        paths,
        cfg,
        &tpl,
        Source::Epic(epic_id),
        Kind::Skipper,
        "local",
        author,
        values,
        Some(&started),
        &cfg.default_repo_dir,
    )?;
    let key = epic_lock_key(epic_id);
    let note = epic_lock_note(&p.sid);
    if let Err(held) = db::take_lock(conn, &key, db::LOCK_TTL_MIN, &note, author)? {
        return Err(AppError {
            code: crate::EXIT_LOCKED,
            message: format!(
                "the skipper of epic {epic_id} is already running: {}",
                held.message()
            ),
        });
    }
    let agent = skipper_agent(epic_id);
    db::publish_pass(conn, &agent, &started, Some(&p.sid), None)?;
    let unit = match detach(paths, cfg, &p.run_file, &p.sid[..8]) {
        Ok(u) => u,
        Err(e) => {
            db::finish_pass(
                conn,
                &p.sid,
                &format!("Launch failed: {e}"),
                db::PassOutcome::Failed,
            )?;
            db::release_lock_if(conn, &key, &note)?;
            return Err(e);
        }
    };
    Ok(Launched {
        session_id: Some(p.sid),
        log: p.log.display().to_string(),
        unit,
    })
}

/// End of a skipper pass: if the skipper published no pass, the activity feed says so (`silent`
/// for the exit code 0, `failed` otherwise). Removes its lock.
fn finish_skipper(paths: &Paths, run: &Run, epic: i64, end: &End, login: bool) -> Result<()> {
    let mut conn = db::open(&paths.db())?;
    let (summary, outcome) = end.pass("Skipper pass");
    db::finish_pass_after(&mut conn, &run.session_id, &summary, outcome, login)?;
    db::release_lock_if(
        &mut conn,
        &epic_lock_key(epic),
        &epic_lock_note(&run.session_id),
    )?;
    Ok(())
}

/// End of a pawn: removes its lock. The lock of a cloud pawn whose launcher
/// created the session stays: the PR watch, the report, the operator or its TTL end it.
fn finish_pawn(paths: &Paths, run: &Run, cloud_created: bool) -> Result<()> {
    if cloud_created {
        return Ok(());
    }
    if run.kind != Kind::Pawn.name() {
        return Ok(());
    }
    let note = pawn_lock_note(&run.session_id);
    let Some(task_id) = run.task_id else {
        return Ok(());
    };
    let mut conn = db::open(&paths.db())?;
    db::release_lock_if(&mut conn, &task_id.to_string(), &note)?;
    Ok(())
}

pub fn find_pr_url(text: &str) -> Option<String> {
    const PREFIX: &str = "https://github.com/";
    text.match_indices(PREFIX)
        .filter_map(|(i, _)| {
            let rest = &text[i..];
            let end = rest
                .find(|c: char| !(c.is_ascii_alphanumeric() || "/:._-".contains(c)))
                .unwrap_or(rest.len());
            let url = &rest[..end];
            let parts: Vec<&str> = url[PREFIX.len()..].split('/').collect();
            let n: String = parts
                .get(3)?
                .chars()
                .take_while(char::is_ascii_digit)
                .collect();
            (parts[2] == "pull" && !n.is_empty())
                .then(|| format!("{PREFIX}{}/{}/pull/{n}", parts[0], parts[1]))
        })
        .last()
}

/// Characters that a path of the stop hook must not hold: `ExecStopPost=` is a systemd command line,
/// split on spaces, where quotes, `\\`, `$`, `%` and `;` have a meaning.
const HOOK_FORBIDDEN: [char; 9] = [' ', '\t', '"', '\'', '\\', '$', '%', ';', '\n'];

/// Argument list of `systemd-run` for the unit of an agent: memory limits of the config,
/// `OOMPolicy=continue` (a kill inside the unit leaves the rest running), and the stop hook
/// `agent-end`, which closes the run if `agent-run` could not. No shell (rule 4).
pub fn systemd_run_args(
    cfg: &Config,
    unit: &str,
    path_env: Option<&str>,
    exe: &Path,
    agent_args: &[String],
    root: &Path,
    run_file: &Path,
) -> Result<Vec<String>> {
    let (exe_s, root_s, run_s) = (
        exe.display().to_string(),
        root.display().to_string(),
        run_file.display().to_string(),
    );
    for (what, p) in [("csb", &exe_s), ("root", &root_s), ("run file", &run_s)] {
        if p.contains(HOOK_FORBIDDEN) {
            return Err(AppError::usage(format!(
                "path of the {what} not allowed in the stop hook of the unit (space, quote, \\, $, % or ;): '{p}'"
            )));
        }
    }
    let mut args: Vec<String> = ["--user", "--collect", "--quiet", "--unit", unit]
        .map(String::from)
        .to_vec();
    if let Some(path) = path_env {
        args.push(format!("--setenv=PATH={path}"));
    }
    for prop in [
        format!("MemoryHigh={}", cfg.agent_unit.memory_high),
        format!("MemoryMax={}", cfg.agent_unit.memory_max),
        "OOMPolicy=continue".to_string(),
        format!("ExecStopPost={exe_s} --root {root_s} agent-end {run_s}"),
    ] {
        args.push("-p".into());
        args.push(prop);
    }
    args.push("--".into());
    args.push(exe_s);
    args.extend(agent_args.iter().cloned());
    Ok(args)
}

/// Detaches `csb agent-run`: systemd unit (default) or process in its own group.
fn detach(paths: &Paths, cfg: &Config, run_file: &Path, sid8: &str) -> Result<Option<String>> {
    let exe = std::env::current_exe()?;
    let args: Vec<String> = vec![
        "--root".into(),
        paths.root.display().to_string(),
        "agent-run".into(),
        run_file.display().to_string(),
    ];
    match cfg.detach {
        Detach::SystemdRun => {
            let unit = format!("csb-agent-{sid8}");
            let path = std::env::var_os("PATH").map(|p| p.to_string_lossy().into_owned());
            let argv = systemd_run_args(
                cfg,
                &unit,
                path.as_deref(),
                &exe,
                &args,
                &paths.root,
                run_file,
            )?;
            let status = Command::new("systemd-run")
                .args(&argv)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .status()
                .map_err(|e| AppError::usage(format!("systemd-run: {e}")))?;
            if !status.success() {
                return Err(AppError::usage(format!("systemd-run failed ({status})")));
            }
            Ok(Some(unit))
        }
        Detach::Spawn => {
            let mut child = Command::new(&exe)
                .args(&args)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .process_group(0)
                .spawn()
                .map_err(|e| AppError::usage(format!("launch of agent-run: {e}")))?;
            // Collects the exit code so that no zombie stays.
            std::thread::spawn(move || child.wait());
            Ok(None)
        }
    }
}

/// Address of the `origin` of a clone, and the absolute path of its objects. Reads only.
pub fn clone_of(path: &Path) -> std::result::Result<(String, PathBuf), String> {
    let git = |args: &[&str]| -> std::result::Result<String, String> {
        let out = Command::new("git")
            .arg("-C")
            .arg(path)
            .args(args)
            .stdin(Stdio::null())
            .output()
            .map_err(|e| format!("git: {e}"))?;
        if !out.status.success() {
            return Err(format!(
                "git {} in {}: {}",
                args.join(" "),
                path.display(),
                String::from_utf8_lossy(&out.stderr).trim()
            ));
        }
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
    };
    let url = git(&["remote", "get-url", "origin"])?;
    let common = git(&["rev-parse", "--path-format=absolute", "--git-common-dir"])?;
    Ok((url, PathBuf::from(common).join("objects")))
}

/// Throwaway git folder of a report reading or of a review pawn: `git init`, `origin` at the address of the clone, and the
/// objects of the clone borrowed (`alternates`), so that a fetch downloads almost nothing.
pub fn prepare_folder(dir: &Path, url: &str, objects: &Path) -> std::result::Result<(), String> {
    let _ = std::fs::remove_dir_all(dir);
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    for args in [&["init", "-q"][..], &["remote", "add", "origin", url][..]] {
        let st = Command::new("git")
            .args(args)
            .current_dir(dir)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map_err(|e| format!("git: {e}"))?;
        if !st.success() {
            return Err(format!("git {} failed in {}", args[0], dir.display()));
        }
    }
    let info = dir.join(".git/objects/info");
    std::fs::create_dir_all(&info).map_err(|e| format!("{}: {e}", info.display()))?;
    std::fs::write(info.join("alternates"), format!("{}\n", objects.display()))
        .map_err(|e| format!("alternates: {e}"))
}

/// Removes the escape sequences of a terminal: CSI (`ESC [ … final`), OSC, DCS, APC and PM
/// strings (`ESC ] … BEL` or `ESC ] … ESC \`), character sets (`ESC ( B`) and the other
/// `ESC x`.
fn strip_escapes(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\u{1b}' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('[') => {
                for c in chars.by_ref() {
                    if ('\u{40}'..='\u{7e}').contains(&c) {
                        break;
                    }
                }
            }
            Some(']' | 'P' | '_' | '^') => {
                while let Some(c) = chars.next() {
                    if c == '\u{7}' {
                        break;
                    }
                    if c == '\u{1b}' {
                        if chars.peek() == Some(&'\\') {
                            chars.next();
                        }
                        break;
                    }
                }
            }
            Some('(' | ')' | '*' | '+' | '-' | '.' | '/' | '#' | '%' | ' ') => {
                chars.next();
            }
            _ => {}
        }
    }
    out
}

/// First cloud session link that starts with `prefix`, terminal escape sequences ignored. The id
/// stops at the first character outside `[A-Za-z0-9_-]`.
pub fn find_cloud_url(text: &str, prefix: &str) -> Option<String> {
    if prefix.is_empty() {
        return None;
    }
    let text = strip_escapes(text);
    let mut rest = text.as_str();
    while let Some(i) = rest.find(prefix) {
        let after = &rest[i + prefix.len()..];
        let end = after
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '-'))
            .unwrap_or(after.len());
        let id = &after[..end];
        if !id.is_empty() {
            return Some(format!("{prefix}{id}"));
        }
        rest = after;
    }
    None
}

fn record(paths: &Paths, run: &Run, body: &str, source_ref: Option<&str>) -> Result<()> {
    let Some(task_id) = run.task_id else {
        return Ok(());
    };
    let mut conn = db::open(&paths.db())?;
    db::engine_event(
        &mut conn,
        &task_id.to_string(),
        &run.kind,
        body,
        &run.author,
        None,
        source_ref,
    )?;
    Ok(())
}

/// Size of the pseudo-terminal of a cloud agent: wide enough so that a link is not cut.
const PTY_ROWS: u16 = 50;
const PTY_COLS: u16 = 400;
/// Wait for the end of the terminal copy after the end of the agent.
const PTY_DRAIN: Duration = Duration::from_secs(5);

fn set_cloexec(fd: &OwnedFd) -> Result<()> {
    // SAFETY: `fd` is an open descriptor that we own; F_SETFD reads no memory.
    if unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC) } < 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    Ok(())
}

/// Opens a pseudo-terminal (master, slave), without a shell. The CLI of a cloud pawn can require an
/// interactive terminal and refuse an output redirected to a file.
fn open_pty() -> Result<(OwnedFd, OwnedFd)> {
    let mut master: libc::c_int = -1;
    let mut slave: libc::c_int = -1;
    let size = libc::winsize {
        ws_row: PTY_ROWS,
        ws_col: PTY_COLS,
        ws_xpixel: 0,
        ws_ypixel: 0,
    };
    // SAFETY: openpty writes two descriptors to local integers; the null name and termios are
    // allowed, the size points to a local value read during the call only.
    let rc = unsafe {
        libc::openpty(
            &mut master,
            &mut slave,
            std::ptr::null_mut(),
            std::ptr::null(),
            &size,
        )
    };
    if rc != 0 {
        return Err(AppError::usage(format!(
            "pseudo-terminal: {}",
            std::io::Error::last_os_error()
        )));
    }
    // SAFETY: openpty succeeded: the two descriptors are open and belong only to us.
    let (master, slave) = unsafe { (OwnedFd::from_raw_fd(master), OwnedFd::from_raw_fd(slave)) };
    set_cloexec(&master)?;
    set_cloexec(&slave)?;
    Ok((master, slave))
}

/// Copies the terminal output to the log until the last slave closes (EIO).
/// The channel tells the end of the copy.
fn copy_pty(master: OwnedFd, mut log: std::fs::File) -> std::sync::mpsc::Receiver<()> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut master = std::fs::File::from(master);
        let mut buf = [0u8; 8192];
        loop {
            match master.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    if log.write_all(&buf[..n]).is_err() {
                        break;
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(_) => break,
            }
        }
        let _ = tx.send(());
    });
    rx
}

/// Runs the agent from the run file, waits for the end, and notes the cloud link and the exit code.
/// A cloud agent runs under a pseudo-terminal; the others write directly to the log.
pub fn agent_run(paths: &Paths, run_file: &Path) -> Result<()> {
    let run: Run = serde_json::from_str(&std::fs::read_to_string(run_file)?)?;
    let (program, args) = run
        .argv
        .split_first()
        .ok_or_else(|| AppError::usage("empty argv"))?;
    let log = std::fs::File::create(&run.log)?;
    let mut cmd = Command::new(program);
    cmd.args(args)
        .current_dir(expand_home(&run.cwd))
        .env("CSB_AGENT", &run.agent_env)
        .env("CSB_SESSION", &run.session_id);
    let mut copy = None;
    if run.mode == "cloud" {
        let (master, slave) = open_pty()?;
        let stdin = match &run.stdin {
            Some(p) => Stdio::from(std::fs::File::open(p)?),
            None => Stdio::from(slave.try_clone()?),
        };
        cmd.stdin(stdin)
            .stdout(Stdio::from(slave.try_clone()?))
            .stderr(Stdio::from(slave));
        copy = Some(copy_pty(master, log));
    } else {
        let stdin = match &run.stdin {
            Some(p) => Stdio::from(std::fs::File::open(p)?),
            None => Stdio::null(),
        };
        cmd.stdin(stdin).stdout(log.try_clone()?).stderr(log);
    }
    let spawned = cmd.spawn();
    // Closes the copies of the slave kept by the command: the copy ends when the agent closes
    // its own.
    drop(cmd);
    let mut child = match spawned {
        Ok(c) => c,
        Err(e) => {
            record(paths, &run, &format!("Launch failed: {e}"), None)?;
            let end = End::LaunchFailed(format!("{program}: {e}"));
            if let Some(routine) = &run.routine {
                finish_pass(paths, &run, routine, &end, false)?;
            }
            if let Some(epic) = run.epic {
                finish_skipper(paths, &run, epic, &end, false)?;
            }
            finish_pawn(paths, &run, false)?;
            finish_review(paths, &run, None, &end.label())?;
            std::fs::write(end_file(run_file), end.label())?;
            return Err(AppError::usage(format!("launch of {program}: {e}")));
        }
    };
    let cloud = run.mode == "cloud";
    let mut url_found = false;
    let mut check_url = |paths: &Paths| -> Result<()> {
        let Some(prefix) = run.link_prefix.as_deref().filter(|_| cloud && !url_found) else {
            return Ok(());
        };
        let text = std::fs::read_to_string(&run.log).unwrap_or_default();
        if let Some(url) = find_cloud_url(&text, prefix) {
            url_found = true;
            record(paths, &run, &format!("Cloud session: {url}"), Some(&url))?;
            open_cloud_report(paths, &run, &url[prefix.len()..])?;
        }
        Ok(())
    };
    let status = loop {
        if let Some(s) = child.try_wait()? {
            break s;
        }
        check_url(paths)?;
        std::thread::sleep(Duration::from_millis(1000));
    };
    if let Some(done) = copy {
        let _ = done.recv_timeout(PTY_DRAIN);
    }
    check_url(paths)?;
    let end = match (
        status.code(),
        std::os::unix::process::ExitStatusExt::signal(&status),
    ) {
        (Some(c), _) => End::Code(c.to_string()),
        (None, Some(n)) => End::Signal(n),
        (None, None) => End::Code(format!("{status}")),
    };
    let pawn = run.kind == Kind::Pawn.name();
    let login = login_failed(paths, &run, &end, pawn && cloud)?;
    if let Some(routine) = &run.routine {
        finish_pass(paths, &run, routine, &end, login)?;
    }
    if let Some(epic) = run.epic {
        finish_skipper(paths, &run, epic, &end, login)?;
    }
    let cloud_created = pawn && cloud && status.success();
    finish_pawn(paths, &run, cloud_created)?;
    if cloud_created {
        // The launcher returns as soon as the cloud session exists: the pawn still works.
        let body = format!(
            "Cloud session created. {}. Log: `{}`",
            capitalize(&end.label()),
            run.log.display()
        );
        record(paths, &run, &body, None)?;
        std::fs::write(end_file(run_file), end.label())?;
        return Ok(());
    }
    let text = std::fs::read_to_string(&run.log).unwrap_or_default();
    let pr = if pawn {
        match find_pr_url(&text) {
            Some(url) => format!(" PR in the log: {url}."),
            None => " No PR in the log.".into(),
        }
    } else {
        String::new()
    };
    let body = match &end {
        End::Signal(n) => format!(
            "Session killed by signal {n}.{pr} Log: `{}`",
            run.log.display()
        ),
        _ => format!(
            "Session ended, {}.{pr} Log: `{}`",
            end.label(),
            run.log.display()
        ),
    };
    record(paths, &run, &body, None)?;
    if pawn && !cloud {
        local_report(paths, &run, &text)?;
    }
    // After the end event of the session: the hold is the last `pawn` event of the task.
    if login && pawn && cloud {
        hold_cloud_pawn(paths, &run)?;
    }
    let answer = matches!(end, End::Code(_)).then_some(text.as_str());
    finish_review(paths, &run, answer, &end.label())?;
    std::fs::write(end_file(run_file), end.label())?;
    Ok(())
}

/// After a session that exited with a code other than 0: a resident pass, a skipper pass or a
/// cloud launch. Runs the login check, which opens the outage of `login` when it fails. True when
/// the check failed: the failure comes from the login, so its wakes cost no attempt.
fn login_failed(paths: &Paths, run: &Run, end: &End, cloud_pawn: bool) -> Result<bool> {
    let failed = matches!(end, End::Code(c) if c != "0");
    if !failed || !(run.routine.is_some() || run.epic.is_some() || cloud_pawn) {
        return Ok(false);
    }
    let mut conn = db::open(&paths.db())?;
    crate::login::failed_on_login(paths, &mut conn, &run.author)
}

/// A cloud pawn of a simple `ready` task whose launch failed on the login: held, as a go-ahead
/// during the outage.
fn hold_cloud_pawn(paths: &Paths, run: &Run) -> Result<()> {
    let Some(task_id) = run.task_id else {
        return Ok(());
    };
    let mut conn = db::open(&paths.db())?;
    let simple = db::get(&conn, task_id)?
        .is_some_and(|t| !t.is_epic() && t.parent_id.is_none() && t.state == "ready");
    if simple {
        crate::login::hold_pawn(&mut conn, task_id, &run.author)?;
    }
    Ok(())
}

fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().chain(c).collect(),
        None => String::new(),
    }
}

/// Stop hook of the unit of an agent (`ExecStopPost`): when `agent-run` did not reach its end (no
/// `.end` file), gives the end that it would have given, with the result of the unit
/// (`$SERVICE_RESULT`, read by `main.rs`): pass `failed`, locks of this session released, end
/// event. Launches nothing. Returns false when `agent-run` had already ended.
pub fn agent_end(paths: &Paths, run_file: &Path, result: &str) -> Result<bool> {
    if end_file(run_file).exists() {
        return Ok(false);
    }
    let run: Run = serde_json::from_str(&std::fs::read_to_string(run_file)?)?;
    let end = End::Unit(result.to_string());
    if let Some(routine) = &run.routine {
        finish_pass(paths, &run, routine, &end, false)?;
    }
    if let Some(epic) = run.epic {
        finish_skipper(paths, &run, epic, &end, false)?;
    }
    finish_pawn(paths, &run, false)?;
    finish_review(paths, &run, None, &end.label())?;
    let body = format!(
        "Unit stopped ({result}) before the end of the session. Log: `{}`",
        run.log.display()
    );
    record(paths, &run, &body, None)?;
    std::fs::write(end_file(run_file), end.label())?;
    Ok(true)
}

/// Report of a local pawn: its log is its final answer (`claude -p`), read without a model.
fn local_report(paths: &Paths, run: &Run, text: &str) -> Result<()> {
    let (Some(task), Some(launch)) = (run.task_id, run.launch_event) else {
        return Ok(());
    };
    let mut conn = db::open(&paths.db())?;
    let id = crate::reports::open(&mut conn, task, launch, &run.session_id)?;
    crate::reports::record_answer(&mut conn, id, text)
}

/// Row of the report of a cloud pawn, with the session id of its cloud link.
fn open_cloud_report(paths: &Paths, run: &Run, session: &str) -> Result<()> {
    let (Some(task), Some(launch)) = (run.task_id, run.launch_event) else {
        return Ok(());
    };
    if run.kind != Kind::Pawn.name() {
        return Ok(());
    }
    let mut conn = db::open(&paths.db())?;
    crate::reports::open(&mut conn, task, launch, session)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unit_cfg(unit: serde_json::Value) -> Config {
        serde_json::from_value(serde_json::json!({"default_repo_dir": "/x", "agent_unit": unit}))
            .unwrap()
    }

    fn unit_argv(cfg: &Config, root: &str) -> Result<Vec<String>> {
        let run = format!("{root}/runs/r.json");
        let args: Vec<String> = ["--root", root, "agent-run", &run]
            .map(String::from)
            .to_vec();
        systemd_run_args(
            cfg,
            "csb-agent-abcd1234",
            Some("/usr/bin"),
            Path::new("/opt/csb"),
            &args,
            Path::new(root),
            Path::new(&run),
        )
    }

    fn props(argv: &[String]) -> Vec<&str> {
        argv.windows(2)
            .filter(|w| w[0] == "-p")
            .map(|w| w[1].as_str())
            .collect()
    }

    /// Spec `agent-launch`, "Default limits", "Limit turned off" and the stop hook of
    /// "End of a unit killed before agent-run".
    #[test]
    fn systemd_run_carries_limits_and_stop_hook() {
        let argv = unit_argv(&unit_cfg(serde_json::json!({})), "/b").unwrap();
        assert_eq!(
            props(&argv),
            [
                "MemoryHigh=6G",
                "MemoryMax=8G",
                "OOMPolicy=continue",
                "ExecStopPost=/opt/csb --root /b agent-end /b/runs/r.json",
            ]
        );
        assert_eq!(
            &argv[..5],
            [
                "--user",
                "--collect",
                "--quiet",
                "--unit",
                "csb-agent-abcd1234"
            ]
        );
        assert!(argv.contains(&"--setenv=PATH=/usr/bin".to_string()));
        let dash = argv.iter().position(|a| a == "--").unwrap();
        assert_eq!(
            &argv[dash + 1..],
            ["/opt/csb", "--root", "/b", "agent-run", "/b/runs/r.json"]
        );
        let off = unit_argv(
            &unit_cfg(serde_json::json!({"memory_max": "infinity"})),
            "/b",
        )
        .unwrap();
        assert!(props(&off).contains(&"MemoryMax=infinity"));
        for bad in ["/my board", "/b$x", "/b\"x", "/b%n"] {
            let err = unit_argv(&unit_cfg(serde_json::json!({})), bad).unwrap_err();
            assert_eq!(err.code, 2, "{bad}");
            assert!(err.message.contains("stop hook"), "{bad}: {}", err.message);
        }
    }

    #[test]
    fn session_and_worktree_names_start_with_csb() {
        assert_eq!(Source::Task(12).name(Kind::Pawn), "csb #12 pawn");
        assert_eq!(Source::Epic(7).name(Kind::Skipper), "csb epic #7 skipper");
        assert_eq!(Source::Routine("lookout").name(Kind::Pass), "csb lookout");
        assert_eq!(Source::Task(12).worktree("abcd1234"), "csb-12-abcd1234");
    }

    /// A run file of the former launch type `outage` stays readable: `agent-end` reads old files.
    #[test]
    fn a_run_file_of_a_former_outage_session_is_readable() {
        let run: Run = serde_json::from_str(
            r#"{"task_id": null, "outage_id": 3, "kind": "outage", "mode": "local",
                "session_id": "s", "argv": ["agent"], "cwd": "/", "stdin": null,
                "log": "/l.log", "author": "board", "agent_env": "outage-3"}"#,
        )
        .unwrap();
        assert_eq!((run.kind.as_str(), run.task_id), ("outage", None));
    }

    #[test]
    fn engine_vars_list_every_engine_value() {
        for src in [include_str!("agents.rs"), include_str!("collect.rs")] {
            for part in src.split("insert(\"").skip(1) {
                let key = part.split('"').next().unwrap();
                if key.chars().all(|c| c.is_ascii_lowercase() || c == '_') && key.len() > 1 {
                    assert!(ENGINE_VARS.contains(&key), "{key} missing from ENGINE_VARS");
                }
            }
        }
    }

    #[test]
    fn every_template_variable_is_an_engine_var() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("prompts");
        let mut n = 0;
        for e in std::fs::read_dir(&dir).unwrap().flatten() {
            let text = std::fs::read_to_string(e.path()).unwrap();
            for part in text.split('{').skip(1) {
                let Some(name) = part.split('}').next() else {
                    continue;
                };
                if !name.is_empty() && name.chars().all(|c| c.is_ascii_lowercase() || c == '_') {
                    assert!(
                        ENGINE_VARS.contains(&name),
                        "{}: {{{name}}} missing from ENGINE_VARS",
                        e.path().display()
                    );
                }
            }
            n += 1;
        }
        assert!(n >= 7, "templates read: {n}");
    }

    #[test]
    fn render_single_pass() {
        let mut v = HashMap::new();
        v.insert("a", "{b}".to_string());
        v.insert("b", "x".to_string());
        assert_eq!(render("<{a}|{b}|{c}|{>", &v), "<{b}|x|{c}|{>");
    }

    const CLAUDE: &str = "https://claude.ai/code/";

    #[test]
    fn cloud_url() {
        let log = "View: https://claude.ai/code/session_01AbC-d_9?from=cli\n";
        assert_eq!(
            find_cloud_url(log, CLAUDE).as_deref(),
            Some("https://claude.ai/code/session_01AbC-d_9")
        );
        assert_eq!(find_cloud_url("https://claude.ai/code/?x", CLAUDE), None);
        assert_eq!(find_cloud_url(log, ""), None, "without a prefix, no search");
    }

    #[test]
    fn cloud_url_with_another_prefix() {
        let prefix = "https://example.test/s/";
        let log =
            "\x1b[1mhttps://example.test/s/abc?x=1\x1b[0m https://claude.ai/code/session_01Ab\n";
        assert_eq!(
            find_cloud_url(log, prefix).as_deref(),
            Some("https://example.test/s/abc")
        );
        assert_eq!(find_cloud_url("https://example.test/s/", prefix), None);
    }

    #[test]
    fn cloud_url_through_terminal_escapes() {
        let log = "\x1b[?25l\x1b[1mCreated cloud session:\x1b[0m session_01Ab\r\n\
                   View: \x1b]8;;https://claude.ai/code/session_01Ab?from=cli&m=0\x1b\\\
                   \x1b[4mhttps://claude.ai/code/sess\x1b[0mion_01Ab?from=cli&m=0\x1b]8;;\x07\r\n";
        assert_eq!(
            find_cloud_url(log, CLAUDE).as_deref(),
            Some("https://claude.ai/code/session_01Ab")
        );
        let colored = "\x1b[36mhttps://claude.ai/code/session_01Cd\x1b[39m\r\n";
        assert_eq!(
            find_cloud_url(colored, CLAUDE).as_deref(),
            Some("https://claude.ai/code/session_01Cd")
        );
        assert_eq!(strip_escapes("a\x1b(Bb\x1b[2Kc"), "abc");
    }

    fn harness_of(more: serde_json::Value) -> Harness {
        let mut v = serde_json::json!({
            "bin": "agent", "args": ["-p"],
            "options": {"session_id": "--session-id", "name": "--name", "worktree": "--worktree"},
            "models": {"default": ["--model", "a"], "strong": ["--model", "b"]},
            "permissions": {"default": ["--permission-mode", "auto"], "read-only": ["--read"]},
            "cloud": {"args": ["--cloud"], "link_prefix": "https://example.test/s/"},
            "memory_dir": "~/m"
        });
        for (k, x) in more.as_object().unwrap() {
            v[k] = x.clone();
        }
        harness::parse(&v.to_string(), Path::new("local/harness.json")).unwrap()
    }

    fn registry(json: serde_json::Value) -> Residents {
        serde_json::from_value(json).unwrap()
    }

    /// The command of a template, without the resolution of the binary.
    fn command(t: &Template, values: &[(&'static str, &str)]) -> String {
        let values = values.iter().map(|(k, v)| (*k, v.to_string())).collect();
        t.argv(Path::new(&t.bin), "ID", "NAME", "TREE", &values)
            .join(" ")
    }

    /// Specs `harness` "Order of the arguments", "Three options", "Variables of the permissions",
    /// and `team` "Resident with a model", "Skipper with its work folder".
    #[test]
    fn a_local_launch_has_a_fixed_order() {
        let h = harness_of(serde_json::json!({}));
        let reg = registry(serde_json::json!({
            "residents": [
                {"id": "captain", "icon": "x", "model": "strong", "args": ["--add-dir", "/data"]},
                {"id": "lookout", "icon": "x"}
            ],
            "roles": {"skipper": {"args": ["--add-dir", "{epic_dir}", "Bash({board} *)"]}}
        }));
        let of = |id: &str| {
            let r = reg.resident(id).unwrap();
            local_template(&h, id, &r.settings(), None).unwrap()
        };
        let t = of("captain");
        assert_eq!(
            command(&t, &[]),
            "agent -p --session-id ID --name NAME --model b --permission-mode auto --add-dir /data"
        );
        assert_eq!(t.dirs, vec![("memory_dir", "~/m".to_string())]);
        assert!(t.link_prefix.is_none());
        assert_eq!(
            command(&of("lookout"), &[]),
            "agent -p --session-id ID --name NAME --model a --permission-mode auto"
        );
        let t = role_template(&h, &reg, residents::SKIPPER_ROLE).unwrap();
        assert_eq!(
            command(&t, &[("epic_dir", "/e/7"), ("board", "/b/csb")]),
            "agent -p --session-id ID --name NAME --model a --permission-mode auto \
             --add-dir /e/7 Bash(/b/csb *)"
        );
        let t = pawn_template(&h, &reg, "local").unwrap();
        assert_eq!(
            command(&t, &[]),
            "agent -p --session-id ID --name NAME --worktree TREE --model a --permission-mode auto"
        );
    }

    /// Specs `harness` "Options of the engine", "No model declared" and the Codex case of the
    /// design (D2): nothing that the harness does not declare is passed.
    #[test]
    fn a_value_without_an_option_is_not_passed() {
        let h = harness_of(serde_json::json!({"options": {}, "models": {}, "args": ["exec"]}));
        let reg = registry(serde_json::json!({
            "residents": [], "roles": {"pawn": {"args": ["--worktree"]}}
        }));
        let t = pawn_template(&h, &reg, "local").unwrap();
        assert_eq!(
            command(&t, &[]),
            "agent exec --permission-mode auto --worktree"
        );
    }

    /// Specs `harness` "Cloud launch", "Cloud suspended", and `team` "Model of the pawns": the
    /// cloud takes the model of the role `pawn` only.
    #[test]
    fn a_cloud_launch_takes_the_model_only() {
        let reg = registry(serde_json::json!({
            "residents": [],
            "roles": {"pawn": {"model": "strong", "permissions": "read-only", "args": ["--x"]}}
        }));
        let h = harness_of(serde_json::json!({}));
        let t = pawn_template(&h, &reg, "cloud").unwrap();
        assert_eq!(command(&t, &[]), "agent --model b --cloud");
        assert_eq!(t.bin_field, "bin", "bin of the file by default");
        assert_eq!(t.link_prefix.as_deref(), Some("https://example.test/s/"));
        let t = pawn_template(&h, &reg, "local").unwrap();
        assert!(command(&t, &[]).ends_with("--worktree TREE --model b --read --x"));
        assert_eq!(pawn_template(&h, &reg, "other").err().unwrap().code, 2);

        let h = harness_of(serde_json::json!({"cloud": {"args": ["--cloud"], "bin": "far"}}));
        let t = pawn_template(&h, &reg, "cloud").unwrap();
        assert_eq!((t.bin.as_str(), t.bin_field), ("far", "cloud.bin"));
        assert!(t.link_prefix.is_none(), "no link searched without a prefix");
        let off = serde_json::json!({"args": ["--cloud"], "disabled_reason": "quota reached"});
        for (cloud, why) in [
            (off, "quota reached"),
            (serde_json::Value::Null, "No cloud"),
        ] {
            let h = harness_of(serde_json::json!({ "cloud": cloud }));
            let err = pawn_template(&h, &reg, "cloud").err().unwrap();
            assert_eq!(err.code, 2);
            assert!(err.message.contains(why), "{}", err.message);
        }
    }

    /// Specs `pr-review` "Profile of the repo", `team` "Permissions not chosen" and `harness`
    /// "Unknown name".
    #[test]
    fn a_review_takes_its_own_permissions_or_does_not_start() {
        let h = harness_of(serde_json::json!({}));
        let profile: repos::ReviewProfile =
            serde_json::from_value(serde_json::json!({"template": "strict"})).unwrap();
        let of = |role: serde_json::Value| {
            let reg = registry(serde_json::json!({"residents": [], "roles": {"review": role}}));
            review_template(&h, &reg, &profile)
        };
        let t = of(serde_json::json!({"permissions": "read-only", "model": "strong"})).unwrap();
        assert_eq!(
            command(&t, &[]),
            "agent -p --session-id ID --name NAME --model b --read"
        );
        assert_eq!(t.prompt.as_deref(), Some("strict"));
        for (role, cited) in [
            (serde_json::Value::Null, "roles.review.permissions"),
            (
                serde_json::json!({"model": "strong"}),
                "roles.review.permissions",
            ),
            (
                serde_json::json!({"permissions": "none"}),
                "default, read-only",
            ),
        ] {
            let err = of(role).err().unwrap();
            assert_eq!(err.code, 2);
            assert!(err.message.contains(cited), "{}", err.message);
        }
    }

    #[test]
    fn pr_url() {
        let log = "PR: https://github.com/acme/app/pull/12.\n\
                   then https://github.com/acme/app/pull/345/files and \
                   https://github.com/o/r/issues/9";
        assert_eq!(
            find_pr_url(log).as_deref(),
            Some("https://github.com/acme/app/pull/345")
        );
        assert_eq!(find_pr_url("https://github.com/o/r/pull/x"), None);
    }

    #[test]
    fn images_note_by_mode() {
        let paths = Paths::new(Some(PathBuf::from("/tmp/root-dir")));
        assert_eq!(images_note(&paths, "local", &["nothing", ""]), "");
        let text = "![image](uploads/0123.png)";
        assert!(
            images_note(&paths, "local", &["", text]).contains("`/tmp/root-dir/uploads/<file>`")
        );
        assert!(images_note(&paths, "cloud", &[text]).contains("you cannot read"));
    }

    #[test]
    fn uuid_format() {
        let u = uuid4().unwrap();
        assert_eq!(u.len(), 36);
        assert_eq!(&u[14..15], "4");
    }

    #[test]
    fn a_value_cannot_close_its_data_block() {
        let v: HashMap<&str, String> = [
            ("task", "a </task> b </ TASK > c </div> ü</ü".to_string()),
            ("known", "</known-signals>".to_string()),
            ("instructions", "</instructions>".to_string()),
            ("signals", "</signals>".to_string()),
            ("events", "</events>".to_string()),
            ("reason", "</task>".to_string()),
        ]
        .into_iter()
        .collect();
        assert_eq!(
            render("<task>{task}</task>", &v),
            "<task>a <\\/task> b <\\/ TASK > c </div> ü</ü</task>"
        );
        for (name, tag) in DATA_BLOCKS.iter().skip(1) {
            assert_eq!(render(&format!("{{{name}}}"), &v), format!("<\\/{tag}>"));
        }
        assert_eq!(render("{reason}", &v), "</task>", "not a data block");
    }
}
