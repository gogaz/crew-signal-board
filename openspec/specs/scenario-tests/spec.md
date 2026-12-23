# scenario-tests Specification

## Purpose

Link each scenario of the specs to a test that runs, so that the expected behavior is checked and not
only written.

## Requirements

### Requirement: Marker of a scenario
A test SHALL name each scenario that it covers with a comment line
`// spec: <capability> / <requirement> / <scenario>`, with the exact titles of the spec. A test MAY
carry several markers, and several tests MAY name the same scenario. In a Rust file, the marker SHALL
stand above a test that `cargo test` runs.

#### Scenario: Test that covers two scenarios
- **WHEN** two markers stand above one Rust test
- **THEN** the guard counts both scenarios as tested

#### Scenario: Check of the page
- **WHEN** `tests/firefox_check.js` carries the marker of a scenario
- **THEN** the guard counts this scenario as tested

#### Scenario: Marker above no test
- **WHEN** a marker of a Rust file stands above a function that is not a test, or above an ignored test
- **THEN** `cargo test` fails and cites the file and the line of the marker

### Requirement: Scenario without a test
`cargo test` SHALL fail when a scenario of `openspec/specs/` has no marker and is not in the list of
exceptions. The failure SHALL give the marker to copy.

#### Scenario: New scenario without a test
- **WHEN** a change adds a scenario to a spec, without a marker and without an exception
- **THEN** `cargo test` fails and prints the full marker line of this scenario

#### Scenario: Private test
- **WHEN** only a private test of `local/tests/` names a scenario
- **THEN** the guard counts this scenario as not tested, on the machine of the operator as in the CI

### Requirement: Marker of an unknown scenario
`cargo test` SHALL fail when a marker names a scenario that is neither in `openspec/specs/` nor in an
open change of `openspec/changes/`.

#### Scenario: Renamed scenario
- **WHEN** a spec renames a scenario and the marker keeps the former title
- **THEN** `cargo test` fails and cites the file, the line and the unknown title

#### Scenario: Change in progress
- **WHEN** a marker names a scenario that only an open change adds
- **THEN** the check passes before the archive of this change

### Requirement: Scenario that an open change rewrites
The guard SHALL NOT ask for a test of a scenario of `openspec/specs/` while an open change modifies,
removes or renames its requirement. Without the folder `openspec/changes/`, as in the CI, the guard
SHALL read the specs alone.

#### Scenario: Requirement removed by an open change
- **WHEN** an open change removes a requirement and the tests of its scenarios are already deleted
- **THEN** the check passes before the archive of this change

#### Scenario: Specs not archived
- **WHEN** a commit holds the markers of a change and leaves out its specs
- **THEN** the check fails in the CI on the unknown scenarios

### Requirement: List of exceptions
The scenarios without a test SHALL be listed in one file of the repo, one per line, in alphabetical
order. `cargo test` SHALL fail on a line that names a tested scenario or an unknown scenario.

#### Scenario: Exception that is no longer needed
- **WHEN** a test gets the marker of a scenario that the list still holds
- **THEN** `cargo test` fails and cites the line to remove

#### Scenario: Exception of a removed scenario
- **WHEN** the list holds a scenario that left the specs
- **THEN** `cargo test` fails and cites the line to remove

### Requirement: Tests written with the proposal
The default OpenSpec schema of the project SHALL ask for the tests of a change before its tasks. The
tests SHALL be code in the folder of the change, one test at least per added or changed scenario, each
with its marker. They SHALL NOT run before the work on the change starts. A change without an added or
changed scenario SHALL need no test.

#### Scenario: Proposal without its tests
- **WHEN** a change has its proposal, its specs and its design, and no test
- **THEN** `openspec status` shows the tasks as blocked by `tests`

#### Scenario: Proposal waiting for the operator
- **WHEN** a change holds its tests and nobody started its work
- **THEN** `make check` does not run these tests
