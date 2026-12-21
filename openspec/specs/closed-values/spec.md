# closed-values Specification

## Purpose

Make an input that the engine can check fail loudly: an agent that follows a stale text gets an
error that names the valid values, never a silent success.

## Requirements

### Requirement: Value outside a closed set refused
When the engine knows the set of valid values of an input of the CLI or of the API, csb SHALL refuse
any other value with code 2, or HTTP 400 for the API, before it writes the database.

#### Scenario: Unknown agent filter
- **WHEN** an agent runs `csb list --agent ghost`, no resident `ghost` exists and no task carries the agent `ghost`
- **THEN** csb exits with code 2 and prints nothing on stdout

### Requirement: Refusal message
The message of a refusal SHALL name the input, quote the refused value and list the valid values.
When the valid values are open-ended (ids, URLs), it SHALL list the valid forms, each with one
example.

#### Scenario: List of the valid values
- **WHEN** an agent runs `csb list --agent ghost` with the residents `lookout` and `reviewer`, both `creates_tasks`
- **THEN** the error cites `--agent`, `ghost`, `lookout`, `reviewer` and `skipper`

#### Scenario: List of the valid forms
- **WHEN** an agent runs `csb lock my-key`
- **THEN** the error cites `my-key` and lists the three forms with an example each: a task id, a PR URL of a registry repo, `pass:<routine>`

### Requirement: Sources of the valid names
The code SHALL hold only the names of the engine: the roles `pawn`, `skipper`, `admiral`,
`collector` and `auditor`, the reserved authors `board`, `operator`, `cli` and `timer` (author of
the shipped systemd units), and the forms `<launch type>-<id>` and `skipper-<id>`. Every other
valid name SHALL come from a file of the operator: a resident id or routine of the registry, or a
name of the config key `authors`.

#### Scenario: Author of the shipped systemd units
- **WHEN** the config carries `"authors": []` and a unit of `systemd/` runs `csb --author timer collect --all`
- **THEN** csb accepts the author `timer`

#### Scenario: Name of a private resident
- **WHEN** `local/residents.json` declares the resident `watchtower` with the routine `watchtower-routine`
- **THEN** `csb --author watchtower event 12 --body "seen"` and `csb pass watchtower-routine --summary "done"` succeed

### Requirement: Extra authors of the config
`config.json` MAY carry a key `authors`: a list of names. Each name SHALL follow the rule of a
resident id. csb SHALL accept each name as an author of a write. The config SHALL be refused with
code 2 when a name of `authors` is a resident id or routine, a name of the engine, a name of the
form `<launch type>-<n>` or `skipper-<n>`, or a duplicate. `csb check` SHALL report this error.

#### Scenario: Script of the operator
- **WHEN** the config carries `"authors": ["release-script"]` and a script runs `csb --author release-script event 12 --body "deployed"`
- **THEN** csb adds the event with the author `release-script`

#### Scenario: Name of a resident in authors
- **WHEN** the config carries `"authors": ["lookout"]` and `lookout` is a resident
- **THEN** csb exits with code 2, cites `authors` and `lookout`, and `csb check` reports the same error

### Requirement: Valid value without a match
A valid value that matches no row SHALL give an empty result and code 0.

#### Scenario: Resident without tasks
- **WHEN** the resident `reviewer` has no open task and an agent runs `csb list --agent reviewer`
- **THEN** csb prints an empty list and exits with code 0

### Requirement: Agent filters
`csb list --agent` SHALL accept a `creates_tasks` resident or `skipper`. `csb questions --by` SHALL
accept an author of a known form. `csb events --since-last` SHALL accept an agent that publishes
passes: a resident id or routine, `skipper-<id>`, `admiral`, `collector` or `auditor`. Each of these
filters SHALL also accept a name that the database already carries in the filtered field.

#### Scenario: Since the last pass of an unknown agent
- **WHEN** an agent runs `csb events --since-last captian-routine`, no resident has this routine and no pass carries it
- **THEN** csb exits with code 2 and lists the routines, instead of printing every event

#### Scenario: Questions of an unknown author
- **WHEN** an agent runs `csb questions --by lookut` and no question carries the author `lookut`
- **THEN** csb exits with code 2

#### Scenario: Resident removed from the registry
- **WHEN** the resident `watcher` is removed from the registry and two old tasks carry the agent `watcher`
- **THEN** `csb list --agent watcher` returns the two tasks with code 0, and `csb --author watcher event 1 --body "x"` exits with code 2

### Requirement: Agent of a pass
`csb pass <agent>` SHALL accept a routine of a resident, or `skipper-<id>` of an existing epic.

#### Scenario: Pass of an unknown routine
- **WHEN** an agent runs `csb pass lookout-old --summary "done"` and no resident has the routine `lookout-old`
- **THEN** csb exits with code 2, lists the routines, and the feed gets no row

#### Scenario: Pass of a skipper
- **WHEN** the skipper of the epic 12 runs `csb pass skipper-12 --summary "plan written"`
- **THEN** csb publishes the pass

### Requirement: Event kinds of the engine
`csb event --kind` SHALL refuse the kinds that only the engine writes: `state`, `created`,
`question`, `answer`, `health`, `outcome`, `watch`, `report` and `verdict`. Any other kind SHALL stay accepted.

#### Scenario: Forged state change
- **WHEN** an agent runs `csb event 12 --kind state --body "ready → merged"`
- **THEN** csb exits with code 2, lists the reserved kinds, and the history of the task 12 is unchanged

#### Scenario: Kind of a resident
- **WHEN** an agent runs `csb event 12 --kind diagnosis --body "flaky test"`
- **THEN** csb adds the event with the kind `diagnosis`

#### Scenario: Forged report
- **WHEN** an agent runs `csb event 12 --kind report --body "outcome: drop"`
- **THEN** csb exits with code 2 and writes nothing

#### Scenario: Forged verdict
- **WHEN** an agent runs `csb event 12 --kind verdict --body "Review ok"`
- **THEN** csb exits with code 2 and writes nothing

### Requirement: Unknown source of a collect
`csb collect <source>` for a source without a declaration SHALL keep code 1 and SHALL list the
declared sources.

#### Scenario: Typo in a source
- **WHEN** an agent runs `csb collect todo-coments` and the declared sources are `ci-failures` and `todo-comments`
- **THEN** csb exits with code 1 and the message lists `ci-failures` and `todo-comments`

### Requirement: Keys of an API body
Each action of the API SHALL accept only its own keys in the JSON body. An unknown key, or a value of
the wrong type, SHALL give HTTP 400 with the list of the keys of the action. The security checks of
the API SHALL run first, unchanged.

#### Scenario: Typo in a launch body
- **WHEN** the page posts `{"mod": "cloud"}` to `/api/tasks/12/launch`
- **THEN** the server answers 400, cites `mod` and lists `mode`, and launches nothing

#### Scenario: Wrong type
- **WHEN** a client posts `{"note": 5}` to `/api/outages/3/resolve`
- **THEN** the server answers 400 and cites `note`

### Requirement: Closed values of the API listed
An unknown state for `/api/tasks/<id>/state` SHALL list the states. An unknown resident for
`/api/residents/<id>/launch` SHALL keep HTTP 404 and SHALL list the resident ids.

#### Scenario: Unknown state
- **WHEN** the page posts `{"state": "done"}` to `/api/tasks/12/state`
- **THEN** the server answers 400 and the message lists the seven states

### Requirement: Open inputs of text and new names
Free text (it is data), the names of new things such as `--fingerprint` and `--family` (they create
the value), and paths SHALL stay open. csb SHALL still check their shape where a rule exists.

#### Scenario: New family
- **WHEN** an agent runs `csb signal note dx:lint:slow --title "Lint is slow" --family dx:lint`, and no signal has the family `dx:lint`
- **THEN** csb records the signal with this family

### Requirement: Open references outside the engine
The following inputs SHALL stay open, each with its reason: `outage report <tool>` (the tools are
outside the engine); `ask --ref` (a question may cite any page); `event --kind` outside the engine
kinds (each resident names its steps); `review get <url>` (it reads the
reviews already written); `add --pr` and `update --pr` (a task may point to a PR of any repo). csb
SHALL still check their shape.

#### Scenario: New outage tool
- **WHEN** an agent runs `csb outage report mcp:tracker --problem "401" --action "reconnect"`
- **THEN** csb opens the outage `mcp:tracker`
