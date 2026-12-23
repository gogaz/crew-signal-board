# team Specification

## Purpose

Keep the engine free of personas: the list of the agents and their rights live in a configuration
file at the root, which the CLI and the page read without recompiling.

## Requirements

### Requirement: Registry of residents
csb SHALL read the list of residents from `residents.json` at the root, and from `local/residents.json`
merged by `id`. Each resident SHALL carry `id` (also the displayed name) and `icon`, and optionally
`routine`, `notes_signals`, `creates_tasks`, `arbiter`, `launchable`, `epics_need_operator`,
`pr_pass` (`unblock` only), `model`, `permissions` and `args`. Neither of the two files, or an invalid file, SHALL exit with code 2
and its path. A duplicate id SHALL be refused.

#### Scenario: Resident added without recompiling
- **WHEN** the operator adds a resident `newcomer` with `creates_tasks` and `notes_signals` to `residents.json`
- **THEN** `csb add --agent newcomer …` and `csb --author newcomer signal note …` succeed, and `/api/board` lists `newcomer` in `residents`

#### Scenario: Unknown agent
- **WHEN** an agent runs `csb add --agent unknown …`
- **THEN** csb exits with code 2

#### Scenario: Review pass of a former registry
- **WHEN** `local/residents.json` carries a resident with `"pr_pass": "review"`
- **THEN** csb exits with code 2, cites the file and the resident, and says that the review is a pawn of the engine (key `review` of a repo)

### Requirement: Rights read from the registry
The agent of a task SHALL be a `creates_tasks` resident, or `skipper`. The author of a signal note
SHALL be a `notes_signals` agent. Entering or leaving the pause of a task outside an epic SHALL be
allowed to an `arbiter` agent, in addition to the operator. An `arbiter` MUST NOT approve the plan
of an epic. The requirement "Resident of the unblock route" gives the right `pr_pass`.

#### Scenario: Current registry
- **WHEN** the board runs with `residents.json`
- **THEN** the residents, icons and rights of this file apply

#### Scenario: Right absent
- **WHEN** no agent carries `epics_need_operator`, and `captain` runs `csb epic validate` on an epic born from an agent
- **THEN** csb refuses with code 2: the arbiter approves no plan

#### Scenario: Arbiter pauses a task
- **WHEN** `captain` (arbiter) runs `csb pause 40` on the task 40, which is outside an epic
- **THEN** the task 40 is `paused`

#### Scenario: Arbiter pauses a subtask
- **WHEN** `captain` runs `csb pause 13` on the subtask 13 of the epic 12
- **THEN** csb refuses with code 2

### Requirement: Roles of the engine
`residents.json` SHALL accept `roles.collector` and `roles.auditor`, each `{ "icon" }`, non-empty.
The id of a role SHALL be its displayed name. A missing role SHALL take its neutral icon (🤖, 🔎). The
ids `pawn`, `skipper`, `admiral`, `collector`, `auditor`, `review`, `board`, `operator`, `cli` and `timer` SHALL be
refused as a resident id. `/api/board` SHALL serve `collector` and `auditor` under `roles`.

#### Scenario: Roles of the registry
- **WHEN** `residents.json` gives the icon 🕵️ to the role `auditor`
- **THEN** `/api/board` serves this icon under `roles.auditor`

#### Scenario: Role absent
- **WHEN** `residents.json` has no `roles`
- **THEN** `collector` carries 🤖 and `auditor` 🔎

### Requirement: Merge of the private registry
When `local/residents.json` exists, the registry SHALL be the merge of this file and of the registry
of the base. A resident of `local/` whose `id` exists in the base SHALL replace the resident of the
base as a whole, in its place. A new resident SHALL follow the residents of the base. A role of the
engine of `local/` SHALL replace the one of the base. The checks of the registry SHALL apply to the
merged registry.

#### Scenario: Private resident added
- **WHEN** the registry of the base carries `captain` and the registry of `local/` carries `scout`
- **THEN** `/api/board` lists `captain` then `scout` in `residents`

#### Scenario: Resident replaced
- **WHEN** the base gives the resident `captain` the icon 🧭 and `local/` carries a resident `captain` with the icon ⚓
- **THEN** the page displays ⚓, and the registry counts a single resident `captain`

#### Scenario: Two identical passes after the merge
- **WHEN** the base and `local/` each carry a different resident with `pr_pass: "unblock"`
- **THEN** csb exits with code 2 and cites `duplicate pr_pass unblock`

### Requirement: Private registry alone
When the registry of the base is absent and `local/residents.json` exists, csb SHALL read this file
alone. When both files are absent, csb SHALL exit with code 2 and the two paths.

#### Scenario: Entirely private registry
- **WHEN** `residents.json` does not exist at the root and `local/residents.json` is valid
- **THEN** `csb list` succeeds and `/api/board` lists the residents of this file

### Requirement: Contract named by the registry
The registry MAY carry `contract`, the name of the skill of the common contract of the residents. The
value of `local/` SHALL replace the one of the base. Without this key, no skill receives a contract.

#### Scenario: Registry without a contract
- **WHEN** neither registry carries `contract`
- **THEN** `csb skills sync` writes each skill without adding the text of another skill

### Requirement: Wake subscription of a resident
A resident of the registry MAY carry `wake_on`, a list of wake event kinds (spec `wake-events`),
and two booleans that are `false` by default: `wake_epics` and `wake_after_checks`. An unknown
kind, or a value of another type, SHALL be refused with code 2, with the path of the file and the
list of the kinds. The fields SHALL follow the merge of the private registry: the resident of
`local/` replaces the one of the base as a whole.

#### Scenario: Resident of the private folder subscribes
- **WHEN** `local/residents.json` adds the resident `scout` with `"wake_on": ["pr-merged"]`
- **THEN** a merged PR of a simple task records a pending wake for `scout`, without recompiling

#### Scenario: Base registry
- **WHEN** the board runs with the `residents.json` of the root alone
- **THEN** no resident carries `wake_on`, and only addressed events record a wake

#### Scenario: Unknown kind
- **WHEN** a resident carries `"wake_on": ["deploy"]`
- **THEN** csb exits with code 2, cites the file and `deploy`, and lists the event kinds

#### Scenario: Wait flag of another type
- **WHEN** a resident carries `"wake_after_checks": "yes"`
- **THEN** csb exits with code 2 and cites the file

### Requirement: Resident of the unblock route
The route `unblock` SHALL queue a wake for the resident whose `pr_pass` is `unblock`, and the event
of the task SHALL carry this name as its type. The route `review` SHALL wake no resident.

#### Scenario: Unblock route
- **WHEN** the resident `unblocker` carries `"pr_pass": "unblock"` and the operator clicks 👊 on the `in-review` task 40
- **THEN** `unblocker` has one pending wake of kind `unblock-asked`, no pass starts in the request, and the task 40 carries an event of type `unblock`

#### Scenario: Registry without the right
- **WHEN** no resident carries `pr_pass` and the operator clicks 👊
- **THEN** the API answers 404 and records no wake

#### Scenario: Review route
- **WHEN** the operator clicks 👅 on the `in-review` task 40
- **THEN** no resident has a new pending wake, and one `review-asked` wake is pending for the role `review`

### Requirement: Right without effect
The registry SHALL still accept the key `epics_need_operator` on a resident. The engine MUST NOT
read it: the plan of every epic is approved by the operator only.

#### Scenario: Private registry with the old right
- **WHEN** `local/residents.json` carries a resident with `"epics_need_operator": true`
- **THEN** `csb list` succeeds, and the plan of an epic that this resident creates is approved as the plan of any other epic

### Requirement: Settings of an agent
A resident, `roles.pawn`, `roles.skipper` and `roles.review` MAY each carry `model` and `permissions` (names of
the harness file, else `default`) and `args` (extra arguments, a list). Every session that csb
launches for this agent SHALL use them. The role `pawn` SHALL serve the local and the cloud pawns; the
cloud SHALL take its model only.

#### Scenario: Resident with a model
- **WHEN** `lookout` carries `"model": "strong"` and an event wakes it
- **THEN** its session runs with the arguments of `strong` and the permissions `default`

#### Scenario: Model of the pawns
- **WHEN** `roles.pawn` carries `"model": "strong"`
- **THEN** a local pawn and a cloud pawn both run with the arguments of `strong`

#### Scenario: Skipper with its work folder
- **WHEN** `roles.skipper` carries `"args": ["--add-dir", "{epic_dir}"]`
- **THEN** a skipper gets `--add-dir <its work folder>`

### Requirement: Permissions of the reviews
The role `review` SHALL name its `permissions` when a repo carries a review profile. csb MUST NOT
launch a review pawn with `default` in their place: the launch SHALL exit with code 2.

#### Scenario: Permissions not chosen
- **WHEN** a repo carries a review profile and `roles.review` has no `permissions`
- **THEN** no review pawn starts, and the error cites `roles.review.permissions`
