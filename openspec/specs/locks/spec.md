# locks Specification

## Purpose
Prevent two agents from doing the same work at the same time with free-key locks that expire.

## Requirements

### Requirement: Atomic acquisition
`csb lock` SHALL delete an expired lock of the same key and then insert, in a single `BEGIN IMMEDIATE`
transaction. A key that is already held SHALL be refused with code 3.

#### Scenario: Two agents, one key
- **WHEN** two agents take the key `https://github.com/acme/app/pull/123` at the same time, and `acme/app` is a repo of the registry
- **THEN** only one gets the lock, the other exits with code 3

### Requirement: Expiry
A lock SHALL have a TTL of 120 minutes by default and one week at most. An expired lock SHALL be
invisible in `csb locks` and `/api/board`, and can be taken again.

#### Scenario: Expired lock
- **WHEN** an agent takes a key whose lock has expired
- **THEN** csb grants the lock

### Requirement: Ephemeral data
The backup SHALL keep the schema of the table `locks` and MUST NOT keep its rows. `csb unlock` SHALL
be idempotent.

#### Scenario: Dump with locks
- **WHEN** `csb backup run` runs while a lock is held
- **THEN** `board.sql` contains no row of `locks`

### Requirement: Three key forms
The key of a lock SHALL have one of three forms, one for each kind of thing that two agents must not
work on at the same time: the id of a task (an organic task, a subtask or an epic), the URL of a PR
of a repo of the registry, or `pass:<routine>` with the routine of a resident. Any other key,
a fingerprint included, SHALL be refused with code 2. The message SHALL list the
three forms, each with one example, and the routines.

#### Scenario: Key without a known form
- **WHEN** an agent runs `csb lock review-batch`
- **THEN** csb exits with code 2, takes no lock, and lists the three forms with an example each

#### Scenario: Fingerprint of a task
- **WHEN** an agent runs `csb lock sentry:123`, and the task 12 has this fingerprint
- **THEN** csb exits with code 2, takes no lock, and the message gives the form of the task id

#### Scenario: Pass of an unknown routine
- **WHEN** an agent runs `csb lock pass:lookout-old`, and no resident has the routine `lookout-old`
- **THEN** csb exits with code 2 and lists the routines

#### Scenario: Lock of a task
- **WHEN** an agent runs `csb lock 12`, and the task 12 exists
- **THEN** csb takes the lock, and the page shows 🔒 on the row of the task 12

### Requirement: One key for a PR
csb SHALL store the key of a PR lock as its PR key, `https://github.com/<slug of the registry>/pull/<n>`,
whatever the case of the slug and the tail after the number, and SHALL print this key. `csb unlock`
SHALL accept every spelling of the same PR.

#### Scenario: Two spellings of one PR
- **WHEN** an agent holds the lock taken by `csb lock https://github.com/ACME/App/pull/123/files`, the registry declares `acme/app`, and another agent runs `csb lock https://github.com/acme/app/pull/123`
- **THEN** the first agent got the key `https://github.com/acme/app/pull/123`, and the second agent exits with code 3

### Requirement: A task and its PR are one thing
A lock on the id of a task SHALL block a lock on the PR of its `pr_url`, and a lock on a PR SHALL
block a lock on the id of each task whose `pr_url` is this PR, both compared by their PR key. csb SHALL
read the `pr_url` of the tasks at the time of the lock, in the transaction of the insert. The refusal
SHALL exit with code 3, keep the stdout line of a held lock, and name on stderr the held key and the
task that links the two keys. A lock on an epic SHALL NOT block a lock on its subtasks.

#### Scenario: PR of a task in work
- **WHEN** the pawn of the task 40 holds the lock `40`, the task 40 has the PR `https://github.com/acme/app/pull/123`, and the unblocker runs `csb lock https://github.com/acme/app/pull/123`
- **THEN** csb exits with code 3, takes no lock, and the message cites the key `40` and the task 40

#### Scenario: Task of a PR in work
- **WHEN** the unblocker holds the lock `https://github.com/acme/app/pull/123`, the task 40 has this PR, and an agent runs `csb lock 40`
- **THEN** csb exits with code 3 and the message cites the key of the PR

#### Scenario: PR attached after the first lock
- **WHEN** an agent holds the lock `40` on the task 40 without a PR, the skipper runs `csb update 40 --pr https://github.com/acme/app/pull/123`, then the unblocker runs `csb lock https://github.com/acme/app/pull/123`
- **THEN** the update passes, and the lock exits with code 3

#### Scenario: Other spelling in the task
- **WHEN** the task 40 has the `pr_url` `https://github.com/Acme/App/pull/123/files`, the lock `40` is held, and an agent runs `csb lock https://github.com/acme/app/pull/123`
- **THEN** csb exits with code 3

#### Scenario: Epic and subtask
- **WHEN** the skipper of the epic 12 holds the lock `12`, and the admiral launches the pawn of the subtask 13
- **THEN** the pawn takes the lock `13`

### Requirement: Link of a PR with both keys held
`csb update <id> --pr <URL>` SHALL be refused with code 3, and SHALL write nothing, when a lock
covers the task id and another lock covers the PR key of the URL. The message SHALL cite both keys
and say to run the update again when one lock has ended. A link with one key held or none SHALL pass,
and `--pr ""` SHALL always pass.

#### Scenario: Two agents before the link
- **WHEN** the lock `40` and the lock `https://github.com/acme/app/pull/123` are held, and the skipper runs `csb update 40 --pr https://github.com/acme/app/pull/123`
- **THEN** csb exits with code 3, the `pr_url` of the task 40 does not change, and the message cites `40` and the PR

### Requirement: Locks of a work
`csb locks --for <key>` SHALL list the held locks that block a lock on `<key>`, with code 0 and an
empty list when none does; `--json` SHALL give the same rows. Each lock of `csb locks --json` and of
`/api/board` SHALL carry `task_ids`: the ids of the tasks that it covers (the task of a task id, the
tasks of a PR, none for a pass).

#### Scenario: Reviewer before a review
- **WHEN** the pawn of the task 40 holds the lock `40`, the task 40 has the PR `https://github.com/acme/app/pull/123`, and the reviewer runs `csb locks --for https://github.com/acme/app/pull/123`
- **THEN** csb lists the lock `40` and exits with code 0

#### Scenario: Free work
- **WHEN** no lock covers the PR `https://github.com/acme/app/pull/7` and an agent runs `csb locks --for https://github.com/acme/app/pull/7`
- **THEN** csb prints nothing and exits with code 0

### Requirement: Removal of a lock
`csb unlock` SHALL accept a key of a known form, or the key of a lock that is held. Any other key
SHALL be refused with code 2. A key of a known form without a lock SHALL exit with code 0.

#### Scenario: Typo in an unlock
- **WHEN** an agent runs `csb unlock pass:lookut`, and no lock has this key and no resident has the routine `lookut`
- **THEN** csb exits with code 2 and lists the routines

### Requirement: Lock of an epic or a subtask
`csb lock <task id>` and `csb unlock <task id>` for an epic or one of its subtasks SHALL be
reserved for the operator and the skipper of this epic; another author SHALL receive code 2. A lock
on the PR URL of a subtask SHALL stay open to every author. The locks that the engine takes and
removes for a skipper pass or a pawn MUST NOT depend on the author of the launch.

#### Scenario: Resident locks an epic
- **WHEN** `unblocker` runs `csb lock 12 --note "check"` on the epic 12
- **THEN** csb refuses with code 2 and `csb locks` does not list the key `12`

#### Scenario: Resident removes the lock of a pawn
- **WHEN** the pawn of the subtask 13 holds the lock `13`, and `captain` runs `csb unlock 13`
- **THEN** csb refuses with code 2 and the lock `13` stays

#### Scenario: Resident locks the PR of a subtask
- **WHEN** `unblocker` runs `csb lock <PR URL of the subtask 13> --note "rebase"`
- **THEN** csb takes the lock

#### Scenario: Lock of the admiral
- **WHEN** the admiral round launches a skipper on the epic 12 and a pawn on the subtask 13
- **THEN** `csb locks` lists the keys `12` and `13`
