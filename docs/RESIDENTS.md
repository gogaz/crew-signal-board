# Write your own residents

A resident is a permanent agent of your crew. It has an id, an icon, rights, a skill (what to
look at and what to decide) and a routine (how a pass starts and ends). Collectors feed it with
signals. This guide shows how to change the crew without a change to the engine.

Read first: `README.md` (install and first signal), `docs/CONFIGURATION.md` (keys and variables),
`docs/COLLECTORS.md` (contract of a collector).

## The rule: `local/` wins

Your files live in `local/`, a folder that git ignores. `local/` has the same layout as the root:

```
local/config.json                replaces config.json
local/harness.json               declares the harness (no file at the root)
local/residents.json             merges into residents.json, by resident id
local/skills/<skill>/SKILL.md    replaces skills/<skill>/SKILL.md, or adds a skill
local/routines/<routine>.md      replaces the generated routine, or adds one
local/prompts/<name>.md          replaces the template prompts/<name>.md
local/collectors/<source>.json   replaces or adds a source, with its executable next to it
```

A file of `local/` replaces the file of the root at the same path as a whole. csb never merges two
texts. Only the registry merges: a resident of `local/residents.json` with the id of a base resident
replaces it, and a new id adds a resident. `csb skills sync` lists each replaced file.

`csb init` copies the starter crew `examples/starter/` into `local/` when `local/` does not exist.
Start from it.

## The registry

`residents.json` at the root holds the four base residents: `captain`, `unblocker`, `cartographer`
and `lookout`. No resident reviews the PRs: a review pawn of the engine does it, for each repo
with a review profile ([Review of a PR](OPERATING.md#review-of-a-pr)). Your `local/residents.json` adds or replaces residents:

```json
{
  "residents": [
    { "id": "watcher", "icon": "👀", "notes_signals": true, "creates_tasks": true },
    { "id": "lookout", "icon": "🔭", "skill": "my-lookout", "notes_signals": true, "creates_tasks": true }
  ]
}
```

| Field | Default | Role |
|---|---|---|
| `id` | required | Id in the database and the CLI, and the name in the page. A lower-case letter first, then lower-case letters, digits and `-`, 64 characters at most. Not a [reserved name](CONFIGURATION.md#ids-and-reserved-names). |
| `icon` | required | Icon in the page. |
| `skill` | the `id` | Folder of its skill: `skills/<skill>/`, in `local/` first. |
| `routine` | the `id` | Its routine: `out/routines/<routine>.md`, and its lock `pass:<routine>`. |
| `notes_signals` | `false` | May note signals: required for the `author` of a collector. A sensor: it notes, and writes the context of a due signal. |
| `creates_tasks` | `false` | May be the agent of a task. |
| `arbiter` | `false` | Draws the tasks from the due signals of every sensor, adds the follow-up tasks (`csb add --follows`), pauses and resumes the tasks outside an epic. It approves no plan of an epic and gives no go-ahead to a proposed task: only the operator does. |
| `launchable` | `false` | Gets a "Launch" button in the page, when its routine is an enabled scheduled task of the harness (see Schedule a pass). |
| `epics_need_operator` | `false` | Former right, without effect: the operator approves the plan of every epic. Still accepted, so a private registry that carries it loads; `csb check` warns about it. Remove it. |
| `pr_pass` | none | `unblock` only: the 👊 button of a task in review, and `csb wakes ask <id> --pass unblock`, queue an `unblock-asked` wake for this resident: the tick wakes it with the rules of any wake. One resident at most. `review` is refused with code 2: the 👅 button queues a review pawn of the engine. The id `review` is reserved: it is the engine role of a `review-asked` wake. |
| `wake_on` | `[]` | Kinds of wake events that wake this resident (see Schedule a pass). An unknown kind exits with code 2, cites the file and lists the kinds. |
| `wake_epics` | `false` | With `wake_on`: also woken by the events of an epic and of its subtasks (their skipper is woken first). Without it, these events go to the skipper only. |
| `wake_after_checks` | `false` | With `wake_on`: the tick keeps the wakes about an open PR whose checks run, and delivers them together when the checks end (or after `wake.checks_wait_min` minutes, 45 by default). The other wakes still start a session. Without `wake_on`, `csb check` warns that the flag has no effect. A value of another type exits with code 2 and cites the file. |
| `model`, `permissions` | `default` | Names of a model and of permissions of `local/harness.json` ([settings of an agent](CONFIGURATION.md#settings-of-an-agent)). |
| `args` | `[]` | More arguments of its sessions, for example `["--add-dir", "/data"]`. |

The key `roles` gives the icons of the engine roles `collector` (🤖 by default) and `auditor` (🔎 by
default), and the `model`, the `permissions` and the `args` of the roles `pawn`, `skipper` and
`review`. The key `contract` names the skill of the common contract. Both also merge: a role or a
contract of `local/` replaces the base one as a whole. The page reads the registry when the
server starts: restart it after a change (`systemctl --user restart csb.service`). The CLI reads it
at each command.

## Who notes, who draws

The sensors (`notes_signals`) note the signals and keep the memory: when one of their signals
becomes due, they annotate it once with its context (what the source proves, what it does not, the
link, the number). They create no task from it, except a `proposed` task that is urgent or critical
and cannot wait for its signal to become due (a regression in production that touches users now, a
loss or a leak of data, a broken deploy, a security hole); only the operator gives it the go-ahead,
and the go-ahead starts its pawn. A sensor stops noting a signal that `csb signal note` says is
muted, and excludes the precise case at its source. The arbiter (the captain) reads the due signals of
every sensor, creates the task of the best ones in the name of the sensor (the agent of the
signal), launches their pawns while a PR slot is free (`open_prs_max`, `csb slots`), and declines
the rest (`csb signal decline`): a declined signal comes back only if it goes on. A signal back
after a merge (`reason: persistent`) or after a decline gets a follow-up task. A pawn that ends
without a PR gives its verdict; the arbiter closes the task and sends it back to the memory. What
no pawn can do (a setting of your machine, a secret, a decision) is a to-do without a task or a
question, never a task. These are text rules of the contract and of the base skills: the rights do
not change, and `creates_tasks` stays on a sensor so that the arbiter can create its tasks.

## Replace a base skill

A base skill is short and made to be replaced. It says the role. It sets no cap, no threshold, no
tool and no degree of autonomy: these choices are yours.

1. Copy the base skill: `mkdir -p local/skills/lookout && cp skills/lookout/SKILL.md local/skills/lookout/`.
2. Edit `local/skills/lookout/SKILL.md`. Keep the YAML header (`name`, `description`).
3. Run `csb skills sync`. The report lists `skills/lookout/SKILL.md` as replaced.

To keep your own folder name, set `"skill": "my-lookout"` on the resident in `local/residents.json`
and write `local/skills/my-lookout/SKILL.md`.

Do not write `csb` commands in a skill. The assembly puts the common contract
(`skills/contract/SKILL.md`) at the top of every skill: it lists every write that the engine
expects, sorted by right. A skill says what to decide, the contract says how to write it. A replaced
skill therefore loses no write.

## Add a resident

1. Add an entry to `local/residents.json`, with the rights it needs.
2. Write its skill in `local/skills/<id>/SKILL.md`: a YAML header, then three sections: what to look
   at, what to decide, what belongs to the operator. `examples/starter/skills/watcher/SKILL.md` is a
   template.
3. Run `csb skills sync`. csb writes `out/skills/<id>/SKILL.md` and `out/routines/<id>.md`.

Its routine comes from the template `prompts/routine.md`: lock the pass, read the answers of the
operator, follow the skill, report, write one line in the activity feed, unlock. Write
`local/routines/<routine>.md` only when the resident needs another flow.

## Add a collector

A collector is a program without a model. It reads a source and prints one JSON line per signal.
The full contract is in `docs/COLLECTORS.md`.

1. Write the executable in `local/collectors/`, for example `local/collectors/lint-warnings.sh`, and
   make it executable.
2. Declare it in `local/collectors/lint-warnings.json`:

   ```json
   { "argv": ["./lint-warnings.sh"], "author": "watcher", "wake": "watcher" }
   ```

   `author` needs the right `notes_signals`. `wake` is optional: csb wakes this resident when a
   signal of the source is due. The collector runs in `default_repo_dir`, unless the declaration
   sets `cwd`.
3. Try it: `csb collect lint-warnings`, then `csb signal list --all`.

The starter ships two collectors to copy: `todo-comments` (`git grep`) and `ci-failures`
(`gh run list`). A source of `local/collectors/` with the name of a source of `collectors/` replaces
it.

## Schedule a pass

csb or your scheduler launches a pass of a resident in these ways:

- **Wake by a collect.** A source with `wake` launches the resident when one of its signals is due.
  Enable the collect timer: `systemctl --user enable --now csb-collect.timer` (Monday to Friday at
  08:00). Nothing due: no session, no token.
- **Launch button.** A resident with `launchable` gets a button in the "Launch" row of the page,
  when its routine is an enabled scheduled task of the harness. csb reads these tasks in
  `sessions_dir` of `local/harness.json`.
- **A scheduler of your harness.** Create a scheduled task named after the routine (for example in
  the Claude desktop app), with this prompt: `Read the whole file <root>/out/routines/<routine>.md
  and follow it.` Any scheduler that runs your harness with this prompt works. The routine takes
  the lock `pass:<routine>` first: two passes never run at the same time.
- **A schedule of the board.** `csb schedule add --resident <id> --cron "<rule>"`: the tick starts
  the pass ([Schedules](OPERATING.md#schedules)).
- **Wake by events.** With `wake_on`, the tick (`csb tick`, timer `csb-tick.timer`, see
  [Tick](OPERATING.md#tick)) launches the resident when an event of one of these kinds happens, with the events in an
  `<events>` block of its prompt (`prompts/wake-events.md`). A resident is also woken, without
  `wake_on`, by the answer to its own question, by its own to-do marked done, and by a new commit
  (`pr-pushed`) on the PR that one of its open questions names with `--ref`. The tick wakes a
  resident at most once per `wake.interval_min` minutes (config), counted from the start of its
  last pass, whatever launched it. A resident with `wake_on` needs no scheduled task: `csb check`
  does not ask for one.

  ```json
  { "id": "captain", "icon": "👑", "creates_tasks": true, "arbiter": true,
    "wake_on": ["task-proposed", "pr-merged", "pawn-report"] }
  ```

  Event kinds:

  | Kind | When |
  |---|---|
  | `answer` | The operator answers a question (to its author only). |
  | `todo-done` | The operator marks a to-do done (to its author only). |
  | `note` | The operator adds a note to a task or an epic. |
  | `comment` | An agent adds a `comment` event to a task (`csb event <id> --kind comment`). |
  | `state` | A task or an epic changes state. |
  | `task-proposed` | A task is created in `proposed`. |
  | `pr-verdict` | A review pawn writes the verdict `gaps` on the PR of a task, or `ok` after a verdict that was not `ok`. Read it with the command of the contract. |
  | `pawn-report` | The report of a pawn is recorded (`csb show` reads it). |
  | `pr-opened` | A PR is linked to its task, first seen open, or reopened. |
  | `pr-pushed` | An open PR gets a new head commit (also to the author of an open question on this PR). |
  | `pr-ready` | A draft PR becomes ready. |
  | `pr-merged`, `pr-closed` | A PR is merged, or closed without a merge. |
  | `pr-checks-failed`, `pr-checks-passed` | The checks of a PR reach this value. |
  | `pr-conflict` | A PR starts to conflict. |
  | `pr-commented` | The conversation of a PR gets a comment (bots included, your own account excluded: the agents write with it). |
  | `pr-reviewed` | A PR gets a review (your own account excluded, as above). A thread that you open still records `pr-thread-opened`. |
  | `pr-thread-opened`, `pr-thread-replied` | A review thread opens, or gets a reply. |
  | `unblock-asked`, `review-asked` | The operator asks a pass of 👊 or a review of 👅. They reach the resident of the `pr_pass` and the review pawns without `wake_on`. |

  `scheduled` is a kind too, for a [schedule](OPERATING.md#schedules), but `wake_on` refuses it.

  A merged or closed PR records `pr-merged` or `pr-closed`, then no event while it stays so.
  `pr-checks-failed` comes once, when no check of the head commit runs any more (default watch
  command): not at the first red job.

  Wait for the checks. A resident with `wake_after_checks` gets one session per run of the checks
  of a PR, with every fact of this run. The tick keeps its pending wakes about a PR (the PR that the
  event names, else the PR of its task) while the PR is open and its checks are `pending`, and
  prints `<id>: keeps <n> event(s) for <PR URL>: checks running`. When the checks end, the kept
  wakes go in one session with `pr-checks-failed`. A wake older than `wake.checks_wait_min`
  minutes, a wake of a merged or closed PR, and a wake without a PR (an answer, a note) are not
  kept.

  Blocker gone. The tick drops a `pr-checks-failed` wake when the checks of the PR are no longer
  `failed`, and a `pr-conflict` wake when the PR no longer conflicts ("no longer true on the PR").
  Checks that fail again record a new event.

  ```json
  { "id": "unblocker", "icon": "👊", "pr_pass": "unblock",
    "wake_on": ["pr-checks-failed", "pr-conflict", "pr-commented"], "wake_after_checks": true }
  ```

  An event of an epic or of one of its subtasks goes to the skipper of the epic, and to a resident
  only when it carries `wake_epics`. The author of a write is never woken by it.

  An epic and its subtasks belong to their skipper. A resident reads them, asks about a PR with
  `--ref <PR URL>`, locks the PR URL, and tells the skipper with a `comment`, which wakes it. Any
  other write of a resident on them exits with code 2: an update, an event of another kind, a
  subtask, a pause, a question or a to-do by task id, a lock of a task id, a launch. The resident of
  the `pr_pass` adds the event of its pass to a subtask that carries a PR. Only the operator
  approves the plan of an epic and creates an epic with `csb epic add`; a resident proposes one with
  `csb add --agent skipper`, complete at creation, and it is no longer its own once created. A
  private skill that tells a resident to approve a plan, to pause an epic, or to set the state or
  the PR of a subtask must change: the board refuses these writes.

  A manual epic wakes no skipper: the operator drives it, from the page or in an interactive
  session (`/skipper <id>`). Such a session reads `skipper mode: manual` in
  `csb show <id> --brief`, and launches the pawn of a subtask only when the operator asks. A
  resident with `wake_epics` is still woken by the events of a manual epic. Only the operator sets
  the mode (`csb epic skipper-mode <id> <auto|manual>` or the button of the page): a private
  skipper skill never tells a skipper to change it.

  The operator closes an epic in two steps. It asks the closing with a reason (`csb epic close <id>
  --reason <text>` or 🏁 on the page): the epic enters the closing phase, keeps its state, and its
  skipper reads the line `closing: asked <date>` in `csb show <id> --brief` and the reason in the
  note "Closing asked: …". The skipper then does its closing work: the retrospective, and the
  aftercare when the epic has one, then sets the epic `merged`. With an argument against the
  closing, it asks the operator to keep the epic open; only the operator leaves the phase
  (`csb epic keep <id>` or ↩ on the page). The aftercare is a watch after the last merge that the
  skipper plans in the preparation, in text: what it watches and for how long. Many epics need
  none; the engine keeps no rule about it. A private skipper skill that asks the operator "close
  the epic?" must use the closing phase instead, and say how it plans the aftercare.

## When to run `csb skills sync`

csb assembles the text of the skills and routines in `out/` before each launch. It changes the
links of `skills_dir` only in `csb skills sync`.

| You just… | Run `csb skills sync`? |
|---|---|
| edited a skill, and the next pass starts from the page, the admiral, a collect or a routine | No. |
| added, removed or renamed a skill or a resident | Yes: the link in `skills_dir` changes. |
| edited a skill, and you call it yourself in the harness (`/<skill>`) | Yes: the harness reads `out/`. |
| edited a routine | Yes, or wait one pass: the agent reads its routine before it takes its lock. |
| changed `vars` in the config or `skills_dir` or `memory_dir` in the harness | Yes. |

`make install` always runs `csb skills sync`. Never edit `out/`: csb writes it, read-only.
