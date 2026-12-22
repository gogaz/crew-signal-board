# crew-state Specification

## Purpose

Tell the operator at a glance whether the crew works, waits for its hours, is held back, or is
stopped, so that a quiet crew is never confused with a broken one.

## Requirements

### Requirement: State of the crew
The crew SHALL have one state, the first that applies: `asleep` (the tick is late), `off` (outside
the active hours), `awake` (an agent or a pawn runs), `held` (work waits and cannot start), `idle`
(any other case). `/api/board` SHALL carry the state and its reason. Computing it MUST NOT start a
process.

#### Scenario: Timer stopped
- **WHEN** no tick started in the last three periods of the tick
- **THEN** the state is `asleep`, whatever the hour

#### Scenario: Evening
- **WHEN** the tick runs on time and the hour is outside `wake.from` and `wake.to`
- **THEN** the state is `off`

#### Scenario: Pawn at work
- **WHEN** a pawn holds the lock of its task during the active hours
- **THEN** the state is `awake`

#### Scenario: Nothing waits
- **WHEN** the tick runs on time, no agent runs, and nothing waits
- **THEN** the state is `idle`

### Requirement: Work held back
The state `held` SHALL apply when no agent runs and one of these is true: the outage `login` is
open, a `ready` task that a pawn may take finds no free PR slot, or every pending wake is held. Its
reason SHALL name the cause, in this order.

#### Scenario: No free slot
- **WHEN** 15 of 15 PR slots are used, a `ready` task waits for its pawn, and no agent runs
- **THEN** the state is `held` and the reason names the PR slots

#### Scenario: Slots full with nothing to launch
- **WHEN** 15 of 15 PR slots are used, and no task and no wake waits
- **THEN** the state is `idle`

#### Scenario: Harness logged out
- **WHEN** the outage `login` is open and no agent runs
- **THEN** the state is `held` and the reason names the login

### Requirement: Crew line
The header SHALL show the state of the crew in one line, in every view: a mark, the state in words,
its reason or the agents that run, and the age of the last pass with work. The mark MUST NOT be the
only sign of the state. For `asleep`, the line SHALL name `csb-tick.timer`. A click on the line
SHALL open the feed.

#### Scenario: Idle crew
- **WHEN** the state is `idle` and the last pass with work ended 38 minutes ago
- **THEN** the line reads "Idle" and says that the last work was 38 minutes ago

#### Scenario: Stopped crew
- **WHEN** the state is `asleep`
- **THEN** the line stands out, reads "Asleep" and names `csb-tick.timer`

#### Scenario: Click
- **WHEN** the operator clicks the line in the view "Tasks"
- **THEN** the view "Agents" opens on "Activity & events"

### Requirement: Fresh state on an unchanged board
A change of state or of reason SHALL reach the page at its next poll, even when no row of the
database changed. A tick that changes neither MUST NOT make the page load the board again.

#### Scenario: Timer that stops
- **WHEN** the page is open, nothing writes on the board, and the tick becomes late
- **THEN** the line reads "Asleep" at the next poll

#### Scenario: Quiet tick
- **WHEN** a tick runs, writes no row and leaves the state as it is
- **THEN** the next poll answers that the board did not change
