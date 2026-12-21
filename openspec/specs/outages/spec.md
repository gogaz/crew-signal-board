# outages Specification

## Purpose
Tell the operator about tool outages that need their action (expired token, OAuth to redo), only one
per tool, with a history and an explanation session.

## Requirements

### Requirement: One open outage per tool
A report SHALL update the open outage of the same tool (authors, number of reports, `last_seen`)
instead of creating a second one.

#### Scenario: Second report
- **WHEN** two agents report an outage of `gh`
- **THEN** only one open outage exists, with two reports and two authors

### Requirement: Lifting and history
Lifting an outage SHALL note `resolved_at`, `resolved_by` and the note. A lifted outage SHALL stay as
history. Lifting an outage that is already lifted SHALL answer 404 (code 1 in the CLI).

#### Scenario: Repaired from the page
- **WHEN** the operator clicks "Fixed"
- **THEN** the outage disappears from the banner and stays in the database

### Requirement: Explain an outage
`POST /api/outages/<id>/explain` SHALL launch a local session without a worktree with
`prompts/outage.md`, note `session_id` on the outage, and MUST NOT write a task event.

#### Scenario: Resuming the session
- **WHEN** the explanation session has started
- **THEN** the page displays the command `claude --resume <session_id>`

### Requirement: Login outage reported by the engine
When the login check of the harness fails, csb SHALL report the outage of the tool `login`. Its
problem SHALL quote the first line of the output of the check, or the timeout. Its action SHALL
name the login command. The reports follow the rule of one open outage per tool.

#### Scenario: Expired login
- **WHEN** the check exits with code 1 and prints "Not logged in"
- **THEN** one open outage of the tool `login` exists, its problem quotes "Not logged in", and its action says to run the login command in a terminal

#### Scenario: Failure every tick
- **WHEN** the check fails on three ticks in a row
- **THEN** a single open outage of `login` exists, with three reports

### Requirement: Login outage lifted by the engine
When the login check passes and an outage of `login` is open, csb SHALL lift it with the author of
the run and the note "login check passed". The operator MAY still lift it with "Fixed"; a later
failed check SHALL open a new one.

#### Scenario: Operator logs in again
- **WHEN** the operator runs the login command, and the next tick runs the check, which exits with code 0
- **THEN** the outage of `login` is lifted by `timer` and leaves the banner

### Requirement: Login command in the banner
The outage of `login` SHALL carry the login command of the harness, as one line with `{bin}`
replaced and each argument quoted for a shell. The banner SHALL show it in a read-only field with a
Copy button. The page MUST NOT run it.

#### Scenario: Copy the command
- **WHEN** the outage of `login` is open and `bin` resolves to `/home/op/.local/bin/claude`
- **THEN** the banner shows `/home/op/.local/bin/claude auth login` with a Copy button
