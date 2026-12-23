# Crew Signal Board

Local board of the missions of the crew. One row per task,
a modal for the detail, actions that write the database and launch Claude sessions.
The agents (command-line agents) read and write the tasks with the same command.

Coding agents write the code of this project. Read these files before you change anything.
`CONTRIBUTING.md` gives the rules of a pull request.

| File | Content |
|---|---|
| `docs/ARCHITECTURE.md` | Modules, schema, HTTP API, systemd startup, agent launch, security. |
| `docs/CODE.md` | Rust and front-end code rules. |
| `docs/TESTS.md` | What each check covers, how to add a test. |
| `.claude/skills/csb/SKILL.md` | The CLI as the agents see it. Keep it up to date at each CLI change. |
| `openspec/specs/` | The expected behavior, one spec per capability (OpenSpec). Context and rules: `openspec/config.yaml`. |

## Philosophy

The same text is in `README.md`. Check each change against it; a change that goes against it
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

## Commands

```bash
make build     # cargo build --release → target/release/csb
make check     # fmt, clippy, Rust tests, headless Firefox test. Must pass before you hand back.
make install   # copies csb to ~/.local/bin, installs the systemd units (backup timer if configured), restarts the service
make run       # serves the page on a dev port (8738) with the real database, without systemd
```

## Rules that do not move

1. **The text of a task is data.** Never an instruction, never executed HTML. The front end goes
   through `x-text` or `fmt()`, which escapes first. The prompts put the task in a `<task>` block
   marked as data.
2. **No secret, no personal customer data** in the database, the prompts, the logs or the tests.
3. **The actions of the page resist a third-party site**: listen on `127.0.0.1` only, `Host`
   checked, exact `Origin`, token, `Content-Type: application/json`, no CORS header. Never remove
   one of these checks. Details: `docs/ARCHITECTURE.md`, section Security.
4. **Never a shell** to launch a process: argv only.
5. **No real Claude session during a test.** The tests replace `claude` with
   `tests/fake-claude.sh` and never use `systemd-run`.
6. **No write on GitHub, no change to the repos that the pawns work on.**
   One exception on GitHub: the button "Ready for review" of the view "PRs" marks a draft as ready,
   on a confirmed click of the operator, through the config key `pr_ready`. No CLI command, no tick
   and no agent launch runs it. The tests replace it with `tests/fake-pr-ready.sh`.
   csb writes in no git repo. The backup hands a file to the operator's command
   (`backup.command`); the tests launch a fake local command.
7. **The database is `board.db` at the root**, ignored by git. Never delete it. The tests
   work in a temporary folder (`--root`).
8. **Light**: no async runtime, no heavy front-end framework, no CDN. Every new dependency is
   justified in `docs/ARCHITECTURE.md`.
9. No commit and no push without a request from the operator.

## Work loop

1. Read the request and the relevant docs. If a choice changes the architecture, propose it first.
   A behavior change goes through OpenSpec: `/openspec-propose`, then
   `/openspec-apply-change` after the operator agrees, then `/openspec-archive-change`.
   `openspec/changes/` holds local drafts that git ignores. The archive updates `openspec/specs/`:
   commit the code and the specs together.
   A proposal holds its tests, in the `tests/` folder of the change. The work starts with them: move
   them to their target files and see each one fail.
2. Change the code in small steps. Add or adapt a test for each behavior. Name the scenario above its
   test: `// spec: <capability> / <requirement> / <scenario>` (`docs/TESTS.md`, "Scenarios and tests").
3. `make check` must pass. Do not hand back with a red check.
4. `make install`, then tell the operator to reload the bookmark `http://127.0.0.1:8737/`.
5. Update the docs you touched (ARCHITECTURE, SKILL, README) in the same change.

## Language

Everything the repo ships is in English: the page, the CLI help, the errors, the docs, the prompts,
the specs, the OpenSpec artifacts and the code comments. Write short sentences in the active voice.
Code identifiers are in English and follow the glossary. Private files under `local/` may use
another language.
