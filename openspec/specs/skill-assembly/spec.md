# skill-assembly Specification

## Purpose

Give each agent a complete and current text without asking it to read other files: csb chooses the
private skill or the one of the base, puts the common contract in it, then publishes the result in
the skills folder of the harness.

## Requirements

### Requirement: Assembly command
`csb skills sync` SHALL write to `out/skills/<skill>/` each skill of the registry, and to
`out/routines/<routine>.md` each routine, from the base as well as from `local/`. The written files
SHALL be read-only. An assembled file whose source has disappeared SHALL be deleted. The command
SHALL be idempotent: two calls without a source change leave `out/` identical.

#### Scenario: Skill removed
- **WHEN** the operator deletes the skill `old` from the base and from `local/`, then runs `csb skills sync`
- **THEN** `out/skills/old/` no longer exists

#### Scenario: Second call
- **WHEN** `csb skills sync` runs twice in a row
- **THEN** the second call changes no file of `out/`

### Requirement: Identical output without private data
Without a folder `local/`, without a key `contract` and without a key `vars`, each file of `out/`
SHALL be identical, byte for byte, to its source file.

#### Scenario: Non-regression proof
- **WHEN** `csb skills sync` runs on a repo without `local/`, without `contract` and without `vars`
- **THEN** `diff -r skills out/skills` returns no difference

### Requirement: Assembly order of a skill
The assembled `SKILL.md` SHALL contain, in this order: the YAML header of the chosen skill (the one of
`local/` if it exists, otherwise the one of the base), the body of the contract skill when the
registry names it, then the body of the chosen skill. The contract skill itself MUST NOT receive its
own text a second time.

#### Scenario: Private skill with a contract
- **WHEN** the registry carries `contract: "common"` and `local/` carries a `SKILL.md` for `unblocker`
- **THEN** `out/skills/unblocker/SKILL.md` contains the header of the private skill, the contract, then the body of the private skill, without any line of the skill of the base

#### Scenario: Unknown contract
- **WHEN** the registry names a contract that is the folder of no skill
- **THEN** `csb skills sync` exits with code 2 and names the contract

### Requirement: Variables
`config.json` MAY carry a key `vars`: an object name → text. A name SHALL be made of lower-case
letters, digits and `_`. The assembly and the rendering of a template SHALL replace `{name}` with its
value, in a single pass. A `{word}` that is not a known name SHALL stay as it is. A key of `vars` that
is a variable of the engine (`{board}`, `{file}`…), `skills_dir` or `memory_dir` SHALL be refused
with code 2, and the message SHALL list the reserved names.

#### Scenario: Variable replaced
- **WHEN** `vars` carries `main_branch: "develop"` and a skill contains "rebase on `{main_branch}`"
- **THEN** the assembled skill contains "rebase on `develop`"

#### Scenario: Braces of an example
- **WHEN** a skill contains the example `jq '{id, title}'` and `vars` has no key `id, title`
- **THEN** the assembled skill keeps `jq '{id, title}'` as it is

#### Scenario: Name of the engine
- **WHEN** `vars` carries `file: "x"`
- **THEN** `csb skills sync` exits with code 2, cites `vars.file` and lists the reserved names

### Requirement: Links to the skills folder of the harness
When `config.json` carries `skills_dir`, `csb skills sync` SHALL create in this folder one symbolic
link per skill to `out/skills/<skill>`. The command SHALL replace a link that points under the root of
the board, and SHALL delete a link that points to a skill that has disappeared from `out/`. It MUST
NOT touch a real folder or a link that points outside the root: it SHALL report it and exit with code
2. Without `skills_dir`, the command SHALL write `out/` only.

#### Scenario: Old link to the base
- **WHEN** `<skills_dir>/unblocker` points to `skills/unblocker`
- **THEN** after `csb skills sync`, this link points to `out/skills/unblocker`

#### Scenario: Skill of another project
- **WHEN** `<skills_dir>/local-testing` points outside the root of the board and no skill of the registry has this name
- **THEN** `csb skills sync` leaves this link intact

#### Scenario: Name already taken
- **WHEN** `<skills_dir>/skipper` is a real folder
- **THEN** `csb skills sync` does not modify it, names the conflict and exits with code 2

### Requirement: Assembly before a pass
csb SHALL run the assembly before each agent launch, and when an agent takes the lock of a pass
(`pass:<routine>`). Before a launch, a failed assembly SHALL refuse the launch with code 2. At the
lock of a pass, a failed assembly SHALL open the outage `csb:skills` and MUST NOT refuse the lock. A
successful assembly SHALL lift this outage.

#### Scenario: Skill modified before a launch
- **WHEN** the operator modifies a skill of the base, then launches an agent from the page without running `csb skills sync`
- **THEN** the pass reads the modified skill

#### Scenario: Unreadable private file at the lock
- **WHEN** a skill of `local/` is not readable and a scheduled pass takes its lock
- **THEN** the lock is taken, and the page displays the outage `csb:skills`

### Requirement: Routine served from the output
The launch of an agent pass, of a pass limited to a PR, of a wake and of a skipper SHALL give the agent
the assembled file of `out/routines/`, never the source file.

#### Scenario: Manual launch with a private routine
- **WHEN** `local/routines/cartographer.md` exists and the operator launches the resident `cartographer` from the page
- **THEN** the prompt names `out/routines/cartographer.md`, which has the text of the file of `local/`
