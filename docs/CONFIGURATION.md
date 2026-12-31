# Configuration

This guide lists every key of `config.json` and `local/harness.json`, every variable of the
templates and every environment variable. The fields of the registry `residents.json` are in
[RESIDENTS.md](RESIDENTS.md#the-registry), those of a collector declaration in
[COLLECTORS.md](COLLECTORS.md#the-declaration). A test (`src/config.rs`, `configuration_guide_names_every_key_variable_and_environment_variable`)
fails when the code reads a key, a template variable or an environment variable that this guide does
not name.

## Glossary

| Word | Meaning |
|---|---|
| resident | A permanent agent of your crew: an id, an icon, rights, a skill and a routine. |
| pawn | An agent that works on one task and opens a PR, on your machine or in the cloud. A review pawn reads a PR and says whether it does what its task asks. |
| epic | A project of several weeks and several PRs, with subtasks. |
| skipper | The agent that drives one epic, one pass at a time. |
| admiral | Code of the board, no model: a round launches the skippers and the pawns of the epics (`csb admiral`). |
| arbiter, captain | The resident with the right `arbiter`: it creates tasks from the due signals. The base resident `captain` has it. |
| signal | A finding that a collector or a resident notes, with a stable fingerprint. It is due when it comes back often enough. |
| wake | A request to start a session of a resident or a skipper: a due signal, an event, a schedule. |
| tick | A run of `csb tick`, every 2 minutes from its timer: it reads your PRs and starts what waits. |
| pass | One session of a resident or a skipper, under the lock `pass:<routine>`. |
| harness | The command-line agent that csb launches, declared in `local/harness.json`. |
| collector | A program, or a restricted agent, that reads a source and returns signals. |
| outage | A broken tool that waits for your action, shown as a banner of the page. |
| PR slot | A place among your open PRs, limited by `open_prs_max`. |

## The files of `local/`

`local/` is your private folder, at the root, ignored by git. `csb init` creates it from
`examples/starter/` when it does not exist.

| File or folder of `local/` | Purpose | With the root file | Details |
|---|---|---|---|
| `config.json` | Your settings and repos. | Replaces `config.json` as a whole. | This guide |
| `harness.json` | How to launch an agent. | No file at the root. | [Harness](#localharnessjson) |
| `residents.json` | Your residents, icons and launch settings of the engine roles, contract. | Merges into `residents.json` by resident id; each role and `contract` win. | [RESIDENTS.md](RESIDENTS.md#the-registry) |
| `skills/<skill>/` | Skills of your residents, `skipper` and `contract` included. | Each file replaces the file at the same path, or is added. | [RESIDENTS.md](RESIDENTS.md#replace-a-base-skill) |
| `routines/<routine>.md` | A routine of your own. | Replaces the routine generated from `prompts/routine.md`. | [RESIDENTS.md](RESIDENTS.md#add-a-resident) |
| `prompts/<name>.md` | Templates of the prompts: `pawn`, `review`, `pass`, `wake`, `wake-events`, `collect`, `skipper`, `routine`. | Replaces `prompts/<name>.md`. | [Template variables](#template-variables) |
| `collectors/` | Declarations `<source>.json`, their executables and the instruction files of collect agents. | Each file replaces the file at the same path, or is added. | [COLLECTORS.md](COLLECTORS.md#the-declaration) |
| `tests/*.rs` | Your private tests of the repo. | Added: `make test` links them into `tests/`. | [TESTS.md](TESTS.md) |

## The settings files

| File | Read by | Example |
|---|---|---|
| `local/config.json`, else `config.json` | every command that needs the config | `examples/config.example.json` (every key), `examples/starter/config.json` (minimal) |
| `local/harness.json` | the commands that launch an agent, `csb skills sync`, `csb lock pass:<routine>` | `examples/harness/claude-code.json` |

`csb init` copies `examples/starter/` into `local/` when `local/` does not exist: you get both files.
`local/config.json` replaces `config.json` as a whole: csb never merges the two files.

## `config.json`

An unknown top-level key exits with code 2 and names the key. The nested objects `signals`,
`collect`, `outcome`, `backup`, `wake`, `pawn_report`, `agent_unit`, `review`, each job of `jobs` and
each repo of `repos` (with its `review`) also refuse an unknown field. A path may start
with `~/`.

| Key | Default | Role |
|---|---|---|
| `port` | `8737` | Port of `csb serve` when systemd gives no socket (`--port` wins over it). The socket unit `systemd/csb.socket` listens on `127.0.0.1:8737`: change both together ([systemd units](#systemd-units)). |
| `default_repo_dir` | required by `csb serve` and the launches | The local clone of your default repo. The agents work there, and a collector runs there unless its declaration sets `cwd`. |
| `repos` | one implicit repo `main` | Registry of the repos that the tasks work in. See below. |
| `detach` | `"systemd-run"` | How csb detaches an agent: `"systemd-run"` (one user unit per agent) or `"spawn"` (a process in its own group, for the tests and for a machine without systemd). |
| `admiral_pawn_mode` | `"cloud"` | Mode of the pawns that the admiral launches: `"cloud"` or `"local"`. Another value exits with code 2. |
| `open_prs` | — | No longer read: the PR slots count your open PRs from the PR watch. `csb check` prints a warning; remove the key. |
| `open_prs_max` | absent: no limit | A positive integer: the PR slots. The used slots are your open PRs in the snapshot of the PR watch, plus the pawns launched on a simple task that have no PR yet (`csb slots`). An agent that launches the pawn of a simple task while no slot is free gets code 3. You and the pawns of an epic are never refused; the PRs of an epic still fill the slots. The page shows the count in its header. |
| `pr_watch` | one `gh api graphql` query per repo | Argument list of the PR watch of `csb tick`, run once for each repo of the registry in its folder, with `{github}`. It prints a JSON array of your PRs with the fields of the output contract (`docs/ARCHITECTURE.md`, PR watch). The default reads the open PRs of `@me` in full (100 at most) and the end of the 100 merged or closed PRs updated last, read-only. Not empty. `checks` is `PENDING` while at least one check of the head commit still runs, even when another already failed: the default reads the running checks. A script that gives a failure value while a check runs still works, but its `pr-checks-failed` comes before the end of the checks. |
| `pr_ready` | `["gh", "pr", "ready", "{pr}"]` | Argument list of the button "Ready for review" of the view "PRs", with `{pr}` (the URL of the PR). csb runs it in the folder of the repo, without a shell, for 30 seconds at most, on a confirmed click of the operator only: it is the one write of csb on the forge. Not empty, with `{pr}` in its arguments, else code 2. |
| `wake` | every hour, `interval_min` 10, `checks_wait_min` 45 | Active hours of the tick, the interval between two wakes of an agent, and the longest wait for the checks of a PR. See below. |
| `pawn_report` | `read_at_min` 30, 90, 180, 360, 720 | Reading times of the report of a cloud pawn. See below. |
| `agent_unit` | `memory_high` `6G`, `memory_max` `8G` | Memory limits of each agent unit (`"detach": "systemd-run"`). See below. |
| `review` | `settle_min` 5, `max_running` 2 | Pace of the review pawns of the tick. See below. |
| `signals` | see below | Thresholds of the signal registry. |
| `collect` | see below | Settings of `csb collect`. |
| `outcome` | see below | Settings of `csb outcome`. |
| `vars` | `{}` | Your own template variables: an object name → text. A name has lower-case letters, digits and `_`. csb replaces `{name}` in the assembled skills, the routines and the templates. A name that the engine already uses (the variables of Template variables, `skills_dir`, `memory_dir`) exits with code 2, and the message lists the reserved names. |
| `backup` | no backup | Optional backup. See below. |
| `jobs` | `{}` | Commands that a schedule of the board may start (`csb schedule add --job <name>`). See below. |
| `authors` | `[]` | Extra names that may sign a write (`--author`, `CSB_AGENT`): a script or a person that is not a resident, for example `["release-script"]`. Each name follows the rule of a resident id. A name that is a resident id or routine, a [reserved name](#ids-and-reserved-names), a name of the form `<launch type>-<n>` or `skipper-<n>`, or a duplicate exits with code 2, and `csb check` reports it. Any other author outside the registry and this list is refused with code 2. |

### `wake`

```json
"wake": { "days": ["mon", "tue", "wed", "thu", "fri"], "from": "09:00", "to": "19:00", "interval_min": 10,
          "checks_wait_min": 45 }
```

| Field | Default | Rule |
|---|---|---|
| `days` | every day | Names of week days: `mon`, `tue`, `wed`, `thu`, `fri`, `sat`, `sun`. |
| `from`, `to` | every hour | `HH:MM`, local time of the machine; `from` before `to`; both or neither. |
| `interval_min` | `10` | From 1 to 1440. The tick starts no session of an agent whose last pass started less than this many minutes ago. ▶ in the "Waiting" block of the page lifts it for one session. |
| `checks_wait_min` | `45` | From 1 to 1440. For a resident with `wake_after_checks` (`residents.json`), the tick keeps a wake about an open PR whose checks run, and delivers it when the checks end. A wake older than this many minutes leaves even if the checks still run: a stuck check does not freeze a PR. ▶ in the "Waiting" block of the page lifts this wait for the events of one PR. |

Outside the active hours, the tick runs the PR watch only: it launches no woken agent, no pawn, no
review and no report reading, and the wakes wait (3 days at most). A request of 👊 or 👅
(`unblock-asked`, `review-asked`) follows the same rules: it waits for the active hours, and 👊 for
the interval of its agent too. Public holidays are not handled: stop the timer.
An invalid value exits with code 2 and cites `wake.<field>`.

### `agent_unit`

```json
"agent_unit": { "memory_high": "6G", "memory_max": "8G" }
```

| Field | Default | Rule |
|---|---|---|
| `memory_high` | `6G` | `MemoryHigh` of the unit: above it, the kernel slows the agent down and reclaims its memory. |
| `memory_max` | `8G` | `MemoryMax` of the unit: above it, the kernel kills the largest process of this unit only. |

A value is a positive integer with an optional `K`, `M`, `G` or `T` suffix, a percentage from `1%` to
`100%`, or `infinity` (no limit). `memory_high` may not be above a finite `memory_max` of the same
form. An invalid value exits with code 2 and cites `agent_unit.<field>`. Each unit also gets
`OOMPolicy=continue` (a killed command leaves the session running) and the stop hook
`csb agent-end`. The limits need the `memory` controller delegated to the user manager, the systemd
default on cgroup v2 (`cat /sys/fs/cgroup/user.slice/user-$(id -u).slice/user@$(id -u).service/cgroup.controllers`
lists `memory`). `"detach": "spawn"` ignores the key.

### `pawn_report`

| Field | Default | Rule |
|---|---|---|
| `read_at_min` | `[30, 90, 180, 360, 720]` | A rising list of positive minutes: the ages of the launch of a cloud pawn at which the tick reads its report, while its task has no PR. At the last one, the tick records a report whatever the answer. The lock of a cloud pawn lasts the last value plus 60 minutes. |

### `review`

The tick launches a review pawn on the head sha of an open PR when its repo carries a review
profile (field `review` of `repos`) and an `in-review` task carries the PR. One review per sha.

| Field | Default | Rule |
|---|---|---|
| `settle_min` | `5` | From 0 to 1440. Minutes after the watch first read a head sha: a push that follows within this delay replaces the sha before any review. |
| `max_running` | `2` | From 1 to 20. Review pawns that run at the same time. The others wait, the oldest head sha first. |

### `repos`

Without this key, the registry has one repo, `main`: the folder `default_repo_dir`, status `home`, no
conventions. csb reads its GitHub slug from the `origin` remote and its base branch from
`origin/HEAD` (`git remote set-head origin --auto` creates it). Declare `repos` when your clone has no
GitHub remote, or when the tasks work in more than one repo.

```json
"repos": {
  "app": { "path": "~/code/app", "github": "acme/app", "status": "home", "base": "main",
           "conventions": ["CLAUDE.md"] }
}
```

The name of a repo has lower-case letters, digits and `-`. One repo must have the `path` of
`default_repo_dir` (code 2 otherwise): it is the default repo, and its `status` is `home`, never
`guest`.

| Field | Required | Role |
|---|---|---|
| `path` | yes | Local clone: the folder of the pawn and of a pass on one PR. |
| `github` | yes | `<organization>/<repo>` on GitHub: `{github}` of the templates and of `pr_watch`. |
| `status` | yes | `home` (your scope) or `guest` (out of bounds: only the operator puts a task there). |
| `base` | yes | Base branch of the PRs: `{base_branch}` of the templates. |
| `conventions` | no | Files to read before any change, relative to the repo: `{conventions}` of the templates. Default: the `README`. |
| `review` | no | Review profile: `{ "template": "review" }`. `template` is required and names `prompts/<template>.md` (replaceable in `local/prompts/`), with lower-case letters, digits and `-`. The model and the permissions of the review pawns are those of `roles.review` in [`residents.json`](#settings-of-an-agent). The former key `review.harness` exits with code 2: remove it. Without it, the PRs of the repo get no review pawn. The implicit repo `main` has none. |

### `signals`

A signal is due when the collect saw it on `min_days` distinct days of the last `window_days` days,
or when its family has `family_min` fingerprints in this window.

| Field | Default | Rule |
|---|---|---|
| `min_days` | `3` | From 1 to `window_days`. |
| `window_days` | `7` | From 1 to 60. |
| `family_min` | `5` | 2 or more. |
| `resume_days` | `7` | From 1 to 365. Days of pause after which a signal that comes back asks to resume its task. |
| `agents` | `{}` | Thresholds of one author: `{"<resident>": {"min_days": 1}}`. Each field (`min_days`, `window_days`, `family_min`) is optional and falls back to the default above. A key that is not a resident with `notes_signals` exits with code 2, and the message lists the residents that note signals. |
| `families` | `{}` | Rules of a family: `{"<name>": {"min_days": 1, "family_min": 2, "owner": "<resident>", "open": true}}`. A name is not empty and has no space. See below. |

A rule of `families` applies to a signal or a family whose family key is `<name>` or starts with
`<name>:`; the longest matching name wins. Its thresholds (`min_days`, `window_days`,
`family_min`, each optional) win over the thresholds of the agent, which win over the defaults,
field by field. An inconsistent threshold exits with code 2.

| Field of a family rule | Default | Rule |
|---|---|---|
| `min_days`, `window_days`, `family_min` | absent | Same rules as the defaults above. |
| `owner` | absent | A resident with `notes_signals`: the agent of the signals of the family, and of the task created from them. Another value exits with code 2. |
| `open` | `false` | `true`: any agent of the board (a resident, `skipper-<id>` of an existing epic) and the operator may note a signal of the family (`csb signal note … --family <name>:<tool>`); the signal is recorded with the agent `owner`. Requires `owner` (code 2 that cites `signals.families.<name>.owner`). |

Example: tool problems as signals of the family `tool`, noted by every agent, read by one resident.

```json
"signals": { "families": { "tool": { "min_days": 1, "family_min": 2, "owner": "lookout", "open": true } } }
```

### `collect`

| Field | Default | Rule |
|---|---|---|
| `wake_max` | `10` | From 1 to 100. Due signals given to one wake, in the order of `csb signal due`: the strongest first. |
| `agent_model` | `"claude-opus-5-5"` | Model of a collect agent (a source declared with `agent`). No spaces. A collect agent needs a harness whose `bin` takes the options of Claude Code ([COLLECTORS.md](COLLECTORS.md#collect-agent)). |

### `outcome`

| Field | Default | Rule |
|---|---|---|
| `grace_days` | `2` | From 0 to 30. Days after the merge when the signal can still show. |
| `calm_days` | `7` | From 1 to 60. Days without the signal, after the grace, that confirm the effect. |

### `backup`

| Field | Default | Rule |
|---|---|---|
| `command` | absent: no backup | Argument list, run without a shell. `{file}` becomes the absolute path of the dump. Not empty. |
| `timeout_s` | `300` | From 1 to 3600. |

### `jobs`

A job is a command of yours that a schedule starts: a sweep script, a private report. The page and
the agents name a job; they never send a command. Each name maps to an object:

```json
"jobs": { "cleanup": { "argv": ["/home/op/bin/cleanup"], "timeout_s": 600 } }
```

| Field | Default | Rule |
|---|---|---|
| name | — | Lower-case letters, digits and `-`, 64 characters at most. |
| `argv` | required | A non-empty list of texts, started as is: no shell, no variable, no `~`. A text in place of the list exits with code 2 and names the job. |
| `timeout_s` | `600` | From 1 to 3600. The tick stops the job at its timeout and writes `failed` on its schedule. |

A job runs from the root of the board, with the environment of the tick, in its own unit
(`csb-schedule-<id>-…`, or a process in its own group with `"detach": "spawn"`). Its output goes to
`runs/schedule-<id>.log`. `csb check` reports a job whose program is not found as an error.

### Ids and reserved names

A resident id, a routine, a skill name of a resident and a name of `authors` follow one rule: a
lower-case letter first, then lower-case letters, digits and `-`, 64 characters at most. The names
of the engine are reserved: `pawn`, `skipper`, `admiral`, `collector`, `auditor`, `review`,
`board`, `operator`, `cli`, `timer`.

### The output of `pr_watch`

The command runs in the `path` of the repo, without a shell, for 60 seconds at most. It prints a
JSON array, one object per PR, with exactly these fields: `url`, `title`, `state` (`OPEN`, `MERGED`,
`CLOSED`), `draft` (boolean), `branch`, `sha`, `mergeable` (`MERGEABLE`, `CONFLICTING`,
`UNKNOWN`), `merged_at` (text or `null`), `checks` (`NONE`, `PENDING`, `EXPECTED`, `SUCCESS` or a
failure value), `review` (`NONE`, `APPROVED`, `CHANGES_REQUESTED`), and the counts `comments`,
`reviews`, `threads`, `thread_comments`, `open_threads` (unresolved threads). The default command
leaves the comments and the reviews of its own account out of `comments` and `reviews`, so that an
agent that answers a thread does not wake itself; a custom command should do the same. A missing or
unknown field, or a value of another type, rejects the whole output of the repo: the watch
failed. The third failure in a row shows the outage `watch:<repo>` on the page.

## `local/harness.json`

The harness is the command-line agent that csb launches. csb reads it only from `local/harness.json`.
Without this file the page and the CLI work, but a launch exits with code 2. An unknown field exits
with code 2. The file says how the tool is called; `residents.json` says which model and which
permissions each agent takes ([settings of an agent](#settings-of-an-agent)). csb builds each
command itself.

```json
{
  "bin": "claude",
  "args": ["-p"],
  "options": { "session_id": "--session-id", "name": "--name", "worktree": "--worktree" },
  "models": {
    "default": ["--model", "<model>"],
    "strong": ["--model", "<model>", "--effort", "high"]
  },
  "permissions": {
    "default": ["--allowedTools", "Bash({board} *)"],
    "read-only": ["--permission-mode", "default", "--allowedTools", "Read", "Grep", "Glob"]
  },
  "cloud": { "args": ["--cloud"], "link_prefix": "https://claude.ai/code/" }
}
```

| Field | Required | Role |
|---|---|---|
| `bin` | yes | Binary: a name in the `PATH`, or a path (`~/` allowed, a relative path starts at the root). The systemd units have a fixed `PATH` ([systemd units](#systemd-units)): write a full path when the binary is not there. |
| `args` | yes | Arguments of every local launch, right after the binary. `claude -p` stops its sub-agents in the background 20 minutes after the last turn, and their work is lost: the example gives them 35, with `--settings` and `CLAUDE_CODE_PRINT_BG_WAIT_CEILING_MS`. |
| `options` | no | The option that receives each value of csb: `session_id` (a new UUID), `name` (the name of the session, for example `csb #12 pawn`) and `worktree` (the name of the worktree, local pawn only). csb does not pass a value without an option. Without `session_id`, the page shows no command that resumes the session. |
| `models` | no | Named argument lists: an object name → list. An agent that names no model takes `default`. A schedule may name another one for its runs ([Schedules](OPERATING.md#schedules)). Without `default`, such an agent gets no model argument: the harness chooses. |
| `permissions` | yes | Named argument lists of the tools and the permission mode. `default` is required: an agent that names no permissions takes it, except a review. |
| `cloud` | no | The cloud pawns, see below. |
| `login` | no | Login of the harness: `{ "check": [...], "command": [...] }`, two argument lists of `bin`. csb runs `check` (no shell, killed after 30 s): exit code 0 means logged in. The tick runs it after the PR watch, an admiral round and a collect run it first, and a session that ends `failed` with no pass runs it again. A failed check opens the outage of the tool `login`: csb launches no session until a check passes and lifts it, wakes keep their attempts, and a go-ahead holds its pawn until then. csb never runs `command`: the banner of the outage shows it with a Copy button. The example uses `claude auth status` and `claude auth login`. Without it, csb checks no login. |
| `skills_dir` | no | Folder where `csb skills sync` links each assembled skill, and the variable `{skills_dir}`. |
| `memory_dir` | no | The variable `{memory_dir}`: a folder where your skills keep their memory. |
| `sessions_dir` | no | Folder of the scheduled tasks of the desktop app, read for the state of the routines in the page. |

A name of `models` or `permissions` has lower-case letters, digits and `-`. An empty list exits with
code 2. Only the lists of `permissions` and the `args` of an agent take
[variables](#template-variables).

Entry `cloud`:

| Field | Required | Role |
|---|---|---|
| `args` | yes | Arguments between the model and the prompt. |
| `bin` | no | Binary of the cloud. Default: `bin` of the file. |
| `link_prefix` | no | Start of the session link that csb looks for in the log. `https://` only. |
| `disabled_reason` | no | Not empty: the cloud mode is off, and the page shows this reason. |
| `report` | no | Path of a script (a relative path starts at the root). csb runs `<report> <cloud binary> <session>`: it prints the final answer of the cloud session, or the single line `running`. The tick runs it at the reading times of `pawn_report`, without a shell, in a throwaway git folder under `runs/`. Without it, no report of a cloud pawn is read (`csb check` warns). The example names `examples/harness/claude-report.sh`. |

Order of a command:

- Local: `bin`, `args`, the options, the model, the permissions, the `args` of the agent. The prompt
  goes on the standard input. When the last list repeats an option, the harness decides what it does.
- Cloud: the cloud binary, the model of `roles.pawn`, `cloud.args`, then the prompt as the last
  argument. The options, the permissions and the `args` of the agent do not apply.

A file of the former format (entries `harness` and `harness-cloud`) exits with code 2. The message
gives the new place of each key that the file carries, and csb does not change the file.

Without `local/harness.json`, csb launches no agent. The example lists are not a sandbox: read
[Security and cost](../README.md#security-and-cost) before you use them.

### Settings of an agent

A resident of `residents.json` and the roles `pawn`, `skipper` and `review` of its key `roles` take
the same three optional keys:

| Key | Default | Role |
|---|---|---|
| `model` | `default` | Name of a list of `models`. |
| `permissions` | `default` | Name of a list of `permissions`. |
| `args` | `[]` | More arguments, the last ones of the command. |

```json
"roles": {
  "pawn": { "model": "strong" },
  "skipper": { "permissions": "skipper", "args": ["--add-dir", "{epic_dir}"] },
  "review": { "permissions": "read-only" }
}
```

- `roles.pawn` serves the local and the cloud pawns; the cloud takes its model only.
- `roles.review` must name its permissions: a review never takes `default` in place of a missing
  name. Without them, no review starts (code 2). The base registry names `read-only`. The list
  `read-only` of the example allows `Read`, `Grep`, `Glob`, `git` `fetch`, `diff`, `show`, `grep` and
  `log`, and `gh pr view`. Some options of these `git` commands run a program or write a file: it is
  not strictly read-only.
- The base registry gives the skipper the permissions `skipper` and its work folder. A role of
  `local/residents.json` replaces the base role as a whole.
- A name that `local/harness.json` does not declare refuses the launch with code 2, before any lock:
  the message cites the key and the declared names, and a wake stays pending.

## systemd units

`make install` writes `csb.socket`, `csb.service` and the `.service` and `.timer` of the tick, the
admiral, the collect and the backup to `~/.config/systemd/user/`. It overwrites these files at each
run, so change a unit with a drop-in: `systemctl --user edit <unit>`. `make install` and
`make uninstall` leave the drop-ins.

**`PATH`.** Each service of csb sets `PATH=%h/.local/bin:/usr/local/bin:/usr/bin:/bin`. It does not
take the `PATH` of your shell or of `systemctl --user show-environment`. `bin`, `gh`, `git`, the
collectors and the jobs are looked up there, and a launched agent gets the `PATH` of the process
that launched it. To add a folder, edit `csb.service`, `csb-tick.service`, `csb-admiral.service`,
`csb-collect.service` and `csb-backup.service`, each with:

```ini
[Service]
Environment=PATH=%h/.local/bin:%h/my-tools/bin:/usr/local/bin:/usr/bin:/bin
```

**Port.** For another port, run `systemctl --user edit csb.socket`:

```ini
[Socket]
ListenStream=
ListenStream=127.0.0.1:9000
```

Then run `systemctl --user stop csb.service` and `systemctl --user restart csb.socket`. Set `port`
in the config too, for a `csb serve` that you start by hand. `make install` still prints the
address with 8737.

**Hours of the timers.** In the drop-in of a `.timer`, write an empty `OnCalendar=`, then your own.

**One folder.** The units run `csb` without `--root`: they serve only the folder where you built
`csb`. The path of this folder is in the binary.

## Template variables

csb replaces `{name}` in one pass. A value is never read again, and an unknown `{word}` stays as it
is. The variables of the engine, `{skills_dir}` and `{memory_dir}` of the harness, and `vars` of the
config never share a name: a `vars` key with the name of another variable exits with code 2.

Lists of `permissions` in `local/harness.json`, and `args` of an agent in `residents.json`:

| Variable | Value |
|---|---|
| `{board}` | The `csb` command that the agent must use; it adds `--root` when the board is not the folder where `csb` was built. |
| `{root}` | Root folder of the board. |
| `{epic_dir}` | Skipper only: the work folder of the epic, `runs/epics/<id>/`. |
| `{default_repo_dir}` | Skipper only: `default_repo_dir` of the config. |

No other variable works there, and no other list of the file takes one. `{epic_dir}` and
`{default_repo_dir}` work in `roles.skipper.args` and in the permissions that the skipper alone
names. `csb check` refuses another `{word}`, a key of `vars`, `{skills_dir}` and `{memory_dir}`
included.

Templates of `prompts/` (replace one with `local/prompts/<name>.md`):

| Variable | Templates | Value |
|---|---|---|
| `{task}` | `pawn`, `review` | The task, in a `<task>` block marked as data. For a review: the mission of the task, plus the expected result of the epic of a subtask under "Project criteria". |
| `{images}` | `pawn` | The images that the task cites. |
| `{github}` | `pawn`, `review` | `github` of the repo. |
| `{base_branch}` | `pawn`, `review` | `base` of the repo. |
| `{conventions}` | `pawn`, `review` | `conventions` of the repo. |
| `{branch_suffix}` | `pawn` | `-t<id>`: the end of the branch name of the pawn. The PR watch links the PR to its task by it. The only place where the pawn template names the task. |
| `{guest_note}` | `pawn` | The rules of a guest repo, empty for a home repo. |
| `{board}` | `skipper`, `wake`, `wake-events` | The `csb` command of the agent, as in the lists of `permissions`. |
| `{root}`, `{epic_dir}`, `{default_repo_dir}` | `skipper` | As in the lists of `permissions`. |
| `{id}` | `skipper` | Id of the epic. |
| `{skill}` | `skipper` | Path of the skill of the CLI, `.claude/skills/csb/SKILL.md`. In `routine`: the skill of the resident. |
| `{file}` | `pass`, `wake`, `wake-events` | The routine file of the resident. In `backup.command`: the dump. |
| `{uploads}` | `pass`, `wake`, `wake-events`, `skipper` | Folder of the pasted images. |
| `{pr}` | `review` | URL of the PR. |
| `{sha}` | `review` | Head sha of the PR that the review pawn reads. |
| `{source}` | `wake`, `collect` | Name of the collected source. |
| `{signals}` | `wake` | The due signals, one JSON line each, as data. |
| `{n}`, `{total}` | `wake` | Signals given, and due signals in all. In `wake-events`, `{n}`: the number of events. |
| `{events}` | `wake-events` | The wake events delivered by the tick, one JSON line each (kind, date, task id or PR URL), as data. |
| `{author}` | `collect` | `author` of the declaration. |
| `{instructions}` | `collect` | The instruction file of a collect agent. |
| `{known}`, `{known_max}` | `collect` | Signals already noted by the author, and their maximum. |
| `{mode}` | `skipper` | `local` or `cloud`. |
| `{reason}` | `skipper` | Why csb launches the skipper. |
| `{repos}` | `skipper` | One line for each repo of the registry. |
| `{skipper_mode}` | `skipper` | Empty for an automatic epic. For a manual epic, one sentence: the engine launches no pawn for the epic, and the skipper launches the pawn of a subtask only when the operator asks; the board refuses its questions and to-dos on the epic, so it writes its needs in the history of the epic. |
| `{closing}` | `skipper` | Empty outside the closing phase of the epic. During it, one sentence: the operator asked to close the epic, the reason is the note "Closing asked" of its history, and the skipper ends its closing work, then closes the epic or asks to keep it open. The reason never enters the prompt. |
| `{agent}`, `{routine}` | `routine` | Id of the resident, and name of its routine. |

`{skills_dir}` and `{memory_dir}` come from `local/harness.json` and work in the skills, the routines
and the templates, not in the lists of `permissions` or the `args` of an agent.

## Check the configuration

```bash
csb check          # one line per problem, then a summary
csb check --json   # {"errors": [...], "warnings": [...]}, each item {file, key, message}
```

`csb check` runs every reader of the configuration, each one on its own: a problem in one file does
not stop the check of the others. It also works when `config.json` or the registry of the residents is
invalid. It runs no binary, makes no network call, and writes nothing but `out/`: it assembles the
skills and the routines as the lock of a pass does, without the links of `skills_dir`. `make install`
runs it before it copies the binary, and stops on an error.

Units, in this order:

| Unit | What it checks |
|---|---|
| Config | The reader of `config.json` (`wake`, `pr_watch`, `pr_ready`, `open_prs_max` and `pawn_report` included); `default_repo_dir` is a folder; the first element of `backup.command` is in the `PATH` (when the key is present); `open_prs` gives a warning: the key is no longer read. |
| Repos | The registry of the repos; each `path` is a folder; the GitHub slug and the base branch are known. |
| Residents | The registry of the residents (a `wake_on` with an unknown event kind is an error; `wake_after_checks` without `wake_on` is a warning: the flag has no effect; `epics_need_operator` is a warning that cites the file and the resident: the key has no effect); then the config values that need it (`signals.agents`, the `owner` of `signals.families`). |
| Harness | `local/harness.json`; `bin` and `cloud.bin` are found; no argument list is empty; each name of `model` and `permissions` in the registry is declared, and each declared name is used (a warning otherwise, `default` apart); each `{word}` of `permissions` and of the `args` of an agent is a variable that this launch replaces ([template variables](#template-variables)); `skills_dir` and `sessions_dir` are folders; `login.check` and `login.command` are both present; a `cloud` entry without `report` is a warning, a `report` that is not an executable file an error. A file of the former format is an error that gives the new place of each key. |
| Collectors | Each declaration; the script of `argv[0]` exists and is executable; `cwd` is a folder. Skipped when the registry of the residents is invalid. |
| Skills | The assembly of `out/`. Skipped when the registry of the residents is invalid. |
| Private files | Each `local/prompts/<name>.md` has a template `prompts/<name>.md` (a warning otherwise: nothing reads it, for example `local/prompts/investigation.md` since the investigation from the page is gone); each `local/<name>.json` is `config.json`, `harness.json` or `residents.json`. The other entries of `local/` are not checked. |
| Pawn template | The pawn template in use (`local/prompts/pawn.md`, else `prompts/pawn.md`) carries `{branch_suffix}` (else the watch cannot link the PRs of its pawns) and `outcome:` (else their reports have no outcome): a warning each. The wake template in use (`prompts/wake-events.md`) names `scheduled` and `unblock-asked`: a warning each. |
| Schedules | Each enabled schedule of the board names a target that still exists (a resident, an open epic, a declared source, a job): a warning otherwise. The model that it names is declared in `models`: an error otherwise. The database is read, never written. The program of each job of `jobs` is found: an error otherwise. |
| Routines | With `sessions_dir`: each routine of a resident is scheduled: an enabled schedule of the board, a scheduled task of the harness whose cron expression parses, a collect that wakes it, or a non-empty `wake_on`. A resident with both an enabled schedule of the board and an enabled scheduled task of the harness gets a warning: it would pass twice. |

Levels:

- `error`: a value that makes a command exit with code 2, or that makes csb skip something you
  declared. A reader stops at its first error: fix it and run the check again.
- `warning`: a fact you may want: no `local/harness.json` yet, a folder of the harness that is
  missing, a file of `local/` that nothing reads, a routine without a schedule, a unit skipped.

Text line: `error|warning<TAB><file><TAB><key><TAB><message>`, then `check: ok` or
`check: <n> errors, <m> warnings`. The `PATH` is the one of your shell: the systemd service may have
another one. Exit code: 2 with at least one error, else 0. Warnings never change the code.

## Options of `csb serve`

| Option | Default | Role |
|---|---|---|
| `--port` | `port` of the config | Port when systemd gives no socket. `0` takes a free port and prints it. |
| `--idle-minutes` | `10` | The server stops after this number of minutes without a request. `0`: never. |

## Environment variables

| Variable | Role |
|---|---|
| `CSB_ROOT` | Root of the board, like `--root`. Default: the folder where `csb` was built. |
| `CSB_AGENT` | Author of the writes, like `--author`; without both, `cli`. csb sets it for each agent it launches; with it set, a typed `--author` names the same agent (code 2 otherwise). |
| `CSB_SESSION` | Session of the agent that calls `csb`. csb sets it for each agent it launches. |
| `CLAUDE_CODE_HOST_SESSION_ID`, `CLAUDE_CODE_SESSION_ID` | Session of the calling agent when `CSB_SESSION` is absent. |
| `HOME` | Expands `~/` in the paths of the config and of the harness. |
| `PATH` | Where csb looks for `bin`, `git`, `gh`, `systemd-run` and the collectors named without `/`. |
| `LISTEN_FDS`, `LISTEN_PID` | Socket given by systemd to `csb serve`. |
| `SERVICE_RESULT` | Result of an agent unit (`success`, `oom-kill`, `signal`…), given by systemd to the stop hook `csb agent-end`. |
| `CLAUDE_CONFIG_DIR` | Read by `examples/harness/claude-report.sh` only: the folder of Claude Code, `~/.claude` by default. |
| `GIT_TERMINAL_PROMPT` | csb sets it to `0` when it runs `git`: git never asks for a password. |
