# signals Specification

## Purpose

Count the days on which each agent sees the same signal, so that a weak signal that comes back
becomes a task proposal by a deterministic rule of `csb`, and not by the judgment of an agent.

## Requirements

### Requirement: Note a signal
`csb signal note <fingerprint> --title <line>` SHALL record a seen signal, with the author as the agent
(a `notes_signals` resident of the registry), an optional http(s) link (`--ref`), an optional family
key (`--family`), a count (`--count`, 1 by default) and an optional linked task (`--task`, id or
fingerprint). The day SHALL be the UTC day. Two notes of the same signal on the same day SHALL leave a
single row for the day, with the larger of the two counts. Another author, an empty fingerprint or
title, a link that is not http(s) or a count below 1 SHALL exit with code 2. A missing linked task
SHALL exit with code 1.

#### Scenario: Two passes on the same day
- **WHEN** the agent `lookout` notes `sentry:A-1` with `--count 4`, then with `--count 2`, on the same UTC day
- **THEN** `csb signal show sentry:A-1` shows a single day, with count 4

#### Scenario: Author that is not an agent
- **WHEN** `csb --author cli signal note x:1 --title t` runs
- **THEN** csb exits with code 2 and writes nothing

### Requirement: Due signal
`csb signal due` SHALL return each signal seen on at least `min_days` distinct days among the last
`window_days` UTC days (today included), by default 3 of 7, when it is not muted, not a backlog and
has no linked task. A task is linked by `--task`, by the fingerprint of the signal or by its family
key. A closed linked task SHALL also keep the signal from being due, except after a decline
(requirement "Signal freed from an ignored task"). Each JSON entry SHALL carry a field `reason`.

#### Scenario: Three days out of seven, edges included
- **WHEN** a signal is seen today, 3 days ago and 6 days ago
- **THEN** `csb signal due --json` returns it with `reason` = `recurrence`

#### Scenario: Outside the window
- **WHEN** a signal is seen today, 3 days ago and 7 days ago
- **THEN** `csb signal due` does not return it

#### Scenario: Linked task open or closed
- **WHEN** a signal seen 3 days out of 7 has a task with the same fingerprint, open or closed, and was never declined
- **THEN** `csb signal due` does not return it

### Requirement: Due family
A family (key `--family`) SHALL be due when at least `family_min` distinct fingerprints of the family,
by default 5, were seen in the last `window_days` days, it is not muted, none of its members is a
backlog and no task has the family key as its fingerprint. `csb signal due` SHALL return it once, with
its members, and MUST NOT return separately a member already returned in its family.

#### Scenario: Five fingerprints
- **WHEN** five distinct Sentry issues of the same family are seen once this week
- **THEN** `csb signal due --json` returns a `family` entry with five members and `reason` = `family`

#### Scenario: Four fingerprints
- **WHEN** only four fingerprints of the family are active over 7 days
- **THEN** the family is not due

### Requirement: Configurable thresholds
The thresholds SHALL come from `config.json`, key `signals` (`min_days`, `window_days`, `family_min`),
with an override per agent (`signals.agents.<agent>`). Without a key, the defaults SHALL be 3, 7 and
5. An inconsistent threshold (`min_days` out of 1 to `window_days`, `window_days` out of 1 to 60,
`family_min` below 2) SHALL exit with code 2.

#### Scenario: Override per agent
- **WHEN** `config.json` gives `signals.agents.lookout.min_days = 2`
- **THEN** a signal of `lookout` seen 2 days out of 7 is due, and a signal of `cartographer` seen 2 days is not

### Requirement: Mute
`csb signal mute <fingerprint|family>` SHALL make a signal, or a whole family, muted;
`csb signal unmute` SHALL lift the mute. A key that is neither a known fingerprint nor a known family
SHALL exit with code 1. A muted signal, or a member of a muted family, SHALL still be counted by
`signal note` and MUST NOT be due.

#### Scenario: Muted signal
- **WHEN** the operator mutes a due signal, then `lookout` notes it again
- **THEN** its count of the day goes up, and `csb signal due` does not return it

### Requirement: Read the registry
`csb signal list` SHALL list the signals seen in the last 14 days (`--all`: all of them), with their
state (`weak`, `due`, `task`, `muted`, `backlog`), and `csb signal show <fingerprint>` SHALL give the history of
the days. `--agent` SHALL filter by agent; `--json` SHALL return JSON. An unknown fingerprint SHALL
exit with code 1.

#### Scenario: History
- **WHEN** an agent runs `csb signal show sentry:A-1 --json`
- **THEN** the output carries the days seen with their count, the state and the linked task

### Requirement: Page actions on a signal
The server SHALL accept `POST /api/signals/<id>/<mute|unmute|task|epic>` and
`POST /api/signals/family/<…>` (body `{ "family" }`), with the checks of the other POSTs. `task`
SHALL create a `ready` task of the agent of the signal (fingerprint or family key, title, source,
days in `Facts`), link it and start its pawn (the go-ahead). When the linked task is closed, `task`
SHALL create a follow-up of it. An open linked task or epic SHALL give 409.

#### Scenario: Third-party site
- **WHEN** a third-party site sends `POST /api/signals/1/mute` without an exact `Origin` or without a token
- **THEN** the server answers 403 and the signal stays as it was

#### Scenario: Create the task
- **WHEN** the operator creates the task of a due signal
- **THEN** a `ready` task of the agent of the signal exists, its `Facts` carry the days seen, its
  cloud pawn starts, and the signal goes to the state `task`

#### Scenario: Signal back after a merge
- **WHEN** the operator clicks "Create task" on a signal that is due with the reason `persistent`
- **THEN** a `ready` task exists that follows the merged task

#### Scenario: Open task
- **WHEN** the operator asks the task of a signal whose task is `in-review`
- **THEN** the server answers 409

### Requirement: Epic from a signal
`epic` SHALL create the epic that the operator makes by hand: manual skipper mode, origin
`operator`, `proposed`, author `board`. Its title SHALL be the title of the signal (`Family <key>:
<n> signals` for a family), its fingerprint `epic:<key>`, and the notes of the operator SHALL carry
the key and the annotation. The signal or the family SHALL link to the epic. The route SHALL launch
its first skipper pass. An open task or epic that carries the signal SHALL give 409.

#### Scenario: Epic of a due signal
- **WHEN** the operator creates the epic of the due signal `sentry:E1`
- **THEN** a manual `proposed` epic `epic:sentry:E1` exists with the key and the annotation in its notes, its skipper starts, and the signal goes to the state `task`

#### Scenario: Open task
- **WHEN** the operator asks the epic of a signal whose task is `ready`
- **THEN** the server answers 409 and no epic is created

### Requirement: Note of a muted signal
`csb signal note` on a muted signal, or on a member of a muted family, SHALL record the day and
exit with code 0. Its output SHALL add the line `muted since <day> (signal): stop noting it, exclude
it at the source` (or `(family <key>)`). With `--json` it SHALL carry `muted`, `muted_at` and
`muted_on` (`signal`, `family` or null).

#### Scenario: Sensor notes a muted signal
- **WHEN** the operator muted `sentry:A-1` on 2026-12-15 and `lookout` notes it with `--json`
- **THEN** the day is recorded, and the output carries `muted: true`, `muted_on: "signal"` and the date of the mute

### Requirement: Backup of the registry
The signals, their days and the muted families SHALL enter the backup (`csb backup`).

#### Scenario: Restore
- **WHEN** the operator restores a backup
- **THEN** `csb signal list --all` returns the backed-up signals

### Requirement: Proposed resumption
A signal, or a family, whose linked task has been `paused` for at least `resume_days` UTC days (key
`signals.resume_days` of `config.json`, 7 by default, from 1 to 365) and that passes the recurrence
rule SHALL be returned by `csb signal due` with `reason` = `resumed` and `task_id`. Before this delay,
it MUST NOT be due. The registry SHALL keep counting a signal whose task is paused.

#### Scenario: Before seven days
- **WHEN** the linked task of a signal seen 3 days out of 7 has been paused for 6 days
- **THEN** `csb signal due` does not return it and `lookout` can still note it

#### Scenario: After seven days
- **WHEN** the linked task of a signal seen 3 days out of 7 has been paused for 7 days
- **THEN** `csb signal due --json` returns it with `reason` = `resumed`, `task_id` = the id of the task, the date of the pause, the days since the pause and the days seen since the pause

#### Scenario: Pause that restarts
- **WHEN** the operator answers "⏸ Keep paused" and the captain runs `csb pause <id>`
- **THEN** the signal is not due again for 7 new days

### Requirement: Backlog signal
A signal noted by a backlog collect (declaration `"backlog": true`) or by `csb signal note
--backlog` SHALL be marked `backlog`, and stay so. A backlog signal MUST NOT be due, neither by
recurrence nor by resumption. A family one of whose members is a backlog SHALL be a backlog and MUST
NOT be due. A backlog SHALL keep its counts per day and its link to a task. Its state SHALL be
`backlog`, except when it is muted. `csb signal list --json`, `csb signal show --json` and
`/api/board` SHALL carry `backlog` on each signal and each family.

#### Scenario: Debt seen three days
- **WHEN** a backlog collect notes `debt:lint:a:b` three days in a row
- **THEN** `csb signal due` does not return it, and `csb signal list` shows the state `backlog`

#### Scenario: Backlog family
- **WHEN** five backlog signals of the family `pattern:x:a` are seen this week
- **THEN** `csb signal due` does not return the family

### Requirement: Annotate a signal
`csb signal annotate <fingerprint|family> --body <text>` SHALL record a new version of the annotation
of this signal or family, with the author and the date. The text SHALL be 2,000 characters at most.
`--clear` SHALL record an empty version. A text equal to the current annotation MUST NOT record a
version. A key that is neither a known fingerprint nor a known family SHALL exit with code 1.

#### Scenario: Knowledge kept on the signal
- **WHEN** the agent `lookout` annotates `lint:A` with "No public equivalent: do not check again."
- **THEN** `csb signal show lint:A` prints this text, and `csb signal due --json` carries it for this signal when due

#### Scenario: Annotation replaced
- **WHEN** an agent annotates the same signal twice with two different texts
- **THEN** `csb signal show` prints the second text, and `csb signal show --history` prints both with their authors and dates

#### Scenario: Unknown key
- **WHEN** an agent annotates `sentry:none` that no signal or family carries
- **THEN** csb exits with code 1 and writes nothing

### Requirement: Authors of an annotation
The author of an annotation SHALL be a resident of the registry, `skipper-<id>` of an existing epic,
or the operator (`board`, `operator`, `cli`). Another author SHALL exit with code 2.

#### Scenario: Unknown author
- **WHEN** `csb --author someone signal annotate sentry:A-1 --body x` runs
- **THEN** csb exits with code 2 and writes nothing

### Requirement: Annotation on the page
The tab "Signals" SHALL show the first line of the current annotation under the title of a signal or
a family, and a click SHALL show its full text and its history. The operator SHALL be able to edit it
through `POST /api/signals/annotate` with `{ "key", "body" }`, author `board`, with the checks of the
other POST routes. The text SHALL be rendered as text or by `fmt()`.

#### Scenario: Operator corrects an annotation
- **WHEN** the operator edits the annotation of a signal on the page
- **THEN** a new version of author `board` is recorded and the row shows its first line

#### Scenario: Third-party site
- **WHEN** a third-party site sends `POST /api/signals/annotate` without an exact `Origin` or without the token
- **THEN** the server answers 403 and no version is recorded

### Requirement: Backup of the annotations
The annotations and their history SHALL enter the backup (`csb backup`).

#### Scenario: Restore
- **WHEN** the operator restores a backup
- **THEN** `csb signal show --history` returns the backed-up versions

### Requirement: Thresholds per family
`config.json` MAY carry `signals.families.<name>` with `min_days`, `window_days` and `family_min`.
This override SHALL apply to a signal or a family whose family key is `<name>` or starts with
`<name>:`; the longest matching name SHALL win. The order SHALL be family, then agent, then the
defaults. An inconsistent threshold SHALL exit with code 2, as for the other overrides.

#### Scenario: Override per family
- **WHEN** `config.json` gives `signals.families.tool.min_days = 1` and `signals.agents.lookout.min_days = 3`
- **THEN** a signal of `lookout` in the family `tool:pnpm` seen on one day is due, and a signal of `lookout` without a family seen on one day is not

### Requirement: Open family
A family rule MAY carry `owner` (a `notes_signals` resident) and `open`. When `open` is `true`, any
agent of the board (resident, `skipper-<id>`) and the operator SHALL be allowed to note a signal of
this family, as an exception to the author rule of `signal note`, and the agent of the signal SHALL
be the `owner`. `open: true` without `owner`, or an `owner` that does not note signals, SHALL exit
with code 2.

#### Scenario: Skipper notes a tool problem
- **WHEN** the config opens the family `tool` with the owner `lookout`, and `skipper-12` notes `tool:make:zsh` with `--family tool:make`
- **THEN** the signal is recorded with the agent `lookout`

#### Scenario: Closed family
- **WHEN** `skipper-12` notes a signal of the family `sentry`, which no rule opens
- **THEN** csb exits with code 2 and writes nothing

#### Scenario: Open family without owner
- **WHEN** `config.json` gives `signals.families.tool.open = true` without `owner`
- **THEN** `csb signal due` exits with code 2 and cites `signals.families.tool.owner`

### Requirement: Decline a signal
`csb signal decline <key> --body <text>` SHALL record the date of the decline for a signal (its
fingerprint) or a family (its key), and SHALL write the text as an annotation of this signal or
family. The authors SHALL be those of an annotation. A new decline SHALL replace the date and
SHALL add one to the count of the declines of the key. An unknown key and an empty text SHALL be
refused with code 2. A decline MUST NOT mute the signal.

#### Scenario: Arbiter declines a due signal
- **WHEN** `captain` runs `csb signal decline sentry:APP-1 --body "Weak: 3 users, no data lost."` on a due signal
- **THEN** the signal carries the date of the decline, the text as its annotation, and 1 decline

#### Scenario: Second decline
- **WHEN** `captain` declines again a signal that was declined once
- **THEN** the signal carries the new date and 2 declines

#### Scenario: No text
- **WHEN** an agent runs `csb signal decline sentry:APP-1 --body ""`
- **THEN** csb refuses with code 2 and records nothing, and the count of the declines does not change

#### Scenario: Unknown key
- **WHEN** an agent declines a key that is neither a signal nor a family
- **THEN** csb refuses with code 2

### Requirement: Return of a declined signal
A declined signal SHALL be due only when it is seen on at least `min_days` distinct days after the
day of the decline, within the last `window_days` days. A declined family SHALL be due only when
`family_min` distinct fingerprints of the family are seen after the day of the decline. The entry
SHALL then carry `reason` = `declined` and the date of the decline. A day seen on the day of the
decline or before MUST NOT count.

#### Scenario: Declined yesterday
- **WHEN** a signal seen 5 days out of 7 was declined yesterday and is seen today
- **THEN** `csb signal due` does not return it

#### Scenario: It comes back
- **WHEN** a signal was declined 4 days ago and is seen on each of the 3 days that followed
- **THEN** `csb signal due --json` returns it with `reason` = `declined` and the date of the decline

#### Scenario: It stops
- **WHEN** a signal was declined 10 days ago and was never seen since
- **THEN** `csb signal due` does not return it

#### Scenario: Declined family
- **WHEN** a family was declined 2 days ago and three new fingerprints of it were seen since, with `family_min` 5
- **THEN** the family is not due

### Requirement: Signal freed from an ignored task
A decline recorded after the close of a linked task in the state `ignored` SHALL free the signal
from this task: the task no longer keeps the signal from being due, and the signal follows the
requirement "Return of a declined signal". A linked task that is open, `paused` or `merged` SHALL
keep its effect whatever the declines.

#### Scenario: Task sent back to the memory
- **WHEN** the arbiter sets the task of a signal `ignored`, then declines the signal, and the signal is seen on 3 new days
- **THEN** `csb signal due --json` returns the signal with `reason` = `declined`

#### Scenario: Ignored without a decline
- **WHEN** the task of a signal is `ignored` and the signal was never declined after it
- **THEN** the signal is never due, as before

#### Scenario: Merged task
- **WHEN** the task of a signal is `merged` without a `persistent` outcome, and an agent declines the signal
- **THEN** the signal is not due: the check after the merge follows it (spec `outcome`)

### Requirement: Signal back after a merge
A signal linked to a `merged` task whose outcome is `persistent` SHALL be due when it is seen on at
least `min_days` distinct days after the merge day plus the grace days, within the last
`window_days` days. The entry SHALL carry `reason` = `persistent` and the id of the task. A decline
after the merge SHALL apply as for any signal.

#### Scenario: The fix did not hold
- **WHEN** the task 40 was merged 12 days ago, its outcome is `persistent`, and its signal was seen on 4 of the last 7 days
- **THEN** `csb signal due --json` returns the signal with `reason` = `persistent` and the task 40

#### Scenario: Declined after it came back
- **WHEN** the arbiter declines this signal, and it is seen on one new day
- **THEN** `csb signal due` does not return it

### Requirement: Follow-up task in the link of a signal
When the task linked to a signal has a follow-up, the linked task of the signal SHALL be the last
task of the chain. An open follow-up SHALL keep the signal from being due, like any open linked
task. The check after a merge SHALL give a follow-up task the signals of the first task of its
chain.

#### Scenario: Second try at work
- **WHEN** the signal of the `merged` task 40 is due with the reason `persistent`, and the arbiter adds a follow-up task
- **THEN** `csb signal due` no longer returns the signal, and `csb signal show` names the follow-up as its linked task

#### Scenario: Second try merged
- **WHEN** the follow-up task is merged and its signal is seen again after the grace days
- **THEN** the outcome of the follow-up task is `persistent`

### Requirement: Declines in the reads and the backup
`csb signal list --json` and `csb signal due --json` SHALL carry `declined_at` on each signal and
family, `null` when it was never declined. They SHALL carry `declines` too, with `csb signal show
--json` and `/api/board`: the number of declines that lower the strength of the signal or of the
family, 0 when it was never declined. The backup SHALL keep the declines and their count.

#### Scenario: Restore
- **WHEN** the operator restores a backup made after two declines of a signal
- **THEN** the signal carries the same date of decline and 2 declines

#### Scenario: Never declined
- **WHEN** an agent reads `csb signal due --json` on a signal that was never declined
- **THEN** the entry carries `declined_at` = `null` and `declines` = 0

### Requirement: Strength of a signal
The engine SHALL give each signal a strength, an integer from 0 to 100: 40 times the share of the
last `window_days` UTC days on which it was seen, plus 60 times its rank share, the sum divided by
one plus the number of its declines, rounded. The source SHALL be the fingerprint up to its first
`:`. The strength MUST NOT read a key of the config other than `window_days`, nor a text of the
signal.

#### Scenario: Steady and alone in its source
- **WHEN** a signal is seen on 7 of the last 7 days, is the only signal of its source and was never declined
- **THEN** its strength is 70

#### Scenario: Loud source against a steady one
- **WHEN** the signal A of the source `perf` is seen on 2 days with a count of 1,000, and the signal B of the source `tool` is seen on 6 days with a count of 6, each alone in its source
- **THEN** the strength of A is 41 and the strength of B is 64

#### Scenario: Rank inside a source
- **WHEN** four signals of the source `sentry` are each seen on 3 days, with the counts 1, 5, 20 and 400
- **THEN** their strengths are 25, 40, 55 and 70

#### Scenario: Not seen in the window
- **WHEN** a signal was last seen 10 days ago
- **THEN** its strength is 0

### Requirement: Strength of a family and of a declined signal
The strength of a family SHALL be the highest strength of its members. For a declined signal, only
the days after the day of the decline SHALL count in its strength. For a signal that is due with
the reason `persistent`, only the days after the merge day plus the grace days SHALL count.

#### Scenario: Family
- **WHEN** a family has three members of strength 20, 45 and 30
- **THEN** the strength of the family is 45

#### Scenario: Declined yesterday
- **WHEN** a signal seen on 6 of the last 7 days was declined yesterday and is seen today
- **THEN** its strength counts one day

### Requirement: Strength in the reads and the order of the due list
`csb signal list --json`, `csb signal show --json`, `csb signal due --json` and `/api/board` SHALL
carry `strength` on each signal and family. `csb signal due` SHALL return its entries by falling
strength, then by the most recent day seen, then by id. The text output of `csb signal due` and of
`csb signal list` SHALL show the strength of each row.

#### Scenario: Order of the due list
- **WHEN** three signals are due with the strengths 40, 85 and 60
- **THEN** `csb signal due --json` returns them in the order 85, 60, 40, each with its `strength`

#### Scenario: Same strength
- **WHEN** two due signals have the strength 60, one last seen today and one yesterday
- **THEN** the one seen today comes first

### Requirement: Rank share of a signal
The rank share SHALL compare the intensity of a signal with the intensities of the signals of the
same source seen in the window. The intensity SHALL be the count of the signal over the days that
count for its strength, divided by the number of these days. The rank share SHALL be the part of
these signals with a lower intensity, plus half of the part with the same intensity, the signal
itself included. A count MUST NOT be compared with a count of another source.

#### Scenario: Source where every count is the same
- **WHEN** three signals of the source `alert` each count 1 on each day seen, and are seen on 5, 3 and 1 of the last 7 days
- **THEN** each has a rank share of one half, and their strengths are 59, 47 and 36

#### Scenario: Same count over the window, another intensity
- **WHEN** two signals are the only two of their source, A seen on 6 days with a count of 1 each day and B seen on 2 days with a count of 3 each day
- **THEN** the strength of B is 56 and the strength of A is 49

#### Scenario: Alone in its source
- **WHEN** a signal is the only signal of its source seen in the window
- **THEN** its rank share is one half

### Requirement: Penalty of a declined signal
The number of declines of a signal SHALL be the declines of its fingerprint plus the declines of
its family key. The number of declines of a family SHALL be the declines of its key. For a signal
or a family that is back after a merge with the reason `persistent`, the number SHALL be 0: the
crew took it since its declines.

#### Scenario: Declined once
- **WHEN** a signal alone in its source was declined once and is seen on each of the 7 days after the day of its decline
- **THEN** its strength is 35

#### Scenario: Declined twice
- **WHEN** the same signal was declined twice and is seen on each of the 7 days after the day of its last decline
- **THEN** its strength is 23

#### Scenario: Signal and family declined
- **WHEN** a signal was declined once and the key of its family was declined once
- **THEN** the signal carries `declines` = 2 and the family carries `declines` = 1

#### Scenario: Family key equal to the fingerprint
- **WHEN** a signal whose family key is its own fingerprint is declined once
- **THEN** the signal carries `declines` = 1

#### Scenario: Back after a merge
- **WHEN** a signal was declined twice, then its task was merged, and the outcome of the merge is `persistent`
- **THEN** `csb signal due --json` returns it with `reason` = `persistent` and `declines` = 0

#### Scenario: Declined again after the merge
- **WHEN** this signal is declined once more after the merge
- **THEN** it carries `declines` = 3
