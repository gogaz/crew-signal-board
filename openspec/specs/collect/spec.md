# collect Specification

## Purpose

Separate collecting from judging: a collector (code, or a read-only collect agent) reads a source and
writes signals, and an agent is woken only when a signal of the source is due. A pass without news
costs no token. The engine knows no source.

## Requirements

### Requirement: Declaration of a source
A source SHALL be a file `collectors/<source>.json`, whose name (lower-case letters, digits, `-`, 48
characters at most) is the name of the source. The declaration SHALL carry exactly one form, `argv`
or `agent`, and `author`, a `notes_signals` agent of the registry. It MAY carry `cwd`, `timeout_s`
(from 1 to 7200), `wake`, `backlog` (boolean, false by default) and `every_days` (from 1 to 365). A
`backlog` source SHALL note each of its signals as a backlog. A missing source SHALL exit with code 1.

#### Scenario: Unknown source
- **WHEN** `csb collect missing` runs without a file `missing.json`
- **THEN** csb exits with code 1

#### Scenario: Backlog source
- **WHEN** a source with `"backlog": true` returns the same signal three days in a row
- **THEN** the collect counts 0 due signals and wakes no agent

### Requirement: Declaration refused
An unknown field, two forms, an author that is not an agent, a timeout out of bounds, a `wake` that is
not a resident of the registry with a routine, or an agent tool that starts with `Bash`, `Edit`,
`MultiEdit`, `Write` or `NotebookEdit` SHALL make the collect incomplete ("invalid declaration") and
exit with code 2.

#### Scenario: Unknown field
- **WHEN** the declaration carries a field `unknown`
- **THEN** csb exits with code 2 and opens the outage `collect:<source>`

### Requirement: Collector contract
`csb collect <source>` SHALL run the argv without a shell, in `cwd` (default: `default_repo_dir` of
`config.json`), and read one JSON line per signal on standard output: `fingerprint`, `title`,
`ref_url`, `family`, `count`. Code 0 SHALL mean a complete collect. `csb collect --all` SHALL collect
each declared source, one after the other.

#### Scenario: Three signals written
- **WHEN** the demo collector reads a folder of three files that contain TODO
- **THEN** three signals exist, `collect_runs` carries `seen_count` 3 and `new_count` 3

### Requirement: Rules of a line
Each line SHALL pass the rules of `csb signal note`, with the author of the declaration and the UTC
day. An invalid line SHALL count in `rejected_count` without stopping the collect. Two collects of
the same day SHALL keep the larger count.

#### Scenario: Second pass the same day
- **WHEN** the same collect runs again the same day
- **THEN** no count doubles, `new_count` is 0

#### Scenario: Invalid line
- **WHEN** a collector writes two valid lines and a line without a title
- **THEN** two signals are written and `rejected_count` counts the refused line

### Requirement: Failed collect
A non-zero exit code, an exceeded timeout, a missing executable or an output of more than 16 MiB
SHALL make the collect incomplete: no signal written, one `collect_runs` line with the error
(`exit_code` empty for an exceeded timeout), the outage `collect:<source>` opened or updated, no
wake, a `collector` pass with attention, and code 2. A complete collect SHALL lift the open outage of
its source.

#### Scenario: Timeout exceeded
- **WHEN** a collector sleeps longer than its `timeout_s`
- **THEN** csb kills its process group, opens the outage `collect:<source>` and exits with code 2

### Requirement: Waking an agent
When a complete collect leaves at least one due signal of the source (a fingerprint of the collect, or
a due family one of whose members is) and the declaration carries `wake`, csb SHALL launch the routine
of this agent with the routine launcher (settings of the resident, lock `pass:<routine>`). Without a due signal,
csb SHALL launch no agent. Lock taken: no wake.

#### Scenario: No due signal
- **WHEN** a collect writes three signals seen for the first time
- **THEN** no session is launched

#### Scenario: Agent already running
- **WHEN** the lock `pass:<routine>` is taken and the collect leaves due signals
- **THEN** no session is launched and the report says "wake skipped"

### Requirement: Wake ceiling
The wake SHALL give at most `collect.wake_max` due signals (`config.json`, default 10), in the
order of `csb signal due` (the strength falling, then the most recent day seen, then the id), in a
`<signals>` block of the prompt marked as data.

#### Scenario: Twelve due signals
- **WHEN** a collect leaves twelve due signals and `wake` names an agent
- **THEN** a session starts with the ten strongest signals, and `collect_runs` carries `due_count` 12, the agent and the session

### Requirement: Collect agent
A source `agent` SHALL launch a synchronous `claude -p` session: model `collect.agent_model` (default
`claude-opus-5-5`), `--permission-mode default`, tools `Read`, `Grep`, `Glob` and the declared tools,
`--disallowedTools Bash Edit Write NotebookEdit`, prompt through standard input. Its standard output
SHALL follow the same contract as a script.

#### Scenario: Simulated collect agent
- **WHEN** the fake `claude` writes two JSON lines for an `agent` source
- **THEN** two signals are written, and the argv carries the model and the forbidden tools

### Requirement: Known signals of a collect agent
The prompt of a collect agent SHALL carry, in a `<known-signals>` block marked as data and with `<`
escaped, at most 100 signals already noted by the author of the source, the most recent first. It
SHALL ask the agent to reuse the fingerprint of a known finding.

#### Scenario: Known signals
- **WHEN** the author of the source noted a signal whose title contains `</known-signals>`, and another agent noted another signal
- **THEN** the prompt carries only the signal of the author, without `<` in the block

### Requirement: Frequency of a source
`csb collect --all` SHALL skip a source that declares `every_days` when its last complete collect is
less than `every_days` UTC days old: nothing is launched or written, and the report carries
`skipped`. A failed collect MUST NOT count. `csb collect <source>` SHALL always launch the named
source.

#### Scenario: Weekly source
- **WHEN** a source `"every_days": 7` has a complete collect 3 days ago
- **THEN** `csb collect --all` skips it without writing a `collect_runs` line, and `csb collect <source>` launches it

#### Scenario: Week elapsed
- **WHEN** its last complete collect is 7 days old
- **THEN** `csb collect --all` launches it

### Requirement: Source declared in the private folder
A source MAY also be a file `local/collectors/<source>.json`, with the same rules as a source of the
base. `csb collect --all` SHALL collect the sources of both folders. A relative path of a declaration
(`argv[0]`, `cwd`, instructions of an agent) SHALL start from the folder of this declaration.

#### Scenario: Private source
- **WHEN** `local/collectors/private.json` declares `argv: ["./private.sh"]` and `private.sh` is in the same folder
- **THEN** `csb collect private` launches `local/collectors/private.sh`, and `csb collect --all` also collects `private`

#### Scenario: Same name on both sides
- **WHEN** `demo.json` exists in the base and in `local/`
- **THEN** `csb collect --all` collects `demo` once, with the declaration of `local/`
