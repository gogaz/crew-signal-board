# pr-watch Specification

## Purpose

Read the PRs of the operator on each repo of the registry without a model, write to the tasks the
facts that need no judgment (PR linked, PR merged), and turn each change of a PR into a wake event.

## Requirements

### Requirement: Watch command
The watch SHALL run the argv of the config key `pr_watch` once per repo of the registry, in its
path, with `{github}` replaced by its slug, without a shell. The command SHALL print a JSON array,
one object per PR of the operator, with the fields of the requirement "Fields of a PR". The default
SHALL be one read-only GraphQL query of `gh` for the open PRs of `@me` (100 at most) and the 100 PRs of
`@me` closed or merged that were updated last.

#### Scenario: Default
- **WHEN** `config.json` has no `pr_watch` key
- **THEN** the watch runs one `gh api graphql` command for each repo of the registry

#### Scenario: Hostile branch name
- **WHEN** a PR has the branch `fix/$(id)-t40`
- **THEN** no shell interprets this name

### Requirement: Fields of a PR
Each object SHALL carry `url`, `title`, `state` (`OPEN`, `MERGED` or `CLOSED`), `draft`, `branch`, `sha`,
`mergeable` (`MERGEABLE`, `CONFLICTING` or `UNKNOWN`), `merged_at`, `checks` (`NONE`, `PENDING`,
`SUCCESS` or a failure value), `review` (`NONE`, `APPROVED` or `CHANGES_REQUESTED`), and five
counts: `comments`, `reviews`, `threads`, `thread_comments` and `open_threads`. An unknown field, a missing field or a value of another type SHALL make the
output invalid.

#### Scenario: Other forge
- **WHEN** `pr_watch` names a script that prints the same fields from another forge
- **THEN** the watch works without a change of csb

#### Scenario: Missing field
- **WHEN** an object of the output has no `sha`
- **THEN** the watch of this repo fails and writes nothing

### Requirement: Read only
The watch MUST NOT write to GitHub nor to the clone of a repo.

#### Scenario: Watch of a repo
- **WHEN** the watch runs on a repo
- **THEN** the only process it starts is the `pr_watch` command

### Requirement: Failed watch
When the command of a repo fails, times out or prints an invalid output, the watch SHALL write
nothing for this repo, report the outage `watch:<repo key>`, and continue with the other repos. The
next complete watch of this repo SHALL lift the outage. The page, its notifications and
`csb outage list` SHALL show this outage from the third failure in a row.

#### Scenario: gh is not logged in
- **WHEN** the command exits with a non-zero code on the repo `main` on three ticks in a row
- **THEN** the snapshot of `main` does not change, no event is recorded, and the page shows the outage `watch:main`

#### Scenario: Laptop closed during a tick
- **WHEN** the watch of `main` fails once, the laptop sleeps for 8 hours, and the next watch is complete
- **THEN** the page never shows `watch:main`, and `csb outage list --all` lists it as lifted

#### Scenario: Outage of an agent
- **WHEN** one agent reports once an outage of `mcp:sentry`
- **THEN** the page shows it at once

### Requirement: Snapshot
The watch SHALL keep, for each PR, its PR key, its title, its branch, its head sha, its state (`open`, `merged`
or `closed`), its draft flag, its checks (`none`, `pending`, `passed` or `failed`), its conflict
flag, its review state (`none`, `approved` or `changes_requested`), its merge date and its five
counts. A `mergeable` of `UNKNOWN` SHALL keep the conflict flag of the snapshot.
The backup MUST NOT keep these rows.

#### Scenario: Checks of a PR
- **WHEN** the command gives `"checks": "FAILURE"` for a PR
- **THEN** the snapshot carries the checks `failed`

#### Scenario: Mergeable not computed yet
- **WHEN** the snapshot says that the PR 123 conflicts, and the command gives `"mergeable": "UNKNOWN"`
- **THEN** the snapshot still says that the PR 123 conflicts, and no event is recorded

#### Scenario: Title changed on the forge
- **WHEN** only the title of an open PR changed since the last watch
- **THEN** the snapshot carries the new title, and no event is recorded

### Requirement: Link by the branch suffix
A PR whose branch ends with `-t<id>` SHALL belong to the task `<id>` when this task is a simple task
or a subtask, is `ready` or `in-progress`, has no `pr_url`, and lives in the repo of the PR. The
watch SHALL then set its `pr_url` and move it to `in-review`, in one write whose note names the PR.

#### Scenario: Cloud pawn opens its PR
- **WHEN** the task 40 is `in-progress` without a PR, and the watch reads the open PR 123 with the branch `fix/empty-export-t40`
- **THEN** the task 40 is `in-review` with this PR, and its history carries a `state` event that names the PR

#### Scenario: Branch of a human
- **WHEN** the watch reads a PR with the branch `fix/issue-123`
- **THEN** no task changes

#### Scenario: Task already linked
- **WHEN** the task 40 already has a `pr_url`, and a second PR has the branch `fix/retry-t40`
- **THEN** the `pr_url` of the task 40 does not change, and its history carries a `watch` event that names the second PR

#### Scenario: Suffix of another repo
- **WHEN** the task 40 lives in the repo `main`, and a PR of the repo `data` has the branch `fix/x-t40`
- **THEN** the task 40 does not change

### Requirement: Merged PR
When the PR of a `ready`, `in-progress` or `in-review` task is merged, the watch SHALL move the task
to `merged`, with a note that gives the date of the merge.

#### Scenario: Operator merges
- **WHEN** the task 40 is `in-review` with the PR 123, and the watch reads the PR 123 as merged
- **THEN** the task 40 is `merged`

#### Scenario: Paused task
- **WHEN** the task 40 is `paused` and its PR is merged
- **THEN** the state of the task 40 does not change, and its history carries a `watch` event "PR merged"

### Requirement: PR closed without a merge
When the PR of an open task is closed without a merge, the watch SHALL add a `watch` event to the task
and MUST NOT change its state.

#### Scenario: PR closed
- **WHEN** the task 40 is `in-review` and its PR is closed without a merge
- **THEN** the task 40 stays `in-review`, and its history carries a `watch` event "PR closed without a merge"

### Requirement: Facts written under a lock
The watch SHALL write its facts even when a lock covers the task or its PR.

#### Scenario: Unblocker at work on the PR
- **WHEN** the unblocker holds the lock of the PR 123 and the operator merges the PR 123
- **THEN** the watch moves the task 40 to `merged`

### Requirement: End of a cloud pawn lock
When the watch links a PR to a task whose lock `<id>` was taken by a pawn, it SHALL remove this
lock.

#### Scenario: PR linked
- **WHEN** the cloud pawn of the task 40 holds the lock `40`, and the watch links the PR 123 to the task 40
- **THEN** `csb locks` no longer lists the key `40`

### Requirement: Events of a PR
The watch SHALL record one event per difference between the snapshot and the reading: `pr-opened`
(PR linked or first seen open), `pr-pushed` (new head sha), `pr-ready` (draft to ready),
`pr-merged`, `pr-closed`, `pr-checks-failed` and `pr-checks-passed` (the checks reach this value)
and `pr-conflict` (the PR starts to conflict). The event SHALL carry the task of the PR when one
has it.

#### Scenario: New commit
- **WHEN** the head sha of the open PR 123 changes between two watches
- **THEN** one `pr-pushed` event is recorded for the PR 123

#### Scenario: Nothing changed
- **WHEN** two watches read the same values
- **THEN** the second watch records no event and writes nothing to the tasks

### Requirement: Events of the discussion of a PR
The watch SHALL record `pr-commented` when the count of comments of the conversation rises,
`pr-reviewed` when the count of reviews rises, `pr-thread-opened` when the count of review threads
rises, and `pr-thread-replied` when the comments inside the threads rise by more than the new
threads. One watch SHALL record each kind once per PR at most.

#### Scenario: Review with two new threads
- **WHEN** a reviewer submits one review that opens two threads on the PR 123
- **THEN** the watch records one `pr-reviewed` and one `pr-thread-opened` for the PR 123, and no `pr-thread-replied`

#### Scenario: Reply in an old thread
- **WHEN** somebody answers in an existing thread of the PR 123, and nothing else changes
- **THEN** the watch records one `pr-thread-replied` for the PR 123, and nothing else

#### Scenario: Comment of a bot
- **WHEN** a bot posts a comment in the conversation of the PR 123
- **THEN** the watch records one `pr-commented` for the PR 123

### Requirement: No event after the end of a PR
A PR that is merged or closed gives work to no agent. The watch that sees a PR become merged or
closed SHALL record `pr-merged` or `pr-closed` and no other event for this PR. A PR whose snapshot
is already merged or closed MUST NOT record an event while it stays so; its snapshot
SHALL keep the checks, the conflict flag, the review state and the counts of its last reading as an open
PR. A closed PR that is open again SHALL record `pr-opened`, then the differences
since the last watch.

#### Scenario: Review in the watch of the merge
- **WHEN** a reviewer approves the PR 123 and the operator merges it between two watches
- **THEN** the watch records one `pr-merged` for the PR 123, and no `pr-reviewed`

#### Scenario: Comment of a bot after the merge
- **WHEN** the snapshot of the PR 123 is merged, and a bot posts a comment and a check fails
- **THEN** the watch records no event for the PR 123

#### Scenario: PR reopened
- **WHEN** the snapshot of the PR 124 is closed, and the watch reads it open with a new head sha
- **THEN** the watch records one `pr-opened` and one `pr-pushed` for the PR 124

#### Scenario: Checks and counts of a merged PR
- **WHEN** the snapshot of the PR 123 has passed checks and 4 comments, and the watch reads it merged with `"checks": "NONE"` and 0 comments
- **THEN** its snapshot is merged, with its merge date, passed checks and 4 comments

### Requirement: First watch of a repo
The first complete watch of a repo SHALL fill the snapshot and write the facts (links, merges), and
MUST NOT record an event.

#### Scenario: Restored database
- **WHEN** the database is restored from the backup, and the watch reads 40 PRs of the repo `main`
- **THEN** the snapshot holds 40 PRs and no wake is recorded

### Requirement: Pending while a check runs
The value `PENDING` of the field `checks` SHALL mean that at least one check of the head commit
still runs, even when another check already failed. A watch command that gives a failure value
while a check runs SHALL still be accepted: its `pr-checks-failed` event then comes before the end
of the checks.

#### Scenario: Script of another forge
- **WHEN** `pr_watch` names a script that gives `"checks": "FAILURE"` while a check still runs
- **THEN** the watch accepts the output and records `pr-checks-failed` at once

### Requirement: Default watch command reads the running checks
The default watch command SHALL give `PENDING` for a PR whose head commit has at least one check
that is queued or in progress, whatever the rollup of the forge says. It SHALL give the rollup of
the forge when no check runs. A check that the forge expects and that never started MUST NOT count
as running when another check already failed.

#### Scenario: One job red, two jobs running
- **WHEN** the head commit of the PR 123 has one failed check and two checks in progress
- **THEN** the default command gives `"checks": "PENDING"`, the snapshot carries `pending`, and no `pr-checks-failed` event is recorded

#### Scenario: Checks ended with a failure
- **WHEN** the last running check of the PR 123 ends, and one check failed
- **THEN** the default command gives a failure value, and the watch records one `pr-checks-failed` event

#### Scenario: Checks restarted after a push
- **WHEN** the snapshot of the PR 123 carries `failed`, a push starts the checks again, and they end with a failure
- **THEN** the snapshot goes to `pending`, then to `failed`, and one new `pr-checks-failed` event is recorded

### Requirement: Review state of a PR
The field `review` SHALL be `CHANGES_REQUESTED` when the last opinion of at least one person asks
for changes, else `APPROVED` when at least one person approved, else `NONE`. The default watch
command MUST NOT count the opinion of a bot. A later comment MUST NOT change an opinion.

#### Scenario: One approval, one request
- **WHEN** one person approved the PR and another requested changes
- **THEN** the snapshot carries `changes_requested`

#### Scenario: Bot
- **WHEN** only a bot requested changes
- **THEN** the snapshot carries `none`

### Requirement: Unresolved threads
The field `open_threads` SHALL count the review threads that no one resolved. `threads` SHALL keep
counting every thread, and its events SHALL NOT change.

#### Scenario: Thread resolved
- **WHEN** a PR has 3 threads and a person resolves one
- **THEN** the snapshot carries 3 threads and 2 open threads, and no event is recorded

### Requirement: Replaced check
The default watch command MUST NOT count a cancelled check as a failure when a newer run of the same
workflow on the same commit replaced its run. A cancelled check that nothing replaced SHALL still
count as a failure.

#### Scenario: Title check restarted
- **WHEN** a run of the title workflow was cancelled, a newer run of this workflow passed on the same commit, and every other check passed
- **THEN** the snapshot carries `passed`, and no `pr-checks-failed` event is recorded

#### Scenario: Run cancelled by hand
- **WHEN** the only run of the test workflow was cancelled
- **THEN** the snapshot carries `failed`

### Requirement: Date of a merge
The snapshot SHALL keep the merge date that the forge gives, for a PR with or without a task. After
the migration, the next complete watch SHALL fill the date of each merged PR in its output.

#### Scenario: PR without a task
- **WHEN** the watch reads a merged PR that no task carries
- **THEN** the snapshot carries its merge date, and no task changes

#### Scenario: Database from before the change
- **WHEN** the snapshot holds a merged PR without a date and the watch reads this PR again
- **THEN** the snapshot carries its date, and no event is recorded

### Requirement: Own comments and reviews
The agents write on GitHub with the account of the operator. The default watch command MUST NOT
count, in `comments` and `reviews`, a comment or a review written by the account that runs it. It
SHALL still count every review thread in `threads`, whoever opened it.

#### Scenario: Agent answers a finding
- **WHEN** an agent replies to a review thread of the PR 123 with the account of the operator, which the forge counts as one more review
- **THEN** the default command gives the same `reviews` as before, and no `pr-reviewed` event is recorded

#### Scenario: Review of another person
- **WHEN** the PR 123 has one review of a bot, one of a person and two of the account of the operator
- **THEN** the default command gives 2 `reviews`

#### Scenario: Thread opened by the operator
- **WHEN** the operator opens a thread on a line of the PR 123
- **THEN** the default command counts it in `threads`, and the watch records one `pr-thread-opened`

### Requirement: Light reading of the ended PRs
For a merged or closed PR, the default watch command SHALL ask the forge for its URL, title, state,
draft flag, branch, head sha and merge date only. It SHALL give `UNKNOWN`, `NONE` or 0 for the other
fields. It SHALL give each PR once, and MUST NOT give a light object for an open PR.

#### Scenario: Merged PR
- **WHEN** the PR 123 was merged and the default command reads it
- **THEN** its object carries `MERGED` and its merge date, with `"checks": "NONE"` and 0 comments

#### Scenario: PR in both lists
- **WHEN** the forge lists the PR 123 with the open PRs and with the closed ones, because it was just merged
- **THEN** the output holds one object for the PR 123

#### Scenario: PR reopened a moment ago
- **WHEN** the forge still lists the PR 124 with the closed PRs, and its state is open
- **THEN** the output holds no light object for the PR 124

#### Scenario: Open PR left aside
- **WHEN** an open PR has no update while 120 other PRs are merged
- **THEN** the default command still reads it
