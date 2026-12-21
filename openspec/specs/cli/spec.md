# cli Specification

## Purpose
Give the agents a stable `csb` command, with exit codes that a script can test and a root that tests
can isolate.

## Requirements

### Requirement: Exit codes
csb SHALL exit with `0` (ok), `1` (not found: task, open outage, open question), `2` (usage or
validation), `3` (duplicate fingerprint, question already open, lock already taken) or `4` (guest repo
refused: see the spec `repos`). An error message SHALL be in English.

#### Scenario: Missing task
- **WHEN** an agent runs `csb find sentry:UNKNOWN`
- **THEN** csb exits with code 1

### Requirement: Naming a task and long text
A task SHALL be named by its id or its fingerprint. A long text SHALL be able to go through
`@file` or `@-` (stdin).

#### Scenario: Body through stdin
- **WHEN** an agent runs `csb event <fingerprint> --body @-` with a text on stdin
- **THEN** the event carries this text

### Requirement: Author of writes
The author of a write SHALL come from `--author`, otherwise from `CSB_AGENT`, otherwise be `cli`.
The author SHALL be a name of the engine, a resident id or routine, or a name of the config key
`authors`. Any other author SHALL be refused with code 2, and the message SHALL list the forms, the
resident ids and the names of `authors`.

#### Scenario: Agent signed by the environment
- **WHEN** `CSB_AGENT=skipper-12` is set and `--author` is absent
- **THEN** the written event carries the author `skipper-12`

#### Scenario: Author with a typo
- **WHEN** an agent runs `csb --author lookut event 12 --body "seen"`, no resident has the id or the routine `lookut`, and `authors` does not name it
- **THEN** csb exits with code 2, writes nothing, and lists the resident ids

#### Scenario: Pawn of a task
- **WHEN** csb launches a pawn on the task 40 with `CSB_AGENT=pawn-40`, and the pawn runs `csb event 40 --body "PR opened"`
- **THEN** the event carries the author `pawn-40`

#### Scenario: Extra author
- **WHEN** the config carries `"authors": ["release-script"]` and `CSB_AGENT=release-script` is set
- **THEN** the written event carries the author `release-script`

### Requirement: Root
Every command SHALL work on the root `--root`, otherwise `CSB_ROOT`, otherwise the project folder at
compile time. The database, the config, the templates and the logs SHALL be under this root.

#### Scenario: Isolated test
- **WHEN** a test runs `csb --root <tmp> add …`
- **THEN** csb writes `<tmp>/board.db` and does not touch the real database

#### Scenario: Root through the environment
- **WHEN** `CSB_ROOT=<tmp>` is set and the command has no `--root`
- **THEN** csb works on `<tmp>`

### Requirement: Versioned schema
csb SHALL create a new database with the current schema, SHALL migrate an older database whose version
it knows (`PRAGMA user_version`), and SHALL refuse a database newer than the binary.

#### Scenario: Database from the future
- **WHEN** the `user_version` of the database is above the last known migration
- **THEN** csb refuses to open the database, without writing to it

### Requirement: Short view of a task
`csb show <task> --brief` SHALL print the fields of the task in full, then one line per event, the
most recent first, with its id, date, author, kind and the first line of its body. `--json` SHALL
apply the same selection.

#### Scenario: Short output
- **WHEN** an agent runs `csb show 12 --brief` on an epic with ten old events of 1 KB written by itself
- **THEN** the output holds every field and ten lines, one per event

### Requirement: Full bodies in the short view
`csb show --brief` SHALL print in full the body of the operator events (authors `operator`, `board`,
`cli`, kinds `note`, `notes`, `answer`) and of the events written after the last pass published by
the reader. The reader SHALL be `--reader <agent>`, otherwise the author of the command. A reader
without a pass SHALL see every body in full.

#### Scenario: Skipper pass
- **WHEN** `skipper-12` runs `csb show 12 --brief` and its last pass is older than one operator note and two events of the admiral
- **THEN** the output holds every field, one line per event, and the full body of the note and of the two new events only

### Requirement: Read one event
`csb event get <id>` SHALL print one event in full, with its column `before` for an `edit` event.
`--json` SHALL return JSON. An unknown id SHALL exit with code 1.

#### Scenario: Body of an old event
- **WHEN** the skipper runs `csb event get 57`
- **THEN** csb prints the full body of the event 57

### Requirement: Mode of an epic in the reads
`csb show <id> --json`, `csb list --json` and `/api/board` SHALL carry the text `skipper_mode` on each
task: `manual` for a manual epic, `auto` otherwise. The text of `csb show <id>` and of
`csb show <id> --brief` SHALL carry the line `skipper mode: manual` for a manual epic, and no mode line
for an automatic epic or a simple task. The short view of a subtask SHALL carry no mode line.

#### Scenario: Short view of a manual epic
- **WHEN** a skipper session runs `csb show 12 --brief` on the manual epic 12
- **THEN** the output carries the line `skipper mode: manual`

#### Scenario: Automatic epic
- **WHEN** an agent runs `csb show 20 --json` on the automatic epic 20
- **THEN** the object carries `"skipper_mode": "auto"`, and `csb show 20 --brief` carries no mode line

#### Scenario: Pawn of a subtask
- **WHEN** a pawn starts on the subtask 13 of the manual epic 12
- **THEN** its prompt does not carry the word "manual"

### Requirement: Read the PR slots
`csb slots` SHALL print the used PR slots, the limit and the free slots on one line, and
`csb slots --json` SHALL give `open` (open PRs of the watch), `starting` (pawns without a PR yet),
`used`, `max` and `free`. `max` and `free` SHALL be `null` without `open_prs_max`. The command
SHALL write nothing and SHALL be open to every author.

#### Scenario: Arbiter reads the slots
- **WHEN** `open_prs_max` is 15, the watch holds 11 open PRs and 2 pawns have no PR yet, and `captain` runs `csb slots --json`
- **THEN** the object carries `"open": 11`, `"starting": 2`, `"used": 13`, `"max": 15` and `"free": 2`

### Requirement: Strength in the short view of a task
`csb show <id> --brief` SHALL carry, for a task with linked signals, one line per linked signal:
its fingerprint, its strength and its days seen out of 7. A task without a linked signal SHALL
carry no such line.

#### Scenario: Task of a strong signal
- **WHEN** the arbiter runs `csb show 40 --brief` on a task whose signal has the strength 85 and was seen on 6 of 7 days
- **THEN** the output carries a line with the fingerprint, 85 and 6/7

### Requirement: Author of a launched agent
When the process carries the variable `CSB_AGENT` and the command gives `--author`, csb SHALL
accept the author only when it names the same agent as the variable: the same word, or the
resident of the routine that the variable names. Any other author SHALL receive code 2, and
nothing is written. Without the variable, the rule of "Author of writes" SHALL apply alone. No
launch of a PR pass exists: a resident woken for an `unblock-asked` event runs its routine.

#### Scenario: Launched arbiter signs as a skipper
- **WHEN** a session with `CSB_AGENT=captain-pass` (a routine of `captain`) runs `csb --author skipper-12 update 13 --state ready`
- **THEN** csb refuses with code 2 and the message names `captain-pass`

#### Scenario: Launched arbiter signs as the operator
- **WHEN** a session with `CSB_AGENT=captain-pass` runs `csb --author board epic validate 12`
- **THEN** csb refuses with code 2

#### Scenario: Routine signs with its resident
- **WHEN** a session with `CSB_AGENT=captain-pass` runs `csb --author captain pass captain-pass --quiet`
- **THEN** the command succeeds

#### Scenario: Skipper signs with its launch name
- **WHEN** a session with `CSB_AGENT=skipper-12` runs `csb --author skipper-12 update 13 --status "PR open"`
- **THEN** the command succeeds

#### Scenario: Shell of the operator
- **WHEN** the operator runs `csb --author board epic validate 12` in a shell without `CSB_AGENT`
- **THEN** the command succeeds

### Requirement: Closing date in the reads
`csb show <id> --json`, `csb list --json` and `/api/board` SHALL carry `closing_at` on each task:
the date of the closing ask of an epic in the closing phase, `null` otherwise. The text of
`csb show <id>` and of `csb show <id> --brief` SHALL carry the line `closing: asked <date>` for
an epic in the closing phase, and no such line otherwise.

#### Scenario: Short view of a closing epic
- **WHEN** a skipper session runs `csb show 12 --brief` on the closing epic 12
- **THEN** the output carries the line `closing: asked` with the date

#### Scenario: Open epic
- **WHEN** an agent runs `csb show 20 --json` on an epic that is not in the closing phase
- **THEN** the object carries `"closing_at": null`

### Requirement: Schedule commands
`csb schedule add` SHALL take one target (`--resident <id>`, `--skipper <epic id>`,
`--collector <source>` or `--job <name>`), one time rule (`--cron "<5 fields>"` or `--at <date>`),
and the options `--reason <text>` and `--disabled`. `csb schedule enable <id>`, `disable <id>` and
`rm <id>` SHALL change one schedule. An unknown id SHALL give code 1.

#### Scenario: Schedule created disabled
- **WHEN** the operator runs `csb schedule add --collector patterns --cron "0 8 * * 1-5" --disabled`
- **THEN** the schedule exists, disabled, and the tick fires nothing for it

#### Scenario: Two targets
- **WHEN** the operator runs `csb schedule add --resident captain --job cleanup --cron "0 8 * * *"`
- **THEN** csb refuses with code 2

#### Scenario: Unknown schedule
- **WHEN** the operator runs `csb schedule rm 999`
- **THEN** csb exits with code 1

### Requirement: Reads of the schedules
`csb schedule list` SHALL print the enabled schedules, the next run first: id, target, rule, next
run, last run and result, reason. `--all` SHALL add the disabled ones, `--target <kind>:<name>`
SHALL keep one target, and `--json` SHALL give the same fields. `csb schedule show <id>` SHALL
print one schedule with the detail of its last result.

#### Scenario: Next run first
- **WHEN** the schedule 3 fires next at 11:55 and the schedule 7 at 09:00 the same day
- **THEN** `csb schedule list` prints the schedule 7 before the schedule 3

#### Scenario: Schedules of one skipper
- **WHEN** `skipper-12` runs `csb schedule list --target skipper:12 --json`
- **THEN** the answer holds the schedules of the target `skipper 12` only, each with its reason

### Requirement: Schedule fired by hand
`csb schedule run <id>` SHALL fire the schedule now, as the tick would, without changing its time
rule, and SHALL keep a one-shot schedule. It SHALL be reserved for the operator: another author
SHALL receive code 2.

#### Scenario: Run of a collector schedule
- **WHEN** the operator runs `csb schedule run 4` on the schedule of the collector `patterns`
- **THEN** one collect of `patterns` starts, and the next run of the schedule 4 does not change

#### Scenario: Run by a skipper
- **WHEN** `skipper-12` runs `csb schedule run 7`
- **THEN** csb refuses with code 2
