# generic-engine Specification

## Purpose

Keep the engine valid for any project: no value that belongs to one person or one company in the
code, the templates and the installation files.

## Requirements

### Requirement: No personal default value
A key missing from `config.json` MUST NOT receive as a default an identifier of a person, a name of an
organization, a name of a repo, a branch, a file of a working repo or a path in the home folder of a
person. The engine SHALL read this value from the environment (`gh`, `git`), or leave the function
disabled.

#### Scenario: Minimal config
- **WHEN** `config.json` carries only the mandatory keys
- **THEN** no command launched by csb contains an identifier, an organization or a repo that the config does not name
