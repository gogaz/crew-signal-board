# backup Specification

## Purpose
Copy the database off the machine, with at most one hour of loss, in a readable and diffable format,
without ever overwriting a local database by mistake.

## Requirements

### Requirement: Deterministic dump
`csb backup run` SHALL write to `backup/board.sql` a text SQL dump (schema, one `INSERT` line per
record, `user_version`) read in a single read transaction. The same content SHALL give the same file.

#### Scenario: Nothing changed
- **WHEN** `run` runs with no change since the last backup
- **THEN** `backup/board.sql` keeps the same content, and the backup command is not run

### Requirement: Careful pull
`csb backup restore <file>` SHALL load the file in memory with `ATTACH` forbidden, `integrity_check`,
`foreign_key_check` and a known schema. If the local database has tasks and differs, `restore` SHALL
refuse (code 2) unless `--force` is given. Before it overwrites, `restore` SHALL copy the database to
`backup/board-before-restore-<date>.db`.

#### Scenario: Forced pull
- **WHEN** the operator runs `csb backup restore <file> --force` on a different database
- **THEN** the copy of the old database exists before the new one is written

#### Scenario: File that is not a backup
- **WHEN** the operator runs `csb backup restore` on an SQL file that contains `ATTACH`
- **THEN** `restore` exits with code 2 and does not touch the database

### Requirement: Backup command
When the config has `backup.command`, a list of arguments, `csb backup run` SHALL run this command
after it writes the dump, without a shell, with standard input closed, and with `{file}` replaced by
the absolute path of the dump. `backup.timeout_s` SHALL bound the command (300 by default, from 1 to
3600). A non-zero exit code or an exceeded timeout SHALL make `run` exit with code 2 and the last line
of the standard error of the command.

#### Scenario: Copy to a folder
- **WHEN** `backup.command` is `["cp", "{file}", "/mnt/backups/board.sql"]` and the database changed
- **THEN** `/mnt/backups/board.sql` is identical to `backup/board.sql`, and `run` exits with code 0

#### Scenario: Failing command
- **WHEN** the backup command exits with code 1
- **THEN** `run` exits with code 2, and the next run runs the command again even without a database change

### Requirement: Optional backup
Without a `backup.command` key, `csb backup run` SHALL exit with code 0, say that no backup is
configured, and MUST NOT write a file or open an outage. `csb backup status` SHALL exit with code 0
when a command is configured and with code 1 otherwise. `make install` SHALL enable the backup timer
only when a command is configured.

#### Scenario: No backup wanted
- **WHEN** the config has no `backup` key
- **THEN** `csb backup run` exits with code 0 and writes nothing, and the page shows no outage

### Requirement: Empty database refused
`run` SHALL refuse (code 2) to replace a dump that contains tasks with the dump of a database without
tasks, unless `--force` is given.

#### Scenario: Empty database
- **WHEN** `board.db` has no task and `backup/board.sql` has some
- **THEN** `run` exits with code 2, does not modify `backup/board.sql` and does not run the command

### Requirement: Outage for a failed backup
A failed backup command SHALL open, or update, the outage `csb:backup`, with the reason for the
failure. A successful backup SHALL lift this outage.

#### Scenario: Destination unavailable then back
- **WHEN** the command fails at 10:00 and succeeds at 11:00
- **THEN** the page shows the outage `csb:backup` after 10:00, and no longer shows it after 11:00
