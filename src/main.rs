//! `csb`: Crew Signal Board. CLI of the agents, server of the page, supervisor of the agent sessions.

mod activity;
mod admiral;
mod agents;
mod backup;
mod candidates;
mod check;
mod collect;
mod config;
mod db;
mod epic_stats;
mod harness;
mod login;
mod memory;
mod outcome;
mod prs;
mod report;
mod reports;
mod repos;
mod residents;
mod reviews;
mod routines;
mod schedules;
mod sections;
mod server;
mod signals;
mod skills;
mod text;
mod uploads;
mod wakes;
mod watch;
mod week;

use clap::{Args, CommandFactory, FromArgMatches, Parser, Subcommand};
use std::fmt;
use std::io::Read;
use std::path::PathBuf;
use std::process::ExitCode;

pub const EXIT_NOT_FOUND: u8 = 1;
pub const EXIT_USAGE: u8 = 2;
pub const EXIT_DUPLICATE: u8 = 3;
pub const EXIT_LOCKED: u8 = 3;
/// Task refused in a guest repo: only the operator asks for work there.
pub const EXIT_GUEST: u8 = 4;

/// Application error: a message and an exit code.
#[derive(Debug)]
pub struct AppError {
    pub code: u8,
    pub message: String,
}

impl AppError {
    pub fn usage(message: impl Into<String>) -> Self {
        AppError {
            code: EXIT_USAGE,
            message: message.into(),
        }
    }
    pub fn not_found(message: impl Into<String>) -> Self {
        AppError {
            code: EXIT_NOT_FOUND,
            message: message.into(),
        }
    }
    pub fn duplicate(message: impl Into<String>) -> Self {
        AppError {
            code: EXIT_DUPLICATE,
            message: message.into(),
        }
    }
}

impl fmt::Display for AppError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl From<rusqlite::Error> for AppError {
    fn from(e: rusqlite::Error) -> Self {
        if let rusqlite::Error::SqliteFailure(err, _) = &e {
            if err.code == rusqlite::ErrorCode::ConstraintViolation {
                return AppError::usage(format!("database constraint: {e}"));
            }
        }
        AppError::usage(format!("database: {e}"))
    }
}

impl From<std::io::Error> for AppError {
    fn from(e: std::io::Error) -> Self {
        AppError::usage(format!("file: {e}"))
    }
}

impl From<serde_json::Error> for AppError {
    fn from(e: serde_json::Error) -> Self {
        AppError::usage(format!("JSON: {e}"))
    }
}

pub type Result<T> = std::result::Result<T, AppError>;

/// Refusal of a value outside a closed set (code 2): the input, the value and the valid values,
/// or the valid forms with one example each.
pub fn refused(input: &str, value: &str, valid: &[impl AsRef<str>]) -> AppError {
    let valid: Vec<&str> = valid.iter().map(AsRef::as_ref).collect();
    AppError::usage(format!(
        "{input}: unknown value '{value}'; valid: {}",
        valid.join(", ")
    ))
}

/// `Ok` when `value` is one of `valid`, else the refusal of `refused`.
pub fn one_of(input: &str, value: &str, valid: &[impl AsRef<str>]) -> Result<()> {
    if valid.iter().any(|v| v.as_ref() == value) {
        Ok(())
    } else {
        Err(refused(input, value, valid))
    }
}

#[derive(Parser)]
#[command(
    name = "csb",
    about = "Crew Signal Board: tasks of the agents, local web page, agent launches.",
    after_help = "A long text goes through a file: --facts @path, or @- for standard input.\n\
                  Exit codes: 0 ok, 1 not found, 2 usage, 3 duplicate (fingerprint, open question, open to-do) or lock already taken,\n\
                  4 guest repo refused (only the operator asks for work there)."
)]
struct Cli {
    /// Folder of the board (board.db, config.json, prompts/, runs/).
    #[arg(long, global = true, env = "CSB_ROOT")]
    root: Option<PathBuf>,
    /// Author of the written events: a name of the engine (cli, timer, board, operator, ...), a
    /// resident id or routine, a name of the config key authors, or the agent of a launch (pawn-40,
    /// skipper-12). Code 2 otherwise. In a session that the engine launched (CSB_AGENT set),
    /// --author names the same agent: the same name, or the resident of the routine of the
    /// session (code 2 otherwise). A write on an epic or on one of its subtasks is reserved for the
    /// operator and skipper-<epic id>, except an event of kind comment (code 2).
    #[arg(long, global = true, env = "CSB_AGENT", default_value = "cli")]
    author: String,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Creates or migrates the database. Copies examples/starter/ into local/ when local/ does not exist.
    Init,
    /// Creates a task. Refuses a fingerprint that already exists (code 3).
    Add(AddArgs),
    /// Finds a task by fingerprint (code 1 if missing).
    Find {
        fingerprint: String,
        #[arg(long)]
        json: bool,
    },
    /// Changes fields of a task. A state change adds a state event; a changed text field adds one
    /// edit event with the old values (`event get <id>`). Only the operator moves a proposed task
    /// to ready (the go-ahead), and the go-ahead launches its cloud pawn at once: the output says
    /// `pawn: started` or `pawn: not started: <reason>` (forbidden, PR, lock, launch error).
    Update(UpdateArgs),
    /// Pauses a task or an epic (paused), from any state except merged. Already paused:
    /// the pause date restarts from today. Only the operator, and the captain outside an epic
    /// (code 2).
    Pause {
        /// Id or fingerprint.
        task: String,
        /// One line for the history.
        #[arg(long)]
        note: Option<String>,
    },
    /// Resumes a paused task: it returns to its previous state (proposed if it was ignored).
    /// Code 2 if the task is not paused. Only the operator, and the captain outside an epic.
    Resume {
        /// Id or fingerprint.
        task: String,
        /// One line for the history.
        #[arg(long)]
        note: Option<String>,
    },
    /// Adds an event to the history of a task. `event get <id>` prints one event in full. On an
    /// epic or a subtask: any author for --kind comment, otherwise the operator and its skipper
    /// (code 2), and the resident of the pr_pass <kind> on a subtask that carries a PR.
    #[command(args_conflicts_with_subcommands = true, subcommand_negates_reqs = true)]
    Event(EventArgs),
    /// Edits an operator note (note event of the page, raw notes of an epic).
    /// Only for the authors board, operator and cli; any other event is refused (code 2).
    EventEdit {
        /// Id of the event (id field of the events of `show --json`).
        id: i64,
        /// New text (`@file`, `@-` for stdin).
        #[arg(long)]
        body: String,
    },
    /// Lists the open tasks (without the paused tasks: --state paused).
    List {
        /// Includes the merged, ignored and paused tasks.
        #[arg(long)]
        all: bool,
        #[arg(long, value_parser = clap::builder::PossibleValuesParser::new(db::STATES))]
        state: Vec<String>,
        /// A creates_tasks resident of the registry, skipper, or an agent that a task already
        /// carries. Any other value: code 2 with the list.
        #[arg(long, value_parser = agent_parser())]
        agent: Option<String>,
        /// Subtasks of this epic (id or fingerprint); --all includes the closed ones.
        #[arg(long)]
        parent: Option<String>,
        /// Excludes the epics and their subtasks (the list of the captain).
        #[arg(long, conflicts_with = "parent")]
        no_epics: bool,
        #[arg(long)]
        json: bool,
    },
    /// Shows a task and its history (an epic: with its subtasks).
    Show {
        /// Id or fingerprint.
        task: String,
        /// Short view: the fields in full, then one line per event, the most recent first. The
        /// operator notes and the events after the last pass of the reader keep their full body.
        #[arg(long)]
        brief: bool,
        /// Reader of --brief: an agent of `events --since-last` (default: the author). Code 2 otherwise.
        #[arg(long, requires = "brief")]
        reader: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Launches a pawn on a task (proposed, ignored or paused → ready). An agent that launches
    /// the pawn of a simple task while no PR slot is free (`csb slots`) gets code 3: nothing is
    /// locked or changed. The operator and a subtask of an epic are never refused for the slots.
    /// On an epic or a subtask: the operator and the skipper of the epic only (code 2).
    Launch {
        /// Id or fingerprint.
        task: String,
        #[arg(long, default_value = "local", value_parser = ["local", "cloud"])]
        mode: String,
    },
    /// PR slots: the open PRs of the PR watch plus the pawns launched on a simple task that have no
    /// PR yet, against open_prs_max of config.json. One line; --json gives open, starting, used,
    /// max and free (max and free null without open_prs_max). Writes nothing.
    Slots {
        #[arg(long)]
        json: bool,
    },
    /// Lists the events of all tasks and epics, from the oldest to the most recent.
    /// --by-operator: the operator notes only (note of the page, raw notes of an epic).
    Events {
        /// Operator notes only: kind note from author board, kind notes from author operator.
        #[arg(long)]
        by_operator: bool,
        /// Events after this ISO 8601 date (2026-11-25T09:00:00Z).
        #[arg(long, conflicts_with = "since_last")]
        since: Option<String>,
        /// Events after the last published pass of this agent (a resident id or routine,
        /// skipper-<id>, admiral, collector, auditor, or an agent that a pass carries), outside
        /// the current session. Without a pass: all. Any other agent: code 2 with the list.
        #[arg(long)]
        since_last: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Epics: projects of several PRs, each run by a skipper.
    #[command(subcommand)]
    Epic(EpicCmd),
    /// Admiral round: one skipper per open epic that is not paused (lock <epic id>), then the pawn of each
    /// ready subtask of an epic with an approved plan, within the open PR limits. One line per
    /// launch or refusal, then the summary published in the feed. Launched by the csb-admiral timer.
    Admiral,
    /// One tick, every 2 minutes from csb-tick.timer: the PR watch (facts and events of the PRs),
    /// the due reports of the cloud pawns, the pawns of the ready subtasks, the due schedules, then
    /// one session per agent with pending wakes. Outside the active hours (config wake), the watch
    /// and the schedules only. One line per fact, launch and kept wake. Code 3 when another tick
    /// runs, 2 when a step failed.
    Tick {
        /// Prints what a tick would write and launch; writes nothing and launches nothing.
        #[arg(long)]
        dry_run: bool,
        /// Date of the tick (ISO 8601 UTC), for the tests.
        #[arg(long, hide = true)]
        now: Option<String>,
    },
    /// Lists the pending wakes, the oldest first: date, agent, event kind, task or PR. --json adds
    /// the hold of each wake (why the next tick would keep it) and its reason. --past lists the
    /// bulks of the past ticks instead. `wakes ask` queues a pass on the PR of a task.
    #[command(args_conflicts_with_subcommands = true)]
    Wakes {
        #[command(subcommand)]
        cmd: Option<WakesCmd>,
        /// The bulks of the 50 most recent past wakes, the most recent first: one line per agent
        /// of a bulk (time of the tick, agent, delivered or dropped, session or reason, kinds with
        /// their count). The oldest tick is cut when the limit falls inside it.
        #[arg(long)]
        past: bool,
        #[arg(long)]
        json: bool,
    },
    /// Schedules: a resident, the skipper of an epic, a collector or a job of the config, fired by
    /// the tick at a cron of 5 fields (local time) or at one date. The operator writes any
    /// schedule; the skipper of an epic adds and removes one-shot schedules of its own epic (3
    /// pending at most); any other author reads only (code 2).
    #[command(subcommand)]
    Schedule(ScheduleCmd),
    /// Runs the process of a schedule of a collector or a job and writes its end (internal use).
    #[command(hide = true)]
    ScheduleExec { run: PathBuf },
    /// Tool outages that wait for an action of the operator (banner at the top of the page).
    #[command(subcommand)]
    Outage(OutageCmd),
    /// Verdicts of the review pawns: does a PR do what its task asks, per head sha.
    #[command(subcommand)]
    Review(ReviewCmd),
    /// Removed: the health score gave way to the verdicts of `csb review` (code 2).
    #[command(hide = true)]
    Health {
        #[arg(trailing_var_arg = true, allow_hyphen_values = true, num_args = 0..)]
        args: Vec<String>,
    },
    /// Signal registry: each agent records what it sees, csb counts the days (UTC) and tells
    /// which signals and which families come back often enough to become a task.
    #[command(subcommand)]
    Signal(SignalCmd),
    /// Memory of the agents: what an agent knows that is tied to no task and no signal. One text
    /// per key, replaced by the next write, with its history. Every agent reads every memory; only
    /// the agent and the operator write it. Stale after 60 days without a write.
    Memory(MemoryArgs),
    /// Takes a lock. Code 3 if a lock that is not expired covers the same work: the same key, or
    /// a task and its PR (a lock on either key blocks the other). Code 2 for a key of another form,
    /// and for the id of an epic or a subtask taken by an author other than the operator and the
    /// skipper of the epic (lock the PR URL instead).
    Lock {
        /// A task id (42), a PR URL of a registry repo (https://github.com/acme/app/pull/123,
        /// stored as one key whatever the spelling), or pass:<routine> of a resident.
        key: String,
        /// Lifetime in minutes; the lock then expires by itself.
        #[arg(long, default_value_t = db::LOCK_TTL_MIN)]
        ttl_min: i64,
        /// One line: why this lock (the launched session, for example).
        #[arg(long, default_value = "")]
        note: String,
    },
    /// Removes a lock: the key of a held lock, or a key of the three forms of `lock` (a PR URL in
    /// any spelling). Code 0 even if the lock does not exist; code 2 for a key of another form, and
    /// for the id of an epic or a subtask removed by an author other than the operator and the
    /// skipper of the epic.
    Unlock { key: String },
    /// Lists the repo registry: key, GitHub slug, status (home, guest), base, path.
    /// `--pr <url>`: only the repo of a PR URL (code 1 outside the registry).
    Repos {
        #[arg(long)]
        pr: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Lists the locks that are not expired, each with the tasks that it covers (task_ids).
    Locks {
        /// Only the locks that cover the same work as this key (its task and its PR). Empty: free.
        #[arg(long = "for")]
        for_key: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Prints the date of the last pass published by an agent (ISO 8601 UTC), outside the current
    /// session. Code 1 when the agent has no pass. Same agents as `events --since-last` (code 2).
    LastPass {
        /// A resident id or routine, skipper-<id>, admiral, collector, auditor, or an agent that a
        /// pass carries.
        agent: String,
        /// Adds the summary, the session and the outcome (work or quiet).
        #[arg(long)]
        json: bool,
    },
    /// Publishes the pass of an agent in the activity feed of the page.
    Pass {
        /// Routine of a resident, or skipper-<id> of an existing epic (code 2 otherwise).
        agent: String,
        /// One line: what the pass did (a write on the board, an act on a PR). The pass counts as
        /// work.
        #[arg(long)]
        summary: Option<String>,
        /// The pass had nothing to do. Needs no summary; never replaces a pass with work of the
        /// same session.
        #[arg(long)]
        quiet: bool,
        /// Session opened by a click in the feed (local_<id> or UUID). Default: the current session,
        /// read from CSB_SESSION, CLAUDE_CODE_HOST_SESSION_ID then CLAUDE_CODE_SESSION_ID. "": none.
        #[arg(long)]
        session: Option<String>,
    },
    /// Asks the operator a question ("Decisions to make" on the page). Prints the id of the
    /// question. Code 3 if the same question of the same author is still open. A question that
    /// names an epic or a subtask is for the operator and the skipper of the epic (code 2): another
    /// agent asks about the PR of a subtask with --ref.
    Ask {
        /// Id or fingerprint of the task. Optional with --ref or --signal.
        task: Option<String>,
        /// The question, one line, 500 characters at most. The operator decides from this line.
        #[arg(long)]
        question: String,
        /// Context of the question, 2000 characters at most, line breaks kept: the page shows it
        /// behind "Details". @file reads a file, @- reads stdin.
        #[arg(long)]
        detail: Option<String>,
        /// A proposed answer, 120 characters at most. Repeatable, 3 at most.
        #[arg(long = "option")]
        options: Vec<String>,
        /// Number of the recommended option (1, 2 or 3).
        #[arg(long)]
        recommended: Option<i64>,
        /// Reference URL (PR) of a question without a task. The URL of a PR tracked by a task
        /// attaches the question to that task.
        #[arg(long = "ref")]
        ref_url: Option<String>,
        /// Fingerprint of a signal, or key of a family, that the question is about. Enough without a
        /// task and without --ref. Code 1 if unknown.
        #[arg(long)]
        signal: Option<String>,
        /// Id of an open to-do that the question names: its card opens the to-do. Code 1 if
        /// unknown, code 2 if not open.
        #[arg(long)]
        todo: Option<i64>,
    },
    /// Lists the questions: open, and answered but not handled, the oldest first.
    Questions {
        /// Questions asked by this author only: a valid author, or an author that a question
        /// carries (code 2 otherwise).
        #[arg(long)]
        by: Option<String>,
        /// open, answered, handled, withdrawn (repeatable).
        #[arg(long, value_parser = clap::builder::PossibleValuesParser::new(db::QUESTION_STATES))]
        state: Vec<String>,
        /// All states.
        #[arg(long, conflicts_with = "state")]
        all: bool,
        #[arg(long)]
        json: bool,
    },
    /// Answers an open question: an option or a free text. Code 1 if it is no longer open.
    Answer {
        id: i64,
        /// Number of the chosen option (1, 2 or 3).
        #[arg(long, conflicts_with = "text", required_unless_present = "text")]
        option: Option<i64>,
        /// Free answer.
        #[arg(long)]
        text: Option<String>,
    },
    /// Marks an answer as handled: it leaves `csb questions`.
    Ack { id: i64 },
    /// Withdraws an open question that no longer applies. Code 1 if it is no longer open.
    Unask { id: i64 },
    /// To-dos of the operator: a text to send or an action outside the board, shown in "To do"
    /// on the page until the operator marks it done.
    #[command(subcommand)]
    Todo(TodoCmd),
    /// Serves the page and the API on 127.0.0.1 (inherited systemd socket if present).
    Serve {
        /// Port if no socket is inherited (0: free port, printed).
        #[arg(long)]
        port: Option<u16>,
        /// Stops after this number of minutes without a request (0: never).
        #[arg(long, default_value_t = 10)]
        idle_minutes: u64,
        /// Idle delay in seconds, takes priority (tests).
        #[arg(long, hide = true)]
        idle_seconds: Option<u64>,
    },
    /// Backup: SQL dump of the database given to the command of the config ("backup.command").
    Backup {
        #[command(subcommand)]
        action: BackupAction,
    },
    /// Supervises an agent session launched by the board (internal use).
    #[command(hide = true)]
    AgentRun { run: PathBuf },
    /// Stop hook of the unit of an agent: closes a run that `agent-run` did not end (internal use).
    #[command(hide = true)]
    AgentEnd { run: PathBuf },
    /// Runs the collectors (collectors/ and local/collectors/) and records their signals.
    Collect(collect::Args),
    /// Assembled skills and routines of the residents (base, local/, contract, vars).
    #[command(subcommand)]
    Skills(SkillsCmd),
    /// Outcome of each merged task: confirmed (signal absent after the grace period), persistent
    /// (signal seen again after the grace period: one event, no question; the signal goes back to
    /// the due list) or no-proof (no linked signal). Nothing while the window (config.json,
    /// outcome) has not passed. A task with a follow-up keeps its outcome. Idempotent.
    Outcome(outcome::Args),
    /// Summary of the current ISO week (or --since) in Markdown: merged PRs, checked effect,
    /// falling counts, refused proposals.
    Report(report::Args),
    /// Checks the configuration without running it: config.json, the repos, the residents,
    /// local/harness.json, the collectors, the skills, the private templates and the routines.
    /// One line per problem (level, file, key, message), then a summary. Refreshes out/ as the
    /// lock of a pass does; writes nothing else. Code 2 with at least one error, else 0.
    Check {
        #[arg(long)]
        json: bool,
    },
}

#[derive(Args)]
struct EventArgs {
    #[command(subcommand)]
    read: Option<EventCmd>,
    /// Id or fingerprint.
    #[arg(required = true)]
    task: Option<String>,
    /// note, go-ahead, pawn, diagnosis, gate, comment… The kinds that only the engine writes are
    /// refused (code 2): state, created, question, answer, health, outcome, todo, edit, watch,
    /// report, verdict.
    #[arg(long, default_value = "note")]
    kind: String,
    #[arg(long, required = true)]
    body: Option<String>,
    /// ISO 8601 date (default: now).
    #[arg(long)]
    at: Option<String>,
    /// External reference, unique per task (a second add is ignored).
    #[arg(long)]
    source_ref: Option<String>,
}

#[derive(Subcommand)]
enum WakesCmd {
    /// Queues a pass on the PR of an in-review task for the next tick, like 👊 (unblock) and 👅
    /// (review) of the page: one pending wake, the same dedup. Launches nothing. The operator and
    /// the owner of the task only: the skipper of its epic for a subtask, an arbiter otherwise.
    /// Code 1 for an unknown task, 2 for a task that the page refuses or another author.
    Ask {
        /// Id of the task.
        id: i64,
        /// unblock: a session of the resident whose pr_pass is unblock. review: a review pawn on
        /// the head sha, even when this sha has a verdict.
        #[arg(long)]
        pass: String,
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum ScheduleCmd {
    /// Lists the enabled schedules, the next run first: id, target, rule, next run, last run and
    /// result, reason.
    List {
        /// One target: resident:<id>, skipper:<epic id>, collector:<source> or job:<name>.
        #[arg(long)]
        target: Option<String>,
        /// Adds the disabled schedules.
        #[arg(long)]
        all: bool,
        #[arg(long)]
        json: bool,
    },
    /// Adds a schedule: one target and one time rule. Prints its id. Code 2 for two targets, two
    /// rules, a cron that does not parse, a date in the past, an unknown target, an unknown model
    /// or an author that may not write it.
    Add {
        /// A resident of the registry: the full pass of its routine.
        #[arg(long)]
        resident: Option<String>,
        /// An open epic: one pass of its skipper.
        #[arg(long)]
        skipper: Option<String>,
        /// A declared collect source: one `csb collect <source>`, whatever its every_days.
        #[arg(long)]
        collector: Option<String>,
        /// A name of the config key jobs: its argv, without a shell.
        #[arg(long)]
        job: Option<String>,
        /// 5 fields in local time: minute hour day-of-month month day-of-week, each *, n, a-b,
        /// a,b, */n or a-b/n. When both day fields are restricted, one match is enough.
        #[arg(long)]
        cron: Option<String>,
        /// One date: a local date and time 2026-12-22T09:00, or an RFC 3339 date. The schedule
        /// fires once, then leaves.
        #[arg(long)]
        at: Option<String>,
        /// Why (500 characters at most): data, never given to an agent.
        #[arg(long, default_value = "")]
        reason: String,
        /// A name of `models` of the harness, for the runs of this schedule: before the model of
        /// the resident or of the role skipper, then `default`. The operator only.
        #[arg(long)]
        model: Option<String>,
        /// Created disabled: the tick fires nothing for it.
        #[arg(long)]
        disabled: bool,
    },
    /// Shows one schedule with the detail of its last result. Code 1 if unknown.
    Show {
        id: i64,
        #[arg(long)]
        json: bool,
    },
    /// Enables a schedule. The operator only. Code 1 if unknown.
    Enable { id: i64 },
    /// Disables a schedule: the tick fires nothing for it. The operator only. Code 1 if unknown.
    Disable { id: i64 },
    /// Removes a schedule. The operator, or the skipper of an epic for a one-shot schedule of its
    /// epic. Code 1 if unknown.
    Rm { id: i64 },
    /// Fires the schedule now, as the tick would, without changing its rule; a one-shot schedule
    /// stays. The operator only (code 2).
    Run {
        id: i64,
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum EventCmd {
    /// Prints one event in full: its body, and the old values of an edit event. Code 1 if unknown.
    Get {
        /// Id of the event (id field of the events of `show --json`).
        id: i64,
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum EpicCmd {
    /// Creates an operator epic (agent skipper, in preparation: proposed, manual). Prints its id.
    /// Reserved for the operator: an agent gets code 2 and proposes an epic with
    /// `csb add --agent skipper`. Code 3 if another open epic has the emoji, or if an epic already
    /// has this source.
    Add {
        #[arg(long)]
        title: String,
        /// Emoji of the epic (optional: the skipper picks it on its first pass with
        /// `update <id> --emoji`). Used by its subtasks and its skipper.
        #[arg(long, default_value = "")]
        emoji: String,
        /// Link to a document that describes the epic (optional).
        #[arg(long, default_value = "")]
        source: String,
        /// Raw notes of the operator (history, author "operator"); @file or @-.
        #[arg(long, default_value = "")]
        notes: String,
    },
    /// Launches a pass of the skipper of the epic. Reserved for the operator and the skipper of the
    /// epic (code 2 for another agent). Code 3 if a lock covers the epic id, code 2 if the epic is
    /// closed or paused.
    Launch {
        /// Id or fingerprint of the epic.
        epic: String,
    },
    /// Approves the plan of an epic in preparation: proposed → ready. Reserved for the operator
    /// (board, operator, cli), whatever the origin and the creator of the epic (code 2 otherwise).
    Validate {
        /// Id or fingerprint of the epic.
        epic: String,
        /// One line for the history.
        #[arg(long)]
        note: Option<String>,
    },
    /// Sets the skipper mode of an open epic: auto (the engine launches its skipper and its pawns)
    /// or manual (the engine launches neither; the operator asks each launch). Reserved for the
    /// operator (code 2 for an agent). The current mode changes nothing (code 0).
    SkipperMode {
        /// Id or fingerprint of the epic.
        epic: String,
        /// auto or manual.
        mode: String,
    },
    /// Asks to close an open epic: it enters the closing phase and keeps its state. The reason
    /// becomes a note of the operator, which wakes the skipper of an automatic epic; the skipper
    /// ends its closing work, then sets the epic merged. A second ask adds a note and keeps the
    /// first date. Reserved for the operator (code 2 for an agent); code 2 for an empty reason, a
    /// closed epic or a task that is not an epic.
    Close {
        /// Id or fingerprint of the epic.
        epic: String,
        /// Why the operator stops the epic; @file or @-.
        #[arg(long)]
        reason: String,
    },
    /// Keeps an epic open: it leaves the closing phase, with the note "Kept open.". Reserved for
    /// the operator (code 2 for an agent); code 2 for an epic that is not in the closing phase.
    Keep {
        /// Id or fingerprint of the epic.
        epic: String,
        /// Text added after "Kept open."; @file or @-.
        #[arg(long)]
        note: Option<String>,
    },
    /// Material for a milestone, without a model: due families outside the backlog, too-big refusals,
    /// too-complex refusals (count at refusal and today), backlogs per family, resumed, open epics.
    /// At most 10 entries per section, the strongest first, and the total of each section.
    Candidates(candidates::Args),
}

#[derive(Subcommand)]
enum TodoCmd {
    /// Adds a to-do for the operator. Prints its id. Code 3 if the same author has an open to-do
    /// with the same title on the same task (or URL). A to-do that names an epic or a subtask is
    /// for the operator and the skipper of the epic (code 2): another agent uses --ref <PR URL>.
    Add {
        /// Id or fingerprint of the task. Optional with --ref.
        task: Option<String>,
        /// send (a text to send as is) or do (an action outside the board, Markdown body).
        #[arg(long)]
        kind: String,
        /// One line, 160 characters at most.
        #[arg(long)]
        title: String,
        /// The text to send, or the steps and commands (8,000 characters at most); @file or @-.
        /// No secret.
        #[arg(long)]
        body: String,
        /// Where to send the text (a channel, a person), 160 characters at most.
        #[arg(long = "to", default_value = "")]
        target: String,
        /// http(s) URL of a to-do without a task. The URL of a PR tracked by a task attaches the
        /// to-do to that task.
        #[arg(long = "ref")]
        ref_url: Option<String>,
        /// A to-do that concerns no task and no URL (a daily chore of the operator). Not a
        /// shortcut: a to-do about a task goes on the task. Refused with a task or --ref.
        #[arg(long)]
        no_task: bool,
        /// Creates the to-do even when the skipper of a manual epic adds it on its epic. Only with
        /// the explicit confirmation of the operator. No other effect.
        #[arg(long)]
        force: bool,
        /// The operator pastes a result when marking it done (command output, link).
        #[arg(long)]
        result: bool,
    },
    /// Lists the to-dos, the oldest first.
    List {
        /// open, done, dropped or all.
        #[arg(long, default_value = "open")]
        state: String,
        /// To-dos of this task only (id or fingerprint).
        #[arg(long)]
        task: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Shows a to-do with its body and its result. Code 1 if unknown.
    Show {
        id: i64,
        #[arg(long)]
        json: bool,
    },
    /// Marks an open to-do done, with its result. Only the operator (code 2 otherwise).
    Done {
        id: i64,
        /// Result for the agent: free text, @file or @-. No secret.
        #[arg(long)]
        result: Option<String>,
    },
    /// Drops an open to-do that is no longer needed. The operator or its author (code 2 otherwise).
    Drop {
        id: i64,
        /// Why, for the history of the task.
        #[arg(long)]
        note: Option<String>,
    },
}

#[derive(Subcommand)]
enum SkillsCmd {
    /// Writes out/skills/ and out/routines/ read-only: the file of local/ replaces the file of the
    /// base at the same path, the contract (key contract of the registry) goes into each other skill,
    /// the variables (key vars of the config, skills_dir and memory_dir of local/harness.json) are
    /// replaced. Lists the replaced files of the base. With skills_dir in local/harness.json:
    /// one link per skill to out/skills/<skill>. Code 2 on a link conflict (real folder, link
    /// outside the root), left intact.
    Sync {
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum OutageCmd {
    /// Reports an outage. An open outage of the same tool is updated, not duplicated.
    Report {
        /// Tool: gh, slack, mcp:sentry, db-ro… (lower case, digits, ':._-').
        tool: String,
        /// One line: what does not work (no secret, no token value).
        #[arg(long)]
        problem: String,
        /// One line: what the operator must do ("gh auth login", "/mcp → Sentry").
        #[arg(long)]
        action: String,
    },
    /// Resolves the open outage of a tool (or its id). Code 1 if no open outage.
    Resolve {
        /// Tool or id of the outage.
        outage: String,
        /// One line: how the outage was seen fixed.
        #[arg(long, default_value = "")]
        note: String,
    },
    /// Lists the open outages.
    List {
        /// Includes the resolved outages, and a failed PR watch before its third failure in a row.
        #[arg(long)]
        all: bool,
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum ReviewCmd {
    /// Last review of each open PR: state (running, waiting, ok, gaps, failed), short sha, PR,
    /// task and reason. "stale" when the watch reads another head sha.
    List {
        /// Includes the merged and closed PRs.
        #[arg(long)]
        all: bool,
        #[arg(long)]
        json: bool,
    },
    /// Reviews of a PR, the most recent first, with the answer of the review pawn. Code 1 if the
    /// PR has none.
    Get {
        /// URL of the PR.
        url: String,
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum SignalCmd {
    /// Records a signal seen during the pass, even weak, even already tracked by a task. Author:
    /// the agent (--author). Two records of the same day keep the largest count. A muted signal (or
    /// family) is still recorded, and the output says it: "muted since <day> (...): stop noting it,
    /// exclude it at the source".
    Note {
        /// Fingerprint of the signal, same form as a task fingerprint (sentry:<ID>, dx:<tool>:<symptom>…).
        fingerprint: String,
        /// One line, 240 characters at most.
        #[arg(long)]
        title: String,
        /// http(s) link to the signal.
        #[arg(long = "ref")]
        ref_url: Option<String>,
        /// Family key, stable and deterministic ("" clears it).
        #[arg(long)]
        family: Option<String>,
        /// Count of the day (events of the period, messages…).
        #[arg(long, default_value_t = 1)]
        count: i64,
        /// Linked task (id or fingerprint).
        #[arg(long)]
        task: Option<String>,
        /// UTC day YYYY-MM-DD (tests, catch-up).
        #[arg(long, hide = true)]
        day: Option<String>,
        /// Backlog signal (a debt count seen every day): never due, neither the signal nor its family.
        /// A record without --backlog does not remove the mark.
        #[arg(long)]
        backlog: bool,
        /// JSON output: `muted`, `muted_at` and `muted_on` (`signal`, `family` or null) say whether
        /// the operator muted the signal or its family.
        #[arg(long)]
        json: bool,
    },
    /// Due signals and families: seen on enough days in the window, without a linked task, not muted, or
    /// whose linked task is paused for signals.resume_days days (7). A backlog is never
    /// due. A declined signal counts only the days after its decline. A closed linked task keeps
    /// the signal out, except an ignored task closed before a decline and a merged task whose
    /// outcome is persistent. Each JSON entry has `reason` (recurrence, family, resumed, declined,
    /// persistent; resumed: task_id, paused_days, seen_since_pause; persistent or declined after a
    /// closed task: task_id, task_state, closed_at), `declined_at` and `declines`.
    Due {
        /// Resident of the registry that records signals.
        #[arg(long)]
        agent: Option<String>,
        #[arg(long)]
        json: bool,
        /// Reference UTC day (tests).
        #[arg(long, hide = true)]
        today: Option<String>,
    },
    /// Records a new version of the annotation of a signal (fingerprint) or a family (key): what
    /// an agent knows about it, 2,000 characters at most, no secret. The same text writes nothing.
    /// Authors: a resident, skipper-<id> of an existing epic, or the operator (code 2 otherwise).
    /// Code 1 if the key is neither a signal nor a family.
    Annotate {
        /// Fingerprint of a signal, or key of a family.
        key: String,
        /// The text (`@file`, `@-` for stdin); it replaces the current annotation.
        #[arg(long, conflicts_with = "clear", required_unless_present = "clear")]
        body: Option<String>,
        /// Records an empty version: the signal has no annotation any more.
        #[arg(long)]
        clear: bool,
    },
    /// Signals seen in the last 14 days, with their state (weak, due, backlog, task, muted).
    List {
        /// Resident of the registry that records signals.
        #[arg(long)]
        agent: Option<String>,
        /// All signals, even old ones.
        #[arg(long)]
        all: bool,
        #[arg(long)]
        json: bool,
        #[arg(long, hide = true)]
        today: Option<String>,
    },
    /// A signal and the history of its days, or a family and its members, with the current
    /// annotation and its number of versions. Code 1 if the key is unknown.
    Show {
        /// Fingerprint of a signal, or key of a family.
        fingerprint: String,
        /// Prints every version of the annotation, with its author and its date.
        #[arg(long)]
        history: bool,
        #[arg(long)]
        json: bool,
        #[arg(long, hide = true)]
        today: Option<String>,
    },
    /// Declines a signal (fingerprint) or a family (key): "not now". It leaves the due list and
    /// comes back only when it is seen on enough days after the day of the decline. The text
    /// becomes its annotation. A decline after the close of a linked ignored task frees the signal
    /// from it. A new decline replaces the date. Each decline divides the strength: by 2 after one,
    /// by 3 after two. Authors of an annotation; code 2 for an empty
    /// text or an unknown key. Does not mute.
    Decline {
        /// Fingerprint of a signal, or key of a family.
        key: String,
        /// Why not now (`@file`, `@-` for stdin), 2,000 characters at most.
        #[arg(long)]
        body: String,
    },
    /// Mutes a signal (fingerprint) or a family (key): it stays counted, never due.
    /// Code 1 if the key is unknown.
    Mute { key: String },
    /// Unmutes a signal or a family.
    Unmute { key: String },
}

#[derive(Args)]
struct MemoryArgs {
    #[command(subcommand)]
    cmd: MemoryCmd,
    /// Reference date and time, ISO 8601 UTC (tests).
    #[arg(long, global = true, hide = true)]
    now: Option<String>,
}

#[derive(Subcommand)]
enum MemoryCmd {
    /// Writes an entry: a new version that replaces the text of the key. The same text with the
    /// same expiry writes nothing. A key that names a task, a signal or a family is refused
    /// (code 2): write it on the task or the signal.
    Set {
        /// One word without a space, 120 characters at most.
        key: String,
        /// The text, 2,000 characters at most (`@file`, `@-` for stdin). No secret.
        #[arg(long)]
        body: String,
        /// Expiry: an ISO date (2026-12-31) or <n>d from 1 to 365 (7d). Expired, the entry leaves
        /// `get` and `list`.
        #[arg(long)]
        expires: Option<String>,
        /// Agent of the memory: a resident or skipper-<id> (default: the author). Only the agent
        /// and the operator write it (code 2).
        #[arg(long)]
        agent: Option<String>,
    },
    /// Prints the current text of an entry. Code 1 if it does not exist, is removed or expired.
    Get {
        key: String,
        /// Agent of the memory (default: the author). Any agent reads any memory.
        #[arg(long)]
        agent: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Lists the current entries: agent, key, date, mark (stale, expiry), first line.
    List {
        /// Entries of this agent only.
        #[arg(long)]
        agent: Option<String>,
        /// Only the entries not written for 60 days: renew them or remove them.
        #[arg(long)]
        stale: bool,
        #[arg(long)]
        json: bool,
    },
    /// Removes an entry: an empty version, kept in the history. Code 1 if there is no entry.
    Rm {
        key: String,
        #[arg(long)]
        agent: Option<String>,
    },
    /// Every version of an entry, the most recent first. Code 1 if the key has none.
    History {
        key: String,
        #[arg(long)]
        agent: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Current entries of every agent whose key or text contains the text (ASCII case ignored).
    Search {
        text: String,
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum BackupAction {
    /// Writes backup/board.sql then runs backup.command ({file}: path of the dump). Nothing without
    /// a configured command. Refuses to overwrite a dump that has tasks with an empty database.
    Run {
        /// Backs up even an empty database.
        #[arg(long)]
        force: bool,
    },
    /// Restores an SQL dump into the database. Refuses if the local database has tasks and differs.
    Restore {
        /// Dump to restore (for example backup/board.sql).
        file: PathBuf,
        /// Replaces a database that is not empty. A copy is always kept in backup/.
        #[arg(long)]
        force: bool,
    },
    /// Configured command, last successful backup, difference with the database. Code 1 without a command.
    Status,
}

#[derive(Args, Default)]
pub struct FieldArgs {
    #[arg(long)]
    pub title: Option<String>,
    #[arg(long, value_parser = clap::builder::PossibleValuesParser::new(db::STATES))]
    pub state: Option<String>,
    /// Agent: a creates_tasks resident of the registry (residents.json), or skipper.
    #[arg(long, value_parser = agent_parser())]
    pub agent: Option<String>,
    #[arg(long, value_parser = clap::builder::PossibleValuesParser::new(db::COMPLEXITIES))]
    pub complexity: Option<String>,
    /// Emoji of the complexity, required outside easy.
    #[arg(long)]
    pub icon: Option<String>,
    /// One line: why this complexity.
    #[arg(long)]
    pub reason: Option<String>,
    /// Short description, 2 or 3 lines.
    #[arg(long)]
    pub summary: Option<String>,
    /// Current status, 2 or 3 lines.
    #[arg(long)]
    pub status: Option<String>,
    /// URL of the PR ("" to clear).
    #[arg(long)]
    pub pr: Option<String>,
    /// URL of the source GitHub issue ("" to clear).
    #[arg(long)]
    pub gh_issue: Option<String>,
    /// Emoji of an epic (agent skipper, without a parent), unique among the open epics (code 3).
    #[arg(long)]
    pub emoji: Option<String>,
    /// Marks the task as an investigation (unknown cause).
    #[arg(long, overrides_with = "no_investigation")]
    pub investigation: bool,
    #[arg(long)]
    pub no_investigation: bool,
    #[arg(long)]
    pub source: Option<String>,
    #[arg(long)]
    pub facts: Option<String>,
    #[arg(long)]
    pub expected: Option<String>,
    #[arg(long)]
    pub limits: Option<String>,
    #[arg(long)]
    pub out_of_scope: Option<String>,
    #[arg(long)]
    pub ranking: Option<String>,
    #[arg(long)]
    pub follow_up: Option<String>,
    /// Repo of the pawn: a key of `repos` in config.json ("": the default repo, cwd). A
    /// guest repo accepts only a task of the operator, or a subtask of one of the operator's
    /// epics created by its skipper (code 4 otherwise).
    #[arg(long)]
    pub repo: Option<String>,
    /// Markdown body with the sections ## Fingerprint … ## Follow-up ("-": standard input).
    #[arg(long)]
    pub body_file: Option<String>,
}

#[derive(Args)]
struct AddArgs {
    /// Stable and unique fingerprint (contract of the agents, Duplicates section).
    #[arg(long)]
    fingerprint: Option<String>,
    /// Parent epic (id or fingerprint): creates a subtask, of the agent skipper by default.
    /// Reserved for the operator and the skipper of the epic (code 2).
    #[arg(long)]
    parent: Option<String>,
    /// Closed simple task (merged or ignored, id or fingerprint) that the new task follows: a
    /// second try. The engine sets the fingerprint (<first fingerprint>#<rank>); the agent of the
    /// followed task by default. Only the arbiter and the operator (code 2); code 3 when the task
    /// already has a follow-up.
    #[arg(long)]
    follows: Option<String>,
    #[command(flatten)]
    fields: FieldArgs,
}

#[derive(Args)]
struct UpdateArgs {
    /// Id or fingerprint.
    task: String,
    #[command(flatten)]
    fields: FieldArgs,
    /// Text added to the history with the change.
    #[arg(long)]
    note: Option<String>,
    /// Refusal reason of an ignored task: duplicate, too-complex, too-big, out-of-scope,
    /// wrong, no-value, other ("" clears it). Refused (code 2) if the final state is not ignored.
    #[arg(long, value_parser = closed_reason_parser())]
    closed_reason: Option<String>,
}

fn closed_reason_parser() -> clap::builder::PossibleValuesParser {
    clap::builder::PossibleValuesParser::new(std::iter::once("").chain(db::CLOSED_REASONS))
}

/// Reads a text value: `@-` reads standard input, `@path` reads a file, otherwise the value.
pub fn read_text(value: &str) -> Result<String> {
    let raw = if value == "@-" {
        let mut s = String::new();
        std::io::stdin().read_to_string(&mut s)?;
        s
    } else if let Some(path) = value.strip_prefix('@') {
        std::fs::read_to_string(path)
            .map_err(|e| AppError::usage(format!("reading {path}: {e}")))?
    } else {
        return Ok(value.to_string());
    };
    Ok(raw.trim_matches('\n').to_string())
}

/// Result of a unit given by systemd to its stop hook (`success`, `oom-kill`, `signal`…): only
/// `[a-z-]`, 40 characters at most, else `unknown`. No free text enters the board.
fn service_result(raw: Option<&str>) -> String {
    match raw {
        Some(r)
            if !r.is_empty()
                && r.len() <= 40
                && r.bytes().all(|b| b.is_ascii_lowercase() || b == b'-') =>
        {
            r.to_string()
        }
        _ => "unknown".into(),
    }
}

fn main() -> ExitCode {
    let matches = Cli::command().get_matches();
    let cli = match Cli::from_arg_matches(&matches) {
        Ok(c) => c,
        Err(e) => e.exit(),
    };
    // `--author` typed on the command line, apart from the value that CSB_AGENT gives it.
    let typed = matches.value_source("author") == Some(clap::parser::ValueSource::CommandLine);
    let launched = std::env::var("CSB_AGENT")
        .ok()
        .filter(|v| !v.is_empty() && typed);
    if !matches!(cli.command, Command::Serve { .. }) {
        unsafe { libc::signal(libc::SIGPIPE, libc::SIG_DFL) };
    }
    match run(cli, launched.as_deref()) {
        Ok(code) => ExitCode::from(code),
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::from(e.code)
        }
    }
}

/// `csb init`: copies the starter, then creates the database. The starter comes first: a new
/// database takes one disabled schedule per collect source.
fn init(paths: &config::Paths) -> Result<()> {
    let path = paths.db();
    let new = !path.exists();
    let starter = config::copy_starter(paths)?;
    let mut conn = db::open(&path)?;
    if new {
        db::write(&mut conn, |tx| {
            db::seed_collectors(tx, &path, schedules::INIT_REASON)
        })?;
    }
    println!("{}: schema v{}", path.display(), db::SCHEMA_VERSION);
    println!("{starter}");
    Ok(())
}

/// `launched`: the value of `CSB_AGENT` when `--author` is also typed on the command line.
fn run(cli: Cli, launched: Option<&str>) -> Result<u8> {
    let paths = config::Paths::new(cli.root);
    install_registries(&paths, &cli.command)?;
    let author = cli.author;
    if !matches!(
        cli.command,
        Command::Init
            | Command::Backup { .. }
            | Command::AgentRun { .. }
            | Command::AgentEnd { .. }
            | Command::ScheduleExec { .. }
            | Command::Check { .. }
    ) {
        check_author(&paths, &author)?;
        if let Some(agent) = launched {
            check_launched_author(agent, &author)?;
        }
    }
    match cli.command {
        Command::Init => {
            init(&paths)?;
            Ok(0)
        }
        Command::Add(a) => {
            let mut fields = collect_fields(&a.fields)?;
            if let Some(e) = &a.fingerprint {
                fields.set("fingerprint", read_text(e)?);
            }
            let mut conn = db::open(&paths.db())?;
            if let Some(p) = &a.parent {
                fields.set_int("parent_id", db::resolve(&conn, p)?.id);
            }
            let added = match &a.follows {
                Some(f) => db::add_follow_up(&mut conn, f, fields, &author),
                None => db::add_task(&mut conn, fields, &author),
            };
            match added {
                Ok(id) => {
                    println!("{id}");
                    Ok(0)
                }
                Err(db::AddError::Duplicate(t)) => {
                    println!("{}\t{}\t{}", t.id, t.state, t.title);
                    Err(AppError::duplicate(format!(
                        "duplicate: the fingerprint already exists (task {})",
                        t.id
                    )))
                }
                Err(db::AddError::Other(e)) => Err(e),
            }
        }
        Command::Find { fingerprint, json } => {
            let conn = db::open(&paths.db())?;
            match db::find(&conn, &fingerprint)? {
                Some(t) if json => println!("{}", serde_json::to_string(&t)?),
                Some(t) => println!("{}\t{}\t{}", t.id, t.state, t.title),
                None => {
                    if json {
                        println!("null");
                    }
                    return Ok(EXIT_NOT_FOUND);
                }
            }
            Ok(0)
        }
        Command::Update(u) => {
            let mut fields = collect_fields(&u.fields)?;
            if let Some(r) = &u.closed_reason {
                fields.set("closed_reason", r.clone());
            }
            let note = u.note.as_deref().map(read_text).transpose()?;
            if fields.is_empty() && note.as_deref().unwrap_or("").is_empty() {
                return Err(AppError::usage("update: nothing to change"));
            }
            let mut conn = db::open(&paths.db())?;
            // The go-ahead of the operator on a proposed task launches its pawn at once.
            let go_ahead = db::is_operator(&author)
                && fields.text("state") == Some("ready")
                && db::resolve(&conn, &u.task).is_ok_and(|t| db::gives_go_ahead(&t, "ready"));
            let (id, changed) =
                db::update_task(&mut conn, &u.task, fields, &author, note.as_deref())?;
            let what = if changed.is_empty() {
                "no field changed".to_string()
            } else {
                changed.join(", ")
            };
            let plus = if note.is_some() { " + note" } else { "" };
            println!("{id}: {what}{plus}");
            if go_ahead {
                let cfg = config::Config::load(&paths)?;
                let pawn = agents::launch_on_go_ahead(&paths, &cfg, &mut conn, id, &author)?;
                println!("{}", pawn.line());
            }
            Ok(0)
        }
        Command::Pause { task, note } => {
            let note = note.as_deref().map(read_text).transpose()?;
            let mut conn = db::open(&paths.db())?;
            let (id, again) = db::pause(&mut conn, &task, &author, note.as_deref())?;
            if again {
                println!("{id}: pause extended");
            } else {
                println!("{id}: paused");
            }
            Ok(0)
        }
        Command::Resume { task, note } => {
            let note = note.as_deref().map(read_text).transpose()?;
            let mut conn = db::open(&paths.db())?;
            let (id, state) = db::resume(&mut conn, &task, &author, note.as_deref())?;
            println!("{id}: {state}");
            Ok(0)
        }
        Command::Event(EventArgs {
            read: Some(EventCmd::Get { id, json }),
            ..
        }) => {
            let conn = db::open(&paths.db())?;
            let e = db::event_by_id(&conn, id)?;
            if json {
                println!("{}", serde_json::to_string_pretty(&e)?);
            } else {
                println!("{}", text::event_text(&e));
            }
            Ok(0)
        }
        Command::Event(EventArgs {
            task,
            kind,
            body,
            at,
            source_ref,
            ..
        }) => {
            let (Some(task), Some(body)) = (task, body) else {
                return Err(AppError::usage("event needs a task and --body"));
            };
            let body = read_text(&body)?;
            if body.trim().is_empty() {
                return Err(AppError::usage("event needs --body"));
            }
            if db::ENGINE_KINDS.contains(&kind.as_str()) {
                return Err(AppError::usage(format!(
                    "--kind: '{kind}' is a kind that only the engine writes; reserved kinds: {}",
                    db::ENGINE_KINDS.join(", ")
                )));
            }
            let mut conn = db::open(&paths.db())?;
            let (id, added) = db::add_event_to(
                &mut conn,
                &task,
                &kind,
                &body,
                &author,
                at.as_deref(),
                source_ref.as_deref(),
            )?;
            if added {
                println!("{id}: event {} added", kind);
            } else {
                println!("{id}: event already present (source_ref), nothing added");
            }
            Ok(0)
        }
        Command::EventEdit { id, body } => {
            let body = read_text(&body)?;
            let mut conn = db::open(&paths.db())?;
            let task = db::edit_note(&mut conn, id, &body, &author)?;
            println!("{task}: note {id} edited");
            Ok(0)
        }
        Command::List {
            all,
            state,
            agent,
            parent,
            no_epics,
            json,
        } => {
            let conn = db::open(&paths.db())?;
            if let Some(a) = &agent {
                let mut valid = residents::get().task_agents();
                valid.push(db::SKIPPER);
                if !valid.contains(&a.as_str()) && !db::carries(&conn, db::Carried::TaskAgent, a)? {
                    return Err(refused("--agent", a, &valid));
                }
            }
            let scope = match (&parent, no_epics) {
                (Some(p), _) => db::Scope::Children(db::resolve(&conn, p)?.id),
                (None, true) => db::Scope::NoEpics,
                (None, false) => db::Scope::All,
            };
            let tasks = db::list(&conn, &state, all, agent.as_deref(), scope)?;
            if json {
                println!("{}", serde_json::to_string_pretty(&tasks)?);
            } else {
                print!("{}", text::list_table(&tasks));
            }
            Ok(0)
        }
        Command::Show {
            task,
            brief,
            reader,
            json,
        } => {
            let conn = db::open(&paths.db())?;
            let t = db::resolve(&conn, &task)?;
            let events = db::events_of(&conn, t.id)?;
            let questions = db::open_questions_of_task(&conn, t.id)?;
            let brief = if brief {
                Some(brief_since(&conn, reader.as_deref(), &author)?)
            } else {
                None
            };
            let children = if t.is_epic() {
                db::list(&conn, &[], true, None, db::Scope::Children(t.id))?
            } else {
                Vec::new()
            };
            let parent = t
                .parent_id
                .map(|p| db::get(&conn, p))
                .transpose()?
                .flatten();
            // Signals linked to the task, in the short view only.
            let linked = match &brief {
                Some(_) => {
                    let rules = config::SignalRules::load(&paths)?;
                    let reg = signals::compute(&conn, &rules, signals::today())?;
                    signals::of_task(&reg, &t).into_iter().cloned().collect()
                }
                None => Vec::new(),
            };
            if json {
                let mut v = serde_json::to_value(&t)?;
                if brief.is_some() {
                    v["signals"] = text::linked_signals_json(&linked);
                }
                v["events"] = match &brief {
                    Some((reader, since)) => {
                        v["brief"] = serde_json::json!({ "reader": reader, "last_pass": since });
                        text::brief_events_json(&events, since.as_deref())
                    }
                    None => serde_json::to_value(&events)?,
                };
                if t.is_epic() {
                    v["children"] = serde_json::to_value(&children)?;
                }
                v["questions"] = text::questions_json(&questions, brief.is_some());
                println!("{}", serde_json::to_string_pretty(&v)?);
            } else {
                if let Some(p) = &parent {
                    println!("Epic: #{} {} {}", p.id, p.emoji, p.title);
                }
                match &brief {
                    Some((_, since)) => {
                        println!("{}", text::brief_text(&t, &events, since.as_deref()));
                        if !linked.is_empty() {
                            println!("{}", text::linked_signals_text(&linked));
                        }
                    }
                    None => println!("{}", text::task_text(&t, &events)),
                }
                if let Some(e) = db::earlier_try(&conn, &t)? {
                    println!("{}", text::earlier_try_text(&e, true));
                }
                if let Some(n) = t.followed_by {
                    println!("\nFollowed by: task #{n}");
                }
                if !questions.is_empty() {
                    println!("{}", text::questions_text(&questions, brief.is_some()));
                }
                if t.is_epic() {
                    println!("{}", text::epic_children_text(&children));
                }
            }
            Ok(0)
        }
        Command::Launch { task, mode } => {
            let cfg = config::Config::load(&paths)?;
            let mut conn = db::open(&paths.db())?;
            let t = db::resolve(&conn, &task)?;
            db::check_epic_writer(&conn, &t, &author, db::Write::Launch)?;
            let out = agents::launch_asked(&paths, &cfg, &mut conn, t.id, &mode, &author)?;
            println!("{}", serde_json::to_string(&out)?);
            Ok(0)
        }
        Command::Slots { json } => {
            let cfg = config::Config::load(&paths)?;
            let conn = db::open(&paths.db())?;
            let s = db::slots(&conn, cfg.open_prs_max)?;
            if json {
                println!("{}", serde_json::to_string_pretty(&s)?);
            } else {
                println!("{}", s.line());
            }
            Ok(0)
        }
        Command::Events {
            by_operator,
            since,
            since_last,
            json,
        } => {
            let conn = db::open(&paths.db())?;
            let since = match (since, since_last) {
                (Some(d), _) => Some(db::check_date(&d)?),
                (None, Some(agent)) => {
                    check_pass_filter(&conn, &agent, "--since-last")?;
                    db::last_pass_at(&conn, &agent, current_session().as_deref())?
                }
                (None, None) => None,
            };
            let list = db::events_since(&conn, since.as_deref(), by_operator)?;
            if json {
                println!("{}", serde_json::to_string_pretty(&list)?);
            } else {
                print!("{}", text::events_table(&list));
            }
            Ok(0)
        }
        Command::Epic(cmd) => epic(&paths, cmd, &author),
        Command::Admiral => admiral(&paths),
        Command::Tick { dry_run, now } => {
            let cfg = config::Config::load(&paths)?;
            let now = now
                .map(|n| {
                    chrono::DateTime::parse_from_rfc3339(&n)
                        .map(|d| d.with_timezone(&chrono::Utc))
                        .map_err(|e| AppError::usage(format!("--now: an ISO 8601 date ({e})")))
                })
                .transpose()?;
            wakes::run(&paths, &cfg, &author, dry_run, now)
        }
        Command::Wakes {
            cmd: Some(WakesCmd::Ask { id, pass, json }),
            ..
        } => {
            let pass = wakes::Pass::parse(&pass)?;
            let mut conn = db::open(&paths.db())?;
            if db::get(&conn, id)?.is_none() {
                return Err(AppError::not_found(format!("task not found: {id}")));
            }
            // The route answers 404 without the unblock resident; the command answers 2.
            let asked = wakes::ask(&mut conn, id, pass, &author).map_err(|e| AppError {
                code: EXIT_USAGE,
                message: e.message,
            })?;
            if json {
                println!("{}", serde_json::to_string(&asked)?);
            } else if asked.queued {
                println!("queued: wake {}", asked.wake_id);
            } else {
                println!("already queued: wake {}", asked.wake_id);
            }
            Ok(0)
        }
        Command::Wakes {
            cmd: None,
            past,
            json,
        } => {
            let conn = db::open(&paths.db())?;
            if past {
                let list = wakes::bulks(&conn)?;
                if json {
                    println!("{}", serde_json::to_string_pretty(&list)?);
                } else {
                    print!("{}", wakes::text_past(&list));
                }
                return Ok(0);
            }
            if json {
                let cfg = config::Config::load(&paths)?;
                let now = chrono::Utc::now();
                let local = now.with_timezone(&chrono::Local).naive_local();
                let list = wakes::holds(&conn, &cfg, now, local)?;
                println!("{}", serde_json::to_string_pretty(&list)?);
            } else {
                print!("{}", wakes::text(&wakes::pending(&conn)?));
            }
            Ok(0)
        }
        Command::Schedule(cmd) => schedule(&paths, cmd, &author),
        Command::ScheduleExec { run } => {
            schedules::exec(&paths, &run)?;
            Ok(0)
        }
        Command::Outage(cmd) => outage(&paths, cmd, &author),
        Command::Review(cmd) => review(&paths, cmd),
        Command::Health { .. } => Err(AppError::usage(
            "csb health is removed: the review pawns write a verdict per PR and per sha. \
             Read it with csb review get <PR URL> or csb review list.",
        )),
        Command::Signal(cmd) => signal(&paths, cmd, &author),
        Command::Memory(args) => memory_cmd(&paths, args, &author),
        Command::LastPass { agent, json } => {
            let conn = db::open(&paths.db())?;
            check_pass_filter(&conn, &agent, "last-pass agent")?;
            match db::last_pass(&conn, &agent, current_session().as_deref())? {
                Some(p) if json => println!("{}", serde_json::to_string_pretty(&p)?),
                Some(p) => println!("{}", p.at),
                None => {
                    if json {
                        println!("null");
                    }
                    eprintln!("{agent}: no pass published");
                    return Ok(EXIT_NOT_FOUND);
                }
            }
            Ok(0)
        }
        Command::Pass {
            agent,
            summary,
            quiet,
            session,
        } => {
            if summary.is_none() && !quiet {
                return Err(AppError::usage(
                    "pass needs --summary \"…\" (the pass did work) or --quiet (nothing to do)",
                ));
            }
            let session = match session {
                Some(s) => Some(s).filter(|s| !s.is_empty()),
                None => current_session(),
            };
            let summary = match summary {
                Some(s) => read_text(&s)?,
                None => String::new(),
            };
            let outcome = if quiet {
                db::PassOutcome::Quiet
            } else {
                db::PassOutcome::Work
            };
            let mut conn = db::open(&paths.db())?;
            check_pass_agent(&conn, &agent)?;
            let id = db::publish_pass(
                &mut conn,
                &agent,
                &summary,
                session.as_deref(),
                Some(outcome),
            )?;
            println!("{id}: pass {agent} published ({})", outcome.name());
            Ok(0)
        }
        Command::Lock { key, ttl_min, note } => {
            let mut conn = db::open(&paths.db())?;
            db::check_lock_writer(&conn, &key, &author)?;
            match db::take_lock(&mut conn, &key, ttl_min, &read_text(&note)?, &author)? {
                Ok(l) => {
                    println!("lock taken: {} (expires {})", l.key, l.expires_at);
                    if key.starts_with("pass:") {
                        skills::at_lock(&paths, &mut conn, residents::get(), &author);
                    }
                    Ok(0)
                }
                Err(held) => {
                    let l = &held.lock;
                    println!("{}\t{}\t{}\t{}", l.author, l.at, l.expires_at, l.note);
                    Err(AppError {
                        code: EXIT_LOCKED,
                        message: held.message(),
                    })
                }
            }
        }
        Command::Unlock { key } => {
            let mut conn = db::open(&paths.db())?;
            db::check_lock_writer(&conn, &key, &author)?;
            match db::release_lock(&mut conn, &key)? {
                Some(removed) => println!("lock removed: {removed}"),
                None => println!("no lock: {key}"),
            }
            Ok(0)
        }
        Command::Repos { pr, json } => {
            let reg = repos::get();
            let picked: Vec<(&str, &repos::Repo)> = match pr.as_deref() {
                Some(url) => vec![reg.for_pr_url(url).ok_or_else(|| {
                    AppError::not_found(format!("no repo of the registry for this URL: {url}"))
                })?],
                None => reg.repos.iter().map(|(k, r)| (k.as_str(), r)).collect(),
            };
            if json {
                let list: Vec<serde_json::Value> = picked
                    .iter()
                    .map(|(k, r)| {
                        serde_json::json!({ "key": k, "default": *k == reg.default,
                            "github": r.github(), "status": r.status, "base": r.base(),
                            "path": config::expand_home(&r.path), "conventions": r.conventions })
                    })
                    .collect();
                println!("{}", serde_json::to_string_pretty(&list)?);
            } else {
                for (k, r) in picked {
                    let status = if *k == *reg.default {
                        format!("{} (default)", r.status)
                    } else {
                        r.status.clone()
                    };
                    println!(
                        "{k}\t{}\t{status}\t{}\t{}",
                        r.github(),
                        r.base(),
                        config::expand_home(&r.path).display()
                    );
                }
            }
            Ok(0)
        }
        Command::Locks { for_key, json } => {
            let conn = db::open(&paths.db())?;
            let list = match for_key {
                Some(k) => db::locks_for(&conn, &k)?,
                None => db::locks(&conn)?,
            };
            if json {
                println!("{}", serde_json::to_string_pretty(&list)?);
            } else {
                for l in list {
                    println!(
                        "{}\t{}\t{}\t{}\t{}",
                        l.key, l.author, l.at, l.expires_at, l.note
                    );
                }
            }
            Ok(0)
        }
        Command::Ask {
            task,
            question,
            detail,
            options,
            recommended,
            ref_url,
            signal,
            todo,
        } => {
            let detail = detail.as_deref().map(read_text).transpose()?;
            let mut conn = db::open(&paths.db())?;
            match db::ask_question(
                &mut conn,
                task.as_deref(),
                ref_url.as_deref(),
                &read_text(&question)?,
                detail.as_deref().unwrap_or(""),
                &options,
                recommended,
                todo,
                signal.as_deref(),
                &author,
            )? {
                Ok(id) => {
                    println!("{id}");
                    Ok(0)
                }
                Err(id) => {
                    println!("{id}");
                    Err(AppError::duplicate(format!(
                        "duplicate: the same question is still open (question {id})"
                    )))
                }
            }
        }
        Command::Questions {
            by,
            state,
            all,
            json,
        } => {
            let conn = db::open(&paths.db())?;
            if let Some(b) = &by {
                check_question_author(&paths, &conn, b)?;
            }
            let states: Vec<String> = if all {
                db::QUESTION_STATES.iter().map(|s| s.to_string()).collect()
            } else {
                state
            };
            let list = db::questions(&conn, &states, by.as_deref())?;
            if json {
                println!("{}", serde_json::to_string_pretty(&list)?);
            } else {
                for q in list {
                    let target = match (q.task_id, q.ref_url.as_ref().or(q.signal.as_ref())) {
                        (Some(t), _) => t.to_string(),
                        (None, Some(u)) => u.clone(),
                        (None, None) => String::new(),
                    };
                    let answer = q.answer.as_deref().unwrap_or("");
                    println!(
                        "{}\t{}\t{}\t{}\t{}\t{}",
                        q.id,
                        q.state,
                        q.author,
                        target,
                        q.question,
                        answer.split_whitespace().collect::<Vec<_>>().join(" ")
                    );
                }
            }
            Ok(0)
        }
        Command::Answer { id, option, text } => {
            let text = text.as_deref().map(read_text).transpose()?;
            let mut conn = db::open(&paths.db())?;
            db::answer_question(&mut conn, id, option, text.as_deref(), &author)?;
            println!("{id}: answer recorded");
            Ok(0)
        }
        Command::Ack { id } => {
            let mut conn = db::open(&paths.db())?;
            if db::handle_question(&mut conn, id, &author)? {
                println!("{id}: answer handled");
            } else {
                println!("{id}: answer already handled");
            }
            Ok(0)
        }
        Command::Unask { id } => {
            let mut conn = db::open(&paths.db())?;
            db::withdraw_question(&mut conn, id, &author)?;
            println!("{id}: question withdrawn");
            Ok(0)
        }
        Command::Todo(cmd) => todo(&paths, cmd, &author),
        Command::Serve {
            port,
            idle_minutes,
            idle_seconds,
        } => {
            let cfg = config::Config::load(&paths)?;
            let idle = std::time::Duration::from_secs(idle_seconds.unwrap_or(idle_minutes * 60));
            server::serve(&paths, cfg, port, idle)?;
            Ok(0)
        }
        Command::Backup { action } => {
            let (out, code) = match action {
                BackupAction::Run { force } => {
                    let cfg = config::BackupConfig::load(&paths)?;
                    (backup::run(&paths, &cfg, force, &author)?, 0)
                }
                BackupAction::Restore { file, force } => {
                    (backup::restore(&paths, &file, force)?, 0)
                }
                BackupAction::Status => {
                    let cfg = config::BackupConfig::load(&paths)?;
                    let code = if cfg.command.is_some() { 0 } else { 1 };
                    (backup::status(&paths, &cfg)?, code)
                }
            };
            println!("{}", out.trim_end());
            Ok(code)
        }
        Command::AgentRun { run } => {
            agents::agent_run(&paths, &run)?;
            Ok(0)
        }
        Command::AgentEnd { run } => {
            let result = service_result(std::env::var("SERVICE_RESULT").ok().as_deref());
            // A failing stop hook must not change the result of the unit: the error goes to the
            // journal and the code stays 0.
            match agents::agent_end(&paths, &run, &result) {
                Ok(true) => println!("{}: closed after unit result {result}", run.display()),
                Ok(false) => {}
                Err(e) => eprintln!("error: agent-end {}: {e}", run.display()),
            }
            Ok(0)
        }
        Command::Collect(a) => collect::run(&paths, a, &author),
        Command::Skills(SkillsCmd::Sync { json }) => skills_sync(&paths, json),
        Command::Outcome(a) => outcome::run(&paths, a, &author),
        Command::Report(a) => report::run(&paths, a, &author),
        Command::Check { json } => {
            let report = check::run(&paths);
            if json {
                println!("{}", report.json());
            } else {
                print!("{}", report.text());
            }
            Ok(if report.has_errors() { EXIT_USAGE } else { 0 })
        }
    }
}

/// `csb schedule`: the reads, the writes and the run of a schedule.
fn schedule(paths: &config::Paths, cmd: ScheduleCmd, author: &str) -> Result<u8> {
    let now = chrono::Utc::now();
    let tz = chrono::Local;
    let mut conn = db::open(&paths.db())?;
    match cmd {
        ScheduleCmd::List { target, all, json } => {
            let list = schedules::list(&conn, target.as_deref(), all, now, &tz)?;
            if json {
                println!("{}", serde_json::to_string_pretty(&list)?);
            } else {
                print!("{}", schedules::text(&list));
            }
        }
        ScheduleCmd::Add {
            resident,
            skipper,
            collector,
            job,
            cron,
            at,
            reason,
            model,
            disabled,
        } => {
            let targets: Vec<(&str, String)> = [
                ("resident", resident),
                ("skipper", skipper),
                ("collector", collector),
                ("job", job),
            ]
            .into_iter()
            .filter_map(|(k, v)| v.map(|v| (k, v)))
            .collect();
            let [(kind, target)] = targets.as_slice() else {
                return Err(AppError::usage(
                    "schedule add: one target: --resident <id>, --skipper <epic id>, \
                     --collector <source> or --job <name>",
                ));
            };
            let cfg = config::Config::load(paths)?;
            let new = schedules::New {
                kind: kind.to_string(),
                target: target.clone(),
                cron,
                at,
                reason: read_text(&reason)?,
                enabled: !disabled,
                model,
            };
            let id = schedules::add(paths, &cfg, &mut conn, &new, author, now, &tz)?;
            println!("{id}");
        }
        ScheduleCmd::Show { id, json } => {
            let s = schedules::get(&conn, id)?
                .ok_or_else(|| AppError::not_found(format!("schedule not found: {id}")))?;
            let v = schedules::view(s, now, &tz);
            if json {
                println!("{}", serde_json::to_string_pretty(&v)?);
            } else {
                print!("{}", schedules::show_text(&v));
            }
        }
        ScheduleCmd::Enable { id } | ScheduleCmd::Disable { id } => {
            let on = matches!(cmd, ScheduleCmd::Enable { .. });
            let changed = schedules::set_enabled(&mut conn, id, on, author, now)?;
            let state = if on { "enabled" } else { "disabled" };
            if changed {
                println!("{id}: {state}");
            } else {
                println!("{id}: already {state}");
            }
        }
        ScheduleCmd::Rm { id } => {
            schedules::remove(&mut conn, id, author)?;
            println!("{id}: removed");
        }
        ScheduleCmd::Run { id, json } => {
            let cfg = config::Config::load(paths)?;
            let f = schedules::run_now(paths, &cfg, &mut conn, id, author, now)?;
            if json {
                println!("{}", serde_json::to_string(&f)?);
            } else {
                println!("{id}: {}: {}", f.result, f.detail);
            }
        }
    }
    Ok(0)
}

/// Reads the registries of the residents and of the repos and installs them. `init`, `backup`,
/// `agent-run` and `check` run without them: an unreadable registry blocks neither the database,
/// nor the backup, nor the end of an agent, and `check` reports it.
fn install_registries(paths: &config::Paths, command: &Command) -> Result<()> {
    let optional = matches!(
        command,
        Command::Init
            | Command::Backup { .. }
            | Command::AgentRun { .. }
            | Command::AgentEnd { .. }
            | Command::ScheduleExec { .. }
            | Command::Check { .. }
    );
    match residents::Residents::load(paths) {
        Ok(t) => residents::install(t),
        Err(e) if !optional => return Err(e),
        Err(_) => {}
    }
    match repos::Registry::load(paths) {
        Ok(r) => repos::install(r),
        Err(e) if !optional => return Err(e),
        Err(_) => {}
    }
    Ok(())
}

/// The author of a write is a name of the engine, a resident id or routine, a name of the config
/// key `authors`, or the agent of a launch. The config is read only for a name outside the
/// registry.
fn check_author(paths: &config::Paths, author: &str) -> Result<()> {
    let reg = residents::get();
    if reg.author_ok(author, &[]) {
        return Ok(());
    }
    let authors = config::load_authors(paths)?;
    if reg.author_ok(author, &authors) {
        return Ok(());
    }
    Err(refused(
        "--author (or CSB_AGENT)",
        author,
        &reg.author_forms(&authors),
    ))
}

/// In a session that the engine launched (`CSB_AGENT`), `--author` names the same agent: the same
/// name, or the resident of the routine that the variable names (the routine prompt signs with the
/// resident id). Code 2 otherwise: a launched agent signs with its own name. Not an
/// authentication: a process without the variable signs what it wants.
fn check_launched_author(agent: &str, author: &str) -> Result<()> {
    if agent == author {
        return Ok(());
    }
    let reg = residents::get();
    let routine_of = reg
        .residents
        .iter()
        .find(|r| r.routine_name() == agent)
        .is_some_and(|r| r.id == author);
    if routine_of {
        return Ok(());
    }
    Err(AppError::usage(format!(
        "--author {author}: this session is {agent} (CSB_AGENT); sign with your own name: \
         --author {agent}, or leave --author out"
    )))
}

/// `questions --by`: an author of `check_author`, or an author that a question carries.
fn check_question_author(
    paths: &config::Paths,
    conn: &rusqlite::Connection,
    by: &str,
) -> Result<()> {
    let reg = residents::get();
    if reg.author_ok(by, &[]) || db::carries(conn, db::Carried::QuestionAuthor, by)? {
        return Ok(());
    }
    let authors = config::load_authors(paths)?;
    if reg.author_ok(by, &authors) {
        return Ok(());
    }
    Err(refused("--by", by, &reg.author_forms(&authors)))
}

/// Id `<n>` of an agent `skipper-<n>`.
fn skipper_epic(agent: &str) -> Option<i64> {
    agent
        .strip_prefix("skipper-")
        .filter(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
        .and_then(|n| n.parse().ok())
}

/// Reader of `show --brief` and the date of its last pass, outside the current session. An explicit
/// `--reader` follows `check_pass_filter` (code 2); the author by default reads as an agent without a
/// pass when it publishes none (the operator, `cli`).
fn brief_since(
    conn: &rusqlite::Connection,
    reader: Option<&str>,
    author: &str,
) -> Result<(String, Option<String>)> {
    let since = match reader {
        Some(r) => {
            check_pass_filter(conn, r, "--reader")?;
            db::last_pass_at(conn, r, current_session().as_deref())?
        }
        None if check_pass_filter(conn, author, "--reader").is_ok() => {
            db::last_pass_at(conn, author, current_session().as_deref())?
        }
        None => None,
    };
    Ok((reader.unwrap_or(author).to_string(), since))
}

/// `events --since-last`, `last-pass`, `show --reader`: an agent that publishes passes, or an agent
/// that a pass carries. `input` names the refused input.
fn check_pass_filter(conn: &rusqlite::Connection, agent: &str, input: &str) -> Result<()> {
    let reg = residents::get();
    let mut valid: Vec<String> = vec!["skipper-<epic id> (skipper-12)".into()];
    valid.extend(
        [
            admiral::AGENT,
            residents::COLLECTOR_ROLE,
            residents::AUDITOR_ROLE,
        ]
        .map(String::from),
    );
    valid.extend(reg.pass_agents().into_iter().map(String::from));
    if skipper_epic(agent).is_some()
        || valid.iter().any(|v| v == agent)
        || db::carries(conn, db::Carried::PassAgent, agent)?
    {
        return Ok(());
    }
    Err(refused(input, agent, &valid))
}

/// `pass <agent>`: a routine of a resident, or `skipper-<id>` of an existing epic.
fn check_pass_agent(conn: &rusqlite::Connection, agent: &str) -> Result<()> {
    let routines = residents::get().routines();
    if routines.contains(&agent) {
        return Ok(());
    }
    if let Some(id) = skipper_epic(agent) {
        if db::get(conn, id)?.is_some_and(|t| t.is_epic()) {
            return Ok(());
        }
    }
    let mut valid: Vec<String> = routines.into_iter().map(String::from).collect();
    valid.push("skipper-<epic id> of an existing epic (skipper-12)".into());
    Err(refused("pass agent", agent, &valid))
}

/// Session of the agent that calls `csb`: the session launched by the board, otherwise the session of the desktop
/// app, otherwise the session of the CLI. An invalid value is ignored.
fn current_session() -> Option<String> {
    [
        "CSB_SESSION",
        "CLAUDE_CODE_HOST_SESSION_ID",
        "CLAUDE_CODE_SESSION_ID",
    ]
    .iter()
    .filter_map(|k| std::env::var(k).ok())
    .find(|v| db::check_session(v).is_ok())
}

fn epic(paths: &config::Paths, cmd: EpicCmd, author: &str) -> Result<u8> {
    let mut conn = db::open(&paths.db())?;
    match cmd {
        EpicCmd::Add {
            title,
            emoji,
            source,
            notes,
        } => {
            let notes = read_text(&notes)?;
            match db::add_epic(&mut conn, &title, &emoji, &source, &notes, author) {
                Ok(id) => println!("{id}"),
                Err(db::AddError::Duplicate(t)) => {
                    println!("{}\t{}\t{}", t.id, t.state, t.title);
                    return Err(AppError::duplicate(format!(
                        "duplicate: an epic already has this source (task {})",
                        t.id
                    )));
                }
                Err(db::AddError::Other(e)) => return Err(e),
            }
        }
        EpicCmd::Launch { epic } => {
            let cfg = config::Config::load(paths)?;
            let t = db::resolve(&conn, &epic)?;
            db::check_epic_writer(&conn, &t, author, db::Write::Launch)?;
            let id = t.id;
            let out = agents::launch_skipper(
                paths,
                &cfg,
                &mut conn,
                id,
                "manual launch from the command line",
                None,
                author,
            )?;
            println!("{}", serde_json::to_string(&out)?);
        }
        EpicCmd::Validate { epic, note } => {
            let t = db::resolve(&conn, &epic)?;
            if !t.is_epic() || t.state != "proposed" {
                return Err(AppError::usage(format!(
                    "task {} is not an epic in preparation (state {})",
                    t.id, t.state
                )));
            }
            let note = note.as_deref().map(read_text).transpose()?;
            let note = note.unwrap_or_else(|| format!("Plan approved by {author}."));
            let mut f = db::Fields::default();
            f.set("state", "ready");
            db::update_task(&mut conn, &t.id.to_string(), f, author, Some(&note))?;
            println!("{}: plan approved", t.id);
        }
        EpicCmd::SkipperMode { epic, mode } => {
            let (id, changed) = db::set_skipper_mode(&mut conn, &epic, &mode, author)?;
            if changed {
                println!("{id}: skipper mode {mode}");
            } else {
                println!("{id}: skipper mode already {mode}");
            }
        }
        EpicCmd::Close { epic, reason } => {
            let reason = read_text(&reason)?;
            let (id, again) = db::close_epic(&mut conn, &epic, &reason, author)?;
            if again {
                println!("{id}: already closing, note added");
            } else {
                println!("{id}: closing asked");
            }
        }
        EpicCmd::Keep { epic, note } => {
            let note = note.as_deref().map(read_text).transpose()?;
            let id = db::keep_epic(&mut conn, &epic, note.as_deref(), author)?;
            println!("{id}: kept open");
        }
        EpicCmd::Candidates(args) => {
            let rules = config::SignalRules::load(paths)?;
            let today = day_or_today(args.today.as_deref())?;
            let out = candidates::gather(&conn, &rules, today)?;
            if args.json {
                println!("{}", serde_json::to_string_pretty(&out)?);
            } else {
                print!("{}", candidates::text(&out));
            }
        }
    }
    Ok(0)
}

fn admiral(paths: &config::Paths) -> Result<u8> {
    let cfg = config::Config::load(paths)?;
    let mut conn = db::open(&paths.db())?;
    let tour = admiral::tour(paths, &cfg, &mut conn)?;
    for line in &tour.lines {
        println!("{line}");
    }
    println!("{}", tour.summary);
    Ok(if tour.failed { EXIT_USAGE } else { 0 })
}

/// Agent of a task: a resident of the registry, or `skipper`. The value is checked at
/// write time (`db::validate`), against the registry read at run time.
fn agent_parser() -> clap::builder::NonEmptyStringValueParser {
    clap::builder::NonEmptyStringValueParser::new()
}

fn review(paths: &config::Paths, cmd: ReviewCmd) -> Result<u8> {
    let conn = db::open(&paths.db())?;
    match cmd {
        ReviewCmd::List { all, json } => {
            let list = reviews::latest(&conn, all)?;
            if json {
                println!("{}", serde_json::to_string_pretty(&list)?);
            } else {
                for r in list {
                    println!("{}", r.line());
                }
            }
        }
        ReviewCmd::Get { url, json } => {
            let list = reviews::of_pr(&conn, &url)?;
            if list.is_empty() {
                if json {
                    println!("[]");
                }
                eprintln!("no review: {}", url.trim());
                return Ok(EXIT_NOT_FOUND);
            }
            if json {
                println!("{}", serde_json::to_string_pretty(&list)?);
            } else {
                for r in list {
                    println!("{}\t{}", r.line(), r.launched_at);
                    if !r.detail.is_empty() {
                        println!("{}\n", r.detail);
                    }
                }
            }
        }
    }
    Ok(0)
}

fn day_or_today(day: Option<&str>) -> Result<chrono::NaiveDate> {
    day.map(signals::parse_day)
        .transpose()
        .map(|d| d.unwrap_or_else(signals::today))
}

fn signal_line(v: &signals::SignalView) -> String {
    format!(
        "{}\t{}\t{}\t{}/{}\t{}/14\tstrength {}\t{}\t{}",
        v.signal.id,
        v.signal.agent,
        v.state,
        v.seen,
        v.thresholds.window_days,
        v.seen14,
        v.strength,
        v.signal.fingerprint,
        v.signal.title
    )
}

fn signal(paths: &config::Paths, cmd: SignalCmd, author: &str) -> Result<u8> {
    let rules = config::SignalRules::load(paths)?;
    let mut conn = db::open(&paths.db())?;
    match cmd {
        SignalCmd::Note {
            fingerprint,
            title,
            ref_url,
            family,
            count,
            task,
            day,
            backlog,
            json,
        } => {
            let title = read_text(&title)?;
            let (s, n) = signals::note_by(
                &mut conn,
                &signals::Note {
                    fingerprint: &fingerprint,
                    title: &title,
                    ref_url: ref_url.as_deref(),
                    family: family.as_deref(),
                    count,
                    task: task.as_deref(),
                    day: day_or_today(day.as_deref())?,
                    backlog,
                },
                author,
                &rules,
            )?;
            let mute = signals::mute_of(&conn, &s)?;
            if json {
                let v = serde_json::json!({
                    "id": s.id, "fingerprint": s.fingerprint, "family": s.family,
                    "last_day": s.last_day, "count": n, "muted": mute.is_some(),
                    "muted_at": mute.as_ref().map(|m| &m.at),
                    "muted_on": mute.as_ref().map(|m| m.on),
                });
                println!("{}", serde_json::to_string_pretty(&v)?);
            } else {
                println!(
                    "{}: signal {} recorded (last day {}, count of the day {n})",
                    s.id, s.fingerprint, s.last_day
                );
                if let Some(m) = mute {
                    println!("{}", m.line());
                }
            }
        }
        SignalCmd::Due { agent, json, today } => {
            agent.as_deref().map(signals::check_noter).transpose()?;
            let reg = signals::compute(&conn, &rules, day_or_today(today.as_deref())?)?;
            let due = signals::due(&reg, agent.as_deref());
            if json {
                println!("{}", serde_json::to_string_pretty(&due)?);
            } else {
                for d in due {
                    let key = d["fingerprint"].as_str().or(d["family"].as_str());
                    let what = match d["kind"].as_str() {
                        Some("family") => {
                            format!("{} fingerprints in {} days", d["active"], d["window"])
                        }
                        _ => format!("{} days out of {}", d["seen"], d["window"]),
                    };
                    println!(
                        "{}\t{}\t{}\t{what}\tstrength {}\t{}",
                        d["kind"].as_str().unwrap_or_default(),
                        d["agent"].as_str().unwrap_or_default(),
                        key.unwrap_or_default(),
                        d["strength"],
                        d["title"].as_str().unwrap_or_default()
                    );
                }
            }
        }
        SignalCmd::List {
            agent,
            all,
            json,
            today,
        } => {
            agent.as_deref().map(signals::check_noter).transpose()?;
            let reg = signals::compute(&conn, &rules, day_or_today(today.as_deref())?)?;
            let list = signals::list(&reg, agent.as_deref(), all);
            if json {
                println!("{}", serde_json::to_string_pretty(&list)?);
            } else {
                for v in list {
                    println!("{}", signal_line(v));
                }
            }
        }
        SignalCmd::Annotate { key, body, clear } => {
            let body = match body {
                Some(b) if !clear => read_text(&b)?,
                _ => String::new(),
            };
            if !clear && body.trim().is_empty() {
                return Err(AppError::usage(
                    "signal annotate: empty --body (--clear removes the annotation)",
                ));
            }
            let changed = signals::annotate(&mut conn, &key, &body, author)?;
            let n = signals::annotation_history(&conn, &key)?.len();
            let what = match (changed, clear) {
                (false, _) => "same text, nothing written",
                (true, true) => "annotation cleared",
                (true, false) => "annotation recorded",
            };
            println!("{}: {what} ({n} version(s))", key.trim());
        }
        SignalCmd::Show {
            fingerprint,
            history: all_versions,
            json,
            today,
        } => {
            let reg = signals::compute(&conn, &rules, day_or_today(today.as_deref())?)?;
            let versions = signals::annotation_history(&conn, &fingerprint)?;
            let questions = db::questions_of_signal(&conn, &fingerprint)?;
            if let Some(f) = reg
                .families
                .iter()
                .find(|f| f.family == fingerprint.trim())
                .filter(|_| signals::show(&conn, &reg, &fingerprint).is_err())
            {
                return show_family(f, &versions, &questions, all_versions, json);
            }
            let (v, history) = signals::show(&conn, &reg, &fingerprint)?;
            if json {
                let mut out = serde_json::to_value(&v)?;
                out["history"] = serde_json::to_value(&history)?;
                out["questions"] = serde_json::to_value(&questions)?;
                out["annotation_versions"] = versions.len().into();
                if all_versions {
                    out["annotation_history"] = serde_json::to_value(&versions)?;
                }
                println!("{}", serde_json::to_string_pretty(&out)?);
            } else {
                println!("{}", signal_line(&v));
                if !v.signal.family.is_empty() {
                    println!("family: {}", v.signal.family);
                }
                if let Some(u) = &v.signal.ref_url {
                    println!("link: {u}");
                }
                if let Some(t) = v.linked_task {
                    println!(
                        "task: {t} ({})",
                        v.task_state.as_deref().unwrap_or_default()
                    );
                }
                for d in history {
                    println!("{}\t{}", d.day, d.count);
                }
                print!(
                    "{}",
                    text::annotation_text(v.annotation.as_ref(), &versions, all_versions)
                );
                print!("{}", text::signal_questions_text(&questions));
            }
        }
        SignalCmd::Decline { key, body } => {
            let at = signals::decline(&mut conn, &key, &read_text(&body)?, author)?;
            println!("{}: declined at {at}", key.trim());
        }
        SignalCmd::Mute { key } => {
            let target = signals::resolve(&conn, &key)?;
            println!(
                "{}: muted",
                signals::set_muted(&mut conn, &target, true, author)?
            );
        }
        SignalCmd::Unmute { key } => {
            let target = signals::resolve(&conn, &key)?;
            println!(
                "{}: unmuted",
                signals::set_muted(&mut conn, &target, false, author)?
            );
        }
    }
    Ok(0)
}

/// `signal show <family>`: the family, its members and its annotation.
fn show_family(
    f: &signals::FamilyView,
    versions: &[signals::Annotation],
    questions: &[db::Question],
    all_versions: bool,
    json: bool,
) -> Result<u8> {
    if json {
        let mut out = serde_json::to_value(f)?;
        out["questions"] = serde_json::to_value(questions)?;
        out["annotation_versions"] = versions.len().into();
        if all_versions {
            out["annotation_history"] = serde_json::to_value(versions)?;
        }
        println!("{}", serde_json::to_string_pretty(&out)?);
        return Ok(0);
    }
    println!(
        "family\t{}\t{}\t{}/{}\tstrength {}\t{}",
        f.agent, f.state, f.active, f.thresholds.family_min, f.strength, f.family
    );
    for m in &f.members {
        println!("member: {m}");
    }
    print!(
        "{}",
        text::annotation_text(f.annotation.as_ref(), versions, all_versions)
    );
    print!("{}", text::signal_questions_text(questions));
    Ok(0)
}

/// Reference time of `csb memory`: `--now` (tests), else the clock.
fn memory_now(now: Option<&str>) -> Result<chrono::DateTime<chrono::Utc>> {
    match now {
        Some(v) => {
            let at = db::check_date(v)?;
            chrono::DateTime::parse_from_rfc3339(&at)
                .map(|d| d.with_timezone(&chrono::Utc))
                .map_err(|_| AppError::usage(format!("--now: invalid date {v}")))
        }
        None => Ok(chrono::Utc::now()),
    }
}

fn memory_cmd(paths: &config::Paths, args: MemoryArgs, author: &str) -> Result<u8> {
    let now = memory_now(args.now.as_deref())?;
    let mut conn = db::open(&paths.db())?;
    let agent_of = |a: Option<String>| a.unwrap_or_else(|| author.to_string());
    match args.cmd {
        MemoryCmd::Set {
            key,
            body,
            expires,
            agent,
        } => {
            let agent = agent_of(agent);
            let body = read_text(&body)?;
            let expires_at = expires
                .as_deref()
                .map(|e| memory::parse_expires(e, now))
                .transpose()?;
            let w = memory::Write {
                agent: &agent,
                key: &key,
                body: &body,
                expires_at: expires_at.as_deref(),
            };
            let written = memory::set(&mut conn, &w, author, now)?;
            let what = if written {
                "recorded"
            } else {
                "same text, nothing written"
            };
            println!("{agent} {}: {what}", key.trim());
        }
        MemoryCmd::Get { key, agent, json } => {
            let agent = memory::reader_agent(&conn, &agent_of(agent))?;
            match memory::get(&conn, &agent, &key, now)? {
                Some(e) if json => println!("{}", serde_json::to_string_pretty(&e)?),
                Some(e) => println!("{}", e.body),
                None => {
                    if json {
                        println!("null");
                    }
                    eprintln!("no memory entry: {agent} {}", key.trim());
                    return Ok(EXIT_NOT_FOUND);
                }
            }
        }
        MemoryCmd::List { agent, stale, json } => {
            let agent = agent.map(|a| memory::reader_agent(&conn, &a)).transpose()?;
            let list = memory::list(&conn, agent.as_deref(), stale, now)?;
            print_entries(&list, json)?;
        }
        MemoryCmd::Rm { key, agent } => {
            let agent = agent_of(agent);
            memory::rm(&mut conn, &agent, &key, author, now)?;
            println!("{agent} {}: removed", key.trim());
        }
        MemoryCmd::History { key, agent, json } => {
            let agent = memory::reader_agent(&conn, &agent_of(agent))?;
            let list = memory::history(&conn, &agent, &key, now)?;
            if list.is_empty() {
                eprintln!("no memory entry: {agent} {}", key.trim());
                return Ok(EXIT_NOT_FOUND);
            }
            if json {
                println!("{}", serde_json::to_string_pretty(&list)?);
            } else {
                print!("{}", text::memory_history_text(&list));
            }
        }
        MemoryCmd::Search { text, json } => {
            let list = memory::search(&conn, &read_text(&text)?, now)?;
            print_entries(&list, json)?;
        }
    }
    Ok(0)
}

fn print_entries(list: &[memory::Entry], json: bool) -> Result<()> {
    if json {
        println!("{}", serde_json::to_string_pretty(list)?);
    } else {
        print!("{}", text::memory_list_text(list));
    }
    Ok(())
}

/// `csb skills sync`: assembles `out/`, links the skills, then exits with code 2 on a conflict.
/// Target of a to-do in a line: the task id, else the URL.
fn todo_target(t: &db::Todo) -> String {
    match (t.task_id, &t.ref_url) {
        (Some(id), _) => id.to_string(),
        (None, Some(u)) => u.clone(),
        (None, None) => String::new(),
    }
}

fn todo(paths: &config::Paths, cmd: TodoCmd, author: &str) -> Result<u8> {
    match cmd {
        TodoCmd::Add {
            task,
            kind,
            title,
            body,
            target,
            ref_url,
            no_task,
            force,
            result,
        } => {
            let body = read_text(&body)?;
            let title = read_text(&title)?;
            let new = db::NewTodo {
                task: task.as_deref(),
                ref_url: ref_url.as_deref(),
                kind: &kind,
                title: &title,
                target: &target,
                body: &body,
                wants_result: result,
                no_task,
                force,
            };
            let mut conn = db::open(&paths.db())?;
            match db::todo_add(&mut conn, &new, author)? {
                Ok(id) => {
                    println!("{id}");
                    Ok(0)
                }
                Err(id) => {
                    println!("{id}");
                    Err(AppError::duplicate(format!(
                        "duplicate: the same to-do is still open (to-do {id})"
                    )))
                }
            }
        }
        TodoCmd::List { state, task, json } => {
            let valid: Vec<&str> = db::TODO_STATES.iter().copied().chain(["all"]).collect();
            one_of("--state", &state, &valid)?;
            let conn = db::open(&paths.db())?;
            let task = task.map(|t| db::resolve(&conn, &t)).transpose()?;
            let states: Vec<&str> = if state == "all" {
                Vec::new()
            } else {
                vec![state.as_str()]
            };
            let list = db::todos(&conn, &states, task.map(|t| t.id))?;
            if json {
                println!("{}", serde_json::to_string_pretty(&list)?);
            } else {
                for t in list {
                    println!(
                        "{}\t{}\t{}\t{}\t{}\t{}",
                        t.id,
                        t.state,
                        t.kind,
                        t.author,
                        todo_target(&t),
                        t.title
                    );
                }
            }
            Ok(0)
        }
        TodoCmd::Show { id, json } => {
            let conn = db::open(&paths.db())?;
            let t = db::todo_by_id(&conn, id)?;
            if json {
                println!("{}", serde_json::to_string_pretty(&t)?);
            } else {
                println!("{}", text::todo_text(&t));
            }
            Ok(0)
        }
        TodoCmd::Done { id, result } => {
            let result = result.as_deref().map(read_text).transpose()?;
            let mut conn = db::open(&paths.db())?;
            db::todo_done(&mut conn, id, result.as_deref(), author)?;
            println!("{id}: to-do done");
            Ok(0)
        }
        TodoCmd::Drop { id, note } => {
            let note = note.as_deref().map(read_text).transpose()?;
            let mut conn = db::open(&paths.db())?;
            db::todo_drop(&mut conn, id, note.as_deref(), author)?;
            println!("{id}: to-do dropped");
            Ok(0)
        }
    }
}

fn skills_sync(paths: &config::Paths, json: bool) -> Result<u8> {
    let settings = config::Assembly::load(paths)?;
    let decl = harness::load_optional(paths)?;
    let report = skills::sync(paths, &settings, decl.as_ref(), residents::get())?;
    if json {
        println!("{}", serde_json::to_string_pretty(&report)?);
    } else {
        print!("{}", skills::report_text(&report));
    }
    if report.conflicts.is_empty() {
        Ok(0)
    } else {
        Err(AppError::usage(format!(
            "conflict in the skills folder: {}",
            report.conflicts.join("; ")
        )))
    }
}

fn outage(paths: &config::Paths, cmd: OutageCmd, author: &str) -> Result<u8> {
    let mut conn = db::open(&paths.db())?;
    match cmd {
        OutageCmd::Report {
            tool,
            problem,
            action,
        } => {
            let (problem, action) = (read_text(&problem)?, read_text(&action)?);
            let (o, created) = db::report_outage(&mut conn, &tool, &problem, &action, author)?;
            if created {
                println!("{}: outage {} opened", o.id, o.tool);
            } else {
                println!(
                    "{}: outage {} already open, report {}",
                    o.id, o.tool, o.reports
                );
            }
        }
        OutageCmd::Resolve { outage, note } => {
            let o = db::resolve_outage(&mut conn, &outage, author, &read_text(&note)?)?;
            println!("{}: outage {} resolved", o.id, o.tool);
        }
        OutageCmd::List { all, json } => {
            let list = db::outages(&conn, all)?;
            if json {
                println!("{}", serde_json::to_string_pretty(&list)?);
            } else {
                for o in list {
                    let state = o.resolved_at.as_deref().unwrap_or("open");
                    println!(
                        "{}\t{}\t{}\t{}\t{}",
                        o.id, o.tool, state, o.problem, o.action
                    );
                }
            }
        }
    }
    Ok(0)
}

/// Builds the fields to write from the CLI options.
fn collect_fields(a: &FieldArgs) -> Result<db::Fields> {
    let mut f = db::Fields::default();
    if let Some(path) = &a.body_file {
        let src = if path == "-" {
            "@-".to_string()
        } else {
            format!("@{path}")
        };
        for (col, value) in sections::parse_sections(&read_text(&src)?) {
            f.set(col, value);
        }
    }
    let texts: [(&'static str, &Option<String>); 15] = [
        ("title", &a.title),
        ("summary", &a.summary),
        ("status", &a.status),
        ("complexity_icon", &a.icon),
        ("complexity_reason", &a.reason),
        ("source", &a.source),
        ("facts", &a.facts),
        ("expected", &a.expected),
        ("limits", &a.limits),
        ("out_of_scope", &a.out_of_scope),
        ("ranking", &a.ranking),
        ("follow_up", &a.follow_up),
        ("state", &a.state),
        ("agent", &a.agent),
        ("complexity", &a.complexity),
    ];
    for (col, value) in texts {
        if let Some(v) = value {
            f.set(col, read_text(v)?);
        }
    }
    if let Some(pr) = &a.pr {
        f.set_opt("pr_url", Some(pr.clone()).filter(|s| !s.is_empty()));
    }
    if let Some(e) = &a.emoji {
        f.set("emoji", e.trim());
    }
    if let Some(gh) = &a.gh_issue {
        f.set_opt("gh_issue", Some(gh.clone()).filter(|s| !s.is_empty()));
    }
    if let Some(d) = &a.repo {
        f.set("repo", d.trim());
    }
    if a.investigation {
        f.set_int("investigation", 1);
    } else if a.no_investigation {
        f.set_int("investigation", 0);
    }
    Ok(f)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_of_names_the_input_the_value_and_the_valid_values() {
        assert!(one_of("--agent", "lookout", &["lookout", "skipper"]).is_ok());
        let err = one_of("--agent", "ghost", &["lookout", "skipper"]).unwrap_err();
        assert_eq!(err.code, EXIT_USAGE);
        assert_eq!(
            err.message,
            "--agent: unknown value 'ghost'; valid: lookout, skipper"
        );
    }

    #[test]
    fn init_of_a_new_database_seeds_the_starter_collectors() {
        let root = std::env::temp_dir().join(format!("csb-init-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let starter = root.join("examples/starter/collectors");
        std::fs::create_dir_all(&starter).unwrap();
        std::fs::write(starter.join("todo.json"), "{}").unwrap();
        // Twice: the second run finds the database and seeds nothing.
        let paths = config::Paths::new(Some(root.clone()));
        init(&paths).unwrap();
        init(&paths).unwrap();
        let conn = db::open(&root.join("board.db")).unwrap();
        let rows: Vec<(String, i64, String)> = conn
            .prepare("SELECT target, enabled, reason FROM schedules")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap()
            .map(|x| x.unwrap())
            .collect();
        let _ = std::fs::remove_dir_all(&root);
        assert_eq!(
            rows,
            [("todo".to_string(), 0, schedules::INIT_REASON.to_string())]
        );
    }
}
