# pr-health Specification

## Purpose
Keep the health scores written before the review pawns readable: in the database, in the backup and
in the history of their tasks.

## Requirements

### Requirement: Backup
The scores SHALL enter the backup (`csb backup`).

#### Scenario: Restore
- **WHEN** the operator restores a backup
- **THEN** `csb health get` returns the backed-up scores

### Requirement: Detail of a score on demand
The server SHALL answer `GET /api/health/<id>` with the score of this id and its detail, after the
checks of `Host` and of the token. The modal SHALL show a "Detail" link on a `health` event that
points to a score, and SHALL show the detail under the event after a click.

#### Scenario: Read the detail
- **WHEN** the operator clicks "Detail" on a `health` event
- **THEN** the page fetches `/api/health/<id>` and shows the detail, escaped, under the event

#### Scenario: Request without the token
- **WHEN** a request reaches `GET /api/health/3` without `X-Board-Token`
- **THEN** the server answers 403

### Requirement: Old scores are history
The scores written before the review pawns SHALL stay in the database, with their `health` events
in the history of their tasks. The engine MUST NOT write a new score. `csb health` SHALL exit with
code 2 and name `csb review`.

#### Scenario: Old command
- **WHEN** an agent runs `csb health set https://github.com/acme/app/pull/123 --sha abcdef1 --score 4 --reason "ok"`
- **THEN** csb exits with code 2, writes nothing, and the message names `csb review`

#### Scenario: Old event
- **WHEN** the operator opens a task that carries a `health` event written before the review pawns
- **THEN** the event shows its line, and "Detail" still shows the detail of the score
