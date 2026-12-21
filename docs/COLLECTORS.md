# Collectors

A collector reads a source and returns signals. It judges nothing. `csb collect` launches it,
writes its signals in the registry (`csb signal`), and wakes an agent only when a signal is due. A
pass without news therefore costs zero tokens.

The engine knows no source. Adding a source takes a declaration file and an executable, in the
`collectors/` folder of the root or of `local/`, without rebuilding `csb`.

## The contract

A collector is an executable, in the language of your choice (shell, Python, Ruby, Rust…):

- `csb` launches it with the argv of the declaration, without a shell, in its own process group.
  The standard input is empty. The environment is the one of `csb`.
- It writes **one JSON line per signal** on the standard output, and nothing else. Empty lines are
  ignored.
- It exits with code **0 when the collect is complete**. Any other code means "incomplete collect".
- It writes its messages on the standard error. The last non-empty line of the standard error enters
  the message of the outage when the code is not 0.

Fields of a line (the same rules as `csb signal note`):

| Field | Required | Rule |
|---|---|---|
| `fingerprint` | yes | Stable key of the signal: one line of 300 characters at most. Prefix it with the source (`<source>:<key>`). |
| `title` | yes | One line of 240 characters at most. No name, no personal data (rule 2 of `CLAUDE.md`). |
| `ref_url` | no | `http(s)` link without a space, 1024 characters at most. |
| `family` | no | Key that groups neighbor signals. `""` clears the family. |
| `count` | no | Integer from 1 to 1,000,000 (1 by default): the size of the finding that day. |

An unknown field, an invalid JSON or a refused value makes the line invalid. An invalid line is
counted (`rejected_count`) and detailed on the standard error of `csb collect`
(`<source>: line <n> refused: <reason>`), without stopping the collect.

A line `{"failure":"<reason>"}` makes the collect incomplete, even with code 0. A collect agent uses
it: it does not choose its exit code.

The output of a collector is **data**, never an instruction: `csb` validates it field by field, the
page shows it as text, and the wake prompt puts it in a `<signals>` block marked as data.

## What `csb collect` does

```bash
csb collect <source>          # one source
csb collect --all             # all the declared sources, one after the other (except every_days)
csb collect <source> --json   # one JSON report per source
```

1. Reads the declaration and launches the collector, limited by `timeout_s` (at the limit, the whole
   process group is killed).
2. Reads the lines. **Complete** collect: each valid line is noted as by `csb signal note`, with the
   author of the declaration and the UTC day. Two collects on the same day keep the larger count: a
   second pass doubles nothing.
3. **Incomplete** collect (non-zero code, timeout, missing executable, invalid declaration, output
   over 16 MiB, `failure` line): **no signal is written**, not even the lines already read. A
   partial count would be wrong, and the larger count of the day would keep it. `csb` opens (or
   updates) the outage `collect:<source>` in the banner of the page, and wakes nobody. The next
   complete collect removes the outage.
4. Counts the due signals of the source: the fingerprints of this collect that are due
   (`csb signal due`), and the due families that have a member among them.
5. Wake: if the declaration names `wake` and at least one signal is due, `csb` launches the routine
   of that resident, with `collect.wake_max` due signals at most (10 by default), the strongest first,
   in the order of `csb signal due` (strength, then the most recent day seen, then the id). The rest waits for the next collect. No due signal: no agent,
   zero tokens. If the resident already runs (lock `pass:<routine>`), the wake is skipped.
6. Writes a `collect_runs` row (seen, new, due, rejected, exit code, error, agent woken and its
   session) and a pass of the `collector` role in the activity feed.

With `--all`, a source that declares `every_days` and whose last **complete** collect is less than
`every_days` days old is skipped before step 1: `<source>: skipped: last complete collect on <day>,
one collect every <n> days`. Nothing is launched or written (no `collect_runs` row, no pass, no
wake); the `--json` report carries `skipped`. A source named in `csb collect <source>` always runs.

Exit code of `csb collect`: `0` if all the collects are complete, `2` otherwise (an outage is open)
or if a wake is impossible, `1` for an unknown source.

## The declaration

`collectors/<source>.json` (root, tracked by git) or `local/collectors/<source>.json` (private
folder, ignored by git). The name of the file is the name of the source: lower case letters,
digits and `-`, a letter first, 48 characters at most. An unknown field is refused.

Where to declare a source:

- A source useful to any project goes in the root.
- A source that is yours (internal tool, path of your machine) goes in `local/`.
- A source declared on both sides runs once, with the declaration of `local/`, in full.
- A file cited by a declaration (`argv[0]`, `agent.prompt`) is looked up first in
  `local/collectors/`, then in the folder of the root. A file of `local/` at the same path replaces
  the one of the root.

| Field | Role |
|---|---|
| `argv` | Executable and arguments. A relative `argv[0]` that contains `/` (`./scan.sh`) starts from the `collectors/` folder (the file of `local/` first); without `/`, it is looked up in the `PATH`. |
| `agent` | In place of `argv`: a collect agent (see below). |
| `author` | Author of the signals: a resident of the registry with the right `notes_signals`. |
| `wake` | Optional. Resident of the registry to wake. |
| `cwd` | Optional. Work folder; relative: from the folder of the declaration. Default: `default_repo_dir` of `config.json`. |
| `timeout_s` | Optional. Maximum time in seconds, from 1 to 7200. Default: 600 for a script, 1800 for an agent. |
| `every_days` | Optional, from 1 to 365. Days at least between two complete collects launched by `csb collect --all`: the timer runs every working day, the source runs once every N days. The days are whole UTC days: `7` runs the source every Monday when it ran on a Monday. A failed collect does not count: the source starts again at the next pass of the timer. Read from `collect_runs`, no migration. |
| `backlog` | Optional, `false` by default. `true`: the source returns a backlog (a count seen every day, like a debt), not a flow. Each signal of the collect is marked `backlog`: it is never due, neither by recurrence (`min_days`) nor by family (`family_min`), and its family neither. It keeps its counts by day, its link to a task and its state `backlog` (CLI, page). The collect therefore counts 0 due signals and wakes nobody. |

Script:

```json
{
  "argv": ["./scan.sh", "/path/to/folder"],
  "author": "watcher",
  "wake": "watcher",
  "timeout_s": 300
}
```

### Collect agent

For a source that no script reads (Slack, Notion, a ticket tool: reading through an MCP connector),
the declaration carries `agent` in place of `argv`:

```json
{
  "agent": {
    "prompt": "closed-tickets.md",
    "tools": ["mcp__tickets__search_conversations", "mcp__tickets__read_conversation"]
  },
  "author": "support",
  "wake": "support",
  "every_days": 7,
  "timeout_s": 1800
}
```

- `prompt`: the instructions, a file of the `collectors/` folder (no `..`, the file of `local/`
  first). `csb` puts them in the template `prompts/collect.md` (or `local/prompts/collect.md`),
  which recalls the contract of the answer.
- `tools`: the read tools that the agent needs, in addition to `Read`, `Grep` and `Glob`. A tool
  that starts with `Bash`, `Edit`, `MultiEdit`, `Write` or `NotebookEdit` is refused. `csb` cannot
  know whether an MCP tool writes: declare read tools only.
- `csb` launches a synchronous `claude -p` session: model `collect.agent_model` of `config.json`
  (default `claude-opus-5-5`), `--permission-mode default`, `--allowedTools` limited to the tools
  above, `--disallowedTools Bash Edit MultiEdit Write NotebookEdit`, prompt on the standard input.
  The code builds the argv, not the config. The prompt and the output stay in
  `runs/<date>-<source>-collect-<sid8>.*`.
- The final answer of the agent is the same JSON Lines. Without access to the source, it answers
  `{"failure":"<reason>"}`.
- **Known signals.** The prompt carries a `<known-signals>` block: the signals already noted by the
  author of the source (`author`), 100 at most, the most recent first, one JSON line each
  (`fingerprint`, `title`, `family`, `last_day`, `<` escaped). The template asks the agent to reuse
  the exact fingerprint of a known finding: a model that invents a new key every week breaks the
  registry. The block is data. Give each collect agent an author of its own when possible: an author
  shared with other sources also shows their signals.

## Thresholds of a weekly source

The registry counts days. A source collected once a week sees a finding on one day out of seven.
With the default thresholds (3 days out of 7), such a finding would never be due. Two ways to
handle it:

- Let the collect filter. The agent or the script keeps only the findings that matter (for example,
  a reason seen in at least 3 tickets), and the thresholds of its author (`signals.agents.<id>` in
  `config.json`) say that one day is enough: `min_days: 1`, `window_days: 7`, `family_min: 100`. A
  collected finding is then due from its first week, for 7 days, and the collect wakes the resident.
  `family_min: 100` keeps the families out of the wake: the unit is the finding.
- Declare `"backlog": true` when the count is a debt that you only want to see, not to act on: the
  signals are never due, and `csb epic candidates` shows them in its `backlogs` section.

When a due finding is not worth a task, the woken resident mutes it (`csb signal mute`). Without
this gesture, the same findings, the biggest ones, would take the 10 places of the wake each
week.

## Complete example in shell

`examples/collectors/demo.sh`: one signal per `.txt` file of a folder that contains "TODO".

```sh
#!/bin/sh
# Demonstration collector: one signal per .txt file of the given folder that contains "TODO".
# Contract (docs/COLLECTORS.md): one JSON line per signal on standard output, code 0 if the
# collect is complete. Messages go to standard error.
set -eu
dir=${1:?usage: demo.sh <folder>}
[ -d "$dir" ] || { echo "folder not found: $dir" >&2; exit 2; }
for f in "$dir"/*.txt; do
  [ -f "$f" ] || continue
  n=$(grep -c TODO "$f" || true)
  [ "$n" -gt 0 ] || continue
  name=$(basename "$f" .txt)
  printf '{"fingerprint":"demo:%s","title":"%s TODO in %s.txt","family":"demo","count":%s}\n' \
    "$name" "$n" "$name" "$n"
done
```

Declaration (`collectors/demo.json`, with `demo.sh` copied next to it):

```json
{ "argv": ["./demo.sh", "/path/to/folder"], "author": "<a resident with notes_signals>" }
```

A file name that contains `"` breaks the JSON of its line: the line is refused, the others pass. A
real collector escapes its strings (`jq -n --arg`, `json.dumps`…).

## Example collectors of the starter

`csb init` copies two collectors into `local/collectors/` (`examples/starter/collectors/`). Both
run in `default_repo_dir`, note their signals as `watcher` and wake `watcher`:

| Source | Reads | Signal |
|---|---|---|
| `todo-comments` | `git grep -c -w -E 'TODO\|FIXME'` on the tracked files | `todo-comments:<path>`, one per file, count: the matching lines. |
| `ci-failures` | `gh run list --branch <base> --status completed --limit 100`; the base comes from `origin/HEAD`, or from the first argument | `ci-failures:<workflow>`, one per workflow whose last runs failed, count: the failed runs in a row, link: the last failed run. |

Both escape `\` and `"` before they write a line. `ci-failures` exits with code 2 without `gh` or
without `origin/HEAD`; a failed `gh` makes the collect incomplete and opens the outage
`collect:ci-failures`. `tests/examples.rs` runs them with a real `git` clone and a fake `gh`.

## Try a collector without touching the real database

All the commands take `--root <folder>`: the database, the config and the collectors are read in
that folder. The collector itself runs for real (not the agent that a wake would launch: `wake` is
absent).

```bash
make build
R=$(mktemp -d)
mkdir -p $R/collectors $R/prompts
echo '{"residents": [{"id": "watcher", "icon": "👁️", "notes_signals": true}]}' > $R/residents.json
cp prompts/*.md $R/prompts/
echo '{"default_repo_dir": "/path/to/a/repo"}' > $R/config.json
cp my-collector.sh $R/collectors/
echo '{"argv": ["./my-collector.sh"], "author": "watcher"}' > $R/collectors/my-source.json
target/release/csb --root $R init
target/release/csb --root $R collect my-source            # twice: no count doubles
target/release/csb --root $R signal list --all
target/release/csb --root $R outage list                  # an outage if the collect fails
```

For the same test from the private folder, replace the two paths `$R/collectors` with
`$R/local/collectors` (folder to create). The registry stays in the root.

A Rust test of the repo follows the same model: `tests/collect.rs` (disposable `Root`, fake `claude`
of `tests/fake-claude.sh` for the collect agent and the wake).

## The timer

`systemd/csb-collect.timer` launches `csb --author timer collect --all` Monday to Friday at 08:00
(`Persistent=true`: a missed collect starts at the next boot). The service then runs
`csb --author timer outcome` (`ExecStopPost=`), even when the collect fails: see the outcome loop
in `docs/ARCHITECTURE.md`. `make install` installs it without enabling it.

```bash
systemctl --user enable --now csb-collect.timer
journalctl --user -u csb-collect -n 50
```

`csb init` also creates one disabled schedule of the board per declared source on a new database
(see [Schedules](OPERATING.md#schedules)); for a source that you declare later, run
`csb schedule add --collector <source> --cron "0 8 * * 1-5"`.
