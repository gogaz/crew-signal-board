# vocabulary Specification

## Purpose

Give the engine a single vocabulary, in English, for everything that it stores, reads or accepts, so
that a person or a tool can use it and extend it.

## Requirements

### Requirement: States and values in English
A task SHALL have one of the states `proposed`, `ready`, `in-progress`, `in-review`, `merged`,
`ignored`, `paused`. A refusal reason SHALL be `duplicate`, `too-complex`, `too-big`,
`out-of-scope`, `wrong`, `no-value` or `other`. A question SHALL have one of the states `open`,
`answered`, `handled`, `withdrawn`. A to-do (an action that only the operator does outside the
board) SHALL have the kind `send` or `do` and one of the states `open`, `done`, `dropped`. The
outcome of a merged task SHALL be `confirmed`, `persistent`, `no-proof` or `pending`. The origin of an epic SHALL be `operator` or `agent`.

#### Scenario: Unknown state refused
- **WHEN** an agent runs `csb update 12 --state done`
- **THEN** csb exits with code 2 and lists the seven valid states

#### Scenario: Open PR
- **WHEN** an agent runs `csb list --state in-review --json`
- **THEN** each returned task carries `"state": "in-review"` and its `pr_url`

### Requirement: Fields of a task and of a signal
The JSON outputs of the CLI and of the API SHALL name `fingerprint` the stable key of a task or of a
signal, `family` its family and `agent` the agent that proposed or noted it. The option that filters
or sets this agent SHALL be `--agent`. What an agent knows about a signal or a family SHALL be its
`annotation`. What an agent knows that is tied to no task and no signal SHALL be a memory entry
(`csb memory`), with `agent`, `key`, `body` and `expires_at`; an entry not written for 60 days SHALL
be `stale`.

#### Scenario: Agent of a task
- **WHEN** the agent `lookout` runs `csb add --agent lookout …`
- **THEN** `csb list --agent lookout --json` returns the task with `"agent": "lookout"`

### Requirement: Sections of a task
The sections of a task SHALL be `facts`, `expected`, `limits`, `out_of_scope`, `ranking` and
`follow_up`. A Markdown body SHALL give them with the headings `## Facts`, `## Expected`,
`## Limits`, `## Out of scope`, `## Ranking` and `## Follow-up`, ignoring case.

#### Scenario: Body split
- **WHEN** an agent creates a task with a body that contains `## Facts` and `## Expected`
- **THEN** `csb show <id> --json` returns `facts` and `expected` with these texts

### Requirement: Agents, residents and roles of the engine
An agent SHALL be a resident of the registry or a role of the engine. The roles of the engine SHALL be
`pawn`, `skipper`, `admiral`, `collector`, `auditor` and `review`. The reserved authors SHALL be
`board`, `operator`, `cli` and `timer`. The launches SHALL be of type `pawn`, `outage`, `pass`,
`skipper`, `wake` or `review`, with the template `prompts/<type>.md`, except a
`review`, whose template the review profile of the repo names. csb MUST NOT read
`prompts/pr-pass.md`.

#### Scenario: Template of a pawn
- **WHEN** the operator launches a pawn on a task
- **THEN** csb renders `prompts/pawn.md`, and the file of `runs/` carries `pawn` in its name

#### Scenario: Pass launched from the page
- **WHEN** the operator launches the pass of the resident `lookout` from the page
- **THEN** the page calls `/api/residents/lookout/launch`, and csb renders `prompts/pass.md`

#### Scenario: Reserved id
- **WHEN** the registry declares a resident with the id `admiral` or `operator`
- **THEN** csb exits with code 2 and says that the id is reserved for the engine

#### Scenario: Template of a review
- **WHEN** the repo `main` carries `"review": { "template": "strict-review", "harness": "review" }` and the tick launches a review pawn on one of its PRs
- **THEN** csb renders `prompts/strict-review.md`, and the file of `runs/` carries `review` in its name

#### Scenario: Resident named like the review role
- **WHEN** `local/residents.json` declares a resident with the id `review`
- **THEN** csb exits with code 2 and says that the id is reserved for the engine: a `review-asked` wake is for the role, never for a resident

#### Scenario: Private template of the former pass
- **WHEN** `local/prompts/pr-pass.md` exists and the tick delivers an `unblock-asked` wake
- **THEN** csb renders `prompts/wake-events.md` and does not read `local/prompts/pr-pass.md`

### Requirement: Registry of residents
The registry SHALL be `residents.json`, with a list `residents`, a key `roles` (`collector`,
`auditor`) and a key `contract`. A resident SHALL carry an `id` and an `icon`, and MAY carry
`routine`, `creates_tasks`, `notes_signals`, `arbiter`, `launchable`, `pr_pass` and
`epics_need_operator`. The `id` SHALL be the displayed name: the registry MUST NOT accept a field
`name`.

#### Scenario: Unknown field of the registry
- **WHEN** an entry of `residents.json` carries `"name": "Reviewer"`
- **THEN** csb exits with code 2 and cites the unknown field `name`

### Requirement: Folders, files and keys
The root SHALL carry `residents.json`, `skills/`, `routines/` and `collectors/`, and `local/` SHALL
reproduce this layout. The assembled output SHALL be `out/skills/` and `out/routines/`. The lock of a
pass SHALL be `pass:<routine>`, and the outage of a collect `collect:<source>`.

#### Scenario: Registry read
- **WHEN** csb reads the registry
- **THEN** it reads `residents.json` and `local/residents.json`

#### Scenario: Failed collect
- **WHEN** the collector `demo` exits with code 1
- **THEN** the page displays the outage `collect:demo`

#### Scenario: Lock of a pass
- **WHEN** the resident `captain`, with the routine `captain`, starts a pass
- **THEN** it takes the lock `pass:captain`

### Requirement: Commands and config
The commands SHALL include `admiral`, `repos` and `pass`. The option for the notes of the operator SHALL be `--by-operator`. The config SHALL carry
`default_repo_dir`, `repos` (a repo carries `path` and `status`, with the value `home` or `guest`),
`admiral_pawn_mode` and `signals.agents`, and MUST NOT carry a team key. The declaration of the
harness SHALL carry `pawn` and `skipper`.

#### Scenario: Guest repo
- **WHEN** the config declares a repo `"status": "guest"`
- **THEN** `csb repos` lists it with the status `guest`

### Requirement: Variables of templates and due signals
The variables of the engine SHALL be in English: `{author}`, `{default_repo_dir}` (the path of the
default repo, value of the config key of the same name), `{epic_dir}`, `{base_branch}` and the other
names of the glossary. A due signal SHALL carry the key `reason`, with the value `resumed`, `backlog`,
`muted`, `weak` or `family`.

#### Scenario: Template of the skipper
- **WHEN** the config carries `"default_repo_dir": "~/code/app"` and the operator launches the skipper of the epic 46
- **THEN** the rendered prompt replaces `{default_repo_dir}` with the expanded path of `~/code/app` and `{epic_dir}` with the folder of the epic 46

### Requirement: Collector contract in English
A signal line of a collector SHALL carry `fingerprint` and `title`, and MAY carry `ref_url`,
`family` and `count`. A line `{"failure": "<reason>"}` SHALL make the collect incomplete.

#### Scenario: Unknown field
- **WHEN** a collector writes `{"key": "a:b", "title": "t"}`
- **THEN** csb counts the line as refused and cites the unknown field `key`

### Requirement: Terms of the wake events
The glossary SHALL carry the terms **wake event**, **tick**, **PR watch** and **pawn report**, and
the code, the docs and the page SHALL use them as is. The kinds of the engine for the facts of the
PR watch and of the pawn report SHALL be `watch` and `report`.

#### Scenario: Names in the code
- **WHEN** the code names these steps
- **THEN** the modules are `src/wakes.rs`, `src/watch.rs` and `src/reports.rs`, the table of the wake events is `wakes`, and the reserved event kinds are `watch` and `report`

#### Scenario: Meaning of the terms
- **WHEN** a doc uses a term
- **THEN** a wake event is a fact that gives work to an agent (a kind, a date, a task id or a PR URL), the tick is `csb tick`, the PR watch reads the PRs without a model, and the pawn report is the final answer of a pawn copied into its task

### Requirement: Terms of the PR review
The glossary SHALL carry the terms **review pawn**, **verdict** and **review profile**, and the
code, the docs and the page SHALL use them as is. The docs and the page MUST NOT use "health
score" for a review.

#### Scenario: Names in the code
- **WHEN** the code names these things
- **THEN** the module is `src/reviews.rs`, the table is `reviews`, the event kind of the task is `verdict` and the wake event kind is `pr-verdict`

#### Scenario: Meaning of the terms
- **WHEN** a doc uses a term
- **THEN** a review pawn is a session that the engine launches on one PR and one head sha, a verdict is `ok` or `gaps`, and a review profile is the template and the named argument list that a repo of the registry gives to its review pawns
