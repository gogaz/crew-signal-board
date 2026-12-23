//! Scenario guard: each scenario of `openspec/specs/` has a test that names it with the comment
//! `// spec: <capability> / <requirement> / <scenario>`, or a line in the list of exceptions. A
//! marker or a line that names no scenario fails too. An open change of `openspec/changes/` adds its
//! scenarios and frees the requirements that it rewrites. The rules: docs/TESTS.md, section
//! "Scenarios and tests".

use std::collections::HashSet;
use std::path::{Path, PathBuf};

const MARKER: &str = "// spec: ";
const EXCEPTIONS: &str = "tests/fixtures/untested-scenarios.txt";

/// One requirement of a spec file. `section` is its `##` title in upper case, or `FROM` and `TO` for
/// the two names of a renamed requirement. `name` starts with the capability.
struct Requirement {
    section: String,
    name: String,
    scenarios: Vec<String>,
}

fn read(p: &Path) -> String {
    std::fs::read_to_string(p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))
}

/// Files of `dir` with this extension, sorted, without the symbolic links.
fn files(dir: &Path, extension: &str, recursive: bool) -> Vec<PathBuf> {
    let list = std::fs::read_dir(dir).unwrap_or_else(|e| panic!("{}: {e}", dir.display()));
    let mut out = Vec::new();
    for e in list {
        let p = e.unwrap().path();
        if p.is_symlink() {
            continue;
        }
        if p.is_dir() {
            if recursive {
                out.extend(files(&p, extension, true));
            }
        } else if p.extension().is_some_and(|x| x == extension) {
            out.push(p);
        }
    }
    out.sort();
    out
}

fn relative(root: &Path, p: &Path) -> String {
    p.strip_prefix(root).unwrap().display().to_string()
}

/// Requirements of the spec files below `dir`. A title that the guard cannot read is a finding.
fn requirements(root: &Path, dir: &Path, found: &mut Vec<String>) -> Vec<Requirement> {
    let mut out: Vec<Requirement> = Vec::new();
    for file in files(dir, "md", true) {
        let place = relative(root, &file);
        if !file.ends_with("spec.md") {
            found.push(format!("{place}: a spec file has the name spec.md"));
            continue;
        }
        let capability = relative(dir, file.parent().unwrap());
        let first = out.len();
        let mut section = String::new();
        for (i, line) in read(&file).lines().enumerate() {
            let line = line.trim_end();
            let mut add = |section: &str, name: &str| {
                out.push(Requirement {
                    section: section.to_string(),
                    name: format!("{capability} / {}", name.trim()),
                    scenarios: Vec::new(),
                })
            };
            if let Some(title) = line.strip_prefix("## ") {
                section = title.trim().to_uppercase();
            } else if let Some(name) = line.strip_prefix("### Requirement: ") {
                add(&section, name);
            } else if let Some((side, name)) = renamed(&section, line) {
                add(side, name);
            } else if let (Some(title), Some(r)) = (
                line.strip_prefix("#### Scenario: "),
                out[first..].last_mut(),
            ) {
                r.scenarios.push(format!("{} / {}", r.name, title.trim()));
            } else if looks_like_title(line) {
                found.push(format!("{place}:{}: title not understood: {line}", i + 1));
            }
        }
    }
    out
}

/// Side and name of a line ``- FROM: `### Requirement: <name>` `` of a RENAMED section.
fn renamed<'a>(section: &str, line: &'a str) -> Option<(&'static str, &'a str)> {
    if !section.starts_with("RENAMED") {
        return None;
    }
    let line = line.trim_start_matches(['-', ' ']);
    let (side, rest) = match line.strip_prefix("FROM:") {
        Some(rest) => ("FROM", rest),
        None => ("TO", line.strip_prefix("TO:")?),
    };
    let title = rest.trim();
    let title = title.strip_prefix('`').unwrap_or(title);
    let name = title.strip_prefix("### Requirement: ")?;
    Some((side, name.strip_suffix('`').unwrap_or(name)))
}

fn looks_like_title(line: &str) -> bool {
    let squeezed = line.to_lowercase().replace(' ', "");
    line.starts_with("###") || squeezed.contains("#scenario:") || squeezed.contains("#requirement:")
}

/// Folders `specs/` of the open changes. None without `openspec/changes/`, as in the CI.
fn open_changes(root: &Path) -> Vec<PathBuf> {
    let changes = root.join("openspec/changes");
    if !changes.exists() {
        return Vec::new();
    }
    let list = std::fs::read_dir(&changes).unwrap();
    let mut out: Vec<PathBuf> = list
        .map(|e| e.unwrap().path())
        .filter(|p| !p.ends_with("archive"))
        .map(|p| p.join("specs"))
        .filter(|p| p.is_dir())
        .collect();
    out.sort();
    out
}

/// Markers of a file: line number and scenario. A malformed marker, or a marker of a Rust file above
/// no test that runs, is a finding and does not count.
fn markers(place: &str, text: &str, found: &mut Vec<String>) -> Vec<(usize, String)> {
    let lines: Vec<&str> = text.lines().map(str::trim).collect();
    let mut out = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        let n = i + 1;
        if let Some(title) = line.strip_prefix(MARKER) {
            if place.ends_with(".rs") && !above_a_test(&lines[n..]) {
                found.push(format!("{place}:{n}: marker above no test that runs"));
            } else {
                out.push((n, title.trim().to_string()));
            }
        } else if line.starts_with("//")
            && line
                .trim_start_matches(['/', '!', ' '])
                .to_lowercase()
                .starts_with("spec:")
        {
            found.push(format!("{place}:{n}: a marker starts with `{MARKER}`"));
        }
    }
    out
}

/// Only comments and attributes stand before the `fn`, with `#[test]` and without `#[ignore]`.
fn above_a_test(lines: &[&str]) -> bool {
    let head: Vec<&&str> = lines
        .iter()
        .take_while(|l| l.starts_with("//") || l.starts_with("#["))
        .collect();
    let ignored = |l: &str| {
        l.starts_with("#[ignore") || (l.starts_with("#[cfg_attr") && l.contains("ignore"))
    };
    lines.get(head.len()).is_some_and(|l| l.starts_with("fn "))
        && head.iter().any(|l| **l == "#[test]")
        && !head.iter().any(|l| ignored(l))
}

/// One line per missing or wrong link between the scenarios, the tests and the list of exceptions.
fn findings(root: &Path) -> Vec<String> {
    let mut found = Vec::new();
    let specs = requirements(root, &root.join("openspec/specs"), &mut found);
    let mut known: HashSet<String> = HashSet::new();
    for s in specs.iter().flat_map(|r| &r.scenarios) {
        if !known.insert(s.clone()) {
            found.push(format!("openspec/specs: two scenarios have the name {s}"));
        }
    }
    if known.is_empty() {
        found.push("openspec/specs: no scenario found".to_string());
    }

    let mut rewritten: HashSet<String> = HashSet::new();
    for change in open_changes(root) {
        let mut from = String::new();
        for r in requirements(root, &change, &mut found) {
            if r.section == "TO" {
                // The scenarios of a renamed requirement get their new name at the archive.
                for old in specs.iter().filter(|s| s.name == from) {
                    let titles = old.scenarios.iter().map(|s| &s[old.name.len()..]);
                    known.extend(titles.map(|t| format!("{}{t}", r.name)));
                }
            }
            if r.section == "FROM" {
                from = r.name.clone();
            }
            if r.section == "FROM"
                || r.section.starts_with("MODIFIED")
                || r.section.starts_with("REMOVED")
            {
                rewritten.insert(r.name);
            }
            known.extend(r.scenarios);
        }
    }

    let mut sources = files(&root.join("src"), "rs", true);
    sources.extend(files(&root.join("tests"), "rs", false));
    sources.push(root.join("tests/firefox_check.js"));
    let mut tested: HashSet<String> = HashSet::new();
    for file in sources {
        let place = relative(root, &file);
        for (n, title) in markers(&place, &read(&file), &mut found) {
            if !known.contains(&title) {
                found.push(format!("{place}:{n}: unknown scenario: {title}"));
            }
            tested.insert(title);
        }
    }

    let text = read(&root.join(EXCEPTIONS));
    let exceptions: Vec<&str> = text.lines().collect();
    for (i, line) in exceptions.iter().enumerate() {
        let place = format!("{EXCEPTIONS}:{}", i + 1);
        if !known.contains(*line) {
            found.push(format!("{place}: unknown scenario, remove: {line}"));
        } else if tested.contains(*line) {
            found.push(format!("{place}: scenario with a test, remove: {line}"));
        }
        if i > 0 && exceptions[i - 1] == *line {
            found.push(format!("{place}: line written twice, remove: {line}"));
        } else if i > 0 && exceptions[i - 1] > *line {
            found.push(format!("{place}: not in alphabetical order: {line}"));
        }
    }

    let exceptions: HashSet<&str> = exceptions.into_iter().collect();
    for r in specs.iter().filter(|r| !rewritten.contains(&r.name)) {
        for s in &r.scenarios {
            if !tested.contains(s) && !exceptions.contains(s.as_str()) {
                found.push(format!("no test: {MARKER}{s}"));
            }
        }
    }
    found
}

#[test]
fn each_scenario_has_a_test_or_an_exception() {
    let found = findings(Path::new(env!("CARGO_MANIFEST_DIR")));
    assert!(
        found.is_empty(),
        "scenarios and tests do not match. The rules: docs/TESTS.md, section \"Scenarios and \
         tests\".\n{}",
        found.join("\n")
    );
}

/// A small repo in a temporary folder, removed at the end of the test. Its spec `cap` holds the
/// scenarios `cap / Rule / One` and `cap / Rule / Two`.
struct Repo(PathBuf);

impl Repo {
    fn new(name: &str) -> Repo {
        let root = std::env::temp_dir().join(format!("csb-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let repo = Repo(root);
        repo.write(
            "openspec/specs/cap/spec.md",
            "# cap\n\n## Requirements\n\n### Requirement: Rule\nText.\n\n\
             #### Scenario: One\n- **WHEN** a\n\n#### Scenario: Two\n- **WHEN** b\n",
        );
        repo.write("src/main.rs", "fn main() {}\n");
        repo.write("tests/firefox_check.js", "");
        repo.write(EXCEPTIONS, "");
        repo
    }

    fn write(&self, file: &str, text: &str) {
        let p = self.0.join(file);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }

    /// Delta of the capability `cap` in the open change `demo`.
    fn delta(&self, text: &str) {
        self.write("openspec/changes/demo/specs/cap/spec.md", text);
    }

    fn findings(&self) -> Vec<String> {
        findings(&self.0)
    }
}

impl Drop for Repo {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A Rust test with these markers above it.
fn test_of(titles: &[&str]) -> String {
    let markers: String = titles.iter().map(|t| format!("{MARKER}{t}\n")).collect();
    format!("{markers}#[test]\nfn t() {{}}\n")
}

// spec: scenario-tests / Marker of a scenario / Test that covers two scenarios
#[test]
fn two_markers_above_one_test_count() {
    let repo = Repo::new("two-markers");
    repo.write(
        "tests/cli.rs",
        &test_of(&["cap / Rule / One", "cap / Rule / Two"]),
    );
    assert!(repo.findings().is_empty(), "{:?}", repo.findings());
    // In a module of `src/`, indented, with a comment and an attribute before the function.
    repo.write("tests/cli.rs", &test_of(&["cap / Rule / One"]));
    repo.write(
        "src/deep/mod.rs",
        "mod tests {\n    // spec: cap / Rule / Two\n    // Why.\n    #[test]\n    \
         #[should_panic]\n    fn t() {}\n}\n",
    );
    assert!(repo.findings().is_empty(), "{:?}", repo.findings());
}

// spec: scenario-tests / Marker of a scenario / Check of the page
#[test]
fn a_marker_of_the_page_test_counts() {
    let repo = Repo::new("page-marker");
    repo.write(
        "tests/firefox_check.js",
        "{\n  // spec: cap / Rule / One\n  // spec: cap / Rule / Two\n  check(1);\n}\n",
    );
    assert!(repo.findings().is_empty(), "{:?}", repo.findings());
}

// spec: scenario-tests / Marker of a scenario / Marker above no test
#[test]
fn a_marker_above_no_test_fails() {
    let repo = Repo::new("no-test");
    repo.write(EXCEPTIONS, "cap / Rule / One\ncap / Rule / Two\n");
    for below in [
        "fn helper() {}\n",
        "#[test]\n#[ignore]\nfn t() {}\n",
        "#[ignore = \"slow\"]\n#[test]\nfn t() {}\n",
        "#[test]\n#[cfg_attr(unix, ignore)]\nfn t() {}\n",
        "\n#[test]\nfn t() {}\n",
        "",
    ] {
        repo.write(
            "tests/cli.rs",
            &format!("use std::fs;\n// spec: cap / Rule / One\n{below}"),
        );
        assert_eq!(
            repo.findings(),
            ["tests/cli.rs:2: marker above no test that runs"],
            "{below}"
        );
    }
    repo.write("tests/cli.rs", "//spec: cap / Rule / One\n");
    assert_eq!(
        repo.findings(),
        ["tests/cli.rs:1: a marker starts with `// spec: `"]
    );
}

// spec: scenario-tests / Scenario without a test / New scenario without a test
#[test]
fn a_scenario_without_a_test_fails_with_its_marker() {
    let repo = Repo::new("untested");
    repo.write(EXCEPTIONS, "cap / Rule / One\n");
    assert_eq!(repo.findings(), ["no test: // spec: cap / Rule / Two"]);
}

// spec: scenario-tests / Scenario without a test / Private test
#[test]
fn a_private_test_does_not_count() {
    let repo = Repo::new("private");
    repo.write(EXCEPTIONS, "cap / Rule / One\n");
    repo.write("local/tests/own.rs", &test_of(&["cap / Rule / Two"]));
    std::os::unix::fs::symlink("../local/tests/own.rs", repo.0.join("tests/local_own.rs")).unwrap();
    assert_eq!(repo.findings(), ["no test: // spec: cap / Rule / Two"]);
}

// spec: scenario-tests / Marker of an unknown scenario / Renamed scenario
#[test]
fn a_marker_with_a_former_title_fails() {
    let repo = Repo::new("former-title");
    repo.write(EXCEPTIONS, "cap / Rule / One\ncap / Rule / Two\n");
    repo.write("tests/cli.rs", &test_of(&["cap / Rule / Former"]));
    assert_eq!(
        repo.findings(),
        ["tests/cli.rs:1: unknown scenario: cap / Rule / Former"]
    );
}

// spec: scenario-tests / Marker of an unknown scenario / Change in progress
// spec: scenario-tests / Scenario that an open change rewrites / Specs not archived
#[test]
fn a_marker_of_an_open_change_passes_until_the_change_is_absent() {
    let repo = Repo::new("in-progress");
    repo.write(EXCEPTIONS, "cap / Rule / One\ncap / Rule / Two\n");
    repo.write("tests/cli.rs", &test_of(&["cap / New rule / Three"]));
    let delta = "## ADDED Requirements\n### Requirement: New rule\n#### Scenario: Three\n";
    repo.delta(delta);
    assert!(repo.findings().is_empty(), "{:?}", repo.findings());

    // An archived change does not count, and the CI has no change at all.
    let unknown = ["tests/cli.rs:1: unknown scenario: cap / New rule / Three"];
    let changes = repo.0.join("openspec/changes");
    std::fs::remove_dir_all(changes.join("demo")).unwrap();
    repo.write("openspec/changes/archive/demo/specs/cap/spec.md", delta);
    assert_eq!(repo.findings(), unknown);
    std::fs::remove_dir_all(changes).unwrap();
    assert_eq!(repo.findings(), unknown);
}

// spec: scenario-tests / Scenario that an open change rewrites / Requirement removed by an open change
#[test]
fn a_requirement_that_an_open_change_rewrites_asks_for_no_test() {
    let repo = Repo::new("rewritten");
    assert_eq!(repo.findings().len(), 2, "both scenarios have no test");
    repo.delta("## REMOVED Requirements\n### Requirement: Rule\n**Reason**: Old.\n");
    assert!(repo.findings().is_empty(), "{:?}", repo.findings());

    repo.delta("## MODIFIED Requirements\n### Requirement: Rule\n#### Scenario: Three\n");
    repo.write("tests/cli.rs", &test_of(&["cap / Rule / Three"]));
    assert!(repo.findings().is_empty(), "{:?}", repo.findings());

    repo.delta(
        "## RENAMED Requirements\n- FROM: `### Requirement: Rule`\n\
         - TO: `### Requirement: Better rule`\n",
    );
    repo.write("tests/cli.rs", &test_of(&["cap / Better rule / One"]));
    assert!(repo.findings().is_empty(), "{:?}", repo.findings());

    // The other requirements still need their tests.
    repo.delta("## REMOVED Requirements\n### Requirement: Other\n");
    repo.write("tests/cli.rs", "");
    assert_eq!(repo.findings().len(), 2);
}

// spec: scenario-tests / List of exceptions / Exception that is no longer needed
#[test]
fn an_exception_with_a_test_fails() {
    let repo = Repo::new("stale");
    repo.write(EXCEPTIONS, "cap / Rule / One\ncap / Rule / Two\n");
    repo.write("tests/cli.rs", &test_of(&["cap / Rule / Two"]));
    assert_eq!(
        repo.findings(),
        [format!(
            "{EXCEPTIONS}:2: scenario with a test, remove: cap / Rule / Two"
        )]
    );
}

// spec: scenario-tests / List of exceptions / Exception of a removed scenario
#[test]
fn an_exception_without_a_scenario_fails() {
    let repo = Repo::new("removed");
    repo.write(
        EXCEPTIONS,
        "cap / Rule / Gone\ncap / Rule / One\ncap / Rule / Two\n",
    );
    assert_eq!(
        repo.findings(),
        [format!(
            "{EXCEPTIONS}:1: unknown scenario, remove: cap / Rule / Gone"
        )]
    );
}

#[test]
fn a_doubled_or_unsorted_exception_fails() {
    let repo = Repo::new("order");
    repo.write(
        EXCEPTIONS,
        "cap / Rule / Two\ncap / Rule / Two\ncap / Rule / One\n",
    );
    assert_eq!(
        repo.findings(),
        [
            format!("{EXCEPTIONS}:2: line written twice, remove: cap / Rule / Two"),
            format!("{EXCEPTIONS}:3: not in alphabetical order: cap / Rule / One"),
        ]
    );
}

#[test]
fn a_spec_that_the_guard_cannot_read_fails() {
    let repo = Repo::new("unreadable");
    let spec = "openspec/specs/cap/spec.md";
    repo.write(
        spec,
        "#### Scenario: Lost\n### Requirement: Rule\n### Scenario: Short\n#### scenario: Case\n",
    );
    assert_eq!(
        repo.findings(),
        [
            format!("{spec}:1: title not understood: #### Scenario: Lost"),
            format!("{spec}:3: title not understood: ### Scenario: Short"),
            format!("{spec}:4: title not understood: #### scenario: Case"),
            "openspec/specs: no scenario found".to_string(),
        ]
    );
    // Titles are read as they are, and each one is unique.
    let title = "A — `b` / \"c\"";
    repo.write(
        spec,
        &format!("### Requirement: Rule\n#### Scenario: {title}\n#### Scenario: {title}\n"),
    );
    repo.write(
        "tests/cli.rs",
        &test_of(&[&format!("cap / Rule / {title}")]),
    );
    assert_eq!(
        repo.findings(),
        [format!(
            "openspec/specs: two scenarios have the name cap / Rule / {title}"
        )]
    );
}

/// Block of an artifact in the project schema, read as text: the CI has no `openspec` command.
fn artifact(id: &str) -> String {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let schema = read(&root.join("openspec/schemas/csb/schema.yaml"));
    let start = format!("  - id: {id}\n");
    let (_, block) = schema.split_once(&start).expect("artifact of the schema");
    let end = block.find("\n  - id: ").or(block.find("\napply:"));
    block[..end.expect("end of the artifact")].to_string()
}

// spec: scenario-tests / Tests written with the proposal / Proposal without its tests
#[test]
fn the_tasks_of_a_proposal_require_its_tests() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let config = read(&root.join("openspec/config.yaml"));
    assert!(config.lines().any(|l| l == "schema: csb"), "default schema");
    let tasks = artifact("tasks");
    let (_, requires) = tasks.split_once("\n    requires:\n").unwrap();
    assert!(requires.lines().any(|l| l == "      - tests"), "{requires}");
    let tests = artifact("tests");
    assert!(
        tests.contains("    generates: \"tests/**/*.{rs,js}\"\n"),
        "{tests}"
    );
}

// spec: scenario-tests / Tests written with the proposal / Proposal waiting for the operator
#[test]
fn cargo_builds_no_test_of_a_proposal() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let repo = Repo::new("drafts");
    repo.write("Cargo.toml", &read(&root.join("Cargo.toml")));
    repo.write("tests/cli.rs", "");
    repo.write("openspec/changes/demo/tests/cli.rs", "does not compile");
    repo.write("openspec/changes/demo/tests/other.rs", "does not compile");
    let out = std::process::Command::new(env!("CARGO"))
        .args(["metadata", "--no-deps", "--offline", "--format-version=1"])
        .arg("--manifest-path")
        .arg(repo.0.join("Cargo.toml"))
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let targets: Vec<String> = json["packages"][0]["targets"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| relative(&repo.0, Path::new(t["src_path"].as_str().unwrap())))
        .collect();
    assert_eq!(targets, ["src/main.rs", "tests/cli.rs"]);
    // The page test is one fixed file.
    let make = read(&root.join("Makefile"));
    assert!(!make.contains("openspec"), "Makefile");
}
