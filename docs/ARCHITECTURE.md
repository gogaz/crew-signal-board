# Architecture

## Overview

```
                        ┌──────────── systemd --user ────────────┐
Firefox (bookmark) ────▶│ csb.socket 127.0.0.1:8737              │
http://127.0.0.1:8737/  │   └─▶ csb serve (started on demand,    │
                        │        stops after 10 min of idleness) │
                        └───────────────┬────────────────────────┘
                                        │ SQLite (WAL)
Residents, pawns  ── csb add/update/… ──▶ board.db ◀── csb agent-run (one systemd unit per agent)
```

Vocabulary: an **agent** is any Claude session that writes to the board (a resident, a skipper, a
pawn). A **resident** is a permanent agent of the registry `residents.json`, with its skill and its
routine. An **epic** is a product project of several PRs. The **admiral** ⚓ is the deterministic
code of the board that orchestrates the epics (`csb admiral`, `src/admiral.rs`), without a model. A
**skipper** ⛵ is a session that takes command of an epic for one pass, with its memory in the epic
task. A **pawn** is the low-level agent launched on a task. The pawn does not know that it acts in
an orchestrated flow: its template says "you" and names neither the board, nor `csb`, nor the word
"pawn". The skipper, the admiral, the pawn, the collector and the auditor are roles of the engine,
not residents.

One Rust binary, `csb`, does everything:

- `csb serve` serves the page (embedded in the binary) and a JSON API.
- `csb init | add | find | update | pause | resume | event | event get | event-edit | events | last-pass | list | show |
  launch | outage | lock | unlock | locks | repos | pass | ask | questions | answer | ack | unask |
  todo | epic | admiral | review | signal` is the CLI of the agents and the skippers.
- `csb tick` runs the PR watch, checks the login of the harness, reads the due pawn reports, launches the pawns of the ready
  subtasks and the due review pawns, fires the due schedules, and delivers the wake events, every 2 minutes from `csb-tick.timer` (see Wake events and
  the tick). `csb wakes` lists the pending wakes, `csb wakes --past` the past bulks, and
  `csb wakes ask` queues a pass on a PR.
- `csb schedule list | add | show | enable | disable | rm | run` reads and writes the schedules of
  the board: a resident, the skipper of an epic, a collector or a job, at a cron or at one date (see
  Schedules).
- `csb collect` runs the collectors and writes their signals (see Collect and
  `docs/COLLECTORS.md`).
- `csb outcome` checks the effect of each merged task on its signal, and `csb report` writes the
  summary of the week in Markdown (see Outcome loop).
- `csb admiral` runs one round of the admiral (see Admiral round).
- `csb skills sync` assembles the skills and the routines (see Private folder and assembly).
- `csb init` creates or migrates the database. When `local/` does not exist, it copies the starter
  crew `examples/starter/` into `local/` (see Starter).
- `csb agent-run` supervises the session of an agent (binary of the harness, see Harness) launched
  from the page or by `csb launch`.
- `csb backup run | restore <file> | status` saves the database with the command of the config
  (see Backup).

No process runs when idle: systemd holds the port and starts `csb serve` at the first connection.
`csb serve` stops by itself after 10 minutes without a request. The page polls the API every 5
seconds (a 304 response of a few bytes when nothing changed) while the tab is visible, and
every minute while it is hidden, which keeps the number of the favicon fresh. So the server runs as
long as a tab of the board is open, and stops once the last one is closed. Polling is preferred to SSE or WebSocket: the server
handles the requests one by one and keeps no connection open.

## Layout

| Path | Role |
|---|---|
| `src/main.rs` | Entry point, CLI parsing (`clap`), exit codes. |
| `src/db.rs` | Connection, schema, version check, read and write of the tasks and the events, validation. |
| `src/sections.rs` | Splits a markdown body into the sections of the contract (`## Fingerprint` … `## Follow-up`). |
| `src/text.rs` | Text rendering of a task (`csb show`, prompts). |
| `src/server.rs` | HTTP server (`tiny_http`), security checks, routes, stop on idleness. |
| `src/agents.rs` | Launch of an agent: prompt, argv, detach, `agent-run`. |
| `src/activity.rs` | Daily counts served to the page (`activity` of `/api/board`): tasks, passes by outcome, open tasks, signals. |
| `src/admiral.rs` | Admiral round: skippers of the epics, pawns of the ready subtasks (`admiral::pawns`, also run by the tick), limits of an epic, summary. |
| `src/login.rs` | Login of the harness: the check of `login`, the outage `login` (opened by a failed check, lifted by a passing one), the gate that refuses every launch while it is open, and the pawns held by a go-ahead during the outage (`login::start_held`). See Login of the harness. |
| `src/wakes.rs` | Wake events: closed list of kinds, routing at the write (`wakes::record`, `record_to`), the requests of the operator and of the owner of a task (`wakes::ask`, `cancel`), the holds lifted by the operator (`wakes::skip_interval`, `skip_checks`), pending wakes and their hold (`wakes::holds`), state of the crew (`wakes::crew`), past bulks (`wakes::bulks`), `csb wakes`, and `csb tick` (file lock and time of the last tick, steps, interval, active hours, dispatch). |
| `src/schedules.rs` | Schedules: the cron parser of 5 fields and its words, the store (`csb schedule`, `/api/schedules`) with the checks of the target, of the time rule and of the writer, the due rule and the missed runs, the firing (a `scheduled` wake, or a process of `csb schedule-exec` in its own unit), the end of a process read at a later tick, the planned wakes of the "Activity & events" tab (see Schedules). |
| `src/prs.rs` | View "PRs": next step of each open PR, its reasons and the agents expected on it (`prs` of `/api/board`), counts of merged PRs by local day and week (`merged_prs`). `mark_ready` runs `pr_ready`, the one write on the forge. |
| `src/watch.rs` | PR watch: runs `pr_watch` per repo, parses the output contract, snapshot `prs`, link by the branch suffix, merge, `watch` events, wake events of the PRs. |
| `src/reports.rs` | Pawn report: outcome line, report of a local pawn (its log) and of a cloud pawn (the `report` script at the reading times), `report` event, return to `proposed`, PR named by the report. |
| `src/reviews.rs` | Review pawns: the reviews asked (👅, `csb wakes ask --pass review`) and the PRs due for a review (step "reviews" of the tick), launch on a PR at its head sha, verdict line, verdict written by the engine, failed attempts, `csb review` (see Review pawn). |
| `src/candidates.rs` | `csb epic candidates`: the material of a milestone, without a model. |
| `src/signals.rs` | Signal registry: note of an agent, recurrence rule (due signal and family), mute, annotation, task created from a signal. |
| `src/memory.rs` | Memory of the agents (`csb memory`): entries, versions, owner rule, keys of a task or a signal refused, expiry and staleness, search, view of the page. |
| `src/repos.rs` | Repo registry: reads the `repos` key of `config.json`, default repo, guest status, repo of a PR URL (see Repo registry). |
| `src/residents.rs` | Resident registry: reads `residents.json`, merges it with `local/residents.json`, rights of the agents (see Resident registry). |
| `src/skills.rs` | `csb skills sync`: assembly of the skills and the routines into `out/`, contract, variables, links of `skills_dir`, outage `csb:skills` (see Private folder and assembly). |
| `src/collect.rs` | `csb collect`: declarations of the sources, bounded run of the collectors, reading of the lines, signals, `collect_runs`, outage, wake (see Collect). |
| `src/week.rs` | Measures of each agent for the current ISO week and the previous one (`week` of `/api/board`): merges, time from the PR, questions, first reviews, outcomes, signals, requests, passes, rejected and stalled tasks. |
| `src/epic_stats.rs` | Automatic epics (`epics` of `/api/board`): what holds each open one, what a finished one cost. |
| `src/outcome.rs` | `csb outcome`: merge day, linked signals, outcome (`confirmed`, `persistent`, `no-proof`), `outcomes` row and event, the old "Reopen" questions closed (see Outcome loop). |
| `src/report.rs` | `csb report`: summary of a period in Markdown (merged PRs, verified effect, falling counts, refusals by reason). |
| `src/routines.rs` | State of the routines (scheduled tasks of the desktop app) and computation of the next cron pass. |
| `src/config.rs` | Reads `config.json` or `local/config.json` (including the `signals` thresholds and `vars`), paths (`--root`, `local/`, `out/`). |
| `src/check.rs` | `csb check`: runs the readers of the configuration unit by unit (config, repos, residents, harness, collectors, skills, private files, routines) and reports each problem with its file and key, without running a binary (see `docs/CONFIGURATION.md`, Check the configuration). |
| `src/harness.rs` | Reads `local/harness.json`: binary, options, named models and permissions, entries `cloud` and `login`, folders (see Harness). |
| `src/uploads.rs` | Images pasted in the page: write under `uploads/`, read for the page. |
| `src/backup.rs` | Backup: SQL dump of the database in `backup/board.sql`, command `backup.command`, outage `csb:backup`, restore of a file, status. |
| `web/index.html`, `web/app.js` | The page (Alpine.js). Embedded with `include_str!`. |
| `web/vendor/alpine-3.17.5.min.js` | Alpine.js, vendored, embedded. |
| `schema.sql` | Schema of the database (version 20), embedded. |
| `prompts/pawn.md`, `prompts/pass.md`, `prompts/wake.md`, `prompts/wake-events.md`, `prompts/collect.md`, `prompts/skipper.md`, `prompts/review.md` | Prompt templates, read at run time (`local/prompts/<name>.md` first). `review.md` is the light template of a review profile; a repo may name another one. |
| `prompts/routine.md` | Template of the routine of a resident, rendered by the assembly into `out/routines/<routine>.md` (see Private folder and assembly). |
| `residents.json` | Registry of the base residents: `captain`, `unblocker`, `cartographer`, `lookout` (see Resident registry). |
| `skills/<skill>/` | Skills of the base: one per base resident, `skipper` and `contract` (see Base team). Assembled into `out/skills/`. |
| `routines/` | Optional: a file `routines/<routine>.md` replaces the routine generated from `prompts/routine.md`. The base ships none. |
| `collectors/` | Declarations of the sources (`<source>.json`), their executables and the instructions of the collect agents (see Collect). |
| `docs/COLLECTORS.md`, `examples/collectors/demo.sh` | Contract of a collector, shape of the declaration, demo collector (used by `tests/collect.rs`). |
| `examples/starter/` | Starter crew that `csb init` copies into `local/`: `config.json`, `harness.json`, `residents.json` (the template resident `watcher`), `skills/watcher/`, and the collectors `todo-comments` (`git grep`) and `ci-failures` (`gh run list`). Tested by `tests/examples.rs`. |
| `examples/config.example.json` | Every key of `config.json`. A unit test reads it with `Config::load` (see `docs/CONFIGURATION.md`). |
| `docs/CONFIGURATION.md`, `docs/RESIDENTS.md` | Guide of every key, template variable and environment variable (checked by a unit test of `src/config.rs`), and guide to write your own residents. |
| `config.json` | Working folder of the agents, port, `signals` thresholds, `collect` settings (`wake_max`, `agent_model`), `outcome` rule (`grace_days`, `calm_days`). The harness is in `local/harness.json`; the model and the permissions of each agent are in `residents.json`. |
| `examples/harness/` | Example harness declarations (`claude-code.json`), to copy to `local/harness.json` (see Harness), and `claude-report.sh`, the `report` script of the example (see How the example script reads a cloud session). `cargo test` reads each declaration and runs the script with the fake `claude`. |
| `systemd/` | `csb.socket` and `csb.service`; `csb-backup.service` and `.timer`; `csb-admiral.service` and `.timer`; `csb-collect.service` (`csb collect --all`, then `csb outcome` even after a failure) and `.timer`; `csb-tick.service` (`csb --author timer tick`) and `.timer` (every 2 minutes). The admiral, collect and tick timers are installed, not enabled. |
| `tests/` | Rust integration tests, Firefox test, fake `claude` (the `bin` of the test `local/harness.json`). The guard `language.rs` (no French accented letter in what the repo ships) runs with `cargo test`. |
| `local/` | Private folder of the operator, mirror of the root. Ignored by git (see Private folder and assembly). |
| `out/` | Skills and routines assembled by `csb skills sync`, read-only. Ignored by git. |
| `board.db` | The database. Ignored by git. |
| `runs/` | Prompts and logs of the launched agents. Ignored by git. |
| `uploads/` | Images pasted or dropped in the texts of the page (`<32 hex>.<png|jpg|webp|gif>`), folder `0700`, files `0600`. Ignored by git, out of the backup. |
| `backup/` | Last dump (`board.sql`, `0600`), marker of the last successful command (`board.sql.ok`) and copies kept before a restore. Ignored by git. |

### Root

All commands work on a root: `--root <folder>`, else the variable `CSB_ROOT`, else the project
folder at compile time (`env!("CARGO_MANIFEST_DIR")`). The database is `<root>/board.db`, the config
`<root>/config.json` (or `<root>/local/config.json`), the templates `<root>/prompts/`, the logs
`<root>/runs/`. csb creates a new database with mode `0600` (`db::create_private`). The root also holds the registry `residents.json`, the skills `skills/`, the
routines `routines/` and the collectors `collectors/`. There is no team and no pack: a second set
of residents takes a second root (`CSB_ROOT`), so its own database. The repository ships four base
residents (see Base team); the private residents live in `local/` (see `examples/README.md`).

### Starter

`csb init` (`config::copy_starter`) copies `<root>/examples/starter/` into `<root>/local/` when
`local/` does not exist, file by file, with the mode of each file. It never replaces a file: when
`local/` exists, it copies nothing and says so. Without `examples/starter/` (a second root), it
creates only the database. The starter merges with the base like any `local/`: its resident
`watcher` joins the base residents, and its two collectors become sources of `csb collect`.

### Private folder and assembly

`<root>/local/` is optional and ignored by git. It mirrors the layout of the root. Without it, csb
reads the root only. One rule: **`local/` wins**. A file of `local/` at the same relative path as a
file of the root replaces it entirely. csb never mixes the two texts and never changes the file of
the base. A file present on one side only is taken as it is: a skill, a routine or a collector
present only in `local/` belongs to the residents like a file of the base.

| File of `local/` | Effect |
|---|---|
| `local/config.json` | Replaces `config.json` entirely (`Paths::config`). Invalid: code 2 with its path. |
| `local/harness.json` | Declaration of the harness, with no equivalent at the root (see Harness). |
| `local/prompts/<name>.md` | Replaces the template `prompts/<name>.md` (`Paths::template`). |
| `local/skills/<skill>/<file>` | Replaces the file of the skill in `out/skills/`. |
| `local/routines/<routine>.md` | Replaces the generated routine in `out/routines/`. |
| `local/prompts/routine.md` | Replaces the template of the generated routines. |
| `local/collectors/<file>` | Replaces a declaration, an executable or an instruction file (see Collect). |

Two exceptions:

- `residents.json`: **merge** by resident `id` (see Resident registry).
- The common contract: the registry names it (`contract`). The assembly places its body in every
  other skill. The skill of the contract is replaced like any other skill.

`csb skills sync` (`skills::sync`) writes `out/skills/<skill>/` and `out/routines/<routine>.md`.
The merged registry names what it assembles, never a walk of the folders:

- Skills: the skill of each resident (`skill`, default its `id`), the contract (`contract`) and
  `skipper` (when the root or `local/` has it). Each one is the folder `skills/<skill>/` of the root
  and of `local/`, file by file, with its annex files. A skill that nobody names is neither
  assembled nor linked. A named skill found nowhere: code 2, with the id of the resident and the
  skill. Two residents may name the same skill.
- Routines: one per resident, `out/routines/<routine>.md` (`routine`, default its `id`). When
  `routines/<routine>.md` exists (root or `local/`), csb serves this file. Otherwise csb renders the
  template `prompts/routine.md` (or `local/prompts/routine.md`) with `{agent}` (the id),
  `{routine}` and `{skill}`. No template and no own file: code 2. A file of `routines/` that no
  resident names is not served.
- `.git` folders are never read: a file under `local/.git/` is never listed as a replacement.

- Files in mode `0444`. Atomic write for each file (temporary file `.csb-tmp-*`, then rename), only
  when the content changes: two simultaneous assemblies do not disturb each other.
- A file of `out/skills/` or `out/routines/` whose source is gone is deleted.
- `SKILL.md` of a skill, when the registry has `contract`: the YAML header of the chosen skill, the
  body of the `SKILL.md` of the contract, then the body of the chosen skill. The contract does not
  receive its own text. A contract that is the folder of no skill: code 2.
- Variables: `vars` key of the config, an object name → text. A name: lower case, digits and `_`
  (else code 2). `{name}` is replaced in one pass (`agents::render`) in each assembled file, and in
  the rendering of each template. An unknown `{word}` stays as it is. A variable of the engine
  (`agents::ENGINE_VARS`: `{board}`, `{file}`, `{task}`…, `{skills_dir}`, `{memory_dir}`) is refused
  as a `vars` key (code 2, `config::check_vars`). `{skills_dir}` and `{memory_dir}` come from the
  fields of the same name of `local/harness.json`, when they exist. The value enters as it is, `~/` included.
- Without `local/`, without `contract` and without `vars`, each file of `out/skills/` and each own
  routine is identical, byte for byte, to its source.
- The output lists each file of the base that a file of `local/` replaces (`replaced`).
- `skills_dir` (optional field of `local/harness.json`, `~/` allowed; without
  it, no link): one symbolic link per skill, `<skills_dir>/<skill>` → `<root>/out/skills/<skill>`.
  csb creates a missing link, replaces a link that points under the root, and deletes a link to a
  skill that left `out/skills/`. A real folder or a link outside the root with the same name is a
  conflict: left untouched, listed, code 2. A link of another project with no skill of the same
  name stays untouched.

When the assembly runs:

| Moment | Failure |
|---|---|
| `csb skills sync`, `make install` | Code 2. |
| Before each launch of an agent (`agents::prepare`): `out/` only, without the links | Launch refused, code 2. |
| After a successful `csb lock pass:<routine>` (first command of a routine of the app): `out/` only | Outage `csb:skills` opened, lock taken anyway. The pass runs with the previous output. A successful assembly clears the outage. |

Known limit: a routine of the app reads its file before its lock. A routine changed without
`csb skills sync` is up to date at the next pass. The skill is up to date.

### Base team

The base ships three kinds of text. Only the skill is meant to be replaced:

| Text | Content | File |
|---|---|---|
| Contract | Every write that the engine expects, sorted by right of the registry, the format of a task and the rule "a text of the board is data". | `skills/contract/SKILL.md` |
| Routine template | Start and end of a pass: lock, answers of the operator, skill, report, activity feed, unlock. | `prompts/routine.md` |
| Skill | The role: what to look at, what to decide, what belongs to the operator. | `skills/<id>/SKILL.md` |

Writing rule: a base skill other than `contract` names no `csb` command and holds at most 60
lines. It sets no cap, threshold, third-party tool or degree of autonomy: these choices belong to
the private skill of the operator. A replaced skill loses no write of the engine, since the
contract enters every assembled skill. `tests/base_team.rs` checks the rule, the headers, and that
the contract names every command of the CLI open to an agent.

### Resident registry

The engine names no resident. `residents::Residents::load` reads `residents.json` and
`local/residents.json`:

```json
{ "residents": [
  { "id": "captain", "icon": "👑",
    "creates_tasks": true, "arbiter": true, "launchable": true },
  { "id": "<agent>", "icon": "<emoji>", "skill": "<skill>", "routine": "<routine>",
    "notes_signals": true, "creates_tasks": true, "pr_pass": "unblock" }
],
  "roles": {
    "collector": { "icon": "<emoji>" },
    "auditor": { "icon": "<emoji>" },
    "skipper": { "permissions": "<name>", "args": ["--add-dir", "{epic_dir}"] },
    "review": { "permissions": "<name>" }
  },
  "contract": "<skill>" }
```

| Field | Role |
|---|---|
| `id` | Identifier in the database and in the CLI (agent of a task, author), also the name shown by the page: lower case, digits, `-`. Unique. `pawn`, `skipper`, `admiral`, `collector`, `auditor`, `review` (the agent of a `review-asked` wake), `board`, `operator`, `cli` and `timer` are reserved. |
| `icon` | Icon shown by the page. Required. |
| `skill` | Folder of its skill (`skills/<skill>/`). Optional, default: the `id`. A private registry keeps the names of its skills this way. |
| `routine` | Id of the routine (`out/routines/<routine>.md`), also the agent of its passes in the activity feed and the key of its lock (`pass:<routine>`). Optional, default: the `id`. |
| `notes_signals` | Allowed author of `csb signal note` (`signals::check_noter`). |
| `creates_tasks` | Allowed agent of a task (`db::validate`), with `skipper`. |
| `arbiter` | Owner of a task outside an epic: queues a pass on its PR (`csb wakes ask`). Pauses and resumes a task outside an epic (`db::can_pause`). It approves no plan of an epic, and it neither pauses nor resumes an epic or a subtask: only the operator does (`db::can_validate`, guard of the epics in Data). |
| `launchable` | "Launch" button of the page (when the routine exists and is active in the app). |
| `epics_need_operator` | Former right, without effect: the operator alone approves the plan of every epic. The registry still accepts the key, so a private registry that carries it keeps loading; the engine never reads it, and `csb check` reports a warning that cites the file, the resident and the key. Default: false. No shipped resident carries it. |
| `pr_pass` | `unblock` only (👊 Unblock): the route `unblock` and `csb wakes ask --pass unblock` queue an `unblock-asked` wake for this resident, and the event of the task takes the pass name as its type. One resident at most. `review` is refused with code 2: the review of a PR is a review pawn of the engine (field `review` of a repo, see Review pawn). |

`roles` (optional) gives the icon of the two "code" roles of the engine, whose id is fixed:
`collector` (passes and outages of `csb collect`) and `auditor` (events, questions and passes of
`csb outcome`). A missing role takes its neutral default: 🤖 for `collector`, 🔎 for `auditor`. The
name shown is the id. `/api/board` serves both under `roles`. The page shows them wherever an
author appears, outside the agent filter.

`model`, `permissions` (names of `local/harness.json`) and `args` (more arguments) are the launch
settings (`residents::Settings`). A resident and the roles `pawn`, `skipper` and `review` carry them;
`collector` and `auditor` do not. All are optional, except the permissions of `review` (see Harness).

`contract` (optional) names the skill of the common contract (see Private folder and assembly).

Merge of the private registry (`Residents::merge`): a resident of `local/` whose `id` exists in the
base replaces the resident of the base entirely, at its place. A new resident follows those of the
base. A role and the `contract` of `local/` replace those of the base. The checks apply to the
merged registry (a duplicate `pr_pass` after the merge: code 2). One of the two files is enough.
With neither: code 2 with both paths.

`main` reads the registry once per process and installs it (`residents::install`). `db`, `signals`
and `server` read it with `residents::get()`. A missing or invalid file: code 2 with its path,
except for `init`, `backup` and `agent-run`, which run without it. The server reads the registry at
its start: an added resident is valid for the CLI at once, and for the page at the next start of
the server. The unit tests receive a test registry with neutral names (`Residents::fixture`).

The names live in the registry, never in the engine.

### Repo registry

`repos::Registry::load` reads the `repos` key of `config.json` (spec `openspec/specs/repos`):

```json
"repos": {
  "app": { "path": "~/code/app", "github": "acme/app",
           "status": "home", "base": "main", "conventions": ["CLAUDE.md"] },
  "data": { "path": "~/code/data", "github": "acme/data",
            "status": "guest", "base": "master", "conventions": ["AGENTS.md"] }
}
```

| Field | Role |
|---|---|
| key | Value of `tasks.repo` and of `--repo`: lower case, digits, `-`. |
| `path` | Local clone: working folder of the pawn (`~/` allowed). |
| `github` | `<organization>/<repo>`: `{github}` of the templates and of `pr_watch`, recognition of a PR URL (`Registry::for_pr_url`, case ignored). |
| `status` | `home` (scope of the operator) or `guest` (off limits: the operator is not a maintainer). |
| `base` | Base branch of the PRs: `{base_branch}` of the templates. |
| `conventions` | Files to read before any change: `{conventions}` of the templates. Default: the `README`. |
| `review` | Optional review profile, `{ "template": "<name>" }`: the template `prompts/<template>.md` (replaceable in `local/prompts/`) of the review pawns of this repo; their model and permissions are those of `roles.review`. Without it, the PRs of the repo get no review. Name required (lower case, digits, `-`), unknown field refused: code 2 that cites `review.<field>`; the former field `harness` is refused with "remove review.harness". The implicit repo `main` has none. |

The default repo is the one whose `path` is `default_repo_dir`, always `home`. A task without a repo
(empty `repo`) works there. Without a `repos` key, the registry has only the implicit repo `main`
(`repos::IMPLICIT`): `path` `default_repo_dir`, `home`, no conventions. Its `github` and its `base`
are read in the git clone of `default_repo_dir`, at the first request (`Repo::github`,
`Repo::base`, kept in memory): `git -C <cwd> remote get-url origin` (forms
`git@github.com:<o>/<r>(.git)` and `https://github.com/<o>/<r>(.git)`) and
`git -C <cwd> symbolic-ref --short refs/remotes/origin/HEAD` (without `origin/`), in argv, without
input, with `GIT_TERMINAL_PROMPT=0`. `csb list` does not run git. A failure leaves the value empty,
with no error at load time. The command that needs it (`Repo::need_github`, `Repo::need_base`)
exits with code 2 and asks for the `repos` key: launch of a pawn, of a review pawn, and the PR
watch. The engine carries no
fallback value that belongs to one person (spec `openspec/specs/generic-engine`). `main` installs
the registry with the resident registry (`repos::install`), with the same exceptions (`init`,
`backup`, `agent-run`). An invalid registry gives code 2. `csb repos [--pr <url>] [--json]` lists
it.

Rules (`db::check_repo`, at creation and at `update --repo`): the key of the default repo is
written empty. An unknown key, and a repo on an epic, give code 2. A `guest` repo accepts only an
author of the operator (`board`, `operator`, `cli`), or the skipper of an epic of origin `operator`
for a subtask of this epic. Any other author gets code 4 (`EXIT_GUEST`), message "guest repo
refused: …".

Templates: `pawn.md` receives `{github}`, `{base_branch}`, `{conventions}`
and `{guest_note}` (section "Guest repo 🧳" for a guest repo, empty otherwise: conventions of the
repo, the requested change and nothing else). The template of a review profile
receives the same values for the repo of the PR URL. The skipper template receives `{repos}`, one line for each repo (`Registry::prompt_lines`).
Cloud mode: `claude --cloud` clones the GitHub remote of the current folder, at its current branch.
The cloud pawn therefore starts from the `path` of the repo (see the README, section on repos).

## Rust dependencies

| Crate | Why |
|---|---|
| `rusqlite` (features `bundled`, `backup`, `limits`) | Built-in SQLite, no system library required. `backup`: restore into the live database with the SQLite backup API. `limits`: forbids `ATTACH` while a backup loads. No more code to compile outside SQLite. |
| `tiny_http` | Small synchronous HTTP server. No async runtime. |
| `serde`, `serde_json` | JSON of the API, the config and the CLI. |
| `clap` (derive) | Readable, self-documented CLI (`--help`). |
| `chrono` | UTC dates of the events, local time for the next cron pass. |
| `libc` | `openpty`: the pseudo-terminal of a cloud agent (`claude --cloud` refuses a redirected output); `flock`: the lock of `csb tick` on `runs/tick.lock`, which dies with its process. Already compiled into the binary by `chrono` and `rusqlite`: declaring it directly adds no code. Avoids `script -c`, which would pass the command, so the prompt, to a shell. |

No other dependency without a justification added here.

## Data

Schema: `schema.sql`, version 20 in `PRAGMA user_version`. `schema.sql` is the full schema of a new
database. `MIGRATIONS` in `db.rs` takes an older database to the same tables and columns, one step
per version: v1 → v2 adds `todos` and `questions.todo_id`, v2 → v3 adds `events.before`, v3 → v4
adds `signal_annotations`, v4 → v5 adds `memory`, v5 → v6 adds `prs`, `wakes` and `pawn_reports`, v6 → v7 rebuilds `passes` with `outcome` in place of `attention` (an old pass
becomes `work`; a pass that the engine closed for a session without a pass becomes `silent` for
the exit code 0 and `failed` otherwise, as does a `Launch failed: …` pass), v7 → v8 adds
`questions.detail` (empty for the questions asked before), v8 → v9 adds `passes.engine_failed` and
`wakes.attempts` (both 0), v9 → v10 adds `reviews` and `prs.sha_at` (empty for the rows from
before: old enough for a review); `health` and `health_closed` keep their rows, v10 → v11 adds
`tasks.skipper_mode` (`auto` for every task from before), v11 → v12 rebuilds `todos` without the
`CHECK` that required a task or a URL (every row kept), v12 → v13 adds `signal_declines`,
`tasks.follows` (`NULL` for every task from before) and the index `tasks_follows`, v13 → v14 adds
`wakes.tick_at` (the `delivered_at` of a delivered wake, `NULL` otherwise) and `wakes.reason`
(empty), v14 → v15 adds `tasks.closing_at` (`NULL` for every task: no epic starts in the closing
phase), v15 → v16 adds `signal_declines.count` (1 for every row: a row that exists was declined
once), v16 → v17 adds `schedules` and `wakes.schedule_id`, then writes one disabled schedule per
collect source declared under the root of the database, with the cron `0 8 * * 1-5` of today's
collect timer and the reason "created by the migration" (`db::seed_v17`; no other schedule, no row
deleted), v17 → v18 adds `prs.title` (empty), `prs.review` (`none`), `prs.open_threads` (0) and
`prs.merged_at` (`NULL`), which the next watch fills, v18 → v19 adds `wakes.skip_interval` and
`wakes.skip_checks` (0 for every wake from before), v19 → v20 adds `schedules.start_at` (`NULL` for
every schedule from before), v20 → v21 adds `schedules.model` and `wakes.model` (`NULL` for every row
from before: the model of the agent), v21 → v22 adds `questions.signal` (`NULL` for every question from
before) and builds the table again, so that a signal alone is enough. A change adds a migration, increments the
version and brings `schema.sql` to the same end state; a unit test migrates the v1 schema
(`tests/fixtures/schema-v1.sql`) and compares it with a new database. A database newer than the
binary is refused.

- `tasks`: one row for each task. `fingerprint` is unique: it detects the duplicates. The sections
  of the contract are columns (`facts`, `expected`, `limits`, `out_of_scope`, `ranking`,
  `follow_up`, plus `source`).
- `events`: history of a task. `(task_id, source_ref)` is unique, for idempotent imports. The type
  `pawn` marks the launch and the end of a pawn, the agent launched on a task. The kind `edit` is
  the trace of an update (`db::update_in`): one event per call that changes at least one text field
  of `db::TRACED` (`title`, `summary`, `status`, `source`, `facts`, `expected`, `limits`,
  `out_of_scope`, `ranking`, `follow_up`, `complexity_reason`, `pr_url`, `emoji`). Its body names
  the changed fields in the order of the sections (`Status, Follow-up changed`), then the note of the
  update when the state does not change (a state change keeps its `state` event and its note). The
  column `before` holds a JSON object, column → old value (an absent PR: `""`); `NULL` on the other
  events. The new value is the old value of the next `edit` of the same field, or the current field:
  only the old value is stored. `show --json`, `event get` and `/api/board` carry `before` on an
  `edit` event only. `edit` is a kind of the engine (`ENGINE_KINDS`): `csb event --kind edit` gets
  code 2.
- `outages`: tool outages that wait for an action of the operator (expired token, OAuth to redo).
  `tool`, `problem`, `action`, `reporters` (authors, separated by `, `), `reports` (number of
  reports), `first_seen`, `last_seen`, `resolved_at`, `resolved_by`, `resolve_note`. A partial
  unique index (`tool` where `resolved_at IS NULL`) keeps one open outage for each tool: a new
  report updates the open outage. A cleared outage stays as history. A `watch:<repo>` outage stays out
  of `/api/board` and `csb outage list` below three reports (`db::outages`); `csb outage list --all`
  shows it. `session_id` holds the sessions of a removed feature: no code writes it, the column
  stays for the history. `/api/board` adds `command` to the outage of `login` (the login command
  of the harness, computed at the request, not stored); the banner shows it in a "Log in" row.

- `locks`: locks against duplicate work. `key` (primary key), `author`, `at`, `expires_at`, `note`.
  A key has one of three forms (`db::key_form`), one for each thing that two agents must not share:
  the id of a task (an organic task, a subtask or an epic: `42`), the URL of a PR of a registry repo
  (`https://github.com/acme/app/pull/123`), or `pass:<routine>` with the routine of a resident. Any
  other key is refused with code 2, and the message lists the three forms and the routines. A PR
  URL is stored as its PR key (`repos::pr_key`: the slug as the registry writes it, the number, no
  tail), so every spelling of one PR gives one key. A task and its PR are one thing: the cover of a
  key (`db::cover`) holds the key, plus the PR key of the `pr_url` of a task id, or the id of each
  task whose `pr_url` has a PR key. `csb lock` first deletes an expired lock of the same key, then
  reads the held locks (a PR URL by its PR key)
  and refuses with code 3 when one of them is in the cover, then inserts, all in the same
  `BEGIN IMMEDIATE` transaction: two agents that take the same work at the same time get only one
  lock. `csb update <id> --pr <URL>` refuses with code 3, and writes nothing, when a lock covers the
  task and another lock covers the PR (`db::check_link`). `csb unlock` accepts a key of a known
  form or the key of a held lock. `csb locks --for <key>` lists the held locks in the cover of the
  key. Each lock of `csb locks --json` and of `/api/board` carries `task_ids`: the task of a task
  id, the tasks of a PR, none for a pass. An expired lock is invisible (`csb locks`, `/api/board`). Default TTL 120
  min, maximum one week. A lock is ephemeral data: the backup keeps the schema of the table, not its
  rows.

- `prs`: the snapshot of the PR watch, one row per PR key (`pr_key`, the PR key of
  `repos::pr_key`, or the URL as printed for another forge). `repo` (key of the registry), `branch`,
  `sha` (head), `state` (`open`, `merged`, `closed`), `draft` (0 or 1), `checks` (`none`, `pending`,
  `passed`, `failed`), `conflict` (0 or 1), the four counts `comments`, `reviews`, `threads`,
  `thread_comments`, `seen_at`, and `sha_at` (the date the watch first read this head sha: set at the
  insert and when `sha` changes, kept otherwise; empty for a row from before v10, read as "old
  enough" by the settle delay of the reviews), then what the view "PRs" shows: `title`, `review`
  (`none`, `approved`, `changes_requested`), `open_threads` and `merged_at` (date of the merge on the
  forge, `NULL` while the watch did not read it). A row is never deleted: a PR that leaves the output keeps its
  last row. Ephemeral data: the backup keeps the schema, not the rows (the next watch fills it, as a
  first watch).
- `wakes`: one row per wake event and per woken agent. `agent` (a resident id, `skipper-<id>`, or
  the engine role `review` for a `review-asked` wake), `kind` (`wakes::KINDS`), `task_id`
  (optional, cascade), `ref_url` (the PR, optional), `at`, `state` (`pending` → `delivered` or
  `dropped`; a cancelled request is deleted), `session` (the session that received it),
  `delivered_at`, `attempts` (deliveries to sessions that the engine ended `failed`; the tick
  drops a wake at 2), `tick_at` (the start of the tick that delivered or dropped it: the wakes of
  one tick form its bulk), `reason` (a dropped wake: why; a pending wake: its last failure, `launch
  failed: …` or `session <sid8> failed, to deliver again`; engine text, 240 characters at most),
  `skip_interval` (1: the operator lifted the interval of the agent until its next session),
  `skip_checks` (1: the operator lifted the wait of this wake for the checks of its PR). These two are
  never in the API nor in `csb wakes --json`.
  The hold of a pending wake is never stored. Partial index `wakes_pending` on `agent` where `state = 'pending'`. The routing
  happens at the write: a later change of the registry does not reroute an old event. The tick
  deletes the delivered and dropped rows older than 7 days. The text of a task never enters a row:
  a wake holds a kind, a date, an id or a URL. Ephemeral data: out of the backup, like the locks.
  `schedule_id`: the schedule that recorded a `scheduled` wake (one pending wake per schedule),
  `NULL` for the other kinds. `model`: the model that this schedule named when it fired, kept here
  because a one-shot schedule leaves; `NULL` otherwise. Internal, like the lifted holds.
- `schedules`: one row per schedule (see Schedules). `target_kind` (`resident`, `skipper`,
  `collector`, `job`) and `target` (the resident id, the epic id, the source, the job name), exactly
  one of `cron` (5 fields, local time) and `at` (one UTC date: a one-shot schedule), `enabled`,
  `reason` (500 characters at most, may be empty; data, never in a prompt), `author`, `created_at`,
  `last_fired_at` (the date of the last firing, also the start of the window of the next check),
  `start_at` (the date of the last change of the rule or of the last enabling, `NULL` before the first
  one: no cron minute before it is due; internal, no read gives it), `model` (a name of `models` of the
  harness for the runs of a resident or a skipper, `NULL`: the model of the agent),
  `last_result` (`fired`, `kept`, `failed`; `skipped` comes from a former version, and nothing writes
  it now) and `last_detail` (240 characters at most).
  No `next_run` column: the next run is computed at the read. The backup keeps the table: a
  schedule is a decision of the operator.
- `pawn_reports`: one row per launch of a pawn whose report is (or will be) read. `task_id`,
  `launch_id` (the `pawn` launch event, unique), `session` (the cloud session id taken from the
  cloud link, or the local session id), `reads`, `last_read`, `outcome` (`pr`, `blocked`, `replan`,
  `drop`, `silent`, `unknown`; `NULL` while the report waits), `event_id` (the `report` event). A
  cloud row is created by `agent-run` when it finds the cloud link; a local row at the end of the
  pawn. It enters the backup: it says which launches were already read.

- `passes`: the activity feed. `agent` (id of the routine, for example `captain`), `at`, `summary`
  (one line), `session` (`local_<id>` of the desktop app or UUID of the CLI, unique when present),
  `outcome`: `work` (`csb pass --summary`: the agent wrote on the board or acted on a PR), `quiet`
  (`csb pass --quiet`: nothing to do, the summary may be empty), `silent` (the session ended with
  exit code 0 and published no pass), `failed` (another exit code, or a failed launch), or `NULL`
  while a session that the engine launched has published nothing. `csb pass` inserts, or updates
  the pass of the same session (its date stays the date of the first send). A `--quiet` call
  without a summary never replaces a `work` pass of the same session; a call with a summary always
  wins. `db::finish_pass` closes a pass without an outcome at the end of its session, `silent` or
  `failed`. It also sets `engine_failed` to 1 and puts the wakes delivered to the session
  back to `pending` with one more attempt, no `tick_at` and a reason that names the session: a
  session that published nothing gets its events once more. The exit code does not matter: a harness
  can stop the work of a session and exit with code 0. `db::finish_pass_after` does the same after a failed
  login check, with no new attempt and the reason `login outage, to deliver again`: a login
  failure never drops a wake. A wake of the role `review` stays delivered. The cursor of
  an agent (`db::last_pass`: `csb last-pass`, `events --since-last`, `show --brief`) reads the last
  `work` or `quiet` pass: the engine cannot know what a silent or failed session read. The tick
  spaces the sessions of an agent with `db::last_session_at`, which counts every pass.

- `questions`: the decisions that the agents ask the operator. `task_id` (optional), `ref_url`
  (http(s) URL, usually the PR), `signal` (fingerprint of a signal or key of a family; a question
  has a task, a URL or a signal), `author`, `question` (one line,
  500 characters at most, wrapped on the card), `options` (JSON array of 0 to 3 texts of 120
  characters at most),
  `recommended` (option number, from 1), `state` (`open` → `answered` → `handled`, or `open` →
  `withdrawn`), `asked_at`, `answer` (text of the option or free answer), `answer_option` (number,
  `NULL` for a free answer), `answered_by`, `answered_at`, `handled_by`, `handled_at` (who handled
  the answer or withdrew the question). A `--ref` equal to the `pr_url` of a task attaches the
  question to this task (the most recently updated). Duplicate: same author, same text, same task
  (or same URL and same signal without a task), question still open. `csb ask --signal <key>` checks
  that the registry knows the key (code 1), for every author, and does not attach the question to the
  linked task of the signal; `csb signal show` lists the questions of the key with their answers. The answer adds an `answer` event to the task
  (`Question from <author>: <question>` then `Answer: <answer>`), the withdrawal a `question`
  event. The questions enter the backup: an answer is a decision of the operator. `todo_id`: an
  open to-do that the question names (`csb ask --todo`, code 1 if unknown, 2 if not open).
  `detail` (`csb ask --detail`, `db::DETAIL_MAX`: 2000 characters at most, line breaks kept, empty
  without one): the context that the line does not hold. The detail stays out of the duplicate
  check and of the `answer` and `question` events, which quote the line. `csb questions --json`,
  `/api/board` and `csb show` carry it (`csb show --brief` prints the line alone). The question
  attached to a task by its `--ref` keeps `ref_url`: the PR watch reads it (see PR watch). The CLI
  does not judge the wording of an option: "an option names an act, none only postpones" is a
  rule of the skills.
- `todos`: the actions that only the operator does outside the board (`csb todo`). `task_id`
  (optional), `ref_url` (optional http(s) URL; the code requires a task or a URL unless
  `--no-task` asks for a to-do that stands alone), `author`, `kind` (`send`: a text to
  send as is; `do`: Markdown steps), `title` (one line, 160 characters at most), `target` (where to
  send, 160 at most), `body` (8,000 at most), `wants_result` (0 or 1), `state` (`open` → `done` or
  `dropped`), `created_at`, `result` (the result of `done`, or the note of `drop`), `closed_by`,
  `closed_at`. Kinds and states are checked by the code (`db::TODO_KINDS`, `db::TODO_STATES`). A
  `--ref` equal to the `pr_url` of a task attaches the to-do to this task. Duplicate: same author,
  same title, same task (or same URL without a task, or neither), still open (code 3). Only the operator
  (`board`, `operator`, `cli`) marks a to-do done; the operator or its author drops it (code 2
  otherwise). Done or dropped adds a `todo` event to the task, if any, (`To do <id> done: <title>` then
  `Result:` and the result, or `To do <id> dropped: <title>` then `Note:` and the note). `todo` is a
  kind that only the engine writes. The to-dos enter the backup.

- Epics: `tasks.parent_id` (subtask: id of its epic), `tasks.emoji` (emoji of an epic, empty
  elsewhere) and the index `tasks_parent`. `tasks.agent` is not limited by a `CHECK`: `db.rs`
  validates it (resident registry, see Resident registry). Rules, checked in the write transaction
  (`check_tree`):
  - an **epic** is a task of the agent `skipper` without a parent. Its emoji (1 to 8 characters,
    no ASCII) is optional at creation (the skipper chooses it at its first pass with `update
    --emoji`, the page shows 🎖️ until then), and no other open epic carries it (code 3);
  - the parent of a subtask is an epic (code 2, code 1 if it does not exist): no sub-subtask. A
    subtask has no emoji (the page takes the one of its epic);
  - `parent_id` is set at creation only. A task that has subtasks stays an epic.

  `csb epic add` (and `POST /api/epics`) creates the epic manual and in preparation (`proposed`,
  `investigation`), origin `operator`, complexity `not-easy` with its emoji as icon (🎖️ without an
  emoji), fingerprint `epic:<source URL>` (one source page = one epic) or `epic:<date>`, and writes
  the raw notes of the operator as a `notes` event, author `operator`, in the same transaction.

  `POST /api/tasks` (`db::add_operator_task`, the "New task" form) creates a task of the operator
  from a title, a PR URL, a source URL, a repo and notes. Every field is optional, at least one is
  filled. The agent is the first `arbiter` of the registry (code 2 without one), the origin
  `operator`, the complexity `not-easy` with the icon 📝 and the reason "Created by the operator, to
  be completed by <arbiter>". With a PR URL the task is `in-review`, otherwise `proposed`. The
  title, when empty, is `<owner>/<repo>#<n>` read from the PR URL, else the first line of the notes
  cut to 90 characters, else the source URL, else the PR URL, else "Operator task". The fingerprint
  is `operator:<PR URL>`, else `operator:<source URL>`, else `operator:<date>`. The notes become a
  `notes` event, author `operator`, in the same transaction. That transaction also refuses a PR
  that a task already carries, whatever its state (same URL, or another spelling of the same PR of
  a registry repo). The PR URL is stored as given: nothing reads GitHub at creation, the PR watch
  reads the PR at its next round. There is no CLI command for it: the agents keep `csb add`.

- `reviews`: one row per PR and per head sha reviewed by a review pawn (see Review pawn).
  `pr_key`, `sha` (the head sha of the launch, unique with `pr_key`: the "once per sha" guard),
  `task_id` (the task that carried the PR at the launch, `SET NULL` on delete), `session` (the
  session of the last attempt; `NULL` while the row waits for its next attempt), `attempts` (1 or
  2), `launched_at`, `ended_at`, `verdict` (`ok`, `gaps`, `failed`, or `NULL` while it runs or
  waits), `reason` (the `reason:` line, 200 characters at most, or why the attempt failed),
  `detail` (the answer, cut at 4,000 characters). The rows enter the backup.
- `health` and `health_closed`: the health scores of the PRs written before the review pawns, and
  the PRs whose tracking was closed. Nothing writes them any more; the rows stay, and enter the
  backup. The page reads the detail of an old score on demand from its `health` event
  (`source_ref` `health:<id>`, `GET /api/health/<id>`).

- Follow-up: `tasks.follows` (`INTEGER REFERENCES tasks`, `NULL` by default) is the closed task
  that a task follows: its earlier try (`csb add --follows <id>`, `db::add_follow_up`). Set at the
  creation only (`update` refuses it, code 2). The partial unique index `tasks_follows` keeps one
  follow-up per task: the tries form a chain. A task holds one PR, so a second try is a second task
  and the first one never changes. Rules: the followed task is a simple task (no epic, no subtask:
  code 2), closed (`merged` or `ignored`, code 2 otherwise), without a follow-up (code 3, the
  message names it); the author is an `arbiter` resident or the operator (code 2); the engine sets
  the fingerprint, `<fingerprint of the first task of the chain>#<rank>` (`#2` for the first
  follow-up; `--fingerprint` gives code 2); without `--agent`, the agent of the followed task. Reads:
  `followed_by` is computed by `TASK_SELECT`; `csb show --json`, `csb list --json` and `/api/board`
  carry `follows` and `followed_by` (ids or `null`). `db::earlier_try` gives the title, the state,
  the date of the close (`db::entered_at`: the last `state` event to that state) and the PR of the
  earlier try; `csb show` and the mission of a pawn print it under `## Earlier try` (the mission
  without the id). `db::chain_end` walks a chain to its last task.
- Origin: `tasks.origin` says who created an epic: `operator` (`epic add`, `POST
  /api/epics`) or `agent` (`csb add --agent skipper` without a parent). A task that the operator
  creates from the page (`POST /api/tasks`) also carries `operator`. Empty for another task. An
  author `skipper-<id>` is read as the skipper of the epic `<id>` (page, filter of the pawn notes,
  validation of the plan). `origin` does not change.
- Signal registry: what the agents see, counted by day. `signals`: `fingerprint` (unique, same
  shape as the one of a task), `agent` (the first agent that noted it), `title` (one line, 240
  characters at most), `ref_url` (http(s) or `NULL`), `family` (a key that the agent chooses, empty without a family,
  index `signals_family`), `first_day` and `last_day` (UTC days `YYYY-MM-DD`), `task_id` (linked
  task, optional), `muted_at` and `muted_by` (mute), `backlog` (see below). `signal_days`:
  `(signal_id, day)` primary key, `count` (1 or more). `signal_families`: one row for each muted
  family (`family`, `muted_at`, `muted_by`), deleted by `unmute`. UTC day, like all the dates of the
  database: a pass shortly after local midnight, in a time zone ahead of UTC, counts for the
  previous local day. A second note of the same day keeps the greatest count (a pass that overlaps
  the previous one does not double the count). Rule (`signals::compute`): a signal is due when it is
  seen on `min_days` distinct days in the last `window_days` days, today included. A family is due
  when `family_min` fingerprints have a day in the window. Thresholds: `config.json`, key `signals`
  (defaults 3, 7, 5, override `signals.agents.<agent>`, then `signals.families.<name>`). The family
  takes the thresholds of the agent of its most recent member. A rule of `signals.families` applies
  to a signal or a family whose family key is `<name>` or starts with `<name>:` (the longest name
  wins, `SignalRules::family_rule`); its thresholds win over the agent, field by field
  (`SignalRules::for_signal`). A rule with `open: true` and an `owner` (a `notes_signals`
  resident) lets any agent of the board (a resident, `skipper-<id>` of an existing epic) and the
  operator note a signal of the family (`signals::note_by`); the signal takes `owner` as its agent.
  `open` without `owner`, or an `owner` that does not note signals, gives code 2 (and an error of
  `csb check`). Never due: a muted signal or a member of a muted family, a signal
  linked to a task (its `task_id`, a task of the same fingerprint, or a task whose fingerprint is its
  family key; then the last task of its chain of follow-ups, `signals::linked_task`), open or
  closed, except the two closed cases below. `state_of` gives the state (`muted`, `backlog`, `task`,
  `due`, `weak`) and `due` gives the field `reason` (`recurrence`, `family`, `resumed`, `declined`,
  `persistent`), `declined_at` and `declines`. Decline (`signal_declines`: `key` primary key, `at`,
  `author`, `count`): `csb signal decline <key> --body <text>` (`signals::decline`) records the date of the
  last "not now" of a signal (its fingerprint) or a family (its key), and writes the text as an
  annotation, in one transaction. Authors of an annotation; an empty text, a text of more than
  2,000 characters and an unknown key give code 2. A new decline replaces the date and adds one to
  `count`, in the same transaction; the count never goes down. A decline does not mute. The rule then counts only the days seen after the day of the decline (`Rule::after`;
  the window and the thresholds do not change, `counted` in the reads): a declined family needs
  `family_min` fingerprints seen after it. The decline of a signal is the latest of its fingerprint
  and of its family key. A due entry after a decline carries `reason: "declined"`. Two closed linked
  tasks free a signal (`signals::rule_of`, `freed` in the reads, `task_id`, `task_state` and
  `closed_at` in the entry): an `ignored` task when a decline is at or after its close (the last
  `state` event to `ignored`): the arbiter sends a task back to the memory in two steps; a `merged`
  task whose stored outcome for its last merge is `persistent`: only the days after the merge day
  plus `outcome.grace_days` count (`SignalRules::grace_days`, filled from `outcome`, not a key of
  `signals`), `reason: "persistent"`, or `declined` when a decline came after the merge. A `merged`
  task without a `persistent` outcome, an open task and a paused task keep their effect whatever
  the declines. Exception to
  "never due": the linked task is `paused` for at least `signals.resume_days` UTC days (default 7,
  1 to 365, global) and the rule passes. The state is then `due` and `due` returns `reason:
  "resumed"` with `task_id`, `paused_at`, `paused_days` and `seen_since_pause` (days seen since the
  pause day, members included for a family). Before this delay, the state is `task`. The registry
  enters the backup.
  Annotation (`signal_annotations`: `key`, `body`, `author`, `at`, index `(key, at)`): what an
  agent knows about a signal (its fingerprint) or a family (its key), 2,000 characters at most. One
  row per version; the current annotation is the most recent row of the key, an empty body clears
  it. A row is never updated nor deleted: the table is the history. The key is text, not a foreign
  key, so that a family (without a row of its own) carries one. `signals::annotate` refuses a key
  that is neither a fingerprint nor a family (code 1) and an author outside the agents of the
  board and the operator (code 2), and writes nothing for the current text again.
  `signal list --json`, `signal due --json` and the page carry the current annotation
  (`annotation`). Last write wins; the history keeps both. They also carry `declined_at` on each
  signal and family (`null` without a decline). `signal list --json`, `signal show --json`,
  `signal due --json` and `/api/board` carry `declines`: the declines that lower the strength. For
  a signal, the `count` of its fingerprint plus the `count` of its family key; for a family, the
  `count` of its key; 0 without a decline, and 0 for a signal or a family back after a merge
  (`freed.reason` `persistent`: the crew took it since its declines). A decline after the merge
  turns the reason to `declined`, and the whole count applies again. The declines and their count
  enter the backup.
  Strength (`signals::set_strengths`, computed at each read, never stored): an integer from 0 to
  100, `round((40 × counted / window_days + 60 × rank_share) / (1 + declines))`. `counted` is the
  days of the window that count for the rule (after a decline, or after the merge day plus the
  grace of a `persistent` task). The intensity of a signal is its count over these days divided by
  `counted`. `rank_share` compares it with the intensities of the signals of the same source seen
  in the window: the part of them with a lower intensity, plus half of the part with the same
  intensity, the signal itself included (mid-rank). A signal alone in its source, or in a source
  where every intensity is the same, gets one half: the days decide. The source is the fingerprint
  up to its first `:` (`signals::source_of`). An intensity is only compared with intensities of the
  same source, so a source with a big unit cannot take the top. A signal not seen in the window has
  the strength 0. One decline halves the strength, two leave a third. The strength of a family is
  the highest strength of its members, so it carries the declines of its key through them. The
  two weights are constants of `src/signals.rs` (`STRENGTH_DAYS`, `STRENGTH_RANK`); no key of the
  config.
  `signal list --json`, `signal show --json`, `signal due --json` and `/api/board` carry
  `strength`. `signal due` returns its entries by falling strength, then by the most recent day
  seen, then by id (the lowest id of the members for a family).
- `memory`: the memory of the agents (`csb memory`, `src/memory.rs`). Columns `agent` (a resident
  or `skipper-<id>`), `key` (one word, 120 characters at most), `body` (2,000 characters at most,
  empty = removed), `author`, `at`, `expires_at` (or `NULL`), index `(agent, key, at)`. The current
  entry of `(agent, key)` is its most recent row; a row is never updated: the table is the history.
  Only the agent itself and the operator write it; every agent reads it. A key equal to the
  fingerprint of a task, of a signal or to a family key is refused (code 2, the message names
  `csb update`, `csb event` or `csb signal annotate`). The same text with the same expiry writes
  nothing, except on a stale entry (the write renews it). Expired (`expires_at` past): out of
  `get` and `list`, kept in `history`. Stale: current, not expired, not written for 60 days
  (`memory::STALE_DAYS`): `list` marks it, `list --stale` lists only them. The functions take
  "now" as an argument; the CLI has a hidden `--now` for the tests. `search` reads the key and the
  text of the current entries with `LIKE` (ASCII case ignored), without an index. The memory
  enters the backup.
  Backlog signal (column `backlog`): a count seen every day (lint debt, deprecated patterns), noted by a
  collect with `"backlog": true` or by `csb signal note --backlog`. A backlog note sets the mark, an
  ordinary note does not clear it (`max`). A backlog is never due, neither by recurrence nor by
  resume. A family with a backlog member is never due. Its state is `backlog` (after `muted`, before
  `task`). It keeps its counts by day and its link to a task. `csb outcome` and `csb report` read
  the days and the links, not the state: they treat a backlog like another signal (a backlog linked
  to a merged task and reviewed after the grace is `persistent`, and its fall enters "falling
  counts").
- Pause: the columns `paused_at` (date of the pause, `NULL` outside a pause) and `paused_from` (state
  before). `db::update_in` sets both columns when a task enters the pause and clears them when it
  leaves, whatever the path (`update`, `POST /state`, launch, resume). Rules: pause from any state
  except `merged` (code 2). A task is not born `paused`. Entering or leaving the pause is reserved
  to `board`, `operator`, `cli`, and to an `arbiter` resident for a task outside an epic
  (`db::can_pause`, code 2; the guard of the epics refuses the other authors first). `db::pause` on a
  task that is already paused refreshes `paused_at` (note "Pause extended"). `db::resume` goes back
  to `paused_from` if it is open, else `proposed`. `check_plan` reads `paused_from` for a paused
  epic. `db::list` excludes `paused` by default: `csb list`, the captain (`--no-epics`) and the
  admiral do not see a paused task.
- Enumerations are checked by the code, not by a `CHECK`, so that a new value needs no migration.
  `tasks.closed_reason` (`TEXT NOT NULL DEFAULT ''`): reason for the refusal of an `ignored` task,
  among `db::CLOSED_REASONS` (`duplicate`, `too-complex`, `too-big`, `out-of-scope`, `wrong`,
  `no-value`, `other`), empty without a reason. Rules (`db::check_closed_reason`): a non-empty
  reason requires the final state `ignored` (code 2). A task that leaves `ignored` for a state other
  than `paused` loses its reason. The reason enters the `state` event (or a note if it changes
  alone): `Refusal reason: <reason>.`.
  - `tasks.repo` (`TEXT NOT NULL DEFAULT ''`): key of the repo registry where the pawn of the task
    works, empty for the default repo. Rules: `db::check_repo`, see Repo registry.
  - `collect_runs` (written by `csb collect`): one row for each collect of a source. `source`, `at`
    (start), `duration_ms`, `seen_count` (non-empty lines read), `new_count` (signals created),
    `due_count` (due signals and families of the source after the collect), `rejected_count`
    (refused lines), `exit_code` (`NULL`: timeout, launch impossible, invalid declaration or killed
    process), `error` (one line, empty when the collect is complete), `agent` and `session` (agent
    woken and its session, `NULL` otherwise). Index `(source, at)`.
  - `outcomes`: one row for each pair `(task_id, merged_at)` (unique). `rule` (applied rule, free
    text, for example `grace=2,calm=7`), `fingerprint` (followed signal, empty without a signal),
    `result` (`confirmed`, `persistent`, `no-proof`), `result_at`, `detail`. Index `result`.
    `task_id` deletes its rows in cascade. Written by `csb outcome` (see Outcome loop):
    `fingerprint` holds the fingerprints of the linked signals, separated by `, `. A pending merge
    has no row.
- Skipper mode: `tasks.skipper_mode` (`TEXT NOT NULL DEFAULT 'auto'`, `CHECK` on `auto` and
  `manual`, the constants `db::SKIPPER_MODES`). An automatic epic (`auto`, the default of the column and
  of an epic made by an agent with `csb add --agent skipper`) is driven by the engine. An epic made
  by hand (`db::add_epic`: `csb epic add`, `POST /api/epics`) is manual. A manual epic (`manual`) moves only when the operator asks: the
  engine records no wake for its skipper, the admiral round launches no skipper for it, and neither
  the round nor the tick launches the pawn of its `ready` subtasks. The code compares the mode in
  one place, `Task::is_manual`; a third value needs a migration that rebuilds the `CHECK`. A simple
  task and a subtask carry `auto`; the engine reads the column on an epic only.
  `db::set_skipper_mode` (`csb epic skipper-mode <id> <auto|manual>`, `POST
  /api/epics/<id>/skipper-mode`) is reserved to `board`, `operator` and `cli` (code 2 for an agent).
  It refuses a task that is not an epic, a closed epic and a value outside the list (code 2, the
  values listed). A paused epic accepts the switch. A change writes one `state` event "Skipper mode:
  manual." or "Skipper mode: auto.", signed by its author, without a wake; the switch to manual
  drops the pending wakes of `skipper-<id>` in the same transaction. The current mode writes
  nothing (code 0). The pause and the resume keep the mode; the mode enters the backup. The PR
  watch, the pawn reports, the outcome and the review pawns ignore the mode. A pawn launch asked
  by the operator or a skipper (`csb launch`, ♟️ of the page) works on a manual epic, and moves a
  `ready` subtask to `in-progress` as the admiral round does. The skipper of a manual epic talks to
  the operator in its interactive session: `db::ask_question` and `db::todo_add` refuse (code 2,
  nothing written, the sentence `db::ASK_IN_SESSION`) a question or a to-do signed `skipper-<id>`
  on the manual epic `<id>`, on one of its subtasks or on the PR URL of one of them.
  `csb todo add --force` skips the refusal of the to-do. Other authors are not concerned.
- Closing phase of an epic: `tasks.closing_at` (date of the ask, `NULL` outside the phase). The
  operator asks to close an open epic with a reason: `db::close_epic` (`csb epic close <id>
  --reason <text>`, `POST /api/epics/<id>/close`). It records the date and writes one `note` event
  "Closing asked: <reason>", signed by its author; nothing else stores the reason. The note wakes
  the skipper as every note of the operator (wake kind `note`): an automatic epic gets one wake, a
  manual epic none, and nothing is launched at the ask. The epic keeps its state and every rule of
  an open epic (wakes, skipper passes, pawns, questions, to-dos). A second ask adds its note and
  keeps the first date. A paused epic may enter and leave the phase; the pause and the resume keep
  the date. `db::keep_epic` (`csb epic keep <id> [--note <text>]`, `POST /api/epics/<id>/keep`)
  clears the date and writes one `note` event "Kept open.", followed by the note when one is given.
  Both are reserved to `board`, `operator` and `cli` (code 2 for an agent, the skipper included);
  they refuse a task that is not an epic, a closed epic, an empty reason and a `keep` outside the
  phase (code 2). The skipper closes its epic with the state `merged`, in the phase or outside it;
  a state `merged` or `ignored` clears the date, whoever writes it (`db::update_core`). The page
  never sets an epic `merged` (`POST /api/tasks/<id>/state` answers 400 and names the close route);
  `csb update <id> --state merged` of the operator stays the way out when no skipper can run. The
  engine does not check the closing work (the retrospective, the aftercare): the skill and the
  prompt name it. The prompt of a skipper pass carries `{closing}`, one sentence during the phase
  and empty otherwise (`agents::closing_line`); the reason reaches the skipper only as the note,
  read with `csb show --brief`.
- Approved plan: an open epic outside `proposed`. Moving an epic out of `proposed` to `ready`,
  `in-progress` or `in-review` is reserved (`check_plan`, `db::can_validate`, code 2) to the
  authors `board`, `operator` and `cli`, whatever the origin and the creator of the epic: the
  captain approves no plan, and the skipper does not approve its own. An epic is created
  `proposed`; another `--state` at its creation is refused with code 2, except for the operator.
  `csb epic validate <id>` does `proposed → ready`. An answer by the option whose text starts with
  `✅ Approve`, to a question of author `skipper-<id>` asked on the epic `<id>` in preparation,
  moves the epic to `ready` in the transaction of the answer when the operator answers; the answer
  of another author is recorded and the epic stays `proposed`.
- Creation of an epic: `csb epic add` (`db::add_epic`) is reserved for the operator (code 2 for an
  agent, with a message that names `csb add --agent skipper`). An agent proposes an epic with
  `csb add --agent skipper` without `--parent`: origin `agent`, state `proposed`, automatic. Once
  it exists, the epic belongs to its skipper: its creator no longer writes on it.
- Guard of the epics (`db::check_epic_writer`): a write of a command on an epic or on one of its
  subtasks ("a task of the epic E") is accepted from the operator (`board`, `operator`, `cli`) and
  from `skipper-<E>` only. Any other author gets code 2, nothing is written, no wake event is
  recorded and no agent is launched. The message names the author, the task, the epic and its
  skipper, then the way out (`db::Write` chooses it): `--ref <PR URL>` for a question or a to-do
  on a task that carries a PR, the PR URL for a lock, a `comment` for an update, an event or a
  subtask, "only the operator approves the plan" for a plan. The guarded entries, in the
  transaction of their write: `db::add_task` with a parent (`csb add --parent`), `db::update_task`
  (`csb update`, `csb epic validate`), `db::pause` and `db::resume`, `db::add_event_to`
  (`csb event`, the note of the page), `db::ask_question` and `db::todo_add` with a task given by
  id or fingerprint; before their write: `csb launch <subtask>`, `csb epic launch`,
  `csb lock <task id>` and `csb unlock <task id>` (`db::check_lock_writer`). Open to every author: an event of kind `comment` (it changes no field;
  `add_event_to` records a `comment` wake event, which wakes the skipper of the epic), a question or
  a to-do by `--ref <PR URL>` alone (attached to the subtask that carries the PR), a lock on the PR
  URL, a signal linked to the task (`csb signal note --task`). One narrow exception: the resident
  whose `pr_pass` is `<kind>` (its id or its routine) adds an event of kind `<kind>` to a subtask
  that carries a PR, never to the epic or to a subtask without a PR; `pr_pass` has the value
  `unblock` only. The engine steps never pass through the guard, whatever name they sign with: the
  admiral round and the launch of a pawn (`db::engine_update`), the start and the end of a session
  and the trace of a launch of the page (`db::engine_event`), the PR watch and the pawn report
  (`db::update_fact`), the verdict of a review pawn and the outcome loop (`db::add_event`). The
  names `admiral`, `timer`, `auditor`, `collector`, `pawn-<id>` and `review-<id>` typed after
  `--author` give no right on an epic. A pause or a resume of a task of an epic is for the operator
  alone (`db::can_pause`): the arbiter pauses and resumes a task outside an epic only. The page
  signs `board`: no route changes.

States: `proposed` → `ready` → `in-progress` → `in-review` → `merged`. `ignored` closes a rejected
task. `paused` pauses it (neither open nor closed). A change of state adds a `state` event.
Go-ahead (`db::check_go_ahead`): a simple task (no epic, no subtask) that leaves `proposed`, or a
pause taken from `proposed`, for `ready`, `in-progress` or `in-review` gets its go-ahead, and only
the operator (`board`, `operator`, `cli`) gives it. `db::update_task` (`csb update`, `POST /state`)
and `agents::launch_asked` (`csb launch`, the pawn button) refuse any other author with code 2
before they write anything. The go-ahead launches the pawn at once (`agents::launch_on_go_ahead`):
the page button ✅ (`POST /state` with `ready` on a proposed simple task), `csb update <id>
--state ready` by the operator on a proposed task, and "Create task" of a signal. It calls
`launch_asked` in cloud mode, as the pawn button does; the operator is never refused by the PR
slots. No pawn, and the task stays `ready`, for a `forbidden` task, a task with a PR, a task that
a lock covers (`db::locks_for`) or a failed launch: the reason goes to the answer (and `launch`
writes a failed detach to the task, as before). Nothing is rolled back. An epic and a subtask keep
their own rules. `csb add --state ready` launches nothing, even for the operator. An agent still creates a task `ready` (`csb add --state ready`,
`--follows`) and sets a proposed task `ignored`; `db::resume` never leaves `proposed`. The engine
steps write through `update_fact` and `engine_update`, which do not call the check: the PR watch
sets a proposed task with a PR `in-review`, the pawn report sends a task back to `proposed`. An
epic and its subtasks follow `check_plan` and the guard of the epics. Outside `easy`, `complexity_icon` is required (an emoji that says why), with `complexity_reason` in one
line.

Dates: ISO 8601 UTC, `2026-11-18T09:12:00Z`.

### Concurrency

- `PRAGMA journal_mode = WAL`, `busy_timeout = 30000`, `foreign_keys = ON` at each connection.
- Every write goes through a `BEGIN IMMEDIATE` transaction. The duplicate check and the insert are
  in the same transaction.
- Several `csb` processes in parallel (agents, server, pawns) are therefore safe.

## CLI

Exit codes: `0` ok, `1` not found (task, event, open outage, open question, review of a PR,
signal or family, to-do), `2` usage or validation, `3` duplicate fingerprint, question or to-do already open
or lock already taken, `4` guest repo refused (`EXIT_GUEST`, see Repo registry).
A task is designated by its id or its fingerprint. A long text goes through `@file` or `@-`
(stdin). The author of the events comes from `--author`, else `CSB_AGENT`, else `cli`.
In a session that the engine launched, `CSB_AGENT` is set and a typed `--author` names the same
agent (`main::check_launched_author`): the same word, or the resident whose routine the variable
names (the routine prompt signs with the resident id). Any other author: code 2,
`--author <x>: this session is <CSB_AGENT>; sign with your own name`, nothing written. Without the
variable (the operator in a shell, a scheduled task of the harness), nothing changes. The name that
each launch sets:

| Launch | `CSB_AGENT` | Author that the prompt and the skill name |
|---|---|---|
| Pawn (`prompts/pawn.md`) | `pawn-<id>` | none: the prompt names no board command |
| Review pawn (`prompts/review.md`) | `review-<task id>` | none: no board command |
| Pass of a resident by hand, by a collect, by the tick, an `unblock-asked` request included (`pass.md`, `wake.md`, `wake-events.md`) | the routine of the resident | the resident id (`prompts/routine.md`: `--author {agent}`) |
| Skipper (`prompts/skipper.md`) | `skipper-<epic id>` | `skipper-<epic id>` |
| Collect agent (`prompts/collect.md`) | `collector` | none: it writes nowhere |

The `--author` flag is a declared name, not an authentication: a process without the variable signs
what it wants. See Security.
The reference for the agents is `.claude/skills/csb/SKILL.md`.

`csb todo add | list | show | done | drop`: the to-dos of the operator (see Data, table `todos`).
`--kind` (`send`, `do`) and `--state` (`open`, `done`, `dropped`, `all`) are closed values (code 2
with the list). `--body` and `--result` accept `@file` and `@-`. `done` is for the operator only;
`drop` for the operator or the author. `csb ask --todo <id>` names an open to-do. `todo add
--no-task` adds a to-do on no task and no URL; without it, a to-do needs a task or `--ref`, and
`--no-task` with either is refused (code 2). `todo add --force` creates a to-do that the skipper of
a manual epic adds on its epic (refused without it, see Skipper mode); it has no other effect.

`csb signal note | due | list | show | mute | unmute | annotate | decline`: the signal registry
(see Data). Author of a note: a `notes_signals` resident of the registry, else code 2 (`--agent`
of `due` and `list` too), except for a family that a rule opens (`signals.families.<name>.open`).
`signal note --backlog` marks a backlog signal. `signal note` on a muted signal (or a member of a
muted family) still records the day and exits 0; its output adds `muted since <day> (signal):
stop noting it, exclude it at the source` (or `(family <key>)`), and `--json` gives `muted`,
`muted_at` and `muted_on` (`signals::mute_of`). `signal annotate <key> --body | --clear` writes a
version of the annotation; `signal show <key> --history` prints every version. `signal decline
<key> --body <text>` declines a signal or a family (authors of an annotation; code 2 for an empty
text or an unknown key); the date of the decline is printed.

`csb add --follows <id>`: a follow-up task after a closed simple task (see Data, Follow-up).
`csb show` prints the earlier try (`## Earlier try`) and `Followed by: task #<n>`.

`csb slots [--json]`: the PR slots (see PR slots). `csb launch` exits with code 3 when an agent
launches the pawn of a simple task and no slot is free.

`csb memory set | get | list | rm | history | search`: the memory of the agents (see Data, table
`memory`). `--body` accepts `@file` and `@-`; `--expires` takes an ISO date or `<n>d` (1 to 365).
`get`, `history` and `list --agent` also accept the routine of a resident, and read the memory of
this resident (`memory::reader_agent`); an exact resident id wins over a routine of the same name.
`set` and `rm` take the resident id only.

`csb epic skipper-mode <id> <auto|manual>`: the skipper mode of an open epic (see Data, Skipper
mode), for the operator only (`board`, `operator`, `cli`; code 2 for an agent). `csb show <id>`
and `csb show <id> --brief` print the line `skipper mode: manual` under the state of a manual
epic, and no mode line otherwise. `csb show --json`, `csb list --json` and `/api/board` carry
`skipper_mode` on each task.

`csb epic close <id> --reason <text>` (`@file` and `@-` accepted) and `csb epic keep <id>
[--note <text>]`: the closing phase of an epic (see Data, Closing phase), for the operator only
(code 2 for an agent). `csb show <id>` and `csb show <id> --brief` print the line
`closing: asked <date>` for an epic in the closing phase, and no such line otherwise.
`csb show --json`, `csb list --json` and `/api/board` carry `closing_at` on each task (`null`
outside the phase).

`csb epic candidates [--json]` (module `candidates`, without a model): the material of a
milestone. Six rubrics, each `{ total, entries }` with at most 10 entries, the strongest first:
`families_due` (due families outside backlog and resume, 5 active members at most with their count,
sorted by sum of the counts), `refused_too_big` (`ignored` tasks with reason `too-big`: title,
fingerprint, date and note of the last move to `ignored`, the most recent first),
`refused_too_complex` (reason `too-complex`: `count_at_refusal`, `count_today`, `double`, those that
doubled first), `backlogs` (non-muted backlog families: total of the last day seen, `trend` first
and last total of the window of the agent, members of the last day, the 3 biggest, linked task),
`resumed` (entries `reason: resumed` of `signal due`) and `epics` (open epics, with `creator`).
Count of a key on a day D: for a family, the sum of the last counts of the members seen in the
window that ends at D. For a signal, its last known count. `null` without a signal or family of this
key. `--today` (hidden) sets the day.

`csb collect <source> | --all [--json]`: see Collect. Code 1 for an unknown source, 2 if a collect is
incomplete (open outage) or if a wake is impossible.

`csb skills sync [--json]` (module `skills`): see Private folder and assembly. Report `--json`:
`written`, `removed`, `replaced`, `links` (`skill`, `action`, `path`), `conflicts`. Code 2 for a
link conflict, an unknown contract, an invalid variable name or an unreadable file.

`csb lock pass:<routine>` runs the assembly again once the lock is taken. A failure opens the outage
`csb:skills` without refusing the lock (code 0). A success clears it.

`csb outcome [--json]` and `csb report [--week | --since <day>] [--json]`: see Outcome loop.
`--today` (hidden) sets the reference UTC day for the tests.

`csb update <id> --state ignored --closed-reason <reason>` rejects with a reason. `--closed-reason`
alone changes the reason of a task that is already `ignored`, `""` clears it. `--day` (note) and
`--today` (`due`, `list`, `show`) are hidden: a fixed UTC day for the tests. The CLI reads the
thresholds with `SignalRules::load`, which asks only for the `signals` key of `config.json`
(defaults without a file).

`csb events [--by-operator] [--since <date> | --since-last <agent>] [--json]` (`db::events_since`):
the events of all the tasks and epics, from the oldest to the most recent, with the task
(`task_title`, `task_state`, `parent_id`, `epic`). `--by-operator` keeps the notes of the operator
(`OPERATOR_NOTES`: `note`/`board`, `notes`/`operator`), filtered in Rust on the same constant as
`edit_note`. `--since`: ISO 8601 with a time zone or `YYYY-MM-DD`, brought back to the format of the
database (`db::check_date`), strict comparison `at > date`. `--since-last <agent>`
(`db::last_pass_at`): date of the last pass of the agent whose session is not the current session
(`CSB_SESSION`, then the variables of the app, like `csb pass`). Without a pass, no bound. The
captain uses it to read the notes of the operator at each pass. An edited note keeps its date.

`csb show <task> --brief [--reader <agent>] [--json]` (`text::brief_text`, `db::full_in_brief`):
the fields in full, then one line per event, the most recent first (`#<id> · <date> · <kind> ·
<author> · <first line>`, first line cut at 160 characters). The operator events (authors of
`OPERATOR_AUTHORS`, kinds `note`, `notes`, `answer`) and the events after the last pass of the
reader (`db::last_pass_at`, strict comparison `at > date`, current session excluded) keep their full
body. The reader is `--reader` (checked as `--since-last`, code 2), else the author; an author that
publishes no pass (the operator) reads every body in full. `--json`: the task, `brief` (`reader`,
`last_pass`) and the events with `first_line`, `full` and `body` when full, without `before`.
A task with linked signals (`signals::of_task`: by `--task`, by the registry rule, by its
fingerprint or by its family key) gets a section `## Signals (N)` after its history, one line per
signal, the strongest first: `- <fingerprint> · strength <n> · seen <days>/<window> days · <state>`
(`text::linked_signals_text`); `--json` carries them in `signals` (`fingerprint`, `strength`,
`seen`, `window`, `state`). A task without a linked signal has no such section. The full view
(`csb show` without `--brief`) does not list them.

`csb tick [--dry-run]` and `csb wakes [--json]`: see Wake events and the tick. `csb wakes` lists
the pending wakes, the oldest first: date, agent, kind, task (`#<id>`) or PR. `--json` groups them
by agent, in the order of the tick, and adds `hold` and `reason` to each wake (see Hold of a
pending wake). `csb wakes --past [--json]` lists the past bulks, the most recent first: one line
per agent of a bulk (`<tick_at>`, agent, `delivered` or `dropped`, `session <id>` or the reason,
the kinds with their count); `--json` gives the `bulks` of `GET /api/wakes`.

`csb wakes ask <task id> --pass <unblock|review> [--json]` (`wakes::ask`, the function of the
routes 👊 and 👅): one pending wake of kind `unblock-asked` (for the `pr_pass` resident) or
`review-asked` (for the engine role `review`), and an `unblock` or `review` event `<Unblock|Review>
asked: queued.` signed by the author. A pending request of the same kind on the task records
nothing. Output `queued: wake <id>` or `already queued: wake <id>`, code 0 for both; `--json`
`{ "wake_id", "queued" }`. Code 1: unknown task. Code 2: an epic, a task out of review or without a
GitHub PR URL, `unblock` without its resident, `review` on a repo without a review profile or on a
PR that the watch does not know, or an author who is not the owner. Who may run it: the operator
(`board`, `operator`, `cli`) and the owner of the task, `skipper-<epic id>` for a subtask (the guard
of the epics, `db::check_epic_writer`), an `arbiter` resident for a task outside an epic. The
author comes from `--author` or `CSB_AGENT`, with the check of a launched agent. It launches
nothing.

`csb schedule` (`src/schedules.rs`, see Schedules):

- `list [--target <kind>:<name>] [--all] [--json]`: the enabled schedules, the next run first, one
  line each: id, target (`(model <name>)` after one that names a model, `(disabled)` after a disabled
  one), rule, next run (UTC), last run and
  result, reason. `--all` adds the disabled ones, after the enabled ones. `--target` keeps one target
  (`resident:captain`, `skipper:12`, `collector:todo-comments`, `job:cleanup`; another form or kind:
  code 2). `--json` gives the objects of `GET /api/schedules`.
- `add --resident <id> | --skipper <epic id> | --collector <source> | --job <name>`
  `--cron "<5 fields>" | --at <date> [--reason <text>] [--model <name>] [--disabled]`: prints the id. Code 2 for no
  target or two, no time rule or two, a cron that does not parse (the message names the field), a
  date in the past, an unknown target, a reason over 500 characters, an author that may not write
  it, a fourth pending schedule of the skipper of an epic, an unknown model, a model on a collector or a
  job, or a model set by a skipper.
- `show <id> [--json]`: one schedule with the detail of its last result. `enable <id>`,
  `disable <id>`: the operator only. `rm <id>`: the operator, or the skipper of the epic for one of
  its one-shot schedules. Code 1 for an unknown id.
- `run <id> [--json]`: fires the schedule now, as the tick would, without changing its rule and
  keeping a one-shot schedule; prints `<id>: <result>: <detail>`. The operator only (code 2).

`csb schedule-exec <run file>` (hidden) runs the process of a collector or a job and writes its end.

`csb event get <id> [--json]` (`db::event_by_id`): one event in full, with `before` for an `edit`
event (text: one `## Before: <label>` section per field). Code 1 for an unknown id. `event` takes
the subcommand `get` before its positional task (`args_conflicts_with_subcommands`): `csb event
<task> --body …` stays.

`csb last-pass <agent> [--json]` (`db::last_pass`): the date of the last `work` or `quiet` pass of
the agent outside the current session, the rule of `--since-last` and its agent check (code 2). Code 1 without a pass
(`null` with `--json`). `--json`: the row of `passes` (`id`, `agent`, `at`, `summary`, `session`,
`outcome`).

`csb review list [--all] [--json]` prints the last review of each open PR (`--all`: of each PR):
state (`running`, `waiting`, `ok`, `gaps`, `failed`), short sha, PR, task, "stale" when the watch
reads another head sha, reason. `csb review get <URL> [--json]` prints the reviews of a PR, the
most recent first, with the answer; code 1 when the PR has none. The URL is read in any spelling of
a registry PR. `csb health` is removed: it exits with code 2 and names `csb review`.

`csb event-edit <id> --body` edits a note of the operator (same rule as the page). Only the authors
`board`, `operator` and `cli` (those who also approve a plan) use it: a signed agent (`--author
lookout`) gets code 2. The id comes from the field `id` of the events of `show --json`.

## Page

- **Actions**: `actions(t)` of `web/app.js` gives the list of the buttons of a task (`act`, icon,
  label, `title`, disabled, `run`). The modal shows it with the labels. The row of the board, the
  row of an epic in the "⛵ Managed epics" or "🛠️ Manual epics" area and the card of a subtask in the kanban show it as icons
  (`title` and `aria-label`), in a block `data-row-acts` that stops the click (the modal does not
  open). The same activation rules apply everywhere. The row sends no note. The modal sends its own
  as the reason. One more button = one more entry in the list. An epic keeps its buttons. A simple
  task has those of its state (`taskActions`):

  | State | Buttons (`data-act`) |
  |---|---|
  | `proposed` | ✅ Ready (`ready`: the go-ahead, which starts the cloud pawn, see Data), 🚫 Reject (`ignored`, after the choice of the reason). A task with the investigation mark gets the same buttons. |
  | `ready` | 🚫, ⏸ Pause (`paused`), ♟️ Cloud pawn (`pawn`) |
  | `in-progress` | ↩ Back to proposed (`back-to-proposed`, to `proposed` through `/state`), 🚫, ⏸ |
  | `in-review` | 🚫, ⏸, 👊 Unblock (`unblock`), 👅 Reassess (`review`) |
  | `paused` | ▶ Resume (`resume`), 🚫 |
  | `ignored` | ♻️ Propose again (`proposed`, back to `proposed` through `/state`), ⏸ |
  | `merged` | none |

  🚫 Reject of a simple task first opens a short choice of the reason (`data-reject`, one button
  `data-reason` for each reason of `CLOSED_REASONS`, above the modal). The chosen reason goes in
  `closed_reason` of `/state`, with the note of the modal. ✕, Escape or a click outside cancel
  without writing anything. "Abandon" of an epic asks for no reason.
  ↩ is for a pawn that will open no PR: the `state` change by `board` releases the pawn lock of
  the task (`db::release_pawn_lock`, see Pawn lock); the board does not stop a cloud session.
  ♟️ calls `/launch` in `cloud` mode (disabled without a `cloud` entry). 👊 takes the icon and the name of the `pr_pass`
  resident of the registry (`prAgent`) and is absent without it. 👅 is a fixed icon of the page: no
  resident carries the review. Both are disabled without `pr_url`, and their tooltip starts with the
  effect in one word ("Unblock", "Reassess"). Neither starts a session at the click: each queues a
  request for the next tick (`unblock-asked` or `review-asked`, see Pass on a PR asked from the
  page). The note at the bottom of the page (`data-flash`) says `Queued`, or `Queued. The tick timer
  is stopped: enable csb-tick.timer or run csb tick` when the answer carries `tick_late`. While
  `wakes.asked` of `/api/board` holds a request of the task and of the kind, the button is
  disabled, carries `data-queued` and the tooltip `Queued: see the Activity & events tab` (`askAction`): no
  time, no countdown, no hold on the button. The state leaves at the first refresh after the
  delivery, the drop or the cancel. The page has no local agent, no ☁ cloud agent and
  no "Interact": the operator talks about a task with a note, which the captain reads (`csb events
  --by-operator`).
- **Verdict**: the row, the kanban card and the modal show the last review of the PR of a task
  (`reviewOf`: the review of the task, else of its PR URL): ✅ `ok`, ⚠️ `gaps`, ⏳ running or
  waiting, ❔ `failed` (`VERDICT_MARK`, `data-verdict` with the state). The tooltip and the
  `aria-label` carry the verdict, the short sha and the reason, as text. When the head sha of the
  watch differs from the reviewed sha, the mark carries "stale" (`data-stale`, a `stale` sup). The
  modal line (`data-verdict-line`) shows the mark, the verdict, the reason and the sha. The page
  shows no health score and no list of scored PRs.
- **To do**: the zone "To do" (`data-todos`) sits under "Decisions to make" and hides when empty.
  One line for each open to-do (`data-todo`, the oldest first): icon of the kind (📨 `send`, 🛠️
  `do`), title (button `data-act="todo-title"`, same dialog as "Open"), target, title of the task (button `data-act="todo-task"` that opens the task) or
  the URL, or "no task" (`data-todo-alone`) for a to-do on neither, age, "Open" (`todo-open`) and "✓ Done" (`todo-done`, only without an expected result).
  "✓ Done" of a line takes two clicks (`confirmTwice`): the first arms it for 3 seconds
  (`CONFIRM_MS`, label "Confirm?"), the second marks the to-do done. "Ignore" of a signal uses the
  same helper.
  The modal of a task shows the same lines for its own open to-dos, without the task link, in a
  section `data-task-todos` under its questions (`taskTodos(t, true)`: a paused task too). The
  modal of a subtask shows "Epic <emoji> <title>" as a link (`data-act="open-epic"`, `title` and
  `aria-label` "Open the epic …") that opens the modal of the epic; the modal of an epic has none.
  The modal of a follow-up task shows "Follows task <id> (<state>)" (`data-act="open-earlier"`),
  and the modal of a followed task "Followed by task <id>" (`data-act="open-next"`): each opens the
  modal of the other try.
  The body never shows in the list. "Open" shows the modal of the to-do (`data-todo-modal`, above
  the modal of a task): title, kind, target, task link, author, date, and the body in a scrolled box
  (`data-todo-body`). `send`: the body as text and "Copy the message"; `do`: the text parts through
  `fmt()` and each code block as text with its own "Copy" (`todo-copy`), which copies the raw text
  of the block (`todoParts` cuts the body as `fmt()` does). Copy uses `navigator.clipboard`; a refusal
  shows "Copy failed: select the text" (`data-copy-error`) and selects the text. A to-do that expects
  a result has a textarea (rule of the textareas: Ctrl+Enter marks it done, pasted images); "Drop"
  (`todo-drop`) takes an optional note. The row of a task, the kanban card and the row of an epic
  show 📨 and the number of open to-dos (`data-todo-count`). A question with `todo_id` shows
  "📨 Open the to-do" (`question-todo`) while the to-do is open.
- **Question with a detail**: the page picks the display from `detail`. Empty: the card as before.
  Not empty: the card keeps its line, its option buttons and `…`, and gains "Details"
  (`question-details`), in "Decisions to make" and in the modal of the task. "Details" opens a
  dialog (`data-question-modal`, id of the question; `currentQuestion`): the line
  (`data-question-line`, `x-text`), the link of the task (`question-task`) and of the PR
  (`data-question-ref`, `safeUrl()`), the detail through `fmt()` (`data-question-detail`), the
  option buttons (`data-option`), "📨 Open the to-do" and the free answer, open (rule of the
  textareas, `question-send`). An answer closes the dialog; Escape and ✕ close it without an
  answer. A question that leaves the open questions (answered elsewhere, withdrawn by the watch)
  closes its dialog at the next refresh.
- **Subtasks and kanban**: `tabTasks` removes every task whose epic is known (`epicOf`) from the
  three tabs of the board. Their counts follow. The metrics still count the subtasks. The modal of
  an epic shows `kanban(e)`: one column for each state of `KANBAN` (proposed, ready, in-progress,
  in-review, merged), the most recent first, then a folded area (`<details>`) for the rejected and
  the paused. A card: title (button, keyboard), complexity, PR, verdict, open questions, lock, and
  the buttons of `actions(t)` as on a row (`data-row-acts`, click stopped). A click on the card
  opens the subtask. No drag and drop: the state changes with the buttons. The columns scroll
  horizontally when narrow. A question of a subtask stays in "Decisions to make", unless the
  subtask or its epic is paused. The row of the
  epic counts the questions and the open to-dos (📨) of the epic and of its subtasks. `/api/board`, `csb list` and `csb show
  <epic>` keep the subtasks.
- **Pause**: `actions(t)` carries ⏸ "Pause" (`data-act="paused"`, disabled on `merged`, tooltip that
  says to close the PR on GitHub when the task has one) or ▶ "Resume" (`data-act="resume"`, `POST
  /api/tasks/<id>/resume`) on a `paused` task or epic. "Reopen" (↩) stays for the closed epics.
  Choice "Paused" of the filter of the table (`taskFilter` = `paused`): tasks and epics in a pause
  (without the subtasks), the date column shows `paused_at` (`data-paused`). A paused task is in no
  other choice. A paused epic leaves its epics area and the "Launch" row. The metric
  "Rejected" counts the moves to `ignored` only.
- **Paused work hides its questions and to-dos**: `allQuestions` and `allTodos` keep the open
  questions and to-dos of `/api/board`; the getters `questions` and `todos` leave out those of a
  task for which `isHeld(id)` is true: a `paused` task or epic, or a subtask of a `paused` epic.
  "Decisions to make", "To do", their counts, the tab title, the 📨 count of a row or a card, the
  ❓ count of a card and the counts of an epic row read the getters, and so do the notifications
  (an item hidden at its arrival counts as seen: the resume notifies nothing). The dialog of a
  paused task still shows its own questions (`taskQuestions(t, true)`), and `todo(id)` and
  `currentQuestion` read the full lists. The hiding is on the page only: the database, the CLI and
  `/api/board` keep them open, and a resume shows them again.
- **Manual epics**: `epicRows(manual)` splits the open epics that are not paused by their skipper
  mode (`isManual`, same rule as `Task::is_manual`): the "🛠️ Manual epics" area (`manualEpicList`,
  `aria-label` "Manual epics") right above the "⛵ Managed epics" area (`epicList`, `aria-label`
  "Managed epics"). Both come from one template over `epicZones`, with
  the same row; each area carries its count (`data-zone-count`) and hides when it is empty
  (`data-zone` `auto` or `manual` on the area). A paused manual epic is in the filter "Paused" only.
  `actions(t)` of an open epic carries one mode button (`data-act="skipper-mode"`): 🖐 "Manual" on
  an automatic epic, 🤖 "Automatic" on a manual epic, `POST /api/epics/<id>/skipper-mode`. It
  starts no session. A closed epic has none. The skipper button of the row and of the "Launch"
  row, and ♟️ on the card of a `ready` subtask, work on a manual epic as on an automatic one.
- **Closing of an epic**: `actions(t)` of an open epic carries 🏁 "Close the epic"
  (`data-act="epic-close"`) outside the closing phase and ↩ "Keep open" (`data-act="keep-open"`,
  `POST /api/epics/<id>/keep`) during it. 🏁 opens a small box (`data-closing-box`, a textarea in a
  `data-send-scope` block, `data-act="send-close"` with `data-send`, `data-act="cancel-close"`):
  an empty reason sends nothing and shows "A reason is needed" (`data-closing-error`); a reason
  calls `POST /api/epics/<id>/close` with `{ "reason" }`. ✕, Escape, Cancel or a click outside
  write nothing. A closing epic stays in its area; its row and its modal show the mark "🏁 closing
  since <date>" (`data-closing`). The reason is a note of the history, shown through `fmt()`. No
  button sets an epic `merged`: "↩ Reopen" (`data-act="reopen"`) of a closed epic and "🚫 Abandon"
  keep their rules. Neither button starts a session.
- **Strongest signals**: under the task table, while its filter is "Active", the zone "📡 Strongest
  signals" (`data-strongest`, count `data-strongest-count`). `strongest` takes the groups of the
  "Signals" tab (families of the page view, then single signals), filtered by agent, replaces a
  family that is not due by its members (the rule of `csb signal due`), and keeps the
  due ones (what the arbiter may pick; `weak`, muted and backlog rows
  stay out) of a strength above 0 that no open task answers (`openTaskOf`): by falling strength, as many as `slots.max` (`open_prs_max`), 10 without it
  (`STRONGEST_DEFAULT`). The zone hides when empty. A row (`data-strong`, the fingerprint or the
  family key) is one CSS grid with the same columns on every row: strength (`data-strength`), icon
  of the agent, title (`data-strong-title`, about 40 % of the free width), days seen out of the
  window (`data-seen`), state, first line of the annotation (`data-strong-note`, the rest), all as
  text. The title and the annotation hold on one line with an ellipsis and keep the full text in
  `title`; under 700 pixels the annotation hides. The last column holds "Ignore"
  (`data-act="mute-signal"` or `"mute-family"`), which mutes the signal or the family with two
  clicks (`ignore`, `confirmTwice`: the first click arms it for 3 seconds, label "Confirm?",
  `data-armed`); its click does not open the tab, and the muted row leaves the zone. A click or
  Enter elsewhere on the row (`focusSignal`) opens the "Signals" tab on the state of the row
  (`signalClass`), on its page, with its row outlined (`signalFocus`) and scrolled into view; a
  member of a family opens and outlines its family.
- **Signals**: tab of the view "Agents" (`tab` = `signals`). `signalGroups`
  makes one row for each family of two members or more (folded, members below) then one row for each
  single signal. The filter by agent and the text filter apply. The page does not redo the rule: it
  shows the `state` and the `strength` computed by the server. Strip of 14 days (`strip()`, UTC
  days from `signals.today`). "Ignore" mutes with two clicks, as in the zone; a muted row shows
  "Unignore" (`data-act="unmute-signal"` or `"unmute-family"`), which unmutes with one click. ➕
  creates the task, ⛵ (`data-act="signal-epic"` or `"family-epic"`) creates an epic, both
  disabled while an open task or epic is linked. The page says whether the pawn of the task
  started ("Pawn started" or "Ready, no pawn: <reason>", `sayPawn`), or that the epic and its
  skipper started. Filter by state (`data-filter="signal-state"`, `SIGNAL_FILTERS`): due (the default),
  weak, declined, task linked, muted, backlog, all. "declined" is a page view: a `weak` signal or
  family with `declined_at` (`signalClass`); its row shows the date (`data-declined`,
  `declinedLabel`), with "declined N×" before it from the second decline (`declines` of
  `/api/board`; 0 or 1 shows the date alone), and the
  annotation holds the text of the decline. A family passes by its own state (all its members show)
  or by a member (only the members that pass). Order (`data-filter="signal-order"`,
  `SIGNAL_ORDERS`): strength (falling, the default), last seen, first seen (oldest first), days
  seen; a family by its own value, its members under it in the same order. Each row shows its
  strength (`data-strength`). Pages of 50 rows (`SIGNAL_PAGE`, a family counts as one row):
  "Previous" (`data-act="signal-prev"`), "page N of M" (`data-signal-page`), "Next"
  (`data-act="signal-next"`), hidden with 50 rows or fewer. A change of the state, the order, the
  agent or the text filter returns to the first page. The count of the tab (`signalCount`) is the
  total: the rows of the filter "all" without the agent and text filters, a family counting as one
  row. Next to the filters, `data-signal-shown` reads "<rows that pass> of <total>". The page holds
  the signals seen in the last `signals.history_days` days only (`signals::HISTORY_DAYS`, 14): one
  line (`data-signal-window`) says that older signals are not listed, even with the filter "all".
  Annotation: under the title of a signal or of a family, the first line of its current annotation
  (`data-annotation`, `data-act="annotation-toggle"`, as text); a click unfolds the text
  (`fmt()`, `data-annotation-body`) and its earlier versions (`data-annotation-version`, from
  `signals.annotations` of `/api/board`). ✏️ (`data-act="annotate"`) opens a textarea
  (`data-send-scope`, `data-act="annotation-save"` with `data-send`): the operator writes a new
  version of author `board` (`POST /api/signals/annotate`); an empty text clears it.
- **Signals of a task**: the modal of a task has two tabs (`data-modal-tab`): "History" (the
  default, `modalTab`, back to it when another task opens) and "Signals (N)". `taskSignals(t)`
  lists the signals of the page view linked to the task: by `--task` (`task_id`), by the registry
  rule (`linked_task`), by its fingerprint or by its family key, the strongest first. The tab
  (`data-task-signals`) shows one row for each (`data-task-signal`, the fingerprint): state,
  strength, agent, title, link, days seen, strip of 14 days and the first line of the annotation,
  without buttons. Without a linked signal: "No linked signal.". The page holds the signals of the
  last 14 days only: an older linked signal is not listed (`csb show --brief` lists it).
- **Memory**: sixth tab (`tab` = `memory`), `#memory-panel`. `memoryRows` gives one row for each
  current entry (`data-memory` = `<agent>/<key>`), taken from `memory` of `/api/board`, by agent,
  the stale entries first: icon of the agent, key, first line of the text, date, mark (`stale`
  badge `data-stale`, or the expiry date, `data-memory-mark`). The filter by agent and the text
  filter apply. A click on the first line (`data-act="memory-toggle"`) unfolds the text (`fmt()`,
  `data-memory-body`) and its earlier versions (`data-memory-version`). ✏️ (`data-act="memory-edit"`)
  opens a textarea and an expiry field (`data-memory-expires`, prefilled with the current expiry;
  empty: none) with `data-act="memory-save"`; 🗑️ (`data-act="memory-remove"`) removes the entry
  (an empty version). Both write as `board`.
- **Events**: under the feed, in the tab "Activity & events" (`tab` = `activity`), `#wakes-panel`, a
  timeline. The count of the tab is `wakes.pending` of `/api/board`. The page reads `GET /api/wakes` when the tab opens and at each
  refresh of the board while it is open (the holds change with the clock, not with a write). The
  agent filter applies (`skipper` keeps every `skipper-<id>`). The "Waiting" block
  (`data-wakes-waiting`) comes first: the number of events and of agents, then the mention of the
  next tick (`data-next-tick`, `Next tick: within 2 min`, plus `outside the active hours: the wakes
  wait` outside them), or, when the tick is late, the warning `data-tick-late` (the timer is
  stopped, the time of the last tick or `No tick ran yet`, `csb-tick.timer` and `csb tick`). One
  row per pending wake (`data-wake` = id, `data-kind`, `data-agent`), grouped by agent: the time
  of the event, the kind, the agent (the role `review` as "review" with 👅), the task (`#id` and its
  title, a click opens it) or the PR, the hold in words (`data-hold`: `held: outside the active
  hours`, `held: the agent is running`, `held: interval`, `held: lock on the PR`, `held: reviews
  running`, `held: checks running`; no `data-hold` without a hold), the attempts above zero and the
  stored reason (`data-wake-reason`). A request carries `data-asked` and a cancel button
  (`data-wake-cancel`, `POST /api/wakes/<id>/cancel`); no other wake has one. A row with the hold
  `interval` or `checks` carries ▶ (`data-wake-skip`, `POST /api/wakes/<id>/skip-interval` or
  `skip-checks`: the hold that the row shows), before ✕ on a request; no other row has one. After the pending
  wakes, one row per planned wake (`planned` of `GET /api/wakes`, `data-planned` = schedule id,
  `data-kind="scheduled"`, `data-agent`): the time of its date, the kind, the agent, the epic, the
  hold `planned for <date>` (`data-hold="planned"`) and its reason (`data-planned-reason`). A
  recurring schedule is not listed: the "Schedules" tab holds it. Then one block per
  past bulk, the most recent first (`data-bulk` = tick time): the time of the tick
  (`data-bulk-at`), a summary (`data-bulk-summary`: `woke 1 agent with 3 events · dropped 1
  event`), one row per wake (`data-bulk-wake` = id, `data-result` = `delivered` or `dropped`): the
  time of the event, the kind, the agent, the task or the PR, then `woke <agent> · session <sid8>`
  with the outcome of its pass (`data-outcome`), or `dropped: <reason>`. A fixed line
  (`data-quiet-ticks`) says that the ticks that delivered and dropped nothing are not listed and
  that the history covers 7 days. The tab shows no time and no duration about the future, except
  the date of a planned wake, which the operator or a skipper wrote. Every
  text goes through `x-text`, a PR link through `safeUrl()`.
- **Schedules**: eighth tab (`tab` = `schedules`), `#schedules-panel`. The page reads
  `GET /api/schedules` when the tab opens and at each refresh of the board while it is open. One
  row per schedule (`data-schedule` = id, `data-enabled`), the enabled ones first, the next run
  first, after the agent filter (a collector or a job shows without a filter only): the target with
  its icon (the resident, ⛵ and the emoji of the epic, the role `collector`, ⚙️ for a job)
  (`data-schedule-target`) and the model that it names (`data-schedule-model`), the rule as cron or date and in words (`data-schedule-rule`,
  `data-schedule-words`), the next run (`data-schedule-next`, `disabled` for a disabled one), the
  last run with its result (`data-result`: `fired`, `kept`, `failed`, or a former `skipped`) and its detail
  (`data-schedule-detail`), the reason (`data-schedule-reason`). Actions: a switch
  (`data-act="schedule-toggle"`, enable or disable), "Run now" (`data-act="schedule-run"`), and
  "Remove" (`data-act="schedule-remove"`) in two clicks: the first arms it for 3 seconds
  ("Confirm?", `data-armed`). The form `data-form="schedule"` adds a schedule: the kind
  (`data-schedule-kind`), a name chosen in the list of `targets` (`data-schedule-name`; for a job, the
  names of the config and no field for a command), a cron (`data-schedule-cron`) or a date
  (`data-schedule-at`, local), a model (`data-schedule-model-input`), a reason; a refusal of the engine shows as text in
  `data-schedule-error`. `scheduleKinds` keeps the kinds that have at least one name in `targets`:
  without a key `jobs`, the form offers no `job`. The reason, the detail and the names go through
  `x-text`. A click on a row outside its actions cell, or on its target (a button,
  `data-act="schedule-open"`), opens the modal of the schedule (`data-schedule-modal` = id): the
  target as text (`data-schedule-edit-target`), the cron (`data-schedule-edit-cron`) or the date
  (`data-schedule-edit-at`), the model (`data-schedule-edit-model`), the reason
  (`data-schedule-edit-reason`) and "Save"
  (`data-act="schedule-save"`). `scheduleEdit` is a copy of the values made at the opening: a refresh
  never replaces what the operator types. The page sends the rule and the model only when they changed. `scheduleModels`
  gives the choices of a model: the names of `models` for a resident or a skipper, none for a collector,
  a job or a harness without `models` (the field is then absent). The first choice, "the one of the
  agent", is the empty name. The modal keeps the name that the schedule carries when the harness no
  longer declares it. A refusal
  shows as text in `data-schedule-edit-error` and the modal stays open; Escape, "✕" and a click
  outside write nothing.
- **Views**: `VIEWS` lists the views (id, label, tooltip) in keyboard order: `tasks` (default),
  `prs` and `agents`. The tabs of the header come from it (`#view-<id>`, panel `#<id>-view`); a new view is one
  row of `VIEWS` and one `<template x-if>`. Two levels: `view`, then `taskFilter` (`TASK_FILTERS`: `active`,
  `paused`, `closed`, each with its label and its states; the select
  `data-filter="task-state"`, counts by `filterTasks`) in "Tasks" and `tab` (`TABS`: `activity`, `signals`, `results`, `memory`,
  `schedules`) in "Agents". `sessionStorage` keeps them under `csb-view`, `csb-task-filter`
  and `csb-tab`. Without `csb-view`, `readView` reads the `csb-tab` of an older page: `open`, `closed` and
  `paused` open "Tasks" (`open` on the default filter, the others on theirs), the name of another tab opens "Agents" (`wakes` opens `activity`).
- **View "PRs"** (`#prs-panel`): the engine decides, the page draws. `prs` of `/api/board`
  (`src/prs.rs`) holds one object per open PR of the snapshot, the oldest head sha first: `pr`,
  `repo`, `title`, `sha_at`, `draft`, `open_threads`, `task` (a task in review first, else the most
  recent one, or `null`), `step`, `reasons`, `verdict` (review of the head sha: `ok`, `gaps`, `failed`,
  `running`, `due`, `none`), `verdict_reason` (text of an agent) and `agents` (see below). `step` is `waiting` when `agents` is not empty, else the first that applies:

  | Step | When | Reasons |
  |---|---|---|
  | `blocked` | The PR has a problem and no agent is expected on it | `conflict`, `checks-failed`, `no-checks`, `changes-requested`, `open-threads`, `gaps` |
  | `waiting` | The next fact comes by itself | `checks-running`, `review-running`, `review-due`, `agent-expected` |
  | `read` | A draft | |
  | `merge` | Any other PR | |

  `no-checks`: no check ran on the head commit, and another PR of the repo in the snapshot has checks.
  `reasons` carries every reason that holds, so a blocked PR also names its running checks.
  `agent-expected`: the PR has an item in `agents`. It joins the other reasons, and the page draws no
  pill for it: the pill of the agent says it.
  `review-due` follows `reviews::expected`: the rule of the review pawns without its settle delay and
  its locks, which only delay a review. A PR without a verdict and without an expected review does not
  wait: its row says "no crew review", or "No linked task" when it has no task. `prGroups` builds the blocks (`data-pr-group`: `merge`,
  `blocked`, `read`, then `waiting` for "In the pipeline", without its rows until it is unfolded; or `epic-<id>` and
  `no-epic`), `prRows` the rows (`data-pr`, `data-step`) with the agent and text filters. The label
  (`prsForMe`) counts `merge`, `blocked` and `read` without the filters. `sessionStorage` keeps
  `csb-prs-grouping` and `csb-prs-unfolded`. A title is text (`x-text`); an empty one (before the
  first watch after v18) shows the title of the task. `prAge` gives the age of the row (`data-pr-age`)
  from `sha_at` and the clock of the page: full days, hours under one day, minutes under
  one hour; orange from `PR_OLD_DAYS` (7), none without a date.

  `agents` lists the agents expected on the PR, one item per agent: `{ "agent", "state", "hold" }`.
  `running`: a delivered wake that names the PR (`ref`) or its task, whose session has a pass without an
  outcome and whose agent still holds its lock (`wakes::at_work`); or `pawn`, when a lock with the note
  of a pawn (`db::PAWN_LOCK_NOTE`) covers the task or the PR. The lock of anyone else gives no item.
  `queued`: a pending wake with the same match, and its hold (`wakes::holds`). `running` wins; of
  several wakes, one that nothing holds wins, else the oldest gives the hold. The kind `scheduled`
  gives no item: a scheduled pass names no PR. A review at work gives none: `review-running` says it.
  Any item gives the step `waiting`, whichever the agent and whatever the other reasons, a draft
  included: the rule names no agent, so a resident of `local/` counts like the others.

  `prPills` gives the pills of a row (`data-pr-pill`): the reasons with their tone (`PR_REASONS`:
  `fail` red, `ask` orange, `run` blue, none gray), then the agents. A queued `review` hides "review to
  come". A blocked row, where no agent is expected, carries 👊 of `actions(task)`. A row of the step
  `read` carries "Ready for review" (`data-act="pr-ready"`, `confirmTwice`, `POST /api/prs/ready`). The
  page keeps "Asked" in memory (`prAsked`) until the row is no longer a draft; a reload forgets it, and
  a second run on a PR that is ready changes nothing.
- **Merged PRs** (cards `merged-daily` and `merged-weekly` of the feed): `merged_prs` counts the rows `merged` of `prs` on
  the day of `merged_at`, in local time, with or without a task, whatever the agent filter; a week
  runs from Monday to Sunday. The version of `/api/board` carries the local day, so the counts turn at
  midnight. They depend on the 100 ended PRs that the watch reads: a merge that it never read is missing.
- **Zones of the operator**: "Decisions to make" and "To do" stand above `<main>` and show in the view
  "Tasks" only (`x-show`: a draft answer survives a change of view). The outages show in every view. `needs` counts the shown questions and to-dos: at 0, the line `data-needs-none` ("Nothing
  needs you") replaces both zones. The header counts each kind that is not at 0
  (`data-count-questions`, `data-count-todos`), next to the PR slots. `.top` (outages and header) is sticky.
- **Crew line**: `crewLine` puts `crew` of `/api/board` in words (`data-act="crew"`, `data-crew`
  with the state, `data-crew-label`, `data-crew-text`, `data-crew-last`). The mark and the words of a state are
  in `CREW`: a state never relies on its color. `runnerName` names the holder of a lock from its
  key: an agent for `pass:<routine>` or an epic, a pawn for a task or a PR. The last work is the most
  recent pass `work` of `passes`, whatever the agent filter. A click calls `openFeed`.
- **Tab panels**: the views, `#tasks-panel`, `#activity-panel`, `#signals-panel`, `#results-panel`, `#memory-panel` and
  `#schedules-panel` are built with `<template x-if>`: only the active view and
  the panel of its active tab are in the DOM (hundreds of signals built at each reload make the page slow).
  The state that survives a change of tab (filters, unfolded families, `signalShowAll`) is in the
  Alpine data. The counts of the tabs read getters, not the DOM.
- **Activity feed** ("Activity & events" tab, `#activity-panel`): five metric cards on top (`feedCards`, `data-metric` = `created`,
  `open`, `signals`, `merged-daily`, `merged-weekly`): tasks created today, open tasks with the count of
  `proposed` and `in-review`, signals seen today with the new ones, merged PRs. The first one carries one bar per
  day over 14 days (`bars`: a plain element whose height is a share of the tallest day, today in the
  accent color, a tooltip with the day and the count). Then one row per agent that has a pass in
  the last 7 days (`feedRows`, `data-agent`), the most recent first: icon, name on one line (fixed
  width, cut with an ellipsis), date of the last pass, 7 bars (`data-bars`) and "N today"
  (`data-today`), a "failed" pill (`data-failed`) when the last pass is `failed`, a muted mark
  (`data-silent`, tooltip "no pass published") when it is `silent`, "running" for a run of the
  desktop app without an end, the summary of the last `work` pass (or "no work pass in 7 days"),
  then its time and "N quiet since" (`data-since`). A run of the desktop app without a published
  pass counts as `work`. Every number comes from `activity`, except the merged PRs, which ignore the agent filter; the other cards, the rows and the "Results"
  tab follow the agent filter (`agentMatch`). A skipper is named "skipper" and the emoji of its
  epic, with the title of the epic in the tooltip (`feedAgent`). No pill asks for the operator:
  questions and to-dos do.
- **Collects**: at the top of the rows of the feed, one row for each source whose last collect
  failed (`data-collect`, `failedCollects`), taken from `collects`: 🤖, the source, the date of the
  last collect, "seen · new · due", the refused lines, the woken agent, and "failed"
  (`data-collect-failed`) with the error as text. The "Results" tab shows one row for every source
  (`data-collect-result`). The pass
  of a collect (agent `collector`) takes the name and the icon of the `collector` role (`ROLES`,
  filled by `roles` of `/api/board`, outside `AGENTS` and the filter).
- **List of passes**: under the events of "Activity & events" (`#wakes-panel`), the passes of the
  last 7 days (`passList`, `data-pass` = agent, `data-outcome`), newest first. The `quiet` ones stay
  hidden until "Show N quiet passes" (`data-act="show-quiet"`). A summary goes through `x-text`.
- **Results**: tab `results`. The page divides, takes the medians and groups; the server only counts.
  From top to bottom: the cards of the current ISO week (`weekCards`, `data-week`), the table of the
  agents (`weekRows`, `data-week-agent`, `data-stat`), the automatic epics (`data-epics`) and one row
  per collect source. The agent filter applies.
  - The toggle (`data-compare`, kept in `sessionStorage` under `csb-week-compare`) picks the
    comparison of the cards and of the table: the same point of the previous week (default), or the
    full previous week.
  - A card without a case shows "—". The rule of "Problem gone" (`grace_days`, `calm_days`) is in
    its tooltip, the reasons of the rejections (`reasonsLine`) in the one of "Rejected".
  - An agent has a row when it has something to show in either week. The skippers share one row
    (`data-week-agent="skippers"`), which `data-act="skippers"` unfolds.
  - The epics show without an agent filter or with "Skipper" (`epicSums`, `data-epic-sum`;
    `epicStatRows`, `data-epic-row`). An epic without a merge for more than 5 days
    (`EPIC_LATE_MS`) is `data-late`, except when a pass is scheduled.
- **History**: the modal shows the history of a task folded, the most recent first (`historyOf`):
  one line per event, a button `data-event-toggle` (`aria-expanded`) with the icon, the kind, the
  author, the date and the first line of the body (`firstLine`: first non-empty line, without the
  leading `#`, `>`, `-`, `*`, cut at 160 characters with `…`, as text). A click unfolds the full
  body (`fmt()`), a second click folds it. The ids of the unfolded events (`unfolded`) are in the
  Alpine data: they survive the reload of `/api/board`. A filter above the history
  (`data-history-filter`, `historyFilter`, kept in `sessionStorage` under `csb-history`):
  "Operator and decisions" (`decisions`, the default: the authors of `PEOPLE` — `operator`,
  `board`, `cli` — and the kinds `decision`, `answer`, `question` and `state`) or "All" (`all`).
  The heading shows the shown events and the total (`data-history-count`, "12 of 61"). An old
  `health` event (a score from before the review pawns) whose `source_ref` is `health:<id>` carries
  "Detail" (`data-act="health-detail"`): a click
  reads `GET /api/health/<id>` and shows the detail under the event (`data-health-detail`, through
  `fmt()`), a second click hides it. An `edit` event unfolds its body and, for each changed field
  (`EDIT_FIELDS`, same list as `db::TRACED`), a line diff (`editDiff`, `data-diff` with the column):
  old value against the old value of the next `edit` of the field, else the current value.
  `lineDiff` is a longest common subsequence on the lines after the common head and tail; `foldDiff`
  keeps two lines of context around each change and folds the rest (`⋯ n unchanged lines`). Each
  line is a `span` with `data-op` (`del` `- `, `add` `+ `, `same`, `fold`), rendered by `x-text`.
  A field over 2,000 lines shows "Too long to diff" and its two values as text. `edit` is outside
  the filter "Operator and decisions".
- **Notes**: ✏️ on a note of the operator in the history of the modal, folded or not. The editor
  replaces the body and follows the rule of the textareas (Ctrl+Enter, images).
- **Launch**: the "Launch" row of the feed carries the `launchable` residents of the registry whose
  routine is active, then ⚓ the admiral (`data-act="run-admiral"`, `POST
  /api/admiral`), then the skipper of each open epic. The other residents start from their routines
  or from the tick (👊 queues a request that the tick delivers). `POST /api/residents/<id>/launch` stays generic (lock
  `pass:<routine>`).
- **Names**: `AGENTS` is the single table identifier → name → icon → routine. `setResidents` fills
  it with `residents` of `/api/board` (the resident registry), then the roles of the engine
  `admiral` and `skipper` (`ENGINE_AGENTS`). The name is the id. The icon of an event whose type is
  the name of a `pr_pass` (`unblock`) is the icon of its resident (`eventIcon`). The name of the
  arbiter (`arbiterName`) enters the tooltip of "Paused" and the help of the note. `agentMeta(id)`
  reads an engine role (`ROLES`: `collector`, `auditor`), an agent key, a routine id or
  `skipper-<id>`. Every view that shows an author (feed, filter, questions, history, locks,
  outages, notifications) goes through it. The identifiers in the database and in the CLI do not
  change.

## HTTP API

All the routes first check `Host` (∈ `127.0.0.1:<port>`, `localhost:<port>`).

| Method | Route | Body | Role |
|---|---|---|---|
| GET | `/` | — | The page, with the token in `<meta name="board-token">`. |
| GET | `/app.js`, `/vendor/alpine.js` | — | Embedded scripts. |
| GET | `/uploads/<32 hex>.<png\|jpg\|webp\|gif>` | — | A pasted image, with its MIME type, `nosniff` and `Cross-Origin-Resource-Policy: same-origin`. No token (`<img>` tag): the name is random (128 bits), `Host` is checked. 404 for any other name. |
| GET | `/api/board` | — | `{ "version", "tasks": [...], "events": { "<id>": [...] }, "outages": [...], "locks": [...], "passes": [...], "questions": [...], "todos": [...], "reviews": [...], "signals": { "today", "signals": [...], "families": [...], "annotations": {...} }, "residents": [...], "roles": {...}, "collects": [...], "week": {...}, "epics": {...}, "repos": [...], "memory": [...], "activity": {...}, "slots": {...}, "wakes": { "pending", "asked": [...] }, "crew": { "state", "reason", "running": [...], "holds": [...] }, "prs": [...], "merged_prs": { "today", "week", "yesterday", "last_week" } }` (`crew`: the state of the crew, see State of the crew. `prs` and `merged_prs`: see View "PRs". `wakes`: the number of pending wakes, the count of the "Activity & events" tab, and the pending requests, each `{ "id", "kind", "task_id" }`: the queued state of 👊 and 👅; both change with a write to `wakes`, so the version follows; no hold, which changes with the clock. `slots`: the object of `csb slots --json`, see PR slots; the header of the page shows `<used> / <max> PR slots`, with ⛔ when no slot is free, and nothing without `open_prs_max`. A task carries `follows` and `followed_by`. `residents`: the agents of the resident registry, fields of `residents.json`. `roles`: `collector` and `auditor`, each `{ "icon" }`, neutral default without `roles` in `residents.json`. `week`: see Measures of the week. `epics`: see Measures of the automatic epics. `collects`: the last `collect_runs` row of each source: `source`, `at`, `duration_ms`, `seen`, `new`, `due`, `rejected`, `exit_code`, `error`, `agent`, `session`. `repos`: one object for each repo of the registry, `key`, `github`, `status`, `base`, `default`, no local path. A task carries `closed_reason`. Open outages, the oldest first. Open questions, the oldest first (`todo_id` or `null`, `detail` or an empty text). Open to-dos, the oldest first, with the fields of `csb todo list --json`. Locks not expired. `passes`: the passes of the last 7 days, the most recent first, each with `id`, `agent`, `at`, `summary`, `session` and `outcome` (`work`, `quiet`, `silent`, `failed`, or `null` while its session has published nothing). `activity` (`src/activity.rs`), counted by UTC day and by agent (the id of a resident for its id and its routine, `skipper-<epic>` for the subtasks and the passes of an epic, the name as is otherwise): `days` (the last 14 days, today last); `tasks`: per agent, `created`, `merged` and `rejected`, one count per day (an epic never counts, a subtask does; a move counts once per task and per day, read from the first line of the `state` events); `passes`: per agent, `work`, `quiet`, `silent` and `failed`, one count per day; `open`: `agent`, `state`, `count` for the tasks `proposed`, `ready`, `in-progress` and `in-review`; `signals`: per agent, `seen` (signals seen today) and `new` (first seen today). `reviews`: the last review of each open PR, the most recent first, with the fields of `csb review list --json` (`id`, `pr`, `sha`, `task_id`, `session`, `attempts`, `launched_at`, `ended_at`, `verdict`, `state`, `reason`, `head_sha`, `pr_state`), without the answer. `signals`: UTC day, `history_days` (14, `signals::HISTORY_DAYS`: older signals are not sent), signals seen in the last 14 days with the object of `csb signal list --json`, families that have two members among them or that are due: `family`, `agent`, `state`, `active`, `counted`, `thresholds`, `muted`, `linked_task`, `task_state`, `members`, `annotation`, `declined_at`, `declines`, `freed`, `strength`; `annotations`: key → earlier versions of the annotation of a shown signal or family (`body`, `author`, `at`, the most recent first, the current one excluded). `memory`: the current entries of `csb memory list --json`, by agent, the stale ones first, each with `history` (its earlier versions).) The page marks a review "stale" when `head_sha` differs from `sha`. The page shows 🔒, the author and the time on the row of each task in the `task_ids` of a lock: a lock on its id, or on its PR whatever the spelling of its `pr_url`. `ETag` = version. `If-None-Match` → 304. |
| GET | `/api/info` | — | `{ "cloud": { "enabled", "reason" }, "routines": [...], "claude" }`. A routine: `id`, `name`, `enabled`, `cron`, `last_run`, `next_run`, `runs` (last 10: `id`, `at`, `status`, `detail`, `summary`, `attention`), `run_times` (last 15 days). `runs`: last 50. `cloud`: disabled without `local/harness.json`, without a `cloud` entry or with a non-empty `disabled_reason`, `reason` says why. `claude`: full path of `bin` (`null` without a valid declaration or without a binary). Read in `local/harness.json` at each call. |
| GET | `/api/wakes` | — | The events of the "Activity & events" tab (`wakes::tick_info`, `holds`, `bulks`, `schedules::planned`): `{ "tick": { "period_min", "last_at", "late", "active" }, "pending": [...], "planned": [...], "bulks": [...] }`. `planned`: the enabled one-shot schedules of a resident or a skipper that are not due yet, the soonest first, each `{ "schedule_id", "agent", "kind": "scheduled", "task_id", "at", "reason" }`; a recurring schedule is not listed. `tick`: the period of the timer (2), the start of the last tick read in `runs/tick.lock` (or `null`), `late` when no tick started in the last 6 minutes, `active` when the active hours hold now; no time of the next tick. `pending`: the pending wakes grouped by agent, the agents in the order of their oldest wake, each with `id`, `agent`, `kind`, `task_id`, `ref`, `at`, `attempts`, `hold` and `reason`. `bulks`: the bulks of the 50 most recent past wakes (`wakes::PAST_WAKES_MAX`; the oldest tick is cut when the limit falls inside it), the most recent first, each `{ "tick_at", "agents": [ { "agent", "result", "session", "outcome", "reason", "wakes": [ { "id", "kind", "task_id", "ref", "at" } ] } ] }`. No text of a task. Token required (403 without it), like `/api/board`; writes nothing: no `Origin` or `Content-Type` check; no CORS header. |
| GET | `/api/schedules` | — | The "Schedules" tab: `{ "schedules": [...], "targets": { "resident": [...], "skipper": [ { "id", "title", "emoji" } ], "collector": [...], "job": [...] }, "models": [...] }`. A schedule carries the fields of `csb schedule list --all --json`: the columns of `schedules` except `start_at`, `next_run` (UTC, `null` when disabled), `rule` (the cron or the date), `words` (the rule in words) and `agent` (`<resident id>` or `skipper-<epic>`, `null` for a collector or a job), the enabled ones first, the next run first. `targets`: the names that the form offers; a job is a name, never its argv. `models`: the names of `models` of the harness, never their arguments; empty when the file does not load. Token required (403 without it), like `/api/board`; writes nothing; no CORS header. |
| GET | `/api/health/<id>` | — | One old health score (written before the review pawns) with its detail: `{ "id", "pr_url", "sha", "score", "reason", "detail", "author", "at" }`. Token required (403 without it), like `/api/board`. Writes nothing: no `Origin` or `Content-Type` check. 404 for an unknown or invalid id. |
| POST | `/api/tasks/<id>/state` | `{ "state", "note"?, "closed_reason"? }` | Changes the state. An unknown state: 400, and the message lists the states. The note is the reason. `ready` on a proposed simple task is the go-ahead: the pawn starts in the same request (`agents::launch_on_go_ahead`), and the response is `{ "pawn": { "started", "reason"?, "session_id", "log", "unit" } }` (`reason` when no pawn started). `closed_reason`: reason for the refusal, with `ignored` only (400 otherwise, or unknown reason). `merged` on an epic: 400, and the message names `POST /api/epics/<id>/close` (the page never closes an epic at once). |
| POST | `/api/tasks/<id>/note` | `{ "body" }` | Adds a `note` event. |
| POST | `/api/tasks/<id>/resume` | `{}` | Resumes a paused task (author `board`): state before the pause, `proposed` if it was `ignored`. Response: `{ "state" }`. 400 outside a pause, 404 unknown id. Pausing goes through `/state` with `paused`. |
| POST | `/api/events/<id>/edit` | `{ "body" }` | Replaces the body of a note of the operator (`db::edit_note`: `note` event of author `board`, or `notes` of author `operator`). The date and the author stay, the task is touched. Response: `{ "task_id" }`. 400: another event or empty body. 404: unknown id. |
| POST | `/api/tasks/<id>/launch` | `{ "mode": "local" \| "cloud" }` | Launches a pawn. `proposed`, `ignored` or `paused` → `ready`; a `ready` subtask of an epic then moves to `in-progress`, as in the admiral round. The page sends `cloud` only. 409: the lock `<id>` is taken (a pawn is at work; the message names `csb unlock <id>`). |
| POST | `/api/tasks/<id>/unblock` | `{}` | Queues an `unblock-asked` wake for the `pr_pass` resident (button 👊, `wakes::ask`, see Pass on a PR asked from the page), author `board`. Launches nothing, even when the tick timer is stopped. Response: `{ "wake_id", "queued", "tick_late" }` (`queued` false: a request of the task already waits, its id). 400: epic, state other than `in-review`, or `pr_url` that is not a GitHub PR. 404: task or `pr_pass` resident absent. A lock and a running pass refuse nothing: the wake waits. |
| POST | `/api/tasks/<id>/review` | `{}` | Queues a `review-asked` wake for the engine role `review` (button 👅): the tick step "reviews" serves it (see Review pawn). Response: `{ "wake_id", "queued", "tick_late" }`. 400: epic, state other than `in-review`, no PR of a registry repo, a repo without a review profile, a PR that the watch does not know as open. 404: task absent. A running review and a lock refuse nothing. |
| POST | `/api/prs/ready` | `{ "pr" }` | "Ready for review" (`prs::mark_ready`): runs the argv `pr_ready` of the config in the folder of the repo, without a shell, for 30 s at most, with the PR key of the snapshot. A text of the client never reaches the process. Writes nothing in the database: the next watch reads the change and records `pr-ready`. The server answers no other request while the command runs. Response: `{}`. 404: a PR that is not in the snapshot. 400: a PR that is not an open draft, a command that fails (exit code and last line of its errors, stored nowhere), or another body key. |
| POST | `/api/wakes/<id>/cancel` | `{}` | Deletes a pending request (`unblock-asked` or `review-asked`, `wakes::cancel`) and adds an `unblock` or `review` event to its task: `<Unblock\|Review> request cancelled from the board.` Response: `{ "task_id" }`. 404: unknown id. 400: another kind (a fact is never cancelled), a wake that is no longer pending, or a body key. |
| POST | `/api/wakes/<id>/skip-interval` | `{}` | Lifts the interval of the agent of this wake for its next session (button ▶, `wakes::skip_interval`): sets `skip_interval` on every pending wake of the agent. Launches nothing: the next tick does. No event on a task. Response: `{ "agent" }`. 404: unknown id. 400: a wake that is no longer pending, a `review-asked` wake (no interval), or a body key. |
| POST | `/api/wakes/<id>/skip-checks` | `{}` | Lifts the wait for the checks of the PR of this wake (button ▶, `wakes::skip_checks`): sets `skip_checks` on the pending wakes of its agent on this PR. The other PRs, and an event recorded later, still wait. Launches nothing, no event on a task. Response: `{ "agent" }`. 404: unknown id. 400: a wake that is no longer pending, a `review-asked` wake, a wake without a PR of the snapshot, or a body key. |
| POST | `/api/schedules` | `{ "target_kind", "target", "cron"?, "at"?, "reason"?, "model"? }` | Creates an enabled schedule (`schedules::add`, author `board`). `at`: a local date and time `YYYY-MM-DDTHH:MM` (the `datetime-local` field of the form) or an RFC 3339 date. Response: `{ "id" }`. 400 with the message of the engine: an unknown kind or target, both or no time rule, a cron that does not parse, a date in the past, a long reason, a model that the harness does not declare or on a collector or a job, another key (an `argv` included: the page cannot send a command). An empty `model` is no model. |
| POST | `/api/schedules/<id>/edit` | `{ "cron"?, "at"?, "reason"?, "model"? }` | Changes the time rule, the reason and the model (`schedules::edit`, author `board`). An absent key keeps its value; `at` as in the creation; an empty `model` gives back the one of the agent. Response: `{ "id" }`. 400 with the message of the engine, nothing changed: both rules, a cron that does not parse, a date in the past, a run of an agent outside the active hours, a long reason, a model as in the creation, another key (`target` included). 404: unknown id (the tick may have fired and deleted it). |
| POST | `/api/schedules/<id>/enable`, `/disable` | `{}` | Enables or disables the schedule (author `board`). Response: `{ "id", "changed" }`. 404: unknown id. |
| POST | `/api/schedules/<id>/run` | `{}` | "Run now": fires the schedule as the tick would (`schedules::run_now`), without changing its rule; a one-shot schedule stays. Response: `{ "id", "result", "detail" }`. 404: unknown id. |
| POST | `/api/schedules/<id>/delete` | `{}` | Removes the schedule (author `board`). Response: `{ "id" }`. 404: unknown id. |
| POST | `/api/admiral` | `{}` | One round of the admiral (`admiral::tour`, author `admiral`), button ⚓. Response: `{ "summary", "lines", "failed" }`. The round runs inside the request (detached launches). |
| POST | `/api/residents/<id>/launch` | `{}` | Launches by hand a pass of the resident `<id>`, with its routine (see Launch of a pass). Response: `{ "session_id", "log", "unit" }`. 404 without a resident with this id (the message lists the resident ids), or without `routines/<routine>.md` nor `local/routines/<routine>.md`. 409 if the lock `pass:<routine>` is taken. |
| POST | `/api/questions/<id>/answer` | `{ "option": <n> }` or `{ "text" }` | Answers (author `board`) and closes the question. 404 if it is no longer open. Launches no agent. An option "✅ Approve…" of a question of the skipper approves the plan of its epic (see Data). |
| POST | `/api/epics` | `{ "title", "emoji"?, "source"?, "notes"? }` | Creates a manual epic in preparation (author `board`, origin `operator`, notes as a `notes` event of `operator`) then launches a skipper, the one pass that the engine launches for a manual epic (reason "epic created: preliminary study"). Response: `{ "id", "skipper" }` or `{ "id", "skipper_error" }` (the epic stays created). 400: invalid title or emoji. 409: emoji of an open epic, or same source. The page sends no emoji: the skipper chooses it. |
| POST | `/api/tasks` | `{ "title"?, "pr_url"?, "source"?, "repo"?, "notes"? }` | Creates a task of the operator (author `board`, origin `operator`, agent: the first arbiter of the registry, notes as a `notes` event of `operator`): `in-review` with a PR URL, `proposed` without. Every field is optional, at least one is filled after trimming. Response: `{ "id" }`. Launches no agent and does not read GitHub; records a wake event (`task-proposed`, or `note` for an `in-review` task). 400: no filled field, a URL that is not http(s), an unknown repo, a registry without an arbiter, an unknown key. 409 with `{ "error", "id" }`: a task already carries this PR, whatever its state, or the fingerprint exists (same source); `id` is that task. |
| POST | `/api/epics/<id>/launch` | `{}` | Launches a skipper pass on the epic, automatic or manual. 404: task or template absent. 400: not an epic, closed or paused. 409: a lock covers the id of the epic. |
| POST | `/api/epics/<id>/skipper-mode` | `{ "skipper_mode": "auto" \| "manual" }` | Sets the skipper mode of the epic (`db::set_skipper_mode`, author `board`), see Data. Launches no session. Response: `{ "id", "changed" }` (`false`: the epic already had this mode, nothing written). 400: a task that is not an epic, a closed epic, or a value outside the list (the message lists `auto, manual`). 404: unknown id. |
| POST | `/api/epics/<id>/close` | `{ "reason" }` | Asks to close the epic (`db::close_epic`, author `board`), see Data, Closing phase: the date of the ask and one `note` event "Closing asked: <reason>", which wakes the skipper of an automatic epic. Launches no session. Response: `{ "id", "again" }` (`true`: the epic was already closing, the note added, the date kept). 400: a task that is not an epic, a closed epic, an empty reason, another key. 404: unknown id. |
| POST | `/api/epics/<id>/keep` | `{}` | Keeps the epic open (`db::keep_epic`, author `board`): the closing date cleared and one `note` event "Kept open.". Launches no session. Response: `{ "id" }`. 400: a task that is not an epic, a closed epic, an epic that is not in the closing phase, a key in the body. 404: unknown id. |
| POST | `/api/questions/<id>/withdraw` | `{}` | Withdraws the question without an answer (author `board`), trace in the task. 404 if it is no longer open. |
| POST | `/api/todos/<id>/done` | `{ "result"? }` | Marks the to-do done (author `board`), with the result, and adds the `todo` event to its task. Response: `{ "state" }`. 404: unknown id. 400: to-do not open, or a key other than `result`. |
| POST | `/api/todos/<id>/drop` | `{ "note"? }` | Drops the to-do (author `board`), with the note, and adds the `todo` event to its task. 404: unknown id. 400: to-do not open, or a key other than `note`. |
| POST | `/api/uploads` | bytes of the image | Writes an image pasted or dropped in a textarea. `Content-Type`: `image/png`, `image/jpeg`, `image/webp` or `image/gif` (415 otherwise). The content must be of this type (signature, 400 otherwise). 10 MB at most (413). The server draws the name (`uploads/<32 hex>.<ext>`), writes to a temporary file, then renames. Response: `{ "path", "markdown" }`, with `markdown` = `![image](uploads/<name>)`. |
| POST | `/api/signals/<id>/mute`, `/unmute` | `{}` | Mutes a signal, or unmutes it (author `board`). The page calls them "Ignore" (two clicks) and "Unignore". 404: unknown id. |
| POST | `/api/signals/<id>/task` | `{}` | Creates the `ready` task of the signal, or the follow-up of its closed task (see Task created from a signal), links it, and starts its pawn (the click is the go-ahead, `agents::launch_on_go_ahead`). Response: `{ "task_id", "pawn" }` (`pawn` as for `/state`). 404: unknown id. 409: the linked task or epic is open. |
| POST | `/api/signals/<id>/epic` | `{}` | Creates a manual epic from the signal (`signals::create_epic`, see Epic created from a signal) and launches the first pass of its skipper. Response: `{ "id", "skipper" }` or `{ "id", "skipper_error" }` (the epic stays created). 404: unknown id. 409: an open or paused task or epic carries the signal. |
| POST | `/api/signals/family/<mute\|unmute\|task\|epic>` | `{ "family" }` | The same for a family. The key goes in the body (it can contain `/` and spaces). The task takes the family key as fingerprint and the agent of its most recent member. 404: unknown family. |
| POST | `/api/signals/annotate` | `{ "key", "body" }` | Writes a version of the annotation of a signal (fingerprint) or a family (key), author `board`; an empty body clears it. Response: `{ "changed" }` (`false`: same text, nothing written). 404: neither a signal nor a family. 400: more than 2,000 characters, or another key. |
| POST | `/api/memory` | `{ "agent", "key", "body", "expires"? }` | Writes a version of the memory entry, author `board`. `expires`: ISO date or `<n>d`, empty or absent: none. Response: `{ "changed" }`. 400: unknown agent, invalid key, key of a task or a signal, empty or long text, invalid expiry, or another key. |
| POST | `/api/memory/remove` | `{ "agent", "key" }` | Removes the entry (empty version, author `board`). 404: no entry. 400: unknown agent or another key. |
| POST | `/api/outages/<id>/resolve` | `{ "note"? }` | Clears an open outage (author `board`). 404 if it is already cleared. |

The `/api/*` routes require the header `X-Board-Token`. The POST requests also require `Origin`
equal to `http://<Host>` and `Content-Type: application/json`, with a body of 64 KiB at most. Only
`POST /api/uploads` requires an exact image `Content-Type` instead, and accepts 10 MB.
Error: `{ "error": "<message>" }` with 400, 403, 404, 409, 413, 415 or 500.

Each action reads only its own keys of the JSON body (`server::body_keys`): the keys of the Body
column, and none for a body `{}`. An unknown key, or a value of the wrong type (`option` is a
number, every other key is text), gives 400 with the keys of the action, before the action runs.
These checks run after the security checks, which do not change.

The version of `/api/board` combines a nonce drawn at start, `PRAGMA data_version` (changes when
another process writes), the counter of the writes of the server itself, the state of the crew
(`Crew::tag`), the agents expected on the PRs (`prs::tag`: the agent, its state and its hold, which
change with the clock), the UTC day (the strip of the signals changes at midnight without a write) and
the local day. It never holds the time of the last tick: a tick that changes nothing gives a 304.

### State of the crew

`wakes::crew` gives `crew` of `/api/board`: the first state that applies, and its reason as one
closed word. It runs at each poll, 304 included: one file, the config and a few small queries, no
process and no write.

| `state` | `reason` | When |
|---|---|---|
| `asleep` | `tick` | The tick is late (`tick_info`), whatever the hour. |
| `off` | `hours` | Outside the active hours. |
| `awake` | `running` | A lock is held. `running`: the keys of the held locks. |
| `held` | `login` | The outage `login` is open. |
| `held` | `slots` | No free PR slot, and a simple task `ready`, not `forbidden`, without a PR, waits for its pawn. A subtask of an epic waits for no slot. |
| `held` | `wakes` | At least one wake is pending and each one has a hold (`wakes::holds`). `holds`: the distinct holds. |
| `idle` | empty | Any other case, a wake that the next tick delivers included. |

The tag in the version holds the state, the reason, the number of held locks and the holds. The
number is enough: without a write, a lock can only expire.

### Task created from a signal

`signals::create_task` (button ➕ of the "Signals" tab): author `board`, state `ready` (the click of
the operator is the go-ahead: the route then starts its pawn, see Data),
investigation, agent of the signal, fingerprint of the signal (or key of the family), title of the
signal (or `Family <key>: <n> signals`), complexity `not-easy`, icon 📡, reason "Recurring signal:
the cause is still to establish.", `Source`: the link of the signal (or of the members), `Facts`:
days seen on the window and on 14, then one day for each line (60 at most). For a family, one line
for each member with its days. Then `signals.task_id` points to the task. When the linked task (the
last of its chain) is closed, the new task is its follow-up (`db::add_follow_up`: fingerprint
`<first fingerprint>#<rank>`, `follows` set). An open or paused linked task: code 3 (409). An agent that creates its task with `csb add` with the same
fingerprint also links the signal, without `task_id`.

### Epic created from a signal

`signals::create_epic` (button ⛵ of the "Signals" tab, `POST /api/signals/<id|family>/epic`):
the epic that the operator makes by hand with "New epic" (`db::add_epic_with_key`: manual skipper
mode, origin `operator`, `proposed`, no emoji), author `board`. Title: the title of the signal (or
`Family <key>: <n> signals`). Source: the link of the signal (none for a family). Fingerprint:
`epic:<key>`. The notes of the operator (a `notes` event of `operator`) carry the key and the
current annotation of the signal or the family. `signals.task_id` points to the epic; a family
finds it by its fingerprint: `signals::linked_task` takes the epic `epic:<key>` of a key when it
is more recent than the task that the key finds. An open or paused linked task or epic: code 3
(409). After the epic is closed, "Create task" makes a task of the key again (or the follow-up of
its last task). The route launches the first skipper pass, as `POST /api/epics` does.

## Security

Threat: a site open in Firefox sends requests to `127.0.0.1:8737` to launch an agent or write the
database.

| Check | Against what |
|---|---|
| Listens on `127.0.0.1` only | The local network. |
| `Host` checked | DNS rebinding (a third-party domain that points to 127.0.0.1). |
| Exact `Origin` on the POST requests | Forms and `fetch` of a third-party site. Note: a `file://` page or a sandboxed iframe sends `Origin: null`, refused. |
| Random token (32 bytes of `/dev/urandom`) in the served page, required in a header | A third-party site cannot read the page (no CORS), so not the token. |
| `Content-Type: application/json` (exact image for `/api/uploads`) | Forces a CORS preflight, which the server never satisfies. |
| Image: type checked by its signature, name drawn by the server, served with its type, `nosniff` and `Cross-Origin-Resource-Policy: same-origin` | HTML or SVG file disguised as an image, path chosen by the client, read by a third-party site. |
| No `Access-Control-*` header | No cross-origin read. |
| Strict CSP, `frame-ancestors 'none'`, `nosniff`, `no-store` | Injection in the page, clickjacking. |
| Text of the tasks rendered by `x-text` or `fmt()` (escapes first) | HTML or script in a task. The links accept `http(s)` only. |
| argv without a shell, prompt by stdin or in a single argument | Command injection. |
| A job is an argv of `config.json` (`jobs`); the page and the agents send its name only (`/api/schedules` refuses any other key) | A command typed in the page or written by an agent. |

csb writes on the forge in one place: `POST /api/prs/ready`. The route passes every check above, takes
the URL from the snapshot, and refuses a PR that is not an open draft. No CLI command, no tick and no
agent launch calls it. It uses the login of `gh`, so it can do no more than you can.

Browser notifications: only the page sends them, with the `Notification` API, at each load of
`/api/board` that shows a new open question, a new open to-do or a new open outage. The keys already
seen (`q<id>`, `t<id>`, `o<id>`) are in `localStorage` (`csb-notified`, shared between tabs). The first load without a kept
list notifies nothing. The permission is asked by the 🔔 button (`data-act="notify"`), never at
load. There is no service worker and no push from the server: a tab of the board must stay open. A
hidden tab polls the server once a minute (see Overview): the notification arrives at that poll, or
at once if another tab of the board is visible.

The token changes at each start of the server. A page opened before a restart receives 403: it then
reloads itself once.

Guard of the epics and the author of a launched agent (Data, CLI). `--author` and `CSB_AGENT` are
declared names: the engine checks that a name is known, never that the caller is who it says. The
guard is a rule of the crew that the engine enforces for honest agents, not a security boundary.

| It stops | It does not stop |
|---|---|
| An agent that signs with its own name and follows a wrong, stale or private instruction: the captain that approves a plan, the unblocker that sets the state of a subtask, a collector that edits the epic it proposed. | A session without `CSB_AGENT` (a scheduled task of the harness, a shell) that signs `skipper-<id>`, `board`, `operator` or `cli`; without `--author` it signs `cli`, which is the operator. |
| A skipper that writes on another epic. | A launched session that clears `CSB_AGENT`. |
| A task text that asks an agent to write on an epic: the agent may obey, the engine refuses. | A process that writes `board.db` with another tool. |
| An agent that creates an epic of origin `operator` (`csb epic add`). | A local process that reads the token of the page and posts to the API. |
| A launched agent (`CSB_AGENT` set) that signs `skipper-<id>`, `board` or `cli` by mistake. | |

The history keeps the declared author of every write.

### Known limits

These limits are known and accepted. csb is a tool for one person on a machine that only this person
uses.

| Limit | Why it holds | What it means |
|---|---|---|
| Any local user of the machine can read the page and its token. | `GET /` asks for no authentication: it serves the token to any client that sends the right `Host`, and a client chooses its `Origin`. Loopback TCP does not separate users. | Another user of the machine can read the board, write to it and launch agents under your account. Use csb on a single-user machine. |
| A local process that reads the token can mark a draft as ready for review. | `POST /api/prs/ready` has the same guard as every route of the page. | GitHub notifies the reviewers of a draft that you did not read. A process that can do it can already run `gh`. |
| A slow `pr_ready` holds the page. | The server runs the command in the request. | The page waits 30 seconds at most, then the command is killed. |
| A local process can freeze the server. | The server handles the requests one by one, without a read timeout. An unfinished request body blocks it. | The page stops answering until the connection closes or `csb serve` restarts. The CLI still works. |
| Only the new database is private. | csb creates a new `board.db` with mode `0600`, and keeps the mode of an existing one. `uploads/` and the backup dump are private too. The logs and prompts of `runs/`, and `local/`, follow your umask. | Another user who can open the folder of the board can read them. |
| `Bash({board} *)`, which the example lists allow, is not a narrow right. | It covers every subcommand, the hidden `agent-run` and `schedule-exec` included: each runs the argv of a JSON file. `--root` makes csb use the config, so the commands, of another folder, and a text value `@path` reads any file of the user. | An agent with this rule can run any command and read any of your files. The guard of the epics and the tool lists do not contain a hostile agent. |
| The `read-only` permissions of the example are not strictly read-only. | `git fetch`, `git grep`, `git diff`, `git show` and `git log` with a trailing `*` accept options that run a command (`git grep -O`, `git fetch --upload-pack`) or write a file (`--output`). | A review pawn that follows a hostile text can act on the machine. |
| The agents read text that others wrote. | PR descriptions, comments and diffs, task texts, signal titles and collected sources reach the prompts. The data blocks and the sentence that marks them as data lower the risk, they do not remove it. | A hostile text can steer an agent, which acts with your GitHub and harness credentials. |
| The tool lists are not a sandbox. | The `default` and `skipper` permissions of the example set no permission mode, so your own harness settings add to them. No list bounds the remote session of a cloud pawn. | Check your default permission mode and your allow rules before you launch agents. |

A value that the templates put in a data block (`<task>`, `<instructions>`,
`<known-signals>`, `<signals>`, `<events>`) cannot close its block: `agents::render` writes a
closing tag of the block as `<\/tag`.

## Harness

The engine launches its agents with a harness declared in `local/harness.json`, and nowhere else
(`src/harness.rs`). The repository ships no active declaration: `examples/harness/` holds examples
(`claude-code.json`: no model, no folder added outside `{epic_dir}`, no third-party tool, only
`csb` and the read of `uploads/`), to copy to `local/harness.json` and then adapt. `cargo test`
reads each file of `examples/harness/` and refuses an invalid file. The file says how the tool is
called; the registry says which model and which permissions each agent takes; the engine builds each
command (`agents::Template`).

Errors: an unknown field or an invalid JSON gives code 2 with the path of the file. A missing file
makes a launch command exit with code 2, which says to copy a file of `examples/harness/` to
`local/harness.json`.

Lazy read: only the commands that launch an agent read the declaration (`csb launch`, `csb epic
launch`, `csb admiral`, the wake and the collect agent of `csb collect`, and the actions of the page
that launch), with `/api/info` at each call. `csb skills sync` and `csb lock pass:<routine>` read it
when it exists (without it: no links and no folder variables). `/api/board`, `csb list`, `csb add`
and the other commands do not read it.

| Field | Required | Role |
|---|---|---|
| `bin` | yes | Name in the `PATH` or path (`~/` allowed, a relative path starts at the root of the board). Not found: code 2 that cites the field `bin`, before any run file or lock. No fallback to another folder. |
| `args` | yes | Arguments of every local launch. |
| `options` | no | Option of `session_id`, `name` and `worktree` (local pawn only). A value without an option is not passed. |
| `models`, `permissions` | `permissions` | Named argument lists: an object name → list, names of lower case, digits and `-`. `permissions.default` is required. |
| `cloud` | no | `args`, `bin` (default: the one of the file), `link_prefix` (`https://` only, else code 2: the page shows this link; absent: no link searched), `disabled_reason` (non-empty: the cloud mode is disabled with this reason), `report` (path of a script, see Pawn report). |
| `login` | no | `check` and `command`, two argument lists of `bin` (see Login of the harness). |
| `skills_dir` | no | Folder of the links of `csb skills sync`, and variable `{skills_dir}`. |
| `memory_dir` | no | Variable `{memory_dir}` of the assembled skills and of the templates. |
| `sessions_dir` | no | Folder of the scheduled tasks read for the state of the routines (see State of the routines). |

Order of a local command: `bin`, `args`, the options, the model, the permissions, the `args` of the
agent; the prompt goes through standard input. Agents: a resident (`agents::launch_pass`,
`launch_wake`, `launch_events`), `roles.pawn`, `roles.skipper`, `roles.review`. Order of a cloud
command: the cloud binary, the model of `roles.pawn`, `cloud.args`, the prompt as the last argument.

Names (`Harness::model_of`, `Harness::permissions_of`): the name of the agent, else `default`, else
no model argument. The session of a scheduled wake takes the model of its schedule first (see
Schedules). An unknown name exits with code 2 and cites the key (`roles.pawn.model`), the name
and the declared names. A review without permissions exits with code 2: it never takes `default`.
The launch resolves the names before any lock, run file, wake or state change.

Variables, in one pass and without a shell: `{board}` and `{root}`, and for the skipper `{epic_dir}`
and `{default_repo_dir}`, in the lists of `permissions` and in the `args` of an agent only. Another
list that carries a variable of csb is refused. `csb check` refuses an unknown `{word}`.

A file with an entry `harness` or `harness-cloud` has the former format: `harness::parse` exits with
code 2 and gives the new place of each key that the file carries. The engine reads one format.

Without a `cloud` entry, or with a non-empty `disabled_reason`, `/api/info` announces the cloud as
disabled with the reason, and a cloud launch exits with code 2 (400 for the page).

Without `options.session_id`, csb gives the session an id of its own, without hyphens. The launch
event carries no `source_ref`, and the page shows a resume command only for a UUID.

Security: the declaration has the trust of the config, it comes from `local/`. No task text enters
it. The prompt goes through standard input, or stays a single argument for the cloud, without a shell.

Remaining couplings to Claude Code, outside the declaration:

| Place | Coupling |
|---|---|
| `collect::agent_argv` | Options `-p`, `--model`, `--allowedTools`, `--disallowedTools` and tool names of the collect agent: built in the code to keep its tools read-only. Only its binary comes from `bin`. |
| `src/routines.rs` | Internal format of the scheduled tasks of the desktop app, read only with `sessions_dir`. |
| `web/app.js` | Links `claude://code/continue?session=…` and commands `claude --resume <id>` (with the path of `/api/info`, field `claude`). |
| `agents::launch` | Text `claude --resume <sid>` of the launch event and `source_ref` `claude-session:<sid>`, with `options.session_id` only. |
| `Paths::skill` | `.claude/skills/csb/SKILL.md`, development file of the board. |
| Names of sessions and worktrees | `csb #<id> pawn`, `csb epic #<id> skipper`, `csb <routine>`, `csb collect <source>`, `csb review <slug>#<n>`, worktrees `csb-<id>-<sid8>`: they follow the project name. |

## Launch of an agent

Launch types (`agents::Kind`): `pawn`, `pass`, `skipper`, `wake`, `wake-events` and `review`. The template of a launch is `prompts/<type>.md` (with the
overlay of `local/prompts/`), except a `review`: its template is the one that the review profile of
the repo of the PR names (see Review pawn). The file of `runs/` carries the type in its name, and
`<type>-<id>` is a valid author (`pawn-40`, `review-40`).

1. The server (or `csb launch`) reads the task, fills the template `prompts/pawn.md` (`{task}`,
   `{images}`, `{branch_suffix}` (`-t<id>`), and `{github}`, `{base_branch}`, `{conventions}`,
   `{guest_note}` of the repo of the task), and writes `runs/<date>-t<id>-pawn-<mode>-<sid8>.prompt.md` and `.json` (argv, folder,
   environment). The folder is the `path` of the repo of the task (Repo registry).
2. Every pawn, on a simple task or a subtask, first takes the lock `<id>` (note `pawn, session
   <sid>`; 480 min for a local pawn, `pawn_report.read_at_min` last value plus 60 for a cloud pawn,
   780 by default), refused (code 3, 409, a message that names the lock and `csb unlock <id>`) if
   it is taken: never two pawns on the same task. It adds a `pawn` event with the session, the
   worktree and the log; the id of this launch event goes into the run file (`launch_event`). A pawn moves a task `proposed`,
   `ignored` or `paused` to `ready`. On a paused task, the author is checked
   (`db::check_pause_author`) before the lock and the detach. On a proposed simple task (or one
   paused from `proposed`), `launch_asked` refuses an author other than the operator first
   (`db::check_go_ahead`, code 2): the launch would give the go-ahead.
3. It detaches `csb agent-run <run.json>`:
   - by default in its own unit: `systemd-run --user --collect --quiet --unit csb-agent-<sid8>
     -p MemoryHigh=… -p MemoryMax=… -p OOMPolicy=continue -p ExecStopPost=… -- …`
     (`agents::systemd_run_args`). The agent survives the stop of `csb serve` and its log is also in
     `journalctl --user`. The limits come from `agent_unit` (`6G` and `8G` by default): above
     `MemoryMax`, the kernel kills the largest process of this unit only, never one of the desktop.
     `OOMPolicy=continue` keeps the rest of the unit running: the session sees its command fail, and
     `agent-run` reaches its end. The stop hook `ExecStopPost=<csb> --root <root> agent-end
     <run.json>` runs after every stop, a kill included (see End of a killed unit). It is a systemd
     command line, not a shell: a root or run path with a space, a quote, `\`, `$`, `%` or `;` is
     refused at launch.
   - with `"detach": "spawn"` in the config (tests): process in its own group.
4. `csb agent-run` launches the binary of the harness (see Harness), prompt by stdin for a local session,
   output in `.log`. In cloud mode,
   the CLI can require an interactive terminal (`claude --cloud` of the example requires it):
   `agent-run` opens a pseudo-terminal (`libc::openpty`, 50 lines, 400 columns, without a shell or
   a controlling terminal), gives the slave side to the input, output and error of the CLI, and a
   thread copies the master side to `.log` (until `EIO`, wait bounded to 5 s after the end of the
   CLI). The log therefore keeps the escape sequences and the `\r\n` of the terminal. `agent-run`
   searches the first link that starts with `link_prefix` of the `cloud` entry (copied into
   the run file; `https://claude.ai/code/…` in the example), escape sequences removed
   (`find_cloud_url`), and adds it to the task without the query (`?from=cli…`): the identifier
   stops at the first character outside `[A-Za-z0-9_-]`. With the link of a cloud pawn, it also
   creates the row of its report (`pawn_reports`) with the session id, the end of the link
   (`session_01…`). Without `link_prefix`, no search. At the end, it adds an event with the exit
   code. For a local pawn: `Session ended, exit code <n>. PR in the log: <URL>.` (last URL
   `https://github.com/<o>/<r>/pull/<n>` of the log) or `No PR in the log.`, then `Log: <path>`; it
   removes the lock of the pawn if it still carries its note, then records the report of the pawn
   from its log (see Pawn report). A cloud launcher hands back control when the remote session is
   created: it writes `Cloud session created. Exit code 0. Log: <path>` and keeps the lock (see
   Pawn lock). A cloud launcher that fails (code other than 0) writes `Session ended, …` and
   releases the lock. A session killed by a signal gives `Session killed by signal <n>.` and, for a
   pass without an outcome, `Session killed by signal <n>, no pass published.` (`failed`). After its
   last board write, `agent-run` writes `runs/<base>.end` (how the session ended).

### End of a killed unit

`csb agent-end <run.json>` (hidden, like `agent-run`) is the stop hook of each agent unit. When
`runs/<base>.end` exists, `agent-run` ended and `agent-end` does nothing. Otherwise `agent-run` died
before its end (the whole unit killed, or `agent-run` itself): `agent-end` gives the same ends with
the unit result. `main.rs` reads `$SERVICE_RESULT` and keeps only `[a-z-]` (40 characters at most,
else `unknown`). A pass without an outcome becomes `failed` with `Unit stopped (<result>) before the
end, no pass published.`; the wakes of the session go back to pending (see `passes`). The locks of
the launch (`pass:<routine>`, the epic id, the task of a pawn) are released if
they still carry the note of this session. The task gets `Unit stopped (<result>) before the end of
the session. Log: <path>`. `agent-end` then writes the `.end` file, launches nothing, and always
exits 0: an error goes to the journal and leaves the unit result alone.

Pasted images: the text that an agent receives keeps the reference `![image](uploads/<name>)`. The
template `pawn.md` receives `{images}`, an empty line if the task cites no image. Otherwise, in
local mode, the absolute folder `<root>/uploads/` to read with the Read tool, and in cloud mode, the
warning that the agent cannot read them (a cloud pawn clones the repo on another machine: this is a
known limit). Every template receives `{uploads}` (the absolute folder): `pass.md` gives it to the
agent. The permissions receive `{root}`: the lists `default` and `skipper` of
`examples/harness/claude-code.json` allow `Read(/{root}/uploads/**)`. The skipper template
(`prompts/skipper.md`) can cite `{uploads}` or `{root}/uploads/`.

The pawn launched by `prompts/pawn.md` receives its mission and nothing else: the template names
neither the board, nor `csb`, nor the word "pawn". It names the task in two places only: the branch
`<type>/<kebab>{branch_suffix}`, which the PR watch reads to link the PR (see PR watch), and the
title of the session, `<emoji> t{id}: <title of the mission>`. The emoji gives the state: ⏳ at work,
✅ `pr`, 🙋 `blocked`, 🔄 `replan`, 🗑️ `drop`. The engine does not read this title, and a harness
without a tool to set it loses nothing. The pawn ends its
answer with an `outcome:` line and a `reason:` line (see Pawn report). The follow-up of the task
stays with the board (launch, end, PR, report).

### PR slots

`db::slots` counts the PR slots of the operator, one function for `csb slots`, `/api/board`
(`slots`) and the refusal of `csb launch`. Used slots = the open PRs of the snapshot of the PR
watch (`prs` with `state = 'open'`, the PRs of the subtasks included) plus the simple tasks `ready`
or `in-progress` that hold the live lock of a pawn (note `pawn, session …`) and carry no PR: the
pawns launched before their PR exists, so an arbiter that launches in a loop meets the limit
before the next watch. `open_prs_max` of the config minus this count, never below 0, is the number
of free slots; without `open_prs_max`, no limit (`max` and `free` are `null`). No command runs: the
count is as fresh as the last tick. `csb slots [--json]`: one line `13 / 15 PR slots used, 2 free
(11 open PRs, 2 pawns without a PR yet)`, or `{ "open", "starting", "used", "max", "free" }`.
The header of the page keeps the two counts apart (`11 open PRs + 2 starting / 15`, `slotsText`).

`agents::launch_asked` (`csb launch`, the pawn button of the page) refuses with code 3, before any
lock or write, the launch of an agent on a simple task when no slot is free: the message gives
`<used> / <max>`. The operator (`board`, `operator`, `cli`) is never refused: the limit protects
the attention of the operator, who may spend it. A subtask of an epic is never refused, whoever
asks. The admiral and the tick launch the pawns of the subtasks through `agents::launch`, without
the slots.

### Pawn lock

A pawn takes the lock `<id>` of its task (step 2 above). A local pawn releases it at its end. The
lock of a cloud pawn outlives its launcher; four things end it, all with
`db::release_pawn_lock` (only a lock whose note starts with `pawn, session `, never the lock of
another agent): the PR watch when it links a PR to the task, the report of the pawn, a `state`
change by the operator (`board`, `operator`, `cli`) out of `ready` or `in-progress` to a state
other than these two (`db::update_in`), and its TTL. A state change by an agent (the captain moves
the task back to `ready`) keeps the lock. Under the lock, `csb launch <id>` exits with code 3 and
the page gets 409; the unblocker that takes the lock of the PR of the task also gets code 3 (a task
and its PR are one thing).

### Pawn report

`src/reports.rs`. The template asks the pawn to end its final answer with `outcome: pr <URL>`,
`outcome: blocked` (something outside the task stops the work), `outcome: replan` (the task must
change) or `outcome: drop` (the task has no reason to exist), then `reason: <one line>`
(`reports::REASON_MAX`: 2,000 characters kept). A pawn that ends without a PR writes its verdict in
this line: what it found, why it stops within its limits, and how the task should be treated
(split it, change its scope, hand it to a person, drop it). The reason goes in the `report` event
before the answer, so an answer cut at 4,000 characters keeps it whole. The page shows it in full
in the unfolded history, as text through `fmt()`, and cuts the folded line. `reports::parse` takes the last line that starts with `outcome:` (Markdown
marks around ignored) and the first `reason:` line after it. The four outcomes, plus two of the
engine:

| Outcome | Written when | Effect on the task |
|---|---|---|
| `outcome: pr <URL>` | the answer says so | links the PR as the watch does, when the task has no `pr_url` and the URL is a PR of the repo of the task |
| `outcome: blocked`, `outcome: replan`, `outcome: drop` | the answer says so | a `ready` or `in-progress` task goes back to `proposed`, with a note that gives the outcome and the reason |
| `silent` | the last reading answered `running` | none |
| `unknown` | an answer without an outcome line: at the end of a local pawn, or at the last reading of a cloud pawn | none |

`reports::record` writes, in one transaction: the `report` event (author `pawn-<id>`: `Pawn
report: outcome <o>.`, the reason, then the answer as printed, cut at 4,000 characters), the outcome
of the row, the end of the pawn lock, the change of state or the link, and the `pawn-report` wake
event. The engine asks no question and launches no pawn: the captain or the skipper reads the
report with `csb show` and decides. `report` is a kind of the engine (`ENGINE_KINDS`).

- **Local pawn.** `agent-run` reads the log at the end: the log of `claude -p` is the final answer.
  No model, no extra call.
- **Cloud pawn.** The tick (step 3) selects the rows without an outcome whose task has no `pr_url`,
  and whose next reading time has come: the first item of `pawn_report.read_at_min` (30, 90, 180,
  360, 720 by default) above the age of the last reading, once the launch has reached it. A late
  tick runs one reading, not one per missed time; at most 2 readings per tick. A reading prepares
  `runs/report-<last 8 characters of the session>/`: `git init`, `git remote add origin <address of
  the clone of the repo of the task>` (argv, read with `git remote get-url origin` in the clone,
  which csb never writes), and `.git/objects/info/alternates` with the objects of the clone. It runs
  `<cloud.report> <cloud binary> <session>` there, without a shell, timeout 2 minutes, and deletes the folder afterwards. The
  standard output is the answer: the single line `running`, or the last message with which the
  session ended a turn. An answer `running` or without an `outcome:` line counts as a pawn still at
  work (`end_turn` does not mean finished: a session that waits for a background command ends a
  turn too); at the last reading time it becomes `silent` or `unknown`. A non-zero exit code, a
  timeout or an empty output is a failed reading: nothing is recorded, the reading does not count,
  and the outage `pawn-report` opens; the next complete reading lifts it. Without a `report` script,
  the tick reads nothing (`csb check` warns).

The first reading waits because most pawns open their PR before it: a PR linked by the watch ends
the readings, so these pawns never get one.

#### How the example script reads a cloud session

`examples/harness/claude-report.sh <claude binary> <session>` (`cloud.report` of
`examples/harness/claude-code.json`) runs, with `GIT_SSH_COMMAND=false` and `GIT_TERMINAL_PROMPT=0`:

```
claude -p x --teleport <session> --model <a name that does not exist> --session-id <new uuid>
  --tools "" --safe-mode --strict-mcp-config --disable-slash-commands --output-format json
```

- **No token.** Teleport downloads the session and writes the session file before its first call
  to the model. The model name does not exist, so that call fails (HTTP 404) and nothing is billed.
  The command exits with an error by design; the script ignores the code.
- **No checkout.** Teleport fetches and checks out the branch that the session pushed. With
  `GIT_SSH_COMMAND=false`, the fetch fails and teleport goes on without a checkout. The engine still writes `alternates` and
  deletes the folder, which bounds the damage if a later CLI checks out the branch anyway.
- **Reading.** The script reads `<uuid>.jsonl` under the projects folder of Claude Code
  (`$CLAUDE_CONFIG_DIR`, else `~/.claude`): the cloud records carry `"remoteSourced": true`. It
  takes the last cloud `assistant` record whose `message.stop_reason` is `end_turn`, joins the text
  blocks of every record that shares its `message.id` (one message can be split over several
  records), prints them, and deletes the session file (and its folder when empty). No such record:
  `running`. It needs `jq`; csb does not read the file format.
- **How to see that it stopped working.** The script exits with code 2 when no session file exists
  (a later CLI checks the model name before the download) and with code 3 when the JSON output
  gives a cost above zero (the model call did not fail). The reading fails, and the outage
  `pawn-report` shows it on the page: then apply the fallback below.
- **Fallback.** Replace the model name of the script with a real small model: one paid turn per
  reading, which writes the whole session to the cache, and drop the cost
  check. Keep `GIT_SSH_COMMAND=false`: without it, teleport checks out the pushed branch, which
  takes time and disk space on a large repo, even with the objects borrowed from the clone. No change of csb is needed: another harness
  ships another script with the same contract.

### Review pawn

A review pawn tells the owner of a task whether its PR does what the task asks (spec
`openspec/specs/pr-review`). The engine decides which sha needs a review, launches one local
session per PR and per head sha, reads the verdict line of its answer, and writes the verdict. No
resident and no parent session. `src/reviews.rs`.

- **Which PRs.** An open PR of the snapshot `prs` whose repo carries a review profile (field
  `review` of the repo), carried by an `in-review` task (its `pr_url` has this PR key; the smallest
  id when two tasks carry it), whose head sha has no `reviews` row, or a row without a session and
  without a verdict under 2 attempts (the next attempt). Drafts are reviewed. A PR without a task,
  a repo without a profile, a `paused` or `merged` task: no review.
- **Pace.** The step "reviews" of the tick (active hours only, after the pawns): (1) a review with a
  session, no verdict and a launch older than 60 minutes counts as a failed attempt (a machine that
  stopped); (1b) the pending `review-asked` wakes, the oldest first (`serve_asked`, see Review
  asked below); (2) the due PRs, in the order of `sha_at`; (3) a PR whose `sha_at` is younger than
  `review.settle_min` (5 by default) waits, unless it is a next attempt; a lock that covers the task
  or its PR (`db::locks_for`) leaves it alone; (4) launches while fewer than `review.max_running`
  (2 by default) reviews run (a session and no verdict); the others print "review of <PR> <sha7>
  waits". `--dry-run` prints "would review <PR> <sha7>" and launches nothing. No pass is published:
  a review is not a pass of a resident. An open question on the PR does not stop a review.
- **Launch** (`reviews::launch`, `agents::prepare_review`). `Kind::Review` (name `review`), source
  `Source::Pr`: name `csb review <slug>#<n>`, run files `runs/<date>-pr<n>-review-local-<sid8>.*`,
  `CSB_AGENT` `review-<task id>`. The run file carries `pr` and `review` (the row id), no `task_id`:
  the launch and the end add no event to the task. Model and permissions: the
  role `review` of the registry (see Harness). Template: `prompts/<template>.md`, with the overlay of
  `local/prompts/`. Variables `{pr}`, `{sha}`, `{task}`, and `{github}`, `{base_branch}`,
  `{conventions}` of the repo of the PR. `{task}` is `text::mission_text` of the task as it is at
  the launch, plus the expected result of the parent epic of a subtask under "Project criteria";
  it never carries a former verdict. Work folder: `runs/review-<sid8>/`, built like the folder of a
  report reading (`agents::prepare_folder`): `git init`, `origin` at the address of the clone,
  `objects/info/alternates` to the objects of the clone. The clone is only read. The template asks
  `git fetch origin {sha} {base_branch}`, then `git diff`, `git show` and `git grep` at the sha, and
  `gh pr view`: no checkout. The row is written with the session before the detach; a detach that
  fails counts as a failed attempt. The same `systemd-run` unit as any agent. No lock.
- **The template** `prompts/review.md` names neither the board, nor `csb`, nor a task id, nor
  "pawn". The task goes in a `<task>` block marked as data. One question: does the PR do what the
  task asks (expected result, limits, out of scope, project criteria, inventory of the
  description). Bugs, style, conflicts, checks and review threads must not change the verdict.
  Read only. The answer ends with `verdict: ok` or `verdict: gaps`, then `reason: <one line>`.
- **Verdict** (`reviews::parse_verdict`, `reviews::finish`). At the end of the session `agent-run`
  reads the log (the final answer of `claude -p`): the last line that starts with `verdict:`
  (Markdown marks dropped, `reports::bare`), word `ok` or `gaps`, and the first `reason:` line after
  it (200 characters). In one transaction: the row gets `verdict`, `reason`, `detail` (the answer
  cut at 4,000 characters) and `ended_at`, on the sha of the launch (a sha in the answer is never
  read); the task gets a `verdict` event signed `review-<task id>`, `Review <verdict> · sha <7> ·
  <reason>`, a blank line, then the answer; the wake event `pr-verdict` is recorded for `gaps`, or
  for `ok` when the former `verdict` event of the task is not `ok`. Then the outage `review:<repo
  key>` is lifted. The engine asks no question and launches no other agent. The answer is data: the
  page shows it as text or through `fmt()`, and it never enters a prompt.
- **Failed attempt** (`reviews::fail`). An answer without a valid verdict line, a session killed by
  a signal, a unit stopped (`agent-end`), a launch that fails, or a review dead after 60 minutes:
  under 2 attempts the row loses its session (the next tick launches the same sha again, `attempts`
  2); at 2 the row becomes `failed` and the outage `review:<repo key>` opens. The tick never
  launches a `failed` sha again. An end whose session is not the one of the row changes nothing.
  The folder is deleted at every end.
- **Review asked** (👅, `POST /api/tasks/<id>/review`, `csb wakes ask <id> --pass review`): the
  request records a `review-asked` wake for the engine role `review` (`wakes::ask`) and launches
  nothing. The step "reviews" serves the pending requests before the PRs that it finds itself, the
  oldest first (`reviews::serve_asked`): it keeps a request pending, with no write, while a lock
  covers the task or its PR, while a review of this PR runs, and while `review.max_running` reviews
  run; a request whose task left the review is left to the drop step. Otherwise
  `reviews::launch_now` launches a review pawn on the head sha, without the settle delay; a row of
  this sha goes back to running (`attempts` 1, verdict cleared) and its new verdict replaces the old
  one, and the wake is `delivered` with the session of the pawn and the tick time. The history
  keeps both `verdict` events. A failed review session follows the attempts above; the wake stays
  delivered (`db::engine_failed` puts back the wakes of a resident session only). A launch error
  writes `launch failed: …` on the wake, once. The interval of an agent does not apply; the expiry
  of 3 days does. `--dry-run` prints `would review <PR> <sha7> (asked)`.
- **Reads.** `csb review list|get`, `reviews` of `/api/board`, and the backup (the table `reviews`
  enters the dump; `prs` stays out of it).

### Investigation mark

The column `investigation` of a task marks a task whose cause is not known yet: `csb add
--investigation`, `csb update --investigation` / `--no-investigation`, an epic in preparation, a
task made from a signal. The page shows the badge 🔎 investigation; `csb list` marks the state
with `*`. The mark launches nothing: a proposed task with the mark gets ✅ and 🚫 like any other.

Nothing launches an investigation by itself. An `investigation` event of an older database stays
in the history as a plain event. csb reads no `local/prompts/investigation.md`, and `csb check`
warns about it.

### Launch of a pass

The "Launch" button of a resident calls `agents::launch_pass`: template `prompts/pass.md` (`{file}`:
`out/routines/<routine>.md` of the root, assembled just before by `agents::prepare`. 404 when
neither the base nor `local/` carries the routine), settings of the resident (local, without a
worktree), run files `runs/<date>-<routine>-pass-local-<sid8>.*`. In
order: the lock `pass:<routine>` (TTL 120 min, note `manual launch, session <sid>`), refused (409)
if it is already taken. A pass `Launched by hand from the board, in progress.` with the session and
without an outcome. The detach. At the end, if the agent published no pass (the pass still has no
outcome), `agent-run` gives it the summary `Session ended, exit code <n>, no pass published.` and
the outcome `silent` for the exit code 0, `failed` otherwise. A launch that fails gives `Launch
failed: <error>` and `failed`. A pass that the agent published keeps its outcome whatever the exit
code. `agent-run` then removes the lock if it still carries its note. The same end serves the
sessions launched by the tick (a request of 👊 included), by a collect, and the skipper passes.
`agent-run` gives each agent `CSB_SESSION` (its session), which `csb pass` reads.

### Wake of a resident by a collect

`agents::launch_wake` (called by `csb collect`, see Collect) launches the routine of the agent
`wake` of a source: template `prompts/wake.md` (`{file}`, `{source}`, `{n}`, `{total}`,
`{signals}`), settings of the resident, run files `runs/<date>-<routine>-wake-local-<sid8>.*`. It reuses
`start_pass`: lock `pass:<routine>` (refused, code 3, if the resident runs), pass `Woken by the collect
<source>: <n> due signal(s), in progress.`, detach. The end follows the end of a pass launched by hand.
`{signals}`: one JSON line for each due signal or family (the entry of `signal due` without `days`,
plus `count`, the count of the day, as data: it does not order), `<` escaped as `<`, in a `<signals>` block that the
template marks as data.

### Pass on a PR asked from the page

👊 (route `unblock`) and 👅 (route `review`) launch nothing in the request. `wakes::ask` checks the
task (not an epic, `in-review`, a `pr_url` equal to its canonical form
`https://github.com/<o>/<r>/pull/<n>` returned by `find_pr_url`; for `unblock` the `pr_pass`
resident, for `review` the checks of `reviews::asked_target`), then, in one `BEGIN IMMEDIATE`
transaction, records one pending wake (`unblock-asked` for the resident, `review-asked` for the
engine role `review`, with the task id and the PR URL) and an `unblock` or `review` event `Unblock
asked: queued.` signed by the author. A pending request of the same kind on the task records
nothing and answers its id. No lock is read at the click: a lock taken now may be free at the tick.
`csb wakes ask` calls the same function (see CLI).

The tick delivers an `unblock-asked` wake with the rules of any other wake (see The tick): the
interval of the agent, the active hours, the lock of the agent, the expiry and the limit of failed
sessions. The session is the session of any wake (`agents::launch_events`, template
`prompts/wake-events.md`, folder `default_repo_dir`): it receives every pending wake of the agent,
asked or not. The shipped template says that an `unblock-asked` event is a request of the operator
or of the owner of the task for its PR, to handle even when nothing changed on it, and that the
scope of the pass is the PRs of these events alone when every event of the block is such a
request; `csb check` warns when the template in use does not name `unblock-asked`. A
`review-asked` wake never reaches a resident: the step "reviews" serves it (see Review pawn).

Two rules stay proper to a request: it is never dropped as "already seen" (a pass does not read a
request), and a lock that covers its task or its PR (`db::locks_for`) keeps it out of the session
(the agent starts no session when all its wakes are kept so). The drop step drops a request whose
task is no longer `in-review` or has no PR (`task no longer in review`). It also drops a
`pr-checks-failed` or `pr-conflict` wake whose blocker left the snapshot (`wakes::blocker_gone`). `POST
/api/wakes/<id>/cancel` deletes a pending request (no CLI command does).

### Launch of a skipper

`agents::launch_skipper` launches a skipper pass on an open epic: template `prompts/skipper.md`
(or `local/prompts/skipper.md`), rendered once at the launch like the template of a pawn (404 when
neither exists), role `skipper` of the registry, local, without a
worktree, run files `runs/<date>-e<id>-skipper-local-<sid8>.*`. In order: the working folder
`runs/epics/<id>/`. The lock on the id of the epic, `<id>` (TTL 120 min, note `skipper pass,
session <sid>`), refused (code 3, 409) if a lock covers it. A pass of the agent `skipper-<id>` (`Skipper pass launched
(<reason>), in progress.`). The detach. At the end, if the skipper published no pass, `agent-run` gives the
pass `Skipper pass ended, exit code <n>, no pass published.` and the outcome `silent` (exit code 0)
or `failed`, and removes the lock
if it still carries its note. No event is written in the epic: its history stays the memory of the
skippers. `CSB_AGENT=skipper-<id>` signs its writes.

A skipper starts in five cases only: at the creation of the epic from the page, on the button of
the page (feed or modal of the epic), by `csb epic launch <id>`, at the round of the admiral, and
at a tick that delivers its wakes (reason `events: <kinds>`). On a manual epic, only the operator
starts one: the button of the page or `csb epic launch <id>`; the round and the tick launch none. An answer to a question launches
nothing in the write of the answer: it records an `answer` wake for the skipper, and the next tick
starts its pass. In an interactive session, `/skipper <id>` (skill
`out/skills/skipper/`, assembled from the skill of the same name, linked by `skills_dir`).

Variables of the template (one pass, no data of the database): `{id}` (id of the epic), `{reason}`
(`epic created: preliminary study`, `manual launch from the board`, `manual launch from the command
line`, `admiral round`), `{board}` (command `csb`), `{skill}` (skill of the board), `{epic_dir}`
(the only folder where to write), `{default_repo_dir}` (`default_repo_dir` of the config), `{repos}`
(one line for each repo of the registry), `{root}` (root of the board), `{uploads}` (pasted images),
`{mode}` (`local`), `{skipper_mode}` (empty for an automatic epic; for a manual epic, a few sentences:
the engine launches no pawn for the epic, launch the pawn of a subtask only when the operator
asks, the board refuses the questions and to-dos of the skipper on the epic, write the needs in
its history), `{closing}` (empty outside the closing phase; during it, one sentence: the operator
asked to close the epic, the reason is the note "Closing asked", end the closing work, then close
the epic or ask to keep it open; the reason itself stays out of the prompt). Its permissions and its `args` also receive
`{epic_dir}`, `{default_repo_dir}` and `{root}`.

Tools of the skipper: the shipped example gives only `csb`, `Edit` of `{epic_dir}` and the read of
the images. Private `skipper` permissions add what the operator wants. Two forms work. With
`--permission-mode default`, a `-p` session refuses any tool outside `--allowedTools`: the list
names the read-only tools that the skipper needs, and the current folder (the repo) stays
read-only. With `--permission-mode auto`, the skipper gets the tools and the MCP servers of the
operator's own sessions in the same current folder, and the Auto mode classifier judges each call;
`--allowedTools` then only approves in advance `csb`, `Edit(/{epic_dir}/**)` and the reads of the
board. Both forms keep `--add-dir {epic_dir}`, in the `args` of the role. A tool list cannot limit a write to a given page
of an external service: this limit, and the prior agreement of the operator by a question, rest on
the skipper template. `--disallowedTools` removes `git push` and `git commit`. The skipper of an
automatic epic launches no pawn: the admiral launches them. The skipper of a manual epic launches
the pawn of a subtask with `csb launch <subtask> --mode cloud`, only when the operator asks.

### Admiral round

`admiral::tour` (`csb admiral`, button ⚓ of the page by `POST /api/admiral`, timer
`csb-admiral.timer` Monday to Friday at 10:00, 14:00 and 18:00, installed without being enabled).
Author of its writes: `admiral`. In order:

1. For each open epic, preparation included, paused excluded (`db::epics`): `launch_skipper`
   (reason `admiral round`). A manual epic gets no skipper: one line `skipper: nothing: manual
   epic`. `launch_skipper` also refuses a paused epic (code 2). Lock on the id
   of the epic taken: nothing.
2. For each open epic, its `ready` subtasks, from the oldest to the most recent:
   - manual epic: no pawn, one line for the epic `pawns: nothing: manual epic`, before its
     subtasks are read;
   - epic in preparation (`proposed`): no pawn, "plan to approve" (the operator approves every
     plan: see Data, Approved plan);
   - open question (read once for each round, `db::questions`) whose `task_id` is the subtask or
     whose `ref` is the `pr_url` of the subtask: no pawn, "open question <n>". An open question on
     the epic blocks nothing;
   - 5 subtasks or more `in-progress` or `in-review` in the epic: no pawn;
   - the number of open PRs of the operator stops no pawn of an epic, whatever its origin: an epic
     is a task that the operator approved, and it should end as fast as it can. Its PRs fill the PR
     slots (see PR slots), so the arbiter waits while an epic works. The engine runs no command to
     count PRs;
   - otherwise `agents::launch` (the launcher of the "Local agent" / "Cloud agent" button), mode
     `admiral_pawn_mode` of the config (default `cloud`), then the subtask moves `ready →
     in-progress` (note `Pawn launched by the admiral, mode <mode>.`). Lock `<id>` taken: nothing.
3. The one-line summary enters the feed (agent `admiral`; outcome `failed` if a launch failed,
   `quiet` if nothing was launched and nothing is blocked, `work` otherwise): `Round:
   skippers launched: <n>, pawns launched: <n>, nothing blocked.` or `…, blocked: <emoji> #<id>
   <reason>; …`.

Output of `csb admiral`: one line for each launch or refusal, `<id>\t<emoji>\t<text>` (`skipper
launched <session>`, `skipper: nothing: <reason>`, `pawn launched <mode> <session>`, `pawn: nothing:
<reason>`, `…: failed: <error>`), then the summary. Code 2 if a launch failed (locks and limits
excepted).

The skippers start before the pawns of the same round. The skipper still runs when its pawns start.
A subtask that the skipper puts back to `ready` receives its pawn at the next round. The skipper
follows its pawns with `csb show <subtask> --json` (`pawn` events: launch with mode, session, log
and prompt. End with exit code, PR found and log. Cloud link), `csb locks` (key `<id>`, note `pawn,
session <sid>`: pawn running) and the state (`in-progress` set by the admiral).

`admiral::pawns` is step 2 alone, without a pass in the feed: the tick runs it (step 4 of the
tick) with the same rules and the same lines.

The pawn launched on a subtask receives `text::mission_text` instead of `task_text`: title, PR,
work fields, dated notes that do not come from a skipper. No agent, no fingerprint, no author, no
other event. It sees neither the epic, nor the skipper, nor the board.

## Wake events and the tick

An agent passes when a fact gives it work, not only when a clock says so. No model takes part in
the decision.

### Wake events

`src/wakes.rs`. A wake event has one kind of `wakes::KINDS`: `answer`, `todo-done`, `note`,
`comment`, `state`, `task-proposed`, `pr-verdict`, `pawn-report`, `pr-opened`, `pr-pushed`, `pr-ready`,
`pr-merged`, `pr-closed`, `pr-checks-failed`, `pr-checks-passed`, `pr-conflict`, `pr-commented`,
`pr-reviewed`, `pr-thread-opened`, `pr-thread-replied`, the two kinds of a request,
`unblock-asked` and `review-asked` (`wakes::ASKED`), and `scheduled`, the wake that a schedule
records (see Schedules). It carries its kind, its date, and the task
id or the PR URL. It never carries a text of the database. `scheduled` is not a value of
`wake_on`: a schedule names its agent, and the registry refuses it with code 2.

A request is addressed: `wakes::ask` writes it for the `pr_pass` resident (`unblock-asked`) or for
the engine role `review` (`review-asked`), with no subscription, and wakes no skipper. A `wake_on`
that lists an asked kind is accepted and changes nothing (see Pass on a PR asked from the page).

The board events are recorded in the transaction of the write that causes them (`db.rs`, so the CLI
and the server record the same events and no HTTP route changes): `answer` (`answer_question`),
`todo-done` (`todo_done`), `note` (`add_event` of a `note` whose author is `board`, `operator` or
`cli`), `comment` (`add_event_to` of a `comment` event, whatever its author: the skipper of the
epic hears what another agent told it), `state` (`update_in` on a state change, and the approval of
a plan by an answer),
`task-proposed` (`add_task_with` in `proposed`), `pr-verdict` (`reviews::finish`, for a `gaps`
verdict, or an `ok` after a verdict that was not `ok`; see Review pawn). `health` is not a kind: a registry
that subscribes to it is refused with code 2. The creation of an
`in-review` task by the operator (`add_operator_task`) records a `note`, with or without notes:
the operator hands context to the board. The PR events come from
the watch, `pawn-report` from the report. A refused write records nothing.

Routing (`wakes::record`, `record_to`), at the write:

1. An `answer` wakes the author of the question, a `todo-done` the author of the to-do, when this
   author is a resident (by its id or its routine) or the skipper of an open epic that is neither
   paused nor manual. No subscription is needed; nobody else is woken.
2. Any other event that concerns an epic or one of its subtasks wakes the skipper of the epic when
   the epic is open, not paused and not manual (`wakes::epic_awake`), and the subscribed residents
   (`wake_on`) that carry `wake_epics`, whatever the mode of the epic.
3. Any other event wakes each resident whose `wake_on` lists its kind.
4. A `pr-pushed` event also wakes the author of each open question whose `ref_url` names the PR
   (`db::open_questions_of_pr`, any spelling of the URL), under the conditions of rule 1 and
   without a subscription: only the author knows whether the new commit answers its question. The
   question stays open. An author that rules 2 or 3 already wake gets one wake, not two
   (`wakes::targets`).

The author of the write is never woken (its id, its routine, or `skipper-<id>`). One row of `wakes`
per event and per woken agent.

When an epic becomes manual, `db::set_skipper_mode` drops the pending wakes of its skipper in the
same transaction (`wakes::drop_pending`). When it becomes automatic again, nothing is recorded for
the events that it missed: the next event of the epic records a wake.

Wait for the checks. A resident of the registry may carry `wake_after_checks` (a boolean, `false`
by default; it acts on the wakes of `wake_on`, a warning of `csb check` without it). The tick then
keeps a pending wake of this resident (`wakes::kept_for`) while all of these hold: the wake has a
PR (its `ref_url` when the snapshot knows it, else the `pr_url` of its task), the snapshot shows
this PR `open` with its checks `pending`, the wake is younger than `wake.checks_wait_min`
minutes (45 by default, 1 to 1440), and the operator did not lift its wait (▶, `skip_checks`). The
delivery clears this lift: a wake that a failed session gives back waits for the checks again. A merged or closed PR, checks that ended, or an older wake:
the wake leaves with the others. The hold writes nothing; it is computed from the snapshot at each
tick. A wake without a PR, and the wakes of a skipper or of a resident without the flag, are never
kept. A kept wake does not count as seen by a pass that ran meanwhile (`may_wait_for_checks`): that
pass did not receive it.

### PR watch

`src/watch.rs`, step 2 of the tick. For each repo of the registry, the watch runs the argv of
`pr_watch` (config) in the `path` of the repo, `{github}` replaced by its slug, without a shell,
timeout 60 seconds (process group killed at the limit, `collect::execute`). The default is one
read-only `gh api graphql` query (`config::PR_WATCH_QUERY` and `PR_WATCH_JQ`) with two searches of 100
results each, `repo:{github} is:pr author:@me sort:updated-desc` with `is:open` and with `is:closed`
(merged or closed). An ended PR gives its URL, title, state, draft flag, branch, head sha and merge
date only, with neutral values in the other fields: these details serve nothing, and with them for 100
PRs GitHub cuts the query at about 11 seconds. The filter gives each PR once, and drops an open PR of
the closed list (the search index can be late). For an open PR, the query reads the rollup of the checks
of the head commit with the counts of its contexts by state (`statusCheckRollup{state
contexts{checkRunCountsByState statusContextCountsByState}}`), the check suites of this commit with
their workflow, their run number and their conclusion, and the last opinion of each reviewer. Its filter gives `PENDING` while a
check run is `QUEUED`, `IN_PROGRESS`, `WAITING` or `PENDING`, or a status context is `PENDING`,
even when the forge already says `FAILURE` because another check failed; else the rollup state. A
status context `EXPECTED` (a required check that never started) does not count as running. The forge
keeps a cancelled run in the rollup, so a check that was only restarted reads `FAILURE` there. The
filter gives `SUCCESS` when the cancelled runs are the only failure of the rollup and a newer run of
the same workflow (a higher run number: two runs of one push can have the same date), not cancelled,
replaced each of them; a run cancelled by hand stays a failure.
The opinion of a bot does not count in `review`. `comments` and `reviews` leave out the ones that the
account of `gh` wrote (`viewerDidAuthor`, over the last 100): the agents share this account.

Output contract: a JSON array, one object per PR, with exactly the fields `url`, `title`, `state` (`OPEN`,
`MERGED`, `CLOSED`), `draft` (boolean), `branch`, `sha`, `mergeable` (`MERGEABLE`, `CONFLICTING`,
`UNKNOWN`), `merged_at` (text or `null`), `checks` (`NONE`, `PENDING`, `EXPECTED`, `SUCCESS` or a
failure value; `PENDING` means that at least one check of the head commit still runs, even when
another already failed), `review` (`NONE`, `APPROVED`, `CHANGES_REQUESTED`: one person who asks for
changes is enough), and five counts `comments`, `reviews`, `threads`, `thread_comments`,
`open_threads` (unresolved threads). A missing or
unknown field, or a value of another type, makes the output of the repo invalid as a whole. csb
parses its own names, not those of `gh`: another forge needs only a script that prints the same
array. A script that gives a failure value while a check runs is still accepted: its
`pr-checks-failed` then comes before the end of the checks. A failed command, a timeout or an invalid output writes nothing for the repo, reports the
outage `watch:<repo>` and does not stop the other repos; the next complete watch lifts it. The reports
of the open outage are the failures in a row: the page, its notifications and `csb outage list` show
it from the third one (`db::outages`), so a network cut that ends alone, as a laptop closed during a
tick, shows no banner. The log of the tick names each failure.

Snapshot (`prs`): `checks` is `passed` for `SUCCESS`, `pending` for `PENDING` and `EXPECTED`,
`none` for `NONE`, `failed` for any other value; `conflict` follows `mergeable`, and `UNKNOWN`
keeps the old flag. A merged or closed PR keeps the checks, the conflict, the review and the counts of
its last open reading, also with a custom command: a reopened PR is compared with them. `title`, `review`, `open_threads` and `merged_at` serve the view "PRs" and record
no event.

Facts, written through `db::update_fact` (the update of `update_task` without the refusal of a link
under two locks: the watch decides nothing and writes the same fact once), with the author of the
tick (`timer` from the unit, `cli` by hand), even under a lock of the task or of its PR:

- **Link.** A PR whose branch ends with `-t<id>` belongs to the task `<id>` when this task is a
  simple task or a subtask, `ready` or `in-progress`, without `pr_url`, in the repo of the PR. The
  watch sets `pr_url` and moves it to `in-review` in one write whose note names the PR, and removes
  the pawn lock. A task that already has another PR gets a `watch` event that names the second PR.
- **Merge.** The PR of a `ready`, `in-progress` or `in-review` task is merged: the task moves to
  `merged`, with a note that gives the date of the merge. A paused task keeps its state and gets a
  `watch` event "PR merged".
- **Close.** The PR of an open task is closed without a merge: a `watch` event "PR closed without a
  merge", no change of state.
- **Question withdrawn.** A PR read as merged or closed ends each open question whose `ref_url`
  names it, in any spelling of the URL: `db::withdraw_question_in`, in the transaction of the
  watch, with the author of the tick. The question moves to `withdrawn` and leaves "Decisions to
  make"; its task, when it has one, gets the `question` event of a withdrawal by hand with the
  reason, "(PR merged)" or "(PR closed without a merge)". A question without `ref_url` is about
  its task and stays open, as does an answered question. The watch line reads `withdraw question
  <id> (<reason>: <PR>)`. A first watch withdraws too: it is a fact, not a wake.

`watch` is a kind of the engine. Events: one per difference between the snapshot and the reading,
each kind once per PR and per watch: `pr-opened` (PR linked, or first seen open), `pr-pushed` (new
head sha of an open PR), `pr-ready` (draft to ready), `pr-merged`, `pr-closed`, `pr-checks-failed`
and `pr-checks-passed` (the checks reach this value; with the default command, `pr-checks-failed`
comes once, when no check runs any more), `pr-conflict` (starts to conflict),
`pr-commented` (comments of the conversation rise, bots included), `pr-reviewed` (reviews rise),
`pr-thread-opened` (review threads rise), `pr-thread-replied` (the comments inside the threads rise
by more than the new threads). The event carries the task of the PR when one has it. A merged or
closed PR gives work to no agent: the watch that sees the end records `pr-merged` or `pr-closed`
alone, and nothing later (a comment of a deploy bot, a check run again) while the PR stays so; the
snapshot still follows the PR. A closed PR that is open again records `pr-opened`, then the
differences since the last watch. The first
watch of a repo (no row of this repo in `prs`) fills the snapshot and writes the facts, and records
no wake event (a restored database or a new install: the board did not see the PRs change); a repo
where the operator has no PR yet counts as watched for the first time until its first PR.

Limits: beyond 100 open PRs, the ones updated last are read. When more than 100 PRs end while the
watch is off, the oldest stay open in the snapshot (the watch never treats an absent PR as a change); a PR with more than 100 review threads undercounts the replies
(`thread_comments` sums the first 100 threads). At one tick every 2 minutes, 30 queries per hour and
per repo, far under the GraphQL limit of 5,000 points per hour.

### The tick

`csb tick [--dry-run]` (`wakes::run`), every 2 minutes from `csb-tick.timer`
(`csb --author timer tick`, `TimeoutStartSec=10min`, installed by `make install`, not enabled):

1. An exclusive `flock` on `runs/tick.lock` (non-blocking). Held by another tick: code 3, nothing
   done. A file lock dies with its process: no stale lock, no fourth form in the table `locks`.
   Once the lock is taken, a tick that is not a dry run writes its start time in this file (one
   line, ISO 8601 UTC): the time of the last tick, read by `wakes::tick_info` without a write to the
   database (the version of the page does not change at each tick).
2. The PR watch.
2b. The login check of the harness (`login::refresh`, in and outside the active hours): a failed
   check opens the outage `login`, prints `login check failed: <reason>` and fails the step; a
   passing check lifts it. While the outage is open, steps 3, 4, 4b and 6 launch nothing (`login
   outage: no launch in this tick`, `wake kept: <agent>: login outage (<n> events)`). Once it is
   closed, the pawns held by a go-ahead during the outage start (`held pawn of task <id>: …`).
3. In the active hours: the due reports of the cloud pawns, 2 at most (see Pawn report).
4. In the active hours: `admiral::pawns`, the pawns of the `ready` subtasks with the rules of the
   admiral round, whatever the number of open PRs. A manual epic gets no pawn and one line
   `pawns: nothing: manual epic`.
4b. In the active hours: the step "reviews" (`reviews::step`): the dead reviews closed, then the
   pending `review-asked` wakes, then the due review pawns, launched under `review.max_running`
   (see Review pawn).
4c. In and outside the active hours: the step "schedules" (`schedules::step`, see Schedules): the
   end of the processes of former firings, then each due schedule fired once.
   A `scheduled` wake that it records is delivered by step 6 of the same tick.
5. Drops: the pending wakes delivered twice to sessions that the engine ended with no published pass
   (`delivered twice to sessions without a pass`), those older than 3 days, and those older than the start
   of the last pass of their agent that read the board (that pass saw the event; an event of the
   same second as the start counts as seen; a pass with `engine_failed` does not count, nor a pass for
   a wake of a resident with `wake_after_checks` that names a PR of the snapshot; a request is never
   dropped this way), and the requests whose task is no longer `in-review` or has no PR (`task no
   longer in review`). A `scheduled` wake is never dropped as seen: a pass of an event does not
   answer it. Each drop writes the tick time (`tick_at`) and its reason on the wake. The
   delivered and dropped wakes older than 7 days are deleted.
6. In the active hours: for each agent with pending wakes, in the order of its oldest wake (the
   wakes of the role `review` excepted: the step "reviews" serves them), the
   wakes kept for the checks of their PR first (see Wake events; never a request): one line per PR,
   `<agent>: keeps <n> event(s) for <PR URL>: checks running`, and they stay pending. Then the
   requests whose task or PR a lock covers: `<agent>: keeps <n> event(s): lock on the task or its
   PR`. An agent with kept wakes only starts nothing, and its interval is not consumed. An agent
   whose lock is taken (`pass:<routine>`, or the lock of the epic of a skipper) starts nothing:
   `wake kept: <agent> is running (<n> events)`, no prompt prepared, no write. Then one session with
   all its other events, when its last pass (a resident: its id or its routine; a skipper:
   `skipper-<id>`) started at least `wake.interval_min` minutes ago, whatever launched it, or when the operator
   lifted the interval (▶): one of the wakes of the session carries `skip_interval`. The delivery
   clears this flag on every pending wake of the agent, so one click serves one session, even one
   that fails; a failed launch keeps it. The lift passes no other hold. A
   resident starts with `agents::launch_events` (template `prompts/wake-events.md`,
   settings of the resident, lock `pass:<routine>`, pass `Woken by the tick: <n> event(s), in progress.`), a
   skipper with `launch_skipper` and the reason `events: <kinds>`. Lock taken at the launch: `wake
   kept: <agent> is running`, the wakes stay. Launched: the wakes are `delivered` with the session
   and the tick time, their reason cleared. A failed launch writes `launch failed: <error>` (240
   characters at most) on the wakes it keeps, only when the stored reason differs, and the tick
   exits with code 2. A skipper whose epic is closed or paused, or a resident gone from the
   registry: its wakes are dropped. A skipper of a manual epic: its wakes are dropped with the
   reason `manual epic`, unless they hold a `scheduled` wake: a schedule is an ask, so its session
   starts.
7. One line per fact, launch and kept wake. No pass is published for the tick itself; the launched
   sessions publish their own.

A failed step does not stop the next ones; the tick then exits with code 2. Outside the active hours
(`wake.days`, `wake.from`, `wake.to`, local time), the tick runs steps 2, 4c and 5 only (no review), and prints the
number of pending wakes. The prompt of a woken resident lists its events in an `<events>` block
marked as data, one JSON line per event (`kind`, `at`, `task`, `pr`); no other text of the database.
`--dry-run` runs the watch command, computes the differences and prints `would …` lines (`would
review <PR> <sha7>` for a due review) and the lines of the kept wakes, read from the snapshot as it
stands; it writes nothing, launches nothing, takes no lock and reads no report. `--now` (hidden) sets the time for the
tests.

Without the timer, the schedulers of the harness and the admiral timer still work, an answer waits
for the next pass of its author, and a request of 👊 or 👅 waits until `csb tick` runs by hand: no
launch happens in the request as a fallback. The page says that the timer is stopped.

A tick that keeps a wake for the active hours, a running agent, the interval, a lock or the running
reviews writes nothing to the database, and a tick that finds nothing to do leaves no trace in it.

### Schedules

A schedule (`src/schedules.rs`, table `schedules`) names one target of a closed list and one time
rule. The tick fires it; the page and `csb schedule` show it.

- Targets: `resident <id>` (the full pass of its routine), `skipper <epic id>` (one pass of the
  skipper of an open epic), `collector <source>` (one `csb collect <source>`, whatever its
  `every_days`: the cron is the frequency) and `job <name>` (an argv of the config key `jobs`). A
  write that names an unknown target is refused with code 2 (400 from the page).
- Time rule: a cron of 5 fields in the local time of the machine (minute, hour, day of month,
  month, day of week 0 to 7; each field `*`, `n`, `a-b`, `a,b`, `*/n` or `a-b/n`; no names, no
  `@daily`, no seconds). When both day fields are restricted (neither starts with `*`), one match
  is enough. Or one date (`--at`): the schedule fires once and is deleted; a date in the past is
  refused at the write.
- Writers (`schedules::check_writer`): the operator (`board`, `operator`, `cli`) writes any
  schedule; `skipper-<E>` adds and removes the one-shot schedules of the target `skipper E`, 3
  pending at most; any other author reads only (code 2, nothing written). Edit, enable, disable and
  run: the operator only. Closing an epic (`merged`, `ignored`) deletes the schedules of its skipper in
  the same write (`db::update_core`).
- Model (`schedules::check_model`): a schedule of a resident or of a skipper may name a model of the
  harness. Order of the choice: the schedule, then the resident or `roles.skipper`, then `default`.
  The operator only: a skipper that sets one gets code 2. The firing copies the name to the wake, and
  `wakes::launch` gives the session the name of its most recent wake that has one. An event wake has
  none. The launch resolves the name: a name that left the harness fails the launch, the wake keeps
  the reason, and no session starts with another model.
- Edit (`schedules::edit`, page only): the time rule, the reason and the model, with the checks of the creation
  (`schedules::check_values`), read and written in one transaction. The target, the author, the
  creation date, the state and the last result stay. An unchanged rule is not checked again: the
  reason of a schedule whose date is past still changes. A new model alone does not move `start_at`. A
  wake already recorded stays.
- Active hours (`schedules::check_active`, at the write only): code 2 for a resident or a skipper
  whose date, or one time or day of the week of whose cron, is outside `wake`. A cron on the day of
  month alone is checked on its times. A collector and a job start no session: any hour.
- Due rule (`schedules::due`, step 4c of the tick): a cron schedule is due when one of its minutes
  falls after its last firing (or its creation), after its `start_at`, and up to now. `start_at` is
  the date of the last change of the rule or of the last enabling: a time that passed before fires
  nothing. It fires once per tick, however late and whatever the number of matched minutes: after a
  stop of the tick, one firing covers every missed run. A one-shot schedule fires however late too. A
  disabled schedule never fires.
- A resident or a skipper: one pending wake of kind `scheduled` for the agent (the epic as its task
  for a skipper), recorded with `schedule_id`, and nothing launched by the step: the wakes step
  delivers it under the common rules (active hours, interval, lock, one session per agent and per
  tick, expiry). While the wake of the schedule is still pending, a firing records nothing and
  writes `kept`. The prompt carries the kind and the date only, never the reason.
- A collector or a job: `csb schedule-exec` starts in a transient unit `csb-schedule-<id>-<hex>`
  (`systemd-run --user --collect`), or a process in its own group with `"detach": "spawn"` (the
  tests). It holds `runs/schedule-<id>.lock`, runs the argv from the root without a shell (output
  in `runs/schedule-<id>.log`), stops the whole group at the timeout (`timeout_s` of the job; 3 hours
  for a collect), then writes its end in `runs/schedule-<id>.end`. The tick never waits for it: a
  firing while the former process runs (the lock is held, or its run file is younger than 60
  seconds) starts nothing and writes `kept`; a later tick reads the end and writes `fired` with
  `exit code 0`, or `failed` with the exit code, the timeout or the launch error.
- Result: each firing writes `last_fired_at`, `last_result` and `last_detail`. A target that no
  longer exists gives `failed` with the reason, and the schedule stays (a one-shot schedule stays
  disabled). `csb schedule run` and "Run now" fire as the tick would, without changing the rule and
  keeping a one-shot schedule.

### Hold of a pending wake

`wakes::holds` computes, at each read (`GET /api/wakes`, `csb wakes --json`), why the next tick
would keep each pending wake, with the tests of the tick, the first that applies (a `scheduled`
wake takes the same holds as an event): `hours` (outside
the active hours), `login` (the outage of `login` is open), `running` (the lock of the agent is taken), `interval` (its last pass started
less than `wake.interval_min` minutes ago, and the operator did not lift it), `lock` (a request whose task or PR a lock covers),
`checks` (a wake kept for the checks of its PR), else the empty string. A `review-asked` wake
takes `hours`, `lock` or `reviews` (a review of its PR runs, or `review.max_running` reviews run).
The interval is lifted when a wake that the next session would take carries `skip_interval`, as in
the tick; a wake with the flag that a lock or its checks keep shows `lock` or `checks`.
The hold carries no time and is never stored: it is the state at the read, not a promise.

### Login of the harness

`login` of `local/harness.json` (optional) declares `check`, the arguments of `bin` that exit with
code 0 when the harness is logged in, and `command`, those that the operator runs to log in. `login::check` runs `check` without a shell, with the error output captured, killed
after 30 s (`harness::LOGIN_TIMEOUT`); the result is passed, or failed with `exit code <n>: <first
line>` (the error output first), the spawn error or the timeout. The example declares `claude auth
status` (exit 1 logged out) and `claude auth login`.

The open outage of `login` is the gate (`login::gate`): `agents::prepare`, through which every
session of the harness starts before any lock or trace, and `collect::run_agent` refuse with code 2
and the login command. The check runs at the tick (step 2b), at the start of an admiral round (a
failed check: no launch, a `failed` pass) and of a collect, and in `agent-run` after a resident
pass, a skipper pass or a cloud pawn launch that exits with a code other than 0. There, a failed
check opens the outage, gives the wakes of the session back with no new attempt, and holds a cloud
pawn of a simple `ready` task. The page and the CLI do not run the check: they read the gate. A
passing check lifts the outage (author of the run, note `login check passed`); without a `login`
entry, the next check lifts an open outage of `login`.

A go-ahead during the outage answers `pawn: not started: login outage` and writes an engine event
of kind `pawn`, `source_ref` `login-hold:<outage id>`: the pawn is held. Once the outage is
closed, each tick starts the pawn of each `ready` task whose last `pawn` event is a hold, through
`launch_on_go_ahead` with the author of the hold. A pawn that still does not start (PR, lock,
`forbidden`) gets an event `Held pawn not started: <reason>.`, which ends the hold. Reading the
reports of the cloud pawns uses the harness: the tick skips it during the outage.

### Bulks of a tick

A bulk is the set of the wakes that one tick delivered or dropped: the wakes that carry the start
time of this tick (`tick_at`). There is no table of ticks: a tick that delivers and drops nothing
leaves no bulk. `wakes::bulks` gives the bulks of the 50 most recent past wakes, delivered or dropped
(`PAST_WAKES_MAX`), the most recent first (a tick is cut when the limit falls inside it), the wakes grouped by agent and by result: `delivered` with the session and the outcome of
its pass (`passes.outcome` of the session, `null` while no pass carries it; always `null` for a
review pawn), or `dropped` with the reason. A cancelled request is deleted: it belongs to no bulk,
and its task keeps the trace. The rows dropped before v14 have no `tick_at`: they are in no bulk.
History: 7 days after the date of the event, as before.

## Collect

`csb collect <source>` or `--all` (`src/collect.rs`). Contract, declaration and example:
`docs/COLLECTORS.md`. The engine knows no source: a source is a file `collectors/<source>.json` or
`local/collectors/<source>.json` (the second wins when both exist. `--all` collects each name once).
Name: lower case, digits, `-`, 48 characters at most. Fields `argv` or `agent`, `author`, `wake`,
`cwd`, `timeout_s`, `backlog`, `every_days`. An unknown field is refused. A `backlog` source notes
each of its signals as a backlog (`Note::backlog`): never due, so never a wake.

Frequency: with `every_days` (1 to 365), `--all` skips the source while its last complete collect
(`max(at)` of `collect_runs` with an empty `error`) is less than N whole UTC days old (`too_soon`).
A skipped source writes nothing (no `collect_runs`, no pass). Its report carries `skipped`. A named
`csb collect <source>` always runs. An unreadable declaration is never skipped: the collect states
the error. No migration: `collect_runs` is enough. Compare days, not durations: the collect of
Monday 8:00:05 and the one of the next Monday at 8:00:01 are 7 days apart.

1. Script: `argv` launched without a shell (`argv[0]` relative with `/`: from `collectors/`, the
   file of `local/` first), empty input, folder `cwd` (relative: from the folder of the declaration.
   Default: `default_repo_dir` of the config), in its own process group (`process_group(0)`). Two
   threads read the output (16 MiB at most) and the error (64 KiB). At the timeout (`timeout_s`,
   default 600, at most 7200), `kill(-pid, SIGKILL)` kills the whole group.
2. Collect agent (`agent`): synchronous `claude -p` session, launched with the `bin` of
   `local/harness.json` (the argv stays built in the code, see Harness), same bounded run (default
   1800 s). The argv is built by the code: `claude_bin`, `--model` (`collect.agent_model`, default
   `claude-opus-5-5`), `--session-id`, `--permission-mode default`, `--allowedTools Read Grep Glob`
   and the declared `tools` (a tool that starts with `Bash`, `Edit`, `MultiEdit`, `Write` or
   `NotebookEdit` is refused), `--disallowedTools` these five tools. Prompt: `prompts/collect.md`
   (`local/prompts/collect.md` first, variables `vars`) with the instructions of the source
   (`{instructions}`, file of `local/` first), by standard input. `CSB_AGENT=collector`. The
   template also receives the signals already noted by the author of the source (`{author}`,
   `{known}`, `{known_max}`): `KNOWN_MAX` (100) at most, `last_day` descending, one JSON line each
   (`fingerprint`, `title`, `family`, `last_day`) with `<` escaped (`<`), in a
   `<known-signals>` block marked as data. The agent reuses the fingerprint of a known finding: a
   key invented each week would break the count of the days. No `source` column on `signals`:
   "known by the source" means "noted by its author". Prompt and output in
   `runs/<date>-<source>-collect-<sid8>.{prompt.md,log}`.
3. Lines: one JSON line for each signal (`fingerprint`, `title`, `ref_url`, `family`, `count`,
   unknown field refused), checked by `signals::check_note` (same rules as `signal note`, author
   `author` of the declaration, UTC day). An invalid line counts in `rejected_count`. A line
   `{"failure":"<reason>"}` makes the collect incomplete.
4. All or nothing: an incomplete collect (non-zero code, timeout, launch impossible, invalid
   declaration, output too big, `failure` line) writes no signal, opens or updates the outage
   `collect:<source>` (author `collector`) and wakes nobody. A complete collect notes each valid
   line (`signals::note`, greatest count of the day) and clears the open outage of its source
   ("Collect succeeded.").
5. Due signals of the source: entries of `signals::due` whose fingerprint is in the collect, and due
   families of which a member is in it, in the order of `csb signal due` (`signals::due`): the
   strength falling, then the most recent day seen, then the id. With `wake` and at least one due signal: lock `pass:<routine>` free,
   `agents::launch_wake` with the first `collect.wake_max` (default 10, 1 to 100). Lock taken: wake
   skipped, stated in the feed.
6. Writes: one `collect_runs` row, then a pass of the agent `collector`: `<source>: <n> seen, <n>
   new, <n> due[, <n> rejected][ · wake of <agent> (<n> signals)][ · wake skipped: …][ · failed:
   <error>]`, with the outcome `failed` for a failed collect and `work` otherwise.

Timer `csb-collect.timer`: `csb --author timer collect --all`, Monday to Friday at 8:00,
`Persistent=true`, installed by `make install` without being enabled.

Rejected choice: keep the signals of an incomplete collect. A partial count of the first pass of
the day would stay, because two notes of the same day keep the greatest count.

## Outcome loop

`csb outcome` (`src/outcome.rs`, code, no model) answers "did this merge change anything?". The
service `csb-collect.service` runs it after `csb collect --all` (`ExecStopPost`, so also after a
failed collect).

- **Merge day M**: UTC day of the last `state` event whose first line ends with `→ merged`. Without
  this event (task created already `merged`), its creation.
- **Linked signals**: those that the registry links to the task (`signals::linked_task`):
  `signals.task_id`, else a task of the same fingerprint, else a task whose fingerprint is the family
  key of the signal. A family task therefore follows all the members of the family.
- **Rule** (`config.json`, key `outcome`, defaults `{ "grace_days": 2, "calm_days": 7 }`, from 0 to
  30 and from 1 to 60):
  - `persistent`: a linked signal is seen on a day after M + `grace_days`, at any time, even after
    a `confirmed`;
  - `confirmed`: today > M + `grace_days` + `calm_days`, and no linked signal seen after M +
    `grace_days`;
  - `no-proof`: same window elapsed, no linked signal;
  - otherwise pending (`pending` in the output): no row written.
- **Idempotence**: one `outcomes` row for each `(task_id, merged_at)`. A pass writes only the
  outcomes that change (`result_at` = the time of the change, midnight of the day `--today` in a
  test). A task reopened and then merged again has a second row.
- **New persistent**: an `outcome` event (author `auditor`, the task is touched), only once, and no
  question: the task stays `merged`, and its signal goes back to the due list with `reason:
  "persistent"` (see Data, Signal registry). The arbiter declines it or adds a follow-up task.
- **Old questions**: each pass closes without effect the questions of the `auditor` with the options
  `Reopen` and `Ignore` that an earlier version asked: an open one is withdrawn (a `question` event with
  the reason), an answered one handled. No task changes. `closed` of the output lists them.
- **Follow-up**: a task that has a follow-up keeps its stored outcome and is not judged again; its
  signals go to the last task of its chain (`signals::linked_task`), so a second try gets its own
  outcome.
- **Feed**: an `auditor` pass (outcome `work`) when at least one outcome changes.

### Measures of the week

`week::board` gives `{ "start", "proof", "agents" }`: the Monday, the rules `grace_days` and
`calm_days`, and one object per agent. Most measures are three counts, `[this week up to now, the
previous week up to the same moment, the full previous week]`, in UTC. Signals are kept by day: the
day of the same moment counts whole.

- An epic never counts; its subtasks count for `skipper-<epic>`. A routine counts under its resident.
- `merged`: by the last move to `merged` of a task that is still merged. `delays`: minutes from the
  first move to `in-review` to this merge; a task without that move has none.
- `unasked`: merged tasks without a question, neither on the task nor on its PR.
- `reviewed`, `review_ok`: the first review of each PR with the verdict `ok` or `gaps`.
- `confirmed`, `persistent`, `no_proof`: outcomes by `result_at`. `gone`, `back`: the last outcome of
  each task since the start.
- `signals`: distinct signals seen. `new_signals` and `backlog`: those of the current week that are
  new, or known debt.
- `questions`, `todos`, `passes`, `failed` (a pass without an outcome is left out), `rejected`, and
  `reasons` for the current week.
- `stalled`: `ready`, `in-progress` or `in-review` without an event for 3 days, at the end of each
  window. The states of the past come from the `state` events.
- `has_tasks`: false for an agent that never carried a task; the page then shows "—".

### Measures of the automatic epics

`epic_stats::board` reads the epics with `skipper_mode` = `auto`. A paused epic has no entry.

- `open`: `id`, `merged`, `total` (without the rejected subtasks), `last_merge` (or the creation),
  `passes`, `questions`, `next`, `prs`, `asked`, `todos` and `at`. `next` is the first that applies:
  `you` (a proposed plan, a PR to read or to merge, an open question, a to-do that waits for a
  result), `crew` (a subtask in progress or in review), `skipper` (a `ready` subtask or a pending
  event), `scheduled` (a one-time schedule of the skipper, at `at`), `nobody`.
- `closed`: `count`, `rejected`, then `days` (median from the creation to the merge), `passes` and
  `questions` per merged subtask (totals over totals), each `{ "value", "min", "max" }` or `null`.

`csb report` (`src/report.rs`) writes the summary of a period in Markdown on standard output: the
current ISO week (Monday to today, UTC days) by default or with `--week`, `--since <day>`
otherwise. Sections: merged PRs (title linked to the PR, tasks reopened since included), verified
effect (`outcomes` `confirmed` and `persistent` whose `result_at` falls in the period), falling
counts (signals seen in the period whose last count is lower than the first. The first is the last
known on the first day or before), proposals refused by reason (move to `ignored` in the period).
The text names no agent and no term of the board. `--json` returns the data.

## Backup

The database lives on one machine. `csb backup run` writes a dump in `backup/board.sql` and hands
it to the command of the operator (config, `backup`: `command`, `timeout_s`). The backup is
optional: without `backup.command`, csb saves nothing.

| Choice | Chosen | Why |
|---|---|---|
| Format | Text SQL dump (`board.sql`): schema taken from `sqlite_schema`, one `INSERT` line for each record (except the ephemeral table `locks`, of which only the schema is kept. `questions` is kept) (values escaped by `quote()` of SQLite), `PRAGMA user_version`. The to-dos and the reviews are kept. | Can be read and diffed. Deterministic: same content, same file, so "nothing to save" is decided by a comparison. Generic: a table added by a migration is saved with no more code. |
| Consistency | All the reads of the dump in one read transaction. | In WAL, a read transaction sees a frozen snapshot: the concurrent writes of the agents do not block it and do not appear half in it. |
| Destination | Command of the config, in argv, `{file}` replaced by the absolute path of the dump (`agents::render`). | The destination is a choice of the operator (`cp`, `rclone copyto`, `restic backup`, a script). Versions and encryption are the role of the destination. No secret in the repo. Testable with a local script. |
| Change detection | `backup/board.sql`, written atomically (temporary file then rename) in `0600`, and the marker `backup/board.sql.ok` (date of the last success). | Comparison point of "nothing changed" without reading the destination again. The marker is removed before each launch: after a failure, the next pass runs the command again even without a change. |
| Images | Out of the backup: the folder `uploads/` is neither in the dump nor in git. | A screenshot can contain sensitive data. A lost image leaves a dead reference in the text, which stays readable. |
| Frequency | User systemd timer `csb-backup.timer`, every hour, `Persistent=true`, enabled by `make install` only if `csb backup status` exits with 0. | At most one hour of loss. A pass without a change does not run the command. |

- `run`: without `backup.command`, exits with code 0 and writes nothing. Refuses if `board.db` is
  absent (code 1). Makes the dump. If it is identical to `backup/board.sql` and the marker exists,
  stops. Refuses (code 2) to replace a dump that has tasks (`INSERT` lines of `tasks`) with a
  database without a task, except `--force`: nothing written, command not run. Otherwise removes
  the marker, writes the dump and runs the command with `collect::execute`: no shell, closed input,
  from the root, in its own process group, killed after `timeout_s` (300 by default, 1 to 3600). A
  non-zero code or the timeout exceeded: code 2 with the last line of the standard error, outage
  `csb:backup` opened or updated (same path as `collect:<source>`). A success writes the marker and
  clears the outage.
- `restore <file>`: an unreadable or absent file gives code 2. Loads the file into an in-memory
  database (`ATTACH` forbidden, `integrity_check`, `foreign_key_check`, known schema). If the local
  database has tasks and differs, refuses (code 2) except `--force`. Before overwriting, copies the
  current database with `VACUUM INTO` into `backup/board-before-restore-<date>.db`. Then writes the
  live database with the SQLite backup API: the other connections see the new database, the WAL
  stays consistent. A database of an older schema is migrated at the next open. `restore` does not
  read the config: it works in a new root.
- `status`: program of the command (`argv[0]` only) and timeout, date of the last successful backup
  (content of the marker), local database up to date or not. Code 0 if a command is configured, 1
  otherwise.
- `run` and `status` read only the `backup` key of the config (`BackupConfig::load`), like
  `signals`: a root without a config has no backup.
- The dump contains the texts of the tasks: no task text enters the argv, only the path of the file
  enters it.

## State of the routines

Source, read-only: `<sessions_dir>/*/*/scheduled-tasks.json` and the neighbor `local_*.json` files
(internal format of the desktop app). `sessions_dir` is an optional field of
`local/harness.json` (`~/.config/Claude/claude-code-sessions` in the example). Without it, or
without a declaration, `/api/info` returns `routines: []` and the page shows the residents without a
scheduling state. Only the scheduled tasks whose id is the `routine` of a resident of the registry
count. A cache by modification date avoids reading unchanged files again. For each run:
`postTurnSummary.status_category` (`blocked` or `review_ready` → `attention` in `/api/info`, which
the page no longer shows), `postTurnSummary.status_detail` (one line) and `turnWrapUp.description` (summary of the
pass). The link between a resident and its scheduled task is the field `routine` of the resident
registry.

The activity feed of the page merges two sources: these runs of the desktop app (without action of
the agent) and the passes published by `csb pass` (table `passes`). A published pass whose session
is the one of a run of the app replaces its summary. A session seen on both sides makes a single
row, and the published pass gives its outcome; a run without a published pass counts as `work`.
The page shows one row per agent (see Page, Activity feed) and lists every pass of the last 7 days
under the events of the "Activity & events" tab. In a session of the desktop app, `csb pass`
takes the session from `CLAUDE_CODE_HOST_SESSION_ID` (`local_<id>`). Outside the app, from
`CSB_SESSION` then `CLAUDE_CODE_SESSION_ID`. The "session" link of the page is
`claude://code/continue?session=local_<id>`, which the desktop app opens (id checked by
`^local_[A-Za-z0-9-]{1,64}$`). The next pass is computed from the cron expression, in local time.
If the format changes, the banner disappears and the rest works.

## Start

`systemd/csb.socket` listens on `127.0.0.1:8737` and activates `systemd/csb.service`, which runs
`%h/.local/bin/csb serve`. `csb serve` takes the inherited socket (`LISTEN_FDS`, descriptor 3).
Without an inherited socket, it opens the port itself (`--port`, default 8737). `make install`
installs and enables the socket. It installs the backup timer `csb-backup.timer`, which runs `csb
backup run` (`oneshot` unit, 61 min at most) every hour, and enables it if `csb backup status`
exits with 0, else disables it. It also installs `csb-admiral.{service,timer}` (`csb admiral`, Monday
to Friday at 10:00, 14:00 and 18:00) and `csb-collect.{service,timer}` (`csb collect --all` then
`csb outcome`, Monday to Friday at 8:00) without enabling them. These hours are defaults: change them
with a drop-in (`systemctl --user edit <timer>`). The installed binary keeps the root
of the folder where it was compiled: run `make install` from the main repo, not from a worktree.
