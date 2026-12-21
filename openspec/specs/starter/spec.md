# starter Specification

## Purpose

Give a stranger who clones the repo a running board and a first signal: a starter crew that
`csb init` copies into `local/`, and two example collectors that need only `git` and `gh`.

## Requirements

### Requirement: Starter copied by init
`csb init` SHALL copy the folder `examples/starter/` of the root into `local/` when `local/` does not
exist, file by file, with the mode of each file. `csb init` MUST NOT replace a file: when `local/`
exists, it SHALL copy nothing and say so. Without `examples/starter/`, `csb init` SHALL create the
database only.

#### Scenario: Fresh clone
- **WHEN** the root has `examples/starter/` and no `local/`, and the operator runs `csb init`
- **THEN** `local/` holds every file of `examples/starter/`, with the same bytes, and the collectors stay executable

#### Scenario: Existing private folder
- **WHEN** `local/config.json` was edited and the operator runs `csb init` again
- **THEN** csb copies nothing and `local/config.json` keeps its text

#### Scenario: Root without a starter
- **WHEN** the root has no `examples/starter/` and the operator runs `csb init`
- **THEN** csb creates the database and does not create `local/`

### Requirement: Starter crew
The starter SHALL hold a config, the Claude Code harness example, a registry with one template
resident `watcher` (rights `notes_signals` and `creates_tasks`), its skill, and the collectors
`todo-comments` and `ci-failures`, which note as `watcher` and wake `watcher`. The starter config and
`examples/config.example.json` SHALL load with the readers of csb, and `examples/config.example.json`
SHALL show every top-level key.

#### Scenario: Starter assembled
- **WHEN** the operator runs `csb init`, then `csb skills sync`
- **THEN** `out/skills/watcher/SKILL.md` and `out/routines/watcher.md` exist next to the skills of the base residents

### Requirement: Collector todo-comments
The collector `todo-comments` SHALL run `git grep` in its working folder and print one signal per
tracked file with `TODO` or `FIXME` as a word: fingerprint `todo-comments:<path>`, count the number of
matching lines. Outside a git clone, it SHALL exit with code 2.

#### Scenario: Two files with comments
- **WHEN** a clone has `src/a.rs` with two matching lines, `b.txt` with one, and `c.txt` with none
- **THEN** the collect writes `todo-comments:src/a.rs` with the count 2 and `todo-comments:b.txt` with the count 1, and nothing is due

### Requirement: Collector ci-failures
The collector `ci-failures` SHALL read the completed runs of the base branch with `gh run list`: the
branch of `origin/HEAD`, or the first argument. It SHALL print one signal per workflow whose most
recent runs failed: fingerprint `ci-failures:<workflow>`, count the failed runs in a row, link the
most recent failed run. A failed `gh` SHALL make the collect incomplete.

#### Scenario: Red and green workflows
- **WHEN** the last runs of `Build` are two failures then a success, and the last run of `Lint` is a success
- **THEN** the collect writes `ci-failures:Build` with the count 2 and the link of the last failure, and no signal for `Lint`

#### Scenario: gh fails
- **WHEN** `gh` exits with an error
- **THEN** the collect exits with code 2, writes no signal, and opens the outage `collect:ci-failures`
