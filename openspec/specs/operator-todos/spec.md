# operator-todos Specification

## Purpose

Give an action that only the operator can do (a text to send, a command to run outside the board) a
fixed place, visible until the operator marks it done, with its result traced in the task.

## Requirements

### Requirement: Shape of a to-do
A to-do SHALL have a kind `send` or `do`, a one-line title of 160 characters at most, a body of
8,000 characters at most, an optional target of 160 characters at most, a flag "expects a result",
an author, and a task, an http(s) URL, or neither with `--no-task`. A `--ref` equal to the `pr_url`
of a task SHALL attach the to-do to this task. Another kind, an empty title or body, a text over its
limit, or a wrong attachment SHALL exit with code 2.

#### Scenario: Text to send
- **WHEN** the skipper runs `csb todo add 92 --kind send --title "Review request for PR 17" --to "#reviews" --body @msg.md`
- **THEN** csb prints the id of an open to-do attached to the task 92

#### Scenario: To-do on no task
- **WHEN** the operator's script runs `csb todo add --no-task --kind do --title "Clean the worktree" --body "git status"`
- **THEN** csb prints the id of an open to-do with no task and no URL, shown in the zone "To do"
  without a task link, and `csb todo list --json` gives it a `task_id` of `null`

#### Scenario: Wrong attachment
- **WHEN** an agent adds a to-do with neither a task nor `--ref` nor `--no-task`, or with `--no-task` and a task or `--ref`
- **THEN** csb exits with code 2 and writes nothing; the first message names `--no-task`

#### Scenario: Unknown kind
- **WHEN** an agent adds a to-do of kind `review`
- **THEN** csb exits with code 2, writes nothing, and lists `send` and `do`

### Requirement: No open duplicate to-do
A to-do SHALL be refused with code 3 when the same author has an open to-do with the same title on
the same task, or on the same URL without a task.

#### Scenario: Added twice
- **WHEN** the skipper adds the same to-do twice in two passes
- **THEN** the second command exits with code 3 and the board holds one open to-do

### Requirement: Cycle of a to-do
A to-do SHALL go from `open` to `done` or `dropped`. Only the operator (authors `board`, `operator`,
`cli`) SHALL mark it done. The operator or the author of the to-do SHALL drop it. Any other author
SHALL receive code 2. A to-do that is not open SHALL give code 2. `done` SHALL record the result when
given. A task SHALL receive a `todo` event when its to-do is done (title and result) or dropped
(title and note).

#### Scenario: Done with a result
- **WHEN** the operator marks the to-do 12 of the task 92 done with the result "tests: 12 passed"
- **THEN** the to-do is `done`, and the task 92 carries a `todo` event with the title and the result

#### Scenario: Agent cannot mark done
- **WHEN** the skipper runs `csb todo done 12`
- **THEN** csb exits with code 2 and the to-do stays open

#### Scenario: Author drops its to-do
- **WHEN** the author of an open to-do drops it with the note "message sent by someone else"
- **THEN** the to-do is `dropped` and the task carries a `todo` event with the note

### Requirement: Read the to-dos
`csb todo list` SHALL list the open to-dos, the oldest first; `--state` SHALL choose `open`, `done`,
`dropped` or `all`; `--task` SHALL filter by task; `--json` SHALL return JSON. `csb todo show <id>`
SHALL give the to-do with its body and its result. An unknown id SHALL exit with code 1.

#### Scenario: Agent reads the result
- **WHEN** the skipper runs `csb todo show 12 --json` after the operator marked it done
- **THEN** the output carries the state `done`, the result, `closed_by` and `closed_at`

### Requirement: To-do zone on the page
The page SHALL show a zone "To do" under "Decisions to make", with one line per open to-do: kind
icon, title, target, title of the task as a link (or the URL), age, and the buttons "Open" and
"✓ Done". The zone MUST NOT show the body. "✓ Done" on the line SHALL be offered only for a to-do
that expects no result. The row of a task SHALL show the number of its open to-dos. A new open to-do
SHALL raise a browser notification under the same rules as a new question.

#### Scenario: Long message stays out of the list
- **WHEN** an open to-do has a body of 3,000 characters
- **THEN** the zone shows one line for it, without the body

#### Scenario: Link to the task
- **WHEN** the operator clicks the task title on the line of a to-do
- **THEN** the modal of this task opens

### Requirement: To-do modal
"Open" SHALL show a modal with the title, the target, the task link, the author, the date and the
body in a scrolled box. For a `send` to-do, a button SHALL copy the stored body as is. For a `do`
to-do, the body SHALL be rendered as Markdown and each code block SHALL have a button that copies
its raw text. Every text SHALL go through `x-text` or `fmt()`.

#### Scenario: Several commands
- **WHEN** the operator opens a `do` to-do whose body holds two code blocks
- **THEN** the modal shows two "Copy" buttons, and each copies only the text of its block

#### Scenario: Script in the body
- **WHEN** the body of a to-do contains `<script>alert(1)</script>`
- **THEN** the modal shows this text as text and runs nothing

### Requirement: Close a to-do from the modal
When the to-do expects a result, the modal SHALL offer a free text box that accepts pasted images,
and "✓ Done" SHALL send its content as the result. The modal SHALL offer "Drop" with an optional
note.

#### Scenario: Result expected
- **WHEN** the operator opens a to-do that expects a result, pastes the output of a command and clicks "✓ Done"
- **THEN** the to-do is `done` and the task carries the output in its `todo` event

### Requirement: To-do routes
The server SHALL accept `POST /api/todos/<id>/done` with `{ "result"? }` and
`POST /api/todos/<id>/drop` with `{ "note"? }`, author `board`, with the checks of the other POST
routes (Host, exact Origin, token, `Content-Type: application/json`, size). An unknown id SHALL
give 404, a to-do that is not open 400. `/api/board` SHALL carry the open to-dos, the oldest first.

#### Scenario: Third-party site
- **WHEN** a third-party site sends `POST /api/todos/1/done` without an exact `Origin` or without the token
- **THEN** the server answers 403 and the to-do stays open

### Requirement: Backup of the to-dos
The to-dos SHALL enter the backup (`csb backup`).

#### Scenario: Restore
- **WHEN** the operator restores a backup
- **THEN** `csb todo list --state all` returns the backed-up to-dos

### Requirement: No to-do from the skipper of a manual epic
`csb todo add` signed `skipper-<id>` SHALL be refused with code 2 when the to-do goes to the manual
epic `<id>`, to one of its subtasks, or to the PR URL of one of its subtasks (`--ref`). The refusal
SHALL write nothing. Its message SHALL say "ask the operator directly in the interactive session",
then that `--force` creates the to-do, only with the explicit confirmation of the operator.
`--force` SHALL skip this refusal and have no other effect.

#### Scenario: To-do on a subtask
- **WHEN** `skipper-12` runs `csb todo add 13 --kind do --title Rebase --body b` on the subtask 13 of the manual epic 12
- **THEN** csb refuses with code 2, names `--force`, and no to-do is created

#### Scenario: Forced to-do
- **WHEN** `skipper-12` runs the same command with `--force`
- **THEN** the to-do is created on the subtask 13

#### Scenario: Force elsewhere
- **WHEN** `skipper-20` runs `csb todo add 20 --kind do --title Rebase --body b --force` on the automatic epic 20
- **THEN** the to-do is created, as without `--force`

### Requirement: To-do on a task of an epic
A to-do that names an epic or one of its subtasks as its task SHALL be reserved for the operator
and the skipper of this epic; another author SHALL receive code 2. A to-do without a task, with a
`--ref` equal to the PR of a subtask, SHALL be accepted from any author and SHALL be attached to
this subtask.

#### Scenario: To-do by the id of a subtask
- **WHEN** `unblocker` runs `csb todo add 13 --kind do --title "Rerun the job" --body @steps.md` on the subtask 13 of the epic 12
- **THEN** csb refuses with code 2 and creates no to-do

#### Scenario: To-do by the PR of a subtask
- **WHEN** `unblocker` runs `csb todo add --ref <PR URL of the subtask 13> --kind do --title "Rerun the job" --body @steps.md`
- **THEN** the to-do is open and attached to the subtask 13

### Requirement: Title of a to-do opens it
A click on the title of a to-do line, in the zone "To do" or in the modal of a task, SHALL open the
modal of the to-do, as "Open" does.

#### Scenario: Click on the title
- **WHEN** the operator clicks the title on the line of a to-do
- **THEN** the modal of this to-do opens, and no task opens
