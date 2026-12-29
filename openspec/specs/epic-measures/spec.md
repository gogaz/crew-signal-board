# epic-measures Specification

## Purpose

Tell what holds each open automatic epic, and what a finished one cost in time, passes and questions.

## Requirements

### Requirement: Epics measured
`/api/board` SHALL carry `epics`: one entry per open automatic epic, and the summary of the closed
automatic epics. A manual epic SHALL have no part in it. A paused epic SHALL have no entry.

#### Scenario: Manual and paused epics
- **WHEN** the board has an automatic epic in progress, a manual one in progress and an automatic one paused
- **THEN** `epics` has one entry, the one of the first epic

### Requirement: Progress and cost of an open epic
An entry SHALL give the merged subtasks, the subtasks that are not rejected, the date of the last merge
(without a merge, the creation of the epic), the passes of its skipper and the questions asked on the
epic and its subtasks.

#### Scenario: Epic under way
- **WHEN** an epic has 2 merged subtasks, 1 in progress and 1 rejected, 6 passes of its skipper and 1 question on a subtask
- **THEN** its entry gives 2 merged of 3, the date of the most recent merge, 6 passes and 1 question

### Requirement: Who acts next on an epic
An entry SHALL name who acts next, the first that applies: `you` (epic to approve, open question, open
to-do that expects a result, PR to read or to merge), `crew` (subtask in progress, or in review with
another step), `skipper` (subtask `ready`, or pending event of the skipper), `scheduled` (enabled
one-time schedule of the skipper, with its date), else `nobody`.

#### Scenario: PRs to read
- **WHEN** two subtasks have a PR to read and a third one is in progress
- **THEN** the entry says `you`, with 2 PRs

#### Scenario: PR blocked
- **WHEN** the only open subtask is in review and its PR is blocked
- **THEN** the entry says `crew`

#### Scenario: Ready subtask
- **WHEN** the only open subtask is `ready` and nothing waits for the operator
- **THEN** the entry says `skipper`

#### Scenario: Next pass scheduled
- **WHEN** every subtask is merged and the skipper has a one-time schedule on 2027-01-05
- **THEN** the entry says `scheduled` with this date

#### Scenario: Nothing in sight
- **WHEN** every subtask is merged, the epic is in progress, and the skipper has no event and no schedule
- **THEN** the entry says `nobody`

### Requirement: Summary of the finished epics
`epics` SHALL give, for the merged automatic epics since the start: their number, the median time from
the creation to the closing, the passes and the questions per merged subtask over all of them, and the
lowest and the highest value of each. It SHALL count the rejected ones apart.

#### Scenario: Three closed epics
- **WHEN** an epic took 4 days, 10 passes and 1 question for 1 merged subtask, another 8 days, 10 passes and 4 questions for 4, and a third was rejected
- **THEN** the summary gives 2 epics, 6 days (4 to 8), 4 passes (2.5 to 10) and 1 question (1 to 1) per merged subtask, and 1 rejected
