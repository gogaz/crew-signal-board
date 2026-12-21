# private-overlay Specification

## Purpose

Separate what is true for any project from what belongs to one person: a private folder `local/`,
outside git, replaces or completes the files of the base without modifying them.

## Requirements

### Requirement: Optional private folder
csb SHALL read a folder `local/` under the root when it exists. Without this folder, csb SHALL use the
files of the base alone. The folder `local/` SHALL be ignored by git.

#### Scenario: No private folder
- **WHEN** the root has no folder `local/`
- **THEN** each command of csb uses the files of the base

### Requirement: Private config
When `local/config.json` exists, csb SHALL read this file in place of `config.json`, as a whole. csb
MUST NOT merge the two files. An invalid `local/config.json` SHALL exit with code 2 and its path.

#### Scenario: Private config present
- **WHEN** `config.json` gives the port 8737 and `local/config.json` gives the port 9000
- **THEN** `csb serve` listens on port 9000

#### Scenario: Invalid private config
- **WHEN** `local/config.json` is not valid JSON
- **THEN** csb exits with code 2 and cites `local/config.json`

### Requirement: Private file added
A file present under `local/` and absent at the same path under the root SHALL belong to the root like
a file of the base: skill, routine, collector or collector data.

#### Scenario: Private routine
- **WHEN** `local/routines/private-pass.md` exists and a resident of the registry has `routine: "private-pass"`
- **THEN** the manual launch of this resident follows the text of this file

### Requirement: Private file at the same path
When a file exists at the same relative path under the root and under `local/`, csb SHALL use the file
of `local/` alone, as a whole. This rule SHALL apply to a file of a skill, a routine, a template of
`prompts/`, a collector declaration and its executable. csb MUST NOT modify the file of the base, and
MUST NOT mix the two texts. The registry of residents follows its own merge rule.

#### Scenario: Template replaced
- **WHEN** `local/prompts/pawn.md` exists and the operator launches a pawn
- **THEN** the prompt of the pawn is rendered from `local/prompts/pawn.md`, and contains no line that belongs to `prompts/pawn.md`

#### Scenario: No private file
- **WHEN** `local/prompts/pawn.md` does not exist
- **THEN** the prompt of the pawn is rendered from `prompts/pawn.md`

#### Scenario: Collector declaration replaced
- **WHEN** `collectors/demo.json` exists in the base and in `local/`, with two different `timeout_s`
- **THEN** `csb collect demo` applies the `timeout_s` of `local/`

### Requirement: Visible replacements
`csb skills sync` SHALL list each file of the base that a file of `local/` replaces, on its output and
in its `--json` report.

#### Scenario: Skill replaced
- **WHEN** `local/skills/unblocker/SKILL.md` exists
- **THEN** `csb skills sync` cites `skills/unblocker/SKILL.md` as replaced
