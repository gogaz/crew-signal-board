//! Board paths and reading of `config.json`.

use crate::residents::Residents;
use crate::{AppError, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Board root and the paths that depend on it.
#[derive(Clone, Debug)]
pub struct Paths {
    pub root: PathBuf,
    /// True when the root is the default one (compiled into the binary).
    pub default_root: bool,
}

impl Paths {
    pub fn new(root: Option<PathBuf>) -> Self {
        match root {
            Some(r) => {
                let root = std::fs::canonicalize(&r).unwrap_or(r);
                let default_root = root == Path::new(env!("CARGO_MANIFEST_DIR"));
                Paths { root, default_root }
            }
            None => Paths {
                root: PathBuf::from(env!("CARGO_MANIFEST_DIR")),
                default_root: true,
            },
        }
    }
    /// Private folder of the operator: mirror of the root, ignored by git.
    pub fn local_dir(&self) -> PathBuf {
        self.root.join("local")
    }
    /// Output of `csb skills sync`: assembled skills and routines, ignored by git.
    pub fn out_dir(&self) -> PathBuf {
        self.root.join("out")
    }
    /// Root file at this relative path: the one in `local/` when it exists, as a whole.
    pub fn overlay(&self, rel: impl AsRef<Path>) -> PathBuf {
        let local = self.local_dir().join(rel.as_ref());
        if local.exists() {
            local
        } else {
            self.root.join(rel)
        }
    }
    pub fn db(&self) -> PathBuf {
        self.root.join("board.db")
    }
    /// `local/config.json` when it exists, else `config.json`. Never a merge of both.
    pub fn config(&self) -> PathBuf {
        self.overlay("config.json")
    }
    /// Template `prompts/<name>.md`, with the `overlay` rule.
    pub fn template(&self, name: &str) -> PathBuf {
        self.overlay(Path::new("prompts").join(format!("{name}.md")))
    }
    /// Routine `routines/<name>.md`, with the `overlay` rule.
    pub fn routine_source(&self, name: &str) -> PathBuf {
        self.overlay(Path::new("routines").join(format!("{name}.md")))
    }
    pub fn runs(&self) -> PathBuf {
        self.root.join("runs")
    }
    /// Last dump (`board.sql`), its success marker and copies kept before a restore.
    pub fn backup_dir(&self) -> PathBuf {
        self.root.join("backup")
    }
    /// Assembled routine (`out/routines/<routine>.md`), which a pass launched by csb follows.
    pub fn routine_prompt(&self, routine: &str) -> PathBuf {
        self.out_dir()
            .join("routines")
            .join(format!("{routine}.md"))
    }
    /// Only folder where the skipper of epic `id` can write.
    pub fn epic_dir(&self, id: i64) -> PathBuf {
        self.runs().join("epics").join(id.to_string())
    }
    /// Images pasted in the page (`uploads/<name>`), outside git and the backup.
    pub fn uploads(&self) -> PathBuf {
        self.root.join("uploads")
    }
    pub fn skill(&self) -> PathBuf {
        self.root.join(".claude/skills/csb/SKILL.md")
    }
    pub fn starter_dir(&self) -> PathBuf {
        self.root.join("examples/starter")
    }
}

pub fn copy_starter(paths: &Paths) -> Result<String> {
    let (from, to) = (paths.starter_dir(), paths.local_dir());
    if to.exists() {
        return Ok(format!(
            "{}: exists, the starter is not copied",
            to.display()
        ));
    }
    if !from.is_dir() {
        return Ok(format!(
            "{}: not found, {} is not created",
            from.display(),
            to.display()
        ));
    }
    let n = copy_new(&from, &to)?;
    Ok(format!(
        "{}: {n} files copied from {}. Next: set default_repo_dir in {}",
        to.display(),
        from.display(),
        to.join("config.json").display()
    ))
}

fn copy_new(from: &Path, to: &Path) -> Result<usize> {
    std::fs::create_dir_all(to)?;
    let mut n = 0;
    for e in std::fs::read_dir(from)? {
        let e = e?;
        let (src, dst) = (e.path(), to.join(e.file_name()));
        if src.is_dir() {
            n += copy_new(&src, &dst)?;
        } else if !dst.exists() {
            std::fs::copy(&src, &dst)?;
            n += 1;
        }
    }
    Ok(n)
}

/// How to detach `csb agent-run`.
#[derive(Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "kebab-case")]
pub enum Detach {
    /// One systemd user unit per agent (default).
    #[default]
    SystemdRun,
    /// Process in its own group (tests).
    Spawn,
}

/// Mode of the pawns that the admiral launches.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum PawnMode {
    Local,
    #[default]
    Cloud,
}

impl PawnMode {
    pub fn as_str(self) -> &'static str {
        match self {
            PawnMode::Local => "local",
            PawnMode::Cloud => "cloud",
        }
    }
}

impl<'de> Deserialize<'de> for PawnMode {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        match s.as_str() {
            "local" => Ok(PawnMode::Local),
            "cloud" => Ok(PawnMode::Cloud),
            _ => Err(serde::de::Error::custom(format!(
                "admiral_pawn_mode: local or cloud (got '{s}')"
            ))),
        }
    }
}

#[derive(Deserialize, Clone, Debug)]
pub struct Config {
    #[serde(default = "default_port")]
    pub port: u16,
    /// Path of the default repo, working folder of the agents.
    pub default_repo_dir: String,
    #[serde(default)]
    pub detach: Detach,
    #[serde(default)]
    pub admiral_pawn_mode: PawnMode,
    /// Thresholds of the signal registry (`csb signal due`).
    #[serde(default)]
    pub signals: SignalRules,
    /// Settings of `csb collect` (wake cap, model of the collect agent).
    #[serde(default)]
    pub collect: crate::collect::Settings,
    /// Rule of the proof after a merge (`csb outcome`): grace delay and calm days.
    #[serde(default)]
    pub outcome: crate::outcome::Rules,
    /// Variables of the assembled skills and of the templates (`{name}` → text).
    #[serde(default)]
    pub vars: BTreeMap<String, String>,
    /// Extra authors of the writes: a script or a person that is not a resident.
    #[serde(default)]
    pub authors: Vec<String>,
    /// Active hours of the tick and the interval between two wakes of an agent.
    #[serde(default)]
    pub wake: Wake,
    /// argv of the PR watch, rendered per repo with `{github}`: prints a JSON array of PRs.
    #[serde(default = "default_pr_watch")]
    pub pr_watch: Vec<String>,
    /// argv of "Ready for review" (view "PRs"), rendered with `{pr}`: the one write of csb on the
    /// forge, on a click of the operator.
    #[serde(default = "default_pr_ready")]
    pub pr_ready: Vec<String>,
    /// Limit of the PR slots (`db::slots`): an agent launches no pawn on a simple task when the
    /// open PRs of the watch and the pawns without a PR yet reach it. Absent: no limit.
    #[serde(default)]
    pub open_prs_max: Option<i64>,
    /// Reading times of the report of a cloud pawn.
    #[serde(default)]
    pub pawn_report: PawnReport,
    /// Memory limits of each agent unit (`systemd-run`).
    #[serde(default)]
    pub agent_unit: AgentUnit,
    /// Pace of the review pawns of the tick.
    #[serde(default)]
    pub review: Review,
    /// Commands that a schedule starts, as written (`jobs`): read by `Config::read` into `jobs`.
    #[serde(default, rename = "jobs")]
    jobs_raw: BTreeMap<String, serde_json::Value>,
    /// Commands that a schedule starts: name → argv and timeout. Never a shell.
    #[serde(skip)]
    pub jobs: BTreeMap<String, Job>,
}

/// Timeout of a job without `timeout_s`, in seconds.
pub const JOB_TIMEOUT_DEFAULT: u64 = 600;
/// Largest `timeout_s` of a job, in seconds.
pub const JOB_TIMEOUT_MAX: u64 = 3600;

/// A command of the operator that a schedule starts: an argv started as is (no shell, no
/// variable), stopped at its timeout.
#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
pub struct Job {
    pub argv: Vec<String>,
    pub timeout_s: u64,
}

/// True for a job name: lower case letters, digits and `-`, 64 characters at most.
pub fn job_name_ok(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// Reads the key `jobs`: each name and its object (`argv`, a non-empty list of texts; `timeout_s`,
/// 1 to 3600). The message names the job.
pub fn parse_jobs(raw: &BTreeMap<String, serde_json::Value>) -> Result<BTreeMap<String, Job>> {
    let mut out = BTreeMap::new();
    for (name, v) in raw {
        let bad = |why: &str| AppError::usage(format!("config.json, jobs.{name}: {why}"));
        if !job_name_ok(name) {
            return Err(bad(
                "invalid name: lower case letters, digits and '-', 64 characters at most",
            ));
        }
        let obj = v
            .as_object()
            .ok_or_else(|| bad("an object { \"argv\": [...], \"timeout_s\": 600 }"))?;
        if let Some(k) = obj.keys().find(|k| *k != "argv" && *k != "timeout_s") {
            return Err(bad(&format!("unknown key '{k}' (keys: argv, timeout_s)")));
        }
        let argv: Vec<String> = match obj.get("argv") {
            Some(serde_json::Value::Array(a)) => a
                .iter()
                .map(|x| x.as_str().map(str::to_string))
                .collect::<Option<Vec<_>>>()
                .ok_or_else(|| bad("argv: a list of texts"))?,
            _ => {
                return Err(bad(
                    "argv: a list of texts, started as is without a shell (got no list)",
                ))
            }
        };
        if argv.is_empty() || argv[0].trim().is_empty() {
            return Err(bad("argv: a non-empty list, the program first"));
        }
        let timeout_s = match obj.get("timeout_s") {
            None => JOB_TIMEOUT_DEFAULT,
            Some(t) => t
                .as_u64()
                .filter(|n| (1..=JOB_TIMEOUT_MAX).contains(n))
                .ok_or_else(|| bad(&format!("timeout_s: from 1 to {JOB_TIMEOUT_MAX} seconds")))?,
        };
        out.insert(name.clone(), Job { argv, timeout_s });
    }
    Ok(out)
}

/// Pace of the review pawns: minutes after the watch first read a head sha, and the cap on the
/// reviews that run at the same time.
#[derive(Deserialize, Serialize, Clone, Debug)]
#[serde(default, deny_unknown_fields)]
pub struct Review {
    pub settle_min: i64,
    pub max_running: i64,
}

impl Default for Review {
    fn default() -> Self {
        Review {
            settle_min: 5,
            max_running: 2,
        }
    }
}

impl Review {
    /// Refuses a `settle_min` outside 0 to 1440 and a `max_running` outside 1 to 20.
    pub fn check(&self) -> Result<()> {
        if !(0..=1440).contains(&self.settle_min) {
            return Err(AppError::usage(format!(
                "config.json, review.settle_min: minutes from 0 to 1440 (got {})",
                self.settle_min
            )));
        }
        if !(1..=20).contains(&self.max_running) {
            return Err(AppError::usage(format!(
                "config.json, review.max_running: a number from 1 to 20 (got {})",
                self.max_running
            )));
        }
        Ok(())
    }
}

/// Memory limits of each `csb-agent-<sid8>` unit: systemd sizes (`6G`, `512M`, `50%`) or
/// `infinity`.
#[derive(Deserialize, Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct AgentUnit {
    pub memory_high: String,
    pub memory_max: String,
}

impl Default for AgentUnit {
    fn default() -> Self {
        AgentUnit {
            memory_high: "6G".into(),
            memory_max: "8G".into(),
        }
    }
}

/// A memory size as systemd reads it, in a form that can be compared.
#[derive(Debug, PartialEq, Eq)]
enum MemorySize {
    Bytes(u64),
    Percent(u64),
    Infinity,
}

/// Parses `infinity`, a percentage from 1% to 100%, or a positive integer with an optional `K`,
/// `M`, `G` or `T` suffix (powers of 1024, as systemd reads them).
fn memory_size(v: &str) -> Option<MemorySize> {
    if v == "infinity" {
        return Some(MemorySize::Infinity);
    }
    if let Some(p) = v.strip_suffix('%') {
        let n: u64 = p
            .parse()
            .ok()
            .filter(|_| p.bytes().all(|b| b.is_ascii_digit()))?;
        return (1..=100).contains(&n).then_some(MemorySize::Percent(n));
    }
    let (digits, shift) = match v.as_bytes().last()? {
        b'K' => (&v[..v.len() - 1], 10),
        b'M' => (&v[..v.len() - 1], 20),
        b'G' => (&v[..v.len() - 1], 30),
        b'T' => (&v[..v.len() - 1], 40),
        _ => (v, 0),
    };
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let n: u64 = digits.parse().ok().filter(|n| *n > 0)?;
    n.checked_mul(1u64 << shift).map(MemorySize::Bytes)
}

impl AgentUnit {
    /// Refuses a value that is not a systemd size, and a `memory_high` above a finite
    /// `memory_max` of the same form.
    pub fn check(&self) -> Result<()> {
        let mut sizes = Vec::new();
        for (key, v) in [
            ("memory_high", &self.memory_high),
            ("memory_max", &self.memory_max),
        ] {
            sizes.push(memory_size(v).ok_or_else(|| {
                AppError::usage(format!(
                    "config.json, agent_unit.{key}: a systemd size (got '{v}'); \
                     valid forms: a number with K, M, G or T (8G), a percentage (50%) or infinity"
                ))
            })?);
        }
        let too_high = match (&sizes[0], &sizes[1]) {
            (MemorySize::Bytes(h), MemorySize::Bytes(m)) => h > m,
            (MemorySize::Percent(h), MemorySize::Percent(m)) => h > m,
            (MemorySize::Infinity, MemorySize::Bytes(_) | MemorySize::Percent(_)) => true,
            _ => false,
        };
        if too_high {
            return Err(AppError::usage(format!(
                "config.json, agent_unit.memory_high ('{}') is above agent_unit.memory_max ('{}')",
                self.memory_high, self.memory_max
            )));
        }
        Ok(())
    }
}

/// Week days of `wake.days`, in the order of `chrono::Weekday::num_days_from_monday`.
pub const DAYS: [&str; 7] = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"];

/// Active hours of the tick (`days`, `from`, `to`, local time), the interval between two wakes
/// of an agent, and the longest wait of a wake for the checks of its PR (`wake_after_checks`).
/// Without `days`, `from` and `to`, every hour is active.
#[derive(Deserialize, Serialize, Clone, Debug)]
#[serde(default, deny_unknown_fields)]
pub struct Wake {
    pub days: Option<Vec<String>>,
    pub from: Option<String>,
    pub to: Option<String>,
    pub interval_min: i64,
    #[serde(deserialize_with = "checks_wait_min")]
    pub checks_wait_min: i64,
}

/// `wake.checks_wait_min`: an integer, refused by its name otherwise.
fn checks_wait_min<'de, D: serde::Deserializer<'de>>(d: D) -> std::result::Result<i64, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    v.as_i64().ok_or_else(|| {
        serde::de::Error::custom(format!(
            "wake.checks_wait_min: a number of minutes from 1 to 1440 (got {v})"
        ))
    })
}

impl Default for Wake {
    fn default() -> Self {
        Wake {
            days: None,
            from: None,
            to: None,
            interval_min: 10,
            checks_wait_min: 45,
        }
    }
}

/// Minutes since midnight of `HH:MM`, from 00:00 to 23:59.
fn minutes_of(hhmm: &str) -> Option<u32> {
    let (h, m) = hhmm.split_once(':')?;
    if h.len() != 2 || m.len() != 2 {
        return None;
    }
    let (h, m): (u32, u32) = (h.parse().ok()?, m.parse().ok()?);
    (h < 24 && m < 60).then_some(h * 60 + m)
}

impl Wake {
    /// Refuses an unknown day, an hour outside `HH:MM`, `from` not before `to`, one of `from` and
    /// `to` alone, and `interval_min` or `checks_wait_min` outside 1 to 1440.
    pub fn check(&self) -> Result<()> {
        if let Some(d) = self
            .days
            .iter()
            .flatten()
            .find(|d| !DAYS.contains(&d.as_str()))
        {
            return Err(AppError::usage(format!(
                "config.json, wake.days: unknown day '{d}'; valid names: {}",
                DAYS.join(", ")
            )));
        }
        let mut hours = Vec::new();
        for (key, v) in [("from", &self.from), ("to", &self.to)] {
            if let Some(v) = v {
                let m = minutes_of(v).ok_or_else(|| {
                    AppError::usage(format!(
                        "config.json, wake.{key}: an hour HH:MM from 00:00 to 23:59 (got '{v}')"
                    ))
                })?;
                hours.push(m);
            }
        }
        match (&self.from, &self.to) {
            (Some(_), None) | (None, Some(_)) => {
                return Err(AppError::usage(
                    "config.json, wake.from and wake.to: give both, or neither (every hour)",
                ))
            }
            (Some(f), Some(t)) if hours[0] >= hours[1] => {
                return Err(AppError::usage(format!(
                    "config.json, wake.from must be before wake.to (got '{f}' and '{t}')"
                )))
            }
            _ => {}
        }
        if !(1..=1440).contains(&self.interval_min) {
            return Err(AppError::usage(format!(
                "config.json, wake.interval_min: from 1 to 1440 minutes (got {})",
                self.interval_min
            )));
        }
        if !(1..=1440).contains(&self.checks_wait_min) {
            return Err(AppError::usage(format!(
                "config.json, wake.checks_wait_min: from 1 to 1440 minutes (got {})",
                self.checks_wait_min
            )));
        }
        Ok(())
    }

    /// True when the tick may launch a session at this local time.
    pub fn active(&self, now: chrono::NaiveDateTime) -> bool {
        use chrono::{Datelike, Timelike};
        self.active_day(now.weekday().num_days_from_monday() as usize)
            && self.active_minute(now.hour() * 60 + now.minute())
    }

    /// True for an active day of the week, 0 for Monday.
    pub fn active_day(&self, from_monday: usize) -> bool {
        self.days
            .as_ref()
            .is_none_or(|days| days.iter().any(|d| d == DAYS[from_monday]))
    }

    /// True for an active minute of the day, `to` excluded.
    pub fn active_minute(&self, m: u32) -> bool {
        match (
            self.from.as_deref().and_then(minutes_of),
            self.to.as_deref().and_then(minutes_of),
        ) {
            (Some(f), Some(t)) => f <= m && m < t,
            _ => true,
        }
    }

    /// The active hours in words, for a refusal: "mon, tue, wed, thu, fri, from 09:00 to 19:00".
    pub fn words(&self) -> String {
        let days = match &self.days {
            Some(d) => d.join(", "),
            None => "every day".to_string(),
        };
        match (&self.from, &self.to) {
            (Some(f), Some(t)) => format!("{days}, from {f} to {t}"),
            _ => days,
        }
    }
}

/// Ages of a cloud pawn launch, in minutes, at which the tick reads its report.
#[derive(Deserialize, Serialize, Clone, Debug)]
#[serde(default, deny_unknown_fields)]
pub struct PawnReport {
    pub read_at_min: Vec<i64>,
}

impl Default for PawnReport {
    fn default() -> Self {
        PawnReport {
            read_at_min: vec![30, 90, 180, 360, 720],
        }
    }
}

impl PawnReport {
    /// Refuses an empty list, a value under 1 and a list that does not rise.
    pub fn check(&self) -> Result<()> {
        let r = &self.read_at_min;
        if r.is_empty() || r[0] < 1 || r.windows(2).any(|w| w[0] >= w[1]) {
            return Err(AppError::usage(format!(
                "config.json, pawn_report.read_at_min: a rising list of positive minutes, such as \
                 [30, 90, 180, 360, 720] (got {r:?})"
            )));
        }
        Ok(())
    }

    /// Last reading time: the tick then records a report whatever the answer.
    pub fn last(&self) -> i64 {
        self.read_at_min.last().copied().unwrap_or(720)
    }

    /// Duration of the lock of a cloud pawn: 60 minutes more than the last reading time.
    pub fn lock_ttl_min(&self) -> i64 {
        self.last() + 60
    }
}

/// Assembly settings, read alone: `csb lock` and `csb skills sync` run without `Config`.
#[derive(Deserialize, Clone, Debug, Default)]
pub struct Assembly {
    /// Variables of the assembled skills and of the templates (`{name}` → text).
    #[serde(default)]
    pub vars: BTreeMap<String, String>,
}

impl Assembly {
    /// Reads only `vars` of the config; without a file, no settings.
    pub fn load(paths: &Paths) -> Result<Assembly> {
        let path = paths.config();
        let a: Assembly = match std::fs::read_to_string(&path) {
            Ok(raw) => {
                check_keys(&raw, &path)?;
                serde_json::from_str(&raw)
                    .map_err(|e| AppError::usage(format!("invalid {}: {e}", path.display())))?
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Assembly::default(),
            Err(e) => {
                return Err(AppError::usage(format!(
                    "cannot read {}: {e}",
                    path.display()
                )))
            }
        };
        check_vars(&a.vars)?;
        Ok(a)
    }
}

/// A variable name: lowercase letters, digits and `_`, at least one character, and not a name of
/// the engine (`agents::ENGINE_VARS`, which holds `skills_dir` and `memory_dir`).
pub fn check_vars(vars: &BTreeMap<String, String>) -> Result<()> {
    for k in vars.keys() {
        let ok = !k.is_empty()
            && k.chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_');
        if !ok {
            return Err(AppError::usage(format!(
                "config.json, vars: invalid name '{k}' (lowercase letters, digits and _)"
            )));
        }
        if crate::agents::ENGINE_VARS.contains(&k.as_str()) {
            return Err(AppError::usage(format!(
                "config.json, vars.{k}: a variable of the engine, choose another name (reserved: {})",
                crate::agents::ENGINE_VARS.join(", ")
            )));
        }
    }
    Ok(())
}

/// Thresholds of the recurrence rule: a global default, an optional override per agent.
#[derive(Deserialize, Serialize, Clone, Debug)]
#[serde(default, deny_unknown_fields)]
pub struct SignalRules {
    /// Distinct days when the signal must be seen…
    pub min_days: i64,
    /// … among these last UTC days, today included.
    pub window_days: i64,
    /// Active fingerprints in the window that make a family due.
    pub family_min: i64,
    /// Days a linked task stays paused before the signal proposes to resume it (`reason: resumed`).
    pub resume_days: i64,
    pub agents: BTreeMap<String, SignalOverride>,
    /// Rules of a family and of its sub-families (`<name>` or `<name>:…`): thresholds, owner, open.
    pub families: BTreeMap<String, FamilyRule>,
    /// Grace days after a merge (`outcome.grace_days`, not a key of `signals`): a signal back after
    /// a merge counts only the days after the merge day plus these days.
    #[serde(skip)]
    pub grace_days: i64,
}

/// Rule of a family: thresholds that win over the agent and the defaults, and the authors of its
/// notes. `open`: any agent of the board and the operator note a signal of the family, recorded
/// with the agent `owner`.
#[derive(Deserialize, Serialize, Clone, Debug, Default)]
#[serde(deny_unknown_fields)]
pub struct FamilyRule {
    pub min_days: Option<i64>,
    pub window_days: Option<i64>,
    pub family_min: Option<i64>,
    /// A `notes_signals` resident: the agent of the signals of the family.
    pub owner: Option<String>,
    #[serde(default)]
    pub open: bool,
}

#[derive(Deserialize, Serialize, Clone, Debug, Default)]
#[serde(deny_unknown_fields)]
pub struct SignalOverride {
    pub min_days: Option<i64>,
    pub window_days: Option<i64>,
    pub family_min: Option<i64>,
}

/// Effective thresholds of an agent.
#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Thresholds {
    pub min_days: i64,
    pub window_days: i64,
    pub family_min: i64,
}

impl Default for SignalRules {
    fn default() -> Self {
        SignalRules {
            min_days: 3,
            window_days: 7,
            family_min: 5,
            resume_days: 7,
            agents: BTreeMap::new(),
            families: BTreeMap::new(),
            grace_days: crate::outcome::Rules::default().grace_days,
        }
    }
}

impl SignalRules {
    pub fn for_agent(&self, agent: &str) -> Thresholds {
        let o = self.agents.get(agent).cloned().unwrap_or_default();
        Thresholds {
            min_days: o.min_days.unwrap_or(self.min_days),
            window_days: o.window_days.unwrap_or(self.window_days),
            family_min: o.family_min.unwrap_or(self.family_min),
        }
    }

    /// Thresholds of a signal or a family: the rule of its family (`family_rule`), then the
    /// agent, then the defaults, field by field.
    pub fn for_signal(&self, agent: &str, family: &str) -> Thresholds {
        let t = self.for_agent(agent);
        let Some((_, f)) = self.family_rule(family) else {
            return t;
        };
        Thresholds {
            min_days: f.min_days.unwrap_or(t.min_days),
            window_days: f.window_days.unwrap_or(t.window_days),
            family_min: f.family_min.unwrap_or(t.family_min),
        }
    }

    /// The rule of a family key: the longest name equal to the key or that the key starts with,
    /// followed by `:`. None for an empty key.
    pub fn family_rule(&self, family: &str) -> Option<(&str, &FamilyRule)> {
        if family.is_empty() {
            return None;
        }
        self.families
            .iter()
            .filter(|(name, _)| {
                family == name.as_str()
                    || family
                        .strip_prefix(name.as_str())
                        .is_some_and(|rest| rest.starts_with(':'))
            })
            .max_by_key(|(name, _)| name.len())
            .map(|(name, r)| (name.as_str(), r))
    }

    /// The owner of an open family rule that covers `family`, if any.
    pub fn open_owner(&self, family: &str) -> Option<&str> {
        self.family_rule(family)
            .filter(|(_, r)| r.open)
            .and_then(|(_, r)| r.owner.as_deref())
    }

    /// The widest window of the rules, at least `floor` days.
    pub fn widest_window(&self, floor: i64) -> i64 {
        self.agents
            .keys()
            .map(|a| self.for_agent(a).window_days)
            .chain(self.families.keys().flat_map(|f| {
                std::iter::once("")
                    .chain(self.agents.keys().map(String::as_str))
                    .map(move |a| self.for_signal(a, f).window_days)
            }))
            .chain([self.window_days, floor])
            .max()
            .unwrap_or(floor)
    }

    /// Refuses an inconsistent threshold, a key of `agents` that is not a `notes_signals`
    /// resident of `registry`, and a family rule whose owner is missing (`open`) or does not note
    /// signals.
    pub fn check(&self, registry: &Residents) -> Result<()> {
        self.check_thresholds()?;
        if let Some(k) = self.agents.keys().find(|k| !registry.is_noter(k)) {
            return Err(AppError::usage(format!(
                "config.json, signals.agents.{k}: not a resident that notes signals (noters: {})",
                registry.noters().join(", ")
            )));
        }
        for (name, rule) in &self.families {
            match rule.owner.as_deref() {
                None if rule.open => {
                    return Err(AppError::usage(format!(
                        "config.json, signals.families.{name}.owner: required by open: true (a \
                         resident that notes signals: {})",
                        registry.noters().join(", ")
                    )))
                }
                Some(o) if !registry.is_noter(o) => {
                    return Err(AppError::usage(format!(
                        "config.json, signals.families.{name}.owner: '{o}' is not a resident \
                         that notes signals (noters: {})",
                        registry.noters().join(", ")
                    )))
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// Refuses an inconsistent threshold, for the default and for each agent.
    fn check_thresholds(&self) -> Result<()> {
        if !(1..=365).contains(&self.resume_days) {
            return Err(AppError::usage(format!(
                "config.json, signals: resume_days from 1 to 365 ({})",
                self.resume_days
            )));
        }
        if let Some(name) = self
            .families
            .keys()
            .find(|k| k.trim().is_empty() || k.chars().any(char::is_whitespace))
        {
            return Err(AppError::usage(format!(
                "config.json, signals.families: invalid family name '{name}' (a family key, \
                 without spaces)"
            )));
        }
        let agents = std::iter::once("").chain(self.agents.keys().map(String::as_str));
        let mut all: Vec<(String, Thresholds)> = agents
            .clone()
            .map(|a| {
                let who = if a.is_empty() { "default" } else { a };
                (who.to_string(), self.for_agent(a))
            })
            .collect();
        for f in self.families.keys() {
            for a in agents.clone() {
                all.push((format!("families.{f}"), self.for_signal(a, f)));
            }
        }
        for (who, t) in all {
            if !(1..=60).contains(&t.window_days)
                || !(1..=t.window_days).contains(&t.min_days)
                || t.family_min < 2
            {
                return Err(AppError::usage(format!(
                    "config.json, signals ({who}): window_days from 1 to 60, min_days from 1 to \
                     window_days, family_min 2 or more ({t:?})"
                )));
            }
        }
        Ok(())
    }

    /// Reads only the `signals` key of `config.json`, and the grace days of `outcome`; without a
    /// file, the defaults.
    pub fn load(paths: &Paths) -> Result<SignalRules> {
        #[derive(Deserialize, Default)]
        struct Only {
            #[serde(default)]
            signals: SignalRules,
            #[serde(default)]
            outcome: crate::outcome::Rules,
        }
        let path = paths.config();
        let rules = match std::fs::read_to_string(&path) {
            Ok(raw) => {
                let only = serde_json::from_str::<Only>(&raw)
                    .map_err(|e| AppError::usage(format!("invalid {}: {e}", path.display())))?;
                SignalRules {
                    grace_days: only.outcome.grace_days,
                    ..only.signals
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => SignalRules::default(),
            Err(e) => {
                return Err(AppError::usage(format!(
                    "cannot read {}: {e}",
                    path.display()
                )))
            }
        };
        rules.check(crate::residents::get())?;
        Ok(rules)
    }
}

/// Optional backup (`csb backup run`): a command run without a shell on the dump.
#[derive(Deserialize, Serialize, Clone, Debug)]
#[serde(default, deny_unknown_fields)]
pub struct BackupConfig {
    /// argv of the command; `{file}` becomes the absolute path of the dump. Absent: no backup.
    pub command: Option<Vec<String>>,
    /// Timeout of the command, in seconds.
    pub timeout_s: u64,
}

impl Default for BackupConfig {
    fn default() -> Self {
        BackupConfig {
            command: None,
            timeout_s: 300,
        }
    }
}

impl BackupConfig {
    /// Refuses an empty command and a timeout outside 1 to 3600 s.
    pub fn check(&self) -> Result<()> {
        if self.command.as_ref().is_some_and(|c| c.is_empty()) {
            return Err(AppError::usage(
                "config.json, backup.command: empty list (remove the key to back up nothing)",
            ));
        }
        if !(1..=3600).contains(&self.timeout_s) {
            return Err(AppError::usage(format!(
                "config.json, backup.timeout_s from 1 to 3600 ({})",
                self.timeout_s
            )));
        }
        Ok(())
    }

    /// Reads only the `backup` key of the config; without a file or key, no backup.
    pub fn load(paths: &Paths) -> Result<BackupConfig> {
        #[derive(Deserialize, Default)]
        struct Only {
            #[serde(default)]
            backup: BackupConfig,
        }
        let path = paths.config();
        let cfg = match std::fs::read_to_string(&path) {
            Ok(raw) => {
                serde_json::from_str::<Only>(&raw)
                    .map_err(|e| AppError::usage(format!("invalid {}: {e}", path.display())))?
                    .backup
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => BackupConfig::default(),
            Err(e) => {
                return Err(AppError::usage(format!(
                    "cannot read {}: {e}",
                    path.display()
                )))
            }
        };
        cfg.check()?;
        Ok(cfg)
    }
}

fn default_port() -> u16 {
    8737
}
/// GraphQL query of the default PR watch: the PRs of the search `$open` with the fields of the output
/// contract (`docs/ARCHITECTURE.md`, PR watch), and the last 100 of the search `$closed` with the few
/// fields that tell the end of a PR. The forge cuts a query that reads 100 PRs in full. The rollup of the head commit comes with the
/// counts of its check runs and of its status contexts by state.
pub const PR_WATCH_QUERY: &str = "query($open:String!,$closed:String!){\
    open:search(query:$open,type:ISSUE,first:100){nodes{\
    ... on PullRequest{url title state isDraft headRefName headRefOid mergeable mergedAt \
    comments(last:100){totalCount nodes{viewerDidAuthor}} \
    reviews(last:100){totalCount nodes{viewerDidAuthor}} \
    latestOpinionatedReviews(first:100){nodes{state author{__typename}}} \
    reviewThreads(first:100){totalCount nodes{isResolved comments{totalCount}}} \
    commits(last:1){nodes{commit{statusCheckRollup{state contexts{\
    checkRunCountsByState{state count} statusContextCountsByState{state count}}} \
    checkSuites(first:100){nodes{conclusion workflowRun{runNumber workflow{name}}}}}}}}}} \
    closed:search(query:$closed,type:ISSUE,first:100){nodes{\
    ... on PullRequest{url title state isDraft headRefName headRefOid mergedAt}}}}";

/// Filter of the default PR watch: one JSON array with the field names of csb, not those of `gh`.
/// `checks` is `PENDING` while a check run is queued, in progress, waiting or pending, or a status
/// context is pending, even when another check already failed; else the rollup of the forge. A
/// status context `EXPECTED` (a required check that never started) does not count as running.
/// A rollup that fails only for cancelled runs is `SUCCESS` when a newer run of the same workflow
/// replaced each of them: the forge keeps the cancelled run in the rollup of the commit. The number
/// of the run gives the order: two runs of one push can have the same date. `review` is
/// the last opinion of each person; the opinion of a bot does not count. `comments` and `reviews`
/// leave out the ones of the account that runs `gh`: the agents write with it, and the reply of an
/// agent in a thread counts as a review for the forge.
/// An ended PR (`closed`) carries its light fields only, and neutral values for the others. The index
/// of the forge can be late: an open PR of `closed` is dropped, and a PR of both lists comes once.
/// It runs under the `jq` of `gh` (gojq) and under `jq`: no builtin that one of them lacks.
pub const PR_WATCH_JQ: &str = "def others: .totalCount - ([(.nodes // [])[] | \
    select(.viewerDidAuthor)] | length); [(.data.open.nodes[] | select(.url != null) | \
    (.commits.nodes[0].commit) as $c | $c.statusCheckRollup as $r | \
    [($r.contexts.checkRunCountsByState // [])[], ($r.contexts.statusContextCountsByState // [])[] \
      | select(.count > 0) | .state] as $s | \
    [($c.checkSuites.nodes // [])[] | {w: .workflowRun.workflow.name, n: .workflowRun.runNumber, \
      off: (.conclusion == \"CANCELLED\")}] as $runs | \
    [$runs[] | select(.off)] as $off | \
    [.latestOpinionatedReviews.nodes[] | select(.author.__typename != \"Bot\") | .state] as $o | \
    {url, title, state, \
    draft: .isDraft, branch: .headRefName, sha: .headRefOid, mergeable, merged_at: .mergedAt, \
    checks: (if $r == null then \"NONE\" \
      elif any($s[]; . == \"QUEUED\" or . == \"IN_PROGRESS\" or . == \"WAITING\" \
        or . == \"PENDING\") then \"PENDING\" \
      elif $r.state == \"FAILURE\" and any($s[]; . == \"CANCELLED\") \
        and all($s[]; . == \"CANCELLED\" or . == \"SUCCESS\" or . == \"SKIPPED\" \
          or . == \"NEUTRAL\") \
        and ($off | length) > 0 \
        and all($off[]; . as $x | $x.w != null and any($runs[]; \
          .w == $x.w and .n > $x.n and (.off | not))) then \"SUCCESS\" \
      else ($r.state // \"NONE\") end), \
    comments: (.comments | others), reviews: (.reviews | others), \
    review: (if any($o[]; . == \"CHANGES_REQUESTED\") then \"CHANGES_REQUESTED\" \
      elif any($o[]; . == \"APPROVED\") then \"APPROVED\" else \"NONE\" end), \
    threads: .reviewThreads.totalCount, \
    thread_comments: ([.reviewThreads.nodes[].comments.totalCount] | add // 0), \
    open_threads: ([.reviewThreads.nodes[] | select(.isResolved | not)] | length)}), \
    (.data.closed.nodes[] | select(.url != null and .state != \"OPEN\") | {url, title, state, \
    draft: .isDraft, branch: .headRefName, sha: .headRefOid, mergeable: \"UNKNOWN\", \
    merged_at: .mergedAt, checks: \"NONE\", comments: 0, reviews: 0, review: \"NONE\", threads: 0, \
    thread_comments: 0, open_threads: 0})] | unique_by(.url)";

pub fn default_pr_watch() -> Vec<String> {
    vec![
        "gh".into(),
        "api".into(),
        "graphql".into(),
        "-f".into(),
        "open=repo:{github} is:pr is:open author:@me sort:updated-desc".into(),
        "-f".into(),
        "closed=repo:{github} is:pr is:closed author:@me sort:updated-desc".into(),
        "-f".into(),
        format!("query={PR_WATCH_QUERY}"),
        "--jq".into(),
        PR_WATCH_JQ.into(),
    ]
}

pub fn default_pr_ready() -> Vec<String> {
    ["gh", "pr", "ready", "{pr}"].map(String::from).to_vec()
}

/// Key of `config.json` that stays accepted and is never read: the PR slots count the open PRs of
/// the PR watch (`csb check` warns).
pub const OLD_KEY: &str = "open_prs";

/// Top-level keys of `config.json`. Any other key is refused (code 2).
const KEYS: [&str; 20] = [
    "port",
    "default_repo_dir",
    "repos",
    "detach",
    "admiral_pawn_mode",
    "open_prs",
    "signals",
    "collect",
    "outcome",
    "vars",
    "backup",
    "authors",
    "wake",
    "pr_watch",
    "pr_ready",
    "open_prs_max",
    "pawn_report",
    "agent_unit",
    "review",
    "jobs",
];

/// Refuses an unknown top-level key, with its name.
pub fn check_keys(raw: &str, path: &Path) -> Result<()> {
    let Ok(serde_json::Value::Object(map)) = serde_json::from_str::<serde_json::Value>(raw) else {
        return Ok(());
    };
    if let Some(key) = map.keys().find(|k| !KEYS.contains(&k.as_str())) {
        return Err(AppError::usage(format!(
            "{}: unknown key '{key}' (known keys: {})",
            path.display(),
            KEYS.join(", ")
        )));
    }
    Ok(())
}

impl Config {
    /// Reads and checks the config against the installed registry of the residents.
    pub fn load(paths: &Paths) -> Result<Config> {
        let cfg = Config::read(paths)?;
        cfg.check_registry(crate::residents::get())?;
        Ok(cfg)
    }

    /// Reads and checks the config, without the values that need the registry of the residents.
    pub fn read(paths: &Paths) -> Result<Config> {
        let path = paths.config();
        let raw = std::fs::read_to_string(&path)
            .map_err(|e| AppError::usage(format!("cannot read {}: {e}", path.display())))?;
        check_keys(&raw, &path)?;
        let mut cfg: Config = serde_json::from_str(&raw)
            .map_err(|e| AppError::usage(format!("invalid {}: {e}", path.display())))?;
        cfg.signals.grace_days = cfg.outcome.grace_days;
        cfg.signals.check_thresholds()?;
        cfg.collect.check()?;
        cfg.outcome.check()?;
        check_vars(&cfg.vars)?;
        check_authors(&cfg.authors)?;
        cfg.check_wake()?;
        cfg.check_pr_ready()?;
        cfg.agent_unit.check()?;
        cfg.review.check()?;
        cfg.jobs = parse_jobs(&cfg.jobs_raw)?;
        Ok(cfg)
    }

    /// `pr_ready`: a program, then `{pr}` in its arguments.
    pub fn check_pr_ready(&self) -> Result<()> {
        if self.pr_ready.iter().skip(1).any(|a| a.contains("{pr}")) {
            return Ok(());
        }
        Err(AppError::usage(
            "config.json, pr_ready: a program, then arguments that contain {pr}, the URL of the PR \
             (remove the key for the default: gh pr ready {pr})",
        ))
    }

    /// The keys of the tick: `wake`, `pr_watch`, `open_prs_max` and `pawn_report`.
    pub fn check_wake(&self) -> Result<()> {
        self.wake.check()?;
        if self.pr_watch.is_empty() {
            return Err(AppError::usage(
                "config.json, pr_watch: empty list (remove the key for the default gh query)",
            ));
        }
        if let Some(n) = self.open_prs_max {
            if n < 1 {
                return Err(AppError::usage(format!(
                    "config.json, open_prs_max: a positive integer (got {n}); remove the key for no limit"
                )));
            }
        }
        self.pawn_report.check()
    }

    /// The values of the config that need the registry of the residents.
    pub fn check_registry(&self, registry: &Residents) -> Result<()> {
        self.signals.check(registry)?;
        check_authors_registry(&self.authors, registry)
    }
}

/// Reads only the `authors` key of the config and checks it against the installed registry;
/// without a file or key, no name.
pub fn load_authors(paths: &Paths) -> Result<Vec<String>> {
    #[derive(Deserialize, Default)]
    struct Only {
        #[serde(default)]
        authors: Vec<String>,
    }
    let path = paths.config();
    let authors = match std::fs::read_to_string(&path) {
        Ok(raw) => {
            serde_json::from_str::<Only>(&raw)
                .map_err(|e| AppError::usage(format!("invalid {}: {e}", path.display())))?
                .authors
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(e) => {
            return Err(AppError::usage(format!(
                "cannot read {}: {e}",
                path.display()
            )))
        }
    };
    check_authors(&authors)?;
    check_authors_registry(&authors, crate::residents::get())?;
    Ok(authors)
}

/// Each name of `authors` follows the rule of a resident id, is not a name of the engine nor the
/// agent of a launch, and comes once.
pub fn check_authors(authors: &[String]) -> Result<()> {
    for (i, a) in authors.iter().enumerate() {
        let bad = |why: &str| AppError::usage(format!("config.json, authors: '{a}' {why}"));
        crate::db::check_agent(a).map_err(|_| {
            bad("is not a valid name (lower case, digits, '-', a letter first, 64 at most)")
        })?;
        if crate::residents::RESERVED.contains(&a.as_str()) {
            return Err(bad("is a name of the engine: remove it"));
        }
        if crate::residents::is_launch_agent(a) {
            return Err(bad(
                "has the form of the agent of a launch (<launch type>-<n>): remove it",
            ));
        }
        if authors[..i].contains(a) {
            return Err(bad("comes twice"));
        }
    }
    Ok(())
}

/// No name of `authors` is a resident id or routine of `registry`: the registry already names it.
pub fn check_authors_registry(authors: &[String], registry: &Residents) -> Result<()> {
    let known = registry.pass_agents();
    match authors.iter().find(|a| known.contains(&a.as_str())) {
        Some(a) => Err(AppError::usage(format!(
            "config.json, authors: '{a}' is a resident id or routine of the registry: remove it from authors"
        ))),
        None => Ok(()),
    }
}

/// Replaces a leading `~/` with the home folder.
pub fn expand_home(p: &str) -> PathBuf {
    match (p.strip_prefix("~/"), std::env::var_os("HOME")) {
        (Some(rest), Some(home)) => PathBuf::from(home).join(rest),
        _ => PathBuf::from(p),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Change `schedules`, spec `schedules`, "Argv that is a text", and a valid job.
    #[test]
    fn jobs_name_their_argv_and_their_timeout() {
        let raw = |v: serde_json::Value| -> BTreeMap<String, serde_json::Value> {
            serde_json::from_value(v).unwrap()
        };
        let jobs = parse_jobs(&raw(serde_json::json!({
            "sweep": { "argv": ["/home/op/bin/sweep", "--all"] },
            "report-2": { "argv": ["report"], "timeout_s": 3600 },
        })))
        .unwrap();
        assert_eq!(
            jobs["sweep"],
            Job {
                argv: vec!["/home/op/bin/sweep".into(), "--all".into()],
                timeout_s: 600
            }
        );
        assert_eq!(jobs["report-2"].timeout_s, 3600);
        for (bad, word) in [
            (
                serde_json::json!({ "sweep": { "argv": "rm -rf x" } }),
                "argv",
            ),
            (serde_json::json!({ "sweep": { "argv": [] } }), "non-empty"),
            (
                serde_json::json!({ "sweep": { "argv": ["x", 1] } }),
                "texts",
            ),
            (
                serde_json::json!({ "sweep": { "argv": ["x"], "timeout_s": 0 } }),
                "timeout_s",
            ),
            (
                serde_json::json!({ "sweep": { "argv": ["x"], "timeout_s": 3601 } }),
                "timeout_s",
            ),
            (
                serde_json::json!({ "sweep": { "argv": ["x"], "shell": true } }),
                "'shell'",
            ),
            (serde_json::json!({ "sweep": "x" }), "an object"),
            (
                serde_json::json!({ "Sweep": { "argv": ["x"] } }),
                "invalid name",
            ),
        ] {
            let e = parse_jobs(&raw(bad.clone())).unwrap_err();
            assert_eq!(e.code, crate::EXIT_USAGE);
            assert!(
                e.message.contains("jobs.") && e.message.contains(word),
                "{bad}: {}",
                e.message
            );
        }
        let e =
            parse_jobs(&raw(serde_json::json!({ "sweep": { "argv": "rm -rf x" } }))).unwrap_err();
        assert!(e.message.contains("jobs.sweep"), "{}", e.message);
    }

    #[test]
    fn unknown_keys_are_refused_by_name() {
        let dir = std::env::temp_dir().join(format!("csb-keys-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let p = Paths::new(Some(dir.clone()));
        for key in ["bogus", "cwd", "claude", "local", "team"] {
            let cfg = serde_json::json!({ "default_repo_dir": "/x", key: ["v"] }).to_string();
            std::fs::write(dir.join("config.json"), &cfg).unwrap();
            for err in [
                Config::load(&p).unwrap_err(),
                Assembly::load(&p).unwrap_err(),
            ] {
                assert_eq!(err.code, 2, "{key}");
                assert!(
                    err.message.contains(&format!("unknown key '{key}'")),
                    "{}",
                    err.message
                );
            }
        }
        std::fs::write(dir.join("config.json"), r#"{"default_repo_dir": "/x"}"#).unwrap();
        assert!(Config::load(&p).is_ok());
        assert!(Assembly::load(&p).is_ok());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Spec `config-check` "Old key": `open_prs` loads, of any shape, and nothing reads it.
    #[test]
    fn open_prs_is_accepted_and_not_read() {
        let c = wake_cfg(serde_json::json!({"open_prs": ["no-such-command"]})).unwrap();
        assert_eq!(c.open_prs_max, None);
        assert!(wake_cfg(serde_json::json!({"open_prs": 3})).is_ok());
    }

    fn wake_cfg(extra: serde_json::Value) -> Result<Config> {
        let dir = std::env::temp_dir().join(format!(
            "csb-wake-cfg-{}-{}",
            std::process::id(),
            WAKE_N.fetch_add(1, std::sync::atomic::Ordering::SeqCst)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut cfg = serde_json::json!({ "default_repo_dir": "/x" });
        for (k, v) in extra.as_object().unwrap() {
            cfg[k] = v.clone();
        }
        std::fs::write(dir.join("config.json"), cfg.to_string()).unwrap();
        let out = Config::read(&Paths::new(Some(dir.clone())));
        std::fs::remove_dir_all(&dir).unwrap();
        out
    }

    static WAKE_N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

    /// Spec `wake-events`, "Invalid hours"; spec `config-check`, "Unknown day" (the message),
    /// "Value out of range" of `wake.checks_wait_min`.
    #[test]
    fn wake_keys_are_refused_at_load_when_invalid() {
        let c = wake_cfg(serde_json::json!({})).unwrap();
        assert_eq!((c.wake.interval_min, c.wake.checks_wait_min), (10, 45));
        assert_eq!(c.open_prs_max, None, "no limit without the key");
        assert_eq!(c.pawn_report.read_at_min, [30, 90, 180, 360, 720]);
        assert_eq!(c.pawn_report.lock_ttl_min(), 780);
        assert_eq!((c.review.settle_min, c.review.max_running), (5, 2));
        for (extra, cited) in [
            (
                serde_json::json!({"review": {"settle_min": -1}}),
                "review.settle_min",
            ),
            (
                serde_json::json!({"review": {"settle_min": 1441}}),
                "review.settle_min",
            ),
            (
                serde_json::json!({"review": {"max_running": 0}}),
                "review.max_running",
            ),
            (
                serde_json::json!({"review": {"max_running": 21}}),
                "review.max_running",
            ),
            (serde_json::json!({"review": {"cap": 3}}), "cap"),
            (
                serde_json::json!({"wake": {"from": "25:00", "to": "19:00"}}),
                "wake.from",
            ),
            (
                serde_json::json!({"wake": {"from": "09:00", "to": "9:00"}}),
                "wake.to",
            ),
            (
                serde_json::json!({"wake": {"from": "19:00", "to": "09:00"}}),
                "wake.from",
            ),
            (serde_json::json!({"wake": {"from": "09:00"}}), "wake.to"),
            (
                serde_json::json!({"wake": {"days": ["mon", "funday"]}}),
                "wake.days",
            ),
            (
                serde_json::json!({"wake": {"interval_min": 0}}),
                "wake.interval_min",
            ),
            (
                serde_json::json!({"wake": {"interval_min": 1441}}),
                "wake.interval_min",
            ),
            (
                serde_json::json!({"wake": {"checks_wait_min": 0}}),
                "wake.checks_wait_min",
            ),
            (
                serde_json::json!({"wake": {"checks_wait_min": 1441}}),
                "wake.checks_wait_min",
            ),
            (
                serde_json::json!({"wake": {"checks_wait_min": "45"}}),
                "checks_wait_min",
            ),
            (serde_json::json!({"wake": {"hours": 3}}), "hours"),
            (serde_json::json!({"pr_watch": []}), "pr_watch"),
            (serde_json::json!({"open_prs_max": 0}), "open_prs_max"),
            (serde_json::json!({"open_prs_max": "15"}), "expected i64"),
            (
                serde_json::json!({"pawn_report": {"read_at_min": [30, 30]}}),
                "read_at_min",
            ),
            (
                serde_json::json!({"pawn_report": {"read_at_min": []}}),
                "read_at_min",
            ),
            (
                serde_json::json!({"pawn_report": {"read_at_min": [0, 30]}}),
                "read_at_min",
            ),
        ] {
            let err = wake_cfg(extra.clone()).unwrap_err();
            assert_eq!(err.code, 2, "{extra}");
            assert!(err.message.contains(cited), "{extra}: {}", err.message);
        }
        let err = wake_cfg(serde_json::json!({"wake": {"days": ["funday"]}})).unwrap_err();
        assert!(
            err.message.contains("mon, tue, wed, thu, fri, sat, sun"),
            "{}",
            err.message
        );
        let c = wake_cfg(
            serde_json::json!({"open_prs_max": 15, "wake": {"days": ["mon"],
            "from": "09:00", "to": "19:00", "interval_min": 30}}),
        )
        .unwrap();
        assert_eq!((c.open_prs_max, c.wake.interval_min), (Some(15), 30));
    }

    /// Spec `config-check`, "Agent unit limits checked"; spec `agent-launch`, "Default limits".
    #[test]
    fn agent_unit_limits_are_checked_at_load() {
        let c = wake_cfg(serde_json::json!({})).unwrap();
        assert_eq!(
            (
                c.agent_unit.memory_high.as_str(),
                c.agent_unit.memory_max.as_str()
            ),
            ("6G", "8G")
        );
        for ok in [
            serde_json::json!({"agent_unit": {"memory_max": "infinity"}}),
            serde_json::json!({"agent_unit": {"memory_high": "512M", "memory_max": "1G"}}),
            serde_json::json!({"agent_unit": {"memory_high": "40%", "memory_max": "50%"}}),
            serde_json::json!({"agent_unit": {"memory_high": "60%", "memory_max": "8G"}}),
            serde_json::json!({"agent_unit": {"memory_high": "infinity", "memory_max": "infinity"}}),
        ] {
            assert!(wake_cfg(ok.clone()).is_ok(), "{ok}");
        }
        for (extra, cited) in [
            (
                serde_json::json!({"agent_unit": {"memory_max": "8 gigs"}}),
                "agent_unit.memory_max",
            ),
            (
                serde_json::json!({"agent_unit": {"memory_high": "0"}}),
                "agent_unit.memory_high",
            ),
            (
                serde_json::json!({"agent_unit": {"memory_high": "101%"}}),
                "agent_unit.memory_high",
            ),
            (
                serde_json::json!({"agent_unit": {"memory_high": "10G", "memory_max": "8G"}}),
                "agent_unit.memory_max",
            ),
            (
                serde_json::json!({"agent_unit": {"memory_high": "infinity"}}),
                "agent_unit.memory_max",
            ),
            (serde_json::json!({"agent_unit": {"cpu": "1"}}), "cpu"),
        ] {
            let err = wake_cfg(extra.clone()).unwrap_err();
            assert_eq!(err.code, 2, "{extra}");
            assert!(err.message.contains(cited), "{extra}: {}", err.message);
        }
        let err =
            wake_cfg(serde_json::json!({"agent_unit": {"memory_max": "8 gigs"}})).unwrap_err();
        assert!(err.message.contains("valid forms"), "{}", err.message);
    }

    #[test]
    fn active_hours_in_local_time() {
        let at = |d: &str| chrono::NaiveDateTime::parse_from_str(d, "%Y-%m-%d %H:%M").unwrap();
        let w = Wake {
            days: Some(DAYS[..5].iter().map(|d| d.to_string()).collect()),
            from: Some("09:00".into()),
            to: Some("19:00".into()),
            interval_min: 10,
            checks_wait_min: 45,
        };
        // 2026-12-07 is a Monday.
        assert!(w.active(at("2026-12-07 09:00")));
        assert!(w.active(at("2026-12-07 18:59")));
        assert!(!w.active(at("2026-12-07 19:00")));
        assert!(!w.active(at("2026-12-07 23:02")));
        assert!(!w.active(at("2026-12-12 10:00")), "Saturday");
        assert!(Wake::default().active(at("2026-12-12 03:00")), "every hour");
    }

    // spec: config-check / Command of "Ready for review" checked / Key absent
    #[test]
    fn pr_ready_default_marks_the_pr_with_gh() {
        let c = wake_cfg(serde_json::json!({})).unwrap();
        let url = "https://github.com/acme/app/pull/7";
        let values = [("pr", url.to_string())].into_iter().collect();
        assert_eq!(
            crate::collect::render_argv(&c.pr_ready, &values),
            ["gh", "pr", "ready", url]
        );
    }

    #[test]
    fn pr_ready_needs_a_program_and_the_pr() {
        for bad in [
            serde_json::json!([]),
            serde_json::json!(["gh", "pr", "ready"]),
            serde_json::json!(["{pr}"]),
        ] {
            let e = wake_cfg(serde_json::json!({ "pr_ready": bad })).unwrap_err();
            assert_eq!(e.code, crate::EXIT_USAGE);
            assert!(
                e.message.contains("pr_ready") && e.message.contains("{pr}"),
                "{}",
                e.message
            );
        }
    }

    /// Spec `pr-watch`, "Default".
    #[test]
    fn pr_watch_default_is_one_gh_graphql_query_per_repo() {
        let c = wake_cfg(serde_json::json!({})).unwrap();
        assert_eq!(&c.pr_watch[..3], ["gh", "api", "graphql"]);
        assert!(
            !c.pr_watch.iter().any(|a| a.contains("mutation")),
            "read only"
        );
        let jq = c.pr_watch.last().unwrap();
        for field in [
            "url",
            "title",
            "state",
            "draft",
            "branch",
            "sha",
            "mergeable",
            "merged_at",
            "checks",
            "comments",
            "reviews",
            "review",
            "threads",
            "thread_comments",
            "open_threads",
        ] {
            assert!(jq.contains(field), "{field}");
        }
    }

    // spec: pr-watch / Watch command / Default
    // spec: pr-watch / Light reading of the ended PRs / Open PR left aside
    #[test]
    fn pr_watch_default_reads_the_open_prs_apart_from_the_closed_ones() {
        // The two searches are the only blocks at the first level of a query whose braces match.
        let mut depth = 0;
        let mut top = Vec::new();
        for (i, ch) in PR_WATCH_QUERY.char_indices() {
            match ch {
                '{' => {
                    depth += 1;
                    if depth == 2 {
                        let name = PR_WATCH_QUERY[..i].rsplit([' ', '{']).next().unwrap();
                        top.push(name.split(':').next().unwrap());
                    }
                }
                '}' => depth -= 1,
                _ => {}
            }
        }
        assert_eq!((depth, top), (0, vec!["open", "closed"]), "braces");
        let c = wake_cfg(serde_json::json!({})).unwrap();
        let arg = |start: &str| c.pr_watch.iter().find(|a| a.starts_with(start)).unwrap();
        for (list, is) in [("open=", " is:open"), ("closed=", " is:closed")] {
            let search = arg(list);
            assert!(search.contains("repo:{github}") && search.contains("author:@me"));
            assert!(search.contains(is), "{search}");
        }
        let (_, closed) = PR_WATCH_QUERY.split_once("closed:search").unwrap();
        for heavy in [
            "commits",
            "reviewThreads",
            "comments",
            "latestOpinionatedReviews",
        ] {
            assert!(!closed.contains(heavy), "{heavy} of a closed PR");
            assert!(PR_WATCH_QUERY.contains(heavy), "{heavy} of an open PR");
        }
    }

    /// One PR of a recorded answer of the forge to `PR_WATCH_QUERY`: the rollup state and the
    /// counts of its check runs and status contexts by state (the forge lists every state).
    fn recorded_pr(n: u32, rollup: &str, runs: &[(&str, u32)], statuses: &[(&str, u32)]) -> String {
        let counts = |all: &[&str], given: &[(&str, u32)]| -> serde_json::Value {
            all.iter()
                .map(|s| {
                    let count = given.iter().find(|g| g.0 == *s).map_or(0, |g| g.1);
                    serde_json::json!({ "state": s, "count": count })
                })
                .collect()
        };
        let runs = counts(
            &[
                "ACTION_REQUIRED",
                "CANCELLED",
                "COMPLETED",
                "FAILURE",
                "IN_PROGRESS",
                "NEUTRAL",
                "PENDING",
                "QUEUED",
                "SKIPPED",
                "STALE",
                "STARTUP_FAILURE",
                "SUCCESS",
                "TIMED_OUT",
                "WAITING",
            ],
            runs,
        );
        let statuses = counts(
            &["EXPECTED", "ERROR", "FAILURE", "PENDING", "SUCCESS"],
            statuses,
        );
        serde_json::json!({
            "url": format!("https://github.com/acme/app/pull/{n}"), "title": "fix: x", "state": "OPEN",
            "isDraft": false, "headRefName": format!("fix/x-t{n}"), "headRefOid": "abc1234",
            "mergeable": "MERGEABLE", "mergedAt": null, "comments": { "totalCount": 1 },
            "reviews": { "totalCount": 0 },
            "latestOpinionatedReviews": { "nodes": [] },
            "reviewThreads": { "totalCount": 0, "nodes": [] },
            "commits": { "nodes": [{ "commit": { "statusCheckRollup": {
                "state": rollup,
                "contexts": { "checkRunCountsByState": runs,
                              "statusContextCountsByState": statuses } } } }] }
        })
        .to_string()
    }

    /// These nodes as the PRs 1, 2, 3...: the filter gives each PR once, in the order of its URL.
    fn numbered(nodes: &[String]) -> Vec<String> {
        let number = |(i, n): (usize, &String)| {
            let mut v: serde_json::Value = serde_json::from_str(n).unwrap();
            v["url"] = format!("https://github.com/acme/app/pull/{}", i + 1).into();
            v.to_string()
        };
        nodes.iter().enumerate().map(number).collect()
    }

    /// `PR_WATCH_JQ` run by `jq` on these open PRs, then read by the watch.
    fn filtered(nodes: &[String]) -> Vec<crate::watch::Read> {
        filtered_lists(nodes, &[])
    }

    /// The same with the two lists of the answer. The forge gives `{}` for a node that is not a PR.
    fn filtered_lists(open: &[String], closed: &[String]) -> Vec<crate::watch::Read> {
        let list = |nodes: &[String]| {
            let nodes: String = nodes.iter().map(|n| format!("{n},")).collect();
            format!(r#"{{"nodes": [{nodes}{{}}]}}"#)
        };
        let answer = format!(
            r#"{{"data": {{"open": {}, "closed": {}}}}}"#,
            list(open),
            list(closed)
        );
        let mut child = std::process::Command::new("jq")
            .args(["-c", PR_WATCH_JQ])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .expect("the jq binary runs this test");
        use std::io::Write;
        child
            .stdin
            .take()
            .unwrap()
            .write_all(answer.as_bytes())
            .unwrap();
        let out = child.wait_with_output().unwrap();
        assert!(out.status.success(), "{out:?}");
        crate::watch::parse(&out.stdout).unwrap()
    }

    /// Spec `pr-watch`, "Replaced check": a cancelled run counts as a failure unless a newer run of
    /// the same workflow replaced it. The forge can create both runs in the same second.
    #[test]
    fn pr_watch_filter_drops_the_replaced_checks() {
        let pr = |runs: &[(&str, u32)], suites: &[(&str, u32, Option<&str>)]| -> String {
            let raw = recorded_pr(1, "FAILURE", runs, &[]);
            let mut v: serde_json::Value = serde_json::from_str(&raw).unwrap();
            v["commits"]["nodes"][0]["commit"]["checkSuites"]["nodes"] = suites
                .iter()
                .map(|(name, number, conclusion)| {
                    let run = match *name {
                        "" => serde_json::Value::Null,
                        n => serde_json::json!({ "runNumber": number, "workflow": { "name": n } }),
                    };
                    serde_json::json!({ "createdAt": "2026-12-22T17:37:04Z",
                                        "conclusion": conclusion, "workflowRun": run })
                })
                .collect();
            v.to_string()
        };
        let one = [("CANCELLED", 1), ("SUCCESS", 8), ("SKIPPED", 1)];
        let (ok, off) = (Some("SUCCESS"), Some("CANCELLED"));
        let nodes = [
            // The title check restarted.
            pr(&one, &[("title", 4, off), ("title", 10, ok), ("ci", 4, ok)]),
            // The only run of the tests cancelled by hand, then the last of two runs.
            pr(&one, &[("title", 10, ok), ("ci", 4, off)]),
            pr(&one, &[("ci", 4, ok), ("ci", 10, off)]),
            // One replaced, one not.
            pr(
                &one,
                &[("title", 4, off), ("title", 10, ok), ("ci", 4, off)],
            ),
            // Replaced, but another check failed; then a new run still at work.
            pr(
                &[("CANCELLED", 1), ("FAILURE", 1)],
                &[("title", 4, off), ("title", 10, ok)],
            ),
            pr(
                &[("CANCELLED", 1), ("IN_PROGRESS", 1)],
                &[("title", 4, off), ("title", 10, None)],
            ),
            // A suite outside a workflow: nothing says that it was replaced.
            pr(&one, &[("", 4, off), ("", 10, ok)]),
        ];
        let reads = filtered(&numbered(&nodes));
        let checks: Vec<&str> = reads.iter().map(|r| r.checks.as_str()).collect();
        assert_eq!(
            checks,
            ["SUCCESS", "FAILURE", "FAILURE", "FAILURE", "FAILURE", "PENDING", "FAILURE"]
        );
    }

    /// A node of the list `closed`.
    fn light_pr(n: u32, state: &str) -> String {
        serde_json::json!({
            "url": format!("https://github.com/acme/app/pull/{n}"), "title": "fix: x", "state": state,
            "isDraft": false, "headRefName": format!("fix/x-t{n}"), "headRefOid": "abc1234",
            "mergedAt": (state == "MERGED").then_some("2026-12-31T10:00:00Z")
        })
        .to_string()
    }

    // spec: pr-watch / Light reading of the ended PRs / Merged PR
    // spec: pr-watch / Light reading of the ended PRs / PR in both lists
    // spec: pr-watch / Light reading of the ended PRs / PR reopened a moment ago
    #[test]
    fn pr_watch_filter_reads_the_ended_prs_light() {
        let open = |n| recorded_pr(n, "SUCCESS", &[("SUCCESS", 1)], &[]);
        let reads = filtered_lists(
            &[open(1), open(2)],
            &[
                light_pr(2, "MERGED"),
                light_pr(3, "MERGED"),
                light_pr(4, "OPEN"),
                light_pr(5, "CLOSED"),
            ],
        );
        let mut urls: Vec<&str> = reads
            .iter()
            .map(|r| r.url.rsplit('/').next().unwrap())
            .collect();
        urls.sort_unstable();
        assert_eq!(urls, ["1", "2", "3", "5"], "each PR once, no light open PR");
        let merged = reads.iter().find(|r| r.url.ends_with("/3")).unwrap();
        assert_eq!(
            (merged.state.as_str(), merged.checks.as_str()),
            ("MERGED", "NONE")
        );
        assert_eq!(merged.merged_at.as_deref(), Some("2026-12-31T10:00:00Z"));
        assert_eq!((merged.comments, merged.reviews, merged.threads), (0, 0, 0));
    }

    /// Spec `pr-watch`, "Review state of a PR" and "Unresolved threads".
    #[test]
    fn pr_watch_filter_reads_the_opinions_and_the_threads() {
        let pr = |opinions: &[(&str, &str)]| -> String {
            let raw = recorded_pr(1, "SUCCESS", &[("SUCCESS", 1)], &[]);
            let mut v: serde_json::Value = serde_json::from_str(&raw).unwrap();
            v["latestOpinionatedReviews"]["nodes"] = opinions
                .iter()
                .map(|(who, s)| serde_json::json!({ "state": s, "author": { "__typename": who } }))
                .collect();
            v["reviewThreads"] = serde_json::json!({ "totalCount": 3, "nodes": [
                { "isResolved": true, "comments": { "totalCount": 2 } },
                { "isResolved": false, "comments": { "totalCount": 1 } },
                { "isResolved": false, "comments": { "totalCount": 1 } }] });
            v.to_string()
        };
        let reads = filtered(&numbered(&[
            pr(&[("User", "APPROVED"), ("User", "CHANGES_REQUESTED")]),
            pr(&[("Bot", "CHANGES_REQUESTED")]),
            pr(&[("Bot", "CHANGES_REQUESTED"), ("User", "APPROVED")]),
            pr(&[("User", "DISMISSED")]),
        ]));
        let review: Vec<&str> = reads.iter().map(|r| r.review.as_str()).collect();
        assert_eq!(review, ["CHANGES_REQUESTED", "NONE", "APPROVED", "NONE"]);
        let r = &reads[0];
        assert_eq!((r.threads, r.thread_comments, r.open_threads), (3, 4, 2));
        assert_eq!(r.title, "fix: x");
    }

    // spec: pr-watch / Own comments and reviews / Agent answers a finding
    // spec: pr-watch / Own comments and reviews / Review of another person
    // spec: pr-watch / Own comments and reviews / Thread opened by the operator
    #[test]
    fn pr_watch_filter_leaves_out_the_own_comments_and_reviews() {
        assert_eq!(PR_WATCH_QUERY.matches("viewerDidAuthor").count(), 2);
        let pr = |reviews: &[bool], comments: &[bool], threads: u32| -> String {
            let raw = recorded_pr(1, "SUCCESS", &[("SUCCESS", 1)], &[]);
            let mut v: serde_json::Value = serde_json::from_str(&raw).unwrap();
            let nodes = |own: &[bool]| -> serde_json::Value {
                let list: Vec<_> = own
                    .iter()
                    .map(|o| serde_json::json!({ "viewerDidAuthor": o }))
                    .collect();
                serde_json::json!({ "totalCount": list.len(), "nodes": list })
            };
            v["reviews"] = nodes(reviews);
            v["comments"] = nodes(comments);
            v["reviewThreads"]["totalCount"] = threads.into();
            v.to_string()
        };
        let reads = filtered(&numbered(&[
            pr(&[false], &[false], 1),
            // The reply of an agent in the thread: one more review for the forge.
            pr(&[false, true], &[false, true], 1),
            pr(&[false, true, false, true], &[], 1),
            // A thread of the operator comes with a review of the operator.
            pr(&[false, true], &[false], 2),
        ]));
        let counts: Vec<_> = reads
            .iter()
            .map(|r| (r.reviews, r.comments, r.threads))
            .collect();
        assert_eq!(counts, [(1, 1, 1), (1, 1, 1), (2, 0, 1), (1, 1, 2)]);
        let mut c = crate::db::memory();
        // The same PR at each watch.
        let mut watch = |r: &crate::watch::Read| {
            let mut r = r.clone();
            r.url = reads[0].url.clone();
            crate::watch::apply_reads(&mut c, "app", &[r], "timer", false).unwrap()
        };
        watch(&reads[0]);
        assert!(watch(&reads[1]).is_empty(), "the reply of an agent");
        let lines = watch(&reads[3]);
        assert_eq!(lines.len(), 1, "{lines:?}");
        assert!(lines[0].contains("record pr-thread-opened"), "{lines:?}");
    }

    /// Spec `pr-watch`, "Default watch command reads the running checks": `PR_WATCH_JQ` run by `jq`
    /// (the binary that `gh --jq` embeds is gojq; both read this filter) on recorded answers. The
    /// output still follows the contract of `watch::parse`.
    #[test]
    fn pr_watch_filter_says_pending_while_a_check_runs() {
        let nodes = [
            // One job red, two jobs running: the forge already says FAILURE.
            recorded_pr(
                1,
                "FAILURE",
                &[("FAILURE", 1), ("IN_PROGRESS", 2), ("SUCCESS", 5)],
                &[],
            ),
            // Every job ended, one with a failure.
            recorded_pr(
                2,
                "FAILURE",
                &[("FAILURE", 1), ("SUCCESS", 7), ("SKIPPED", 3)],
                &[],
            ),
            // Every job green.
            recorded_pr(3, "SUCCESS", &[("SUCCESS", 8), ("SKIPPED", 2)], &[]),
            // A status context still pending.
            recorded_pr(4, "FAILURE", &[("FAILURE", 1)], &[("PENDING", 1)]),
            // A required check that never started, and a failure: not running.
            recorded_pr(5, "FAILURE", &[("FAILURE", 1)], &[("EXPECTED", 1)]),
            // Queued, and waiting for an approval.
            recorded_pr(6, "PENDING", &[("QUEUED", 1)], &[]),
            recorded_pr(7, "FAILURE", &[("WAITING", 1), ("FAILURE", 1)], &[]),
            // No check at all, and a forge answer without `contexts`.
            r#"{"url": "https://github.com/acme/app/pull/8", "title": "t", "state": "OPEN", "isDraft": false,
                "headRefName": "b", "headRefOid": "abc", "mergeable": "UNKNOWN", "mergedAt": null,
                "comments": {"totalCount": 0}, "reviews": {"totalCount": 0},
                "latestOpinionatedReviews": {"nodes": []},
                "reviewThreads": {"totalCount": 0, "nodes": []},
                "commits": {"nodes": [{"commit": {"statusCheckRollup": null}}]}}"#
                .to_string(),
            r#"{"url": "https://github.com/acme/app/pull/9", "title": "t", "state": "OPEN", "isDraft": false,
                "headRefName": "b", "headRefOid": "abc", "mergeable": "UNKNOWN", "mergedAt": null,
                "comments": {"totalCount": 0}, "reviews": {"totalCount": 0},
                "latestOpinionatedReviews": {"nodes": []},
                "reviewThreads": {"totalCount": 0, "nodes": []},
                "commits": {"nodes": [{"commit": {"statusCheckRollup": {"state": "ERROR"}}}]}}"#
                .to_string(),
        ];
        let reads = filtered(&nodes);
        let checks: Vec<&str> = reads.iter().map(|r| r.checks.as_str()).collect();
        assert_eq!(
            checks,
            [
                "PENDING", "FAILURE", "SUCCESS", "PENDING", "FAILURE", "PENDING", "PENDING",
                "NONE", "ERROR"
            ]
        );
        assert_eq!(reads[0].comments, 1);
    }

    #[test]
    fn signal_rules_defaults_override_and_checks() {
        let r = SignalRules::default();
        assert_eq!(
            r.for_agent("sentinel"),
            Thresholds {
                min_days: 3,
                window_days: 7,
                family_min: 5
            }
        );
        let r: SignalRules =
            serde_json::from_str(r#"{"agents": {"sentinel": {"min_days": 2}}}"#).unwrap();
        assert_eq!(r.for_agent("sentinel").min_days, 2);
        assert_eq!(r.for_agent("listener").min_days, 3);
        assert_eq!(r.resume_days, 7, "resume default");
        let reg = Residents::fixture();
        assert!(r.check(&reg).is_ok());
        for bad in [
            r#"{"min_days": 8}"#,
            r#"{"min_days": 0}"#,
            r#"{"window_days": 61, "min_days": 3}"#,
            r#"{"family_min": 1}"#,
            r#"{"agents": {"reviewer": {"window_days": 2}}}"#,
            r#"{"resume_days": 0}"#,
            r#"{"resume_days": 366}"#,
        ] {
            let r: SignalRules = serde_json::from_str(bad).unwrap();
            assert_eq!(r.check(&reg).unwrap_err().code, 2, "{bad}");
        }
        assert!(serde_json::from_str::<SignalRules>(r#"{"bogus": 3}"#).is_err());
    }

    #[test]
    fn signal_rules_of_an_unknown_agent_are_refused() {
        let reg = Residents::fixture();
        for who in ["lookut", "captain"] {
            let raw = format!(r#"{{"agents": {{"{who}": {{"min_days": 1}}}}}}"#);
            let r: SignalRules = serde_json::from_str(&raw).unwrap();
            let err = r.check(&reg).unwrap_err();
            assert_eq!(err.code, 2, "{who}");
            assert!(
                err.message.contains(&format!("signals.agents.{who}")),
                "{}",
                err.message
            );
            assert!(
                err.message.contains("sentinel, listener"),
                "{}",
                err.message
            );
        }
    }

    #[test]
    fn family_rules_win_over_the_agent_by_the_longest_name() {
        let r: SignalRules = serde_json::from_str(
            r#"{"agents": {"tracker": {"min_days": 3, "family_min": 4}},
                "families": {"tool": {"min_days": 1, "family_min": 2, "owner": "tracker", "open": true},
                             "tool:pnpm": {"min_days": 2}}}"#,
        )
        .unwrap();
        let reg = Residents::fixture();
        assert!(r.check(&reg).is_ok());
        let t = r.for_signal("tracker", "tool:make");
        assert_eq!((t.min_days, t.family_min, t.window_days), (1, 2, 7));
        assert_eq!(r.for_signal("tracker", "tool").min_days, 1, "equal name");
        let t = r.for_signal("tracker", "tool:pnpm:lock");
        assert_eq!(
            (t.min_days, t.family_min),
            (2, 4),
            "the longest name wins, then the agent"
        );
        assert_eq!(
            r.for_signal("tracker", "toolbox").min_days,
            3,
            "not a prefix"
        );
        assert_eq!(r.for_signal("tracker", "").min_days, 3, "no family");
        assert_eq!(r.open_owner("tool:make"), Some("tracker"));
        assert_eq!(r.open_owner("tool:pnpm"), None, "tool:pnpm is not open");
        assert_eq!(r.open_owner("sentry"), None);
        let bad: SignalRules =
            serde_json::from_str(r#"{"families": {"tool": {"min_days": 9}}}"#).unwrap();
        assert_eq!(
            bad.check(&reg).unwrap_err().code,
            2,
            "inconsistent threshold"
        );
        assert!(
            serde_json::from_str::<SignalRules>(r#"{"families": {"tool": {"opne": true}}}"#)
                .is_err(),
            "unknown field"
        );
    }

    #[test]
    fn open_family_needs_an_owner_that_notes_signals() {
        let reg = Residents::fixture();
        for (raw, cited) in [
            (r#"{"tool": {"open": true}}"#, "signals.families.tool.owner"),
            (
                r#"{"tool": {"owner": "captain", "open": true}}"#,
                "signals.families.tool.owner",
            ),
            (r#"{"tool": {"owner": "ghost"}}"#, "'ghost'"),
        ] {
            let r: SignalRules =
                serde_json::from_str(&format!(r#"{{"families": {raw}}}"#)).unwrap();
            let err = r.check(&reg).unwrap_err();
            assert_eq!(err.code, 2, "{raw}");
            assert!(err.message.contains(cited), "{}", err.message);
            assert!(err.message.contains("sentinel"), "{}", err.message);
        }
    }

    #[test]
    fn authors_are_checked_by_shape_and_against_the_registry() {
        let dir = std::env::temp_dir().join(format!("csb-authors-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let p = Paths::new(Some(dir.clone()));
        let write = |authors: serde_json::Value| {
            let cfg = serde_json::json!({ "default_repo_dir": "/x", "authors": authors });
            std::fs::write(dir.join("config.json"), cfg.to_string()).unwrap();
        };
        write(serde_json::json!(["release-script"]));
        assert_eq!(Config::load(&p).unwrap().authors, ["release-script"]);
        assert_eq!(load_authors(&p).unwrap(), ["release-script"]);
        for (bad, cited) in [
            (serde_json::json!(["board"]), "board"),
            (serde_json::json!(["pawn-4"]), "pawn-4"),
            (serde_json::json!(["a", "a"]), "'a'"),
            (serde_json::json!(["sentinel"]), "sentinel"),
            (serde_json::json!(["routine-sentinel"]), "routine-sentinel"),
        ] {
            write(bad.clone());
            for err in [Config::load(&p).unwrap_err(), load_authors(&p).unwrap_err()] {
                assert_eq!(err.code, 2, "{bad}");
                assert!(err.message.contains("authors"), "{}", err.message);
                assert!(err.message.contains(cited), "{}", err.message);
            }
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn var_names_are_lowercase_digits_underscore() {
        let ok: BTreeMap<String, String> =
            serde_json::from_str(r#"{"main_branch": "dev", "x2": ""}"#).unwrap();
        assert!(check_vars(&ok).is_ok());
        for bad in [
            r#"{"Base": "x"}"#,
            r#"{"a-b": "x"}"#,
            r#"{"": "x"}"#,
            r#"{"a b": "x"}"#,
        ] {
            let v: BTreeMap<String, String> = serde_json::from_str(bad).unwrap();
            assert_eq!(check_vars(&v).unwrap_err().code, 2, "{bad}");
        }
    }

    #[test]
    fn engine_names_are_refused_in_vars() {
        for name in ["board", "file", "skills_dir", "memory_dir"] {
            let v: BTreeMap<String, String> = [(name.to_string(), "x".to_string())].into();
            let err = check_vars(&v).unwrap_err();
            assert_eq!(err.code, 2, "{name}");
            assert!(
                err.message.contains(&format!("vars.{name}")),
                "{}",
                err.message
            );
            assert!(err.message.contains("epic_dir"), "{}", err.message);
        }
    }

    #[test]
    fn unknown_pawn_mode_is_refused_with_the_values() {
        let dir = std::env::temp_dir().join(format!("csb-pawn-mode-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let p = Paths::new(Some(dir.clone()));
        let write = |mode: &str| {
            let cfg = serde_json::json!({ "default_repo_dir": "/x", "admiral_pawn_mode": mode });
            std::fs::write(dir.join("config.json"), cfg.to_string()).unwrap();
        };
        write("clod");
        let err = Config::load(&p).unwrap_err();
        assert_eq!(err.code, 2);
        for word in ["clod", "local", "cloud"] {
            assert!(err.message.contains(word), "{}", err.message);
        }
        write("local");
        assert_eq!(Config::load(&p).unwrap().admiral_pawn_mode, PawnMode::Local);
        std::fs::write(dir.join("config.json"), r#"{"default_repo_dir": "/x"}"#).unwrap();
        assert_eq!(Config::load(&p).unwrap().admiral_pawn_mode, PawnMode::Cloud);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn overlay_prefers_the_local_file() {
        let dir = std::env::temp_dir().join(format!("csb-overlay-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("local/prompts")).unwrap();
        std::fs::create_dir_all(dir.join("prompts")).unwrap();
        std::fs::write(dir.join("prompts/a.md"), "base").unwrap();
        std::fs::write(dir.join("prompts/b.md"), "base").unwrap();
        std::fs::write(dir.join("local/prompts/b.md"), "private").unwrap();
        std::fs::write(dir.join("local/prompts/c.md"), "private").unwrap();
        let p = Paths::new(Some(dir.clone()));
        let read = |n: &str| std::fs::read_to_string(p.template(n)).unwrap();
        assert_eq!(read("a"), "base", "base only");
        assert_eq!(read("b"), "private", "both: local/ only, as a whole");
        assert_eq!(read("c"), "private", "local/ only");
        assert_eq!(p.config(), p.root.join("config.json"));
        std::fs::write(dir.join("local/config.json"), "{}").unwrap();
        assert_eq!(p.config(), p.root.join("local/config.json"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn backup_config_is_optional_and_checked() {
        let d = BackupConfig::default();
        assert!(d.command.is_none() && d.timeout_s == 300 && d.check().is_ok());
        let c: BackupConfig =
            serde_json::from_str(r#"{"command": ["cp", "{file}", "/x"], "timeout_s": 3600}"#)
                .unwrap();
        assert!(c.check().is_ok());
        for bad in [
            r#"{"command": ["cp"], "timeout_s": 0}"#,
            r#"{"command": ["cp"], "timeout_s": 3601}"#,
            r#"{"command": []}"#,
        ] {
            let c: BackupConfig = serde_json::from_str(bad).unwrap();
            assert_eq!(c.check().unwrap_err().code, 2, "{bad}");
        }
        for old in [
            r#"{"bogus": "git@example.invalid:o/r.git"}"#,
            r#"{"branch": "backup", "file": "board.sql"}"#,
        ] {
            assert!(serde_json::from_str::<BackupConfig>(old).is_err(), "{old}");
        }
        assert!(serde_json::from_str::<BackupConfig>(r#"{"cmd": ["x"]}"#).is_err());
    }

    #[test]
    fn backup_config_reads_only_its_key() {
        let dir = std::env::temp_dir().join(format!("csb-backup-cfg-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let p = Paths::new(Some(dir.clone()));
        assert!(
            BackupConfig::load(&p).unwrap().command.is_none(),
            "without a file"
        );
        std::fs::write(dir.join("config.json"), r#"{"port": 1}"#).unwrap();
        assert!(
            BackupConfig::load(&p).unwrap().command.is_none(),
            "without a backup key"
        );
        std::fs::write(
            dir.join("config.json"),
            r#"{"backup": {"command": ["x", "{file}"], "timeout_s": 5}}"#,
        )
        .unwrap();
        let c = BackupConfig::load(&p).unwrap();
        assert_eq!((c.command.unwrap().len(), c.timeout_s), (2, 5));
        std::fs::write(dir.join("config.json"), r#"{"backup": {"timeout_s": 0}}"#).unwrap();
        assert_eq!(BackupConfig::load(&p).unwrap_err().code, 2);
        std::fs::write(dir.join("config.json"), r#"{"backup": {"bogus": "x"}}"#).unwrap();
        assert!(BackupConfig::load(&p)
            .unwrap_err()
            .message
            .contains("bogus"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    fn root_with_config(name: &str, file: &str) -> Paths {
        let dir = std::env::temp_dir().join(format!("csb-cfg-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join(file);
        std::fs::copy(&src, dir.join("config.json")).unwrap();
        Paths::new(Some(dir))
    }

    #[test]
    fn shipped_configs_load_with_the_real_readers() {
        for (name, file) in [
            ("example", "examples/config.example.json"),
            ("starter", "examples/starter/config.json"),
        ] {
            let p = root_with_config(name, file);
            let starter = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/starter");
            let raw = std::fs::read_to_string(starter.join("residents.json")).unwrap();
            let registry: Residents = serde_json::from_str(&raw).unwrap();
            Config::read(&p)
                .and_then(|c| c.check_registry(&registry))
                .unwrap_or_else(|e| panic!("{file}: {}", e.message));
            Assembly::load(&p).unwrap_or_else(|e| panic!("{file}: {}", e.message));
            BackupConfig::load(&p).unwrap_or_else(|e| panic!("{file}: {}", e.message));
            crate::repos::Registry::load(&p).unwrap_or_else(|e| panic!("{file}: {}", e.message));
            std::fs::remove_dir_all(&p.root).unwrap();
        }
        let raw = std::fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/config.example.json"),
        )
        .unwrap();
        let v: serde_json::Value = serde_json::from_str(&raw).unwrap();
        let mut keys: Vec<&str> = v.as_object().unwrap().keys().map(|k| k.as_str()).collect();
        let mut all: Vec<&str> = KEYS.iter().copied().filter(|k| *k != OLD_KEY).collect();
        keys.sort();
        all.sort();
        assert_eq!(
            keys, all,
            "config.example.json shows every key that csb reads"
        );
    }

    fn names(v: serde_json::Value) -> Vec<String> {
        v.as_object().unwrap().keys().cloned().collect()
    }

    fn env_names(text: &str) -> Vec<String> {
        let mut out = Vec::new();
        for start in ["env::var(\"", "env::var_os(\"", "env = \"", ".env(\""] {
            for (i, _) in text.match_indices(start) {
                let rest = &text[i + start.len()..];
                if let Some(end) = rest.find('"') {
                    out.push(rest[..end].to_string());
                }
            }
        }
        out
    }

    #[test]
    fn configuration_guide_names_every_key_variable_and_environment_variable() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let guide = std::fs::read_to_string(root.join("docs/CONFIGURATION.md")).unwrap();
        let mut keys: Vec<String> = KEYS.iter().map(|k| k.to_string()).collect();
        keys.extend(names(serde_json::to_value(SignalRules::default()).unwrap()));
        keys.extend(names(
            serde_json::to_value(SignalOverride::default()).unwrap(),
        ));
        keys.extend(names(
            serde_json::to_value(crate::collect::Settings::default()).unwrap(),
        ));
        keys.extend(names(
            serde_json::to_value(crate::outcome::Rules::default()).unwrap(),
        ));
        keys.extend(names(
            serde_json::to_value(BackupConfig::default()).unwrap(),
        ));
        keys.extend(names(serde_json::to_value(Wake::default()).unwrap()));
        keys.extend(names(serde_json::to_value(PawnReport::default()).unwrap()));
        let repo: crate::repos::Repo = serde_json::from_str(
            r#"{"path": "x", "github": "a/b", "status": "home", "base": "main"}"#,
        )
        .unwrap();
        keys.extend(names(serde_json::to_value(repo).unwrap()));
        let h = crate::harness::parse(
            r#"{"bin": "x", "args": ["-p"], "permissions": {"default": ["-s"]},
                "cloud": {"args": ["--cloud"]}, "login": {"check": ["a"], "command": ["b"]}}"#,
            Path::new("harness.json"),
        )
        .unwrap();
        let h = serde_json::to_value(h).unwrap();
        keys.extend(names(h.clone()));
        for entry in ["options", "cloud", "login"] {
            keys.extend(names(h[entry].clone()));
        }
        let mut missing: Vec<String> = keys
            .iter()
            .filter(|k| !guide.contains(&format!("`{k}`")))
            .map(|k| format!("key {k}"))
            .collect();
        missing.extend(
            crate::agents::ENGINE_VARS
                .iter()
                .filter(|v| !guide.contains(&format!("`{{{v}}}`")))
                .map(|v| format!("variable {{{v}}}")),
        );
        for e in std::fs::read_dir(root.join("src")).unwrap().flatten() {
            let text = std::fs::read_to_string(e.path()).unwrap();
            for name in env_names(&text) {
                if !guide.contains(&format!("`{name}`")) {
                    missing.push(format!("environment variable {name}"));
                }
            }
        }
        missing.sort();
        missing.dedup();
        assert!(
            missing.is_empty(),
            "docs/CONFIGURATION.md does not name: {missing:?}"
        );
    }
}
