# board-page Specification

## Purpose

Describe what the board page shows and allows without opening the task modal, and the display name of
each agent.

## Requirements

### Requirement: Row actions
Each board row and each row of the "Epics" zone SHALL carry the action buttons of its task, with the
same enabling rules as the modal. A row button SHALL be a real button (keyboard), with an icon, a
`title` and an `aria-label`. A click on a row button MUST NOT open the modal. The modal SHALL keep its
buttons.

#### Scenario: Reject from the row
- **WHEN** the operator clicks 🚫 on the row of a `proposed` task
- **THEN** the task becomes `ignored` and the modal does not open

#### Scenario: Button disabled as in the modal
- **WHEN** a task is already `ready`
- **THEN** the ✅ button of its row is disabled

#### Scenario: Epic
- **WHEN** an epic is being prepared
- **THEN** its row in the "Epics" zone carries ⛵ (launch a skipper) and ✅ (approve the plan)

### Requirement: Launch buttons
The "Launch" row of the activity feed SHALL carry the captain button (if its routine is active), the
admiral ⚓ button right after it, and the skipper button of each open epic, and no other. A taken
`pass:<routine>` lock SHALL disable the button of its resident, and a taken lock on the id of an epic
SHALL disable the skipper button of this epic. ⚓ SHALL launch an admiral turn with
`POST /api/admiral`.

#### Scenario: Active residents
- **WHEN** the routines of the captain and of the `lookout` resident are active
- **THEN** the page shows the captain button, then ⚓, and no button for `lookout`

#### Scenario: Admiral turn from the page
- **WHEN** the operator clicks ⚓
- **THEN** the admiral runs a turn and its summary enters the feed

#### Scenario: Skipper running
- **WHEN** the lock `12` is held and the task 12 is an open epic
- **THEN** the skipper button of the epic 12 is disabled

### Requirement: One name per agent
The page SHALL display each agent under a single name, its id, with its icon, whatever identifier is
read (resident id, routine name, `skipper-<id>`): feed, filter, questions, history, locks, outages,
notifications. An unknown identifier SHALL be displayed as is.

#### Scenario: The captain
- **WHEN** a pass of `captain-routine`, a question from `captain` and a lock of `captain` exist
- **THEN** the page shows them all under "captain" with 👑

#### Scenario: Author of a lock
- **WHEN** `unblocker` takes a lock on a task
- **THEN** the task row shows "🔒 unblocker · <time>"

### Requirement: "Signals" tab
The view "Agents" SHALL carry a "Signals" tab: one row per signal seen in the last 14 days, one collapsible
row per family of two members or more, with agent, title, link, days seen out of 7 and 14, a 14-day
strip and the state. The agent and text filters SHALL apply. Each row SHALL carry "Ignore" (or
"Unignore"), "Create task" and "Create an epic", the last two disabled while an open task or epic is
linked. The text of a signal SHALL stay data.

#### Scenario: Due signal
- **WHEN** a resident noted a signal on 3 of the last 7 days
- **THEN** the "Signals" tab shows its row with 3 filled cells in the strip and the state "due"

#### Scenario: Backlog signal
- **WHEN** a backlog collect noted a signal on 3 of the last 7 days
- **THEN** the filter "due" does not show it, and the filter "backlog" shows its row

#### Scenario: Create the task from the tab
- **WHEN** the operator clicks "Create task" on this signal
- **THEN** the task appears in the task table of the view "Tasks" and the signal row shows "task linked"

#### Scenario: Ignore a family
- **WHEN** the operator clicks "Ignore" twice within 3 seconds on a family
- **THEN** the family and its members show "muted" and the button becomes "Unignore"

### Requirement: Pause and resume from the page
The actions of a task SHALL carry "⏸ Pause" on `ready`, `in-review` and `ignored`, without asking for
a reason; those of an epic from any state except `merged` and `paused`. "▶ Resume" SHALL be on a
`paused` task or epic. When the task has a PR, the tooltip of "Pause" SHALL say that the operator
closes the PR themselves. The board MUST NOT write to GitHub, except for "Ready for review" of the
view "PRs" (capability `pr-view`). "Reopen" SHALL stay reserved for closed epics.

#### Scenario: Pause from the row
- **WHEN** the operator clicks ⏸ on the row of an `in-review` task
- **THEN** the task becomes `paused`, leaves the filter "Active" and the modal does not open

#### Scenario: Resume from the tab
- **WHEN** the operator clicks ▶ on a task of the filter "Paused"
- **THEN** the task returns to its state from before the pause and leaves the filter

### Requirement: Subtasks outside the main board
The task table MUST NOT show an epic subtask, with any filter. The filter counts
SHALL exclude subtasks. The metrics SHALL keep counting subtasks. The view "PRs" SHALL show the PR of a subtask. The CLI and `/api/board` SHALL keep
subtasks.

#### Scenario: Open subtask
- **WHEN** a skipper creates a `ready` subtask in an epic
- **THEN** the filter "Active" does not show it and its count does not change

#### Scenario: Finished subtask
- **WHEN** a subtask becomes `merged`
- **THEN** the filter "Closed" does not show it

### Requirement: Subtask questions
An open question on a subtask SHALL stay in "Decisions to make" and SHALL open the subtask. The epic
row in the "Epics" zone SHALL count the open questions of the epic and of its subtasks.

#### Scenario: Subtask question
- **WHEN** an agent asks a question on a subtask
- **THEN** the question appears in "Decisions to make", the epic row counts one question, and a click on the question opens the subtask

### Requirement: Epic kanban
The modal of an epic SHALL show its subtasks as a kanban: one column per state, in the order
Proposed, Ready, In progress, In review, Merged, each with a title read by a screen reader and its
card count. The `ignored` and `paused` subtasks SHALL be in a collapsed zone under the columns, with
their count. On a narrow screen, the columns SHALL scroll horizontally without widening the page.

#### Scenario: Column of a subtask
- **WHEN** an epic has an `in-review` subtask
- **THEN** its card is in the "In review" column of the kanban

#### Scenario: Rejected subtask
- **WHEN** a subtask becomes `ignored`
- **THEN** its card leaves the columns and the collapsed zone shows it

### Requirement: Kanban card
A card SHALL show the subtask title (text, never HTML), the complexity, the PR link and the verdict
of the last review when they exist, the lock and the number of open questions. A click on a card, or Enter on its
title, SHALL open the subtask.

#### Scenario: Open a card
- **WHEN** the operator clicks a card
- **THEN** the modal shows the subtask, with its link to the epic

### Requirement: Card buttons
Each card SHALL carry the buttons of the row of its task, taken from the same list and with the same
enabling rules. A click on a card button MUST NOT open the subtask. The kanban MUST NOT change a state
by drag and drop.

#### Scenario: Card button
- **WHEN** the operator clicks ✅ on the card of a `proposed` subtask
- **THEN** the subtask becomes `ready`, its card moves to the "Ready" column and the epic modal stays open

### Requirement: Task buttons by state
The actions of a simple task (not an epic) SHALL depend on its state, as the requirement "Buttons of
each state" lists them, in the same order on the row, the kanban card and the modal. The page MUST
NOT show a ☁ Cloud agent button or a "Session" button. The buttons of an epic do not change, except
▶ to resume a paused epic. 👊 and 👅 SHALL queue a pass and MUST NOT start a session at the click.

#### Scenario: Ready task
- **WHEN** a task is `ready`
- **THEN** its row carries 🚫, ⏸ and ♟️, in this order, and no ☁ or 💬

#### Scenario: Proposed task with the investigation mark
- **WHEN** a `proposed` task carries the investigation mark
- **THEN** its row carries ✅ and 🚫, in this order, and no 🫆

#### Scenario: Task in progress
- **WHEN** a task is `in-progress`
- **THEN** its row carries ↩, 🚫 and ⏸, in this order

#### Scenario: Rejected task
- **WHEN** the operator clicks ♻️ on an `ignored` task
- **THEN** the task becomes `proposed`, and the row never carries ✅ while it is rejected

#### Scenario: Paused task
- **WHEN** a task is `paused`
- **THEN** its row carries ▶ Resume then 🚫 Reject, and ▶ puts it back in its state from before

#### Scenario: Task in review
- **WHEN** the operator clicks 👊 on an `in-review` task
- **THEN** no session starts, the page shows "Queued", the modal does not open, and the "Events" tab counts one more pending wake

### Requirement: Registry served to the page
`/api/board` SHALL carry `residents`, the list of the agents of the registry. The page SHALL take the
name, the icon, the routine, the "Launch" button and the 👊 button from this list, plus the
engine roles `admiral` and `skipper`.

#### Scenario: Added resident
- **WHEN** `residents.json` carries one more agent at server start
- **THEN** the agent filter of the page offers it with its icon and its name

### Requirement: Refusal reason on reject
A click on 🚫 Reject of a simple task (row, kanban card, modal) SHALL open a short choice of the
reason (`data-reason`) before writing. Choosing a reason SHALL set the task `ignored` with this
reason; the note of the modal SHALL stay the free reason. Cancel SHALL write nothing.

#### Scenario: Reject from the row
- **WHEN** the operator clicks 🚫 on the row of a task, then "Duplicate"
- **THEN** the task becomes `ignored` with `closed_reason` = `duplicate`, without opening the modal

### Requirement: Collects in the feed
`/api/board` SHALL carry `collects`: the last `collect_runs` row of each source, sorted by source. The
activity feed SHALL show a row for a source (`data-collect`) only while its last collect failed, with
its date and its error. The "Results" tab SHALL show one row per source with its counts. The text of
a collect SHALL go through `x-text`. The pass of a collect (agent `collector`) SHALL be displayed
with the name and icon of the `collector` role.

#### Scenario: Failed collect
- **WHEN** the last collect of the source `demo` failed with a hostile error `<img src=x onerror=…>`
- **THEN** the row `data-collect="demo"` shows the failure and the text of the error, without running it

#### Scenario: Collects that succeed
- **WHEN** the last collect of each of three sources succeeded
- **THEN** the feed shows no collect row, and the "Results" tab shows three

### Requirement: Name of the engine roles
The page SHALL display the passes, questions and events of the `collector` and `auditor` agents
with the name (their id) and the icon of their role, read from `roles` of `/api/board`, outside the
agent filter.

#### Scenario: Role name read from the registry
- **WHEN** `residents.json` gives the icon 🕵️ to the `auditor` role and `csb outcome` asks a question
- **THEN** the question is displayed with 🕵️ and the name `auditor`

### Requirement: Only the active tab is built
The page SHALL build in the DOM only the active view and, in the view "Agents", only the panel of
the active tab. A hidden view or tab panel MUST NOT have a node in the DOM. The filters,
the sort and the expanded families SHALL stay in the page data and survive a
view or tab change. The view and tab counts SHALL stay correct when their panel is not built.

#### Scenario: View "Tasks"
- **WHEN** the active view is "Tasks"
- **THEN** the task table is in the DOM, and `#prs-panel`, `#signals-panel` and `#results-panel` are absent

#### Scenario: Back to "Signals"
- **WHEN** the operator expands a family, switches to the view "Tasks", then comes back to "Signals"
- **THEN** the family is still expanded

### Requirement: Lock of a task row
The page SHALL show 🔒 on the row of each task that a held lock covers (`task_ids` of the lock): a
lock on its id, or a lock on its PR whatever the spelling of its `pr_url`.

#### Scenario: Lock of a PR
- **WHEN** the unblocker holds the lock `https://github.com/acme/app/pull/123`, and the task 40 has the `pr_url` `https://github.com/Acme/App/pull/123/files`
- **THEN** the row of the task 40 shows "🔒 unblocker · <time>"

### Requirement: Diff of a field update
The modal SHALL show an `edit` event as one line. A click SHALL show, for each changed field, a line
diff between its old value and its next value (the old value of the next `edit` event of this field,
or the current value), with removed and added lines marked. Every line SHALL be rendered as text.

#### Scenario: Two lines changed
- **WHEN** the operator unfolds an `edit` event where two lines of `follow_up` changed
- **THEN** the page shows these two lines as removed and their new form as added, and folds the unchanged lines except the context

#### Scenario: HTML in an old value
- **WHEN** an old value contains `<img src=x onerror=alert(1)>`
- **THEN** the diff shows this text as text

### Requirement: Folded history
The history of the task modal SHALL show one line per event, the most recent first: icon, kind,
author, date and the first non-empty line of the body, cut at 160 characters. A click on the line
SHALL unfold the full body, rendered as today; a second click SHALL fold it. The page SHALL keep the
unfolded events while the data reloads.

#### Scenario: Long decision
- **WHEN** the operator opens a task whose history holds a `decision` event of 1,500 characters
- **THEN** the history shows one line for this event, and the full body appears only after a click on this line

#### Scenario: Reload keeps the fold
- **WHEN** the operator unfolds an event and the page reloads `/api/board` five seconds later
- **THEN** the event stays unfolded

### Requirement: History filter
The history SHALL offer two filters: "Operator and decisions" (default) and "All". "Operator and
decisions" SHALL keep the events of the authors `operator`, `board` and `cli`, and the events of
kind `decision`, `answer`, `question` or `state`. The heading SHALL show the number of shown events
and the total. The chosen filter SHALL stay for the session of the tab.

#### Scenario: Default filter
- **WHEN** the operator opens a task with 40 `spec` and `progress` events of a skipper, 5 operator notes and 3 `decision` events
- **THEN** the history shows 8 lines and the heading says 8 of 48

#### Scenario: All events
- **WHEN** the operator chooses "All"
- **THEN** the history shows the 48 lines, and the next task opened in the same tab also shows all its events

### Requirement: Buttons of each state
A simple task SHALL carry these buttons, in this order. `proposed` (with or without the investigation
mark): ✅ Ready, 🚫 Reject; `ready`: 🚫 Reject, ⏸ Pause,
♟️ Cloud pawn; `in-progress`: ↩ Back to proposed, 🚫 Reject, ⏸ Pause; `in-review`: 🚫 Reject,
⏸ Pause, 👊 Unblock, 👅 Reassess; `paused`: ▶ Resume, 🚫 Reject; `ignored`: ♻️ Repropose, ⏸ Pause;
`merged`: no button.

#### Scenario: Pawn that will open no PR
- **WHEN** the operator clicks ↩ on an `in-progress` task
- **THEN** the task becomes `proposed` and carries ✅ and 🚫

#### Scenario: Merged task
- **WHEN** a task is `merged`
- **THEN** its row carries no button

### Requirement: Icons and labels of the buttons
👊 SHALL take the icon of the `unblocker` resident. 👅 SHALL be a fixed icon of the page: no
resident carries the review. Both SHALL carry a tooltip that starts
with the effect in one word ("Unblock", "Reassess"). ♻️ and ↩ SHALL have an explicit `title` and
`aria-label`.

#### Scenario: Unblocker with another icon
- **WHEN** the registry gives the resident with `pr_pass: "unblock"` the icon 🧹
- **THEN** the unblock button of an `in-review` task shows 🧹, and its tooltip starts with "Unblock"

#### Scenario: Reviewer with another icon
- **WHEN** a private registry carries a resident `reviewer` with the icon 🔍
- **THEN** the review button of an `in-review` task still shows 👅, and its tooltip starts with "Reassess"

#### Scenario: Review button
- **WHEN** a task is `in-review`
- **THEN** its review button shows 👅, and its tooltip starts with "Reassess"

### Requirement: Name of a skipper in the feed
The feed and the "Results" tab SHALL name a skipper "skipper" followed by the emoji of its epic, and
SHALL give the title of the epic in the tooltip. The name of an agent SHALL stay on one line and
SHALL be cut with an ellipsis when it is too long. A row of the feed SHALL NOT make the page scroll
sideways.

#### Scenario: Long epic title
- **WHEN** the epic 12 has the emoji 🖨️ and a title of 90 characters, and `skipper-12` publishes a pass
- **THEN** its row shows "skipper 🖨️", the tooltip gives the title, and the summary stays on the same line

#### Scenario: Narrow window
- **WHEN** the page is 700 pixels wide and the feed shows ten agents
- **THEN** the page has no horizontal scroll

### Requirement: "New task" form
The header of the page SHALL carry a "New task" button next to "New epic". It SHALL open a form with
a title, a PR link, a source link, a repo chosen among the repos of the board, and notes. The send
button SHALL stay disabled while every field is empty. After a success the form SHALL close and the
new task SHALL open. A refusal SHALL be shown in the form, and a 409 SHALL offer to open the
existing task.

#### Scenario: Task from a PR link
- **WHEN** the operator clicks "New task", pastes a PR link and sends
- **THEN** the form closes, the filter "Active" counts one more task, and the modal of the task opens

#### Scenario: Nothing filled
- **WHEN** the operator opens the form and types nothing
- **THEN** the send button is disabled

#### Scenario: PR already tracked
- **WHEN** the operator sends the link of a PR that the task 40 carries
- **THEN** the form stays open, shows the refusal, and offers "Open task 40"

#### Scenario: Hostile notes
- **WHEN** the operator sends the notes `<img src=x onerror=alert(1)>`
- **THEN** the history of the task shows this text and runs nothing

### Requirement: Ignore a signal from the page
"Ignore" SHALL mute a signal or a family from the "Signals" tab and from the zone "Strongest
signals", with two clicks: the first click SHALL arm the button for 3 seconds ("Confirm?") and write
nothing, the second SHALL mute. "Unignore" SHALL unmute with one click. A click on "Ignore" in the
zone MUST NOT open the "Signals" tab. The routes are those of the mute (spec `signals`).

#### Scenario: One click
- **WHEN** the operator clicks "Ignore" once on a row of the zone
- **THEN** the button reads "Confirm?", nothing is muted, and after 3 seconds it reads "Ignore" again

#### Scenario: Two clicks
- **WHEN** the operator clicks "Ignore" twice within 3 seconds
- **THEN** the signal is muted and leaves the zone

### Requirement: Create an epic from a signal
The "Create task" choice of a signal or a family SHALL offer a simple task first and an epic
second. The epic SHALL be made as with "New epic" (spec `signals`, "Epic from a signal"), and the
page SHALL say that its skipper started. After a simple task, the page SHALL say whether its pawn
started, or why not.

#### Scenario: Epic of a signal
- **WHEN** the operator clicks ⛵ on a due signal
- **THEN** a manual epic appears with the title of the signal, and its first skipper pass starts

### Requirement: Verdict of a PR on the page
The row, the kanban card and the modal of a task SHALL show the last review of its PR: ✅ for `ok`,
⚠️ for `gaps`, ⏳ while a review runs, ❔ for `failed`, with the reason in a tooltip and the short
sha. The mark SHALL carry "stale" when the head sha of the watch differs from the reviewed sha. The
page MUST NOT show a health emoji nor the section "Scored PRs". The reason is text, never HTML.

#### Scenario: Gaps on a row
- **WHEN** the PR of the task 40 has the verdict `gaps` with the reason "the empty export is missing"
- **THEN** the row of the task 40 shows ⚠️, and its tooltip carries this reason and the short sha

#### Scenario: New commit after a verdict
- **WHEN** the verdict is for `aaa1111` and the watch reads the head sha `bbb2222`
- **THEN** the mark carries "stale" until the review of `bbb2222` ends

#### Scenario: Hostile reason
- **WHEN** the reason contains `<img src=x onerror="alert(1)">`
- **THEN** the page shows these characters as text

### Requirement: "🛠️ Manual epics" zone
The view "Tasks" SHALL show the open manual epics that are not paused in a zone "🛠️ Manual epics", right
above the zone "⛵ Managed epics" of the automatic epics, with the same row. A manual epic MUST NOT
appear in the "⛵ Managed epics" zone. Each zone SHALL carry its own count and SHALL be hidden when
it is empty. A paused manual epic SHALL be in the filter "Paused" only.

#### Scenario: Names of the zones
- **WHEN** the page shows both zones
- **THEN** their titles are "🛠️ Manual epics" and "⛵ Managed epics", their `aria-label`s are "Manual epics" and "Managed epics", and each row shows the icon, title, status, counts per state, open PRs, questions, to-dos and action buttons of its epic

#### Scenario: Epic set manual
- **WHEN** the operator sets the epic 12 manual
- **THEN** the row of the epic 12 leaves the "⛵ Managed epics" zone and shows in the "🛠️ Manual epics" zone, and both counts change

#### Scenario: Order of the zones
- **WHEN** the epic 12 is manual and the epic 14 is automatic, both open
- **THEN** the "🛠️ Manual epics" zone shows above the "⛵ Managed epics" zone

#### Scenario: No manual epic
- **WHEN** no open epic is manual
- **THEN** the page shows no "🛠️ Manual epics" zone

#### Scenario: Manual epic paused
- **WHEN** the operator pauses the manual epic 12
- **THEN** the epic 12 leaves the "🛠️ Manual epics" zone, and the filter "Paused" shows it

### Requirement: Mode button of an epic
The row and the modal of an open epic SHALL carry one mode button: "🖐 Manual" on an automatic
epic, "🤖 Automatic" on a manual epic, each with a `title` and an `aria-label` that say the
effect. A click MUST NOT open the modal. A closed epic and a simple task SHALL carry no mode
button.

#### Scenario: Click on "Manual"
- **WHEN** the operator clicks 🖐 on the row of the automatic epic 12
- **THEN** the epic 12 is manual, its row shows 🤖, and no session starts

#### Scenario: Closed epic
- **WHEN** an epic is `merged`
- **THEN** its modal carries no mode button

### Requirement: Mode route of an epic
`POST /api/epics/<id>/skipper-mode` SHALL set the skipper mode of an epic from the body
`{"skipper_mode": "manual"}` or `{"skipper_mode": "auto"}`. The route SHALL pass the checks of
every action of the page, sign `board`, launch no session, and answer 400 for a task that is not
an open epic or for a value outside the list.

#### Scenario: Route without a token
- **WHEN** a client does `POST /api/epics/12/skipper-mode` without the token or with another Origin
- **THEN** the server answers 403 and the epic 12 keeps its mode

#### Scenario: Simple task
- **WHEN** a client does `POST /api/epics/40/skipper-mode` with the expected checks, and the task 40 is a simple task
- **THEN** the server answers 400

#### Scenario: Unknown value
- **WHEN** a client does `POST /api/epics/12/skipper-mode` with the expected checks and the body `{"skipper_mode": "semi"}`
- **THEN** the server answers 400 and the epic 12 keeps its mode

### Requirement: Skipper button of a manual epic
The row of a manual epic and the "Launch" row SHALL keep the skipper button of a manual epic, with
the enabling rules of an automatic epic. The card of a `ready` subtask of a manual epic SHALL keep
its pawn button.

#### Scenario: Pawn asked from a card
- **WHEN** the operator clicks ♟️ on the card of the `ready` subtask 13 of the manual epic 12
- **THEN** the pawn of the subtask 13 starts and its card moves to "In progress"

### Requirement: PR slots in the header
When `open_prs_max` is set, the header of the page SHALL show the open PRs, the pawns without a PR
yet and the limit ("11 open PRs + 2 starting / 15"), with a mark when no slot is free. It MUST NOT
show their sum as a number of PRs. Without such a pawn, it SHALL show no "starting". `/api/board` SHALL carry the same fields
as `csb slots --json`. Without `open_prs_max` the header SHALL show no slot count.

#### Scenario: Slots full
- **WHEN** 15 PRs are open, no pawn is without a PR, and the limit is 15
- **THEN** the header reads "15 open PRs / 15" with the mark

#### Scenario: Pawns without a PR yet
- **WHEN** 16 PRs are open, 6 pawns have no PR yet, and the limit is 15
- **THEN** the header reads "16 open PRs + 6 starting / 15"

#### Scenario: No pawn on its way
- **WHEN** 13 PRs are open, no pawn is without a PR, and the limit is 15
- **THEN** the header reads "13 open PRs / 15"

#### Scenario: No limit
- **WHEN** the config has no `open_prs_max`
- **THEN** the header shows no slot count

### Requirement: "Strongest signals" zone
The view "Tasks" SHALL show a zone "Strongest signals" under the task table, while the table shows
the active tasks: what the arbiter may draw next. It SHALL list the strongest due signals and families (a family counts when
it is due as a family) that are not muted, not a backlog, and that no open task answers, by
falling strength: as many as `open_prs_max`, or 10 when it is not set. A due signal whose family
is not due SHALL have its own row. A `weak` signal or family
MUST NOT enter it. The zone SHALL be hidden when the list is empty.

#### Scenario: Fifteen slots
- **WHEN** `open_prs_max` is 15 and 40 due signals have no open task
- **THEN** the zone shows the 15 strongest, the strongest first

#### Scenario: Weak signal
- **WHEN** a weak signal is stronger than every due signal
- **THEN** the zone does not show it

#### Scenario: Due member of a weak family
- **WHEN** a signal is due and its family is `weak`
- **THEN** the zone shows the signal and not the family, and a click opens its family on it

#### Scenario: Signal with an open task
- **WHEN** the strongest signal has a `ready` task
- **THEN** the zone does not show it

### Requirement: Row of the "Strongest signals" zone
A row of the zone SHALL show the strength, the agent, the title, the days seen out of 7, the state
and the start of the last annotation, in fixed columns that line up from row to row. A row SHALL
hold on one line: a long title or annotation SHALL end with an ellipsis and keep its full text in
the tooltip. On a narrow screen the annotation MAY hide. A click on a row, outside its "Ignore"
button, SHALL open the "Signals" tab on this signal. The text of a signal SHALL stay data.

#### Scenario: Long family title
- **WHEN** a family title is longer than its column
- **THEN** the row stays on one line, the title ends with an ellipsis, and the state badge stands at the same x as in the other rows

#### Scenario: Click on a row
- **WHEN** the operator clicks the row of a signal in the zone
- **THEN** the "Signals" tab opens with this signal in view

#### Scenario: Hostile title
- **WHEN** the title of a signal is `<img src=x onerror=alert(1)>`
- **THEN** the zone shows these characters as text and no script runs

### Requirement: Filter by state of the "Signals" tab
The "Signals" tab SHALL carry a filter by state with the choices "due", "weak", "declined", "task
linked", "muted", "backlog" and "all". It SHALL open on "due". The state "declined" SHALL be the
state of a signal or family that was declined and is not due again. The agent filter and the text
filter SHALL keep applying. The page SHALL filter the rows itself, without a new route.

#### Scenario: Opening the tab
- **WHEN** the operator opens the "Signals" tab
- **THEN** the tab shows the due signals only, and the filter reads "due"

#### Scenario: Declined signals
- **WHEN** the operator chooses "declined"
- **THEN** the tab shows the declined signals with the date and the text of their decline

#### Scenario: Backlog
- **WHEN** the operator chooses "backlog"
- **THEN** the tab shows the backlog signals, which "due" never shows

### Requirement: Count of the "Signals" tab
The count of the tab SHALL be the total: the rows of the filter "all", without the agent and text
filters, a family counting as one row. Next to the filter, the tab SHALL show the rows that pass
the filters out of this total ("37 of 412"). The page SHALL say in one line that it holds only the
signals seen in the last 14 days.

#### Scenario: Count of the tab
- **WHEN** 412 rows exist and 37 of them are due
- **THEN** the tab reads "Signals (412)" while the filter is "due", and the panel reads "37 of 412"

### Requirement: Order of the "Signals" tab
The "Signals" tab SHALL carry a choice of order: "strength" (falling, the default), "last seen"
(most recent first), "first seen" (oldest first) and "days seen" (falling). A family SHALL be
ordered by its own value and SHALL keep its members under it. Each row SHALL show its strength.

#### Scenario: Default order
- **WHEN** the operator opens the "Signals" tab
- **THEN** the rows are in the order of falling strength

#### Scenario: Oldest first
- **WHEN** the operator chooses "first seen"
- **THEN** the signal seen first comes first

### Requirement: Pages of the "Signals" tab
The "Signals" tab SHALL show 50 rows per page, a family counting as one row, with "Previous" and
"Next" buttons and the text "page N of M". A change of filter or of order SHALL return to the
first page. With 50 rows or fewer, the page controls SHALL be hidden.

#### Scenario: Second page
- **WHEN** 120 signals pass the filters and the operator clicks "Next"
- **THEN** the tab shows the rows 51 to 100 and reads "page 2 of 3"

#### Scenario: Filter on the third page
- **WHEN** the operator is on the page 3 and changes the filter by state
- **THEN** the tab shows the first page

#### Scenario: Few rows
- **WHEN** 12 signals pass the filters
- **THEN** the tab shows no page control

### Requirement: Signals of a task in its modal
The modal of a task SHALL carry two tabs: "History" (the default) and "Signals (N)". The tab
"Signals" SHALL list the signals linked to the task (by `--task`, by its fingerprint or by its
family key): the strength, the agent, the title, the link, the 14-day strip, the state and the
last annotation. A task without a linked signal SHALL show the tab with the count 0 and one line
that says so. The text of a signal SHALL stay data.

#### Scenario: Task born from a signal
- **WHEN** the operator opens the task of a signal seen on 5 of the last 7 days and clicks "Signals (1)"
- **THEN** the modal shows the row of this signal with 5 filled cells and its strength

#### Scenario: Task without a signal
- **WHEN** the operator opens a task that no signal names
- **THEN** the tab reads "Signals (0)" and shows "No linked signal."

#### Scenario: Back to the history
- **WHEN** the operator clicks "History"
- **THEN** the modal shows the history with its filter, as before

### Requirement: Queued state of 👊 and 👅
While a wake of an asked kind is pending for a task, the button of this pass (👊 for
`unblock-asked`, 👅 for `review-asked`) SHALL be disabled on the row, the kanban card and the
modal, and SHALL carry `data-queued`. Its tooltip SHALL say that the request is queued. The button
MUST NOT show a countdown, a time of the next tick or the hold of the wake. The state SHALL leave
at the first refresh after the wake is delivered, dropped or cancelled.

#### Scenario: Request waiting
- **WHEN** the operator clicked 👊 on the task 40 and no tick delivered the wake
- **THEN** 👊 of the task 40 is disabled with `data-queued`, and 👅 of the same task stays active

#### Scenario: Request held for the night
- **WHEN** the operator clicked 👊 on the task 40 outside the active hours
- **THEN** 👊 of the task 40 stays disabled with `data-queued`, and its text and its tooltip contain no time

#### Scenario: Request delivered
- **WHEN** the tick delivers the wake of the task 40
- **THEN** at the next refresh 👊 of the task 40 is active again and carries no `data-queued`

### Requirement: Stopped timer said at the click
When the answer of a click on 👊 or 👅 says that the tick is late, the page SHALL say that the
request is queued and that the tick timer is stopped, and SHALL name `csb-tick.timer` and
`csb tick`.

#### Scenario: Timer stopped
- **WHEN** the operator clicks 👅 and the answer carries `"tick_late": true`
- **THEN** the page says that the request is queued and that the tick timer is stopped, with the names `csb-tick.timer` and `csb tick`

### Requirement: "Events" tab
The tab "Activity & events" of the view "Agents" (`tab` = `activity`) SHALL show the events
(`#wakes-panel`) under the feed. The other requirements call this block the "Events" tab. The count
of the tab SHALL be the number of pending wakes. The block SHALL follow the requirement "Only the
active tab is built". The page SHALL read `GET /api/wakes` when the tab opens and at each refresh of
the board while the tab is open. The agent filter of the page SHALL apply to the block.

#### Scenario: Another tab active
- **WHEN** the active tab of the view "Agents" is "Results"
- **THEN** `#wakes-panel` is absent from the DOM, the page does not call `GET /api/wakes`, and the tab "Activity & events" shows its count

#### Scenario: Order of the tab
- **WHEN** the operator opens the tab "Activity & events"
- **THEN** the feed comes first, then the events

#### Scenario: Agent filter
- **WHEN** the operator filters the page on `captain` and opens the tab
- **THEN** the tab shows the pending wakes and the bulk rows of `captain` only

### Requirement: Timeline of the "Events" tab
The panel of the "Events" tab SHALL be a timeline: the "Waiting" block (`[data-wakes-waiting]`) on
top, then one block per past bulk (`[data-bulk]`), the most recent first.

#### Scenario: Order of the timeline
- **WHEN** two wakes are pending and the ticks of 10:02 and 10:06 each delivered a wake
- **THEN** `#wakes-panel` shows `[data-wakes-waiting]` first, then the block `[data-bulk]` of 10:06, then the block of 10:02

### Requirement: "Next tick" mention of the "Events" tab
The head of the "Waiting" block SHALL carry one mention of the next tick (`[data-next-tick]`),
built from the period of the tick alone: "Next tick: within 2 min". Outside the active hours, the
mention SHALL add that the wakes wait for the active hours. The tab MUST NOT show a countdown, a
progress bar, the clock time of a future tick, or the time at which a wake will be delivered.

#### Scenario: Timer running
- **WHEN** the last tick started one minute ago and the hour is active
- **THEN** `[data-next-tick]` reads "Next tick: within 2 min", and the tab has no `[data-tick-late]`

#### Scenario: Evening
- **WHEN** the hour is outside the active hours and two `pr-merged` wakes are pending
- **THEN** `[data-next-tick]` says that the wakes wait for the active hours

#### Scenario: No time of the future
- **WHEN** an `unblock-asked` wake is held by the interval of its agent
- **THEN** its row shows the time of its event and no other time, and the "Waiting" block contains no countdown

### Requirement: Stopped timer said in the "Events" tab
When the tick is late, a warning (`[data-tick-late]`) SHALL replace the "next tick" mention. It
SHALL say that the tick timer is stopped, SHALL give the time of the last tick or say that no tick
ran yet, and SHALL name `csb-tick.timer` and `csb tick`.

#### Scenario: Tick late
- **WHEN** the last tick started 20 minutes ago
- **THEN** the tab shows `[data-tick-late]` with the time of the last tick, `csb-tick.timer` and `csb tick`, and no `[data-next-tick]`

### Requirement: Pending wakes in the "Waiting" block
The "Waiting" block SHALL give the number of pending wakes and of their agents, then one row per
pending wake (`[data-wake="<id>"]` with `data-kind` and `data-agent`), grouped by agent, the
agents in the order of their oldest wake. A row SHALL show the time of its event, its kind, its
agent, its task (id and title) or its PR, its attempts when above zero, and its stored reason. A
click on a task SHALL open its modal.

#### Scenario: Two agents waiting
- **WHEN** `unblocker` has two pending wakes on the task 40 and `captain` has one, more recent
- **THEN** the head counts 3 events and 2 agents, the two rows of `unblocker` come first, and each row shows its kind, its agent and the task with its title

#### Scenario: Failed launch
- **WHEN** a pending wake carries a reason that starts with "launch failed"
- **THEN** its row shows this reason as text

### Requirement: Cancel of a waiting request
In the "Waiting" block, a pending wake of an asked kind SHALL carry `data-asked` and a cancel
button (`[data-wake-cancel]`). No other wake SHALL carry one.

#### Scenario: Cancel from the tab
- **WHEN** the operator clicks `[data-wake-cancel]` of the pending `unblock-asked` wake of the task 40
- **THEN** the row leaves the block, the count drops by one, and 👊 of the task 40 is active again

#### Scenario: Fact without a cancel
- **WHEN** the tab shows a pending `pr-merged` wake
- **THEN** its row carries no `data-asked` and no cancel button

### Requirement: Hold of a waiting wake in words
A row of the "Waiting" block whose wake has a hold SHALL carry `data-hold` with the value of the
hold and SHALL show it in words, without a time: "held: outside the active hours" for `hours`,
"held: the agent is running" for `running`, "held: interval" for `interval`, "held: lock on the
PR" for `lock`, "held: reviews running" for `reviews`. A row whose wake has no hold SHALL carry no `data-hold` and no such words.

#### Scenario: Agent running
- **WHEN** `unblocker` runs and has a pending wake on the task 40
- **THEN** the row carries `data-hold="running"` and reads "held: the agent is running"

#### Scenario: Click held by the interval
- **WHEN** the operator clicked 👊 on the task 40 two minutes after the start of a pass of `unblocker`
- **THEN** the row of the `unblock-asked` wake carries `data-hold="interval"` and reads "held: interval"

#### Scenario: Review held by the cap
- **WHEN** the operator clicked 👅 on the task 40 while the cap of running reviews is reached
- **THEN** the row of the `review-asked` wake shows the agent "review" with 👅, carries `data-hold="reviews"` and reads "held: reviews running"

#### Scenario: Click in the evening
- **WHEN** the operator clicked 👊 outside the active hours
- **THEN** the row carries `data-hold="hours"` and reads "held: outside the active hours"

#### Scenario: Nothing holds
- **WHEN** a pending wake has an empty hold
- **THEN** its row carries no `data-hold`

### Requirement: Hold of the checks in words
A row of the "Waiting" block whose wake has the hold `checks` SHALL carry `data-hold="checks"` and
SHALL read "held: checks running".

#### Scenario: Comment during the checks
- **WHEN** a `pr-commented` wake of `unblocker` waits for the checks of its PR
- **THEN** its row carries `data-hold="checks"` and reads "held: checks running"

### Requirement: Past bulks in the "Events" tab
Under the "Waiting" block the tab SHALL show one block per past bulk (`[data-bulk="<tick time>"]`),
the most recent first. The head of a block SHALL give the time of its tick (`[data-bulk-at]`) and
a summary built from the bulk (`[data-bulk-summary]`): the number of agents woken with the number
of their events, and the number of events dropped.

#### Scenario: Past bulk
- **WHEN** the tick of 10:02 delivered three wakes to a session of `captain` and dropped one wake of `skipper-12`
- **THEN** the tab shows one block with `[data-bulk-at]` at 10:02, the summary "woke 1 agent with 3 events · dropped 1 event", three rows `data-result="delivered"` of `captain` with the session, and one row `data-result="dropped"` of `skipper-12` with its reason

### Requirement: Rows of a past bulk
A block of a past bulk SHALL carry one row per wake (`[data-bulk-wake="<id>"]` with `data-result`
equal to `delivered` or `dropped`): the time of its event, its kind, its agent, its task or PR,
then for a delivered wake the session and, when the pass of this session has one, its outcome
(`[data-outcome]`), and for a dropped wake its reason.

#### Scenario: Outcome of the session
- **WHEN** the session of a delivered wake published a pass with the outcome `work`
- **THEN** the row of the wake carries `[data-outcome]` with `work`

### Requirement: Quiet ticks not listed
The "Events" tab MUST NOT show a block for a tick that delivered and dropped nothing. It SHALL say
in one fixed line that such ticks are not listed and that the history covers 7 days.

#### Scenario: Quiet ticks
- **WHEN** the ticks of 10:02 and 10:10 each delivered a wake, and the ticks between them delivered and dropped nothing
- **THEN** the tab shows two blocks `[data-bulk]`, nothing between them, and the line that says that quiet ticks are not listed

### Requirement: Text of the "Events" tab as data
In the "Events" tab a title, a reason and a URL SHALL go through `x-text`, and a link through
`safeUrl()`. The tab MUST NOT render a text of the database as HTML.

#### Scenario: Hostile title
- **WHEN** a pending wake concerns a task whose title is `<img src=x onerror=alert(1)>`
- **THEN** the tab shows this title as text and runs no script

### Requirement: Close button of an epic
The row and the modal of an open epic that is not in the closing phase SHALL carry "🏁 Close the
epic". A click SHALL ask a reason in free text and MUST NOT send an empty one. With a reason, the
page SHALL call `POST /api/epics/<id>/close` with `{"reason": "<text>"}`. The page MUST NOT carry a
button that sets an epic `merged`.

#### Scenario: Close with a reason
- **WHEN** the operator clicks 🏁 on the row of the epic 12, types a reason and confirms
- **THEN** the epic 12 enters the closing phase, stays in its zone, and its history shows the reason as a note

#### Scenario: No reason typed
- **WHEN** the operator clicks 🏁 and confirms with an empty reason
- **THEN** the page sends nothing and says that a reason is needed

#### Scenario: Cancel
- **WHEN** the operator clicks 🏁, then cancels
- **THEN** the epic 12 does not change

### Requirement: Routes of the closing phase
`POST /api/epics/<id>/close` and `POST /api/epics/<id>/keep` SHALL pass the checks of every action
of the page, sign `board`, and launch no session. They SHALL answer 400 for a task that is not an
epic, for a closed epic, for an empty reason, and for a `keep` on an epic that is not in the
closing phase.

#### Scenario: Route without a token
- **WHEN** a client does `POST /api/epics/12/close` without the token or with another Origin
- **THEN** the server answers 403 and the epic 12 does not change

#### Scenario: Keep on an epic that is not closing
- **WHEN** a client does `POST /api/epics/20/keep` with the expected checks
- **THEN** the server answers 400

### Requirement: Mark of a closing epic
The row and the modal of an epic in the closing phase SHALL show a mark "closing" with the date of
the ask, and SHALL carry "↩ Keep open" in place of 🏁. The other buttons of the epic SHALL keep
their rules. The reason SHALL be shown as text, never as HTML.

#### Scenario: Row of a closing epic
- **WHEN** the epic 12 is in the closing phase
- **THEN** its row shows the mark "closing", carries ↩ and no 🏁, and still carries ⛵

#### Scenario: Keep open from the row
- **WHEN** the operator clicks ↩ on the row of the closing epic 12
- **THEN** the mark goes away and the row carries 🏁 again

#### Scenario: Hostile reason
- **WHEN** the reason of the closing is `<img src=x onerror=alert(1)>`
- **THEN** the history shows these characters as text and no script runs

### Requirement: Declines on the row of a signal
The row of a signal or of a family in the "Signals" tab SHALL show the number of its declines next
to the date of its last decline, when this number is 2 or more. With one decline the row SHALL show
the date alone. A signal that was never declined SHALL show no mark of a decline.

#### Scenario: Declined twice
- **WHEN** the operator opens the "Signals" tab on a signal that was declined twice
- **THEN** its row shows "declined 2×" and the date of the last decline

#### Scenario: Declined once
- **WHEN** the operator opens the "Signals" tab on a signal that was declined once
- **THEN** its row shows "declined" and the date, with no number

#### Scenario: Back after a merge
- **WHEN** a signal that was declined before the merge of its task is due with the reason `persistent`
- **THEN** its row shows the date of its last decline and no number

### Requirement: "Schedules" tab
The page SHALL carry a tab "Schedules". It SHALL list every schedule, the enabled ones first and
the next run first: the target with its icon, the rule as cron and in words, the next run, the
last run with its result, and the reason. A disabled schedule SHALL be shown as such.

#### Scenario: Recurring schedule of a resident
- **WHEN** the schedule 3 of `resident captain` carries the cron `0 9-17/2 * * 1-5`
- **THEN** its row shows the icon of the captain, the cron, its words, and the date of the next run

#### Scenario: Last run failed
- **WHEN** the last result of the schedule 5 is `failed`
- **THEN** its row shows the failure and its detail

### Requirement: Actions of the "Schedules" tab
A row SHALL carry a switch that enables or disables the schedule, a button "Run now" and a button
"Remove". "Remove" SHALL need two clicks: the first arms it for 3 seconds, the second removes. A
form SHALL add a schedule: target kind, a name chosen in a list, a cron or a date, a reason. A
refusal of the engine SHALL be shown as text in the form.

#### Scenario: Remove in two clicks
- **WHEN** the operator clicks "Remove" once on the schedule 5
- **THEN** the button shows "Confirm?" and the schedule 5 still exists

#### Scenario: Cron that does not parse
- **WHEN** the operator submits the form with the cron `0 9 * * mon`
- **THEN** the form shows the message of the engine and no schedule is created

#### Scenario: Job chosen in the list
- **WHEN** the operator picks the target kind "job"
- **THEN** the form offers the job names of the config and no field for a command

### Requirement: Planned wakes in the "Events" tab
The block "Waiting" of the "Events" tab SHALL list each enabled one-shot schedule of a resident
or of a skipper that is not due yet, with the hold "planned for <date>" and its reason. A
recurring schedule MUST NOT be listed there.

#### Scenario: Skipper that asked to come back
- **WHEN** the one-shot schedule 7 targets `skipper 12` for tomorrow at 09:00
- **THEN** the "Waiting" block shows one row for the epic 12 with "planned for" and this date

### Requirement: Text of the "Schedules" tab as data
The page SHALL show the reason of a schedule, the detail of a result and the name of a target as
text only, never as HTML.

#### Scenario: Reason with markup
- **WHEN** a schedule carries the reason `<img src=x onerror=alert(1)>`
- **THEN** the tab shows these characters as text and runs nothing

### Requirement: Three views
The page SHALL carry three views, in this order: "Tasks" (the default), "PRs" and "Agents". One view
SHALL be active at a time, chosen by a click or by the keyboard (arrows, Home, End). The active view
SHALL stay for the session of the browser tab. "Tasks" SHALL hold the questions, the to-dos, the
zones of the epics, the task table and the strongest signals; "Agents" SHALL hold the tabs "Activity &
events" (the default), "Signals", "Results", "Memory" and "Schedules".

#### Scenario: First load
- **WHEN** the operator opens the page in a new browser tab
- **THEN** the view "Tasks" is active, with the epics above the task table

#### Scenario: Reload
- **WHEN** the operator chooses "Agents", then "Memory", and reloads the page
- **THEN** the view "Agents" is active on "Memory"

#### Scenario: Keyboard
- **WHEN** the focus is on "Tasks" and the operator presses the right arrow
- **THEN** the view "PRs" is active and has the focus

#### Scenario: Link to a task
- **WHEN** the operator opens the page with the hash `#task=40`
- **THEN** the modal of the task 40 opens above the active view

### Requirement: Zones of the operator
"Decisions to make" and "To do" SHALL show on top of the view "Tasks", above the epics, and in no
other view. When no question and no to-do is open, one line "Nothing needs you" SHALL replace both
zones. The outages SHALL show in every view. The header SHALL stay visible in every view while the
page scrolls and SHALL carry, next to the PR slots, the number of open questions and the number of
open to-dos, each one only above zero.

#### Scenario: Question while "Agents" is active
- **WHEN** an agent asks a question while the view "Agents" is active
- **THEN** the header shows "1 question" at the next refresh, and the question shows only in the view "Tasks"

#### Scenario: Nothing to do
- **WHEN** no question and no to-do is open
- **THEN** the view "Tasks" shows one line in place of the two zones

#### Scenario: Scrolled page
- **WHEN** two to-dos are open and the operator scrolls to the end of a long table
- **THEN** the header still shows "2 actions to do"

### Requirement: Filter of the task table
The task table SHALL carry one filter with three choices, each with its count: "Active"
(`proposed`, `ready`, `in-progress`, `in-review`; the default), "Paused" and "Closed" (`merged`,
`ignored`). A task outside an epic SHALL be in exactly one choice. The choice SHALL stay for the
session of the browser tab. The agent filter and the text filter SHALL keep applying.

#### Scenario: Default
- **WHEN** 13 tasks are before their PR, 5 are in review and 178 are closed
- **THEN** the table shows the 18 open tasks, and the choices read "Active (18)" and "Closed (178)"

#### Scenario: Task that gets a PR
- **WHEN** a task goes from `in-progress` to `in-review`
- **THEN** it stays in "Active", and its PR also shows in the view "PRs"

#### Scenario: Agent filter
- **WHEN** the operator chooses "Closed" and filters the page on `captain`
- **THEN** the table shows only the closed tasks of `captain`

### Requirement: Paused and closed epics in the task table
A paused epic SHALL be in the filter "Paused" and a closed epic in "Closed". An open epic MUST NOT
be in the table. A `paused` task or epic SHALL show its pause date, and MUST NOT appear in another
choice, in a zone of the epics or on the "Launch" row. The "Rejected" metric MUST NOT count a pause.

#### Scenario: Paused epic
- **WHEN** the operator pauses an epic
- **THEN** the epic leaves its zone and the "Launch" row, and the filter "Paused" shows it with its pause date

#### Scenario: Metrics
- **WHEN** the operator pauses a task
- **THEN** the "Rejected" metric does not change

### Requirement: Date of a waiting row of another day
A row of the "Waiting" block, pending wake or planned wake, SHALL start with the hour of its time
when it is today in the local time of the browser, else with its day and month. The title of this
time SHALL give the full date and the hour.

#### Scenario: Planned tomorrow
- **WHEN** the date is 22 December and a one-shot schedule is planned for 23 December at 12:30
- **THEN** its row starts with "23/12", and its title gives the date and 12:30

#### Scenario: Planned today
- **WHEN** a one-shot schedule is planned for today at 18:45
- **THEN** its row starts with "18:45"

#### Scenario: Event of yesterday
- **WHEN** a wake recorded yesterday evening still waits
- **THEN** its row starts with the day and the month of yesterday

### Requirement: Button that lifts a hold
In the "Waiting" block, each row whose hold is `interval` or `checks` SHALL carry a ▶ button
(`[data-wake-skip]`) at its end, with a title that says which hold the click lifts. No other row
SHALL carry one. A click SHALL lift the hold that the row shows, and no other (the interval of the
agent, or the wait for the checks of the PR of the row), and reload the block. When the server refuses, the block SHALL show the error.

#### Scenario: Click on ▶
- **WHEN** `unblocker` has three rows held by the interval and the operator clicks ▶ on one of them
- **THEN** the three rows stay in the block without `data-hold="interval"` and without ▶, and no session starts at the click

#### Scenario: Request held by the interval
- **WHEN** an `unblock-asked` wake is held by the interval
- **THEN** its row carries ▶ and the cancel button, and a click on ▶ does not cancel the request

#### Scenario: Click on ▶ of the checks
- **WHEN** `unblocker` has a row held by `checks` for the PR 123 and one for the PR 124, and the operator clicks ▶ on the first
- **THEN** the row of the PR 123 loses `data-hold="checks"` and ▶, the row of the PR 124 keeps both, and no session starts at the click

#### Scenario: Interval, then checks
- **WHEN** the operator clicks ▶ on a row held by the interval, and the checks of its PR still run
- **THEN** the row shows `held: checks running` with ▶ again

#### Scenario: Other hold
- **WHEN** a wake is held by `hours`, `running`, `login`, `lock` or `reviews`, or has no hold, or the row is a planned schedule
- **THEN** its row carries no ▶

### Requirement: Modal of a schedule
A click on a row of the "Schedules" tab, or on its target with the keyboard, SHALL open a modal
that shows the target as text and holds the current time rule and reason in fields. "Save" SHALL
write them and close the modal. A refusal SHALL be shown as text in the modal, which stays open
with the typed values. Escape, "✕" and a click outside SHALL close it and write nothing.

#### Scenario: Cron changed
- **WHEN** the operator clicks the row of the schedule 3, types the cron `0 10 * * 1-5` and saves
- **THEN** the modal closes, and the row shows the new cron, its words and its next run

#### Scenario: Refusal
- **WHEN** the operator saves a cron that does not parse
- **THEN** the modal stays open with the typed cron and the message of the engine

#### Scenario: Action of the row
- **WHEN** the operator uses the switch, "Run now" or "Remove" of a row
- **THEN** the action applies and no modal opens

#### Scenario: Refresh while the modal is open
- **WHEN** the page refreshes its data while the operator types in the modal
- **THEN** the typed values stay

### Requirement: Target kinds of the schedule form
The form of a new schedule SHALL offer a target kind only when it has at least one name to choose.

#### Scenario: No job declared
- **WHEN** the config declares no job
- **THEN** the list of the target kinds has no "job"

#### Scenario: Job declared
- **WHEN** the config declares the job `cleanup`
- **THEN** the list has "job", and the list of its names has `cleanup`

### Requirement: Choice of the model of a schedule
The form and the modal of a schedule SHALL offer the names of `models` for a resident or a skipper,
and a first choice that keeps the model of the agent. Without `models`, or for a collector or a job,
the page SHALL NOT show this choice. The row SHALL show the name that the schedule carries.

#### Scenario: Model chosen in the modal
- **WHEN** the operator picks `strong` in the modal of the schedule 3 and saves
- **THEN** the row of the schedule 3 shows `strong`

#### Scenario: Collector
- **WHEN** the operator picks the target kind "collector"
- **THEN** the form shows no choice of a model

#### Scenario: Name not declared in a request
- **WHEN** a request posts a schedule with the model `--dangerous-flag`
- **THEN** the server answers 400 and creates nothing

### Requirement: Content of the "Results" tab
The view "Agents" SHALL carry a "Results" tab after "Signals". It SHALL show, in this order: the cards
of the week, one table of the agents, the automatic epics, the collects. The agent filter SHALL apply
to the cards and to the table of the agents. The page SHALL NOT show the cards of the week outside this tab.

#### Scenario: Order of the "Results" tab
- **WHEN** the operator opens the tab "Results" with an open automatic epic and a source collected
- **THEN** the cards come first, then a single table of the agents, then the epics, then the collects, and the tab holds no list of passes

### Requirement: Cards of the week
The "Results" tab SHALL open with five cards: "Merged", "PR to merge" (median time), "No question
asked", "First review OK" and "Problem gone". A share SHALL show its percentage and its two numbers.
"Problem gone" SHALL show the number of merges without proof. Each card SHALL show the value of the
previous week. A card without a case SHALL show "—". "Rejected" and "Stalled" SHALL follow, smaller,
the reasons of the rejections in the tooltip.

#### Scenario: Cards of an agent
- **WHEN** an agent has this week 4 merged tasks, 3 of them without a question, with times of 1, 2, 4 and 9 hours
- **THEN** the cards show "4", "3 h" and "75%" with "3 of 4"

#### Scenario: Problem gone, with the merges without proof
- **WHEN** the outcomes of the week are 3 confirmed, 1 persistent and 2 without proof
- **THEN** the card shows "75%", "3 of 4" and "2 without proof"

#### Scenario: Card without a case
- **WHEN** no first review ended this week
- **THEN** the card "First review OK" shows "—" and not "0%"

### Requirement: Comparison with the previous week
The "Results" tab SHALL compare the current week with the previous week at the same moment by default.
A toggle SHALL show the full previous week instead, on the cards and in the table. The choice SHALL
stay for the session of the browser tab.

#### Scenario: Default comparison
- **WHEN** an agent had 1 task merged last week before the same moment and 2 in the full week
- **THEN** the card "Merged" shows "1 at the same point last week"

#### Scenario: Full previous week
- **WHEN** the operator then chooses "Full last week" and reloads the page
- **THEN** the card "Merged" shows "2 last week", the row of the agent shows 2 in brackets, and the toggle keeps this choice

### Requirement: Table of the agents
The "Results" tab SHALL show one row per agent: merged tasks, problems gone and back since the start,
signals seen with the new ones and the backlog, requests to the operator (questions and to-dos),
failed passes out of all. The previous week SHALL stand in brackets for the merged tasks, the signals
and the requests. The agent with the most merged tasks SHALL come first.

#### Scenario: Row of a resident
- **WHEN** an agent has this week 4 merged tasks, 3 signals seen of which 1 new and 1 of the backlog, 5 questions, 1 to-do and 1 failed pass out of 11
- **THEN** its row shows 4 merged, 3 signals with "1 new · 1 backlog", 6 requests and "1 / 11"

#### Scenario: Row of an agent without a task
- **WHEN** an agent published passes this week and never carried a task
- **THEN** its row shows "—" for the merged tasks and for the problems gone and back

#### Scenario: Agent with nothing to show
- **WHEN** an agent has no merged task, signal, request or pass in either week
- **THEN** the table has no row for it

### Requirement: Automatic epics in the "Results" tab
The "Results" tab SHALL show the numbers of the finished automatic epics (median time, passes and
questions per merged subtask, each with its lowest and highest value, and the rejected ones), then one
row per open automatic epic: progress, last merge, who acts next, passes per merged subtask, questions.
A click on a row SHALL open the epic. The block SHALL show without an agent filter or with the filter
"skipper" only.

#### Scenario: Two epics that stopped merging
- **WHEN** two automatic epics merged for the last time 7 days ago, one with 2 PRs to read and the other with a scheduled pass
- **THEN** the first row shows "You · 2 PRs" and is marked late, and the second shows "Skipper" with the date and is not marked

#### Scenario: Epic with nobody
- **WHEN** an automatic epic in progress has every subtask merged, no event and no schedule
- **THEN** its row shows "Nobody" and "no open subtask"

#### Scenario: Filter on a resident
- **WHEN** the operator filters the page on a resident
- **THEN** the tab shows no epic

### Requirement: Skippers in one row
The table of the agents SHALL group the skippers in one row that holds their sums. A click or the
keyboard SHALL unfold one row per skipper, named by the emoji of its epic. The group SHALL be folded
by default.

#### Scenario: Unfold the skippers
- **WHEN** two skippers have 1 and 2 merged tasks this week, and the operator unfolds the group
- **THEN** the group shows 3 merged tasks, and two rows appear under it with 1 and 2

### Requirement: Passes in the "Activity & events" tab
The tab "Activity & events" SHALL list, under the events, the passes of the last 7 days, newest first,
with their agent, date, outcome and summary. The `quiet` passes SHALL stay hidden until the operator
asks for them. A summary SHALL go through `x-text`. The agent filter SHALL apply.

#### Scenario: List under the events
- **WHEN** the last 7 days hold 3 `work` passes and 8 `quiet` passes of an agent
- **THEN** the list stands under the events, shows the 3 `work` passes and a control "Show 8 quiet passes"

#### Scenario: Hostile summary in the list
- **WHEN** a pass carries the summary `<img src=x onerror=alert(1)>`
- **THEN** the list shows this text and runs nothing

### Requirement: Number in the favicon
The favicon of the page SHALL carry one number: the open questions when there is at least one, in a
red disc; otherwise the open to-dos, in a blue rounded square. Above 9 it SHALL read "9+". The counts
SHALL be those of the header, so a paused task counts for nothing.

#### Scenario: Questions and to-dos
- **WHEN** 2 questions and 1 to-do are open
- **THEN** the favicon is a red disc that reads "2"

#### Scenario: To-dos only
- **WHEN** no question is open and 1 to-do is open
- **THEN** the favicon is a blue rounded square that reads "1"

#### Scenario: More than nine
- **WHEN** 10 questions are open
- **THEN** the favicon reads "9+"

#### Scenario: Paused task
- **WHEN** the operator pauses a task that has an open question
- **THEN** the favicon counts one question less, like the header

### Requirement: Logo in the favicon
When no question and no to-do is open, the favicon SHALL be the logo of csb, a level artificial
horizon, without a number. While the server does not answer, the favicon SHALL be the same horizon,
tilted and grey, without a number, whatever the last counts.

#### Scenario: Nothing waits
- **WHEN** no question and no to-do is open
- **THEN** the favicon is the level horizon, without a number

#### Scenario: Server unreachable
- **WHEN** 1 question is open and the server stops answering
- **THEN** the favicon is the tilted grey horizon, without a number

#### Scenario: Server back
- **WHEN** the server answers again and 1 question is open
- **THEN** the favicon is a red disc that reads "1"
