# 🧠 Crew Signal Board

**A self-hosted crew of AI agents that finds its own work and ships it as pull requests.**

![Rust](https://img.shields.io/badge/Rust-single_binary-b7410e)
![SQLite](https://img.shields.io/badge/SQLite-local_first-0f80cc)
![Claude Code](https://img.shields.io/badge/agents-Claude_Code-d97757)
![License: MIT](https://img.shields.io/badge/license-MIT-2ea44f)

Most agent tools wait for your prompt. Crew Signal Board (`csb`) is an **agent orchestrator** that
starts one step earlier: it watches the sources you plug in (errors, flaky tests, slow queries,
TODOs), remembers which problems come back, and sends coding agents to fix the ones that matter
most. You review the pull requests and keep the decisions.

At its center is **one shared memory for humans and agents**. Agents work best with a command line,
people work best with something they can see: csb gives each side its own way into the same board.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/board-dark.png">
  <img alt="The view Tasks: decisions to make, actions to do, epics, open tasks with their PRs, strongest signals" src="docs/images/board.png">
</picture>

*Invented data. The page is served on `127.0.0.1` by the same binary as the CLI.*

## One memory, two ways in

| | 🤖 Agents | 🧑‍💻 You |
|---|---|---|
| **Way in** | The `csb` command, with text or JSON output | A local web page |
| **Read** | Due signals, past refusals, your answers and notes | Decisions to make, open pull requests, results |
| **Write** | Signals, context, tasks, questions, to-dos | Answers, go-aheads, refusals with a reason, notes |

Both sides write to the same SQLite file. Your refusal of today is what an agent reads before it
proposes the same idea tomorrow, and no session starts from zero.

Even an agent in the cloud, without access to your machine, leaves its trace. Each pawn must end
with a conclusion that csb reads and stores with the task:

```text
outcome: replan
reason: incomplete instructions, the mission does not say which export format to keep
```

The outcome is `pr`, `blocked`, `replan` or `drop`. Without a pull request, the task goes
back to `proposed` with the reason in its history.

## Why it is different

- 📡 **Signal-driven.** Small scripts turn any source into signals; two ship with csb (TODO comments
  and failed CI runs). A problem becomes work when it comes back often enough, not when somebody
  remembers to write a ticket.
- 👑 **Multi-agent, with roles.** Permanent agents watch and explain, a captain picks the most impact
  for the least cost, and each pawn takes one task to one pull request.
- 🧑‍💻 **Human in the loop.** Agents ask you short questions with proposed answers. An optional limit on
  open pull requests keeps the crew at your review pace.
- 🔁 **Closed loop.** After a merge, csb checks that the signal stopped. If it did not, the problem goes
  back to the queue.
- 🏠 **Self-hosted and light.** The board is one Rust binary and one SQLite file on your machine,
  without a CDN or telemetry. Agents run locally or as Claude Code cloud sessions.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/loop-dark.svg">
  <img alt="Signals, then residents, then the captain, then pawns, then you; after the merge, the proof goes back to the signals" src="docs/images/loop.svg">
</picture>

**What it is not.** csb is not a coding agent: it launches and coordinates one (Claude Code in the
examples, through a harness file that you can change). It is not a personal assistant in your chat
apps, like OpenClaw: its only goal is pull requests worth a review.

**Who it is for**: one developer who works on GitHub repositories with a command-line agent (the
example is Claude Code) and accepts that agents run with their own accounts. Read
[Security and cost](#security-and-cost) before you install.

**Status**: early (version 0.1.0). The full install needs Linux with systemd user units. macOS is
not supported for the full install. Windows is not supported.

## A closer look

**Every open pull request has a next step**: merge it, unblock it, read it, or leave it to the crew.
A blocked one says why, and one click asks an agent to work on it. A waiting one shows the checks or
the agent that it waits for. "Ready for review" takes a draft out of draft on GitHub, in two clicks.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/prs-dark.png">
  <img alt="The view PRs, one line per PR: ready to merge, blocked with the reasons, drafts to read, then the waiting ones with the agent expected" src="docs/images/prs.png">
</picture>

**You see that the crew works**: the last pass of each agent, and what the board gained today and
this week.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/agents-dark.png">
  <img alt="The view Agents: metric cards, with the PRs merged by day and by week, then the last pass of each agent" src="docs/images/agents.png">
</picture>

**Every signal has a memory**: the days it was seen, its strength, and what the agents learned.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/signals-dark.png">
  <img alt="The Signals tab of the view Agents: strength, days seen and the note of an agent for each signal" src="docs/images/signals.png">
</picture>

**Every task has its proof**: the facts, the expected result, the limits, and the verdict of a review
agent on the pull request.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/task-dark.png">
  <img alt="A task: facts, expected result, limits, and the verdict of the review" src="docs/images/task.png">
</picture>

**How it works**: when a signal comes back often enough, csb wakes a **resident**, a permanent agent
with a skill. The resident writes what it knows about the signal. The **arbiter** of the crew (the
captain) reads the due signals of every resident, creates a task for the best ones and launches
their **pawns** while a PR slot is free: a pawn is an agent that works on one task and opens a PR.
Other residents follow the PRs and unblock them, and a review pawn tells whether each PR does what
its task asks. A **skipper** drives an epic (a project of several PRs), and the **admiral**, plain
code, launches the skippers and the pawns of the epics. The
[glossary](docs/CONFIGURATION.md#glossary) defines each word.

## Requirements

- Linux. The install (`make install`) needs a systemd user session (`systemctl --user`).
- A Rust toolchain with `cargo`, version 1.85 or newer (the locked dependencies need it), and a C
  compiler (SQLite is built in).
- `git` and `make`.
- `gh`, logged in (`gh auth login`): the PR watch, "Ready for review", the review pawns and the collector `ci-failures`.
- For the agents: a command-line agent. The example harness is Claude Code (the `claude` command,
  logged in). Cloud pawns also need access to Claude Code cloud sessions and the Claude GitHub app
  on the repository.
- `jq`: the script that reads the report of a cloud pawn (`examples/harness/claude-report.sh`).
- Only for the tests (`make check`): Node.js 22.13 or newer and Firefox.

## Quick start: try it with the agents off

This runs the board in the foreground from the clone. It installs nothing outside the clone and
launches no agent.

```bash
git clone https://github.com/gogaz/crew-signal-board.git
cd crew-signal-board
make build
./target/release/csb init
mv local/harness.json local/harness.json.off    # no harness file: csb can launch no agent
```

`csb init` creates the database `board.db` and copies the starter crew `examples/starter/` into
`local/`, your private folder (git ignores it). It never replaces a file of `local/`: when `local/`
exists, it copies nothing. You get:

| File | Content |
|---|---|
| `local/config.json` | The folder of your default repo. |
| `local/harness.json` | How to launch an agent (Claude Code). The command above puts it aside. |
| `local/residents.json` | One template resident, `watcher`, added to the four base residents. |
| `local/skills/watcher/SKILL.md` | The skill of `watcher`. |
| `local/collectors/` | Two sources: `todo-comments` and `ci-failures`. |

Edit `local/config.json` and set `default_repo_dir` to a local clone of your repo:

```json
{
  "default_repo_dir": "~/code/my-app"
}
```

The clone needs an `origin` remote on GitHub and an `origin/HEAD` (`git remote set-head origin
--auto` creates it). Then:

```bash
./target/release/csb check                      # warns that local/harness.json is missing: expected
./target/release/csb collect todo-comments      # one signal per file with a TODO or a FIXME
./target/release/csb add --fingerprint demo:first --title "Try the board" \
  --agent watcher --complexity easy             # a task in the state "proposed"
./target/release/csb serve --idle-minutes 0     # prints http://127.0.0.1:8737/ ; Ctrl+C to stop
```

Open the page. A go-ahead (✅ Ready) on the task then says that no pawn started: the task stays
ready. To turn the agents on, read the next section, rename `local/harness.json.off` back to
`local/harness.json`, adapt it, and run `csb check` again.

## Security and cost

An agent of the board is a program that acts for you, on text that other people can write.

- **Your accounts and your settings.** Each agent runs as your user, with your environment, your
  `gh` and agent logins, and your Claude settings (permission mode, allow rules, MCP servers,
  hooks). In the example, only the permissions of the reviews set `--permission-mode`. A permissive default
  mode of yours therefore applies to the pawns, the passes and the skipper.
- **The example allowlist is not a sandbox.** `Bash({board} *)` allows every `csb` command,
  including the internal commands `agent-run` and `schedule-exec`, which run any program described
  in a file. Text options of `csb` also read a file with `@<path>`. The permissions of the reviews allow `git`
  commands whose options can run a program or write a file (for example `git grep -O`,
  `git fetch --upload-pack`, `git diff --output`): it is not strictly read-only.
- **Agents read text from others.** A PR, an issue, a CI workflow name, a TODO comment or a signal
  can try to trick an agent. Be careful with repositories and contributions from strangers.
- **The go-ahead is real.** ✅ Ready on a proposed task, and ➕ on a signal, start a cloud pawn
  (`claude --cloud`) that opens a draft PR on GitHub. The allowlists of the local agents do not
  bound it.
- **Paid usage.** Pawns, passes, skippers, review pawns, collect agents, wakes and schedules use
  your paid plan or API credit. `open_prs_max`, `wake` and `review.max_running` of the
  [configuration](docs/CONFIGURATION.md) limit some of it. csb does not measure the cost.
- **One user per machine.** The page listens on `127.0.0.1` only, but any local user can reach the
  port and read the token in the page, and then act as you. Do not run csb on a shared machine.
- **Local data.** `board.db` is created readable by you only. The prompts and logs in `runs/`
  follow your umask.

**Keep the agents off**: without `local/harness.json`, each launch of an agent fails. Cloud pawns
only: set `disabled_reason` in the `cloud` entry. After an install, the timers of the tick,
of the admiral and of the collect stay disabled until you enable them. A schedule of the board
fires from the tick, or when you run it by hand. A `jobs` or `backup.command` of your config is your own program: it does not
depend on the harness.

The checks of the page against other web sites are in
[ARCHITECTURE.md, Security](docs/ARCHITECTURE.md#security).

## Install

After the quick start:

```bash
./target/release/csb check
make install
```

`csb check` reads every file of the configuration and prints one line per problem, with the file,
the key and what to change ([Check the configuration](docs/CONFIGURATION.md#check-the-configuration)).
Run it after each edit of `local/`. `make install`:

- stops at once, before it writes anything, when `systemctl --user` does not answer;
- runs `csb check` and stops on an error;
- copies `csb` to `~/.local/bin` (put it in your `PATH`);
- runs `csb skills sync`: it assembles the skills in `out/` and, with a harness file, links them
  into `skills_dir` (`~/.claude/skills` in the example). Every session of your agent then sees
  these skills (`captain`, `contract`, `skipper`, `watcher` and the others);
- installs the systemd user units in `~/.config/systemd/user/` and enables the socket `csb.socket`.
  The timers of the admiral, of the collect and of the tick stay disabled. The hourly backup is
  enabled only when `backup.command` is set.

**Keep the clone where it is.** The binary holds the path of the folder where you built it, and
reads its database, its config and its `local/` there. To move it: run `make uninstall`, move the
folder, run `make install`, then enable your timers again.

The units run with a fixed `PATH` (`~/.local/bin:/usr/local/bin:/usr/bin:/bin`). If `claude`, `gh`
or a program of yours is elsewhere, see
[systemd units](docs/CONFIGURATION.md#systemd-units).

To update: `git pull`, then `make install`. `make uninstall` removes the units, the binary and the
skill links that point into the `out/` of this clone. It never removes the database or `local/`.

Open **`http://127.0.0.1:8737/`** and bookmark it. Nothing to start: systemd holds the port and
starts `csb serve` at the first visit. The server stops by itself after 10 minutes without an open
page.

## Tutorial: your first signal

With the install done and the harness file in place:

1. Collect the TODO comments of your repo:

   ```bash
   csb collect todo-comments
   ```

   The collector runs `git grep` in `default_repo_dir` and writes one signal per file that has a
   `TODO` or a `FIXME`. The report gives the counts: seen, new, due. On the first day, no signal is
   due: csb wakes no agent.

2. See the signals: `csb signal list --all`, or the "Signals" tab of the view "Agents", then "Show all". A
   signal is "weak" until the collect sees it on 3 days out of 7 (key `signals` of the config).

3. Make a task from a signal: ➕ on its row. Your click is the go-ahead: the task appears in the
   view "Tasks", in the state "ready", with the agent `watcher`, the days seen in its facts and the
   investigation mark, and its cloud pawn starts at once: an agent that opens a PR; it spends
   tokens. ⛵ on the row makes an epic instead, for a problem of several PRs.

4. Let the crew work. Enable the collect timer:

   ```bash
   systemctl --user enable --now csb-collect.timer
   ```

   It runs `csb collect --all` Monday to Friday at 08:00. On the third day, a TODO that is still
   there is due, and the collect wakes `watcher`: a local agent session that reads the due
   signals and writes what it knows about each one. It creates no task: the arbiter (the captain)
   reads the due signals of every resident, creates the task of the best ones, launches their
   pawns while a PR slot is free (`open_prs_max`, `csb slots`), and declines the rest. A declined
   signal comes back only if it goes on, with a lower strength. The passes show in the activity
   feed (view "Agents"). The source `ci-failures` works the same way with the failed workflows of your base branch
   (`gh run list`).

From here, change the crew to fit your project: [write your own residents](docs/RESIDENTS.md).

## Philosophy

These ideas guide the design. They are not the only ones, but a change that goes against them
needs a reason.

- **The goal is pull requests to review.** A signal, a proposed task and even an approved task are
  not work done. For the operator, a task exists when it has an open PR.
- **The residents hold the direction.** Each resident has objectives. It proposes tasks from them
  and judges which ones matter most. Its ultimate goal is to have nothing left to do: every problem
  solved.
- **Pareto first.** That goal is out of reach, so the crew does the best "most impact, least cost"
  work first. Impact is the strength of a signal. Cost is a judgment of an agent: the engine has no
  measure of it.
- **Signals are the memory of the residents.** A signal tells a resident how much a problem
  matters, pass after pass. An idea that is not taken now goes back to this memory. It is not kept
  as an open task.
- **A short queue.** Dozens of open tasks brought by agents help nobody: they age, and they hide
  the better ones. The board needs enough ready work to avoid a shortage, and no more.
- **The capacity grows.** The crew should handle more work over time. A limit tied to the pace of
  one week is wrong the next week.
- **The operator does not read everything.** The operator trusts an arbiter to draw the tasks from
  the due signals, alone gives the go-ahead to a proposed task, and keeps the right to step in.
- **Little configuration.** Prefer a fixed rule of the engine to a new key: each key is code to
  parse, check and document.

## Guides

| Guide | Content |
|---|---|
| [docs/RESIDENTS.md](docs/RESIDENTS.md) | Write your own residents: the registry, replace a base skill, add a resident or a collector, schedule a pass. |
| [docs/CONFIGURATION.md](docs/CONFIGURATION.md) | Glossary, every file of `local/`, every key of `config.json` and `local/harness.json`, the template variables, the systemd units. |
| [docs/COLLECTORS.md](docs/COLLECTORS.md) | The contract of a collector and its declaration. |
| [docs/PAGE.md](docs/PAGE.md) | The web page: views, tabs, buttons, modals, notifications. |
| [docs/OPERATING.md](docs/OPERATING.md) | Epics, tick, schedules, review of a PR, collect, results, backup, repos, private folder, files. |
| [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) | Modules, database, HTTP API, security, agent launch. |
| [.claude/skills/csb/SKILL.md](.claude/skills/csb/SKILL.md) | The `csb` command as the agents see it (`csb --help` too). |

`examples/` holds the starter crew, the harness examples and a
[catalogue of the config keys](examples/README.md).

## Troubleshooting

```bash
csb check
systemctl --user status csb.socket csb.service
journalctl --user -u csb -n 50
```

The prompts and logs of the agents are in `runs/`.

## Under the hood

- **Rust, seven direct dependencies.** HTTP server, CLI, scheduler and launcher in one binary,
  without an async runtime. Alpine.js for the page, without a build step.
- **Untrusted text stays data.** Task text is escaped in the page and kept in tagged blocks
  in the prompts. Processes start from argument lists, never from a shell. The API checks `Host`,
  `Origin` and a token.
- **Specified and tested.** The behavior is written in [39 specs](openspec/specs/), and more than 660
  tests run with fake agents, plus a real page in headless Firefox.
- **Built with agents.** Coding agents write the code, under the rules of [CLAUDE.md](CLAUDE.md).

## Development

Agents code the project: see [CLAUDE.md](CLAUDE.md), [CONTRIBUTING.md](CONTRIBUTING.md) and
`docs/`. `make check` runs all the checks: format, Clippy, the Rust tests and a headless Firefox
test (it needs `node` and `firefox`).

## License

MIT. See [LICENSE](LICENSE). Third-party material: [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
