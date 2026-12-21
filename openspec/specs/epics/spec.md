# epics Specification

## Purpose
Carry a product project of several PRs in an epic task, orchestrated by the admiral (board code,
without a model) and commanded pass after pass by a skipper, with attached subtasks and no further
depth.

## Requirements

### Requirement: Shape of an epic
An epic SHALL be a task of the agent `skipper` without a parent. Its emoji is optional at creation:
the skipper chooses it at its first pass (`csb update <id> --emoji …`). An emoji SHALL be 1 to 8
characters long, without ASCII. Two open epics MUST NOT carry the same emoji. An epic without an
emoji is displayed with the neutral icon 🎖️.

#### Scenario: Emoji already taken
- **WHEN** a skipper or the operator gives an epic the emoji of another open epic
- **THEN** csb refuses with code 3 (409 by the API)

#### Scenario: Epic without an emoji
- **WHEN** the operator creates an epic without an emoji
- **THEN** csb creates it and the page displays it with 🎖️

### Requirement: Subtasks on a single level
The parent of a subtask SHALL be an epic. `parent_id` SHALL be set at creation only. A subtask MUST NOT
have an emoji or a subtask.

#### Scenario: Sub-subtask
- **WHEN** an agent creates a task whose parent is a subtask
- **THEN** csb refuses with code 2

### Requirement: Creation and origin of an epic
`csb epic add` and `POST /api/epics` SHALL create a manual epic, `proposed`, investigation, origin
`operator`, complexity `not-easy`, fingerprint `epic:<source URL>` or `epic:<date>`, and the raw
notes as a `notes` event of `operator` in one transaction. The API SHALL then launch a skipper: the
one pass that the operator's creation asks. `csb add --agent skipper` without a parent SHALL create
an automatic epic, origin `agent`, `proposed`.

#### Scenario: Epic of an agent already ready
- **WHEN** an agent runs `csb add --agent skipper --state ready` without `--parent`
- **THEN** csb refuses with code 2 and creates nothing

#### Scenario: Same source
- **WHEN** the operator creates a second epic with the same source page
- **THEN** the API answers 409

#### Scenario: Epic made by hand
- **WHEN** the operator runs `csb epic add --title "Dark mode"`
- **THEN** the new epic is manual, `proposed`, with origin `operator`

#### Scenario: Epic made from the page
- **WHEN** the operator creates the epic 12 with the "New epic" form
- **THEN** the epic 12 is manual, one skipper pass starts on it, and a later tick or admiral turn launches nothing for it

#### Scenario: Epic made by an agent
- **WHEN** an agent runs `csb add --agent skipper` without `--parent`
- **THEN** the new epic is automatic

#### Scenario: Mini-epic of a resident
- **WHEN** `cartographer` runs `csb add --agent skipper --fingerprint debt:routes --title "Remove dead routes"` without `--parent`
- **THEN** a `proposed` epic exists with the origin `agent`

### Requirement: Approved plan
The plan of an epic SHALL be approved when the open epic leaves `proposed`. This move to `ready`,
`in-progress` or `in-review` SHALL be reserved for the operator (authors `board`, `operator` and
`cli`), whatever the origin and the creator of the epic; any other author receives code 2.
`csb epic validate <id>` SHALL do `proposed → ready`.

#### Scenario: The skipper does not approve its plan
- **WHEN** `skipper-12` runs `csb update 12 --state in-progress` on the `proposed` epic 12
- **THEN** csb refuses with code 2

#### Scenario: The captain and an operator epic
- **WHEN** the captain runs `csb epic validate 12` on an epic with origin `operator`
- **THEN** csb refuses with code 2

#### Scenario: Agent epic that needs the operator
- **WHEN** the agent `cartographer` (with the old right `epics_need_operator`) creates a mini-epic, then the captain runs `csb epic validate` on it
- **THEN** csb refuses with code 2, and `csb --author board epic validate` sets it `ready`

#### Scenario: The captain and an agent epic
- **WHEN** `lookout` (without the old right) creates a mini-epic, then the captain runs `csb epic validate` on it
- **THEN** csb refuses with code 2, and the message says that only the operator approves the plan of an epic

#### Scenario: Approval by an answer of the captain
- **WHEN** the captain answers "✅ Approve the plan" to a question of `skipper-12` on the `proposed` epic 12 of origin `agent`
- **THEN** the answer is recorded and the epic 12 stays `proposed`

### Requirement: Skipper pass
A skipper pass SHALL take the lock whose key is the id of the epic (TTL 120 min), publish a pass of
the agent `skipper-<id>`, and MUST NOT write an event in the epic. The skipper SHALL run with the
`skipper` argv of the harness, without `git commit` or `git push`, and its template SHALL limit its
writing to `runs/epics/<id>/`. It SHALL start only
at the creation of the epic from the page, on a button of the page, with `csb epic launch`, at the
admiral turn and at a tick that delivers its wakes.

#### Scenario: Lock taken
- **WHEN** the operator launches a skipper on the epic 12 while the lock `12` is taken
- **THEN** the API answers 409 and no agent starts

#### Scenario: Lock of the skipper
- **WHEN** a skipper pass runs on the epic 12
- **THEN** `csb locks` lists the key `12`

#### Scenario: Skipper woken by a tick
- **WHEN** `skipper-12` has a pending wake of kind `pr-merged`, the lock `12` is free, and the tick runs
- **THEN** a skipper pass starts on the epic 12, and its reason names `pr-merged`

### Requirement: Pawn tracking
A pawn on a subtask SHALL take the `<id>` lock (480 min for a local pawn). The end of a local pawn SHALL remove it
and SHALL write a `pawn` event with the exit code, the PR found in the log or "No PR in the log", and the
log path. The end of the launcher of a cloud pawn MUST NOT remove the lock, and SHALL write a `pawn`
event "Cloud session created." with the exit code and the log path: the PR watch and the pawn
report end the lock (specs `pr-watch` and `pawn-report`), otherwise its TTL.

#### Scenario: Pawn finished without a PR
- **WHEN** the local pawn of a subtask ends without a PR URL in its log
- **THEN** the subtask carries "Session ended, exit code 0. No PR in the log." and its lock is removed

#### Scenario: Cloud pawn still at work
- **WHEN** the launcher of the cloud pawn of the subtask 13 returns after a few seconds
- **THEN** the subtask 13 carries "Cloud session created.", `csb locks` still lists the key `13`, and the tick launches no second pawn on the subtask 13

### Requirement: Subtask pawn blind to orchestration
The pawn launched on a subtask SHALL receive `text::mission_text` only: title, PR, work fields and
dated notes outside the skipper. The prompt MUST NOT cite the epic, the skipper, the board or `csb`.

#### Scenario: Prompt of a subtask pawn
- **WHEN** a pawn starts on a subtask
- **THEN** its prompt contains neither the emoji of the epic, nor the word "skipper", nor `csb`

### Requirement: Paused epic
An epic SHALL be paused and resumed like a task. The admiral MUST NOT launch a skipper for a `paused`
epic nor a pawn for its subtasks. `csb epic launch` and `POST /api/epics/<id>/launch` SHALL refuse a
paused epic (code 2, 400). A paused epic SHALL keep its emoji.

#### Scenario: Admiral turn and paused epic
- **WHEN** an epic with an approved plan is `paused` and has a `ready` subtask
- **THEN** `csb admiral` launches neither a skipper nor a pawn for it

#### Scenario: Skipper of a paused epic
- **WHEN** the operator launches a skipper on a `paused` epic
- **THEN** the API answers 400 and no agent starts

#### Scenario: Resume an epic with an approved plan
- **WHEN** the operator pauses a `ready` epic, then resumes it
- **THEN** the epic is `ready` and the admiral picks it up at the next turn

### Requirement: Admiral turn, by the timer, the CLI or the page
`csb admiral` (launched by its timer, by hand on the command line or by ⚓ of the page with
`POST /api/admiral`) SHALL launch a skipper on each open epic, preparation included, if its lock is
free, then launch, with the pawn launcher of the page and the `admiral_pawn_mode` mode, the pawn of
each `ready` subtask of an epic with an approved plan, and set the subtask `in-progress`, within the
requirement "Pawns that the admiral does not launch". It SHALL publish the summary of the turn in
the feed (agent `admiral`).

#### Scenario: Plan to approve
- **WHEN** a `proposed` epic has a `ready` subtask
- **THEN** the admiral launches its skipper, no pawn, and writes "plan to approve"

#### Scenario: Open question on a subtask
- **WHEN** a `ready` subtask of an epic with an approved plan, or its PR, carries the open question 7
- **THEN** the admiral does not launch its pawn and writes "open question 7" in its output and the summary

#### Scenario: Operator epic and 15 PRs
- **WHEN** `open_prs_max` is 15, the operator has 20 open PRs, and an epic with origin `operator` and an approved plan has a `ready` subtask
- **THEN** the admiral launches its pawn

#### Scenario: HTTP route of the admiral
- **WHEN** the page does `POST /api/admiral` with the expected token, Origin and Content-Type
- **THEN** the server runs a turn and answers `{ summary, lines, failed }`

#### Scenario: Admiral route without a check
- **WHEN** a client does `POST /api/admiral` without an Origin or without a token
- **THEN** the server answers 403 and launches nothing

### Requirement: Milestone candidates
`csb epic candidates [--json]` SHALL return, without a model, six sections: `families_due` (due
families outside backlog and outside resumed, with their active members and their counts),
`refused_too_big` (`ignored` tasks with reason `too-big`: title, fingerprint, date and note of the
refusal), `refused_too_complex` (`ignored` tasks with reason `too-complex`, with the count at the
refusal, today's count when a signal or a family carries the fingerprint, and `double`), `backlogs`
(backlog families: total of the last day, first and last total of the window, number of members, 3
biggest members), `resumed` (entries with reason `resumed`) and `epics` (open epics, with
fingerprint, origin and creator). Each section SHALL carry its `total` and at most 10 entries, the
strongest first. The muted signals and families MUST NOT enter it.

#### Scenario: Cap
- **WHEN** twelve backlog families exist
- **THEN** the `backlogs` section carries `total` = 12 and 10 entries, the biggest first

#### Scenario: Too-complex refusal that doubles
- **WHEN** a family refused `too-complex` counted 4 at the refusal and counts 9 today
- **THEN** its entry carries `count_at_refusal` = 4, `count_today` = 9 and `double` = true

### Requirement: Pawns that the admiral does not launch
The admiral MUST NOT launch a pawn when the epic has 5 subtasks `in-progress` or `in-review`, nor on
a subtask whose `<id>` lock is taken. It MUST NOT launch a pawn on a subtask that carries an open
question, attached to the subtask or to its PR; an open question on the epic blocks neither its
pawns nor its skipper. The number of open PRs MUST NOT stop the pawn of a subtask, whatever the
origin of the epic.

#### Scenario: Agent epic at the limit
- **WHEN** `open_prs_max` is 15, the operator has 15 open PRs, and an epic with origin `agent` and an approved plan has a `ready` subtask
- **THEN** the admiral launches its pawn

#### Scenario: Limit absent
- **WHEN** the config has no `open_prs_max`, and an epic with origin `agent` and an approved plan has a `ready` subtask
- **THEN** the admiral launches its pawn

#### Scenario: Five subtasks at work
- **WHEN** an epic has 5 subtasks `in-progress` or `in-review` and one `ready` subtask
- **THEN** the admiral launches no pawn for this epic

### Requirement: Mode of an epic
An epic SHALL carry a skipper mode, a text with the closed values `auto` (automatic epic) and
`manual` (manual epic). `csb epic skipper-mode <id> <value>` SHALL set
it. It SHALL be reserved for the operator (authors `board`, `operator`, `cli`); another author
SHALL receive code 2. A task that is not an epic, a closed epic and a value outside the list SHALL
be refused with code 2; the message for a value SHALL list the values.

#### Scenario: Operator sets an epic manual
- **WHEN** the operator runs `csb epic skipper-mode 12 manual` on the open epic 12
- **THEN** the epic 12 is manual and keeps its state

#### Scenario: Unknown value
- **WHEN** the operator runs `csb epic skipper-mode 12 semi` on the open epic 12
- **THEN** csb refuses with code 2, lists `auto` and `manual`, and the epic 12 keeps its mode

#### Scenario: Skipper sets its epic manual
- **WHEN** `skipper-12` runs `csb epic skipper-mode 12 auto` on the manual epic 12
- **THEN** csb refuses with code 2 and the epic 12 stays manual

#### Scenario: Simple task
- **WHEN** the operator runs `csb epic skipper-mode 40 manual` on the simple task 40
- **THEN** csb refuses with code 2

### Requirement: Trace of a change of mode
Each change of mode SHALL write one `state` event on the epic, signed by its author, with the text
"Skipper mode: manual." or "Skipper mode: auto.". It MUST NOT record a wake event. A command that names the
current mode SHALL change nothing, write no event and exit with code 0.

#### Scenario: Event of the switch
- **WHEN** the operator sets the epic 12 manual from the page, and `captain` subscribes to `state` with `wake_epics`
- **THEN** the epic 12 carries one `state` event "Skipper mode: manual." signed `board`, and `captain` has no new pending wake

#### Scenario: Same mode twice
- **WHEN** the operator runs `csb epic skipper-mode 12 manual` on the manual epic 12
- **THEN** csb exits with code 0 and writes no event

### Requirement: Engine launches nothing for a manual epic
The admiral turn MUST NOT launch a skipper for a manual epic. The admiral turn and the tick MUST
NOT launch the pawn of a subtask of a manual epic. They SHALL print one line for the epic with the
reason "manual epic". The PR watch, the pawn report, the outcome and the tick step "reviews" SHALL
treat a subtask of a manual epic as any other subtask.

#### Scenario: Ready subtask of a manual epic
- **WHEN** the manual epic 12 has an approved plan and the `ready` subtask 13 with a free lock, and the tick runs
- **THEN** the tick launches no pawn on the subtask 13, the subtask 13 stays `ready`, and the tick prints "manual epic" for the epic 12

#### Scenario: Admiral turn
- **WHEN** the admiral turn runs with the automatic epic 20 and the manual epic 12, both open with a free lock
- **THEN** the admiral launches a skipper on the epic 20 and none on the epic 12

#### Scenario: PR of a subtask merged
- **WHEN** the tick reads the PR of the subtask 13 of the manual epic 12 as merged
- **THEN** the subtask 13 is `merged`

#### Scenario: Review of a subtask
- **WHEN** the PR of the `in-review` subtask 13 of the manual epic 12 gets a new head sha, and its repo carries a review profile
- **THEN** the tick step "reviews" launches a review pawn for this sha once the settle delay has passed

#### Scenario: Back to automatic
- **WHEN** the operator sets the epic 12 automatic while its subtask 13 is `ready`, and the tick runs
- **THEN** the tick launches the pawn of the subtask 13

### Requirement: Launches asked on a manual epic
A launch that an operator or the skipper of the epic asks SHALL work on a manual epic as on an
automatic one: `csb epic launch <id>`, `POST /api/epics/<id>/launch`, `csb launch <subtask>` and
the pawn button of a subtask. These launches SHALL keep their own refusals (lock taken, epic
closed or paused).

#### Scenario: Skipper launches a pawn on the operator's ask
- **WHEN** a session signs `skipper-12` and runs `csb launch 13 --mode cloud` on the `ready` subtask 13 of the manual epic 12
- **THEN** the pawn of the subtask 13 starts, the lock `13` is taken and the subtask 13 is `in-progress`

#### Scenario: One pass asked from the page
- **WHEN** the operator clicks ⛵ on the row of the manual epic 12 while the lock `12` is free
- **THEN** one skipper pass starts on the epic 12, and the epic 12 stays manual

### Requirement: Manual epic paused
A manual epic SHALL be paused and resumed like any epic. It SHALL keep its mode through the pause
and the resume.

#### Scenario: Pause and resume
- **WHEN** the operator pauses the manual epic 12, then resumes it
- **THEN** the epic 12 has its state from before the pause and is still manual

### Requirement: Mode in the prompt of a skipper pass
The prompt of a skipper pass on a manual epic SHALL say that the engine launches no pawn for this
epic, that the skipper launches the pawn of a subtask only when the operator asks, and that it
writes in the history of the epic what it needs from the operator. The prompt of
a pass on an automatic epic SHALL keep its text of today.

#### Scenario: Pass on a manual epic
- **WHEN** the operator launches a skipper pass on the manual epic 12
- **THEN** the prompt says that the engine launches no pawn for the epic 12

#### Scenario: Pass on an automatic epic
- **WHEN** the tick launches a skipper pass on the automatic epic 20
- **THEN** the prompt does not carry the sentence of the manual mode

### Requirement: Writers of an epic
A write from the command line on an epic or on one of its subtasks SHALL be accepted from the
operator (authors `board`, `operator`, `cli`) and from the skipper of this epic
(`skipper-<epic id>`) only. This SHALL cover the creation of a subtask, an update, a pause, a
resume, an event other than a comment, the launch of a pawn on a subtask and the launch of a
skipper pass.

#### Scenario: Resident updates a subtask
- **WHEN** `unblocker` runs `csb update 13 --state ready` on the subtask 13 of the epic 12
- **THEN** csb refuses with code 2 and the subtask 13 does not change

#### Scenario: Skipper of the epic
- **WHEN** `skipper-12` runs `csb add --parent 12 …`, then `csb update 13 --status "PR open"` on the new subtask 13
- **THEN** both commands succeed

#### Scenario: Skipper of another epic
- **WHEN** `skipper-30` runs `csb update 13 --status "x"` on the subtask 13 of the epic 12
- **THEN** csb refuses with code 2

#### Scenario: Subtask added by a resident
- **WHEN** `lookout` runs `csb add --parent 12 --fingerprint x --title "fix: y"`
- **THEN** csb refuses with code 2 and creates nothing

#### Scenario: Other event on an epic
- **WHEN** `captain` runs `csb event 12 --kind go-ahead --body "seen"` on the epic 12
- **THEN** csb refuses with code 2 and the history of the epic 12 does not change

#### Scenario: Creator of a mini-epic
- **WHEN** `cartographer` created the epic 20 with `csb add --agent skipper`, then runs `csb update 20 --summary "new"`
- **THEN** csb refuses with code 2

#### Scenario: Pawn launched by a resident
- **WHEN** `captain` runs `csb launch 13 --mode cloud` on the subtask 13 of the epic 12
- **THEN** csb refuses with code 2, takes no lock and launches nothing

#### Scenario: Skipper pass launched by a resident
- **WHEN** `captain` runs `csb epic launch 12`
- **THEN** csb refuses with code 2, and `csb epic launch 12` without an agent launches the pass

#### Scenario: Operator on the command line
- **WHEN** the operator runs `csb update 13 --limits @limits.md` without `--author`
- **THEN** the subtask 13 carries the new limits

### Requirement: Comment on a task of an epic
Every valid author SHALL be able to add an event of kind `comment` to an epic and to each of its
subtasks. The comment SHALL change no field of the task, and the skipper of the epic SHALL be woken
for it as for any other event of its epic.

#### Scenario: Resident comments on a subtask
- **WHEN** `unblocker` runs `csb event 13 --kind comment --body "Left alone: the CI is red on the base branch"` on the subtask 13 of the epic 12
- **THEN** the subtask 13 carries the comment, and no other field of the subtask 13 changes

#### Scenario: Arbiter comments on the epic
- **WHEN** `captain` runs `csb event 12 --kind comment --body "For the skipper: the operator moved the deadline"` on the epic 12
- **THEN** the epic 12 carries the comment and a wake is pending for `skipper-12`

#### Scenario: Skipper of another epic comments
- **WHEN** `skipper-30` runs `csb event 13 --kind comment --body "Same file as my subtask 31"` on the subtask 13 of the epic 12
- **THEN** the subtask 13 carries the comment

### Requirement: Refusal of a write on an epic
A refused write on an epic or a subtask SHALL exit with code 2, SHALL write nothing, SHALL record
no wake event and SHALL launch no agent. The message SHALL name the author, the task, the epic and
its skipper, and SHALL say what the author can do instead when such a way exists.

#### Scenario: Message of the refusal
- **WHEN** `unblocker` runs `csb update 13 --pr https://github.com/acme/app/pull/9` on the subtask 13 of the epic 12
- **THEN** the message names `unblocker`, the task 13, the epic 12 and `skipper-12`

#### Scenario: Nothing recorded
- **WHEN** a write on the subtask 13 is refused
- **THEN** `csb wakes` lists no new pending wake for `skipper-12`

### Requirement: Engine steps on an epic
The admiral round, the tick (PR watch, pawn report and verdict of a review), the start and the end
of a launched session and the outcome loop SHALL write their facts on an epic and its subtasks, whatever author they sign
with. A name of the engine (`admiral`, `timer`, `auditor`, `collector`, `pawn-<id>`, `review-<id>`) given as the
author of a command MUST NOT give the right to write on an epic.

#### Scenario: Admiral round
- **WHEN** the admiral round launches the pawn of the `ready` subtask 13
- **THEN** the subtask 13 is `in-progress`, with a `pawn` event of `admiral`

#### Scenario: Merge seen by the watch
- **WHEN** the tick reads the PR of the subtask 13 as merged
- **THEN** the subtask 13 is `merged`

#### Scenario: Report of a pawn
- **WHEN** the engine reads the final answer of the pawn of the subtask 13, with the outcome `replan`
- **THEN** the subtask 13 carries a `report` event of `pawn-13` and is `proposed`

#### Scenario: Engine name typed by an agent
- **WHEN** an agent runs `csb --author admiral update 13 --state ready` on the subtask 13
- **THEN** csb refuses with code 2

#### Scenario: Pawn that calls the board
- **WHEN** a session with `CSB_AGENT=pawn-13` runs `csb update 13 --status "PR opened"` on the subtask 13
- **THEN** csb refuses with code 2

### Requirement: Trace of a PR pass on a subtask
A resident whose `pr_pass` is `unblock` SHALL be able to add an event of this kind to a
subtask that carries a PR. It MUST NOT add another kind of event, nor an event to the epic or to a
subtask without a PR.

#### Scenario: Unblocker writes what it did
- **WHEN** `unblocker` (`pr_pass`: `unblock`) runs `csb event 13 --kind unblock --body "Rebased"` on the subtask 13, which carries a PR
- **THEN** the subtask 13 carries the `unblock` event

#### Scenario: Other kind
- **WHEN** `unblocker` runs `csb event 13 --kind diagnosis --body "x"` on the subtask 13
- **THEN** csb refuses with code 2

#### Scenario: Subtask without a PR
- **WHEN** `unblocker` runs `csb event 14 --kind unblock --body "x"` on the subtask 14, which has no PR
- **THEN** csb refuses with code 2

### Requirement: Verdict of a review on a subtask
The engine SHALL write the verdict of a review pawn on the subtask that carries the PR (spec
`pr-review`), whatever the writers of the epic are. No command SHALL write a verdict.

#### Scenario: Review pawn of the PR of a subtask
- **WHEN** the review pawn of the PR of the subtask 13 ends with `verdict: gaps`
- **THEN** the subtask 13 carries one `verdict` event signed `review-13`, and `skipper-12` has a pending wake of kind `pr-verdict`

### Requirement: Epic command reserved for the operator
`csb epic add` SHALL be reserved for the operator (authors `board`, `operator`, `cli`). Another
author SHALL receive code 2, and the message SHALL name `csb add --agent skipper`.

#### Scenario: Agent creates an operator epic
- **WHEN** `lookout` runs `csb epic add --title "Dark mode"`
- **THEN** csb refuses with code 2 and creates nothing

### Requirement: State of an epic at creation
An epic SHALL be created `proposed`. Another `--state` at the creation of an epic MUST be refused
with code 2, except for the operator.

#### Scenario: Arbiter creates a ready epic
- **WHEN** `captain` runs `csb add --agent skipper --state ready` without `--parent`
- **THEN** csb refuses with code 2

### Requirement: Closing asked by the operator
`csb epic close <id> --reason <text>` SHALL put an open epic in the closing phase: it SHALL record
the date of the ask and write one `note` event on the epic, signed by its author, with the reason.
The epic SHALL keep its state. The command SHALL be reserved for the operator (authors `board`,
`operator`, `cli`). An empty reason, a closed epic and a task that is not an epic SHALL be refused
with code 2.

#### Scenario: Operator asks to close
- **WHEN** the operator runs `csb epic close 12 --reason "The last criterion is not worth a PR."` on the `in-progress` epic 12
- **THEN** the epic 12 is still `in-progress`, carries a closing date, and its history has one `note` event with the reason

#### Scenario: No reason
- **WHEN** the operator runs `csb epic close 12 --reason ""`
- **THEN** csb refuses with code 2 and the epic 12 does not change

#### Scenario: Skipper asks to close
- **WHEN** `skipper-12` runs `csb epic close 12 --reason "done"`
- **THEN** csb refuses with code 2

#### Scenario: Epic already closing
- **WHEN** the operator asks to close the epic 12 a second time with another reason
- **THEN** the epic 12 keeps its first closing date and gets a second `note` event

### Requirement: Skipper woken by the closing
The `note` event of a closing ask SHALL wake the skipper of the epic with the rules of every note
of the operator. An epic in the closing phase SHALL keep every rule of an open epic: wakes, skipper
passes, pawns, questions and to-dos.

#### Scenario: Automatic epic
- **WHEN** the operator asks to close the automatic epic 12
- **THEN** `skipper-12` has one pending wake of kind `note`

#### Scenario: Manual epic
- **WHEN** the operator asks to close the manual epic 12
- **THEN** no wake is recorded, and the epic 12 carries its closing date

#### Scenario: Question during the closing
- **WHEN** `skipper-12` asks a question on the closing epic 12
- **THEN** the question is recorded as on any open epic

### Requirement: Epic closed by its skipper
The skipper of an epic SHALL be able to set its epic `merged`, in the closing phase or outside it.
A state `merged` or `ignored` SHALL clear the closing date. The page MUST NOT set an epic `merged`:
`POST /api/tasks/<id>/state` with `merged` on an epic SHALL answer 400 and name the close route.
`csb update <id> --state merged` by the operator SHALL keep working.

#### Scenario: Skipper ends the closing
- **WHEN** `skipper-12` runs `csb update 12 --state merged` on the closing epic 12
- **THEN** the epic 12 is `merged` and carries no closing date

#### Scenario: Page asks merged
- **WHEN** the page does `POST /api/tasks/12/state` with `{"state": "merged"}` on the epic 12
- **THEN** the server answers 400 and the epic 12 keeps its state

#### Scenario: Way out of the operator
- **WHEN** the operator runs `csb update 12 --state merged` without an agent author on the closing epic 12
- **THEN** the epic 12 is `merged`

#### Scenario: Abandon during the closing
- **WHEN** the operator abandons the closing epic 12
- **THEN** the epic 12 is `ignored` and carries no closing date

### Requirement: Epic kept open
`csb epic keep <id>` SHALL leave the closing phase: it SHALL clear the closing date and write one
`note` event "Kept open." signed by its author, followed by the text of `--note` when one is
given. It SHALL be reserved for the operator. An epic that is not in the closing phase SHALL be
refused with code 2. The skipper MUST NOT leave the closing phase itself: it asks a question.

#### Scenario: Operator keeps the epic open
- **WHEN** `skipper-12` asked "Keep the epic open? Two regressions since the merge.", and the operator runs `csb epic keep 12`
- **THEN** the epic 12 carries no closing date and its history has the `note` event "Kept open."

#### Scenario: Skipper leaves the closing
- **WHEN** `skipper-12` runs `csb epic keep 12`
- **THEN** csb refuses with code 2 and the epic 12 keeps its closing date

#### Scenario: Epic not closing
- **WHEN** the operator runs `csb epic keep 20` on an epic that is not in the closing phase
- **THEN** csb refuses with code 2

### Requirement: Closing kept through a pause
A paused epic SHALL be able to enter and to leave the closing phase, and an epic SHALL keep its
closing date through a pause and a resume.

#### Scenario: Pause during the closing
- **WHEN** the operator pauses the closing epic 12, then resumes it
- **THEN** the epic 12 has its state from before the pause and its closing date

### Requirement: Closing in the prompt of a skipper pass
The prompt of a skipper pass on an epic in the closing phase SHALL say that the operator asked to
close the epic, and that the skipper ends its closing work, then closes the epic or asks to keep
it open. The reason SHALL reach the skipper only as the note of the operator, inside the block
marked as data.

#### Scenario: Pass during the closing
- **WHEN** a skipper pass starts on the closing epic 12
- **THEN** the prompt carries the sentence of the closing phase, and the reason appears only inside the task block

#### Scenario: Pass outside the closing
- **WHEN** a skipper pass starts on an epic that is not in the closing phase
- **THEN** the prompt does not carry the sentence of the closing phase
