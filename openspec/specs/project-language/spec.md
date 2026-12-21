# project-language Specification

## Purpose

One language, English, for every shipped text, so that any reader can use and extend the project.
One project name, the same for the binary, the units and the sessions.

## Requirements

### Requirement: Texts in English
The page, the CLI help, the error messages, the text outputs, the templates of `prompts/` and the
files of `examples/` SHALL be in English. A private file of `local/` MAY be in another language.

#### Scenario: Usage error
- **WHEN** an agent runs `csb update 12 --state unknown`
- **THEN** the error message is in English and lists the valid states

#### Scenario: Private template in another language
- **WHEN** `local/prompts/pawn.md` is written in another language and the operator launches a pawn
- **THEN** the prompt of the pawn is this text, without any line of the English template

### Requirement: Name of the project and of the units
The project SHALL be named Crew Signal Board and its binary `csb`. The systemd units SHALL be
`csb.service`, `csb.socket`, `csb-admiral.service`, `csb-admiral.timer`, `csb-collect.service`,
`csb-collect.timer`, `csb-backup.service` and `csb-backup.timer`. The name of a launched session
SHALL start with `csb`.

#### Scenario: Installation
- **WHEN** the operator runs `make install`
- **THEN** `systemctl --user is-enabled csb.socket` answers `enabled`, and the command installs no unit whose name does not start with `csb`

#### Scenario: Session of a pawn
- **WHEN** csb launches a pawn on the task 12
- **THEN** the name of the session is `csb #12 pawn`

### Requirement: Language guard
`make check` SHALL fail when a shipped file contains a French accented letter or a French quotation mark outside a list of
exceptions kept in the test. The shipped files SHALL be the files of `src/`, `web/` (except
`web/vendor/`), `prompts/`, `systemd/`, `examples/`, `docs/`, `skills/`, `openspec/`, `tests/`,
`.claude/`, `.agents/` and the files at the root.

#### Scenario: Forgotten message in French
- **WHEN** `src/db.rs` contains a French error message with an accented letter
- **THEN** `cargo test` fails and cites the file and the line

#### Scenario: Wanted exception
- **WHEN** a test needs a non-English text to prove a behavior, for example a French template of `local/`
- **THEN** the test lists the file and the fragment in its exceptions, and the check passes
