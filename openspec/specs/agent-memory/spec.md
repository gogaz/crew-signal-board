# agent-memory Specification

## Purpose

Give each agent a memory inside the board for what it knows that is tied to no task and no signal:
one entry per key, replaced and never appended, with its history, visible and editable by the
operator, and forgotten when nobody renews it.

## Requirements

### Requirement: Write a memory entry
`csb memory set <key> --body <text>` SHALL record a new version of the entry `(agent, key)`, with the
author and the date. The key SHALL have no space and 120 characters at most; the text SHALL have
2,000 characters at most. A text equal to the current one, with the same expiry, MUST NOT record a
version.

#### Scenario: Agent remembers
- **WHEN** the agent `lookout` runs `csb memory set note-issues --body "The operator wants one issue per module."`
- **THEN** `csb memory get note-issues --agent lookout` prints this text

#### Scenario: Replaced, not appended
- **WHEN** the agent writes the same key twice with two texts
- **THEN** `get` prints the second text only, and `csb memory history note-issues --agent lookout` prints both

### Requirement: Owner of a memory
The agent of an entry SHALL be `--agent`, otherwise the author. It SHALL be a resident of the
registry or `skipper-<id>` of an existing epic. Only the agent itself or the operator (`board`,
`operator`, `cli`) SHALL write its entries; another author SHALL exit with code 2.

#### Scenario: Another agent writes
- **WHEN** the agent `reviewer` runs `csb memory set x --agent lookout --body "y"`
- **THEN** csb exits with code 2 and writes nothing

### Requirement: Knowledge that belongs to a task or a signal
`csb memory set` SHALL refuse with code 2 a key equal to the fingerprint of a task, to the
fingerprint of a signal, or to a family key, and the message SHALL name the command to use instead.

#### Scenario: Key of a signal
- **WHEN** an agent writes the memory key `sentry:A-1` and a signal carries this fingerprint
- **THEN** csb exits with code 2 and the message names `csb signal annotate`

### Requirement: Read the memory
Every agent SHALL read every memory. `csb memory get <key>` SHALL print the current text, and exit
with code 1 when the entry does not exist, is removed or is expired. `csb memory list` SHALL list
the current entries (`--agent` filter, `--json`). `csb memory search <text>` SHALL list the current
entries whose key or text contains the text, without regard to ASCII case.

#### Scenario: Shared reading
- **WHEN** the agent `reviewer` runs `csb memory get note-issues --agent lookout`
- **THEN** csb prints the entry of `lookout`

#### Scenario: Search
- **WHEN** an agent runs `csb memory search lint`
- **THEN** csb lists the current entries of every agent whose key or text contains "Lint"

### Requirement: Forget
`csb memory rm <key>` SHALL record an empty version: the entry leaves `get` and `list` and stays in
the history. `--expires <date|Nd>` SHALL set an expiry date; an expired entry SHALL leave `get` and
`list` and stay in the history. An entry not written for 60 days SHALL be stale: `list` SHALL mark
it, and `list --stale` SHALL list only the stale entries.

#### Scenario: Expiry
- **WHEN** an agent writes an entry with `--expires 7d` and eight days pass
- **THEN** `csb memory get` exits with code 1 and `csb memory history` still prints the entry

#### Scenario: Stale entry
- **WHEN** an entry was last written 61 days ago
- **THEN** `csb memory list --stale` lists it

### Requirement: Memory tab on the page
The page SHALL offer a tab "Memory" with one row per current entry: agent, key, first line of the
text, date, and a mark for a stale entry or an expiry date. The filter by agent and the text filter
of the board SHALL apply. A click SHALL show the full text and its history. The operator SHALL be able
to edit or remove an entry through `POST /api/memory` and `POST /api/memory/remove`, author `board`,
with the checks of the other POST routes. Every text SHALL be rendered as text or by `fmt()`.

#### Scenario: Operator corrects a memory
- **WHEN** the operator edits the entry `note-issues` of `lookout` on the page
- **THEN** a new version of author `board` is recorded, and `csb memory get note-issues --agent lookout` prints the new text

#### Scenario: Third-party site
- **WHEN** a third-party site sends `POST /api/memory` without an exact `Origin` or without the token
- **THEN** the server answers 403 and no version is recorded

### Requirement: Backup of the memory
The memory entries and their history SHALL enter the backup (`csb backup`).

#### Scenario: Restore
- **WHEN** the operator restores a backup
- **THEN** `csb memory list` returns the backed-up current entries

### Requirement: Read from a routine
`csb memory get`, `csb memory history` and `csb memory list --agent` SHALL accept the routine of a
resident as the agent, and SHALL then read the memory of this resident. A name that is a resident id
SHALL designate this resident, even when another resident has a routine of this name. The output
SHALL name the resident id. Any other unknown agent SHALL still exit with code 2.

#### Scenario: Routine reads its memory
- **WHEN** a session with `CSB_AGENT=captain-pass` (a routine of `captain`) runs `csb memory get note-issues`
- **THEN** csb prints the entry `note-issues` of `captain`

#### Scenario: Routine named by the option
- **WHEN** an agent runs `csb memory list --agent captain-pass`
- **THEN** csb lists the entries of `captain`

#### Scenario: Missing entry
- **WHEN** a session with `CSB_AGENT=captain-pass` runs `csb memory get absent`
- **THEN** csb exits with code 1 and the message names `captain`

#### Scenario: Unknown agent
- **WHEN** an agent runs `csb memory get note-issues --agent ghost`
- **THEN** csb exits with code 2

#### Scenario: Unsigned write from a routine
- **WHEN** a session with `CSB_AGENT=captain-pass` runs `csb memory set x --body "y"` without `--author`
- **THEN** csb exits with code 2 and writes nothing
