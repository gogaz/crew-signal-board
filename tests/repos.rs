//! Repo registry: default repo unchanged, guest repo reserved to the operator, pawn launched
//! in the repo folder, display, PR limit counted on each repo, implicit repo read
//! from git.

mod common;
use common::{wait_until, Root};
use std::path::Path;
use std::process::Command;

/// `git -C <dir> <args>`, which must succeed.
fn git(dir: &Path, args: &[&str]) {
    let st = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .status()
        .unwrap();
    assert!(st.success(), "git {args:?}");
}

/// Makes the root a git clone: remote `origin` (if given) and `origin/HEAD` to `head`
/// (if given).
fn clone_at(r: &Root, origin: Option<&str>, head: Option<&str>) {
    git(&r.dir, &["init", "-q"]);
    if let Some(url) = origin {
        git(&r.dir, &["remote", "add", "origin", url]);
    }
    if let Some(b) = head {
        let target = format!("refs/remotes/origin/{b}");
        git(
            &r.dir,
            &["symbolic-ref", "refs/remotes/origin/HEAD", &target],
        );
    }
}

/// Adds to the root config a default repo `web` (`cwd`, `o/home`) and a guest repo
/// `data` (`<root>/data`, `o/data`, base `main`, conventions `AGENTS.md`).
fn with_repos(r: &Root) {
    let path = r.dir.join("config.json");
    let mut cfg: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    std::fs::create_dir_all(r.dir.join("data")).unwrap();
    cfg["repos"] = serde_json::json!({
        "web": { "path": r.dir, "github": "o/home", "status": "home",
                  "base": "develop", "conventions": ["CLAUDE.md"] },
        "data": { "path": r.dir.join("data"), "github": "o/data", "status": "guest",
                  "base": "main", "conventions": ["AGENTS.md"] }
    });
    std::fs::write(&path, cfg.to_string()).unwrap();
}

fn code_as(r: &Root, author: &str, args: &[&str]) -> (Option<i32>, String) {
    let out = r.cmd_as(author).args(args).output().unwrap();
    (
        out.status.code(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

fn task_args<'a>(fingerprint: &'a str, repo: &'a str) -> Vec<&'a str> {
    vec![
        "add",
        "--fingerprint",
        fingerprint,
        "--title",
        "feat: export",
        "--agent",
        "sentinel",
        "--complexity",
        "easy",
        "--repo",
        repo,
    ]
}

fn id(out: &str) -> String {
    out.trim().to_string()
}

#[test]
fn guest_repo_accepts_only_work_asked_by_the_person() {
    let r = Root::new("repos-rules");
    let (code, err) = code_as(&r, "cli", &task_args("a", "data"));
    assert_eq!(code, Some(2), "without a registry, data is unknown: {err}");

    with_repos(&r);
    let person = id(&r.ok_as("cli", &task_args("a", "data")));
    let show = r.json(&["show", &person, "--json"]);
    assert_eq!(show["repo"], "data");
    let text = r.ok(&["show", &person]);
    assert!(text.contains("Repo: 🧳 guest · o/data"), "{text}");
    let list = r.ok(&["list"]);
    assert!(list.contains("[🧳 guest · o/data] feat: export"), "{list}");

    let home = id(&r.ok_as("cli", &task_args("b", "web")));
    assert_eq!(
        r.json(&["show", &home, "--json"])["repo"],
        "",
        "default written empty"
    );
    assert!(!r.ok(&["show", &home]).contains("Repo:"));

    let (code, err) = code_as(&r, "sweeper", &task_args("c", "data"));
    assert_eq!(code, Some(4), "{err}");
    assert!(err.contains("guest repo refused"), "{err}");
    let resident_task = r.add("d");
    let (code, _) = code_as(
        &r,
        "sentinel",
        &["update", &resident_task.to_string(), "--repo", "data"],
    );
    assert_eq!(
        code,
        Some(4),
        "an agent does not move a task to a guest repo"
    );
    r.ok_as("sentinel", &["update", &person, "--repo", ""]);
    assert_eq!(r.json(&["show", &person, "--json"])["repo"], "");
    r.ok_as("board", &["update", &person, "--repo", "data"]);

    let epic = r.epic("Data export", "🅰️").to_string();
    let skipper = format!("skipper-{epic}");
    let sub = |author: &str, fingerprint: &str| {
        code_as(
            &r,
            author,
            &[
                "add",
                "--parent",
                &epic,
                "--fingerprint",
                fingerprint,
                "--title",
                "feat: milestone",
                "--complexity",
                "easy",
                "--repo",
                "data",
            ],
        )
    };
    assert_eq!(sub(&skipper, "e").0, Some(0));
    assert_eq!(
        sub("skipper-999", "f").0,
        Some(2),
        "skipper of another epic: the guard of the epics refuses first"
    );
    assert_eq!(sub("captain", "g").0, Some(2));

    let resident_epic = id(&r.ok_as(
        "sweeper",
        &[
            "add",
            "--agent",
            "skipper",
            "--fingerprint",
            "mini",
            "--title",
            "refactor: x",
            "--icon",
            "🧭",
            "--reason",
            "Several PRs.",
        ],
    ));
    let (code, _) = code_as(
        &r,
        &format!("skipper-{resident_epic}"),
        &[
            "add",
            "--parent",
            &resident_epic,
            "--fingerprint",
            "h",
            "--title",
            "feat: milestone",
            "--complexity",
            "easy",
            "--repo",
            "data",
        ],
    );
    assert_eq!(code, Some(4), "epic born from an agent: no guest repo");
    let (code, err) = code_as(&r, "cli", &["update", &epic, "--repo", "data"]);
    assert_eq!(code, Some(2), "an epic has no repo: {err}");
    let (code, _) = code_as(&r, "cli", &task_args("i", "unknown"));
    assert_eq!(code, Some(2));
}

#[test]
fn repos_lists_the_registry_and_finds_the_repo_of_a_pr() {
    let r = Root::new("repos-list");
    let list = r.ok(&["repos"]);
    assert!(
        list.starts_with("app\tacme/app\thome (default)\tmain\t"),
        "{list}"
    );
    with_repos(&r);
    let all = r.json(&["repos", "--json"]);
    assert_eq!(all.as_array().unwrap().len(), 2);
    let data = r.json(&[
        "repos",
        "--pr",
        "https://github.com/O/Data/pull/12",
        "--json",
    ]);
    assert_eq!(data[0]["key"], "data");
    assert_eq!(data[0]["status"], "guest");
    assert_eq!(data[0]["default"], false);
    assert_eq!(data[0]["path"], r.dir.join("data").display().to_string());
    let (code, _) = code_as(
        &r,
        "unblocker",
        &["repos", "--pr", "https://github.com/x/y/pull/1"],
    );
    assert_eq!(code, Some(1));
}

#[test]
fn pawn_runs_in_the_task_repo_with_its_rules() {
    let r = Root::new("repos-pawn");
    r.implicit();
    clone_at(&r, Some("git@github.com:acme/app.git"), Some("trunk"));
    let before = r.add("before");
    r.ok_as("cli", &["launch", &before.to_string()]);
    wait_until("pawn of the default", || r.fake_calls().len() == 1);
    let call = &r.fake_calls()[0];
    let prompt = call["stdin"].as_str().unwrap();
    assert!(
        prompt.starts_with(
            "You receive a development mission on the repo `acme/app`, base `trunk`.\n\n"
        ),
        "{prompt}"
    );
    assert!(prompt.contains("Follow the rules of the repo (the repo `README`)"));
    assert!(prompt.contains("` from `trunk`, with this exact end."));
    assert!(prompt.contains("Never push to `trunk`."));
    assert!(prompt.contains("Draft PR, assigned to `@me`"), "{prompt}");
    assert!(!prompt.contains("Guest repo"));
    assert_eq!(call["cwd"], r.dir.display().to_string());

    with_repos(&r);
    let guest = id(&r.ok_as("cli", &task_args("x", "data")));
    r.ok_as("cli", &["launch", &guest]);
    wait_until("pawn of data", || r.fake_calls().len() == 2);
    let call = r
        .fake_calls()
        .into_iter()
        .find(|c| c["stdin"].as_str().unwrap().contains("`o/data`"))
        .expect("pawn of data");
    let prompt = call["stdin"].as_str().unwrap();
    assert_eq!(call["cwd"], r.dir.join("data").display().to_string());
    assert!(
        prompt.contains("on the repo `o/data`, base `main`."),
        "{prompt}"
    );
    assert!(prompt.contains("## Guest repo 🧳"), "{prompt}");
    assert!(prompt.contains("First read `AGENTS.md`"), "{prompt}");
    assert!(prompt.contains("no refactor, no debt"), "{prompt}");
    assert!(prompt.contains(&format!(
        "<kebab>-t{guest}` from `main`, with this exact end. Never push to `main`."
    )));
}

#[test]
fn skipper_prompt_lists_the_repos() {
    let r = Root::new("repos-skipper");
    with_repos(&r);
    std::fs::write(r.dir.join("prompts/skipper.md"), "Epic {id}\n{repos}\n").unwrap();
    let epic = r.epic("Export", "🅱️").to_string();
    r.ok_as("cli", &["epic", "launch", &epic]);
    wait_until("skipper", || r.fake_calls().len() == 1);
    let prompt = r.fake_calls()[0]["stdin"].as_str().unwrap().to_string();
    assert!(
        prompt.contains("- `data` (guest 🧳): `o/data`, `") && prompt.contains("base `main`"),
        "{prompt}"
    );
    assert!(
        prompt.contains("- `web` (default, home): `o/home`"),
        "{prompt}"
    );
}

#[test]
fn implicit_repo_reads_github_and_base_in_git() {
    let r = Root::new("repos-git");
    r.implicit();
    clone_at(&r, Some("git@github.com:acme/app.git"), Some("main"));
    let all = r.json(&["repos", "--json"]);
    assert_eq!(all.as_array().unwrap().len(), 1, "{all}");
    assert_eq!(all[0]["key"], "main");
    assert_eq!(all[0]["default"], true);
    assert_eq!(all[0]["github"], "acme/app");
    assert_eq!(all[0]["base"], "main");
    assert_eq!(all[0]["status"], "home");
    assert_eq!(all[0]["conventions"], serde_json::json!([]));

    git(
        &r.dir,
        &[
            "remote",
            "set-url",
            "origin",
            "https://github.com/acme/web.git",
        ],
    );
    let all = r.json(&["repos", "--json"]);
    assert_eq!(all[0]["github"], "acme/web", "HTTPS remote");
    let pr = r.json(&[
        "repos",
        "--pr",
        "https://github.com/acme/web/pull/3",
        "--json",
    ]);
    assert_eq!(pr[0]["key"], "main");
}

#[test]
fn implicit_repo_runs_no_git_for_list() {
    let r = Root::new("repos-lazy");
    r.implicit();
    r.add("a");
    let bin = r.dir.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let marker = r.dir.join("git-lance");
    let fake = bin.join("git");
    std::fs::write(
        &fake,
        format!("#!/bin/sh\ntouch '{}'\nexit 1\n", marker.display()),
    )
    .unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
    let path = format!(
        "{}:{}",
        bin.display(),
        std::env::var("PATH").unwrap_or_default()
    );
    for args in [&["list"][..], &["list", "--json"], &["show", "1"]] {
        let out = r.cmd().args(args).env("PATH", &path).output().unwrap();
        assert_eq!(out.status.code(), Some(0), "{args:?}");
        assert!(!marker.exists(), "{args:?} runs git");
    }
    let out = r.cmd().arg("repos").env("PATH", &path).output().unwrap();
    assert_eq!(out.status.code(), Some(0));
    assert!(marker.exists(), "repos reads git");
}

/// Epic born from an agent, plan approved, with a ready subtask: the admiral counts the PRs.
fn resident_epic_with_ready_kid(r: &Root) {
    let epic = id(&r.ok_as(
        "sweeper",
        &[
            "add",
            "--agent",
            "skipper",
            "--fingerprint",
            "mini",
            "--title",
            "refactor: x",
            "--icon",
            "🧭",
            "--reason",
            "Several PRs.",
        ],
    ));
    r.ok_as("cli", &["epic", "validate", &epic]);
    r.ok_as(
        &format!("skipper-{epic}"),
        &[
            "add",
            "--parent",
            &epic,
            "--fingerprint",
            "k",
            "--title",
            "feat: k",
            "--complexity",
            "easy",
            "--state",
            "ready",
        ],
    );
}

#[test]
fn implicit_repo_without_git_values_refuses_only_where_needed() {
    let cases: [(&str, Option<&str>, Option<&str>, &str); 3] = [
        ("repos-no-git", None, None, "unknown GitHub slug"),
        (
            "repos-gitlab",
            Some("git@gitlab.com:acme/app.git"),
            Some("main"),
            "unknown GitHub slug",
        ),
        (
            "repos-no-head",
            Some("git@github.com:acme/app.git"),
            None,
            "git remote set-head origin --auto",
        ),
    ];
    for (name, origin, head, why) in cases {
        let r = Root::new(name);
        r.implicit();
        if origin.is_some() || head.is_some() {
            clone_at(&r, origin, head);
        }
        let task = r.add("a").to_string();
        r.ok(&["list"]);
        let (code, err) = code_as(&r, "cli", &["launch", &task]);
        assert_eq!(code, Some(2), "{name}: {err}");
        assert!(
            err.contains("`repos`") && err.contains(why),
            "{name}: {err}"
        );
        assert!(r.fake_calls().is_empty(), "{name}: no pawn");

        if origin.is_some_and(|o| o.contains("github.com")) {
            continue;
        }
        r.set_config("open_prs_max", 15.into());
        resident_epic_with_ready_kid(&r);
        let out = r.cmd_as("cli").arg("admiral").output().unwrap();
        let text = String::from_utf8_lossy(&out.stdout);
        assert_eq!(
            out.status.code(),
            Some(2),
            "{name}: pawn of the epic: {text}"
        );
        assert!(text.contains("`repos`"), "{name}: {text}");
    }
}
