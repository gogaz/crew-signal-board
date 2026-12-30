# harness Specification

## Purpose

Connect the engine to an agent harness through a declaration: the engine builds each command from the
names of the options, the models and the permissions that the file gives, and carries neither the name
nor the paths of a particular tool.

## Requirements

### Requirement: Declaration file
csb SHALL read the declaration of the harness from `local/harness.json`, and nowhere else. The file
SHALL carry `bin`, `args` and `permissions`, and MAY carry `options`, `models`, `cloud`, `login`,
`skills_dir`, `memory_dir` and `sessions_dir`. An unknown field or an invalid file SHALL make a launch
command exit with code 2 and the path of the file. A missing file SHALL make a launch command exit
with code 2 and name the folder `examples/harness/`.

#### Scenario: No declaration
- **WHEN** `local/harness.json` does not exist and the operator launches an agent from the page
- **THEN** the launch is refused with code 2, and the message says to copy a file from `examples/harness/` to `local/harness.json`

#### Scenario: Unknown field
- **WHEN** the file carries a field `model`
- **THEN** launching an agent exits with code 2 and cites the file and the field

### Requirement: Shipped example
The repo SHALL ship `examples/harness/claude-code.json`, a valid declaration that names no model, no
home folder and no tool of a third-party service. The checks of the project SHALL read each file of
`examples/harness/` and refuse an invalid file.
The example SHALL let the background work of a session last 35 minutes after its last turn.

#### Scenario: Example copied
- **WHEN** the operator copies `examples/harness/claude-code.json` to `local/harness.json`, with `claude` in the `PATH`
- **THEN** a manual launch of an agent starts without any other harness setting

#### Scenario: Sub-agent in the background
- **WHEN** a session launched with the example ends its last turn while a sub-agent still works in the background
- **THEN** the harness waits for this sub-agent 35 minutes before it stops it

### Requirement: Entry of the local harness
`bin` SHALL be a name in the `PATH` or a path (`~/` allowed). `args` SHALL hold the arguments of every
local launch, without the binary. csb SHALL launch without a shell. A `bin` that is not found SHALL
refuse the launch with code 2.

#### Scenario: Other harness
- **WHEN** `bin` is `tests/fake-claude.sh`, `args` is `["-p"]` and `options.session_id` is `--session-id`
- **THEN** a manual launch of an agent runs `tests/fake-claude.sh -p --session-id <id>`, then its model and its permissions

#### Scenario: Binary not found
- **WHEN** `bin` is `missing` and no executable `missing` is in the `PATH`
- **THEN** the launch exits with code 2 and cites the field `bin` of `local/harness.json`

#### Scenario: Skipper not declared
- **WHEN** the registry has no `roles.skipper` and the admiral launches a skipper
- **THEN** the skipper runs with the model and the permissions `default`

### Requirement: Entry of the cloud harness
The entry `cloud` SHALL carry `args`, and MAY carry `bin` (default: the one of the file),
`link_prefix`, `disabled_reason` and `report`: a script that csb runs with the binary and the cloud
session, and that prints the final answer. Without `cloud`, or with a non-empty `disabled_reason`,
the cloud mode SHALL be disabled: the page SHALL say so with the reason, and a cloud launch SHALL exit
with code 2.

#### Scenario: Cloud not declared
- **WHEN** the file has no `cloud`
- **THEN** `/api/board` announces that the cloud is disabled, and launching a cloud pawn exits with code 2

#### Scenario: Cloud suspended
- **WHEN** `disabled_reason` is "quota reached"
- **THEN** the page displays "quota reached" in place of the cloud button

#### Scenario: Report argv
- **WHEN** `cloud.report` is `/opt/report.sh` and the session of a launch is `session_X`
- **THEN** the reading of this launch runs `/opt/report.sh <binary> session_X`, without a shell

### Requirement: Folders of the harness
`skills_dir` SHALL be the folder where `csb skills sync` links the skills. `sessions_dir` SHALL be the
folder where csb reads the state of the routines; without it, the page SHALL display the agents
without a scheduling state. The variables `{skills_dir}` and `{memory_dir}` SHALL be replaced in the
assembled skills and in the templates when the field exists.

#### Scenario: Memory folder in a skill
- **WHEN** `memory_dir` is `~/.agent/memory` and a skill contains "Memory: `{memory_dir}/unblocker.md`"
- **THEN** the assembled skill contains "Memory: `~/.agent/memory/unblocker.md`"

#### Scenario: No sessions folder
- **WHEN** the file has no `sessions_dir`
- **THEN** `/api/board` lists each agent without a next pass or last pass, without an error

### Requirement: Login of the harness
The file MAY carry a `login` entry with two argument lists for `bin`: `check`, which exits with
code 0 when the harness is logged in, and `command`, which the operator runs to log in. Neither
list SHALL repeat the binary. csb SHALL run `check` without a shell and with a timeout of 30 seconds, and
SHALL never run `command`. Without a `login` entry, csb SHALL run no check and open no login outage.

#### Scenario: Example declares the login
- **WHEN** the operator copies `examples/harness/claude-code.json` to `local/harness.json`
- **THEN** `check` is `["auth", "status"]` and `command` is `["auth", "login"]`

#### Scenario: Check that hangs
- **WHEN** the `check` list runs for more than 30 seconds
- **THEN** csb kills it and counts the check as failed, with the reason "timeout after 30 s"

#### Scenario: Incomplete login entry
- **WHEN** the `login` entry carries `check` and no `command`
- **THEN** `csb check` reports an error on `login.command`, and a launch exits with code 2 and cites the field

### Requirement: Options of the engine
`options` SHALL map a value of the engine to the option of the harness that receives it. The keys
SHALL be `session_id`, `name` and `worktree`, all optional. csb SHALL add the option, then the value.
A value without an option SHALL NOT be passed. The option `worktree` SHALL apply to a local pawn only.

#### Scenario: Three options
- **WHEN** `options` is `{ "session_id": "--session-id", "name": "--name", "worktree": "--worktree" }`
- **THEN** a local pawn gets the three options, and a resident gets `--session-id <id> --name <name>`

#### Scenario: Harness without a session id
- **WHEN** `options` has no `session_id`
- **THEN** the launch passes no session id, and the page shows no command to resume this session

### Requirement: Order of the arguments
csb SHALL build a local launch in this order: `bin`, `args`, the options, the model, the permissions,
the `args` of the resident or of the role. It SHALL give the prompt on the standard input. It SHALL
build a cloud launch in this order: the binary, the model, `cloud.args`, the prompt as the last argument.

#### Scenario: Local launch
- **WHEN** `captain` uses the model `["--model", "b"]`, the permissions `["--permission-mode", "auto"]` and the `args` `["--add-dir", "/data"]`
- **THEN** csb runs `<bin> -p --session-id <id> --name <name> --model b --permission-mode auto --add-dir /data`, with the prompt on the standard input

#### Scenario: Cloud launch
- **WHEN** `cloud.args` is `["--cloud"]` and the role `pawn` uses the model `["--model", "b"]`
- **THEN** csb runs `<bin> --model b --cloud <prompt>`, without a local permission or option

### Requirement: Named models and permissions
`models` and `permissions` SHALL be objects: a name (lower-case letters, digits and `-`) → an
argument list. The engine SHALL read no meaning in these arguments. `permissions.default` SHALL be
declared. Without `models.default`, an agent that names no model SHALL get no model argument. A name
that is not declared SHALL refuse the launch with code 2 and list the declared names.

#### Scenario: No model declared
- **WHEN** the file has no `models` and no agent names one
- **THEN** each launch uses the model that the harness chooses

#### Scenario: Unknown name
- **WHEN** the role `pawn` names the model `huge` and `models` has no `huge`
- **THEN** the launch of a pawn exits with code 2, cites `roles.pawn.model` and `huge`, and lists the declared names

### Requirement: Variables of the permissions
A list of `permissions`, and the `args` of a resident or of a role, SHALL accept `{board}` (the
command of the board), `{root}` and, for a skipper, `{epic_dir}` and `{default_repo_dir}`. No other
list of the file SHALL accept a variable.

#### Scenario: Command of the board
- **WHEN** `permissions.default` holds `Bash({board} *)`
- **THEN** the session gets `Bash(<path of csb> *)`

### Requirement: Former format refused
A file with the former key `harness` or `harness-cloud` SHALL be refused with code 2. The message SHALL
give the new place of each former key that the file carries. csb MUST NOT rewrite the file.

#### Scenario: Former file
- **WHEN** the file carries `harness.session` and `harness.profiles.review`
- **THEN** the message names `models`, `permissions` and `roles.review`, and the file does not change
