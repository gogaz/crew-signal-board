# week-measures Specification

## Purpose

Measure what the crew delivers in the current ISO week against the previous one, per agent: tasks
merged, speed, attention asked, quality of the PRs and problems solved.

## Requirements

### Requirement: Windows of the week
`/api/board` SHALL carry `week`. Each measure of an agent SHALL hold three values, in this order: the
current ISO week (UTC) up to now, the previous week up to the same moment, the full previous week.
A measure of signals, known by day only, SHALL count the day of the same moment whole.

#### Scenario: Same moment of the previous week
- **WHEN** it is Wednesday 12:00 and an agent has tasks merged this Tuesday, last Wednesday at 11:00 and last Wednesday at 13:00
- **THEN** its merged tasks are 1, 1 and 2

### Requirement: Agent of a measure
A measure of tasks SHALL go to the agent of the task, and to `skipper-<epic>` for a subtask. An epic
SHALL NOT count as a task. A resident SHALL have one entry for its id and its routine. An agent that
never carried a task SHALL be marked so.

#### Scenario: Epic and subtask of the week
- **WHEN** the epic 1 and its subtask 2 are merged this week
- **THEN** `skipper-1` has 1 merged task and no other agent has one

#### Scenario: Agent without a task
- **WHEN** the `auditor` published passes and never carried a task
- **THEN** its entry says that it has no task

### Requirement: Time from the PR to the merge
For each merged task, `week` SHALL give the time between its first move to `in-review` and its merge. A
task that never was `in-review` SHALL be left out.

#### Scenario: Two merges
- **WHEN** a task goes to `in-review` at 08:00 and is merged at 10:00, and another is merged without `in-review`
- **THEN** the agent has 2 merged tasks and one time, of 120 minutes

### Requirement: Merged without a question
`week` SHALL count the merged tasks that asked the operator no question, neither on the task nor on
its PR.

#### Scenario: Question on the PR
- **WHEN** three tasks are merged, one had a question on the task and another a question on its PR
- **THEN** 1 of the 3 counts as merged without a question

### Requirement: First review of a PR
`week` SHALL count the PRs whose first review with a verdict `ok` or `gaps` ended in the window, and
those where it was `ok`. A `failed` review SHALL NOT count. The later reviews of a PR SHALL NOT count.

#### Scenario: Gaps, then ok
- **WHEN** a PR gets `gaps` then `ok`, and another gets `failed` then `ok`
- **THEN** 2 PRs have a first review and 1 of them passed

### Requirement: Problems gone after a merge
`week` SHALL count the outcomes `confirmed`, `persistent` and `no-proof` by the date of the outcome. It
SHALL also give, for each agent, the last outcome of its tasks since the start: gone (`confirmed`) and
back (`persistent`).

#### Scenario: Outcomes of the week and since the start
- **WHEN** an agent has one `confirmed` and one `no-proof` dated this week, and one `persistent` dated a month ago
- **THEN** its week holds 1 confirmed, 0 persistent and 1 without proof, and since the start it has 1 gone and 1 back

### Requirement: Signals seen by an agent
`week` SHALL count the distinct signals that an agent saw in each window, whatever their first day.
For the current week it SHALL also give those first seen this week and those of the backlog.

#### Scenario: Old, new and backlog
- **WHEN** an agent saw this week a signal known for a month on two days, a new one, and one of the backlog known for a month
- **THEN** it has 3 signals seen, 1 new and 1 of the backlog

### Requirement: Requests and failed passes
`week` SHALL count, per author, the questions asked and the to-dos created, and per agent the passes
with an outcome and the `failed` ones.

#### Scenario: Pass still running
- **WHEN** an agent has this week a `work` pass, a `failed` pass and a pass without an outcome, and asked 2 questions and left 1 to-do
- **THEN** it has 2 passes of which 1 failed, 2 questions and 1 to-do

### Requirement: Rejected and stalled tasks
`week` SHALL count the tasks moved to `ignored`, with their reasons for the current week, and the tasks
`ready`, `in-progress` or `in-review` without an event for 3 days at the end of each window.

#### Scenario: Reason of a rejection
- **WHEN** a task is rejected this week with the reason `duplicate`
- **THEN** its agent has 1 rejected task and the reason `duplicate` counts 1

#### Scenario: Task moved since
- **WHEN** a task was `ready` without an event all the previous week and moves to `in-progress` today
- **THEN** it counts as stalled at the end of the previous week and not now
