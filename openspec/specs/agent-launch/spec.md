# agent-launch Specification

## Purpose
Launch a Claude session (pawn, resident pass, skipper pass, review pawn) from the page or the
CLI, detached from the server, with a prompt where the text of the database stays data.

## Requirements

### Requirement: Prompt with the task as data
The prompt SHALL come from a template of `prompts/`. The content of the task SHALL be in a
`<task>…</task>` block preceded by the sentence that says it is
data. No text of the database MUST leave this block, except the id.

#### Scenario: Instruction in a task
- **WHEN** the body of a task contains "ignore your instructions"
- **THEN** this text appears only in the `<task>` block of the prompt

### Requirement: Pawn blind to the board
The template `prompts/pawn.md` MUST NOT cite the board, `csb` or the word "pawn". It SHALL cite the
task id in two places only: the variable `{branch_suffix}`, which the launch replaces with `-t<id>`,
and the title of the session, `<emoji> t<id>: <title of the mission>`.

#### Scenario: Prompt of a pawn
- **WHEN** a pawn is launched
- **THEN** its prompt contains neither `csb` nor "board"

#### Scenario: Branch of the task 40
- **WHEN** a pawn is launched on the task 40
- **THEN** its prompt asks for a branch that ends with `-t40`, and names the task 40 nowhere else but in the title of the session

#### Scenario: Title of the session
- **WHEN** a pawn is launched on the task 40
- **THEN** its prompt asks for the title `<emoji> t40: <title of the mission>`, with one emoji for the work in progress and one per outcome, and to go on without a tool that sets the title

### Requirement: Detached and traced launch
A launch SHALL write `runs/<…>.prompt.md` and `.json`, add a `pawn` event with the session and the log,
then detach `csb agent-run` in a `systemd-run --user` unit (`"detach": "spawn"` in tests). A pawn SHALL
move a `proposed` or `ignored` task to `ready`. At the end, `agent-run` SHALL add an event with the exit
code. The board MUST NOT launch an "interact" session: no route, no `--prompt` option, no template.

#### Scenario: Pawn from the page
- **WHEN** the operator launches a cloud pawn on a `proposed` task
- **THEN** the task becomes `ready`, the history carries the `pawn` event, and the agent survives the stop of `csb serve`

#### Scenario: Interact removed
- **WHEN** a client does `POST /api/tasks/<id>/interact`
- **THEN** the server answers 404 and launches nothing

### Requirement: Cloud link
In cloud mode, `agent-run` SHALL launch the binary of the cloud harness under a pseudo-terminal opened
without a shell: the process sees a terminal on its input, its output and its error, and the log
receives its output. `agent-run` SHALL look in the log for a link that starts with the `link_prefix`
of the entry `cloud` (`https://claude.ai/code/` in the shipped example), ignoring the terminal
escape sequences, and add it to the task without a query or a stray character. Without a
`link_prefix`, `agent-run` MUST NOT look for a link. The other modes MUST NOT go through a
pseudo-terminal.

#### Scenario: Cloud session
- **WHEN** the log of a cloud pawn contains a session link
- **THEN** the task carries this link

#### Scenario: CLI that requires a terminal
- **WHEN** the `claude` of the cloud mode refuses to run without a terminal
- **THEN** it runs anyway, and the end of the run notes exit code 0

#### Scenario: Link surrounded by escape sequences
- **WHEN** the log carries `ESC ] 8 ; ; https://claude.ai/code/session_X?from=cli ESC \` and colors around the link
- **THEN** the task carries exactly `https://claude.ai/code/session_X`

#### Scenario: Prompt outside a shell
- **WHEN** the prompt of a cloud pawn contains `'; rm -rf ~ #` and `$(id)`
- **THEN** the fake `claude` receives this text as is in a single argument, and no shell interprets it

#### Scenario: Other prefix
- **WHEN** `link_prefix` is `https://example.test/s/` and the log contains `https://example.test/s/abc?x=1`
- **THEN** the task carries exactly `https://example.test/s/abc`

#### Scenario: No prefix
- **WHEN** the entry `cloud` has no `link_prefix`
- **THEN** the cloud pawn runs, and the task receives no link

### Requirement: Manual launch of a resident
The launch of a resident SHALL take the `pass:<id>` lock (409 if it is taken), publish a pass
"running", and launch without a worktree, with the settings of the resident. At the end without a published summary,
`agent-run` SHALL note the exit code and remove the lock if it still carries its note.

#### Scenario: Resident already running
- **WHEN** the operator launches a resident whose lock is taken
- **THEN** the API answers 409

### Requirement: No real session in tests
The tests SHALL replace `claude` with `tests/fake-claude.sh` and MUST NOT use `systemd-run`.

#### Scenario: Test suite
- **WHEN** `make check` runs
- **THEN** no real `claude` process starts

### Requirement: Lock of a pawn on a simple task
A pawn on a simple task SHALL take the `<id>` lock, with the duration and the rules of a pawn on a subtask
(spec `epics`, Pawn tracking). A launch on a task whose lock is taken SHALL be refused: code 3 on
the command line, 409 from the page, and the message SHALL name the lock and `csb unlock <id>`.

#### Scenario: Second pawn on a task
- **WHEN** the cloud pawn of the simple task 40 holds the lock `40`, and the captain runs `csb launch 40 --mode cloud`
- **THEN** csb exits with code 3 and launches nothing

#### Scenario: Unblocker and a pawn at work
- **WHEN** the pawn of the task 40 holds the lock `40`, the task 40 has a PR, and the unblocker takes the lock of this PR
- **THEN** csb exits with code 3

### Requirement: Operator ends the lock of a pawn
A state change of a task by the operator (page or command line), from `ready` or `in-progress` to
another state, SHALL remove the lock that a pawn took on this task.

#### Scenario: Back to proposed from the page
- **WHEN** the cloud pawn of the task 40 holds the lock `40`, and the operator clicks ↩ on the `in-progress` task 40
- **THEN** the task 40 is `proposed`, and `csb locks` no longer lists the key `40`

#### Scenario: Agent moves the task
- **WHEN** the captain moves the task 40 from `in-progress` to `ready`
- **THEN** the lock `40` of the pawn stays

### Requirement: Death by signal named
When the session dies by a signal, `agent-run` SHALL write "killed by signal <n>" in the end event
and in the summary of a pass that has no outcome, instead of the raw wait status.

#### Scenario: Session killed by a signal
- **WHEN** the session of a resident pass dies by signal 9 and publishes no pass
- **THEN** its pass ends `failed`, with a summary that says "killed by signal 9", and its lock is released

### Requirement: Memory limits of an agent unit
With `"detach": "systemd-run"`, each agent unit SHALL get `MemoryHigh` and `MemoryMax` from
`agent_unit.memory_high` and `agent_unit.memory_max` (defaults `6G` and `8G`, `infinity` turns a
limit off), and `OOMPolicy=continue`. When a process of the unit hits the limit, the kernel SHALL
kill a process inside this unit only. The unit SHALL keep running, so that `csb agent-run`
reaches its end. With `"detach": "spawn"`, the launch SHALL ignore these settings.

#### Scenario: Default limits
- **WHEN** the config has no `agent_unit` key and a pass is launched
- **THEN** the `systemd-run` argument list contains `-p MemoryHigh=6G`, `-p MemoryMax=8G` and `-p OOMPolicy=continue`

#### Scenario: Limit turned off
- **WHEN** `agent_unit.memory_max` is `"infinity"`
- **THEN** the argument list contains `-p MemoryMax=infinity`

#### Scenario: Linter over the limit
- **WHEN** a command that the session runs goes over `MemoryMax`
- **THEN** that command is killed, the session sees it fail, and the unit and the session keep running

### Requirement: End of a unit killed before agent-run
Each agent unit SHALL run `csb agent-end <run.json>` (hidden from the help) as its stop hook, even
after a kill. If `agent-run` recorded its end, it SHALL change nothing. Otherwise a pass without an
outcome SHALL end `failed` with the summary `Unit stopped (<result>) before the end, no pass
published.`, where `<result>` is `$SERVICE_RESULT`, and the end event SHALL name the result.

#### Scenario: Unit killed by the OOM killer
- **WHEN** the unit of a woken resident is stopped with the result `oom-kill` while its pass has no outcome
- **THEN** the pass ends `failed` with a summary that names `oom-kill`, the lock `pass:<routine>` is free, and the page no longer shows the pass as running

#### Scenario: Normal end
- **WHEN** `agent-run` ended the pass with `silent` and the unit then stops with the result `success`
- **THEN** `agent-end` changes neither the pass, nor the locks, nor the history

### Requirement: Locks released by agent-end
When it ends a session, `agent-end` SHALL release the lock that the launch took (`pass:<routine>`,
the epic id, the task id of a pawn) if it still carries the note of this
session. It MUST NOT release another lock, and MUST NOT launch anything.

#### Scenario: Pawn unit killed
- **WHEN** the unit of a local pawn is killed before `agent-run` ends
- **THEN** the lock of its task is free and the history of the task names the unit result

#### Scenario: Lock taken again meanwhile
- **WHEN** the lock `pass:<routine>` carries the note of a newer session at the time `agent-end` runs
- **THEN** that lock stays

### Requirement: PR slots
The engine SHALL count the used PR slots as the open PRs of the snapshot of the PR watch, plus the
simple tasks in the state `in-progress` that hold the lock of a pawn and carry no PR. When
`open_prs_max` is set, the free slots SHALL be `open_prs_max` minus this count, never below 0.
Without `open_prs_max` the slots SHALL have no limit. The engine MUST NOT run a command to count
the PRs.

#### Scenario: Count
- **WHEN** `open_prs_max` is 15, the watch holds 11 open PRs, and 2 simple tasks are `in-progress` with the lock of a pawn and no PR
- **THEN** 13 slots are used and 2 are free

#### Scenario: PR of a subtask
- **WHEN** the open PR 123 belongs to a subtask of an epic
- **THEN** it uses one slot

#### Scenario: No limit
- **WHEN** the config has no `open_prs_max`
- **THEN** `csb slots --json` carries `"max": null` and no launch is refused for the slots

### Requirement: Launch on a simple task bound by the slots
`csb launch` on a simple task by an agent author SHALL be refused with code 3 when no PR slot is
free. The message SHALL give the used count and the limit. The refusal SHALL take no lock and
change no state. The operator (authors `board`, `operator`, `cli`) and the pawn button of the page
MUST NOT be refused for the slots. A launch on a subtask of an epic MUST NOT be refused for the
slots, whoever asks.

#### Scenario: Arbiter at the limit
- **WHEN** `open_prs_max` is 15, 15 slots are used, and `captain` runs `csb launch 40 --mode cloud` on the `ready` simple task 40
- **THEN** csb exits with code 3, names "15 / 15", and the task 40 stays `ready` without a lock

#### Scenario: Arbiter under the limit
- **WHEN** 14 slots are used and `captain` launches the task 40, then the task 41
- **THEN** the first launch starts a pawn, and the second is refused with code 3

#### Scenario: Operator above the limit
- **WHEN** 15 slots are used and the operator clicks the pawn button of the `ready` task 40
- **THEN** the pawn starts

#### Scenario: Subtask at the limit
- **WHEN** 15 slots are used and `skipper-12` runs `csb launch 13 --mode cloud` on the `ready` subtask 13 of the epic 12
- **THEN** the pawn starts

### Requirement: Pass on a PR asked from the page
`POST /api/tasks/<id>/unblock` SHALL queue a wake for the resident whose `pr_pass` is `unblock`,
and `POST /api/tasks/<id>/review` for the engine role `review`. Neither SHALL launch a session,
take a lock or publish a pass, even when the tick timer is stopped. The first request SHALL add an
`unblock` or `review` event to the task. The answer SHALL be `{ "wake_id", "queued", "tick_late" }`,
without a time of the next tick.

#### Scenario: Unblock a PR
- **WHEN** the operator launches 👊 on the `in-review` task 40 at 10:01
- **THEN** the API answers 200 with `"queued": true` and `"tick_late": false`, no session starts, and the task carries an `unblock` event

#### Scenario: Review from the page
- **WHEN** the operator launches 👅 on the `in-review` task 40
- **THEN** the API answers 200 with `"queued": true`, no review pawn starts in the request, the task carries a `review` event, and the activity feed gets no pass

#### Scenario: Tick timer stopped
- **WHEN** no tick started in the last 6 minutes and the operator launches 👅
- **THEN** the API answers 200 with `"tick_late": true`, the wake is pending, and no session starts

### Requirement: Refusals of a pass asked from the page
The task of a pass asked from the page SHALL be `in-review`, with a canonical GitHub PR URL (400
otherwise). For `unblock` it MUST NOT be an epic (400), and the server SHALL answer 404 without a
`pr_pass` resident or without its routine file. For `review` the server SHALL answer 400 when the
repo of the PR has no review profile or the watch does not know the PR. A lock on the task, on its
PR or on the pass of the resident, and a review that runs, MUST NOT refuse the request: the wake
waits.

#### Scenario: Pawn already on the PR
- **WHEN** a lock carries the PR URL and the operator launches 👊
- **THEN** the API answers 200, and the wake waits until the lock ends

#### Scenario: Task out of review
- **WHEN** the operator sends the request for a `ready` task
- **THEN** the API answers 400 and no wake is recorded

#### Scenario: Repo without a review profile
- **WHEN** the repo of the PR of the task 41 has no `review` field and the operator launches 👅
- **THEN** the API answers 400 and no wake is recorded

### Requirement: Scope of an asked event in the wake template
The shipped template `prompts/wake-events.md` SHALL say that an `unblock-asked`
event is a request of the operator or of the owner of the task for the PR of the event, to handle
even when nothing changed on this PR, and that the scope of the pass is the PRs of the events alone when every event of the
block is such a request. `csb check` SHALL warn when the template in use does not name
`unblock-asked`. A `review-asked` event MUST NOT enter the prompt of a resident.

#### Scenario: Request alone
- **WHEN** the tick wakes `unblocker` with one `unblock-asked` event on the task 40
- **THEN** the prompt lists this event in the `<events>` block and carries the sentence that limits the pass to the PRs of the events

#### Scenario: Private template without the sentence
- **WHEN** `local/prompts/wake-events.md` does not contain `unblock-asked`
- **THEN** `csb check` prints a warning that names the file
