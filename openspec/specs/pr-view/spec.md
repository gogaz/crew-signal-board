# pr-view Specification

## Purpose

Show the operator every open PR with its next step, whatever the epic of its task, and count the
PRs merged by day and by week.

## Requirements

### Requirement: Open PRs in one view
The view "PRs" SHALL show each open PR of the snapshot of the PR watch once, with or without a
task, in or out of an epic. A PR that is merged or closed SHALL leave the view at the next refresh.

#### Scenario: PR of a subtask
- **WHEN** the subtask 246 of the epic 141 carries an open PR
- **THEN** the view shows this PR

#### Scenario: PR without a task
- **WHEN** an open PR has no task on the board
- **THEN** the view shows its row, with "No linked task" in place of the task code

#### Scenario: Merged PR
- **WHEN** the watch reads that a PR is merged
- **THEN** its row leaves the view at the next refresh

### Requirement: Next step of a PR
Each open PR SHALL have one next step, the first that applies: `waiting` when an agent is expected on
it, `blocked` (a conflict, failed
checks, no check on its head commit in a repo with checks, changes requested, an unresolved thread,
or the verdict `gaps` on its head sha), `waiting`
(checks that run, or a review that runs or is due on its head sha), `read` (a draft), `merge` (any
other PR). `/api/board` SHALL carry this step and every reason that holds the PR. A repo has checks
when the snapshot of at least one of its PRs carries checks other than `none`.

#### Scenario: Green PR out of draft
- **WHEN** a PR is not a draft, its checks passed and its head sha has the verdict `ok`
- **THEN** its next step is `merge`

#### Scenario: Green draft
- **WHEN** a draft has passed checks and the verdict `ok` on its head sha
- **THEN** its next step is `read`

#### Scenario: Changes requested
- **WHEN** a person requested changes on a PR whose checks passed
- **THEN** its next step is `blocked`, with the reason "changes requested"

#### Scenario: Conflict while the checks run
- **WHEN** a PR conflicts with its base and its checks still run
- **THEN** its next step is `blocked`, and its reasons name both the conflict and the checks

#### Scenario: New commit after gaps
- **WHEN** a PR had the verdict `gaps` and received a commit whose review is due
- **THEN** its next step is `waiting`

#### Scenario: No review expected
- **WHEN** a PR with a task has no verdict and no review is due, because its repo has no review profile
- **THEN** its next step does not wait for a verdict, and its row says "no crew review"

#### Scenario: Head commit without checks
- **WHEN** no check ran on the head commit of a PR, and another PR of its repo has passed checks
- **THEN** its next step is `blocked`, and its row says "no checks on the last commit"

#### Scenario: Repo without checks
- **WHEN** no PR of a repo has a check
- **THEN** the missing checks do not hold a PR of this repo: its next step can be `merge`

### Requirement: Groups by next step
The view SHALL open with the groups "Ready to merge", "Blocked" and "Drafts to read", in this order,
each with its count and its rows, then the group "In the pipeline" with the PRs whose step is
`waiting`. Only this group SHALL be folded by default. Its line SHALL show its count and say what must
finish first: an agent, a review or the checks. Its folded state SHALL stay for the session of the
browser tab. An empty group SHALL be hidden. In a group, the PR whose head sha is the oldest SHALL
come first.

#### Scenario: PRs with nothing to do
- **WHEN** 3 PRs are blocked and 1 waits for its checks
- **THEN** the view shows the 3 rows of "Blocked", then one line "In the pipeline" with the count 1, without the row that waits

#### Scenario: Order of the groups
- **WHEN** a PR is ready to merge, a PR is blocked and a draft is to read
- **THEN** "Blocked" stands under "Ready to merge" and above "Drafts to read"

#### Scenario: No PR that waits
- **WHEN** a PR is blocked and no PR has the step `waiting`
- **THEN** the view shows no line "In the pipeline"

#### Scenario: Unfolded zone
- **WHEN** the operator unfolds "In the pipeline" and the page refreshes
- **THEN** its rows stay visible under its line

#### Scenario: Nothing to read or merge
- **WHEN** no PR has the step `merge`, `blocked` or `read`
- **THEN** the view says "No PR waits for you."

### Requirement: Row of a PR
A row SHALL show on one line, in this order: the emoji of the epic, one link with the number and the
title of the PR, the pills and the buttons, the age of the last commit, then a button with the code of the task, or "No linked
task" in place of this button and of the pill "no crew review". The link SHALL
open the PR on the forge in a new tab. The emoji SHALL carry the title of the epic as its tooltip and
open its modal; the task button SHALL open the modal of the task. Apart from the age, a row MUST NOT show a
mark for what is normal. The only action of the view that writes on the forge SHALL be "Ready for review".

#### Scenario: Task code
- **WHEN** the operator clicks `#246` on the row of a PR
- **THEN** the modal of the task 246 opens, and the view stays "PRs" when it closes

#### Scenario: Link to the forge
- **WHEN** the operator clicks the number or the title of a PR
- **THEN** the PR opens on the forge in a new tab, and the row carries no other link to it

#### Scenario: Emoji of the epic
- **WHEN** the operator clicks the emoji on the row of a PR of the epic 141
- **THEN** the modal of the epic 141 opens, and the tooltip of the emoji gives the title of this epic

#### Scenario: PR without an epic or a task
- **WHEN** a PR has no epic and no task
- **THEN** the place of the epic stays empty, the row ends with "No linked task" and has no pill
  "no crew review", and its number lines up with those of the other rows

#### Scenario: Gaps
- **WHEN** the verdict of the head sha is `gaps` with the reason "the empty export is missing"
- **THEN** the row shows "gaps: the empty export is missing"

#### Scenario: Hostile title
- **WHEN** the title of a PR is `<img src=x onerror=alert(1)>`
- **THEN** the row shows these characters as text and no script runs

### Requirement: Unblock from the row
The row of a `blocked` PR whose task offers 👊 SHALL carry this button, with the rules it has on the
row of the task. While the agent of 👊 is queued or running on this PR, its pill SHALL replace the
button. Outside 👊 and "Ready for review", no row of the view SHALL carry an action button.

#### Scenario: Request on a blocked PR
- **WHEN** the operator clicks 👊 on the row of a blocked PR
- **THEN** the request is queued, the pill "👊 queued" replaces the button, and no session starts
- **AND** the next step of the PR is `waiting`

#### Scenario: Agent already expected
- **WHEN** a pending answer already wakes the agent of 👊 for a PR with failed checks
- **THEN** its next step is `waiting`, and its row shows the pill "👊 queued" and no 👊 button

### Requirement: Groups by epic
The view SHALL carry a switch "Next step" (the default) and "Epic". "Epic" SHALL show one group per
epic with an open PR, then the group "No epic", with every row unfolded and its next step in words.
The choice SHALL stay for the session of the browser tab.

#### Scenario: PRs of an epic
- **WHEN** the operator chooses "Epic" and the epic 82 has 5 open PRs, 3 of them blocked
- **THEN** the group of the epic 82 shows the 5 rows, and 3 of them read "Blocked"

### Requirement: Count of the view
The label of the view "PRs" SHALL carry the number of PRs whose next step is `merge`, `blocked` or
`read`.

#### Scenario: PRs that wait for an agent
- **WHEN** 14 PRs are open, 8 with the step `merge` or `read`, 2 with the step `blocked` and 4 with the step `waiting`
- **THEN** the label reads "PRs (10)"

### Requirement: Filters of the view
The agent filter and the text filter of the page SHALL apply to the rows of the view. With an agent
chosen, a PR without a task MUST NOT show. The count of the label SHALL ignore both filters.

#### Scenario: Agent chosen
- **WHEN** the operator filters the page on `captain`
- **THEN** the view shows only the PRs whose task belongs to `captain`

### Requirement: Counts of merged PRs
The feed SHALL show the PRs merged today next to yesterday, and this week next to last week, in two
metric cards. No other place of the page shows them. A PR SHALL count once, on the day of its merge on the forge, in the local
time of the machine, with or without a task. A week SHALL run from Monday to Sunday. The agent
filter MUST NOT change these counts. The tooltip SHALL say what they count.

#### Scenario: Day and week
- **WHEN** 10 PRs were merged today, a Tuesday, 17 on Monday and 54 the week before
- **THEN** the cards read "Merged daily: 10 today - 17 yesterday" and "Merged weekly: 27 this week - 54 last week"

#### Scenario: Merge seen late
- **WHEN** a PR was merged at 23:50 and the watch reads it at 00:04
- **THEN** it counts for the day of 23:50

#### Scenario: Merge after midnight in local time
- **WHEN** the machine is one hour ahead of UTC and a PR was merged at 00:30 local time
- **THEN** it counts for the local day, not for the day before

#### Scenario: Monday
- **WHEN** today is Monday
- **THEN** yesterday's merges count in last week, not in this week

### Requirement: Row on a wide and on a narrow window
On a wide window a row SHALL take one line: a title or a reason of the reviewer that is too long
SHALL end with "…", and its tooltip SHALL give it in full. On a window of 700 pixels or less, the
pills and the buttons SHALL go under the title. The view MUST NOT scroll sideways.

#### Scenario: Long reason
- **WHEN** the reason of a verdict `gaps` has 180 characters on a window of 1400 pixels
- **THEN** the row takes one line, and the tooltip of the pill gives the 180 characters

#### Scenario: Narrow window
- **WHEN** the window is 390 pixels wide
- **THEN** the pills and the buttons are under the title, and the page has no horizontal scroll

### Requirement: Colors of the reasons
Each reason SHALL be a pill with its words. Red: conflict, checks failed, changes requested. Orange:
unresolved threads, gaps with the reason of the reviewer, review failed. Blue: checks running, review
running, review to come, expected agent. Gray: no crew review. The count
of a group SHALL be gray. The color MUST NOT be the only sign of a state.

#### Scenario: Two reasons
- **WHEN** a PR has changes requested and 2 unresolved threads
- **THEN** its row shows the red pill "changes requested" and the orange pill "2 unresolved threads"

#### Scenario: Counts of the folded zone
- **WHEN** 3 PRs are blocked and 1 waits
- **THEN** the line "In the pipeline" shows its count 1 in gray, and no count of the blocked PRs

### Requirement: Ready for review from the row
The row of a PR with the step `read` SHALL carry the button "Ready for review". The first click SHALL
arm it as "Confirm?" for 3 seconds; the second SHALL mark the PR as ready on the forge. The row SHALL
then read "Asked" until the watch reads that the PR is no longer a draft. The board MUST NOT write
the new state itself: the watch records it and its event.

#### Scenario: Confirmed click
- **WHEN** the operator clicks the button twice within 3 seconds
- **THEN** the command runs once for this PR, and the button reads "Asked" and is disabled

#### Scenario: One click
- **WHEN** the operator clicks once and waits for 3 seconds
- **THEN** no command runs and the button reads "Ready for review" again

#### Scenario: Watch after the click
- **WHEN** the next watch reads that the PR is no longer a draft
- **THEN** the PR moves to its new step and the wake event `pr-ready` is recorded as for a change made on the forge

#### Scenario: Command that fails
- **WHEN** the command exits with a code other than 0
- **THEN** the page shows the last line of its error, and the button is offered again

#### Scenario: Other steps
- **WHEN** a draft is blocked, or a PR is not a draft
- **THEN** its row carries no "Ready for review" button

### Requirement: Limits of the write on the forge
The server SHALL run the argv of the config key `pr_ready`, `gh pr ready {pr}` by default, in the
folder of the repo of the PR, without a shell and for 30 seconds at most. It SHALL refuse a PR that
is not an open draft of the snapshot, and SHALL take the URL from the snapshot. No CLI command, no
tick and no agent launch SHALL run this command.

#### Scenario: Unknown PR
- **WHEN** a request names a PR that is not in the snapshot
- **THEN** the server answers 404 and runs nothing

#### Scenario: PR out of draft
- **WHEN** a request names an open PR that is not a draft
- **THEN** the server answers 400 and runs nothing

#### Scenario: Request of a third-party site
- **WHEN** a request arrives without the token or with a foreign `Origin`
- **THEN** the server answers 403 and runs nothing

### Requirement: Agent expected on a PR
A row SHALL show one pill for each agent expected on its PR, with the icon of the agent and
"running" (its session holds an event of this PR or of its task, or a pawn holds the lock) or
"queued" (such an event waits). "running" SHALL win over "queued" for the same agent. The tooltip
SHALL name the agent and what holds a queued event, without a time. The scheduled pass of an agent
SHALL give no pill.

#### Scenario: Pending event
- **WHEN** an answer waits for the agent `unblocker` on a PR, held by its interval
- **THEN** the row shows "👊 queued", and its tooltip says "held: interval"

#### Scenario: Agent at work
- **WHEN** the tick gives this event to a session of `unblocker` that has not ended
- **THEN** the row shows "👊 running"

#### Scenario: End of the session
- **WHEN** this session publishes its pass
- **THEN** the pill leaves the row at the next refresh

#### Scenario: Session that ends without a pass
- **WHEN** this session ends and its agent published no pass
- **THEN** the row shows "👊 queued": the event waits again

#### Scenario: Hold that changes with the clock
- **WHEN** the active hours end while an event waits, without a write in the database
- **THEN** the next refresh of the page shows the new hold in the tooltip

#### Scenario: Scheduled pass of a skipper
- **WHEN** only a scheduled pass of the skipper of the epic 141 waits
- **THEN** the rows of the PRs of the epic 141 show no pill for this skipper

### Requirement: A PR waits for its expected agent
A PR SHALL have the step `waiting` while an agent is expected on it, running or queued, whichever the
agent, whatever holds its event and whatever the other reasons of the PR. A draft follows the same
rule. `/api/board` SHALL then add the reason `agent-expected` to the others, and the pill of the
agent SHALL say it on the row.

#### Scenario: Agent expected on a green PR
- **WHEN** an event waits for the agent `unblocker` on a green PR out of draft
- **THEN** its next step is `waiting`, and the label of the view no longer counts it
- **AND** its next step is `merge` again once no agent is expected on it

#### Scenario: Agent expected on a green draft
- **WHEN** an event waits for the agent `unblocker` on a green draft
- **THEN** its next step is `waiting`, and its row shows the pill of the agent
- **AND** its next step is `read` again once no agent is expected on it

#### Scenario: Agent expected on a PR with a problem
- **WHEN** an event waits for an agent on a PR with an unresolved thread
- **THEN** its next step is `waiting`, and its reasons name both the thread and the expected agent
- **AND** its next step is `blocked` once no agent is expected on it and the thread is still open

#### Scenario: Any agent
- **WHEN** an event waits for the agent `captain`, which is not the agent of 👊, on a PR with a conflict
- **THEN** its next step is `waiting`

### Requirement: Age of the last commit
Each row SHALL show the number of full days since the watch first read the head sha of its PR. Before
the first full day, it SHALL show the number of full hours; before the first full hour, the number of full
minutes, and "<1 min" before the first one. From 7 days, the age SHALL be an orange pill; before, gray
text. Its tooltip SHALL give the date. The age MUST NOT change the next step of the PR.

#### Scenario: PR left aside
- **WHEN** the last commit of a green PR is 9 days old
- **THEN** its row shows "9 d" as an orange pill, and its tooltip gives the date of this commit
- **AND** its next step is still `merge`

#### Scenario: Under the threshold
- **WHEN** the last commit of a PR is 6 days and 23 hours old
- **THEN** its row shows "6 d" in gray, without a pill

#### Scenario: Commit of the day
- **WHEN** the last commit of a PR is 23 hours and 30 minutes old
- **THEN** its row shows "23 h" in gray, without a pill
- **AND** it shows "1 d" once the commit is 24 hours old

#### Scenario: Commit of the hour
- **WHEN** the last commit of a PR is 59 minutes and 30 seconds old
- **THEN** its row shows "59 min" in gray, without a pill
- **AND** it shows "1 h" once the commit is 60 minutes old

#### Scenario: New commit on an old PR
- **WHEN** a PR whose row shows "9 d" receives a commit
- **THEN** its row shows its age in minutes after the next watch

#### Scenario: Unknown date
- **WHEN** the snapshot of a PR has no date for its head sha
- **THEN** its row shows no age

#### Scenario: Age on a narrow window
- **WHEN** the window is 390 pixels wide
- **THEN** the age stays on the line of the title, and the page has no horizontal scroll
