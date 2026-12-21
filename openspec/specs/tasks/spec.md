# tasks Specification

## Purpose
Keep one mission per task, without duplicates, with a state cycle, a justified complexity and an
event history that the agents and the operator read.

## Requirements

### Requirement: Unique fingerprint
Each task SHALL carry a stable fingerprint (`sentry:<id>`, `pr:<n>@<sha>`, `flaky:<test>`…), unique in
the `tasks` table. The duplicate check and the insert SHALL be done in the same `BEGIN IMMEDIATE`
transaction.

#### Scenario: Duplicate
- **WHEN** an agent creates a task whose fingerprint already exists
- **THEN** csb refuses with exit code 3 and creates nothing

#### Scenario: Two simultaneous creations
- **WHEN** two agents create a task with the same fingerprint at the same time
- **THEN** only one task exists at the end

### Requirement: State cycle
A task SHALL have one state among `proposed`, `ready`, `in-progress`, `in-review`, `merged`, `ignored`,
`paused`. `merged` and `ignored` are the closed states. `paused` is the paused state: neither open nor
closed. Each state change SHALL add a `state` event.

#### Scenario: State change from the page
- **WHEN** the operator does `POST /api/tasks/<id>/state` with `{ "state": "ignored", "note": "out of scope" }`
- **THEN** the state changes and the history carries a `state` event with the note as the reason

### Requirement: Justified complexity
The complexity SHALL be `easy`, `not-easy` or `forbidden`. Outside `easy`, `complexity_icon` (one
emoji) and `complexity_reason` (one line) SHALL be present.

#### Scenario: not-easy without a reason
- **WHEN** an agent creates a `not-easy` task without an icon or a reason
- **THEN** csb refuses with exit code 2

### Requirement: Idempotent history
The events of a task SHALL be unique by `(task_id, source_ref)`. The `pawn` event SHALL be rewritten
on each write.

#### Scenario: Replayed import
- **WHEN** an agent replays the addition of an event with the same `source_ref`
- **THEN** the history keeps a single event

### Requirement: UTC dates
All dates SHALL be in ISO 8601 UTC, for example `2026-11-18T09:12:00Z`.

#### Scenario: Dated event
- **WHEN** csb writes an event
- **THEN** its date ends with `Z`

### Requirement: Editable operator note
An operator note SHALL be editable: a `note` event with author `board`, or a `notes` event with author
`operator`. Any other event MUST NOT be editable (code 2, 400). The edit SHALL replace the body, keep
the date and the author, and update the date of the task. Only the page and the authors `board`,
`operator` and `cli` SHALL edit a note. An empty body SHALL be refused.

#### Scenario: Edit a note from the page
- **WHEN** the operator does `POST /api/events/<id>/edit` with `{ "body": "corrected text" }` on their note
- **THEN** the history shows "corrected text" in place of the old text, at the same date

#### Scenario: Agent event
- **WHEN** the page tries to edit a `diagnosis` event or a `state` event
- **THEN** the API answers 400 and the event does not change

#### Scenario: Agent on the command line
- **WHEN** `unblocker` runs `csb event-edit <id> --body x` on an operator note
- **THEN** csb refuses with code 2

#### Scenario: Missing event
- **WHEN** the id designates no event
- **THEN** csb exits with code 1 and the API answers 404

### Requirement: Pause a task
A task SHALL become `paused` from any state except `merged` (code 2), without a reason asked, with
`csb pause <id>`, `csb update <id> --state paused` or `POST /api/tasks/<id>/state`. The database SHALL
keep the pause date and the previous state. A task MUST NOT be born `paused` (code 2). `csb pause` on
an already paused task SHALL refresh the pause date and keep the previous state.

#### Scenario: Pause a task with a PR
- **WHEN** the operator runs `csb pause 12` on an `in-review` task
- **THEN** the task is `paused`, `paused_from` is `in-review`, `paused_at` is today's date and the history carries `in-review → paused`

#### Scenario: Merged task
- **WHEN** the operator runs `csb pause 12` on a `merged` task
- **THEN** csb refuses with code 2

#### Scenario: Pause that restarts
- **WHEN** the operator runs `csb pause 12` on a task paused for 9 days
- **THEN** `paused_at` becomes today's date and `paused_from` does not change

### Requirement: Resume a task
`csb resume <id>` and `POST /api/tasks/<id>/resume` SHALL put a `paused` task back in its state from
before the pause, or in `proposed` if that state was `ignored` or unknown, and clear the pause date. A
task that is not paused SHALL give code 2 (400). An epic resumed in `proposed` SHALL keep the approved
plan rule.

#### Scenario: Resume a task rejected by mistake
- **WHEN** the operator pauses an `ignored` task, then resumes it
- **THEN** the task is `proposed`

#### Scenario: Resume a task in progress
- **WHEN** the operator pauses an `in-progress` task, then resumes it
- **THEN** the task is `in-progress` and `paused_at` is empty

### Requirement: Pause authors
Entering `paused` or leaving it SHALL be reserved for the authors `board`, `operator` and `cli`,
and, for a task outside an epic, for the `arbiter` resident (`captain`). Any other author SHALL
receive code 2, without changing anything and without launching an agent.

#### Scenario: An agent on a paused task
- **WHEN** `unblocker` runs `csb update 12 --state in-progress` on the `paused` task 12
- **THEN** csb refuses with code 2 and the task stays paused

#### Scenario: Arbiter on a subtask
- **WHEN** `captain` runs `csb pause 13` on the subtask 13 of the epic 12
- **THEN** csb refuses with code 2 and the subtask 13 keeps its state

#### Scenario: Arbiter on an epic
- **WHEN** `captain` runs `csb resume 12` on the `paused` epic 12
- **THEN** csb refuses with code 2, and `csb resume 12` without an agent resumes it

### Requirement: Go-ahead by the operator only
Moving a simple task (no epic, no subtask) from `proposed` to `ready`, `in-progress` or
`in-review` is the go-ahead. It SHALL be reserved for the authors `board`, `operator` and `cli`. A
`paused` task SHALL count by the state it left. Any other author SHALL receive code 2, a message
that says that only the operator gives the go-ahead to a proposed task, and nothing SHALL be
written. This SHALL hold for `csb update --state` and for `csb launch` on a proposed task. An
agent SHALL still create a task `ready` (`csb add --state ready`, `csb add --follows`), set a
`proposed` task `ignored`, and resume a task (a resume never leaves `proposed`). The engine steps
(PR watch, pawn report) SHALL move the states as before. An epic and its subtasks keep their own
rules (spec `epics`).

#### Scenario: The captain moves a proposed task
- **WHEN** `captain` runs `csb update 12 --state ready` on the `proposed` simple task 12
- **THEN** csb exits with code 2, the message says that only the operator gives the go-ahead to a proposed task, and task 12 stays `proposed` with no new event

#### Scenario: The captain launches a pawn on a proposed task
- **WHEN** `captain` runs `csb launch 12 --mode cloud` on the `proposed` simple task 12
- **THEN** csb exits with code 2, no pawn starts, and task 12 stays `proposed`

#### Scenario: A pause taken from proposed
- **WHEN** `captain` pauses the `proposed` task 12, then runs `csb update 12 --state ready`
- **THEN** csb exits with code 2 and task 12 stays `paused`

#### Scenario: The operator gives the go-ahead
- **WHEN** the operator clicks ✅ Ready on the `proposed` task 12, or runs `csb update 12 --state ready`
- **THEN** task 12 is `ready` and its cloud pawn starts

#### Scenario: The arbiter draws a task
- **WHEN** `captain` runs `csb add --agent lookout --fingerprint sentry:1 --state ready …`
- **THEN** the task is created `ready`

#### Scenario: The PR watch links a PR to a proposed task
- **WHEN** the PR watch finds the PR of the `proposed` task 12
- **THEN** task 12 is `in-review`

### Requirement: Paused task outside the default list
`csb list` without `--state` or `--all` SHALL return the open tasks only, without the `paused` tasks.
`csb list --state paused` SHALL return them.

#### Scenario: List of the captain
- **WHEN** a task is `paused`
- **THEN** `csb list` does not return it and `csb list --state paused` returns it

### Requirement: Paused state in the schema
The schema SHALL let `tasks` accept `paused` and carry `paused_at` and `paused_from`, without losing
any task, event, question or signal link.

#### Scenario: Existing database
- **WHEN** csb opens a database that has tasks, events and questions
- **THEN** the database keeps all its rows

### Requirement: Read the operator notes
`csb events --by-operator` SHALL list the operator notes (`note` type with author `board`, `notes`
type with author `operator`) of all tasks and epics, from the oldest to the newest, with the id, the
date, the author, the type, the body and the task (id, title, state, parent epic). `--since <date>`
SHALL keep the notes after the date. `--since-last <agent>` SHALL keep the notes after the last
published pass of the agent, outside the current session; without a pass, all the notes. The body of a
note SHALL stay as is (data).

#### Scenario: Since the last pass of the captain
- **WHEN** the captain published a pass at 10:00 and the operator wrote a note at 09:00 and one at 11:00
- **THEN** `csb events --by-operator --since-last captain --json` returns only the 11:00 note

#### Scenario: Agent notes excluded
- **WHEN** `unblocker` adds a note to a task
- **THEN** `csb events --by-operator` does not return it

### Requirement: Refusal reason
An `ignored` task SHALL be able to carry a `closed_reason` among `duplicate`, `too-complex`,
`too-big`, `out-of-scope`, `wrong`, `no-value`, `other`, or empty. A reason SHALL be refused
(code 2, 400) when the final state is not `ignored`, and a reason outside the list SHALL be
refused. The reason SHALL be cleared when the task leaves `ignored` for a state other than
`paused`. The reason SHALL enter the history and come out in `csb show --json` and
`/api/board`. The schema SHALL carry the column, with an empty reason for tasks without one.

#### Scenario: Reject with a reason by the CLI
- **WHEN** the operator runs `csb update 4 --state ignored --closed-reason duplicate`
- **THEN** task 4 is `ignored`, `show --json` carries `closed_reason` = `duplicate`, and the `state` event says "Refusal reason: duplicate."

#### Scenario: Reason without a rejection
- **WHEN** an agent runs `csb update 4 --state ready --closed-reason wrong`
- **THEN** csb exits with code 2 and nothing changes

#### Scenario: Repropose a task
- **WHEN** an `ignored` task with a reason becomes `proposed` again
- **THEN** its reason is empty

### Requirement: Trace of a field update
An update of a task that changes at least one text field SHALL write one `edit` event. Its body SHALL
start with one line that names the changed fields, followed by the note of the update when given. Its
column `before` SHALL hold a JSON object with the old value of each changed field. An update that
changes no field MUST NOT write an `edit` event. A change of state SHALL keep its `state` event.

#### Scenario: Plan changed
- **WHEN** the skipper runs `csb update 12 --follow-up @plan.md --status "J2 created"`
- **THEN** the epic 12 carries one `edit` event whose first line names Follow-up and Status, and whose `before` holds the two old values

#### Scenario: Same value
- **WHEN** an agent runs `csb update 12 --status` with the current status
- **THEN** no `edit` event is written

### Requirement: Kind reserved to the engine
`csb event --kind edit` SHALL be refused with code 2.

#### Scenario: Forged edit
- **WHEN** an agent runs `csb event 12 --kind edit --body "x"`
- **THEN** csb exits with code 2 and writes nothing

### Requirement: Task created by the operator
`POST /api/tasks` SHALL create a task from a title, a PR URL, a source URL, a repo and notes, all
optional. A request with no filled field, a URL that is not http(s), or an unknown repo SHALL be
refused with status 400 and SHALL create nothing. The task SHALL carry the origin `operator`, the
complexity `not-easy` and the first arbiter of the registry as its agent. The notes SHALL be written
as a `notes` event of author `operator` in the same transaction.

#### Scenario: PR link only
- **WHEN** the operator posts `{ "pr_url": "https://example.test/acme/app/pull/42" }`
- **THEN** an `in-review` task exists with this PR, the origin `operator` and the agent `captain`

#### Scenario: Notes only
- **WHEN** the operator posts `{ "notes": "The export page times out for large accounts.\nSeen twice this week." }`
- **THEN** a `proposed` task exists, its history carries a `notes` event of `operator` with the two lines

#### Scenario: Empty form
- **WHEN** the operator posts `{ "title": "  ", "notes": "" }`
- **THEN** the API answers 400 and no task is created

#### Scenario: Registry without an arbiter
- **WHEN** no resident of the registry is an arbiter
- **THEN** the API answers 400 and the message says that an arbiter is needed

### Requirement: State of an operator task
A task created by the operator SHALL be `in-review` when it has a PR URL, and `proposed` otherwise.

#### Scenario: With a PR
- **WHEN** the operator posts a PR URL and notes
- **THEN** the task is `in-review`

#### Scenario: Without a PR
- **WHEN** the operator posts a title and a source URL
- **THEN** the task is `proposed`

### Requirement: Title and fingerprint of an operator task
A task created by the operator without a title SHALL take as its title the repository and number of
its PR, otherwise the first line of its notes cut to 90 characters, otherwise its source URL. Its
fingerprint SHALL be `operator:<PR URL>` when it has a PR, otherwise `operator:<source URL>`,
otherwise `operator:<creation date>`.

#### Scenario: Title from the PR
- **WHEN** the operator posts only the PR URL `https://example.test/acme/app/pull/42`
- **THEN** the title of the task is "acme/app#42" and its fingerprint is `operator:https://example.test/acme/app/pull/42`

#### Scenario: Title from the notes
- **WHEN** the operator posts only notes whose first line has 140 characters
- **THEN** the title of the task is the first 90 characters of this line

### Requirement: No second task for a PR
`POST /api/tasks` SHALL answer 409 when a task already carries the same PR URL, whatever its state,
or when the fingerprint exists. The answer SHALL give the id of the existing task.

#### Scenario: PR already tracked
- **WHEN** the task 40 is `in-review` with the PR 123, and the operator posts the URL of the PR 123
- **THEN** the API answers 409 with the id 40, and no task is created

#### Scenario: PR of a merged task
- **WHEN** the task 41 is `merged` with the PR 124, and the operator posts the URL of the PR 124
- **THEN** the API answers 409 with the id 41

### Requirement: Operator task wakes the arbiter, launches nothing
The creation of a `proposed` operator task SHALL record the `task-proposed` wake event as any
creation of a `proposed` task does. The creation of an `in-review` operator task SHALL record a
`note` wake event for the task. The creation MUST NOT launch an agent. The operator SHALL be able to pause the task
right after its creation.

#### Scenario: Arbiter subscribed
- **WHEN** `captain` carries `"wake_on": ["task-proposed"]` and the operator creates a task without a PR link from the page
- **THEN** `csb wakes` lists one pending wake of kind `task-proposed` for `captain`, and no session starts before the next tick

#### Scenario: Task with a PR link
- **WHEN** `captain` carries `"wake_on": ["note"]` and the operator creates a task with a PR link
- **THEN** `csb wakes` lists one pending wake of kind `note` for `captain`, and none of kind `task-proposed`

#### Scenario: Pause right away
- **WHEN** the operator creates a task with a PR link, then pauses it
- **THEN** the task is `paused` with `paused_from` equal to `in-review`

#### Scenario: PR merged after the creation
- **WHEN** the operator creates a task with the link of the PR 123, and the watch then reads the PR 123 as merged
- **THEN** the task is `merged`

### Requirement: Go-ahead launches the pawn
The go-ahead of the operator on a simple task SHALL launch its cloud pawn in the same request, as
the pawn button does, never refused by the PR slots: ✅ on a proposed task, `csb update --state
ready` of the operator on a proposed task, and "Create task" of a signal. No pawn SHALL start for a
`forbidden` task, a task with a PR, a task under a lock, or a failed launch; the task SHALL stay
`ready` and the answer SHALL say why. `csb add --state ready` SHALL launch nothing.

#### Scenario: Go-ahead on a proposed task
- **WHEN** the operator runs `csb update 12 --state ready` on the `proposed` simple task 12
- **THEN** the output says `pawn: started`, the pawn holds the lock of task 12

#### Scenario: Forbidden task
- **WHEN** the operator clicks ✅ Ready on the `proposed` forbidden task 13
- **THEN** task 13 is `ready`, no pawn starts, and the answer says that the task is forbidden

#### Scenario: Task created ready
- **WHEN** the operator runs `csb add … --state ready`
- **THEN** the task is `ready` and no pawn starts

### Requirement: Follow-up task
`csb add --follows <id>` SHALL create a new simple task that follows a closed simple task (`merged`
or `ignored`). The engine SHALL set its fingerprint: the fingerprint of the first task of the
chain, then `#` and its rank in the chain (2 for the first follow-up). `--fingerprint` with
`--follows` SHALL be refused with code 2. A task SHALL have at most one follow-up. The followed
task MUST NOT change.

#### Scenario: Second try after a merge
- **WHEN** the task 40 with the fingerprint `sentry:APP-1` is `merged`, and `captain` runs `csb add --follows 40 --title "fix: …" --facts @facts.md`
- **THEN** a new task exists with the fingerprint `sentry:APP-1#2`, it follows the task 40, and the task 40 is still `merged` with its PR

#### Scenario: Third try
- **WHEN** the task with the fingerprint `sentry:APP-1#2` is closed and the arbiter adds a task that follows it
- **THEN** the new task has the fingerprint `sentry:APP-1#3`

#### Scenario: Open task
- **WHEN** an agent runs `csb add --follows 40` while the task 40 is `in-review`
- **THEN** csb refuses with code 2 and creates nothing

#### Scenario: Already followed
- **WHEN** the task 40 already has a follow-up and an agent adds a second one
- **THEN** csb refuses with code 3 and names the follow-up

### Requirement: Authors and agent of a follow-up task
`csb add --follows` SHALL be reserved for the arbiter and the operator; another author SHALL
receive code 2. Without `--agent`, the new task SHALL take the agent of the followed task. An epic
and a subtask of an epic MUST NOT be followed nor follow: code 2.

#### Scenario: Sensor adds a follow-up
- **WHEN** `lookout` runs `csb add --follows 40 --title "fix: …"`
- **THEN** csb refuses with code 2

#### Scenario: Agent kept
- **WHEN** the task 40 has the agent `lookout`, and `captain` adds a follow-up without `--agent`
- **THEN** the new task has the agent `lookout`

#### Scenario: Epic
- **WHEN** an agent runs `csb add --follows 12` on the closed epic 12
- **THEN** csb refuses with code 2

### Requirement: Earlier try in the reads and the mission
`csb show --json`, `csb list --json` and `/api/board` SHALL carry `follows` and `followed_by` on
each task (task ids, or `null`). The short view and the mission text of a follow-up task SHALL
name the earlier try: its title, its outcome (`merged` or `ignored`, with the date) and its PR
URL when it has one. The mission text MUST NOT name the board.

#### Scenario: Mission of a second try
- **WHEN** a pawn starts on a task that follows the `merged` task 40, whose PR is the PR 123
- **THEN** its prompt carries the URL of the PR 123 and the date of its merge, and still contains neither `csb` nor "board"

#### Scenario: Task without an earlier try
- **WHEN** an agent runs `csb show 41 --json` on a task that follows nothing
- **THEN** the object carries `"follows": null`

### Requirement: Pawn held by the login outage
During the outage of `login`, or when the cloud launch of a go-ahead fails and the login check
fails, the go-ahead SHALL answer `pawn: not started: login outage` and hold the pawn: the task stays
`ready` and gets one event that says so. The first tick whose login check passes SHALL
launch the held pawn with the rules of the go-ahead, unless the task is no longer `ready`, has a PR,
or is under a lock.

#### Scenario: Go-ahead during the login outage
- **WHEN** the outage of `login` is open and the operator clicks ✅ Ready on the `proposed` simple task 14
- **THEN** task 14 is `ready`, the answer says `pawn: not started: login outage`, and the pawn of task 14 is held

#### Scenario: Pawn starts after the login
- **WHEN** task 12 is held during the outage, and the operator then logs in
- **THEN** the next tick lifts the outage, launches the cloud pawn of task 12 and prints it

#### Scenario: Task paused meanwhile
- **WHEN** task 12 is held, then the operator pauses it, then the login check passes
- **THEN** no pawn starts for task 12
