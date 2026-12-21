# pawn-report Specification

## Purpose

Bring the final answer of a pawn back to the board, so that a pawn that ends without a PR says why:
the engine reads the answer, writes it in the history of the task, and wakes the agent that decides
what comes next.

## Requirements

### Requirement: Outcome line of a pawn
The template `prompts/pawn.md` SHALL ask the pawn to end its final answer with the line
`outcome: pr <URL>`, `outcome: blocked`, `outcome: replan` or `outcome: drop`, then a line
`reason:` of 2,000 characters at most. `blocked` means that something outside the task stops the
work, `replan` that the task must change, `drop` that the task has no reason to exist. The engine
SHALL read the last line of an answer that starts with `outcome:`.

#### Scenario: Prompt of a pawn
- **WHEN** a pawn is launched
- **THEN** its prompt lists the four outcomes and still contains neither `csb` nor "board"

#### Scenario: Outcome after the report
- **WHEN** an answer has ten lines of report, then `outcome: drop`, then `reason: already fixed`
- **THEN** the engine reads the outcome `drop` and this reason

#### Scenario: Long reason
- **WHEN** a pawn ends with `outcome: replan` and a `reason:` line of 2,500 characters
- **THEN** the engine keeps the first 2,000 characters

### Requirement: Report of a local pawn
At the end of a local pawn, the engine SHALL read its final answer in the log of the run, without a
model, and record it as a report. Without an `outcome:` line, the outcome SHALL be `unknown`.

#### Scenario: Local pawn drops the task
- **WHEN** the log of a local pawn ends with an answer that starts with `outcome: drop`
- **THEN** the task carries a report with the outcome `drop`

### Requirement: Reading of a cloud pawn
The tick SHALL read the final answer of a cloud pawn while its task has no `pr_url` and its launch
has no report, at the ages of the launch listed in `pawn_report.read_at_min` (config; default 30,
90, 180, 360 and 720 minutes). It SHALL run the `report` argv of the cloud harness, without a
shell, with the session of the launch. Without a `report` argv, the tick SHALL read nothing.

#### Scenario: PR opened in time
- **WHEN** the watch links the PR of the task 40 twenty minutes after the launch of its pawn
- **THEN** the tick never runs the `report` command for this launch

#### Scenario: No PR after thirty minutes
- **WHEN** the cloud pawn of the task 40 was launched 31 minutes ago and the task 40 has no PR
- **THEN** the tick runs the `report` command once for this launch, and not again before the age of 90 minutes

#### Scenario: Tick stopped during a reading time
- **WHEN** the tick does not run between the ages of 80 and 200 minutes of a launch that was read once
- **THEN** the next tick runs one reading for this launch, not two

### Requirement: Folder of a reading
The command SHALL run in a throwaway git folder under `runs/`, whose `origin` is the address of
the repo of the task. The engine MUST NOT run it in a clone of a work repo and MUST NOT write to
such a clone. It SHALL delete the folder after the reading.

#### Scenario: Clone untouched
- **WHEN** the tick reads the report of a pawn of the repo `main`
- **THEN** no file, branch or config of the clone of `main` changes

#### Scenario: Session that pushed a branch
- **WHEN** the harness checks out the branch of the session in the folder of the reading
- **THEN** the folder is gone after the reading

### Requirement: Answer of the report command
The command SHALL print either the single line `running`, or the last message with which the
session ended a turn, which the engine SHALL record character for character. A non-zero exit code, a timeout or an empty output
SHALL be a failed reading: nothing is recorded, the outage `pawn-report` opens, and the reading
does not count. The next complete reading SHALL lift the outage.

#### Scenario: Harness not logged in
- **WHEN** the `report` command exits with code 1
- **THEN** no report is recorded, the page shows the outage `pawn-report`, and the next tick tries again

#### Scenario: Exact copy
- **WHEN** the command prints an answer of 12 lines with Markdown and a URL
- **THEN** the `report` event of the task carries these 12 lines unchanged

### Requirement: Pawn still running
An answer `running`, or an answer without an `outcome:` line, SHALL count as a pawn still at work:
nothing is recorded, and the launch waits for its next reading time. At the last reading time, the
tick SHALL record a report: outcome `silent` for `running`, outcome `unknown` with the text for an
answer without an `outcome:` line.

#### Scenario: Long pawn
- **WHEN** the readings at 30 and 90 minutes answer `running`, and the pawn opens its PR at 150 minutes
- **THEN** the watch links the PR, and no third reading runs

#### Scenario: Pawn that waits for a background command
- **WHEN** the session ended a turn with "Run 2 of 10 finished" and still works, and a reading prints this message
- **THEN** no report is recorded, the lock of the pawn stays, and the next reading time applies

#### Scenario: Silent pawn
- **WHEN** the five readings of the same launch answer `running`
- **THEN** the task carries a report with the outcome `silent`, and no pawn is launched again by the engine

### Requirement: Duration of the lock of a cloud pawn
The lock of a cloud pawn SHALL last 60 minutes more than the last reading time of
`pawn_report.read_at_min`.

#### Scenario: Default reading times
- **WHEN** a cloud pawn is launched with the default reading times
- **THEN** its lock expires 780 minutes after the launch, unless something removes it before

### Requirement: Report in the history of the task
A report SHALL add a `report` event to the task, with the outcome, the reason and the text of the
answer, cut at 4000 characters. A report SHALL remove the lock of the pawn and record a
`pawn-report` wake event for the task.

#### Scenario: No outcome line at the last reading
- **WHEN** the five readings of a launch print the same answer without an `outcome:` line
- **THEN** after the fifth reading the task carries a report with the outcome `unknown` and the text of the answer

#### Scenario: Captain woken
- **WHEN** a report is recorded for the simple task 40, and `captain` subscribes to `pawn-report`
- **THEN** `captain` has one pending wake of kind `pawn-report` for the task 40, and the lock `40` is free

### Requirement: Report is data
The text of a report MUST be shown as text by the page and the CLI, never as HTML, and MUST NOT
enter the prompt of a woken agent. An agent reads it with `csb show`.

#### Scenario: Script in a report
- **WHEN** the answer of a pawn contains `<script>alert(1)</script>`
- **THEN** the page shows these characters as text, and no script runs

### Requirement: Task without a PR goes back to proposed
A report with the outcome `blocked`, `replan` or `drop` SHALL move a `ready` or `in-progress` task
to `proposed`, with a note that gives the outcome and the reason. The outcomes `silent` and
`unknown` MUST NOT change the state. The engine MUST NOT ask a question and MUST NOT launch a pawn
again.

#### Scenario: Task already fixed
- **WHEN** the pawn of the `in-progress` task 40 answers `outcome: drop` with the reason "already fixed by another PR"
- **THEN** the task 40 is `proposed`, its last `state` event gives `drop` and this reason, and no question is open

#### Scenario: Subtask of an epic
- **WHEN** the pawn of the subtask 13 of the epic 12 answers `outcome: replan`
- **THEN** the subtask 13 is `proposed`, the tick launches no pawn on it, and `skipper-12` has a pending wake of kind `pawn-report`

### Requirement: PR named by the report
A report with `outcome: pr <URL>` whose URL is a PR of the repo of the task SHALL link this PR as
the watch does, when the task has no `pr_url`.

#### Scenario: Pawn ignored the branch suffix
- **WHEN** the pawn of the task 40 answers `outcome: pr https://github.com/acme/app/pull/123`, and the branch of this PR has no suffix
- **THEN** the task 40 is `in-review` with this PR

#### Scenario: URL outside the registry
- **WHEN** the report names a URL that is not a PR of the repo of the task
- **THEN** the `pr_url` of the task does not change, and the report keeps the outcome `pr`

### Requirement: Verdict of a pawn that opens no PR
The template `prompts/pawn.md` SHALL ask a pawn that ends without a PR to write in its `reason:`
line what it found, why it stops within its limits, and how the task should be treated: split it,
change its scope, hand it to a person, or drop it. The page SHALL show the reason in full in the
history of the task, as text, and MAY cut it on a row.

#### Scenario: Prompt names the verdict
- **WHEN** a pawn is launched
- **THEN** its prompt asks for the finding, the cause of the stop and the treatment when no PR is opened

#### Scenario: Hostile reason
- **WHEN** the reason of a report is `<img src=x onerror=alert(1)>`
- **THEN** the history shows these characters as text and no script runs
