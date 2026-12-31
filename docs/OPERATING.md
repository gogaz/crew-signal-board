# Operate the board

The reference of the engine: epics, tick, schedules, reviews, collect, outcome, backup, repos,
private folder and files. Start with the [README](../README.md). Every key is in
[CONFIGURATION.md](CONFIGURATION.md), with a [glossary](CONFIGURATION.md#glossary).

## Epics

An epic is a project of several weeks and several PRs. Two engine roles move it forward:

- **The admiral ⚓**: code of the board, no model. A round (`csb admiral`, the timer or ⚓ in the
  "Launch" row) launches a skipper on each open epic, then the pawn of each `ready` subtask of an
  epic with an approved plan.
- **The skipper ⛵**: a local session of the harness that takes command of an epic for the length
  of one pass. It prepares the epic, proposes the subtasks, follows the pawns and the PRs, and asks
  you its questions. Template: `prompts/skipper.md` (or `local/prompts/skipper.md`), rendered
  once at the launch; skill: `skills/skipper/`; model, tools and folders: the role
  `skipper` of `residents.json` ([settings of an agent](CONFIGURATION.md#settings-of-an-agent)).

An epic starts in preparation (`proposed`). Its plan is approved when it leaves `proposed`: "✅
Approve the plan" in its modal, an answer "✅ Approve…" to the plan question of its skipper, or
`csb epic validate <id>`. You alone approve a plan, whoever created the epic: the captain approves
none, and the skipper does not approve its own. The admiral launches no pawn on an epic in
preparation.

**Who writes on an epic**: the epic and its subtasks belong to its skipper. From the command line,
only you (`board`, `operator`, `cli`) and `skipper-<id>` change them: a subtask, an update, a pause,
an event, a question or a to-do on a task, a lock of a task id, a launch. Another agent gets code 2
and a hint: it reads the epic, asks about a PR with `--ref <PR URL>`, locks the PR URL, and tells
the skipper with `csb event <id> --kind comment`, which wakes the skipper. The engine steps (admiral
round, PR watch, pawn reports, review pawns) still write their facts. `csb epic add` is yours: an
agent proposes an epic with `csb add --agent skipper`, and it waits for your approval. In a session
that the engine launched, an agent signs with its own name: csb refuses an `--author` that names
another agent. These names are declared, not proved: the guard keeps honest agents in their lane,
it is not a lock against a process that lies.

**Manual epic**: an epic that moves only when you ask. An epic that you create (`csb epic add`,
"New epic") is born manual; an epic created by an agent is born automatic. Set it with 🖐 on its row, or
`csb epic skipper-mode <id> manual` (`auto` to go back). The engine then launches nothing for it: no
skipper woken by an event, no skipper in the admiral round, no pawn of a `ready` subtask, in the
round or in the tick. The PR watch, the pawn reports, the outcome and the review pawns still write
their facts on its subtasks, and its row keeps its counts, its PRs and its verdicts. You drive it:
⛵ starts one skipper pass, ♟️ on the card of a `ready` subtask starts its pawn, and an interactive
session (`/skipper <id>`) launches a pawn when you ask it. A manual epic keeps its mode through a
pause. Its skipper asks you in the interactive session: `csb ask` and `csb todo add` refuse it
on its epic (`todo add --force` only on your explicit confirmation). Only you set the mode: an agent
gets code 2. Back to automatic, the next event wakes the
skipper and the next tick launches the pawns of the `ready` subtasks.

**Closing an epic**: the page never closes an epic at once. "🏁 Close the epic" (or `csb epic
close <id> --reason <text>`) asks your reason and puts the epic in the closing phase: it keeps its
state, stays in its area with the mark "closing", and your reason enters its history as a note. The
note wakes the skipper of an automatic epic; a manual epic gets no wake, so launch its pass with ⛵.
The skipper ends its closing work (the retrospective, and the aftercare when the epic has one: a
watch after the last merge that it plans in the preparation), then sets the epic `merged`. It may
ask you to keep the epic open, with its arguments: "↩ Keep open" (or `csb epic keep <id>`) ends the
closing phase. Only you request or cancel a closing. When no skipper can run,
`csb update <id> --state merged` closes the epic at once. "🚫 Abandon" does not change.

To find the material of a milestone, a resident reads `csb epic candidates`: the families that come
back, the tasks refused "too big" or "too complex", the backlogs by family, the resumes, the open
epics. It prints six sections, 10 entries at most each, with the total of each section; `--json` is
for the agent.

Limits of the pawns of the admiral: 5 subtasks `in-progress` or `in-review` at most for each epic;
never two pawns on the same task (lock `<id>`). The number of your open PRs stops no pawn of an
epic: an epic is a task that you approved. Its PRs fill the PR slots (`open_prs_max`), so the
arbiter launches no pawn on a simple task while an epic fills them. Mode of the pawns:
`admiral_pawn_mode` (`cloud`).

The timer (Monday to Friday at 10:00, 14:00 and 18:00, local time) is installed but not enabled.

```bash
systemctl --user enable --now csb-admiral.timer   # enable
systemctl --user list-timers csb-admiral.timer
csb admiral                                       # one round by hand
```

Each launched agent runs in its own systemd unit: `systemctl --user list-units 'csb-agent-*'`.
Their prompt and their log are in `runs/`.

## Tick

The tick wakes an agent when a fact gives it work, without a model in the decision. `csb tick`
(every 2 minutes from `csb-tick.timer`):

1. reads your PRs on each repo of the registry (`pr_watch`, one `gh api graphql` query per repo by
   default, read-only). A PR whose branch ends with `-t<id>` (the pawn template asks for it) is
   linked to the task `<id>`, which moves to `in-review`; a merged PR moves its task to `merged`;
   each change of a PR (commit, checks, conflict, comment, review, thread, merge, close) becomes an
   event;
2. reads the report of a cloud pawn that has no PR yet, 30, 90, 180, 360 and 720 minutes after its
   launch: its final answer, copied as is into the history of the task. A pawn that ends with
   `outcome: blocked`, `replan` or `drop` sends its task back to `proposed`, with its reason. When its
   harness has a tool to set the title of a session, the title shows the state and the task,
   `<emoji> t40: <title>`: ⏳ at work, ✅ a PR, 🙋 `blocked`, 🔄 `replan`, 🗑️ `drop`;
3. launches the pawns of the `ready` subtasks, as the admiral round does;
4. launches the review pawns of the PRs whose head sha has no review yet (see Review of a PR);
5. launches one session per agent with pending events: the author of an answered question or of a
   done to-do, the author of an open question whose PR received a commit, the skipper of an epic whose task or PR changed, the residents that subscribe to
   the kind of the event (`wake_on` of `residents.json`, see `docs/RESIDENTS.md`), and the
   unblocker for a request of 👊 (`unblock-asked`); a request of 👅 (`review-asked`) goes to step 4. An agent is
   woken at most once per `wake.interval_min` minutes (10 by default). A resident with
   `wake_after_checks` gets the events of a PR whose checks still run together when they end (at
   most `wake.checks_wait_min` minutes later, 45 by default).

The config key `wake` sets the days and the hours when the tick may launch a session; outside
them, the watch still writes the facts and the wakes wait (3 days at most). See
`docs/CONFIGURATION.md`.

The timer is installed but not enabled. Before you enable it, update your private overlay
(`{branch_suffix}` and the `outcome:` lines in `local/prompts/pawn.md`, `report` in
`local/harness.json`, `wake_on` in `local/residents.json`, `wake` and `open_prs_max` (the PR slots)
in `local/config.json`): `csb check` lists what is missing. Then:

```bash
csb tick --dry-run                               # what a tick would write and launch
systemctl --user enable --now csb-tick.timer     # enable
csb wakes                                        # the pending wakes
csb wakes --past                                 # what the past ticks delivered or dropped
csb wakes ask 40 --pass unblock                  # queue a pass of the unblocker on the PR of task 40
```

👊 and 👅 need the timer: without it, a request waits until `csb tick` runs by hand. A tick records
its start time in `runs/tick.lock`; the "Activity & events" tab says when no tick started in the last 6 minutes.

A resident with `wake_on` no longer needs its scheduled task: pause it in the harness.

## Schedules

A schedule tells the tick when to start something: the full pass of a resident, a pass of the
skipper of an epic, one collect of a source, or a job of your config. The rule is a cron of 5
fields in the local time of the machine (`*`, `5`, `1-5`, `1,3`, `*/15`, `9-17/2`; no names, no
seconds), or one date. The tick fires it at its first run after that time: a resident or a skipper
gets a `scheduled` event, delivered under the rules of every event (active hours, interval, lock);
a collect or a job starts in its own unit and the tick does not wait for it. A run
missed while the machine was off fires at the first tick after it, however late, and once for all
the missed times.

```bash
csb schedule add --resident captain --cron "0 9-17/2 * * 1-5" --reason "the rhythm of the captain"
csb schedule add --collector todo-comments --cron "0 8 * * 1-5"
csb schedule add --job cleanup --cron "0 19 * * *"   # a name of "jobs" in config.json
csb schedule add --resident captain --cron "0 10 * * 1" --model strong   # a name of "models"
csb schedule list [--all] [--target skipper:12] [--json]
csb schedule show 3
csb schedule disable 3 | enable 3 | rm 3 | run 3
```

A schedule of a resident or of a skipper must stay inside the active hours (`wake` in the config):
the board refuses another date or cron, because no session starts then. With active days from Monday
to Friday, write `0 10 * * 1-5`, not `0 10 * * *`. A collect or a job runs at any hour. A schedule
written before a change of the active hours stays, and its event waits for the next active hour.

A schedule of a resident or of a skipper may name a model of `models` in `local/harness.json`, for its
runs only: a light pass each day, a strong one each week. The order of the choice is fixed: the model
of the schedule, then the one of the agent in `residents.json`, then `default`. When one session
delivers several schedules, the most recent one that names a model wins, and the events of this
session run with it too. When the name is no longer declared, no session starts: "Waiting" shows the
reason, and `csb check` reports the schedule. A new model serves the next firing, not an event that
already waits.

You write any schedule, from the page or the command line. To change the rule, the model or the
reason of one, click its row in the page. A schedule that you enable, or whose rule you change, starts then: a cron
time that passed before fires nothing. The skipper of an epic asks to come
back at a date (`--skipper <id> --at <date>`, 3 pending at most) and chooses no model; no other agent writes one.

Move from the scheduler of the harness, after the install:

1. Add one schedule per resident with the cron of its scheduled task, then disable that scheduled
   task in the harness. `csb check` warns when a resident has both: it would run two passes.
2. `csb init` creates one disabled schedule per collect source on a new database, at the time of
   the collect timer (`0 8 * * 1-5`). Add one for a source that you declare later. Enable them (`csb schedule enable <id>`), then disable the timer:
   `systemctl --user disable --now csb-collect.timer`. `csb outcome` stays on that timer: run it from
   a job if you disable it.
3. A private script that a timer of yours starts: declare it in `jobs` (`docs/CONFIGURATION.md`)
   and give it a schedule.

## Review of a PR

A review pawn answers one question: does the PR do what its task asks (expected result, limits,
out of scope, the criteria of the epic of a subtask)? It does not judge bugs, style, conflicts,
checks, review threads or the branch name, which the engine sets. The tick launches one review pawn per PR and per head sha, when:

- the repo of the PR carries a review profile in `config.json`:
  `"review": { "template": "review" }` (the template `prompts/review.md`, or yours in
  `local/prompts/`). The model and the permissions of every review come from `roles.review` of
  `residents.json`. The base role names the permissions `read-only` and no model: name one in your
  `local/residents.json`;
- a task `in-review` carries the PR (a PR without a task gets no review; a draft does);
- `review.settle_min` minutes (5) passed since the watch read the head sha, no lock covers the PR,
  and fewer than `review.max_running` (2) reviews run.

The pawn works in a throwaway folder under `runs/` that borrows the objects of your clone: your
clone does not change. It reads the PR with `git` and `gh pr view`, writes nothing, and ends with
`verdict: ok` or `verdict: gaps` and a `reason:` line. The engine writes the verdict on the task (a
`verdict` event with the full answer) and wakes the owner of the task (`pr-verdict`: the skipper
of a subtask, or the residents that subscribe) on `gaps`, and on the first `ok` after it. Two
failed sessions on one sha open the outage `review:<repo>`. 👅 on a task in review (or `csb wakes
ask <id> --pass review`) queues a review of the head sha: the next tick of an active hour with a
free slot launches it first, even when the sha has a verdict, and the new verdict replaces the old
one. `csb review list` and
`csb review get <PR URL>` read the verdicts; `csb health` is removed (the old scores stay in the
history of their task). With the
tick, the admiral timer can stay off: the tick launches the pawns, and a skipper runs a pass when its
events arrive. Without the timer, everything works as before: an answer waits for the next pass of its
author.

## Collect

`csb collect` launches the collectors (`collectors/<source>.json`, and
`local/collectors/<source>.json` for a private source): programs without a model that read a source
and return signals. A resident is woken only when a signal of its source is due, with 10 signals at
most, the strongest first. A collect without news costs no token. A failed collector opens an outage
`collect:<source>`. Contract and example: `docs/COLLECTORS.md`. The starter ships two collectors,
`todo-comments` and `ci-failures` (`examples/starter/collectors/`), and the repo ships one demo
collector, `examples/collectors/demo.sh`.

```bash
csb collect <source>                                      # one source, by hand
csb collect --all                                         # all of them
systemctl --user enable --now csb-collect.timer           # enable (Monday to Friday at 08:00, then csb outcome)
csb schedule enable <id>                                  # or a schedule of the board per source (see Schedules)
journalctl --user -u csb-collect -n 50
```

## Results after a merge

`csb outcome` checks each merged task: did its signal disappear? After 2 days of grace, 7 days
without the signal give `confirmed`; the signal seen again after the grace gives `persistent`; no
linked signal gives `no-proof`. Before the end of the window, nothing is written. A new
`persistent` adds an event to the task and asks nothing: the signal goes back to the due list, and
the arbiter declines it or adds a follow-up task (`csb add --follows <id>`), a second try with its
own PR. The first task and its PR do not change.
Both delays are in `config.json` (key `outcome`). The collect service runs `csb outcome` after each
collect, even a failed one.

```bash
csb outcome                      # by hand
csb report --week                # summary of the week in Markdown, to paste in a message
csb report --since 2026-11-01    # since a day
```

## Backup

The backup is optional. Every hour, `csb backup run` writes the database as readable SQL in
`backup/board.sql`, then runs your command: the key `backup.command` of the config, an argument
list run without a shell. `{file}` becomes the absolute path of the dump. You choose the
destination. One-line examples:

```json
"backup": { "command": ["cp", "{file}", "/mnt/backups/board.sql"] }
"backup": { "command": ["rclone", "copyto", "{file}", "remote:backups/board.sql"] }
"backup": { "command": ["restic", "-r", "/mnt/restic", "backup", "{file}"], "timeout_s": 600 }
```

`timeout_s` limits the command (300 by default, from 1 to 3600). For a pipe or a redirection, write
a script and name it. The command runs from the root, with its input closed. It receives the dump
only when the database changed, or when the previous command failed. A failure exits with code 2
and opens the outage `csb:backup` on the page; the next success removes it. Without
`backup.command`, `run` does nothing and `make install` does not enable the timer.

```bash
csb backup status                           # command, last successful backup; code 1 without a command
csb backup run                              # back up now
csb backup restore <file>                   # restore into an empty database (new machine)
csb backup restore <file> --force           # replace the current database; a copy stays in backup/
systemctl --user list-timers csb-backup.timer
journalctl --user -u csb-backup -n 20
```

`run` refuses (code 2) to overwrite a dump that has tasks with an empty database, unless `--force`.
Keeping several versions or encrypting the dump is the job of the destination (restic, for example).

The images pasted in the page (`uploads/`) are not backed up: a screenshot can hold sensitive data.
They stay on the machine, out of git.

## Repos

A task works in the default repo (`default_repo_dir` of `config.json`), unless it carries another
repo of the registry `repos` of `config.json`: `csb add … --repo data`, `csb update <id> --repo
data` (`--repo ""` brings it back to the default repo). The pawn and the review pawn of 👅 then
run in the local clone of that repo, and follow its base and its conventions. A PR
belongs to its repo by the slug of its URL.

A repo has a status:

- `home`: your scope, like the default repo;
- `guest` 🧳: out of bounds. You are not a maintainer there and you come for a specific need. Only you
  put a task there (page, `csb` without an agent author, or subtask of one of your epics created by
  its skipper). An agent that tries gets code 4 (guest repo refused). The pawn reads the conventions
  of the repo, makes the requested change and nothing else: no refactor, no debt, no performance
  work that was not requested.

`csb show`, `csb list` and the page mark a guest repo with 🧳 (and a repo of your own scope with 📦
when it is not the default one). The PR slots (`open_prs_max`) count your open PRs in all the repos
of the registry, as the PR watch reads them.

Without a `repos` key, the registry has one repo, `main`: the folder `default_repo_dir`, `home`,
without conventions. Its GitHub slug comes from the `origin` remote of that clone, and its base
from `origin/HEAD`. This minimal config is enough for `csb serve`, with a `local/harness.json` (see
[the harness](CONFIGURATION.md#localharnessjson)):

```json
{
  "default_repo_dir": "~/code/app"
}
```

If `default_repo_dir` is not a git clone, if `origin` is not on GitHub or if `origin/HEAD` is
missing (`git remote set-head origin --auto` creates it), the board works, but the launch of a pawn
and the PR watch exit with code 2: declare the repo in `repos` then. The default PR watch reads the
PRs of `@me`, the account logged in to `gh`.

Cloud pawn of the Claude Code example: `claude --cloud` clones the GitHub remote of the folder where
it runs, at the current branch of that clone. For another repo, the local clone must therefore be on
its base, up to date and pushed, and the GitHub app of Claude must be installed on that repo.

## The agents

The agents use the `csb` command (`csb --help`). The project skill `.claude/skills/csb/SKILL.md`
describes it.

## Private folder and skills

The folder `local/` is yours: git ignores it. It reproduces the tree of the root. A file of `local/`
replaces in full the file at the same path:

- `local/config.json` replaces `config.json`.
- `local/harness.json` declares the harness (see Harness). It has no equivalent at the root.
- `local/prompts/pawn.md` replaces the template of the pawn.
- `local/skills/<skill>/SKILL.md` replaces the skill of the root.
- `local/routines/<routine>.md` replaces the routine generated from `prompts/routine.md`.
- `local/prompts/routine.md` replaces the template of the generated routines.
- `local/collectors/<source>.json` replaces or adds a source.

A file present only in `local/` is added. Only the registry is merged: `local/residents.json` adds
its residents, and replaces a resident with the same `id`. The registry names what is assembled:
the skill of each resident (`skill`, default its `id`), the contract and `skipper`. Each resident
gets `out/routines/<routine>.md` (`routine`, default its `id`): its own file `routines/<routine>.md`
when one exists, else `prompts/routine.md` rendered with `{agent}`, `{routine}` and `{skill}`.

```bash
csb skills sync          # writes out/skills/ and out/routines/, lists the replaced files
csb skills sync --json   # same report as JSON
```

`out/` is read-only: edit the source (root or `local/`), never `out/`. The key `vars` of the config
replaces `{name}` in the skills, the routines and the templates (`"vars": {"team": "app team"}`);
a name that the engine uses is refused with code 2 ([template variables](CONFIGURATION.md#template-variables)). The fields `skills_dir` and `memory_dir` of `local/harness.json` also give
`{skills_dir}` and `{memory_dir}`. The key `contract` of the registry names the skill of the
contract: its text enters each other skill. With `"skills_dir": "~/.claude/skills"` in
`local/harness.json`, `csb skills sync` links each skill of `out/skills/` into that folder.
It never touches a real folder or the link of another project. csb reruns the assembly before each
agent launch and when a scheduled pass takes its lock; a failure at the lock shows the outage
`csb:skills` in the page.

### When to run `csb skills sync` by hand

csb updates the **text** of the skills by itself. It touches the **links** of `skills_dir` only in
`csb skills sync`: a link conflict must block no launch.

| You just… | By hand? |
|---|---|
| edited the text of a skill, then a pass starts from the page, the admiral or a routine | No. |
| added, deleted or renamed a skill | Yes: the link of `skills_dir` changes. |
| edited a skill, then call it yourself in the harness (`/<skill>`) | Yes: the harness reads `out/` before any `csb` command. |
| edited a routine | Yes, or it is current at the next pass: the agent reads it before it takes its lock. |

`make install` always runs `csb skills sync`.

## Files

| File | Role |
|---|---|
| `board.db` | The database (SQLite). Ignored by git. |
| `config.json` | Absent from the repo. Default repo folder, registry of the repos (`repos`), variables (`vars`), thresholds. `local/config.json` replaces it. |
| `examples/harness/` | Example harness declarations, to copy to `local/harness.json`. |
| `examples/starter/` | Starter crew, copied into `local/` by `csb init`: config, harness, the resident `watcher`, its skill, the collectors `todo-comments` and `ci-failures`. |
| `examples/config.example.json` | Every key of `config.json`, with its default or a typical value. |
| `prompts/` | Templates of the prompts: `pawn`, `pass`, `wake` (resident woken by a collect), `wake-events` (resident woken by the tick, a request of 👊 included), `review` (review pawn), `collect` (collect agent), `skipper` (pass of a skipper) and `routine` (routine of a resident). |
| `residents.json` | Registry of the residents: id (also the displayed name), icon, skill, routine and rights of each resident. A resident added here is accepted by the CLI at once, and shown by the page at the next server start, without recompiling. A name that signs writes and is not a resident (a script) goes in the key `authors` of `config.json`: csb refuses any other author with code 2. The repo ships four base residents: `captain`, `unblocker`, `cartographer`, `lookout`. Yours live in `local/` (see `docs/RESIDENTS.md`). |
| `skills/` | Skills of the base residents, `skipper` and the shared `contract`, assembled in `out/skills/`. Short and made to be replaced. |
| `routines/` | Optional own routines: `routines/<routine>.md` replaces the generated routine. |
| `collectors/` | Sources of `csb collect`: a declaration `<source>.json` and its collector. |
| `local/` | Private folder, mirror of the root, and `local/harness.json`. Ignored by git. |
| `out/` | Skills and routines assembled by `csb skills sync`, read-only. Ignored by git. |
| `examples/collectors/demo.sh` | Demo collector (`docs/COLLECTORS.md`). |
| `runs/` | Prompts and logs of the agents. Ignored by git. |
| `backup/` | Last dump (`board.sql`), its success marker (`board.sql.ok`) and the copies kept before a restore. Ignored by git. |
