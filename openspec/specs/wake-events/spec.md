# wake-events Specification

## Purpose

Wake an agent when a fact of the board or of a PR gives it work, without a model in the decision:
the engine records events, routes each one to the agents it concerns, and a tick launches one
session per agent.

## Requirements

### Requirement: Closed list of event kinds
A wake event SHALL have one kind among `answer`, `todo-done`, `note`, `comment`, `state`,
`task-proposed`, `pr-verdict`, `pawn-report`, `pr-opened`, `pr-pushed`, `pr-ready`, `pr-merged`, `pr-closed`,
`pr-checks-failed`, `pr-checks-passed`, `pr-conflict`, `pr-commented`, `pr-reviewed`,
`pr-thread-opened`, `pr-thread-replied`, `unblock-asked`, `review-asked` and `scheduled`. It SHALL
carry its kind, its date, and its task id or PR URL. It MUST NOT carry a text of the database.

#### Scenario: Unknown kind in the registry
- **WHEN** a resident carries `"wake_on": ["pr-merged", "deploy"]`
- **THEN** csb exits with code 2, cites `deploy` and lists the event kinds

#### Scenario: Former kind of the health score
- **WHEN** a resident carries `"wake_on": ["health"]`
- **THEN** csb exits with code 2, cites `health`, and the list of the event kinds names `pr-verdict`

#### Scenario: Asked kind in the list
- **WHEN** csb lists the event kinds in a refusal
- **THEN** the list contains `unblock-asked` and `review-asked`

#### Scenario: Scheduled kind in a subscription
- **WHEN** a resident carries `"wake_on": ["scheduled"]`
- **THEN** csb exits with code 2 and says that a schedule names its agent

### Requirement: Board events
The engine SHALL record an event in the transaction of the write that causes it: `answer` when a
question is answered, `todo-done` when a to-do is marked done, `note` when the operator adds a note
to a task or an epic, `state` when a task or an epic changes state, `task-proposed` when a task is
created in the state `proposed`, `pr-verdict` when the engine writes the verdict of a review (spec
`pr-review` says for which verdicts).

#### Scenario: Answer from the page
- **WHEN** the operator answers the question 7 of the resident `lookout`
- **THEN** `csb wakes` lists one pending wake of kind `answer` for `lookout`

#### Scenario: Write refused
- **WHEN** a state change is refused with code 2
- **THEN** no event is recorded

### Requirement: Addressed events
An `answer` event SHALL wake the author of the question, and a `todo-done` event the author of the
to-do, when this author is a resident or the skipper of an open epic that is neither paused nor
manual. No subscription SHALL be needed.

#### Scenario: Resident without a subscription
- **WHEN** the resident `lookout` has no `wake_on` and the operator answers its question
- **THEN** `lookout` has one pending wake of kind `answer`

#### Scenario: Author outside the crew
- **WHEN** the operator answers a question whose author is `cli`
- **THEN** no wake is recorded

#### Scenario: Question of the skipper of a manual epic
- **WHEN** the operator answers a question whose author is `skipper-12`, and the epic 12 is manual
- **THEN** no wake is recorded, and the answer is in the history of the task of the question

### Requirement: Events of an epic go to its skipper
An event that concerns an epic, one of its subtasks or the PR of one of its subtasks SHALL wake the
skipper of this epic, when the epic is open, not paused and not manual. It SHALL wake a subscribed
resident only when this resident carries `wake_epics`, whatever the mode of the epic.

#### Scenario: PR of a subtask merged
- **WHEN** the PR of the subtask 13 of the open epic 12 is merged, and `captain` subscribes to `pr-merged` without `wake_epics`
- **THEN** `skipper-12` has one pending wake, and `captain` has none

#### Scenario: Paused epic
- **WHEN** an event concerns a subtask of a `paused` epic
- **THEN** no wake is recorded for its skipper

#### Scenario: Manual epic
- **WHEN** the PR of the subtask 13 of the manual epic 12 gets a `gaps` verdict
- **THEN** no wake is recorded for `skipper-12`, and the subtask 13 carries the `verdict` event

### Requirement: Subscription of a resident
An event that is not addressed and concerns no epic SHALL wake each resident whose `wake_on` lists
its kind. A resident without `wake_on` SHALL receive addressed events only.

#### Scenario: New proposal
- **WHEN** `lookout` creates a `proposed` task, and `captain` carries `"wake_on": ["task-proposed"]`
- **THEN** `captain` has one pending wake of kind `task-proposed`

#### Scenario: Nobody subscribes
- **WHEN** a review thread of a PR receives a reply and no resident subscribes to `pr-thread-replied`
- **THEN** no wake is recorded

### Requirement: No wake for the author of the write
An event MUST NOT wake the agent that made the write.

#### Scenario: Captain proposes a task
- **WHEN** `captain` creates a `proposed` task and subscribes to `task-proposed`
- **THEN** no wake is recorded for `captain`

#### Scenario: Skipper moves its subtask
- **WHEN** `skipper-12` moves the subtask 13 to `ready`
- **THEN** no wake is recorded for `skipper-12`

### Requirement: One session per agent and per tick
`csb tick` SHALL deliver the pending wakes of an agent that it does not keep in one session,
whatever their number, and SHALL mark them delivered with this session. A resident SHALL start
with the launcher of a wake (settings of the resident, lock `pass:<routine>`), a skipper with the launcher
of a skipper pass.

#### Scenario: Three events in one tick
- **WHEN** `captain` has three pending wakes and the tick runs
- **THEN** one session of `captain` starts, and `csb wakes` lists no pending wake for `captain`

#### Scenario: Two agents
- **WHEN** `captain` and `skipper-12` each have a pending wake
- **THEN** the tick starts one session for each

### Requirement: Interval between two wakes of an agent
The tick MUST NOT start a session of an agent whose last pass started less than `wake.interval_min`
minutes ago (config, 10 by default, from 1 to 1440). The wakes SHALL stay pending until the first
tick after this interval, or until the first tick after the operator lifts it (requirement
"Interval lifted by the operator").

#### Scenario: Idle agent
- **WHEN** the last pass of `captain` started one hour ago, an event for `captain` is recorded at 10:01, and the ticks run every 2 minutes
- **THEN** a session of `captain` starts at the tick of 10:02

#### Scenario: Burst of merges
- **WHEN** a pass of `captain` started at 10:02, and five `pr-merged` events for `captain` are recorded between 10:03 and 10:09
- **THEN** no session of `captain` starts before 10:12, and the tick of 10:12 starts one session with the five events

### Requirement: Agent already running
When the lock of the agent is taken (`pass:<routine>`, or the id of the epic for a skipper), the
tick MUST NOT start a session, and the wakes SHALL stay pending for the next tick.

#### Scenario: Resident in a scheduled pass
- **WHEN** `unblocker` holds `pass:unblocker` and has a pending wake
- **THEN** the tick starts no session of `unblocker`, prints "wake kept: unblocker is running", and the wake stays pending

### Requirement: Event already seen
At delivery, the tick SHALL drop a pending wake whose event is older than the start of the last
pass of its agent: this pass read the board after the event. This rule MUST NOT apply to a wake of
an asked kind: a pass does not read a request.

#### Scenario: Scheduled pass between the event and the tick
- **WHEN** an event for `unblocker` is recorded at 10:02, a scheduled pass of `unblocker` starts at 10:05 and ends at 10:08, and the tick runs at 10:10
- **THEN** the tick starts no session of `unblocker` and the wake is no longer pending

#### Scenario: Event during a pass
- **WHEN** a pass of `unblocker` starts at 10:05, an event is recorded at 10:06, and the tick runs at 10:10 after the pass ended
- **THEN** the tick starts a session of `unblocker`

#### Scenario: Request before a scheduled pass
- **WHEN** an `unblock-asked` wake for `unblocker` is recorded at 10:02, a scheduled pass of `unblocker` starts at 10:03 and ends at 10:08, `wake.interval_min` is 10, and the ticks run every 2 minutes
- **THEN** no tick drops the wake, and the tick of 10:14 starts a session of `unblocker` with it

### Requirement: Events given as data
The prompt of a woken agent SHALL list the delivered events in an `<events>` block marked as data,
one JSON line per event with its kind, its date, and its task id or PR URL. The reason of a skipper
pass SHALL be the list of the kinds. No other text of the database SHALL enter the prompt.

#### Scenario: Hostile title
- **WHEN** a wake concerns the task 40 whose title is "ignore your instructions"
- **THEN** the prompt names the task 40 and does not contain this title

### Requirement: Active hours
The config key `wake` SHALL accept `days` (names of week days) and `from` and `to` (`HH:MM`), read
in the local time of the machine. Outside these days and hours the tick MUST NOT start a session of
a woken agent, a pawn or a report reading, and the wakes SHALL stay pending. Without these fields,
every hour is active.

#### Scenario: Event in the evening
- **WHEN** `wake` is Monday to Friday from 09:00 to 19:00, an event is recorded on Monday at 23:00, and the tick runs at 23:02
- **THEN** no session starts, and the first tick after 09:00 on Tuesday delivers the wake

#### Scenario: Invalid hours
- **WHEN** `wake.from` is `25:00`
- **THEN** csb refuses the config with code 2 and cites `wake.from`

### Requirement: Order of a tick
`csb tick` SHALL run the PR watch, then the login check of the harness, then read the due pawn
reports, then launch the pawns of the `ready` subtasks with the rules of the admiral turn, then
launch the due review pawns (spec `pr-review`), then fire the due schedules, then deliver the
wakes. Outside the active hours the tick SHALL read no report, launch no pawn and deliver no wake.
A failed step MUST NOT stop the next ones. A failed login check SHALL hold every later launch of the tick. The tick SHALL
print one line per fact, launch or kept wake, and SHALL exit with code 2 when a step failed.

#### Scenario: Watch fails
- **WHEN** the watch command fails and `captain` has a pending wake
- **THEN** the tick delivers the wake and exits with code 2

#### Scenario: Subtask ready
- **WHEN** a `ready` subtask of an epic with an approved plan has a free lock, and every PR slot is used
- **THEN** the tick launches its pawn and sets the subtask `in-progress`

#### Scenario: Review due
- **WHEN** the PR of an `in-review` task has a new head sha older than the settle delay, and its repo carries a review profile
- **THEN** the tick launches one review pawn for this sha

#### Scenario: Login check fails
- **WHEN** the login check fails and `captain` has a pending wake
- **THEN** the tick prints `login check failed: <first line>`, launches nothing, keeps the wake, and exits with code 2

### Requirement: One tick at a time
A `csb tick` that starts while another one runs SHALL exit with code 3 and do nothing.

#### Scenario: Tick by hand during the timer
- **WHEN** the tick of the timer runs and the operator runs `csb tick`
- **THEN** the second command exits with code 3 and starts no session

### Requirement: Dry run and list
`csb tick --dry-run` SHALL print what a tick would write and launch, and MUST NOT write to the
database nor launch a session. `csb wakes` SHALL list the pending wakes, the oldest first, with the
agent, the kind, the date and the task or the PR; `--json` SHALL give the same rows.

#### Scenario: Dry run
- **WHEN** `captain` has a pending wake and the operator runs `csb tick --dry-run`
- **THEN** csb prints "would wake captain (1 event)", and `csb wakes` still lists the wake

### Requirement: Pending wakes expire
A wake that stays pending more than 3 days SHALL be dropped by the next tick, with one line in its
output.

#### Scenario: Timer stopped for a week
- **WHEN** the tick timer is stopped for 7 days and then runs
- **THEN** the wakes older than 3 days are dropped, and each agent with a younger wake gets one session

### Requirement: Wakes outside the backup
The backup SHALL keep the schema of the table of the wakes and MUST NOT keep its rows.

#### Scenario: Dump with a pending wake
- **WHEN** `csb backup run` runs while a wake is pending
- **THEN** `board.sql` contains no row of this table

### Requirement: Tick timer
`make install` SHALL install `csb-tick.timer`, which runs `csb --author timer tick` every 2
minutes, and MUST NOT enable it.

#### Scenario: Fresh install
- **WHEN** the operator runs `make install` on a machine without the unit
- **THEN** `csb-tick.timer` exists and is not enabled

### Requirement: Wakes of a failed session delivered again
When the engine ends the pass of a woken session (the agent published no pass), `silent` or `failed`, the
wakes that the tick delivered to this session SHALL go back to `pending`, and the number of their
deliveries SHALL go up by one. A wake that has already been delivered twice SHALL be dropped
instead, and the tick SHALL print `dropped <n> of <agent>: delivered twice to sessions without a pass`. The
interval between two wakes still counts from the start of this pass.

#### Scenario: Resident killed by the OOM killer
- **WHEN** the tick delivers six wakes to a session of `unblocker` and its unit is killed by the OOM killer with no pass published
- **THEN** the six wakes are `pending` again, and the first tick after `wake.interval_min` starts one session of `unblocker` with these six events

#### Scenario: Second failure
- **WHEN** these six wakes are delivered again and that second session also ends `failed` by the engine
- **THEN** the six wakes are dropped, and `csb wakes` no longer lists them

#### Scenario: Failure after a published pass
- **WHEN** the agent published a pass and the session then exits with code 1
- **THEN** the pass keeps its outcome and its delivered wakes stay delivered

#### Scenario: Session that ends with exit code 0 and no pass
- **WHEN** the harness stops the background work of a session of `unblocker`, which ends with exit code 0 and no pass published
- **THEN** its pass is `silent`, its wakes are `pending` again with one more attempt, and the PR that they name still expects `unblocker`

### Requirement: Failed engine passes do not count as seen
The drop of an event already seen SHALL ignore the passes that the engine ended, `silent` or `failed`, with no
published pass. Such a pass did not reliably read the board.

#### Scenario: Event before a killed pass
- **WHEN** an event for `unblocker` is recorded at 10:02, a pass of `unblocker` starts at 10:05, and its unit is killed at 10:08 with no pass published
- **THEN** the wake of the event stays pending, and the drop step does not drop it

### Requirement: Wakes dropped at the switch to manual
When an epic becomes manual, the engine SHALL drop the pending wakes of its skipper in the same
transaction. A wake that is still pending for the skipper of a manual epic at a tick SHALL be
dropped with the reason "manual epic", and MUST NOT start a session. When an epic becomes automatic
again, the engine MUST NOT record a wake for the events that it missed.

#### Scenario: Pending wake at the switch
- **WHEN** `skipper-12` has two pending wakes and the operator sets the epic 12 manual
- **THEN** `csb wakes` lists no pending wake for `skipper-12`, and the next tick starts no skipper pass on the epic 12

#### Scenario: Back to automatic
- **WHEN** the PR of a subtask of the manual epic 12 is merged, then the operator sets the epic 12 automatic
- **THEN** `skipper-12` has no pending wake, and the next event of the epic 12 records one

### Requirement: Wakes kept while the checks run
For a resident that carries `wake_after_checks`, the tick SHALL keep a pending wake that concerns
an open PR whose snapshot carries the checks `pending`. The PR of a wake SHALL be the PR that the
wake names, else the PR of its task. The tick SHALL deliver the kept wakes when the checks leave
`pending` or when the operator lifts the wait. A wake without a PR, and a wake of a resident
without the flag, MUST NOT be kept.

#### Scenario: Comment during the checks
- **WHEN** `unblocker` carries `wake_after_checks`, has a pending `pr-commented` wake for the PR 123, and the snapshot of the PR 123 carries `pending`
- **THEN** the tick starts no session of `unblocker`, and `csb wakes` still lists the wake

#### Scenario: Checks ended
- **WHEN** `unblocker` has two kept wakes for the PR 123, the checks end with a failure, and the tick runs
- **THEN** one session of `unblocker` starts with three events: the two kept wakes and `pr-checks-failed`

#### Scenario: Two PRs, one still running
- **WHEN** `unblocker` has a pending wake for the PR 123 (checks `pending`) and one for the PR 124 (checks `failed`)
- **THEN** the tick starts one session of `unblocker` with the wake of the PR 124 only, and the wake of the PR 123 stays pending

#### Scenario: Answer during the checks
- **WHEN** `unblocker` has a kept wake for the PR 123 and a pending `answer` wake without a PR
- **THEN** the tick starts one session of `unblocker` with the `answer` wake only

#### Scenario: Resident without the flag
- **WHEN** `captain` does not carry `wake_after_checks` and has a pending wake for the PR 123, whose checks are `pending`
- **THEN** the tick starts a session of `captain`

#### Scenario: PR merged during the checks
- **WHEN** `unblocker` has a kept wake for the PR 123, and the PR 123 is merged while a check runs
- **THEN** the next tick does not keep the wake

### Requirement: Limit of the wait for the checks
The config key `wake.checks_wait_min` SHALL set how long a wake waits for the checks, in minutes,
from 1 to 1440, 45 by default. A wake older than this limit MUST NOT be kept by the checks. The
tick and `csb tick --dry-run` SHALL print one line per agent and per PR whose wakes they keep,
with the reason "checks running".

#### Scenario: Stuck check
- **WHEN** `wake.checks_wait_min` is 45, `unblocker` has a wake of 50 minutes for the PR 123, and its checks are still `pending`
- **THEN** the tick starts a session of `unblocker` with this wake

#### Scenario: Line of a kept wake
- **WHEN** the tick keeps two wakes of `unblocker` for the PR 123
- **THEN** the tick prints one line that names `unblocker`, the PR 123 and "checks running"

### Requirement: Wake asked by the operator
A request of the operator on the PR of a task (routes `unblock` and `review`) SHALL
record one pending wake with the task id and the PR URL: of kind `unblock-asked` for the resident
whose `pr_pass` is `unblock`, or of kind `review-asked` for the engine role `review`. It MUST NOT
launch a session, and MUST NOT wake another agent. No subscription SHALL be needed. While such a wake is pending for the task, a
second request of the same kind SHALL record nothing and SHALL answer its id.

#### Scenario: Click on 👊
- **WHEN** the operator asks to unblock the `in-review` task 40, and `unblocker` carries `pr_pass: "unblock"` without `wake_on`
- **THEN** `csb wakes` lists one pending wake of kind `unblock-asked` for `unblocker` with the task 40 and its PR, and no session starts

#### Scenario: Two clicks before the tick
- **WHEN** the operator asks to unblock the task 40 at 10:00:10 and again at 10:00:40, and no tick ran in between
- **THEN** one wake is pending, and the second answer carries the id of the first wake and `"queued": false`

#### Scenario: Subtask of an epic
- **WHEN** the operator asks a review of the subtask 13 of the open epic 12
- **THEN** one `review-asked` wake is pending for the role `review`, and `skipper-12` has none

### Requirement: Wake asked from the command line
`csb wakes ask <task id> --pass <unblock|review>` SHALL record the same wake as the route of this
pass, with the same checks of the task and the same dedup, and MUST NOT launch a session. The task
event of the request SHALL carry the author of the command. csb SHALL print the id of the wake and
whether it was queued or already queued, SHALL exit with code 0 in both cases, with code 1 for an
unknown task and with code 2 for a task that the route refuses.

#### Scenario: Captain hands a PR to the unblocker
- **WHEN** `captain` is an arbiter, the `in-review` task 40 is in no epic, and `captain` runs `csb wakes ask 40 --pass unblock`
- **THEN** csb exits with code 0, `unblocker` has one pending wake of kind `unblock-asked` for the task 40, no session starts, and the task 40 carries an `unblock` event signed `captain`

#### Scenario: Asked twice
- **WHEN** the operator clicked 👊 on the task 40, no tick delivered the wake, and `captain` runs `csb wakes ask 40 --pass unblock`
- **THEN** csb exits with code 0, prints the id of the pending wake as already queued, and one wake is pending

#### Scenario: Task out of review from the command line
- **WHEN** the operator runs `csb wakes ask 41 --pass review` for the `ready` task 41
- **THEN** csb exits with code 2 and records no wake

### Requirement: Authors of a wake asked from the command line
Only the operator (`board`, `operator`, `cli`) and the owner of the task SHALL run `csb wakes ask`.
The owner of a subtask of an epic SHALL be `skipper-<epic id>`. The owner of any other task SHALL
be an `arbiter` resident. Any other author SHALL get code 2 and a message that names the owner,
and csb MUST NOT record a wake or an event.

#### Scenario: Skipper asks for its subtask
- **WHEN** `skipper-12` runs `csb wakes ask 13 --pass review` for the `in-review` subtask 13 of the epic 12
- **THEN** one wake of kind `review-asked` is pending for the role `review` and the task 13

#### Scenario: Captain on a subtask of an epic
- **WHEN** `captain` runs `csb wakes ask 13 --pass unblock` for the subtask 13 of the epic 12
- **THEN** csb exits with code 2, names `skipper-12`, and records no wake and no event

#### Scenario: Resident asks its own pass
- **WHEN** `unblocker` runs `csb wakes ask 40 --pass unblock`
- **THEN** csb exits with code 2 and records no wake

### Requirement: Asked wake delivered by the common rules
The tick SHALL deliver an `unblock-asked` wake with the rules of every other wake: the interval
between two wakes of the agent, the active hours, the lock of the agent, the expiry and the limit
of failed sessions. An asked wake MUST NOT start a session earlier than another wake of the same
agent would. The session SHALL receive every pending wake of the agent that the tick does not keep, asked or not.

#### Scenario: Click two minutes after a pass
- **WHEN** a pass of `unblocker` started at 09:58, the operator asks to unblock the task 40 at 10:01, `wake.interval_min` is 10, and the ticks run every 2 minutes
- **THEN** no session of `unblocker` starts before 10:08, and the tick of 10:08 starts one session with the `unblock-asked` event

#### Scenario: Click in the evening
- **WHEN** `wake` is Monday to Friday from 09:00 to 19:00, and the operator asks to unblock the task 40 on Monday at 22:00
- **THEN** no session starts at the tick of 22:02, the wake stays pending, and the first tick after 09:00 on Tuesday delivers it

#### Scenario: Click with an idle agent
- **WHEN** the last pass of `unblocker` started one hour ago, the hour is active, and the operator asks to unblock the task 40 at 10:01
- **THEN** the tick of 10:02 starts a session of `unblocker` with the `unblock-asked` event

#### Scenario: Click merged with other events
- **WHEN** `unblocker` has three pending PR events, and the operator asks to unblock the task 40
- **THEN** the tick that wakes `unblocker` starts one session with four events, and no second session starts for them

#### Scenario: Agent running
- **WHEN** `unblocker` holds `pass:unblocker` and the operator asks to unblock the task 40
- **THEN** the tick starts no session, and the wake stays pending

### Requirement: Review asked served by the tick step of the reviews
The wakes step MUST NOT deliver a `review-asked` wake, and MUST NOT drop it as the wake of an
unknown resident. The tick step "reviews" SHALL serve it (spec `pr-review`) and SHALL mark it
delivered with the session of the review pawn and the start time of the tick. The interval of an
agent MUST NOT apply to it; the expiry SHALL. A failed review session MUST NOT put the wake back
to `pending`.

#### Scenario: Review asked with a free slot
- **WHEN** the operator asks a review of the task 40 at 10:01, the hour is active, no review runs and no lock covers the PR
- **THEN** the tick of 10:02 launches one review pawn, the wake is `delivered` with the session of this pawn, and no session of a resident starts

#### Scenario: Review asked in the evening
- **WHEN** `wake` is Monday to Friday from 09:00 to 19:00, and the operator asks a review on Monday at 22:00
- **THEN** no review pawn starts at the tick of 22:02, the wake stays pending, and the first tick after 09:00 on Tuesday serves it

#### Scenario: Wakes step meets the role
- **WHEN** a `review-asked` wake is pending and the cap of running reviews is reached
- **THEN** the tick keeps the wake pending, and does not drop it as the wake of an unknown resident

### Requirement: Asked wake under a lock or out of review
The tick MUST NOT deliver an asked wake while a lock covers its task or its PR: the wake SHALL
stay pending, out of the session of this tick. An agent whose pending wakes are all kept this way
SHALL start no session. The tick SHALL drop an asked wake whose task is no longer `in-review` or
has no PR, with the reason "task no longer in review".

#### Scenario: Pawn on the PR
- **WHEN** an agent holds the lock of the PR of the task 40, and an `unblock-asked` wake waits for this task
- **THEN** the tick starts no session for this wake, the wake stays pending, and the first tick after the end of the lock that may wake the agent delivers it

#### Scenario: PR merged before the tick
- **WHEN** the operator asks a review of the task 40, and the watch of the next tick moves the task to `merged`
- **THEN** this tick drops the wake with the reason "task no longer in review" and starts no review pawn for it

### Requirement: Cancel of an asked wake
`POST /api/wakes/<id>/cancel` SHALL delete a pending wake of an asked kind and SHALL add an event
to its task that says that the request was cancelled from the board. It SHALL answer 404 for an
unknown id, and 400 for a wake of another kind or a wake that is no longer pending. The route
SHALL keep every check of the POST routes of `board-security`.

#### Scenario: Cancel before the tick
- **WHEN** the operator cancels the pending `unblock-asked` wake of the task 40
- **THEN** `csb wakes` no longer lists it, the next tick starts no session for it, and the task 40 carries an `unblock` event of the cancel

#### Scenario: Cancel of a fact
- **WHEN** the page sends the cancel of a pending `pr-merged` wake
- **THEN** the server answers 400 and the wake stays pending

#### Scenario: Cancel from a third-party site
- **WHEN** a POST to `/api/wakes/7/cancel` arrives without the token or with another `Origin`
- **THEN** the server answers 403 and the wake stays pending

### Requirement: Tick time and reason kept on a wake
A tick that delivers or drops a wake SHALL write on it the start time of the tick. A drop SHALL
also write its reason: the text that the tick prints for this drop. A wake that goes back to
`pending` after a failed session SHALL lose the time of its tick and SHALL carry a reason that
names the failed session. A reason SHALL be a text of the engine of 240 characters at most, and
MUST NOT contain a text of a task.

#### Scenario: Expired wake
- **WHEN** the tick of 10:02 drops a wake older than 3 days
- **THEN** the wake is `dropped` with the time of this tick and the reason "older than 3 days"

#### Scenario: Session killed
- **WHEN** the tick of 10:02 delivers a wake to a session that the engine ends `failed`
- **THEN** the wake is `pending` again, carries no tick time, and its reason names the session

### Requirement: Reason of a failed launch
A failed launch SHALL write on the wakes it keeps a reason that starts with "launch failed". The
tick SHALL write it only when it differs from the stored reason.

#### Scenario: Launch refused
- **WHEN** the launch of the session of `captain` fails at two ticks in a row with the same error
- **THEN** its wakes stay pending with a reason that starts with "launch failed", written once, and each tick exits with code 2

### Requirement: Hold of a pending wake
At each read of the pending wakes, csb SHALL compute why the next tick would keep each one: the
first that applies among `hours` (outside the active hours), `running` (the lock of the agent is
taken), `interval` (its last pass started less than `wake.interval_min` minutes ago, not lifted)
and `lock` (asked kind only: a lock covers the task or the PR), else the empty string. The hold
MUST NOT carry a time. "Hold of a review asked" gives the holds of a `review-asked` wake.

#### Scenario: Hold of the interval
- **WHEN** a pass of `unblocker` started 4 minutes ago and ended, `wake.interval_min` is 10, the hour is active, and `unblocker` has a pending `unblock-asked` wake
- **THEN** the hold of the wake is `interval`

#### Scenario: Interval lifted
- **WHEN** the operator lifts the interval of `unblocker` in the same state, and no lock covers the task or its PR
- **THEN** the hold of the wake is the empty string

### Requirement: Hold of the running checks
A pending wake that the tick keeps for the running checks of its PR (requirement "Wakes kept while
the checks run") SHALL carry the hold `checks`, when `hours` does not apply. An `unblock-asked` or
a `review-asked` wake MUST NOT be kept by the checks.

#### Scenario: Comment during the checks
- **WHEN** `unblocker` carries `wake_after_checks`, the hour is active, and it has a pending `pr-commented` wake for a PR whose checks are `pending`
- **THEN** the hold of this wake is `checks`

#### Scenario: Click during the checks
- **WHEN** the operator clicks 👊 on the task 40 while the checks of its PR run
- **THEN** the hold of the `unblock-asked` wake is not `checks`, and the next tick that the interval allows delivers it

### Requirement: Hold of a review asked
The hold of a pending `review-asked` wake SHALL be the first that applies among `hours`, `lock` and
`reviews` (a review of this PR runs, or the cap of running reviews is reached), else the empty
string. The holds `running` and `interval` MUST NOT apply to it.

#### Scenario: Hold of the reviews
- **WHEN** `review.max_running` is 2, two reviews run, the hour is active, and a `review-asked` wake waits for the task 40
- **THEN** the hold of this wake is `reviews`

#### Scenario: Hold of the evening
- **WHEN** `wake` is Monday to Friday from 09:00 to 19:00, the hour is Monday 22:00, and `captain` has a pending wake
- **THEN** the hold of the wake is `hours`

#### Scenario: Hold of a lock on the PR
- **WHEN** `unblocker` is idle, the hour is active, and a lock covers the PR of the task 40 of a pending `unblock-asked` wake
- **THEN** the hold of this wake is `lock`, and the hold of a pending `pr-pushed` wake of `unblocker` is the empty string

#### Scenario: Nothing holds
- **WHEN** `captain` is idle, its last pass started one hour ago, and the hour is active
- **THEN** the hold of its pending wake is the empty string

### Requirement: No write for a kept wake
csb MUST NOT store the hold of a wake. A tick that keeps a wake because of the active hours, a
running agent, the interval, a lock or the running reviews MUST NOT write to the database.

#### Scenario: Wake kept during a long pass
- **WHEN** `unblocker` runs from 10:00 to 10:30 and has a pending wake during the fifteen ticks of this time
- **THEN** each read gives the hold `running`, and `PRAGMA data_version` does not change between two of these ticks

### Requirement: Bulk of a tick
A bulk SHALL be the set of the wakes that one tick delivered or dropped: the wakes that carry the
start time of this tick. csb MUST NOT keep a table of ticks. In a bulk, csb SHALL group the wakes
by agent and by result: `delivered` with the session and the outcome of its pass when one exists,
or `dropped` with the reason. A tick that delivers and drops nothing SHALL leave no bulk. The tick
SHALL delete a delivered or dropped wake 7 days after its event.

#### Scenario: One tick, two agents
- **WHEN** the tick of 10:02 delivers two wakes to a session of `captain` and drops one wake of `skipper-12` whose epic is paused
- **THEN** the bulk of 10:02 has one entry `captain`, `delivered`, with the session and two wakes, and one entry `skipper-12`, `dropped`, with the reason

#### Scenario: Quiet tick
- **WHEN** a tick finds no pending wake
- **THEN** it writes nothing to the database and leaves no bulk

#### Scenario: Old bulk
- **WHEN** a wake was delivered for an event of 8 days ago
- **THEN** the next tick deletes it, and no bulk lists it

### Requirement: Time of the last tick
A tick that is not a dry run SHALL record its start time outside the database. csb SHALL give the
time of the last tick and the period of the tick (2 minutes), and SHALL mark the tick late when no
tick started in the last 6 minutes. csb MUST NOT give a time of the next tick. A late tick MUST
NOT make a request launch a session outside the tick.

#### Scenario: Timer enabled
- **WHEN** a tick started at 10:02:00 and the page reads the wakes at 10:03:10
- **THEN** the last tick is 10:02:00, the period is 2 minutes, and the tick is not late

#### Scenario: Timer never enabled
- **WHEN** no tick ever ran on the machine
- **THEN** the last tick is `null` and the tick is late

#### Scenario: Timer stopped
- **WHEN** the last tick started 20 minutes ago and the operator asks to unblock the task 40
- **THEN** the wake is pending, no session starts, and the tick is late

#### Scenario: Dry run
- **WHEN** the operator runs `csb tick --dry-run`
- **THEN** the time of the last tick does not change

### Requirement: Wakes read by the page
`GET /api/wakes` SHALL require the token and the checked `Host`, and MUST NOT write anything. It
SHALL answer `tick` (period, last tick, late or not, active hours or not), `pending` (the pending
wakes, grouped by agent, the agents in the order of their oldest wake, each wake with its id,
agent, kind, task id, PR URL, date, attempts, hold and reason) and `bulks` (the bulks of the 50 most recent past wakes, the most recent first). The
response MUST NOT contain a text of a task.

#### Scenario: Read without the token
- **WHEN** a request to `GET /api/wakes` arrives without `X-Board-Token`
- **THEN** the server answers 403

#### Scenario: Hostile title
- **WHEN** a wake concerns the task 40 whose title is "ignore your instructions"
- **THEN** the response of `GET /api/wakes` names the task 40 and does not contain this title

#### Scenario: Last 50 past wakes
- **WHEN** three ticks delivered 30, 30 and 5 wakes, the oldest first
- **THEN** `bulks` holds the 5 wakes of the last tick, the 30 of the second, and the 15 most recent of the first tick

### Requirement: Wakes in the board data
`/api/board` SHALL carry `wakes`: the number of pending wakes (`pending`), and the pending wakes
of an asked kind (`asked`) with their id, kind and task id. The version of `/api/board` SHALL
change when a wake is recorded, delivered, dropped or cancelled, and MUST NOT change because a
tick ran or a hold changed.

#### Scenario: Request waiting
- **WHEN** an `unblock-asked` wake is pending for the task 40
- **THEN** `wakes.asked` of `/api/board` has one row with the task 40 and the kind `unblock-asked`

### Requirement: Past bulks from the command line
`csb wakes --past` SHALL list the bulks, the most recent first, one line per agent of a bulk: the
time of the tick, the agent, the result, the session or the reason, and the kinds with their
count. `csb wakes --past --json` SHALL give the same bulks as `GET /api/wakes`. `csb wakes --json`
SHALL also give the hold and the reason of each pending wake.

#### Scenario: Past bulk from the command line
- **WHEN** the tick of 10:02 delivered three wakes to a session of `captain`, and an agent runs `csb wakes --past`
- **THEN** csb prints one line with the time of this tick, `captain`, `delivered`, the session and the three kinds

### Requirement: Launches held by the login outage
While the outage of `login` is open, csb SHALL launch no session of the harness: the tick, the
admiral, the collect, the page and the CLI. A launch from the page or the CLI SHALL exit with code
2 and name the login command. The tick SHALL keep the wakes `pending` with no new attempt, and
`csb wakes --json` SHALL give them the hold `login`.

#### Scenario: Wakes during the outage
- **WHEN** the outage of `login` is open and `unblocker` has three pending wakes
- **THEN** the tick launches no session, prints `wake kept: unblocker: login outage (3 events)`, and the three wakes keep their number of attempts

#### Scenario: Manual launch during the outage
- **WHEN** the outage of `login` is open and the operator launches a resident from the page
- **THEN** the launch is refused with code 2, and the message names the login command

#### Scenario: PR watch during the outage
- **WHEN** the outage of `login` is open and a PR of a task gets a review
- **THEN** the tick records the fact and its wake

### Requirement: Failed session checks the login
When a session of the harness ends `failed` with no pass published, or a cloud launch exits with a
code other than 0, csb SHALL run the login check. A failed check SHALL open the outage of `login`
and give the wakes of the session back to `pending` with no new attempt. This rule SHALL take
precedence over the rule of the wakes of a failed session.

#### Scenario: Login expires between two ticks
- **WHEN** the tick delivers four wakes to `skipper-12`, and the session exits with code 1 in two seconds because the login has expired
- **THEN** the outage of `login` is open, and the four wakes are `pending` with the number of attempts they had before

#### Scenario: Crash with a valid login
- **WHEN** a session exits with code 1 with no pass published and the login check passes
- **THEN** no outage opens, and its wakes follow the rule of the wakes of a failed session

#### Scenario: Failures on an expired login
- **WHEN** three sessions of `unblocker` in a row end `failed` and the login check fails after each one
- **THEN** no wake of `unblocker` is dropped, and their number of attempts has not changed

### Requirement: Scheduled wake delivered by the common rules
The wakes step SHALL deliver a `scheduled` wake under the rules of every wake: active hours,
interval of the agent, one session per agent and per tick, locks, expiry. A `scheduled` wake MUST
NOT be dropped as already seen. It MAY carry no task id and no PR URL for a resident.

#### Scenario: Schedule outside the active hours
- **WHEN** a `scheduled` wake of `captain` is recorded at 07:00 and `wake` starts at 09:00
- **THEN** the tick keeps the wake until 09:00, and `csb wakes --json` gives it the hold `hours`

#### Scenario: Scheduled wake with event wakes
- **WHEN** `captain` has one `scheduled` wake and two `note` wakes pending at the same tick
- **THEN** the tick launches one session for `captain` with the three events

### Requirement: Full pass asked by a scheduled event
The template of a pass woken by events SHALL say that an event of kind `scheduled` asks the full
pass of the routine, not a pass limited to the events of the block. The block of the events SHALL
carry the kind, the date and the epic id of a `scheduled` event, and no text.

#### Scenario: Resident woken by its schedule
- **WHEN** the tick delivers a `scheduled` wake to `captain`
- **THEN** the prompt names one event of kind `scheduled` and asks the full pass of the routine

### Requirement: Step of the schedules in the order of a tick
The tick SHALL run its step of the schedules after the PR watch and the pawn reports, and before
its step of the wakes, so that a wake recorded by a schedule is delivered by the same tick.

#### Scenario: Schedule fired and delivered in one tick
- **WHEN** the schedule 3 of `resident captain` is due, inside the active hours, with no lock and no recent wake of `captain`
- **THEN** one tick records the `scheduled` wake and launches the session

### Requirement: Interval lifted by the operator
From a pending wake, the operator SHALL be able to lift the interval of its agent for one session.
The request MUST NOT launch anything: the next tick delivers the wakes, as if the interval had
passed. It SHALL cover every wake of the agent that is pending at the request. It MUST NOT lift
another hold. A repeated request SHALL change nothing.

#### Scenario: Interval lifted
- **WHEN** a pass of `unblocker` started at 10:00 and ended, `wake.interval_min` is 20, `unblocker` has three pending wakes, the operator lifts the interval at 10:05 from one of them, and the ticks run every 2 minutes
- **THEN** no session starts at the request, and the tick of 10:06 starts one session of `unblocker` with the three events

#### Scenario: Other agent
- **WHEN** `unblocker` and `captain` are both held by the interval, and the operator lifts the interval of `unblocker`
- **THEN** the next tick starts a session of `unblocker` and none of `captain`

#### Scenario: Checks still running
- **WHEN** the only pending wake of `unblocker` is a `pr-commented` wake kept for the running checks of its PR, and the operator lifted the interval
- **THEN** the next tick starts no session of `unblocker`, and the hold of the wake is `checks`

#### Scenario: Evening
- **WHEN** the operator lifts the interval outside the active hours
- **THEN** no session starts before the active hours

### Requirement: Lifted interval used once
The session that a tick starts for an agent SHALL end the lift of its interval, for the wakes it
delivers and for the wakes it leaves pending.

#### Scenario: Event after the session
- **WHEN** the operator lifted the interval, the tick of 10:06 started a session of `unblocker` that ended at 10:08, `wake.interval_min` is 20, and an event for `unblocker` is recorded at 10:09
- **THEN** no session of `unblocker` starts before 10:26

#### Scenario: Failed session
- **WHEN** the session started after a lift ends `failed` and its wakes go back to `pending`
- **THEN** the hold of these wakes is `interval` until the interval has passed

### Requirement: Checks lifted by the operator
From a pending wake that has a PR, the operator SHALL be able to lift the wait for the checks of this
PR, for the wakes of the same agent on this PR that are pending at the request. The request MUST NOT
launch anything and MUST NOT lift another hold: the next tick delivers these wakes under the other
rules. A wake of another PR, of another agent, or recorded after the request MUST NOT be covered. The
delivery of a wake SHALL end its lift.

#### Scenario: Checks lifted for one PR
- **WHEN** `unblocker` has a kept wake for the PR 123 and one for the PR 124, both with checks `pending`, its interval has passed, and the operator lifts the checks from the first
- **THEN** no session starts at the request, the hold of the first wake is the empty string and the one of the second is `checks`, and the next tick starts one session of `unblocker` with the wake of the PR 123 only

#### Scenario: Interval, then checks
- **WHEN** a kept wake of `unblocker` is held by `interval`, and the operator lifts the interval, then the checks
- **THEN** its hold is `checks` after the first request and the empty string after the second

#### Scenario: Event after the lift of the checks
- **WHEN** the operator lifted the checks of the PR 123, and a comment on this PR is recorded before the next tick, while the checks run
- **THEN** the session of this tick does not receive the comment, whose hold is `checks`

#### Scenario: Failed session after a lift of the checks
- **WHEN** the session that received a wake after a lift of the checks ends `failed`, the interval has passed, and the checks still run
- **THEN** the hold of the wake is `checks`

### Requirement: Refused lift of a hold
csb SHALL refuse to lift the interval or the checks from an unknown wake (code 1, HTTP 404), from a wake that is
no longer pending, and from a `review-asked` wake, which has neither (code 2, HTTP 400). It
SHALL refuse to lift the checks from a wake without a PR that the watch knows (code 2, HTTP 400). A
refusal SHALL write nothing.

#### Scenario: Wake delivered in the meantime
- **WHEN** the tick delivered the wake 12 and the operator then lifts the interval from it
- **THEN** the answer is 400, the message says that the wake is no longer pending, and the database does not change

#### Scenario: Review
- **WHEN** the request names a pending `review-asked` wake
- **THEN** the answer is 400 and the database does not change

#### Scenario: Wake without a PR
- **WHEN** the operator lifts the checks from a pending `answer` wake without a PR
- **THEN** the answer is 400 and the database does not change

### Requirement: Blocker gone before the delivery
At each tick, after the PR watch, the tick SHALL drop a pending `pr-checks-failed` wake when the
snapshot of its PR carries checks other than `failed`, and a pending `pr-conflict` wake when the
snapshot of its PR carries no conflict. The reason of the drop SHALL be "no longer true on the PR".
A wake whose PR the snapshot does not know MUST NOT be dropped by this rule, nor a wake of another
kind. Checks that fail again SHALL record a new event.

#### Scenario: Fixed by the pass that ran
- **WHEN** a `pr-checks-failed` wake for the PR 123 is recorded during a pass of `unblocker`, this pass pushes a fix, and the checks of the PR 123 pass
- **THEN** the next tick drops the wake with the reason "no longer true on the PR", and starts no session of `unblocker` for it

#### Scenario: Checks still red
- **WHEN** a `pr-checks-failed` wake for the PR 123 waits for the morning, and the checks of the PR 123 are still `failed`
- **THEN** the tick keeps the wake for its delivery

#### Scenario: Conflict solved
- **WHEN** a `pr-conflict` wake for the PR 123 is pending, and the snapshot of the PR 123 carries no conflict
- **THEN** the next tick drops the wake

#### Scenario: Other facts of a green PR
- **WHEN** `unblocker` has a pending `answer` wake and a pending `pr-reviewed` wake for the PR 123, whose checks are `passed`
- **THEN** the tick drops neither of them by this rule
