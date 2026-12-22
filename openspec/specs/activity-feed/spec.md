# activity-feed Specification

## Purpose
Show on the page what each agent did in its last pass, by merging the runs of the desktop app and the
passes published by `csb pass`.

## Requirements

### Requirement: One pass per session
`csb pass` SHALL insert a pass, or update the pass of the same session and keep the date of the first
submission. The session SHALL come from `CLAUDE_CODE_HOST_SESSION_ID`, otherwise `CSB_SESSION`,
otherwise `CLAUDE_CODE_SESSION_ID`. An update SHALL replace the outcome of the pass, and a `--quiet`
update without a summary SHALL NOT replace a `work` pass of the same session.

#### Scenario: Two publications from one session
- **WHEN** an agent publishes twice in the same session
- **THEN** the feed shows one line, with the latest summary and the date of the first submission

#### Scenario: Quiet after work
- **WHEN** an agent publishes `--summary "2 pawns launched"`, then `--quiet` in the same session
- **THEN** the pass keeps the outcome `work` and its summary

### Requirement: Merging the sources
The page SHALL merge the runs of the routines of the residents of the registry, read from the desktop app
(read-only), with the published passes. A session seen on both sides SHALL make one line, with the
published summary.

#### Scenario: Run and pass of the same session
- **WHEN** a run of the app and a published pass carry the same session
- **THEN** the feed shows one line with the published summary

### Requirement: Presentation
The feed SHALL show one row per agent that published a pass in the last 7 days, the most recent
first, with the date of its last pass, the summary of its last `work` pass and the number of
`quiet` passes since. The skipper of a closed epic SHALL have no row. The feed SHALL NOT carry an accordion of earlier passes. If the format of the
desktop app changes, the agents banner SHALL disappear without breaking the rest.

#### Scenario: Unknown format
- **WHEN** `scheduled-tasks.json` has an unreadable format
- **THEN** the page displays without the agents banner

#### Scenario: Skipper of a closed epic
- **WHEN** `skipper-12` published a pass yesterday and the epic 12 is `merged` or `ignored`
- **THEN** the feed shows no row for `skipper-12`, and the "Results" tab still lists its passes

#### Scenario: Quiet passes after a work pass
- **WHEN** `captain` published a `work` pass at 13:50 and 8 `quiet` passes since, the last at 18:32
- **THEN** its row shows 18:32, the summary of 13:50, and "8 quiet since"

#### Scenario: Agent with quiet passes only
- **WHEN** an agent published only `quiet` passes in the last 7 days
- **THEN** its row shows the date of the last one and "no work pass in 7 days" in place of a summary

### Requirement: Date of the last pass
`csb last-pass <agent>` SHALL print the date of the most recent `work` or `quiet` pass published by
this agent, outside the current session. A `failed` or `silent` pass SHALL NOT count. It SHALL exit with code 1
when the agent has no such pass, and with code 2 for a name that `csb events --since-last` refuses.
`--json` SHALL add the summary, the session and the outcome.

#### Scenario: Cursor of a sense
- **WHEN** the agent `reviewer` published passes at 08:30 on two days and runs `csb last-pass reviewer` in a new session
- **THEN** csb prints the date of the most recent of these passes

#### Scenario: Current session ignored
- **WHEN** an agent publishes a pass, then runs `csb last-pass` for itself in the same session
- **THEN** csb prints the date of its previous pass, not the one of the current session

#### Scenario: Never published
- **WHEN** an agent runs `csb last-pass` for a resident that never published a pass
- **THEN** csb exits with code 1

#### Scenario: Quiet pass moves the cursor
- **WHEN** `reviewer` published a `work` pass at 09:00 and a `quiet` pass at 10:00, and runs `csb last-pass reviewer` in a new session
- **THEN** csb prints the date of the 10:00 pass

#### Scenario: Failed pass does not move the cursor
- **WHEN** `reviewer` published a `work` pass at 09:00 and its 10:00 session ended without a pass
- **THEN** `csb last-pass reviewer` prints the date of the 09:00 pass

### Requirement: Outcome of a pass
A pass SHALL carry one outcome among `work`, `quiet`, `silent` and `failed`, or none while its session has
published nothing yet. `csb pass <agent> --summary "…"` SHALL publish a `work` pass.
`csb pass <agent> --quiet` SHALL publish a `quiet` pass and SHALL NOT need a summary. `--quiet` with
`--summary` SHALL keep the summary. A call with neither SHALL exit with code 2.

#### Scenario: Pass with work
- **WHEN** the agent `reviewer` runs `csb pass reviewer --summary "1 PR reviewed: 3/5"`
- **THEN** the pass of its session has the outcome `work` and this summary

#### Scenario: Pass with nothing to do
- **WHEN** the agent `reviewer` runs `csb pass reviewer --quiet`
- **THEN** the pass of its session has the outcome `quiet`

#### Scenario: Neither summary nor quiet
- **WHEN** an agent runs `csb pass reviewer` with no other option
- **THEN** csb exits with code 2 and names `--summary` and `--quiet`

#### Scenario: Work after quiet in one session
- **WHEN** an agent publishes `--quiet`, then `--summary "1 question asked"` in the same session
- **THEN** the feed holds one pass for this session, with the outcome `work`

### Requirement: Session that ends without a pass
When a session launched by the engine ends and its agent published no pass, the engine SHALL give
the pass of this session the outcome `silent` for the exit code 0 and `failed` for another exit
code, with a summary that carries the exit code. A launch that fails SHALL give the outcome `failed`
and the error of the launch.

#### Scenario: Agent forgets to publish
- **WHEN** a session woken by the tick ends with exit code 0 and its agent ran no `csb pass`
- **THEN** its pass has the outcome `silent` and the summary says that no pass was published

#### Scenario: Session that crashes
- **WHEN** a session woken by the tick ends with exit code 1 and its agent ran no `csb pass`
- **THEN** its pass has the outcome `failed` and the summary names the exit code 1

#### Scenario: Agent published before the end
- **WHEN** a session ends with exit code 1 after its agent ran `csb pass … --quiet`
- **THEN** its pass keeps the outcome `quiet`

### Requirement: Attention flag removed
A pass SHALL NOT carry an attention flag. `csb pass --attention` SHALL be refused with code 2 as
an unknown option and SHALL publish nothing. The page SHALL NOT show a "your turn" pill on a pass.

#### Scenario: Old skill
- **WHEN** an agent runs `csb pass captain-pass --summary "1 decision waiting" --attention`
- **THEN** csb exits with code 2 and no pass is published

### Requirement: Daily counts served to the page
`/api/board` SHALL carry `activity`: for each of the last 14 UTC days, the tasks created, merged
and rejected, and for each agent the passes by outcome; the open tasks by state; the signals seen
today and those first seen today; for the current and the previous ISO week, per agent, the passes,
the tasks created, the questions asked and the to-dos created. An epic SHALL NOT count as a task; a
subtask SHALL.

#### Scenario: Epic and subtask
- **WHEN** an epic and two of its subtasks are created today, and one task without a parent is merged today
- **THEN** `activity` counts 2 tasks created and 1 task merged for today

#### Scenario: Skippers
- **WHEN** `skipper-12` publishes 3 passes today, 1 of them quiet
- **THEN** `activity` gives 2 `work` and 1 `quiet` passes today for `skipper-12`

### Requirement: Metric cards of the feed
The feed SHALL open with five cards: tasks created today, open tasks with the count of `proposed`
and `in-review`, signals seen today with the count of new ones, "Merged daily" (PRs merged today,
then yesterday) and "Merged weekly" (this week, then last week). The first
card SHALL show one vertical bar per day for the last 14 days, the bar of today marked. The
numbers SHALL follow the agent filter when one is set, except the merged PRs.

#### Scenario: Cards of a day
- **WHEN** 10 tasks were created today, 30 tasks are open, and 100 signals were seen of which 20 are new
- **THEN** the cards show 10, 30 and 100, the card of the signals with "20 new"

#### Scenario: Day without activity
- **WHEN** no task was created on one of the 14 days
- **THEN** the bar of this day has no height and the 13 others keep their place

### Requirement: Counts and failure on an agent row
A row of the feed SHALL show the number of passes of its agent today and one vertical bar per day
for the last 7 days. A row whose last pass is `failed` SHALL show a "failed" pill. A row whose last
pass is `silent` SHALL show a muted mark with the tooltip "no pass published", and no pill.

#### Scenario: Passes of the week
- **WHEN** `reviewer` published 24 passes today and 9 the day before
- **THEN** its row shows "24 today" and the bar of today is the tallest

#### Scenario: Failed session
- **WHEN** the last session of `reviewer` ended without a pass
- **THEN** the row of `reviewer` shows the "failed" pill and keeps the summary of its last `work` pass

#### Scenario: Silent session
- **WHEN** the last session of `reviewer` ended with exit code 0 without a pass
- **THEN** the row of `reviewer` shows the muted mark, no pill, and keeps the summary of its last `work` pass

### Requirement: Place of the feed
The feed SHALL be in the "Activity & events" tab of the view "Agents", with its "Launch" row and its cards. The
other views MUST NOT show it: the crew line of the header stands for it there.

#### Scenario: View "Tasks"
- **WHEN** the view "Tasks" is active
- **THEN** the page shows the crew line and no row of the feed
