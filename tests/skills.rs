//! `csb skills sync`: output `out/`, skills named by the registry, replacement by `local/`,
//! contract, generated routines, variables, links.

mod common;

use common::{Root, FIXTURES};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

const SKILLS: &str = "skills";

fn put(r: &Root, rel: &str, text: &str) {
    let f = r.dir.join(rel);
    std::fs::create_dir_all(f.parent().unwrap()).unwrap();
    std::fs::write(f, text).unwrap();
}

fn out(r: &Root, rel: &str) -> String {
    std::fs::read_to_string(r.dir.join("out").join(rel)).unwrap()
}

fn sync(r: &Root) -> serde_json::Value {
    r.json(&["skills", "sync", "--json"])
}

/// Writes `local/residents.json`, merged with the test registry.
fn local_registry(r: &Root, json: &str) {
    put(r, "local/residents.json", json);
}

/// Adds keys to the test config.
fn set_config(r: &Root, extra: serde_json::Value) {
    let path = r.dir.join("config.json");
    let mut cfg: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    for (k, v) in extra.as_object().unwrap() {
        cfg[k] = v.clone();
    }
    std::fs::write(&path, cfg.to_string()).unwrap();
}

/// Files under `dir`, relative, sorted.
fn files(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![PathBuf::new()];
    while let Some(rel) = stack.pop() {
        for e in std::fs::read_dir(dir.join(&rel)).unwrap().flatten() {
            let child = rel.join(e.file_name());
            if e.path().is_dir() {
                stack.push(child);
            } else {
                out.push(child);
            }
        }
    }
    out.sort();
    out
}

fn names(dir: &Path) -> Vec<String> {
    let mut out: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    out.sort();
    out
}

#[test]
fn output_follows_the_registry_without_private_data() {
    let r = Root::new("skills-identical");
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join(FIXTURES);
    common::copy_dir(&src.join("routines"), &r.dir.join("routines"));
    let rep = sync(&r);
    assert_eq!(rep["replaced"], serde_json::json!([]));
    let base = src.join("skills");
    let made = r.dir.join("out/skills");
    assert_eq!(files(&base), files(&made), "same skills");
    for rel in files(&base) {
        assert_eq!(
            std::fs::read(base.join(&rel)).unwrap(),
            std::fs::read(made.join(&rel)).unwrap(),
            "skills/{} identical byte for byte",
            rel.display()
        );
    }
    let registry: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(src.join("residents.json")).unwrap())
            .unwrap();
    let mut routines: Vec<String> = registry["residents"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| format!("{}.md", a["routine"].as_str().unwrap()))
        .collect();
    routines.sort();
    assert_eq!(names(&r.dir.join("out/routines")), routines);
    assert_eq!(
        out(&r, "routines/captain-watch.md"),
        std::fs::read_to_string(src.join("routines/captain-watch.md")).unwrap(),
        "own file served as is"
    );
    let generated = out(&r, "routines/sentinel-watch.md");
    assert!(
        generated.starts_with("You run one pass of the resident `sentinel`."),
        "{generated}"
    );
    assert!(generated.contains("lock pass:sentinel-watch"));
}

#[test]
fn second_run_changes_nothing_and_files_are_read_only() {
    let r = Root::new("skills-idempotent");
    let first = sync(&r);
    assert!(first["written"]
        .as_array()
        .unwrap()
        .contains(&"out/skills/captain/SKILL.md".into()));
    let file = r.dir.join("out/skills/captain/SKILL.md");
    let meta = std::fs::metadata(&file).unwrap();
    assert_eq!(meta.permissions().mode() & 0o777, 0o444, "read-only");
    let before = meta.modified().unwrap();
    std::thread::sleep(std::time::Duration::from_millis(20));
    let second = sync(&r);
    assert_eq!(second["written"], serde_json::json!([]));
    assert_eq!(second["removed"], serde_json::json!([]));
    assert_eq!(
        std::fs::metadata(&file).unwrap().modified().unwrap(),
        before,
        "modification date unchanged"
    );
    assert!(r.ok(&["skills", "sync"]).contains("out/ up to date"));
}

#[test]
fn skill_no_longer_named_disappears_from_out() {
    let r = Root::new("skills-removed");
    put(&r, &format!("{SKILLS}/old/SKILL.md"), "# Old\n");
    put(&r, &format!("{SKILLS}/old/annex.md"), "annex\n");
    put(&r, &format!("{SKILLS}/unused/SKILL.md"), "# Unused\n");
    local_registry(
        &r,
        r#"{"residents": [{"id": "sweeper", "icon": "x", "skill": "old",
            "routine": "sweeper-watch", "notes_signals": true}]}"#,
    );
    sync(&r);
    assert!(r.dir.join("out/skills/old/annex.md").is_file());
    assert!(
        !r.dir.join("out/skills/sweeper").exists(),
        "base skill not named"
    );
    assert!(
        !r.dir.join("out/skills/unused").exists(),
        "skill named by nobody"
    );
    std::fs::remove_file(r.dir.join("local/residents.json")).unwrap();
    let rep = sync(&r);
    assert!(!r.dir.join("out/skills/old").exists());
    assert!(r.dir.join("out/skills/sweeper/SKILL.md").is_file());
    assert_eq!(rep["removed"].as_array().unwrap().len(), 2, "{rep}");
}

#[test]
fn private_skill_under_another_name_receives_the_contract() {
    let r = Root::new("skills-contract");
    put(
        &r,
        &format!("{SKILLS}/contract/SKILL.md"),
        "---\nname: contract\n---\n\n# Contract\n",
    );
    put(
        &r,
        &format!("{SKILLS}/unblocker/SKILL.md"),
        "# Base unblocker\n",
    );
    put(
        &r,
        &format!("local/{SKILLS}/queue-driver/SKILL.md"),
        "---\nname: queue-driver\n---\n\n# Private\n",
    );
    local_registry(
        &r,
        r#"{"residents": [{"id": "unblocker", "icon": "x", "skill": "queue-driver",
            "routine": "unblocker-watch", "pr_pass": "unblock"}], "contract": "contract"}"#,
    );
    sync(&r);
    assert_eq!(
        out(&r, "skills/queue-driver/SKILL.md"),
        "---\nname: queue-driver\n---\n\n# Contract\n\n# Private\n"
    );
    assert!(!r.dir.join("out/skills/unblocker").exists());
    assert!(!r.dir.join("out/skills/pr-driver").exists());
    assert_eq!(
        out(&r, "skills/contract/SKILL.md"),
        "---\nname: contract\n---\n\n# Contract\n"
    );
}

#[test]
fn local_file_replaces_and_is_listed_but_never_git() {
    let r = Root::new("skills-replaced");
    put(
        &r,
        &format!("local/{SKILLS}/pr-driver/SKILL.md"),
        "# Private\n",
    );
    put(&r, ".git/HEAD", "ref: refs/heads/main\n");
    put(&r, ".git/config", "[core]\n");
    put(&r, "local/.git/HEAD", "ref: refs/heads/main\n");
    put(&r, "local/.git/config", "[core]\n");
    let rep = sync(&r);
    assert_eq!(out(&r, "skills/pr-driver/SKILL.md"), "# Private\n");
    assert_eq!(
        rep["replaced"],
        serde_json::json!([format!("{SKILLS}/pr-driver/SKILL.md")])
    );
    assert!(r
        .ok(&["skills", "sync"])
        .contains("skills/pr-driver/SKILL.md"));
}

#[test]
fn registry_without_contract_adds_nothing() {
    let r = Root::new("skills-no-contract");
    put(&r, &format!("{SKILLS}/contract/SKILL.md"), "# Contract\n");
    put(&r, &format!("{SKILLS}/captain/SKILL.md"), "# A\n");
    sync(&r);
    assert_eq!(out(&r, "skills/captain/SKILL.md"), "# A\n");
}

#[test]
fn unknown_contract_exits_with_code_2() {
    let r = Root::new("skills-unknown-contract");
    local_registry(&r, r#"{"residents": [], "contract": "absent"}"#);
    let o = r.run(&["skills", "sync"]);
    assert_eq!(o.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&o.stderr).contains("absent"));
}

#[test]
fn missing_skill_exits_with_code_2() {
    let r = Root::new("skills-missing");
    local_registry(
        &r,
        r#"{"residents": [{"id": "lookout", "icon": "x", "skill": "absent",
            "routine": "lookout-watch", "notes_signals": true}]}"#,
    );
    let o = r.run(&["skills", "sync"]);
    assert_eq!(o.status.code(), Some(2));
    let err = String::from_utf8_lossy(&o.stderr);
    assert!(err.contains("lookout") && err.contains("absent"), "{err}");
}

#[test]
fn routines_are_generated_from_the_template() {
    let r = Root::new("skills-routines");
    std::fs::write(
        r.dir.join("residents.json"),
        r#"{"residents": [{"id": "captain", "icon": "x"}, {"id": "lookout", "icon": "y"}]}"#,
    )
    .unwrap();
    sync(&r);
    let captain = out(&r, "routines/captain.md");
    let lookout = out(&r, "routines/lookout.md");
    assert_ne!(captain, lookout);
    assert_eq!(
        captain.replace("captain", "X"),
        lookout.replace("lookout", "X"),
        "same text but the values"
    );
    assert_eq!(
        names(&r.dir.join("out/routines")),
        ["captain.md", "lookout.md"]
    );
    put(&r, "local/routines/lookout.md", "Own routine.\n");
    sync(&r);
    assert_eq!(out(&r, "routines/lookout.md"), "Own routine.\n");
    put(
        &r,
        "local/prompts/routine.md",
        "Private template of {agent}.\n",
    );
    let rep = sync(&r);
    assert_eq!(
        out(&r, "routines/captain.md"),
        "Private template of captain.\n"
    );
    assert!(rep["replaced"]
        .as_array()
        .unwrap()
        .contains(&"prompts/routine.md".into()));
}

#[test]
fn vars_are_replaced_in_assembled_files() {
    let r = Root::new("skills-vars");
    put(
        &r,
        &format!("{SKILLS}/captain/SKILL.md"),
        "rebase on `{main_branch}`; jq '{id, title}'; {unknown}\n",
    );
    put(&r, "routines/captain-watch.md", "For {person}.\n");
    set_config(
        &r,
        serde_json::json!({"vars": {"main_branch": "develop", "person": "P"}}),
    );
    sync(&r);
    assert_eq!(
        out(&r, "skills/captain/SKILL.md"),
        "rebase on `develop`; jq '{id, title}'; {unknown}\n"
    );
    assert_eq!(out(&r, "routines/captain-watch.md"), "For P.\n");
    set_config(&r, serde_json::json!({"vars": {"Base-Branch": "x"}}));
    let o = r.run(&["skills", "sync"]);
    assert_eq!(o.status.code(), Some(2), "invalid variable name");
    assert!(String::from_utf8_lossy(&o.stderr).contains("Base-Branch"));
}

#[test]
fn links_in_skills_dir() {
    let r = Root::new("skills-links");
    put(&r, &format!("{SKILLS}/old/SKILL.md"), "# Old\n");
    local_registry(
        &r,
        r#"{"residents": [{"id": "sweeper", "icon": "x", "skill": "old",
            "routine": "sweeper-watch", "notes_signals": true}]}"#,
    );
    let harness = r.dir.join("harness");
    let other = std::env::temp_dir().join(format!(
        "csb-other-project-{}",
        r.dir.file_name().unwrap().to_string_lossy()
    ));
    std::fs::create_dir_all(other.join("local-testing")).unwrap();
    std::fs::create_dir_all(harness.join("skipper")).unwrap();
    std::fs::write(harness.join("skipper/SKILL.md"), "real\n").unwrap();
    std::os::unix::fs::symlink(
        r.dir.join(SKILLS).join("pr-driver"),
        harness.join("pr-driver"),
    )
    .unwrap();
    std::os::unix::fs::symlink(other.join("local-testing"), harness.join("local-testing")).unwrap();
    let mut decl = r.test_harness();
    decl["harness"]["skills_dir"] = harness.display().to_string().into();
    r.set_harness(decl);

    let o = r.run(&["skills", "sync", "--json"]);
    assert_eq!(o.status.code(), Some(2), "real folder with the same name");
    assert!(String::from_utf8_lossy(&o.stderr).contains("skipper"));
    let rep: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(rep["conflicts"].as_array().unwrap().len(), 1, "{rep}");
    assert!(rep["links"]
        .as_array()
        .unwrap()
        .iter()
        .any(|l| l["skill"] == "pr-driver" && l["action"] == "replaced"));
    assert_eq!(
        std::fs::read_to_string(harness.join("skipper/SKILL.md")).unwrap(),
        "real\n",
        "real folder intact"
    );
    let out_skills = r.dir.join("out/skills");
    for s in ["pr-driver", "captain", "old"] {
        assert_eq!(
            std::fs::read_link(harness.join(s)).unwrap(),
            out_skills.join(s),
            "{s}"
        );
    }
    assert_eq!(
        std::fs::read_link(harness.join("local-testing")).unwrap(),
        other.join("local-testing"),
        "link of another project intact"
    );

    std::fs::remove_dir_all(harness.join("skipper")).unwrap();
    std::fs::remove_file(r.dir.join("local/residents.json")).unwrap();
    let rep = sync(&r);
    assert!(
        std::fs::symlink_metadata(harness.join("old")).is_err(),
        "link to a skill no longer named deleted"
    );
    assert_eq!(
        std::fs::read_link(harness.join("skipper")).unwrap(),
        out_skills.join("skipper")
    );
    assert!(harness.join("local-testing").exists());
    let actions: Vec<(String, String)> = rep["links"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| {
            (
                l["skill"].as_str().unwrap().into(),
                l["action"].as_str().unwrap().into(),
            )
        })
        .collect();
    assert!(
        actions.contains(&("old".into(), "removed".into())),
        "{actions:?}"
    );
    assert!(
        actions.contains(&("skipper".into(), "created".into())),
        "{actions:?}"
    );
    std::fs::remove_dir_all(&other).unwrap();
}

#[test]
fn without_skills_dir_only_out_is_written() {
    let r = Root::new("skills-no-dir");
    let rep = sync(&r);
    assert_eq!(rep["links"], serde_json::json!([]));
    assert!(r.dir.join("out/skills/captain/SKILL.md").is_file());
}
