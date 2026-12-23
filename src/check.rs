//! `csb check`: runs every reader of the configuration, unit by unit, and reports each problem with
//! its file, its key and what to change. Runs no binary and writes nothing but `out/`.

use crate::config::{expand_home, Assembly, BackupConfig, Config, Paths};
use crate::harness::{self, Harness};
use crate::residents::{self, Residents};
use crate::{agents, collect, repos, routines, schedules, skills};
use serde::Serialize;
use std::path::Path;

#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    Error,
    Warning,
}

impl Level {
    fn as_str(self) -> &'static str {
        match self {
            Level::Error => "error",
            Level::Warning => "warning",
        }
    }
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    #[serde(skip)]
    pub level: Level,
    pub file: String,
    pub key: String,
    pub message: String,
}

/// Problems in the order of the units.
#[derive(Default, Debug)]
pub struct Report {
    pub problems: Vec<Problem>,
}

#[derive(Serialize)]
struct Json<'a> {
    errors: Vec<&'a Problem>,
    warnings: Vec<&'a Problem>,
}

impl Report {
    fn push(&mut self, level: Level, file: &str, key: &str, message: impl Into<String>) {
        let message = message.into();
        if self.problems.iter().any(|p| p.message == message) {
            return;
        }
        self.problems.push(Problem {
            level,
            file: file.to_string(),
            key: key.to_string(),
            message,
        });
    }

    fn error(&mut self, file: &str, key: &str, message: impl Into<String>) {
        self.push(Level::Error, file, key, message);
    }

    fn warning(&mut self, file: &str, key: &str, message: impl Into<String>) {
        self.push(Level::Warning, file, key, message);
    }

    fn of(&self, level: Level) -> Vec<&Problem> {
        self.problems.iter().filter(|p| p.level == level).collect()
    }

    pub fn has_errors(&self) -> bool {
        self.problems.iter().any(|p| p.level == Level::Error)
    }

    /// One line per problem, `level<TAB>file<TAB>key<TAB>message`, then the summary line.
    pub fn text(&self) -> String {
        let mut out = String::new();
        for p in &self.problems {
            let message = p.message.replace(['\t', '\n'], " ");
            out.push_str(&format!(
                "{}\t{}\t{}\t{message}\n",
                p.level.as_str(),
                p.file,
                p.key
            ));
        }
        if self.problems.is_empty() {
            out.push_str("check: ok\n");
        } else {
            out.push_str(&format!(
                "check: {} errors, {} warnings\n",
                self.of(Level::Error).len(),
                self.of(Level::Warning).len()
            ));
        }
        out
    }

    pub fn json(&self) -> String {
        let j = Json {
            errors: self.of(Level::Error),
            warnings: self.of(Level::Warning),
        };
        serde_json::to_string_pretty(&j).unwrap_or_default()
    }
}

/// Path relative to the root, for the reports.
fn shown(paths: &Paths, p: &Path) -> String {
    p.strip_prefix(&paths.root)
        .unwrap_or(p)
        .display()
        .to_string()
}

/// True when `program` is an executable path (relative to the root) or a name in the `PATH`.
/// Runs nothing.
fn found(paths: &Paths, program: &str) -> bool {
    harness::find_bin(program, "", &paths.root, std::env::var_os("PATH")).is_ok()
}

/// Runs the eight units of the check, each one on its own.
pub fn run(paths: &Paths) -> Report {
    let mut r = Report::default();
    let cfg = config_unit(paths, &mut r);
    repos_unit(paths, &mut r);
    let registry = residents_unit(paths, cfg.as_ref(), &mut r);
    let decl = harness_unit(paths, &mut r);
    if let (Some(h), Some(reg)) = (&decl, &registry) {
        settings_unit(paths, h, reg, &mut r);
    }
    match &registry {
        Some(_) => collectors_unit(paths, &mut r),
        None => r.warning(
            "collectors/",
            "-",
            "skipped: the collectors need a valid registry of the residents",
        ),
    }
    match &registry {
        Some(reg) => skills_unit(paths, reg, &mut r),
        None => r.warning(
            "skills/",
            "-",
            "skipped: the skills need a valid registry of the residents",
        ),
    }
    private_unit(paths, &mut r);
    pawn_template_unit(paths, &mut r);
    wake_template_unit(paths, &mut r);
    review_unit(paths, registry.as_ref(), &mut r);
    if let (Some(_), Some(c)) = (&registry, &cfg) {
        schedules_unit(paths, c, &mut r);
    }
    match &registry {
        Some(reg) => routines_unit(paths, decl.as_ref(), reg, &mut r),
        None => r.warning(
            harness::FILE,
            "sessions_dir",
            "skipped: the routines need a valid registry of the residents",
        ),
    }
    r
}

/// Unit 1: `Config::read`, then the values that fail only at use time.
fn config_unit(paths: &Paths, r: &mut Report) -> Option<Config> {
    let path = paths.config();
    let file = shown(paths, &path);
    let cfg = match Config::read(paths) {
        Ok(c) => Some(c),
        Err(e) => {
            r.error(&file, "-", e.message);
            None
        }
    };
    let raw: serde_json::Value = std::fs::read_to_string(&path)
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default();
    if let Some(dir) = raw.get("default_repo_dir").and_then(|v| v.as_str()) {
        if !expand_home(dir).is_dir() {
            r.error(
                &file,
                "default_repo_dir",
                format!("not a folder (got '{dir}'); write the path of a local clone"),
            );
        }
    }
    if raw.get(crate::config::OLD_KEY).is_some() {
        r.warning(
            &file,
            crate::config::OLD_KEY,
            "no longer read: the PR slots count the open PRs of the PR watch (csb slots); \
             remove the key",
        );
    }
    if let Some(c) = &cfg {
        for (name, job) in &c.jobs {
            if !found(paths, &job.argv[0]) {
                r.error(
                    &file,
                    &format!("jobs.{name}.argv"),
                    format!(
                        "job {name}: program not found or not executable: '{}' (first element of \
                         argv: a full path, or a name in the PATH)",
                        job.argv[0]
                    ),
                );
            }
        }
    }
    match BackupConfig::load(paths) {
        Err(e) => r.error(&file, "backup", e.message),
        Ok(b) => {
            if let Some(program) = b.command.as_ref().and_then(|c| c.first()) {
                if !found(paths, program) {
                    r.error(
                        &file,
                        "backup.command",
                        format!(
                            "command not found in the PATH: '{program}' (first element of backup.command)"
                        ),
                    );
                }
            }
        }
    }
    cfg
}

/// Unit 2: `Registry::load`, then the folder, the GitHub slug and the base of each repo.
fn repos_unit(paths: &Paths, r: &mut Report) {
    let file = shown(paths, &paths.config());
    let registry = match repos::Registry::load(paths) {
        Ok(reg) => reg,
        Err(e) => return r.error(&file, "repos", e.message),
    };
    for (key, repo) in &registry.repos {
        if !expand_home(&repo.path).is_dir() {
            if key != &registry.default {
                r.error(
                    &file,
                    &format!("repos.{key}.path"),
                    format!("not a folder (got '{}')", repo.path),
                );
            }
            continue;
        }
        for need in [repo.need_github().err(), repo.need_base().err()]
            .into_iter()
            .flatten()
        {
            r.error(&file, &format!("repos.{key}"), need.message);
        }
    }
}

/// Unit 3: `Residents::load`; on success, installs it and checks the config values that need it.
fn residents_unit(paths: &Paths, cfg: Option<&Config>, r: &mut Report) -> Option<Residents> {
    match Residents::load(paths) {
        Err(e) => {
            r.error(residents::FILE, "-", e.message);
            None
        }
        Ok(reg) => {
            residents::install(reg.clone());
            for a in reg
                .residents
                .iter()
                .filter(|a| a.wake_after_checks && a.wake_on.is_empty())
            {
                r.warning(
                    residents::FILE,
                    "wake_after_checks",
                    format!(
                        "resident {}: wake_after_checks without wake_on has no effect (it only \
                         keeps the wakes of its subscription)",
                        a.id
                    ),
                );
            }
            for a in reg.residents.iter().filter(|a| a.epics_need_operator) {
                r.warning(
                    &shown(paths, &residents::file_of(paths, &a.id)),
                    "epics_need_operator",
                    format!(
                        "resident {}: epics_need_operator has no effect: only the operator \
                         approves the plan of an epic, whoever created it. Remove the key",
                        a.id
                    ),
                );
            }
            if let Some(c) = cfg {
                let file = shown(paths, &paths.config());
                if let Err(e) = c.signals.check(&reg) {
                    r.error(&file, "signals", e.message);
                }
                if let Err(e) = crate::config::check_authors_registry(&c.authors, &reg) {
                    r.error(&file, "authors", e.message);
                }
            }
            Some(reg)
        }
    }
}

/// Unit 4: the harness declaration, its binaries, its report script and its folders.
fn harness_unit(paths: &Paths, r: &mut Report) -> Option<Harness> {
    let file = harness::FILE;
    let h = match harness::load_optional(paths) {
        Err(e) => {
            r.error(file, "-", e.message);
            return None;
        }
        Ok(None) => {
            r.warning(
                file,
                "-",
                format!(
                    "missing: the page and the CLI work, but each launch exits with code 2; copy a file from {} to {file}",
                    harness::EXAMPLES
                ),
            );
            return None;
        }
        Ok(Some(h)) => h,
    };
    let path_var = || std::env::var_os("PATH");
    let advice = "write a full path: the systemd units have their own PATH (docs/CONFIGURATION.md, systemd units)";
    if let Err(e) = harness::find_bin(&h.bin, "bin", &paths.root, path_var()) {
        r.error(file, "bin", format!("{}; {advice}", e.message));
    }
    if let Some(bin) = h.cloud.as_ref().and_then(|c| c.bin.as_ref()) {
        if let Err(e) = harness::find_bin(bin, "cloud.bin", &paths.root, path_var()) {
            r.error(file, "cloud.bin", format!("{}; {advice}", e.message));
        }
    }
    match h.cloud.as_ref().map(|c| &c.report) {
        Some(None) => r.warning(
            file,
            "cloud.report",
            "missing: the tick reads no report of a cloud pawn; a pawn that ends without a PR \
             leaves no reason (examples/harness/claude-code.json has one)",
        ),
        Some(Some(script)) if !found(paths, script) => r.error(
            file,
            "cloud.report",
            format!("cloud.report: not an executable file: '{script}'"),
        ),
        _ => {}
    }
    for (field, dir) in [
        ("skills_dir", &h.skills_dir),
        ("sessions_dir", &h.sessions_dir),
    ] {
        if let Some(d) = dir {
            if !expand_home(d).is_dir() {
                r.warning(
                    file,
                    field,
                    format!("not a folder (got '{d}'); the page and the CLI work without it"),
                );
            }
        }
    }
    Some(h)
}

/// The settings of the agents that csb launches, and the models of the schedules: each name exists in
/// the harness file, each name of the file is used, and each `{word}` is a variable that the launch
/// replaces.
fn settings_unit(paths: &Paths, h: &Harness, reg: &Residents, r: &mut Report) {
    let agents = reg.launched();
    for (who, s) in &agents {
        let file = shown(paths, &residents::file_of(paths, who));
        if let Err(e) = h.model_of(who, s) {
            r.error(&file, &format!("{who}.model"), e.message);
        }
        if s.permissions.is_some() {
            if let Err(e) = h.permissions_of(who, s) {
                r.error(&file, &format!("{who}.permissions"), e.message);
            }
        }
        let skipper = *who == residents::role_key(residents::SKIPPER_ROLE);
        unknown_variables(&file, &format!("{who}.args"), &s.args, skipper, r);
    }
    let pawn = reg.role_settings(residents::PAWN_ROLE).permissions;
    for (name, list) in &h.permissions {
        // The variables of a skipper work in a list that no other agent takes.
        let skipper = pawn.as_deref().unwrap_or(harness::DEFAULT) != name
            && !agents.iter().any(|(who, s)| {
                *who != residents::role_key(residents::SKIPPER_ROLE)
                    && s.permissions.as_deref().unwrap_or(harness::DEFAULT) == name
            });
        unknown_variables(
            harness::FILE,
            &format!("permissions.{name}"),
            list,
            skipper,
            r,
        );
    }
    let board = board_schedules(paths);
    for s in board.iter().filter(|s| s.enabled) {
        let key = format!("schedule {}", s.id);
        let who = format!("model of the {key} ({})", s.label());
        if let Some(Err(e)) = s.model.as_deref().map(|m| h.model_named(m, &who)) {
            r.error("board.db", &key, e.message);
        }
    }
    let unused = |field: &str, lists: &harness::Lists, used: Vec<&str>, r: &mut Report| {
        for name in lists.keys() {
            if name != harness::DEFAULT && !used.contains(&name.as_str()) {
                r.warning(
                    harness::FILE,
                    &format!("{field}.{name}"),
                    format!("{field}.{name}: no resident, no role and no schedule names it"),
                );
            }
        }
    };
    let models = agents.iter().filter_map(|(_, s)| s.model.as_deref());
    let models = models.chain(board.iter().filter_map(|s| s.model.as_deref()));
    unused("models", &h.models, models.collect(), r);
    let permissions = agents.iter().filter_map(|(_, s)| s.permissions.as_deref());
    unused("permissions", &h.permissions, permissions.collect(), r);
}

/// Each `{word}` of `list` that the launch does not replace, with the known variables.
fn unknown_variables(file: &str, field: &str, list: &[String], skipper: bool, r: &mut Report) {
    let known: Vec<&str> = harness::ARGV_VARS
        .into_iter()
        .filter(|v| skipper || !harness::SKIPPER_ARGV_VARS.contains(v))
        .collect();
    let listed: Vec<String> = known.iter().map(|v| format!("{{{v}}}")).collect();
    for w in list.iter().flat_map(|a| harness::words(a)) {
        if !known.contains(&w) {
            r.error(
                file,
                field,
                format!(
                    "unknown variable {{{w}}} in field {field}; known: {}",
                    listed.join(", ")
                ),
            );
        }
    }
}

/// The pawn template (`prompts/pawn.md`, or `local/prompts/pawn.md`): without `{branch_suffix}`
/// the watch cannot link the PRs of its pawns; without `outcome:` their reports have no outcome.
fn pawn_template_unit(paths: &Paths, r: &mut Report) {
    let path = paths.template("pawn");
    let Ok(text) = std::fs::read_to_string(&path) else {
        return;
    };
    let file = shown(paths, &path);
    if !text.contains("{branch_suffix}") {
        r.warning(
            &file,
            "{branch_suffix}",
            format!(
                "{file} has no {{branch_suffix}}: the PR watch cannot link the PRs of its pawns \
                 (ask for a branch <type>/<kebab>{{branch_suffix}})"
            ),
        );
    }
    if !text.contains("outcome:") {
        r.warning(
            &file,
            "outcome:",
            format!(
                "{file} has no outcome: line: the reports of its pawns have no outcome (see \
                 prompts/pawn.md, End of mission)"
            ),
        );
    }
}

/// The template of a woken resident (`prompts/wake-events.md`, or `local/prompts/wake-events.md`):
/// without `unblock-asked`, a request of the operator (👊) reaches the resident without the
/// sentence that limits its pass to the PRs of the requests.
fn wake_template_unit(paths: &Paths, r: &mut Report) {
    let path = paths.template(agents::Kind::Events.name());
    let Ok(text) = std::fs::read_to_string(&path) else {
        return;
    };
    let file = shown(paths, &path);
    if !text.contains(crate::wakes::SCHEDULED) {
        r.warning(
            &file,
            crate::wakes::SCHEDULED,
            format!(
                "{file} does not name scheduled: a pass that a schedule asks reaches the resident \
                 as a short pass on its events, not as the full pass of its routine (see \
                 prompts/wake-events.md)"
            ),
        );
    }
    if !text.contains(crate::wakes::UNBLOCK_ASKED) {
        r.warning(
            &file,
            crate::wakes::UNBLOCK_ASKED,
            format!(
                "{file} does not name unblock-asked: a pass asked on a PR (👊, csb wakes ask) \
                 reaches the resident without the scope of the request (see \
                 prompts/wake-events.md)"
            ),
        );
    }
}

/// Link that `systemctl --user enable csb-tick.timer` creates: the tick timer is enabled.
const TICK_TIMER_LINK: &str = "~/.config/systemd/user/timers.target.wants/csb-tick.timer";

/// The review profile of each repo: its template exists (base or `local/prompts/`) and holds
/// `verdict:`, the role `review` names its permissions, and the tick timer runs.
fn review_unit(paths: &Paths, residents: Option<&Residents>, r: &mut Report) {
    let Ok(registry) = repos::Registry::load(paths) else {
        return;
    };
    let config = shown(paths, &paths.config());
    let mut any = false;
    for (key, repo) in &registry.repos {
        let Some(p) = &repo.review else {
            continue;
        };
        any = true;
        let path = paths.template(&p.template);
        match std::fs::read_to_string(&path) {
            Err(_) => r.error(
                &config,
                &format!("repos.{key}.review.template"),
                format!(
                    "repo {key}: review template not found: prompts/{t}.md, nor local/prompts/{t}.md",
                    t = p.template
                ),
            ),
            Ok(text) if !text.contains("verdict:") => {
                let file = shown(paths, &path);
                r.warning(
                    &file,
                    "verdict:",
                    format!(
                        "{file} has no verdict: line: its review pawns end without a verdict and \
                         fail (see prompts/review.md)"
                    ),
                );
            }
            Ok(_) => {}
        }
    }
    let role = residents.map(|reg| reg.role_settings(residents::REVIEW_ROLE));
    if any && role.is_some_and(|s| s.permissions.is_none()) {
        let key = format!(
            "{}.permissions",
            residents::role_key(residents::REVIEW_ROLE)
        );
        r.error(residents::FILE, &key, harness::NO_REVIEW_PERMISSIONS);
    }
    if any && !expand_home(TICK_TIMER_LINK).exists() {
        r.warning(
            &config,
            "repos.review",
            "a repo carries a review profile, but csb-tick.timer is not enabled: no review pawn \
             starts (systemctl --user enable --now csb-tick.timer)",
        );
    }
}

/// Unit 5: each declared source, its script and its work folder.
fn collectors_unit(paths: &Paths, r: &mut Report) {
    let names = match collect::declared(paths) {
        Ok(n) => n,
        Err(e) => return r.error("collectors/", "-", e.message),
    };
    for name in names {
        let (file, problems) = collect::check_source(paths, &name);
        for (key, message) in problems {
            r.error(&shown(paths, &file), key, message);
        }
    }
}

/// Unit 6: the assembly of the skills and the routines, as at the lock of a pass.
fn skills_unit(paths: &Paths, registry: &Residents, r: &mut Report) {
    let done = Assembly::load(paths).and_then(|s| {
        let decl = harness::load_optional(paths)?;
        skills::assemble(
            paths,
            &s.vars,
            &harness::dir_values(decl.as_ref()),
            registry,
        )
    });
    if let Err(e) = done {
        r.error("skills/", "-", e.message);
    }
}

/// Names of the `.md` files of a folder, without the extension.
fn md_names(dir: &Path) -> Vec<String> {
    let mut out: Vec<String> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            (p.is_file() && p.extension().is_some_and(|x| x == "md"))
                .then(|| p.file_stem()?.to_str().map(str::to_string))
                .flatten()
        })
        .collect();
    out.sort();
    out
}

/// Files read from the top of `local/`.
const LOCAL_JSON: [&str; 3] = ["config.json", "harness.json", residents::FILE];

/// Unit 7: the files of `local/` that nothing reads.
fn private_unit(paths: &Paths, r: &mut Report) {
    let local = paths.local_dir();
    let templates = md_names(&paths.root.join("prompts"));
    // A review profile may name a template of its own.
    let reviews: Vec<String> = repos::Registry::load(paths)
        .map(|reg| reg.repos.into_values().filter_map(|repo| repo.review))
        .map(|profiles| profiles.map(|p| p.template).collect())
        .unwrap_or_default();
    for name in md_names(&local.join("prompts")) {
        if !templates.contains(&name) && !reviews.contains(&name) {
            r.warning(
                &format!("local/prompts/{name}.md"),
                "-",
                format!(
                    "never read: no template prompts/{name}.md (templates: {})",
                    templates.join(", ")
                ),
            );
        }
    }
    let mut json: Vec<String> = std::fs::read_dir(&local)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file() && p.extension().is_some_and(|x| x == "json"))
        .filter_map(|p| p.file_name()?.to_str().map(str::to_string))
        .filter(|n| !LOCAL_JSON.contains(&n.as_str()))
        .collect();
    json.sort();
    for name in json {
        r.warning(
            &format!("local/{name}"),
            "-",
            format!(
                "never read: csb reads only {} at the top of local/",
                LOCAL_JSON.join(", ")
            ),
        );
    }
}

/// The database of the root, opened read-only: the check writes nothing in it. `None` without a
/// database, or when it cannot be read.
fn board_conn(paths: &Paths) -> Option<rusqlite::Connection> {
    let path = paths.db();
    if !path.is_file() {
        return None;
    }
    rusqlite::Connection::open_with_flags(&path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).ok()
}

/// The schedules of the board, read-only. Empty without a database or before the schema v17.
fn board_schedules(paths: &Paths) -> Vec<schedules::Schedule> {
    board_conn(paths)
        .and_then(|c| schedules::all(&c).ok())
        .unwrap_or_default()
}

/// Unit 9: each enabled schedule names a target that still exists.
fn schedules_unit(paths: &Paths, cfg: &Config, r: &mut Report) {
    let Some(conn) = board_conn(paths) else {
        return;
    };
    let Ok(list) = schedules::orphans(paths, cfg, &conn) else {
        return;
    };
    for (s, why) in list {
        r.warning(
            "board.db",
            &format!("schedule {}", s.id),
            format!(
                "schedule {} ({}): {why}; the tick writes failed at each firing (csb schedule \
                 rm {} or disable {})",
                s.id,
                s.label(),
                s.id,
                s.id
            ),
        );
    }
}

/// Unit 8: each routine of a resident is scheduled: an enabled schedule of the board, a scheduled
/// task in `sessions_dir` with a valid cron, a collect that wakes it (`wake` of a source) or wake
/// events (`wake_on`). Read when the harness declares `sessions_dir`. A resident with both an
/// enabled schedule of the board and an enabled scheduled task would run twice.
fn routines_unit(paths: &Paths, decl: Option<&Harness>, registry: &Residents, r: &mut Report) {
    let Some(dir) = decl.and_then(|h| h.sessions_dir.as_deref()) else {
        return;
    };
    if !expand_home(dir).is_dir() {
        return;
    }
    let known = registry.routines();
    let woken = collect::woken(paths);
    let board: Vec<schedules::Schedule> = board_schedules(paths)
        .into_iter()
        .filter(|s| s.enabled && s.target_kind == "resident")
        .collect();
    let state = routines::routines_state(dir, &known, &mut routines::SessionCache::default());
    let now = chrono::Local::now();
    for a in &registry.residents {
        let routine = a.routine_name();
        let tasks: Vec<&routines::Routine> = state.iter().filter(|t| t.id == routine).collect();
        let own: Vec<i64> = board
            .iter()
            .filter(|s| s.target == a.id)
            .map(|s| s.id)
            .collect();
        if tasks.is_empty() && own.is_empty() && !woken.contains(&a.id) && a.wake_on.is_empty() {
            r.warning(
                harness::FILE,
                "sessions_dir",
                format!(
                    "routine {routine} of the resident {}: no scheduled task {routine} in {dir}, \
                     and no schedule of the board (csb schedule add --resident {})",
                    a.id, a.id
                ),
            );
        }
        if let (Some(first), true) = (own.first(), tasks.iter().any(|t| t.enabled)) {
            r.warning(
                harness::FILE,
                "sessions_dir",
                format!(
                    "resident {}: the schedule {first} of the board and the enabled scheduled \
                     task {routine} in {dir} both start it: it would run twice; disable the \
                     scheduled task of the harness",
                    a.id
                ),
            );
        }
        for cron in tasks.iter().filter_map(|t| t.cron.as_deref()) {
            if routines::cron_next(cron, now).is_none() {
                r.warning(
                    harness::FILE,
                    "sessions_dir",
                    format!(
                        "routine {routine}: cron expression '{cron}' does not parse (5 fields: minute hour day month weekday)"
                    ),
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_and_json_renderings() {
        let mut r = Report::default();
        assert_eq!(r.text(), "check: ok\n");
        assert!(!r.has_errors());
        r.error("local/config.json", "default_repo", "unknown key");
        r.warning("local/prompts/pawm.md", "-", "never read\twith a tab");
        r.error("local/config.json", "port", "unknown key");
        assert_eq!(r.problems.len(), 2, "same message once");
        assert_eq!(
            r.text(),
            "error\tlocal/config.json\tdefault_repo\tunknown key\n\
             warning\tlocal/prompts/pawm.md\t-\tnever read with a tab\n\
             check: 1 errors, 1 warnings\n"
        );
        let v: serde_json::Value = serde_json::from_str(&r.json()).unwrap();
        assert_eq!(
            v,
            serde_json::json!({
                "errors": [{"file": "local/config.json", "key": "default_repo", "message": "unknown key"}],
                "warnings": [{"file": "local/prompts/pawm.md", "key": "-", "message": "never read\twith a tab"}],
            })
        );
        assert!(r.has_errors());
    }

    /// The problems of `settings_unit` for a registry and a harness, on a root without files.
    fn settings_problems(registry: serde_json::Value, harness: serde_json::Value) -> Report {
        let reg: Residents = serde_json::from_value(registry).unwrap();
        let h = harness::parse(&harness.to_string(), Path::new("h.json")).unwrap();
        let mut r = Report::default();
        let paths = Paths::new(Some("/nonexistent/csb-check".into()));
        settings_unit(&paths, &h, &reg, &mut r);
        r
    }

    /// Specs `harness` "Variables of the permissions" and `config-check` "Unknown variable in a
    /// harness argument list": a list takes only the variables that its launches replace.
    #[test]
    fn argument_lists_take_the_variables_of_their_launch_only() {
        let r = settings_problems(
            serde_json::json!({
                "residents": [{"id": "captain", "icon": "x", "args": ["{epic_dir}", "{root}"]}],
                "roles": {"skipper": {"permissions": "skipper",
                                      "args": ["{epic_dir}", "{default_repo_dir}", "{memory_dir}"]},
                          "review": {"permissions": "read"}}
            }),
            serde_json::json!({
                "bin": "sh", "args": ["-p"],
                "permissions": {"default": ["Bash({bord} *)", "{skills_dir}"],
                                "read": ["{epic_dir}", "{board}"],
                                "skipper": ["{epic_dir}", "{board}"]}
            }),
        );
        let got: Vec<(&str, &str)> = r
            .problems
            .iter()
            .map(|p| (p.key.as_str(), harness::words(&p.message)[0]))
            .collect();
        assert_eq!(
            got,
            [
                ("captain.args", "epic_dir"),
                ("roles.skipper.args", "memory_dir"),
                ("permissions.default", "bord"),
                ("permissions.default", "skills_dir"),
                ("permissions.read", "epic_dir"),
            ]
        );
        assert!(r.problems[2].message.contains("known: {board}, {root}"));
    }

    /// The shipped harness and the base registry go together: each name exists, is used, and no
    /// variable is unknown.
    #[test]
    fn the_shipped_harness_fits_the_base_registry() {
        let r = settings_problems(
            serde_json::from_str(include_str!("../residents.json")).unwrap(),
            serde_json::from_str(include_str!("../examples/harness/claude-code.json")).unwrap(),
        );
        assert_eq!(r.text(), "check: ok\n");
    }

    #[test]
    fn the_template_of_a_review_profile_is_read() {
        let root = std::env::temp_dir().join(format!("csb-review-tpl-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let paths = Paths::new(Some(root.clone()));
        let prompts = paths.local_dir().join("prompts");
        std::fs::create_dir_all(&prompts).unwrap();
        std::fs::write(prompts.join("my-review.md"), "verdict:").unwrap();
        std::fs::write(prompts.join("other.md"), "x").unwrap();
        let config = serde_json::json!({
            "default_repo_dir": root.display().to_string(),
            "repos": {"app": {"path": root.display().to_string(), "status": "home",
                "github": "acme/app", "base": "main",
                "review": {"template": "my-review"}}}
        });
        std::fs::write(paths.local_dir().join("config.json"), config.to_string()).unwrap();
        let mut r = Report::default();
        private_unit(&paths, &mut r);
        let _ = std::fs::remove_dir_all(&root);
        let text = r.text();
        assert!(text.contains("local/prompts/other.md"), "{text}");
        assert!(!text.contains("my-review.md: "), "{text}");
        assert_eq!(r.problems.len(), 1, "{text}");
    }
}
