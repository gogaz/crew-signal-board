# repos Specification

## Purpose
Make a task work in a repo other than the default repo, and keep out of bounds a repo where the operator
is not a maintainer: only the operator asks for work there, and the agents make the requested change
and nothing else.

## Requirements

### Requirement: Registry of repos
`config.json` MAY carry a key `repos`: an object key → repo. A key SHALL be made of lower-case
letters, digits and `-`. A repo SHALL carry `path` (local clone, `~/` allowed), `github`
(`<organization>/<repo>`), `status` (`home` or `guest`), `base` (base branch of the PRs) and MAY carry
`conventions` (files to read before any change, relative to the repo). The default repo SHALL be the
one whose `path` is `default_repo_dir`, and SHALL be `home`. Without a `repos` key, the registry SHALL
have a single repo `main`: `default_repo_dir`, `home`, without conventions, with `github` and `base`
read from the git clone of `default_repo_dir`. An invalid registry SHALL be refused with code 2.

#### Scenario: Default missing
- **WHEN** no repo of `repos` has the path `default_repo_dir`
- **THEN** csb refuses the config with exit code 2

#### Scenario: Guest default
- **WHEN** the repo of `default_repo_dir` has the status `guest`
- **THEN** csb refuses the config with exit code 2

#### Scenario: Implicit repo read from git
- **WHEN** `config.json` has no `repos` key, and the clone of `default_repo_dir` has the remote `origin` `git@github.com:acme/app.git` and the default branch `main`
- **THEN** the registry has a single repo `main`, with `github` `acme/app`, `base` `main` and no convention

### Requirement: Repo of a task
A task SHALL carry a repo (`tasks.repo`, `--repo <key>` of `add` and `update`). The default repo SHALL
be written empty. A task without a repo SHALL be a task of the default repo. A key unknown to the
registry SHALL be refused with code 2. An epic SHALL have no repo: each subtask carries its own (code
2 otherwise).

#### Scenario: Task without a repo
- **WHEN** an agent creates a task without `--repo`, or with the key of the default repo
- **THEN** `repo` is empty, and the pawn works in `default_repo_dir` with the template as before

### Requirement: Guest repo reserved for the operator
A task SHALL enter a `guest` repo (creation or `update --repo`) only when the operator asks for it:
author `board`, `operator` or `cli`, or a subtask of an epic of origin `operator` written by the
skipper of this epic. Any other author SHALL be refused with exit code 4 (`EXIT_GUEST`) and a message
that starts with "guest repo refused".

#### Scenario: An agent in a guest repo
- **WHEN** an agent creates a task with `--repo data`, or moves a task to `data`, a guest repo
- **THEN** csb refuses with code 4 and changes nothing

#### Scenario: Subtask of an epic of the operator
- **WHEN** the skipper of an epic of origin `operator` creates a subtask with `--repo data`
- **THEN** the subtask is created in `data`

#### Scenario: Epic born from an agent
- **WHEN** the skipper of an epic of origin `agent` creates a subtask with `--repo data`
- **THEN** csb refuses with code 4

### Requirement: Agents in the repo of the task
The pawn SHALL run in the `path` of the repo of the task, with `{github}`,
`{base}` and `{conventions}` of this repo. The template of the
skipper SHALL receive the list of the registry (`{repos}`). The requirement "Guest note in a
prompt" gives the section of a guest repo.

#### Scenario: Pawn of a guest repo
- **WHEN** the operator launches the pawn of a task of the guest repo `data`
- **THEN** the pawn runs in the path of `data`, its prompt names `o/data` and its base, and carries the
  section "Guest repo 🧳"

### Requirement: Visible repo
`csb show` SHALL display `Repo: 🧳 guest · <slug>` for a guest repo, `Repo: 📦 <slug>` for another home
repo, and nothing for the default repo. `csb list` SHALL prefix the title with the same label in
square brackets. The page SHALL display the same label on the row, in the modal and on the kanban
card, with a tooltip that recalls the rule of a guest repo. `/api/board` SHALL return `repos` (key,
slug, status, default).

#### Scenario: List
- **WHEN** a task is in the guest repo `data` (`o/data`)
- **THEN** `csb list` displays `[🧳 guest · o/data] <title>`

### Requirement: Implicit repo without a readable remote
When the implicit repo has no git clone at `default_repo_dir`, no `origin` remote on GitHub or no known
default branch, csb SHALL keep an empty `github` or `base` and MUST NOT refuse the config. A command
that needs the missing value SHALL exit with code 2 and ask for the key `repos`.

#### Scenario: Folder without git
- **WHEN** `default_repo_dir` is not a git clone and `config.json` has no `repos` key
- **THEN** `csb list` succeeds, and launching a pawn exits with code 2 and cites the key `repos`

### Requirement: Review profile of a repo
A repo of the registry MAY carry `review`: an object with `template` (the name of a file
`prompts/<template>.md`, replaceable in `local/prompts/`). Without `review`, the PRs of the repo get
no review pawn. An unknown field, a missing `template` or an empty name SHALL be refused with code 2.
The implicit repo `main` has no review profile.

#### Scenario: Two repos, two choices
- **WHEN** the repo `main` carries `"review": { "template": "review" }` and the repo `data` carries no `review`
- **THEN** the PRs of `main` with a task get a review pawn, and the PRs of `data` get none

#### Scenario: Fuller template of a user
- **WHEN** the repo `lib` carries `"review": { "template": "review-full" }` and `local/prompts/review-full.md` exists
- **THEN** the review pawns of `lib` use this template, without a change of csb

#### Scenario: Field missing
- **WHEN** a repo carries `"review": {}`
- **THEN** csb refuses the config with code 2 and cites `review.template`

#### Scenario: Former field
- **WHEN** a repo carries `"review": { "template": "review", "harness": "review" }`
- **THEN** csb refuses the config with code 2 and says to remove `review.harness`

### Requirement: Review pawn in the repo of the PR
A review pawn (👅, or launched by the tick) SHALL get `{github}`, `{base}` and `{conventions}` of
the repo recognized by the slug of the URL of the PR.

#### Scenario: Review of a PR of another repo
- **WHEN** a review pawn starts for the PR `https://github.com/o/data/pull/7`
- **THEN** its prompt names `o/data` and the base branch of `data`

### Requirement: Guest note in a prompt
For a guest repo, the prompt of a pawn SHALL carry the section
"Guest repo 🧳": read the conventions of the repo, make the requested change and nothing else (no
refactor, no debt, no performance work, no cleanup that was not requested), and note the rest in
the report.

#### Scenario: Pawn prompt of a guest repo
- **WHEN** the operator launches a pawn on a task of the guest repo `data`
- **THEN** its prompt carries the section "Guest repo 🧳"
