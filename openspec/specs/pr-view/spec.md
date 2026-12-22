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
- **THEN** the view shows its row, without a task code

#### Scenario: Merged PR
- **WHEN** the watch reads that a PR is merged
- **THEN** its row leaves the view at the next refresh

### Requirement: Next step of a PR
Each open PR SHALL have one next step, the first that applies: `blocked` (a conflict, failed
checks, changes requested, an unresolved thread, or the verdict `gaps` on its head sha), `waiting`
(checks that run, or a review that runs or is due on its head sha), `read` (a draft), `merge` (any
other PR). `/api/board` SHALL carry this step and every reason that holds the PR.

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
- **WHEN** a PR has no verdict and no review is due, because its repo has no review profile
- **THEN** its next step does not wait for a verdict, and its row says "not reviewed"

### Requirement: Groups by next step
The view SHALL open with the groups "Ready to merge" and "Drafts to read", in this order, each with
its count, then a zone "Not your turn" that holds "Blocked" and "Waiting". This zone SHALL be
folded by default, with its counts on its line. Its folded state SHALL stay for the session of the
browser tab. An empty group SHALL be hidden. In a group, the PR whose head sha is the oldest SHALL
come first.

#### Scenario: PRs with nothing to do
- **WHEN** 3 PRs are blocked and 1 waits for its checks
- **THEN** the view shows one line "Not your turn" with "3 blocked" and "1 waiting", and none of their rows

#### Scenario: Unfolded zone
- **WHEN** the operator unfolds "Not your turn" and the page refreshes
- **THEN** the rows of "Blocked" and "Waiting" stay visible

#### Scenario: Nothing to read or merge
- **WHEN** no PR has the step `merge` or `read`
- **THEN** the view says "No PR waits for you."

### Requirement: Row of a PR
A row SHALL show the title of the PR, then under it the code of its task, its epic (emoji and
title) and its reasons in words, and a link to the PR on the forge. The task code SHALL open the
modal of the task. A row MUST NOT show a mark for what is normal. The view MUST NOT offer an action
that writes on the forge.

#### Scenario: Task code
- **WHEN** the operator clicks `#246` on the row of a PR
- **THEN** the modal of the task 246 opens, and the view stays "PRs" when it closes

#### Scenario: Gaps
- **WHEN** the verdict of the head sha is `gaps` with the reason "the empty export is missing"
- **THEN** the row shows "gaps: the empty export is missing"

#### Scenario: Hostile title
- **WHEN** the title of a PR is `<img src=x onerror=alert(1)>`
- **THEN** the row shows these characters as text and no script runs

### Requirement: Unblock from the row
The row of a `blocked` PR whose task offers 👊 SHALL carry this button, with the rules and the
queued state it has on the row of the task. No other row of the view SHALL carry an action button.

#### Scenario: Request on a blocked PR
- **WHEN** the operator clicks 👊 on the row of a blocked PR
- **THEN** the request is queued, the button is disabled with `data-queued`, and no session starts

### Requirement: Groups by epic
The view SHALL carry a switch "Next step" (the default) and "Epic". "Epic" SHALL show one group per
epic with an open PR, then the group "No epic", with every row unfolded and its next step in words.
The choice SHALL stay for the session of the browser tab.

#### Scenario: PRs of an epic
- **WHEN** the operator chooses "Epic" and the epic 82 has 5 open PRs, 3 of them blocked
- **THEN** the group of the epic 82 shows the 5 rows, and 3 of them read "Blocked"

### Requirement: Count of the view
The label of the view "PRs" SHALL carry the number of PRs whose next step is `merge` or `read`.

#### Scenario: PRs that wait for an agent
- **WHEN** 14 PRs are open, 10 with the step `merge` or `read` and 4 with another step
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
