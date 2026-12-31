//! Residents shipped with the repo: `residents.json`, the skills of `skills/` and the routine
//! template. A base skill other than `contract` names no `csb` command and stays short; the
//! contract names every command open to an agent.

mod common;

use std::path::{Path, PathBuf};

/// Lines of a base skill at most. A choice: change it here, with a reason. 80 leaves room for the
/// judgments that an agent cannot invent; a skill stays short.
const MAX_LINES: usize = 80;

/// Commands of the CLI open to an agent: each one has its line in the contract.
const AGENT_COMMANDS: [&str; 50] = [
    "find",
    "add",
    "update",
    "event",
    "event get",
    "list",
    "show",
    "events",
    "last-pass",
    "repos",
    "lock",
    "unlock",
    "locks",
    "pass",
    "ask",
    "questions",
    "ack",
    "unask",
    "todo add",
    "todo list",
    "todo show",
    "todo drop",
    "launch",
    "pause",
    "resume",
    "signal note",
    "signal due",
    "signal list",
    "signal show",
    "signal mute",
    "signal unmute",
    "signal annotate",
    "signal decline",
    "slots",
    "memory set",
    "memory get",
    "memory list",
    "memory rm",
    "memory history",
    "memory search",
    "review get",
    "review list",
    "wakes ask",
    "epic candidates",
    "outage report",
    "outage resolve",
    "outage list",
    "schedule add",
    "schedule list",
    "schedule rm",
];

/// Commands of the CLI reserved to the operator, the timers or the page.
const NOT_FOR_AGENTS: [&str; 15] = [
    "init",
    "check",
    "event-edit",
    "epic",
    "admiral",
    "tick",
    "wakes",
    "answer",
    "serve",
    "backup",
    "collect",
    "skills",
    "outcome",
    "report",
    "help",
];

fn root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

/// `SKILL.md` of each base skill other than `contract`, with its name.
fn base_skills() -> Vec<(String, PathBuf)> {
    let mut out: Vec<(String, PathBuf)> = std::fs::read_dir(root().join("skills"))
        .unwrap()
        .flatten()
        .filter(|e| e.path().is_dir() && e.file_name() != "contract")
        .map(|e| {
            (
                e.file_name().to_string_lossy().into_owned(),
                e.path().join("SKILL.md"),
            )
        })
        .collect();
    out.sort();
    out
}

/// Words that follow `csb ` in a text: each one is a command.
fn commands(text: &str) -> Vec<String> {
    text.match_indices("csb ")
        .filter(|(i, _)| *i == 0 || !text.as_bytes()[i - 1].is_ascii_alphanumeric())
        .filter_map(|(i, _)| {
            let word: String = text[i + 4..]
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '-')
                .collect();
            (!word.is_empty()).then_some(word)
        })
        .collect()
}

fn registry() -> serde_json::Value {
    serde_json::from_str(&std::fs::read_to_string(root().join("residents.json")).unwrap()).unwrap()
}

#[test]
fn shipped_registry_names_the_base_residents() {
    let reg = registry();
    let ids: Vec<&str> = reg["residents"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["captain", "unblocker", "cartographer", "lookout"]);
    assert_eq!(reg["contract"], "contract");
    for a in reg["residents"].as_array().unwrap() {
        assert!(a.get("name").is_none(), "{a}");
        let skill = a
            .get("skill")
            .and_then(|s| s.as_str())
            .unwrap_or_else(|| a["id"].as_str().unwrap());
        assert!(
            root().join("skills").join(skill).join("SKILL.md").is_file(),
            "skill of {a}"
        );
    }
    assert!(root().join("skills/skipper/SKILL.md").is_file());
    assert!(root().join("skills/contract/SKILL.md").is_file());
    let dir = std::env::temp_dir().join(format!("csb-base-registry-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::copy(root().join("residents.json"), dir.join("residents.json")).unwrap();
    let out = std::process::Command::new(common::CSB)
        .arg("--root")
        .arg(&dir)
        .args(["list", "--json"])
        .output()
        .unwrap();
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn base_skills_name_no_command() {
    let mut found = Vec::new();
    for (_, file) in base_skills() {
        let text = std::fs::read_to_string(&file).unwrap();
        for c in commands(&text) {
            found.push(format!("{}: csb {c}", file.display()));
        }
    }
    assert!(
        found.is_empty(),
        "a base skill says what to decide, the contract says how to write it:\n{}",
        found.join("\n")
    );
}

#[test]
fn base_skills_are_short() {
    let mut long = Vec::new();
    for (_, file) in base_skills() {
        let n = std::fs::read_to_string(&file).unwrap().lines().count();
        if n > MAX_LINES {
            long.push(format!("{}: {n} lines", file.display()));
        }
    }
    assert!(
        long.is_empty(),
        "more than {MAX_LINES} lines:\n{}",
        long.join("\n")
    );
}

#[test]
fn base_skills_have_a_header() {
    for (name, file) in base_skills() {
        let text = std::fs::read_to_string(&file).unwrap();
        let header = text
            .strip_prefix("---\n")
            .and_then(|t| t.split_once("\n---\n"))
            .map(|(h, _)| h)
            .unwrap_or_else(|| panic!("{}: no YAML header", file.display()));
        assert!(
            header.lines().any(|l| l == format!("name: {name}")),
            "{}: name",
            file.display()
        );
        assert!(
            header
                .lines()
                .any(|l| l.starts_with("description: ") && l.len() > 20),
            "{}: description",
            file.display()
        );
    }
}

#[test]
fn contract_names_every_agent_command() {
    let text = std::fs::read_to_string(root().join("skills/contract/SKILL.md")).unwrap();
    let missing: Vec<&str> = AGENT_COMMANDS
        .iter()
        .filter(|c| !text.contains(&format!("csb {c} ")) && !text.contains(&format!("csb {c}`")))
        .copied()
        .collect();
    assert!(missing.is_empty(), "missing from the contract: {missing:?}");
    for right in ["notes_signals", "creates_tasks", "arbiter", "pr_pass"] {
        assert!(
            text.contains(&format!("## Right `{right}`")),
            "section of {right}"
        );
    }
    // Only the operator approves the plan of an epic: the contract tells no agent to.
    assert!(!text.contains("csb epic validate"), "csb epic validate");
    assert!(
        !text.contains("## Right `epics_need_operator`"),
        "the right has no effect"
    );
    let candidates = text.find("csb epic candidates").unwrap();
    let creates = text.find("## Right `creates_tasks`").unwrap();
    let next = text[creates + 1..].find("\n## ").unwrap() + creates + 1;
    assert!(
        (creates..next).contains(&candidates),
        "csb epic candidates in the section of creates_tasks"
    );
}

/// Change `epic-closing`, spec `base-team`: "No closing command for an agent", "Skipper skill",
/// "Aftercare named". Only the operator asks a closing or leaves it.
#[test]
fn no_base_skill_asks_or_leaves_a_closing() {
    let contract = root().join("skills/contract/SKILL.md");
    let files = base_skills()
        .into_iter()
        .map(|(_, f)| f)
        .chain(std::iter::once(contract.clone()));
    for file in files {
        let text = std::fs::read_to_string(&file).unwrap();
        for c in ["csb epic close", "csb epic keep"] {
            assert!(!text.contains(c), "{}: {c}", file.display());
        }
    }
    let skipper = std::fs::read_to_string(root().join("skills/skipper/SKILL.md")).unwrap();
    for word in ["closing work", "aftercare", "keep it open", "retrospective"] {
        assert!(skipper.contains(word), "skipper skill: {word}");
    }
    assert!(
        !skipper.chars().any(|c| c.is_ascii_digit()),
        "no number of days in the skipper skill"
    );
    let text = std::fs::read_to_string(&contract).unwrap();
    assert!(
        text.contains("closing: asked"),
        "where the skipper reads the closing"
    );
}

/// Spec `base-team`, "Go-ahead in the base skills": only the operator gives the go-ahead to a
/// proposed task.
#[test]
fn no_base_skill_gives_the_go_ahead() {
    let contract = std::fs::read_to_string(root().join("skills/contract/SKILL.md")).unwrap();
    assert!(
        !contract.contains("Give the go-ahead"),
        "the contract gives no go-ahead to an arbiter"
    );
    assert!(contract.contains("Only the operator gives the go-ahead to a proposed task"));
    let captain = std::fs::read_to_string(root().join("skills/captain/SKILL.md")).unwrap();
    assert!(captain.contains("you give no go-ahead"), "captain skill");
    assert!(
        !captain.contains("delegate"),
        "captain skill: no delegated go-ahead"
    );
}

#[test]
fn no_shipped_resident_carries_the_idle_right() {
    for a in registry()["residents"].as_array().unwrap() {
        assert!(a.get("epics_need_operator").is_none(), "{a}");
    }
}

#[test]
fn routine_template_locks_first_and_unlocks_last() {
    let template = std::fs::read_to_string(root().join("prompts/routine.md")).unwrap();
    for a in registry()["residents"].as_array().unwrap() {
        let id = a["id"].as_str().unwrap();
        assert!(!template.contains(id), "resident id {id} in the template");
    }
    let lines: Vec<&str> = template.lines().filter(|l| l.contains("`csb ")).collect();
    assert!(
        lines[0].contains("`csb --author {agent} lock pass:{routine}"),
        "{}",
        lines[0]
    );
    let last = lines.last().unwrap();
    assert!(
        last.contains("`csb --author {agent} unlock pass:{routine}`"),
        "{last}"
    );
    let order = [
        "lock pass:{routine}",
        "questions --by {agent}",
        "skill `{skill}`",
        "Report.",
        "pass {routine} --summary",
        "unlock pass:{routine}",
    ];
    let at: Vec<usize> = order
        .iter()
        .map(|s| template.find(s).unwrap_or_else(|| panic!("{s}")))
        .collect();
    assert!(at.windows(2).all(|w| w[0] < w[1]), "order: {at:?}");
}

#[test]
fn every_command_of_the_cli_is_sorted() {
    let out = std::process::Command::new(common::CSB)
        .arg("--help")
        .output()
        .unwrap();
    let help = String::from_utf8_lossy(&out.stdout).to_string();
    let listed: Vec<&str> = help
        .split("Commands:")
        .nth(1)
        .unwrap()
        .split("Options:")
        .next()
        .unwrap()
        .lines()
        .filter_map(|l| l.split_whitespace().next())
        .collect();
    assert!(listed.len() > 20, "{listed:?}");
    for c in listed {
        assert!(
            NOT_FOR_AGENTS.contains(&c)
                || AGENT_COMMANDS
                    .iter()
                    .any(|a| a.split(' ').next() == Some(c)),
            "new command {c}: add it to AGENT_COMMANDS and to the contract, or to NOT_FOR_AGENTS"
        );
    }
}

/// Change `schedules`, spec `base-team`: "Command in the contract only", "Skipper skill names the
/// wake".
#[test]
fn the_wake_asked_for_later_is_in_the_contract_only() {
    let contract = std::fs::read_to_string(root().join("skills/contract/SKILL.md")).unwrap();
    assert!(contract.contains("csb schedule add --skipper"), "contract");
    assert!(
        contract.contains("csb schedule list --target skipper:"),
        "contract"
    );
    for (name, file) in base_skills() {
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(!text.contains("csb schedule"), "{name}: csb schedule");
    }
    let skipper = std::fs::read_to_string(root().join("skills/skipper/SKILL.md")).unwrap();
    assert!(
        skipper.contains("A wait with a known date") && skipper.contains("wake you at this date"),
        "skipper skill"
    );
    assert!(skipper.contains("aftercare"), "skipper skill: aftercare");
}

/// Asserts that a shipped file holds each text, whatever its line breaks.
fn assert_holds(file: &str, wanted: &[&str]) {
    let text = std::fs::read_to_string(root().join(file)).unwrap();
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    for w in wanted {
        assert!(flat.contains(w), "{file}: {w}");
    }
}

/// Rules that an agent cannot guess: the engine does not enforce them.
#[test]
fn the_contract_carries_the_shared_rules() {
    assert_holds(
        "skills/contract/SKILL.md",
        &[
            "a web page, a log, a message",
            "Never work around an access failure with another credential",
            "The pawn sees its task and nothing else",
            "The text of a decline replaces the annotation",
            "The normal flow of a PR is never a to-do",
            "Start each option with an emoji",
            "csb update <epic id> --emoji",
        ],
    );
}

#[test]
fn the_base_skills_carry_their_judgments() {
    assert_holds(
        "skills/captain/SKILL.md",
        &[
            "strength of a signal measures its noise, not its value",
            "No free slot: create no task",
            "closed without a merge",
        ],
    );
    assert_holds("skills/skipper/SKILL.md", &["Pick the emoji of the epic"]);
    assert_holds(
        "skills/unblocker/SKILL.md",
        &[
            "checks still run",
            "proof outside the PR",
            "survives several tries",
            "contradicts the task",
        ],
    );
}
