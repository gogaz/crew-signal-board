# routines Specification

## Purpose

Give each scheduled pass the same instruction, written once: the start and the end of a pass are
steps of the engine, the same for all the residents.

## Requirements

### Requirement: Generated instruction
`csb skills sync` SHALL write `out/routines/<routine>.md` for each resident of the registry, by
rendering the template `prompts/routine.md` with the variables `{agent}`, `{routine}` and `{skill}`.
The field `routine` of a resident SHALL default to its `id`. The template SHALL follow the rule of
`local/`: `local/prompts/routine.md` replaces it.

#### Scenario: Two residents, one instruction
- **WHEN** the registry carries `captain` and `lookout` without a field `routine`
- **THEN** `out/routines/captain.md` and `out/routines/lookout.md` exist and differ only by the values of the three variables

#### Scenario: Named routine
- **WHEN** a resident carries `"routine": "nightly-unblock"`
- **THEN** csb writes `out/routines/nightly-unblock.md`, and the lock of its pass is `pass:nightly-unblock`

### Requirement: Instruction specific to a resident
When `routines/<routine>.md` exists, in the base or in `local/`, csb SHALL serve this file instead
of the generated instruction.

#### Scenario: Private file kept
- **WHEN** `local/routines/nightly-watch.md` exists
- **THEN** `out/routines/nightly-watch.md` has the text of this file, without any line of the template

### Requirement: Steps of a pass in the instruction
The template `prompts/routine.md` SHALL carry, in this order: the lock of the pass, the reading of
the answers of the operator, the launch of the skill of the resident, the report, the line of the
activity feed and the release of the lock. It MUST NOT carry a rule specific to a resident.

#### Scenario: Scheduled pass
- **WHEN** a scheduled pass follows `out/routines/captain.md`
- **THEN** its first command is `csb --author captain lock pass:captain`, and its last write is `csb --author captain pass captain`

### Requirement: Instruction of the skipper rendered once
The instruction of a pass of the skipper SHALL be the template `prompts/skipper.md`, rendered at
launch with the variables of the engine, in a single pass.

#### Scenario: Value that contains a variable
- **WHEN** `vars` carries `note: "run {board} list"` and `prompts/skipper.md` contains `{note}`
- **THEN** the prompt of the skipper contains the text `run {board} list`, without replacement of `{board}`
