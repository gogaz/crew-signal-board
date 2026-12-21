# base-team Specification

## Purpose

Ship with the repo residents that work without a private file, short enough that each operator
replaces them, and whose steps required by the engine live outside the replaceable skills.

## Requirements

### Requirement: Shipped residents
The repo SHALL ship `residents.json` at the root with the residents `captain` (arbiter),
`unblocker` (pass `unblock`), `cartographer` and `lookout`, and the key
`contract` that names the skill `contract`. No shipped resident SHALL carry `epics_need_operator`.
Each resident SHALL have its skill in `skills/<id>/SKILL.md`, and the repo SHALL ship
`skills/skipper/SKILL.md`. The shipped registry MUST NOT carry a persona name nor a resident that
reviews the PRs.

#### Scenario: Clone without a private folder
- **WHEN** a person clones the repo, writes a minimal config and runs `csb skills sync`
- **THEN** `out/skills/` contains the six skills, and `/api/board` lists the four residents under their ids

### Requirement: No engine step in a skill
A base skill other than `contract` MUST NOT contain a `csb` command. The skill `contract` SHALL
describe each step of the engine, sorted by right of the registry (`notes_signals`,
`creates_tasks`, `arbiter`, `pr_pass`). `make check` SHALL fail when a base skill other than
`contract` contains `csb ` followed by a command.

#### Scenario: Step in a skill
- **WHEN** `skills/captain/SKILL.md` contains `csb review get`
- **THEN** `cargo test` fails and cites the file

#### Scenario: Replaced skill
- **WHEN** the operator replaces `captain` with a private skill that cites no command
- **THEN** the assembled skill contains the contract, so the command that reads the verdict of a PR

#### Scenario: Candidates of a project
- **WHEN** the operator runs `csb skills sync` on a clone without a private folder
- **THEN** `out/skills/cartographer/SKILL.md` holds `csb epic candidates` in the section of the right `creates_tasks`

### Requirement: Skill named by the registry
A resident MAY carry `skill`, the name of the folder of its skill; the default SHALL be its `id`.
`csb skills sync` SHALL assemble the skills that the merged registry names, the contract, the skill
of the skipper, and no other folder. A named skill absent from the base and from `local/` SHALL make
the command exit with code 2 and the id of the resident.

#### Scenario: Private skill under another name
- **WHEN** `local/residents.json` carries the resident `unblocker` with `"skill": "pr-driver"`, and `local/skills/pr-driver/` exists
- **THEN** `out/skills/` contains `pr-driver` and does not contain `unblocker`

#### Scenario: Skill not found
- **WHEN** the registry names the skill `absent` for the resident `lookout`
- **THEN** `csb skills sync` exits with code 2 and cites `lookout` and `absent`

### Requirement: Short skill
Each base skill other than `contract` SHALL hold in 60 lines at most and MUST NOT set a cap, a
threshold, the name of a third-party tool or a degree of autonomy: it SHALL say that these choices
belong to the private skill of the operator.

#### Scenario: Skill too long
- **WHEN** `skills/captain/SKILL.md` exceeds 60 lines
- **THEN** `cargo test` fails and cites the file and its number of lines

### Requirement: Go-ahead in the base skills
The skill `contract` MUST NOT tell an arbiter to give the go-ahead to a proposed task. It SHALL
say, under the right `arbiter`, that only the operator gives the go-ahead to a proposed task, and
that the arbiter draws `ready` tasks from the due signals. The skill `captain` SHALL say that the
captain gives no go-ahead to a proposed task.

#### Scenario: Arbiter section
- **WHEN** the arbiter reads its assembled skill
- **THEN** it finds no `csb update <id> --state ready`, and the sentence that only the operator gives the go-ahead to a proposed task

### Requirement: Urgent task of a resident
The skill `contract` SHALL keep the rule that a sensor creates no task from its own signals, and
SHALL add one exception: a resident with `creates_tasks` MAY create a `proposed` task when it is
urgent or critical and cannot wait for its signal to become due (a regression in production that
touches users now, a loss or a leak of data, a broken deploy, a security hole). Its status SHALL say
why now. Loud is not urgent. Only the operator gives the go-ahead.

#### Scenario: Security hole
- **WHEN** `lookout` finds an exploited advisory on a dependency of the repo
- **THEN** it may run `csb add --agent lookout …` and the task is `proposed`

### Requirement: Muted signal in the contract
The skill `contract` SHALL say, under the right `notes_signals`, that the answer of `csb signal
note` on a muted signal tells the sensor to stop noting it, to exclude the precise case at the
source (never a whole service), to keep the query of the source with its exclusions in its memory,
and to remove the exclusion once the signal is unmuted.

#### Scenario: Sensor reads its contract
- **WHEN** a sensor reads its assembled skill
- **THEN** it finds what to do when `csb signal note` says `muted since`

### Requirement: Pawn of a go-ahead in the captain skill
The base skill of the captain SHALL say that the board launches the pawn at the operator's go-ahead,
and that the captain launches a `ready` task only when it has no pawn.

#### Scenario: Ready task with a pawn
- **WHEN** the captain reads its base skill
- **THEN** it finds that it launches only the ready tasks that have no pawn

### Requirement: Manual epic in the base skills
The skill `skipper` SHALL say, without a `csb` command, that the engine launches no pawn for a
manual epic, and that the skipper launches the pawn of a subtask only when the operator asks. The
skill `contract` SHALL say where a skipper reads the mode of its epic. Neither skill SHALL tell an
agent to change the mode of an epic.

#### Scenario: Skipper skill
- **WHEN** an agent reads the assembled skill of the skipper
- **THEN** it finds the rule of the manual epic, and the command that launches a pawn in the contract part only

#### Scenario: No mode command for an agent
- **WHEN** `make check` reads the base skills
- **THEN** no base skill contains `csb epic skipper-mode`

### Requirement: Draw of the arbiter in the contract
The skill `contract` SHALL say, under the right `notes_signals`, that a sensor notes its signals,
writes the context of a signal that becomes due as an annotation, and leaves the creation of the
task to the arbiter. It SHALL say, under the right `arbiter`, that the arbiter reads the due
signals of every sensor, creates the task of the ones it takes with the agent of the signal,
launches its pawn in the same pass while a PR slot is free, and declines the others.

#### Scenario: Sensor section
- **WHEN** an agent with `notes_signals` reads its assembled skill
- **THEN** it finds the note, the annotation of a due signal, and no step that creates a task from its own signals, except an urgent proposed task (spec `base-team`, "Urgent task of a resident")

#### Scenario: Arbiter section
- **WHEN** the arbiter reads its assembled skill
- **THEN** it finds the due list, the slots, the creation with the agent of the signal, the launch and the decline

### Requirement: Returning signal in the contract
The skill `contract` SHALL say, under the right `arbiter`, that a due entry that names a closed
task (reason `persistent` or `declined`) is taken by a follow-up task. The follow-up SHALL say what the earlier try did and why it was not
enough.

#### Scenario: Entry with a closed task
- **WHEN** the arbiter reads its assembled skill
- **THEN** it finds the step that adds a follow-up task and what its text must say

### Requirement: No task without a pawn in the contract
The skill `contract` SHALL say that a need that no pawn can meet (a setting of the operator's
machine, a secret, a decision) is a to-do without a task or a question, never a task. The base
skill of the arbiter SHALL say that a task whose pawn ends without a PR goes back to the memory:
the arbiter reads the verdict of the pawn, closes the task, and declines, splits or notes anew the
signals.

#### Scenario: Setting of the machine
- **WHEN** a sensor finds that a tool of the operator's machine needs a setting
- **THEN** its contract tells it to leave a to-do without a task, and no task is created

#### Scenario: Pawn that stops
- **WHEN** the arbiter reads its base skill
- **THEN** it finds what to do with a report `replan`, `blocked` or `drop`, with no `csb` command outside the contract

### Requirement: Epic rule in the contract
The skill `contract` SHALL say, in its rules for every resident, that an epic and its subtasks
belong to the skipper of the epic: a resident reads them, asks about a PR with `--ref`, tells the
skipper with a comment, and writes nothing else on them. It MUST NOT tell an arbiter to approve the plan of an epic.

#### Scenario: Assembled skill of the arbiter
- **WHEN** the operator runs `csb skills sync` on a clone without a private folder
- **THEN** `out/skills/captain/SKILL.md` holds the epic rule and does not contain `csb epic validate`

### Requirement: Closing work in the skipper skill
The skill `skipper` SHALL say, without a `csb` command, what the skipper does when the operator
asks to close its epic: read the reason, end the closing work, then close the epic, or ask the
operator to keep it open when it has arguments. The skill `contract` SHALL say where a skipper
reads the closing phase and with which step it closes its epic. No base skill SHALL tell an agent
to ask a closing or to leave the closing phase.

#### Scenario: Skipper skill
- **WHEN** an agent reads the assembled skill of the skipper
- **THEN** it finds the closing work, and the commands in the contract part only

#### Scenario: No closing command for an agent
- **WHEN** `make check` reads the base skills
- **THEN** no base skill contains `csb epic close` or `csb epic keep`

### Requirement: Aftercare in the skipper skill
The skill `skipper` SHALL say that the skipper decides during the preparation whether its epic
needs an aftercare phase after the last merge, writes in the epic what this phase watches and for
how long, and updates it as the epic moves. The skill SHALL say that not every epic needs one, and
that the aftercare is part of the closing work.

#### Scenario: Aftercare named
- **WHEN** an agent reads the base skill of the skipper
- **THEN** it finds the aftercare in the preparation and in the closing work, with no number of days set by the skill

### Requirement: Wake asked for later in the base skills
The contract SHALL give, in its section of the skipper, the command that asks a wake of the epic
at a date and the command that lists the schedules of the epic. The skipper skill SHALL say, with
no command, that a skipper that waits for something at a known date asks to come back at this
date instead of writing the wait in the status only, and that the aftercare of an epic uses it.

#### Scenario: Command in the contract only
- **WHEN** the base skills are read
- **THEN** `csb schedule` appears in the contract and in no other base skill

#### Scenario: Skipper skill names the wake
- **WHEN** the skipper skill is read
- **THEN** it says that a wait with a known date asks a wake at this date
