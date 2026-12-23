# config-check Specification

## Purpose

Let the operator and the agents know that the configuration is valid before a command or a
scheduled pass uses it, with one report that names each problem, its file and its fix.

## Requirements

### Requirement: Check command
`csb check` SHALL read the config, the repo registry, the registry of the residents, the harness
declaration, every collector declaration, the skills and routines of the residents and the private
templates. It SHALL report every problem it finds and SHALL exit with code 2 when at least one
problem is an error, and with code 0 otherwise.

#### Scenario: Valid configuration
- **WHEN** the operator runs `csb check` on the starter crew copied by `csb init`, with `default_repo_dir` set to a git clone and the harness binary in the `PATH`
- **THEN** csb reports no error and exits with code 0

#### Scenario: Unknown key
- **WHEN** `local/config.json` carries the key `default_repo`
- **THEN** `csb check` prints an error that cites `local/config.json`, the key `default_repo` and the list of the known keys, and exits with code 2

### Requirement: Every unit is checked
A problem in one file SHALL NOT stop the check of the other files. `csb check` SHALL run when the
config or the registry of the residents is invalid. A check that needs the registry of the residents
SHALL be reported as skipped when that registry is invalid.

#### Scenario: Two broken files
- **WHEN** `local/config.json` carries an unknown key and `local/harness.json` carries a field `model`
- **THEN** `csb check` reports both errors and exits with code 2

#### Scenario: Broken registry
- **WHEN** `local/residents.json` is not valid JSON
- **THEN** `csb check` reports this error, reports the collectors and the skills as skipped, and still reports the problems of the config and of the harness

### Requirement: Values checked before use
`csb check` SHALL report as errors the values that would otherwise fail only at use time: a `default_repo_dir`
or a repo `path` that is not a folder, a harness `bin` not found, an empty argument list, a
collector script not found or not executable, a collector `cwd` that is not a folder, and a first
element of `backup.command` not found in the `PATH`. A `skills_dir` or `sessions_dir`
that is not a folder SHALL be a warning. It MUST NOT run any of these binaries.

#### Scenario: Harness binary missing
- **WHEN** `bin` of `local/harness.json` is `claud` and no executable `claud` is in the `PATH`
- **THEN** `csb check` reports an error that cites the field `bin` of `local/harness.json`, and runs no process

#### Scenario: Collector script missing
- **WHEN** `local/collectors/demo.json` declares `"argv": ["./demo.sh"]` and `demo.sh` does not exist
- **THEN** `csb check` reports an error that cites the source `demo` and the missing script

#### Scenario: Collector author
- **WHEN** a collector declares `"author": "lookut"` and no resident `lookut` notes signals
- **THEN** `csb check` reports an error that lists the residents that note signals

### Requirement: Unknown variable in a harness argument list
`csb check` SHALL report as an error a `{word}` of lower-case letters, digits and `_` in a list of
`permissions` or in the `args` of a resident or of a role when csb
does not replace this word there. The message SHALL list the known variables.

#### Scenario: Typo in a variable
- **WHEN** `permissions.default` of `local/harness.json` contains `Bash({bord} *)`
- **THEN** `csb check` reports an error that cites `{bord}` and lists `{board}` among the known variables

### Requirement: Files of the private folder that nothing reads
`csb check` SHALL report as a warning a file `local/prompts/<name>.md` without a template
`prompts/<name>.md`, and a file `local/<name>.json` other than `config.json`, `harness.json` and
`residents.json`. It MUST NOT report the other entries of `local/`.

#### Scenario: Template with a typo
- **WHEN** `local/prompts/pawm.md` exists
- **THEN** `csb check` reports a warning that `local/prompts/pawm.md` is never read, lists the template names, and exits with code 0 when there is no error

#### Scenario: Private notes
- **WHEN** `local/` carries a folder `docs/` and a file `WORKFLOW.md`
- **THEN** `csb check` reports nothing about them

### Requirement: Routines without a schedule
`csb check` SHALL report as a warning each routine of a resident that nothing schedules. A
resident is scheduled when it has an enabled schedule of the board, a non-empty `wake_on`, or,
when the harness declares `sessions_dir`, a scheduled task in this folder. `csb check` SHALL also
warn for a scheduled task of a routine whose cron expression does not parse.

#### Scenario: Routine never scheduled
- **WHEN** the resident `watcher` has the routine `watcher`, no schedule of the board, no `wake_on`, and `sessions_dir` holds no scheduled task `watcher`
- **THEN** `csb check` reports a warning for the routine `watcher`

#### Scenario: Resident woken by events
- **WHEN** the resident `captain` carries `"wake_on": ["task-proposed"]` and has no scheduled task
- **THEN** `csb check` reports nothing for the routine `captain`

#### Scenario: Resident with a schedule of the board
- **WHEN** the resident `watcher` has one enabled schedule of the board and the harness declares no `sessions_dir`
- **THEN** `csb check` reports nothing for the routine `watcher`

### Requirement: Report format
Each problem SHALL be one line with its level (`error` or `warning`), the file, the key and a message
that says what to change and, for a closed set, lists the valid values. The last line SHALL be
`check: ok` or `check: <n> errors, <m> warnings`. `--json` SHALL print an object with the lists
`errors` and `warnings`, each item with `file`, `key` and `message`.

#### Scenario: JSON report
- **WHEN** an agent runs `csb check --json` on a configuration with one error
- **THEN** csb prints an object whose `errors` list has one item with `file`, `key` and `message`, and exits with code 2

### Requirement: What the check writes
`csb check` SHALL refresh the assembled skills and routines of `out/` as the lock of a pass does,
without the links of `skills_dir`. It MUST NOT write to the database, open or resolve an outage,
or write under `local/`.

#### Scenario: Check during a pass
- **WHEN** the operator runs `csb check` while a pass holds its lock
- **THEN** the database has the same rows before and after the check

### Requirement: Install refuses a broken configuration
`make install` SHALL run `csb check` with the new binary before it replaces the installed binary,
and SHALL stop when the check exits with code 2.

#### Scenario: Broken configuration at install
- **WHEN** `local/config.json` carries an unknown key and the operator runs `make install`
- **THEN** the install stops with the report of the check, and the installed binary and the service stay as they were

### Requirement: Closed values of the config refused at load
The config readers SHALL exit with code 2 and list the valid values when `admiral_pawn_mode` is not
`local` or `cloud`, when a key of `signals.agents` is not a `notes_signals` resident, or when a key of
`vars` is a variable of the engine, `skills_dir` or `memory_dir`. `csb check` SHALL report each
config value that a reader refuses, also when the check of this value needs the registry of the
residents.

#### Scenario: Thresholds of an unknown agent in the check
- **WHEN** the config carries `signals.agents.lookut`, no resident `lookut` notes signals, and the operator runs `csb check`
- **THEN** `csb check` reports an error that cites `local/config.json` and `signals.agents.lookut`, and exits with code 2

#### Scenario: Unknown pawn mode
- **WHEN** the config carries `"admiral_pawn_mode": "clod"`
- **THEN** `csb admiral` exits with code 2 before any launch, and the message cites `admiral_pawn_mode` with the values `local` and `cloud`

#### Scenario: Thresholds of an unknown agent
- **WHEN** the config carries `signals.agents.lookut` and no resident `lookut` notes signals
- **THEN** `csb signal due` exits with code 2, cites `signals.agents.lookut` and lists the residents that note signals

#### Scenario: Reserved variable name
- **WHEN** the config carries `"vars": {"board": "x"}`
- **THEN** csb exits with code 2, cites `vars.board` and lists the reserved names

### Requirement: Wake settings checked
`csb check` SHALL report as an error an invalid `wake` key (unknown day, hour outside `HH:MM`,
`from` not before `to`, `interval_min` outside 1 to 1440), an empty `pr_watch`, an
`open_prs_max` that is not a positive integer, a `pawn_report.read_at_min` that is not a rising
list of positive integers, and a `wake_on` with an unknown event kind.

#### Scenario: Unknown day
- **WHEN** `wake.days` contains `"funday"`
- **THEN** `csb check` reports an error that cites `wake.days` and the valid names, and exits with code 2

### Requirement: Pawn template and report argv checked
`csb check` SHALL report as a warning a pawn template without `{branch_suffix}` (the watch cannot
link the PRs of its pawns), a pawn template without the word `outcome:` (the report of its pawns
has no outcome), and an entry `cloud` without `report` (no report of a cloud pawn is read).
It SHALL report as an error a `report` that is not an executable file.

#### Scenario: Private pawn template without these words
- **WHEN** `local/prompts/pawn.md` contains neither `{branch_suffix}` nor `outcome:`
- **THEN** `csb check` reports two warnings that cite this file, and exits with code 0

#### Scenario: Report argv without the session
- **WHEN** `cloud.report` is `/opt/report.sh` and this file does not exist
- **THEN** `csb check` reports an error that cites `cloud.report` and the path, and exits with code 2

### Requirement: Agent unit limits checked
`csb check` SHALL report as an error an `agent_unit.memory_high` or `agent_unit.memory_max` that is
not a systemd size (a positive integer with an optional `K`, `M`, `G` or `T` suffix, a percentage
from 1% to 100%, or `infinity`). It SHALL report as an error a `memory_high` larger than a finite
`memory_max` when both values use the same form. It SHALL report an unknown key under
`agent_unit` as an error.

#### Scenario: Bad size
- **WHEN** `agent_unit.memory_max` is `"8 gigs"`
- **THEN** `csb check` reports an error that cites `agent_unit.memory_max` and the accepted forms, and exits with code 2

#### Scenario: High above max
- **WHEN** `agent_unit.memory_high` is `"10G"` and `agent_unit.memory_max` is `"8G"`
- **THEN** `csb check` reports an error that cites both keys

### Requirement: Review settings checked
`csb check` SHALL report as an error a `review.settle_min` outside 0 to 1440, a `review.max_running`
outside 1 to 20, an unknown key under `review`, a review profile of a repo whose template file does
not exist, and one while the role `review` names no permissions. It SHALL report as a warning
a review template without the word `verdict:`, and a review profile when the tick timer is not
enabled.

#### Scenario: Template not found
- **WHEN** the repo `main` carries `"review": { "template": "review-full" }` and no `prompts/review-full.md` exists in the base or in `local/`
- **THEN** `csb check` reports an error that cites the repo `main` and the file, and exits with code 2

#### Scenario: List not declared
- **WHEN** a repo carries a review profile and the role `review` has no `permissions`
- **THEN** `csb check` reports an error that cites `roles.review.permissions`

#### Scenario: Private template without the verdict line
- **WHEN** `local/prompts/review.md` does not contain `verdict:`
- **THEN** `csb check` reports a warning that cites this file, and exits with code 0

### Requirement: Wait for the checks checked
`csb check` and the load of the config SHALL refuse a `wake.checks_wait_min` outside 1 to 1440, or
of another type, with code 2 and the name of the key. `csb check` SHALL print a warning when a
resident carries `wake_after_checks` without `wake_on`: the flag then has no effect.

#### Scenario: Value out of range
- **WHEN** `config.json` carries `"wake": {"checks_wait_min": 0}`
- **THEN** csb exits with code 2 and names `wake.checks_wait_min`

#### Scenario: Flag without a subscription
- **WHEN** a resident carries `"wake_after_checks": true` and no `wake_on`
- **THEN** `csb check` prints one warning that names the resident and the flag

### Requirement: Key of the PR count no longer read
The config key `open_prs` SHALL stay accepted and MUST NOT be read. `csb check` SHALL print one
warning that names the key and says that the count comes from the PR watch. `csb check` MUST NOT
look for the program of `open_prs` in the `PATH`.

#### Scenario: Old key
- **WHEN** `config.json` carries `open_prs`
- **THEN** `csb check` prints one warning for `open_prs` and exits with code 0

### Requirement: Right without effect reported
`csb check` SHALL report a warning for each resident of the merged registry that carries
`epics_need_operator`. The warning SHALL cite the file, the resident and the key, and SHALL say
that only the operator approves the plan of an epic. The warning MUST NOT change the exit code.

#### Scenario: Private registry with the old right
- **WHEN** `local/residents.json` carries the resident `scout` with `"epics_need_operator": true`, and the rest of the configuration is valid
- **THEN** `csb check` prints a warning that cites `local/residents.json`, `scout` and `epics_need_operator`, and exits with code 0

### Requirement: Resident scheduled twice
`csb check` SHALL report a warning for a resident that has an enabled schedule of the board and an
enabled scheduled task of the harness for the same routine: it would pass twice.

#### Scenario: Two schedulers for one routine
- **WHEN** the resident `watcher` has an enabled schedule of the board and an enabled scheduled task `watcher` in `sessions_dir`
- **THEN** `csb check` reports one warning that names both

### Requirement: Jobs and schedules checked
`csb check` SHALL report an error for a job of the config whose first argv does not exist or is
not executable, and a warning for an enabled schedule whose target no longer exists.

#### Scenario: Job without its file
- **WHEN** the config declares the job `cleanup` with the argv `["/nonexistent/cleanup"]`
- **THEN** `csb check` reports an error for the job `cleanup`

#### Scenario: Schedule of a removed source
- **WHEN** an enabled schedule targets the collector `demo` and no source `demo` is declared
- **THEN** `csb check` reports a warning for this schedule

### Requirement: Names of models and permissions checked
`csb check` SHALL report as an error a resident or a role that names a model or permissions absent
from the harness file. It SHALL report as a warning a declared name, except `default`, that nothing
uses.

#### Scenario: Unknown model of a resident
- **WHEN** `lookout` names the model `huge` and `models` has no `huge`
- **THEN** `csb check` reports an error that cites the file, `lookout` and `huge`

#### Scenario: Name that nothing uses
- **WHEN** `models` holds `light`, and no resident, role or schedule names it
- **THEN** `csb check` reports a warning and exits with code 0

### Requirement: Model of a schedule checked
`csb check` SHALL report as an error an enabled schedule that names a model absent from `models`.

#### Scenario: Unknown model of a schedule
- **WHEN** the enabled schedule 3 names `huge` and `models` has no `huge`
- **THEN** `csb check` reports an error that cites the schedule 3 and `huge`

### Requirement: Command of "Ready for review" checked
The config readers SHALL refuse a `pr_ready` that is empty or that has no `{pr}` in its arguments,
with code 2 and the name of the key. `csb check` SHALL report the same error. The check MUST NOT run
the command.

#### Scenario: Missing variable
- **WHEN** the config carries `"pr_ready": ["gh", "pr", "ready"]`
- **THEN** `csb check` reports an error that cites `pr_ready` and `{pr}`, and exits with code 2

#### Scenario: Key absent
- **WHEN** the config has no `pr_ready` key
- **THEN** `csb check` reports nothing about it, and the button runs `gh pr ready` with the URL of the PR
