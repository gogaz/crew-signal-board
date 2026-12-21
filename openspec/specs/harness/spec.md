# harness Specification

## Purpose

Connect the engine to an agent harness through a declaration: the engine knows two entries, `harness`
and `harness-cloud`, and carries neither the name nor the paths of a particular tool.

## Requirements

### Requirement: Declaration file
csb SHALL read the declaration of the harness from `local/harness.json`, and nowhere else. The file
SHALL carry a `harness` entry and MAY carry a `harness-cloud` entry. An unknown field or an invalid
file SHALL make a launch command exit with code 2 and the path of the file. A missing file SHALL make
a launch command exit with code 2 and name the folder `examples/harness/`.

#### Scenario: No declaration
- **WHEN** `local/harness.json` does not exist and the operator launches an agent from the page
- **THEN** the launch is refused with code 2, and the message says to copy a file from `examples/harness/` to `local/harness.json`

#### Scenario: Unknown field
- **WHEN** the `harness` entry carries a field `model`
- **THEN** launching an agent exits with code 2 and cites the file and the field

### Requirement: Shipped example
The repo SHALL ship `examples/harness/claude-code.json`, a valid declaration that names no model, no
home folder and no tool of a third-party service. The checks of the project SHALL read each file of
`examples/harness/` and refuse an invalid file.

#### Scenario: Example copied
- **WHEN** the operator copies `examples/harness/claude-code.json` to `local/harness.json`, with `claude` in the `PATH`
- **THEN** a manual launch of an agent starts without any other harness setting

### Requirement: Entry of the local harness
The `harness` entry SHALL carry `bin` (a name in the `PATH` or a path, `~/` allowed) and the argument
lists `pawn` and `session`. It MAY carry the list `skipper` and the folders `skills_dir`,
`memory_dir` and `sessions_dir`. csb SHALL launch each list without a shell, with `{bin}` replaced by
the path of the binary. A `bin` that is not found or an empty list SHALL refuse the launch with code
2.

#### Scenario: Other harness
- **WHEN** `bin` is `tests/fake-claude.sh` and `session` is `["{bin}", "-p", "--session-id", "{session_id}"]`
- **THEN** a manual launch of an agent runs `tests/fake-claude.sh -p --session-id <id>`

#### Scenario: Binary not found
- **WHEN** `bin` is `missing` and no executable `missing` is in the `PATH`
- **THEN** the launch exits with code 2 and cites the field `bin` of `local/harness.json`

#### Scenario: Skipper not declared
- **WHEN** the `harness` entry has no `skipper` list and the admiral wants to launch a skipper
- **THEN** the launch exits with code 2 and cites the field `skipper`

### Requirement: Entry of the cloud harness
The `harness-cloud` entry SHALL carry the argument list `pawn`. It MAY carry `bin` (default: the one
of `harness`), `link_prefix`, `disabled_reason` and the argument list `report`, which reads the
final answer of a cloud session with the variable `{session}`. Without this entry, or with a non-empty
`disabled_reason`, the cloud mode SHALL be disabled: the page SHALL say so with the reason, and a
cloud launch SHALL exit with code 2.

#### Scenario: Cloud not declared
- **WHEN** the file has no `harness-cloud` entry
- **THEN** `/api/board` announces that the cloud is disabled, and launching a cloud pawn exits with code 2

#### Scenario: Cloud suspended
- **WHEN** `disabled_reason` is "quota reached"
- **THEN** the page displays "quota reached" in place of the cloud button

#### Scenario: Report argv
- **WHEN** `harness-cloud` carries `"report": ["/opt/report.sh", "{session}"]` and the session of a launch is `session_X`
- **THEN** the reading of this launch runs `/opt/report.sh` with the single argument `session_X`, without a shell

### Requirement: Folders of the harness
`skills_dir` SHALL be the folder where `csb skills sync` links the skills. `sessions_dir` SHALL be the
folder where csb reads the state of the routines; without it, the page SHALL display the agents
without a scheduling state. The variables `{skills_dir}` and `{memory_dir}` SHALL be replaced in the
assembled skills and in the templates when the field exists.

#### Scenario: Memory folder in a skill
- **WHEN** `memory_dir` is `~/.agent/memory` and a skill contains "Memory: `{memory_dir}/unblocker.md`"
- **THEN** the assembled skill contains "Memory: `~/.agent/memory/unblocker.md`"

#### Scenario: No sessions folder
- **WHEN** the `harness` entry has no `sessions_dir`
- **THEN** `/api/board` lists each agent without a next pass or last pass, without an error

### Requirement: Named argument lists
The `harness` entry MAY carry `profiles`: an object whose keys are names (lower-case letters,
digits and `-`) and whose values are argument lists of a local session without a worktree, with
the variables of the list `session`. csb SHALL launch a named list without a shell, like `session`.
An empty list, or a name that a review profile cites and `profiles` does not hold, SHALL refuse the
launch with code 2 and cite the name.

#### Scenario: List of a review profile
- **WHEN** `profiles` is `{ "review": ["{bin}", "-p", "--session-id", "{session_id}"] }` and a repo names the list `review`
- **THEN** a review pawn of this repo runs `<bin> -p --session-id <id>`

#### Scenario: Name not declared
- **WHEN** a repo names the list `light` and `profiles` has no `light`
- **THEN** the launch of a review pawn exits with code 2 and cites `profiles.light` of `local/harness.json`

#### Scenario: Shipped example
- **WHEN** the operator copies `examples/harness/claude-code.json`
- **THEN** it carries `profiles.review`, a list that names no model and allows no write tool

### Requirement: Login of the harness
The `harness` entry MAY carry a `login` entry with two argument lists: `check`, which exits with
code 0 when the harness is logged in, and `command`, which the operator runs to log in. Both lists
SHALL accept `{bin}`. csb SHALL run `check` without a shell and with a timeout of 30 seconds, and
SHALL never run `command`. Without a `login` entry, csb SHALL run no check and open no login outage.

#### Scenario: Example declares the login
- **WHEN** the operator copies `examples/harness/claude-code.json` to `local/harness.json`
- **THEN** `check` is `["{bin}", "auth", "status"]` and `command` is `["{bin}", "auth", "login"]`

#### Scenario: Check that hangs
- **WHEN** the `check` list runs for more than 30 seconds
- **THEN** csb kills it and counts the check as failed, with the reason "timeout after 30 s"

#### Scenario: Incomplete login entry
- **WHEN** the `login` entry carries `check` and no `command`
- **THEN** `csb check` reports an error on `harness.login.command`, and a launch exits with code 2 and cites the field
