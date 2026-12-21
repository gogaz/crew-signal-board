# outcome Specification

## Purpose

Measure the effect of a merged task on the signal that it tracks, record when the signal persists,
and sum up the week in a text to send as it is.

## Requirements

### Requirement: Merge day and linked signals
`csb outcome` SHALL track each `merged` task. The merge day M SHALL be the UTC day of the last `state`
event to `merged` (without it: the creation). The linked signals SHALL follow the rule of the
registry: `task_id` of the signal, otherwise the same fingerprint, otherwise a family key equal to the
fingerprint of the task.

#### Scenario: Family task
- **WHEN** the fingerprint of a merged task is a family key and a member of the family is seen again after the grace period
- **THEN** its outcome is `persistent`

### Requirement: Outcome rule
With G = `outcome.grace_days` (2) and C = `outcome.calm_days` (7) of `config.json`, the outcome SHALL
be `persistent` when a linked signal is seen on a day after M + G; `confirmed` when today is after
M + G + C without a linked signal seen after M + G; `no-proof` when today is after M + G + C without
a linked signal; otherwise pending, without a write.

#### Scenario: Confirmed
- **WHEN** a task merged on 2026-11-02 has a signal seen only on 2026-11-03, and `csb outcome` runs on 2026-11-12
- **THEN** its outcome is `confirmed`

#### Scenario: Pending
- **WHEN** the same pass takes place on 2026-11-11
- **THEN** the task is `pending` in the output and no `outcomes` row is written

#### Scenario: No proof
- **WHEN** a task merged on 2026-11-02 has no linked signal, and the pass takes place on 2026-11-12
- **THEN** its outcome is `no-proof`

### Requirement: Idempotence
A second pass SHALL write only the outcomes that change: one `outcomes` row per
`(task_id, merged_at)`. A `confirmed` SHALL become `persistent` when the signal comes back later.

#### Scenario: Second pass
- **WHEN** `csb outcome` runs twice on the same day
- **THEN** the second pass changes no row

#### Scenario: Signal back
- **WHEN** a `confirmed` signal is seen again after the window
- **THEN** the same row changes to `persistent`

### Requirement: Summary per agent
`/api/board` SHALL carry `results`: the rule, and for each agent of tasks the proposed tasks, the
accepted tasks (that passed once through `ready`, `in-progress`, `in-review` or `merged`), the merged
tasks, the median delay from creation to merge in days, the confirmed, persistent, no-proof and
pending tasks, and the refusals by reason (`no-reason` without a reason).

#### Scenario: Refusals by reason
- **WHEN** a task of the agent is rejected with the reason `duplicate`
- **THEN** `results` counts one refusal and `reasons.duplicate` is 1 for this agent

### Requirement: Summary of the week
`csb report` SHALL write in Markdown on standard output the summary of the current ISO week (Monday
to today, UTC days), or from `--since <day>` to today: merged PRs (title linked to the PR), confirmed
and unconfirmed effect of the period, signals whose last count of the period is lower than the first,
proposals refused by reason. The text SHALL be in English and name no agent and no board term.
`--json` SHALL return the same data.

#### Scenario: Week on a test database
- **WHEN** two tasks are merged on 2026-11-23 and 2026-11-24, and `csb report --week` runs on 2026-11-26
- **THEN** the text starts with "# Summary from 23 November 2026 to 26 November 2026" and lists the two PRs

### Requirement: Loop with the collect
The collect service SHALL run `csb outcome` after `csb collect --all`, even when the collect exits
with an error.

#### Scenario: Failed collect
- **WHEN** `csb collect --all` exits with code 2
- **THEN** `csb outcome` still runs and the service keeps the failure of the collect

### Requirement: Persistent outcome without a question
A new `persistent` SHALL write one `outcome` event on the task and MUST NOT ask a question. The
task SHALL stay `merged`. The following passes MUST NOT write the event again for this merge.

#### Scenario: Signal back after a merge
- **WHEN** a task becomes `persistent`, then `csb outcome` runs twice more
- **THEN** the task is `merged`, carries a single `outcome` event, and no question of the `auditor` exists

#### Scenario: Question from before the upgrade
- **WHEN** an open `auditor` question with the options `Reopen` and `Ignore` exists, and `csb outcome` runs after the upgrade
- **THEN** the question is closed and its task keeps its state
