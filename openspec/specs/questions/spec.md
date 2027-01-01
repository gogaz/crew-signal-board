# questions Specification

## Purpose
Let the agents ask the operator for a decision, with three options at most, and keep the answer as a
decision traced in the task.

## Requirements

### Requirement: Shape of a question
A question SHALL have a one-line text of 500 characters at most, from 0 to 3 options of 120
characters at most, an optional recommended option, an optional detail, and a task, an http(s)
`ref_url` or a signal.

#### Scenario: Four options
- **WHEN** an agent asks a question with four options
- **THEN** csb refuses with code 2

#### Scenario: Long question
- **WHEN** an agent asks a question of 480 characters with an option of 110 characters
- **THEN** csb records it, and the page shows the full text on several lines of the card

#### Scenario: Too long
- **WHEN** an agent asks a question of 501 characters
- **THEN** csb refuses with code 2 and the message gives the limit of 500

#### Scenario: Nothing to attach to
- **WHEN** an agent asks a question without a task, without `--ref` and without `--signal`
- **THEN** csb refuses with code 2, and the message names the three

### Requirement: Attachment by PR URL
A `--ref` equal to the `pr_url` of a task SHALL attach the question to this task, the most recently
updated one.

#### Scenario: Question about a tracked PR
- **WHEN** an agent asks a question with `--ref` equal to the PR of a task
- **THEN** the question carries the id of this task

### Requirement: No open duplicate
A question SHALL be refused (code 3) if the same author has an open question with the same text on the
same task, or, without a task, on the same URL and the same signal.

#### Scenario: Question asked again
- **WHEN** an agent asks again a question that is still open
- **THEN** csb exits with code 3

#### Scenario: Question asked again on a signal
- **WHEN** an agent asks again, on the same signal, a question that is still open
- **THEN** csb exits with code 3 and prints the id of the open question

#### Scenario: Other questions on the same signal
- **WHEN** the same agent asks another question on the signal, and another agent asks the first one
- **THEN** csb records both

### Requirement: Cycle and trace
A question SHALL go from `open` to `answered` and then `handled`, or from `open` to `withdrawn`. The
answer SHALL add an `answer` event to the task, the withdrawal a `question` event. The questions SHALL
enter the backup.

#### Scenario: Answer from the page
- **WHEN** the operator answers with option 2 in the page
- **THEN** the question goes to `answered`, author `board`, and the task carries the event `answer`

### Requirement: An answer launches nothing
An answer to a question MUST NOT launch an agent in the write of the answer. It SHALL record an
`answer` wake event for the author of the question (spec `wake-events`): the next tick starts the
pass of this author. An answer by an option whose text starts with
`✅ Approve`, to a question of author `skipper-<id>` asked on the epic `<id>` in preparation, SHALL
move this epic to `ready` if the author of the answer is allowed to approve its plan.

#### Scenario: Answer to the skipper
- **WHEN** the operator answers "Yes" to a question of author `skipper-12`
- **THEN** the answer launches no skipper, `skipper-12` has a pending wake of kind `answer`, and the next tick launches its pass

#### Scenario: Plan approved by the answer
- **WHEN** the operator chooses "✅ Approve the plan" for a question of `skipper-12` on the `proposed` epic 12
- **THEN** the epic 12 goes to `ready`, and the same option asked by `unblocker` changes nothing

#### Scenario: No tick
- **WHEN** the tick timer is not enabled and the operator answers a question
- **THEN** no agent starts; the next pass of the author reads the answer, as before

### Requirement: Question that names a to-do
`csb ask --todo <id>` SHALL attach an open to-do to the question. An unknown to-do SHALL exit with
code 1, a to-do that is not open with code 2. The card of the question SHALL show a button that
opens the to-do.

#### Scenario: Message ready for a decision
- **WHEN** the skipper adds the to-do 12 (message to send) then asks a question with `--todo 12`
- **THEN** the card of the question shows "📨 Open the to-do", and a click shows the message with its Copy button

### Requirement: Detail of a question
`csb ask --detail <text>` SHALL attach a detail of 2000 characters at most to the question. The
detail SHALL keep its line breaks and SHALL accept `@file` and `@-`. A longer detail SHALL exit with
code 2 and the message SHALL give the limit. `csb questions --json` and `/api/board` SHALL carry the
detail. A detail SHALL NOT take part in the duplicate check.

#### Scenario: Question with a detail
- **WHEN** an agent asks a question of 120 characters with `--detail @context.md`, a file of 1500 characters on six lines
- **THEN** csb records the question, and `csb questions --json` returns the detail with its six lines

#### Scenario: Detail too long
- **WHEN** an agent asks a question with a detail of 2001 characters
- **THEN** csb refuses with code 2 and the message gives the limit of 2000

#### Scenario: Same question, new detail
- **WHEN** an agent asks again an open question with the same text and another detail
- **THEN** csb exits with code 3

### Requirement: Card of a question with a detail
A question without a detail SHALL be shown in full on its card, with its options and the free
answer. A question with a detail SHALL show its line and a "Details" control on its card; the
control SHALL open a modal with the line, the detail, the link of the task or of the PR, the
options, the free answer and the button of the linked to-do. The detail SHALL be shown as data and
MUST NOT run as HTML. An answer given in the modal SHALL close it.

#### Scenario: Short question
- **WHEN** an agent asks a question of 300 characters without a detail
- **THEN** its card shows the 300 characters and the option buttons, and no "Details" control

#### Scenario: Question with a detail
- **WHEN** an agent asks a question with a detail, and the operator clicks "Details"
- **THEN** a modal shows the detail and the option buttons, and a click on option 2 records the answer and closes the modal

#### Scenario: Free answer in the modal
- **WHEN** the operator types a text in the free answer of the modal and sends it
- **THEN** the question goes to `answered` with this text

#### Scenario: Hostile detail
- **WHEN** the detail of a question is `<img src=x onerror=alert(1)>`
- **THEN** the modal shows this text and runs nothing

### Requirement: Question ends with its PR
When the watch reads as merged or closed the PR that an open question names by its `ref_url`, the
engine SHALL withdraw the question, with the author `timer`, and SHALL write the reason in the
`question` event of its task when it has one. A question that names no PR SHALL NOT be withdrawn.

#### Scenario: PR merged with an open question
- **WHEN** the question 7 is open with the `ref_url` of the PR 123, and the watch reads the PR 123 as merged
- **THEN** the question 7 is `withdrawn`, and "Decisions to make" no longer shows it

#### Scenario: Question on a task without a PR reference
- **WHEN** the question 8 is open on the epic 12 without a `ref_url`, and the PR of a subtask of the epic is merged
- **THEN** the question 8 stays `open`

#### Scenario: Question already answered
- **WHEN** the question 9 is `answered` and its PR is merged
- **THEN** the question 9 stays `answered`

### Requirement: New commit wakes the author of a question
When the watch records `pr-pushed` for a PR that an open question names by its `ref_url`, the
engine SHALL record a `pr-pushed` wake for the author of the question, when this author is a
resident or the skipper of an open epic. No subscription SHALL be needed. The question SHALL stay
open.

#### Scenario: New head sha under a question
- **WHEN** `reviewer` has the open question 7 on the PR 123, has no `wake_on`, and the head sha of the PR 123 changes
- **THEN** `csb wakes` lists one pending wake of kind `pr-pushed` for `reviewer`, and the question 7 is still `open`

#### Scenario: Author already subscribed
- **WHEN** `reviewer` subscribes to `pr-pushed` and has an open question on the PR 123, and the PR 123 receives a commit
- **THEN** `reviewer` has one pending wake for this event, not two

### Requirement: No question from the skipper of a manual epic
`csb ask` signed `skipper-<id>` SHALL be refused with code 2 when the question goes to the manual
epic `<id>`, to one of its subtasks, or to the PR URL of one of its subtasks (`--ref`). The refusal
SHALL write nothing, and its message SHALL carry the sentence "ask the operator directly in the
interactive session". Another author, and the skipper of an automatic epic, SHALL ask as before.
The open questions of the epic SHALL stay.

#### Scenario: Question on the epic
- **WHEN** `skipper-12` runs `csb ask 12 --question "Split?"` on the manual epic 12
- **THEN** csb refuses with code 2, says "ask the operator directly in the interactive session", and no question is created

#### Scenario: Question on the PR of a subtask
- **WHEN** `skipper-12` runs `csb ask --ref <PR of the subtask 13> --question "Split?"`, and the epic 12 is manual
- **THEN** csb refuses with code 2

#### Scenario: Another author
- **WHEN** `unblocker` runs `csb ask 12 --question "Split?"` on the manual epic 12
- **THEN** the question is created

#### Scenario: Automatic epic
- **WHEN** `skipper-20` runs `csb ask 20 --question "Split?"` on the automatic epic 20
- **THEN** the question is created

### Requirement: Question on a task of an epic
A question that names an epic or one of its subtasks as its task SHALL be reserved for the operator
and the skipper of this epic; another author SHALL receive code 2. A question without a task, with
a `--ref` equal to the PR of a subtask, SHALL be accepted from any author and SHALL be attached to
this subtask.

#### Scenario: Question by the id of a subtask
- **WHEN** `unblocker` runs `csb ask 13 --question "Merge?"` on the subtask 13 of the epic 12
- **THEN** csb refuses with code 2, and the message names `--ref` and the PR of the subtask 13

#### Scenario: Question by the PR of a subtask
- **WHEN** `unblocker` runs `csb ask --ref <PR URL of the subtask 13> --question "Merge?"`
- **THEN** the question is open and carries the id of the subtask 13

#### Scenario: Skipper asks on its epic
- **WHEN** `skipper-12` runs `csb ask 12 --question "Approve the plan?" --option "✅ Approve the plan"`
- **THEN** the question is open on the epic 12

### Requirement: Question about a signal
`csb ask --signal <key>` SHALL attach the question to a signal, by its fingerprint, or to a family, by
its key. Every author allowed to ask SHALL be allowed to use it. It SHALL be accepted without a task
and without `--ref`, and with either of them. An unknown key SHALL exit with code 1 and write nothing.

#### Scenario: Signal without a URL
- **WHEN** `lookout` runs `csb ask --signal tool:x --question "Keep it?"` on a signal that has no task and no link
- **THEN** the question is open, its `signal` is `tool:x`, and its `task_id` and its `ref` are `null`

#### Scenario: Family
- **WHEN** an agent asks a question with `--signal` and the key of a family
- **THEN** the question carries the key of the family

#### Scenario: Unknown signal
- **WHEN** an agent asks a question with `--signal nothing:here`
- **THEN** csb exits with code 1 and no question is created

#### Scenario: Signal and task
- **WHEN** an agent asks a question on the task 1 with `--signal tool:x`
- **THEN** the question carries the task 1 and the signal `tool:x`

### Requirement: Questions in the read of a signal
`csb signal show <key>` SHALL list the questions attached to this signal or family, whatever their
state, with the answer of each. `--json` SHALL give them in the field `questions`.
`csb questions --json` SHALL give the key in the field `signal`, `null` without one.

#### Scenario: Answer read from the signal
- **WHEN** the operator answers "Drop it" to a question attached to the signal `tool:x`, and an agent runs `csb signal show tool:x`
- **THEN** the output shows the question and the answer "Drop it"

### Requirement: Card of a question about a signal
The text of a question with a signal, without a task and without a URL, SHALL open this signal in the
tab "Signals". When the page does not list the signal, the text SHALL show without a link. The dialog
of a question with a detail SHALL show the key of its signal. The key SHALL be shown as text.

#### Scenario: Click on the question
- **WHEN** the operator clicks the text of a question attached to the signal `sentry:FF1`
- **THEN** the tab "Signals" opens on the row of `sentry:FF1`

#### Scenario: Signal that the page does not list
- **WHEN** a question is attached to a signal last seen 30 days ago
- **THEN** its card shows the text and its options, and the text opens nothing

#### Scenario: Dialog with a signal
- **WHEN** the operator clicks "Details" on a question attached to a signal
- **THEN** the dialog shows the key of the signal
