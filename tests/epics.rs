//! Epics: creation, subtasks, lists, `show`, skipper passes, admiral round,
//! plan approval, mission of the pawn.

mod common;
use common::{wait_until, Root};

/// Exit code of a command of the operator (`cli`).
fn code(r: &Root, args: &[&str]) -> Option<i32> {
    r.cmd_as("cli").args(args).output().unwrap().status.code()
}

/// A subtask of the epic `parent`, added by the skipper of this epic.
fn sub(r: &Root, parent: &str, fingerprint: &str) -> i64 {
    let epic = r.json(&["show", parent, "--json"])["id"].as_i64().unwrap();
    r.ok_as(
        &format!("skipper-{epic}"),
        &[
            "add",
            "--parent",
            parent,
            "--fingerprint",
            fingerprint,
            "--title",
            "feat: step",
            "--complexity",
            "easy",
        ],
    )
    .trim()
    .parse()
    .unwrap()
}

#[test]
fn epic_add_rules_and_lists() {
    let r = Root::new("epic-add");
    let organic = r.add("a:1");
    let notes = r.dir.join("notes.md");
    std::fs::write(&notes, "I think we can do Z.\n").unwrap();
    let epic: i64 = r
        .ok_as(
            "cli",
            &[
                "epic",
                "add",
                "--title",
                "Dark mode",
                "--emoji",
                "🚀",
                "--source",
                "https://docs.example.com/page-1",
                "--notes",
                &format!("@{}", notes.display()),
            ],
        )
        .trim()
        .parse()
        .unwrap();
    let e = r.json(&["show", &epic.to_string(), "--json"]);
    assert_eq!(
        (&e["agent"], &e["state"], &e["emoji"]),
        (&"skipper".into(), &"proposed".into(), &"🚀".into())
    );
    assert_eq!(
        (&e["origin"], &e["investigation"], &e["skipper_mode"]),
        (&"operator".into(), &true.into(), &"manual".into()),
        "an epic made by hand is manual"
    );
    assert_eq!(e["fingerprint"], "epic:https://docs.example.com/page-1");
    assert_eq!(e["events"][1]["kind"], "notes");
    assert_eq!(e["events"][1]["author"], "operator");
    assert_eq!(e["events"][1]["body"], "I think we can do Z.");
    let again = ["epic", "add", "--title", "Other", "--emoji", "🚀"];
    assert_eq!(code(&r, &again), Some(3), "emoji of an open epic");
    let bare = r.ok_as("cli", &["epic", "add", "--title", "No emoji"]);
    let bare = bare.trim();
    assert_eq!(r.json(&["show", bare, "--json"])["emoji"], "");
    assert_eq!(
        code(&r, &["update", bare, "--emoji", "🚀"]),
        Some(3),
        "the skipper chooses a free emoji"
    );
    r.ok_as(
        &format!("skipper-{bare}"),
        &["update", bare, "--emoji", "🛰️"],
    );
    let taken: Vec<String> = r
        .json(&["list", "--agent", "skipper", "--all", "--json"])
        .as_array()
        .unwrap()
        .iter()
        .filter(|t| t["parent_id"].is_null())
        .map(|t| t["emoji"].as_str().unwrap().to_string())
        .collect();
    assert!(taken.contains(&"🛰️".to_string()) && taken.contains(&"🚀".to_string()));
    r.ok_as("cli", &["update", bare, "--state", "ignored"]);
    let same_page = [
        "epic",
        "add",
        "--title",
        "X",
        "--emoji",
        "🛰️",
        "--source",
        "https://docs.example.com/page-1",
    ];
    assert_eq!(code(&r, &same_page), Some(3), "same document");
    assert_eq!(
        code(&r, &["epic", "add", "--title", "X", "--emoji", "x"]),
        Some(2)
    );
    let a = sub(&r, &epic.to_string(), "epic:1:a");
    let b = sub(&r, &epic.to_string(), "epic:1:b");
    r.ok_as("cli", &["update", &b.to_string(), "--state", "merged"]);
    let add_under = |parent: &str| {
        code(
            &r,
            &[
                "add",
                "--parent",
                parent,
                "--fingerprint",
                "x:1",
                "--title",
                "t",
                "--complexity",
                "easy",
            ],
        )
    };
    assert_eq!(
        add_under(&organic.to_string()),
        Some(2),
        "parent without an epic"
    );
    assert_eq!(add_under(&a.to_string()), Some(2), "no sub-subtask");
    assert_eq!(add_under("999"), Some(1), "parent not found");
    let ids = |args: &[&str]| -> Vec<i64> {
        let mut v: Vec<i64> = r
            .json(args)
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["id"].as_i64().unwrap())
            .collect();
        v.sort();
        v
    };
    assert_eq!(
        ids(&["list", "--json"]),
        vec![organic, epic, a],
        "default unchanged"
    );
    assert_eq!(ids(&["list", "--no-epics", "--json"]), vec![organic]);
    assert_eq!(
        ids(&["list", "--parent", &epic.to_string(), "--json"]),
        vec![a]
    );
    assert_eq!(
        ids(&[
            "list",
            "--parent",
            "epic:https://docs.example.com/page-1",
            "--all",
            "--json"
        ]),
        vec![a, b]
    );
    let shown = r.ok_as("cli", &["show", &epic.to_string()]);
    assert!(
        shown.contains("## Subtasks (2)") && shown.contains("merged"),
        "{shown}"
    );
    let json = r.json(&["show", &epic.to_string(), "--json"]);
    assert_eq!(json["children"].as_array().unwrap().len(), 2);
    assert!(r
        .ok_as("cli", &["show", &a.to_string()])
        .starts_with(&format!("Epic: #{epic} 🚀 Dark mode")));
    assert_eq!(
        r.json(&["show", &a.to_string(), "--json"])["parent_id"],
        epic
    );
    r.ok_as("cli", &["update", &epic.to_string(), "--state", "merged"]);
    r.ok_as("cli", &["epic", "add", "--title", "Suite", "--emoji", "🚀"]);
}

#[test]
fn skipper_launch_lock_and_finish() {
    let r = Root::new("epic-launch");
    let epic = r.epic("Dark mode", "🚀");
    let id = epic.to_string();
    let out = r.json_as("cli", &["epic", "launch", &id]);
    let sid = out["session_id"].as_str().unwrap().to_string();
    wait_until("pass ended", || {
        r.json(&["locks", "--json"]).as_array().unwrap().is_empty()
    });
    let calls = r.fake_calls();
    assert_eq!(calls.len(), 1);
    let c = &calls[0];
    assert_eq!(c["agent"], format!("skipper-{epic}"));
    assert_eq!(c["session"], sid.as_str());
    let workdir = r.dir.join("runs/epics").join(&id);
    assert!(workdir.is_dir());
    let argv: Vec<String> = c["argv"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a.as_str().unwrap().to_string())
        .collect();
    assert!(argv.contains(&workdir.display().to_string()), "{argv:?}");
    assert!(argv.contains(&format!("Edit(/{}/**)", workdir.display())));
    let stdin = c["stdin"].as_str().unwrap();
    assert!(stdin.starts_with(&format!(
        "Skipper of the epic {epic}, reason: manual launch from the command line."
    )));
    assert!(stdin.contains(&format!("Work: {}", workdir.display())));
    assert!(!stdin.contains('{'), "all the variables rendered: {stdin}");
    let db = rusqlite::Connection::open(r.dir.join("board.db")).unwrap();
    let (agent, summary, outcome): (String, String, String) = db
        .query_row(
            "SELECT agent, summary, outcome FROM passes WHERE session = ?1",
            [&sid],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .unwrap();
    assert_eq!(agent, format!("skipper-{epic}"));
    assert_eq!(
        summary,
        "Skipper pass ended, exit code 0, no pass published."
    );
    assert_eq!(outcome, "silent");
    r.ok_as("cli", &["lock", &epic.to_string()]);
    assert_eq!(code(&r, &["epic", "launch", &id]), Some(3), "lock taken");
    r.ok_as("cli", &["unlock", &epic.to_string()]);
    let organic = r.add("a:1");
    assert_eq!(code(&r, &["epic", "launch", &organic.to_string()]), Some(2));
    r.ok_as("cli", &["update", &id, "--state", "merged"]);
    assert_eq!(code(&r, &["epic", "launch", &id]), Some(2), "closed epic");
    let other = r.epic("No template", "🛰️");
    std::fs::remove_file(r.dir.join("prompts/skipper.md")).unwrap();
    assert_eq!(code(&r, &["epic", "launch", &other.to_string()]), Some(1));
}

#[test]
fn skipper_template_is_rendered_once() {
    let r = Root::new("epic-once");
    std::fs::write(r.dir.join("prompts/skipper.md"), "Epic {id}: {note}\n").unwrap();
    let path = r.dir.join("config.json");
    let mut cfg: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    cfg["vars"] = serde_json::json!({ "note": "run {board} list" });
    std::fs::write(&path, cfg.to_string()).unwrap();
    let epic = r.epic("Once", "🧭");
    r.ok_as("cli", &["epic", "launch", &epic.to_string()]);
    wait_until("skipper", || r.fake_calls().len() == 1);
    let stdin = r.fake_calls()[0]["stdin"].as_str().unwrap().to_string();
    assert_eq!(stdin.trim_end(), format!("Epic {epic}: run {{board}} list"));
    assert!(!r.dir.join("out/routines/skipper.md").exists());
}

fn mini_epic(r: &Root, author: &str, fingerprint: &str) -> i64 {
    r.ok_as(
        author,
        &[
            "add",
            "--agent",
            "skipper",
            "--fingerprint",
            fingerprint,
            "--title",
            "refactor(foo): migrate the legacy controller",
            "--investigation",
            "--icon",
            "🧭",
            "--reason",
            "Several PRs.",
        ],
    )
    .trim()
    .parse()
    .unwrap()
}

fn state(r: &Root, id: i64) -> String {
    r.json(&["show", &id.to_string(), "--json"])["state"]
        .as_str()
        .unwrap()
        .to_string()
}

fn sub_in(r: &Root, epic: i64, fingerprint: &str, state: &str) -> i64 {
    let id = sub(r, &epic.to_string(), fingerprint);
    if state != "proposed" {
        r.ok_as("cli", &["update", &id.to_string(), "--state", state]);
    }
    id
}

#[test]
fn plan_validation_rules() {
    let r = Root::new("epic-plan");
    let mine = r.epic("Mine", "🅰️");
    let id = mine.to_string();
    let skip = format!("skipper-{mine}");
    let refused = |author: &str, args: &[&str]| r.cmd_as(author).args(args).output().unwrap();
    assert_eq!(
        refused(&skip, &["update", &id, "--state", "in-progress"])
            .status
            .code(),
        Some(2),
        "the skipper does not approve its plan"
    );
    assert_eq!(
        refused("captain", &["epic", "validate", &id]).status.code(),
        Some(2),
        "the captain does not approve an epic of the operator"
    );
    let mini = mini_epic(&r, "sweeper", "debt:legacy:Foo");
    let m = r.json(&["show", &mini.to_string(), "--json"]);
    assert_eq!(
        (&m["agent"], &m["origin"], &m["skipper_mode"]),
        (&"skipper".into(), &"agent".into(), &"auto".into()),
        "an epic made by an agent is automatic"
    );
    let out = refused("captain", &["epic", "validate", &mini.to_string()]);
    assert_eq!(out.status.code(), Some(2), "the captain approves no plan");
    assert!(
        String::from_utf8_lossy(&out.stderr)
            .contains("Only the operator approves the plan of an epic"),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(state(&r, mini), "proposed");
    r.ok_as("board", &["epic", "validate", &mini.to_string()]);
    assert_eq!(state(&r, mini), "ready");
    let born = |author: &str, fingerprint: &str| {
        let args = [
            "add",
            "--agent",
            "skipper",
            "--state",
            "ready",
            "--fingerprint",
            fingerprint,
            "--title",
            "feat: epic already ready",
            "--investigation",
            "--icon",
            "🧭",
            "--reason",
            "Several PRs.",
        ];
        r.cmd_as(author).args(args).output().unwrap()
    };
    let out = born("sweeper", "born:1");
    assert_eq!(out.status.code(), Some(2), "an epic starts proposed");
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("an epic starts proposed"),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(r
        .ok_as("cli", &["list", "--all"])
        .lines()
        .all(|l| !l.contains("already ready")));
    assert!(born("cli", "born:2").status.success(), "the operator can");
    assert_eq!(
        code(&r, &["epic", "validate", &mini.to_string()]),
        Some(2),
        "no longer in preparation"
    );
    r.ok_as("board", &["epic", "validate", &id, "--note", "Go."]);
    let ev = r.json(&["show", &id, "--json"])["events"].clone();
    let last = ev.as_array().unwrap().last().unwrap();
    assert_eq!(last["author"], "board");
    assert_eq!(last["body"], "proposed → ready\n\nGo.");
    r.ok_as(&skip, &["update", &id, "--state", "in-progress"]);
    let s = sub_in(&r, mine, "epic:a:1", "in-progress");
    r.ok_as(&skip, &["update", &s.to_string(), "--state", "ready"]);
    assert_eq!(
        state(&r, s),
        "ready",
        "the skipper puts a subtask back to ready"
    );
}

#[test]
fn admiral_round_skippers_pawns_and_limits() {
    let r = Root::new("admiral");
    r.set_config("open_prs_max", 15.into());
    let full = r.epic("Full", "🅰️");
    r.ok_as("cli", &["epic", "validate", &full.to_string()]);
    for (i, st) in ["in-progress", "in-review", "in-review", "in-progress"]
        .iter()
        .enumerate()
    {
        sub_in(&r, full, &format!("full:busy:{i}"), st);
    }
    let first = sub_in(&r, full, "full:1", "ready");
    let second = sub_in(&r, full, "full:2", "ready");
    let waiting = sub_in(&r, full, "full:3", "proposed");
    let draft = r.epic("Draft", "🅱️");
    let unplanned = sub_in(&r, draft, "draft:1", "ready");
    let mini = mini_epic(&r, "sweeper", "debt:legacy:Foo");
    r.ok_as("board", &["epic", "validate", &mini.to_string()]);
    let resident_kid = sub_in(&r, mini, "mini:1", "ready");
    let closed = r.epic("Close", "🌊");
    r.ok_as(
        "cli",
        &["update", &closed.to_string(), "--state", "ignored"],
    );
    r.ok_as("cli", &["lock", &draft.to_string()]);

    let out = r.ok_as("cli", &["admiral"]);
    let line = |id: i64| {
        out.lines()
            .find(|l| l.starts_with(&format!("{id}\t")))
            .unwrap_or_else(|| panic!("line {id} missing: {out}"))
            .to_string()
    };
    assert!(line(full).contains("\tskipper launched "), "{out}");
    assert!(line(mini).contains("\tskipper launched "), "{out}");
    assert!(line(draft).contains("skipper: nothing: ") && line(draft).contains("already running"));
    assert!(
        !out.contains(&format!("{closed}\t")),
        "closed epic ignored: {out}"
    );
    assert!(line(first).contains("\tpawn launched cloud"), "{out}");
    assert!(line(second).contains("pawn: nothing: 5 open PRs"), "{out}");
    assert!(
        !out.contains(&format!("{waiting}\t")),
        "proposed subtask: {out}"
    );
    assert!(
        line(unplanned).contains("pawn: nothing: plan to approve"),
        "{out}"
    );
    assert!(
        line(resident_kid).contains("\tpawn launched cloud"),
        "an agent epic counts no open PR: {out}"
    );
    let summary = out.lines().last().unwrap();
    assert!(
        summary.starts_with("Round: skippers launched: 2, pawns launched: 2, blocked: "),
        "{summary}"
    );
    assert_eq!(state(&r, first), "in-progress");
    let ev = r.json(&["show", &first.to_string(), "--json"])["events"].clone();
    let ev = ev.as_array().unwrap();
    assert!(ev.iter().any(|e| e["kind"] == "state"
        && e["author"] == "admiral"
        && e["body"]
            .as_str()
            .unwrap()
            .starts_with("ready → in-progress")));
    wait_until("end of the cloud launcher noted", || {
        r.json(&["show", &first.to_string(), "--json"])["events"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| {
                e["kind"] == "pawn"
                    && e["body"]
                        .as_str()
                        .unwrap()
                        .starts_with("Cloud session created. Exit code 0.")
            })
    });
    wait_until("skipper lock released", || {
        !r.ok_as("cli", &["locks"]).contains(&format!("{full}\t"))
    });
    let locks = r.json(&["locks", "--json"]);
    assert!(
        locks
            .as_array()
            .unwrap()
            .iter()
            .any(|l| l["key"] == first.to_string().as_str()),
        "the cloud pawn keeps its lock: {locks}"
    );
    let calls = r.fake_calls();
    let agents: Vec<&str> = calls.iter().map(|c| c["agent"].as_str().unwrap()).collect();
    assert_eq!(agents.len(), 4, "{agents:?}");
    for a in [
        format!("skipper-{full}"),
        format!("skipper-{mini}"),
        format!("pawn-{first}"),
        format!("pawn-{resident_kid}"),
    ] {
        assert!(agents.contains(&a.as_str()), "{agents:?}");
    }
    assert!(calls
        .iter()
        .filter(|c| c["agent"].as_str().unwrap().starts_with("skipper-"))
        .all(|c| c["stdin"].as_str().unwrap().contains("admiral round.")));
    let db = rusqlite::Connection::open(r.dir.join("board.db")).unwrap();
    let (agent, at_summary): (String, String) = db
        .query_row(
            "SELECT agent, summary FROM passes WHERE agent = 'admiral'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!((agent.as_str(), at_summary.as_str()), ("admiral", summary));

    r.ok_as("cli", &["unlock", &draft.to_string()]);
    r.ok_as(
        "cli",
        &["lock", &second.to_string(), "--note", "a pawn by hand"],
    );
    r.ok_as("cli", &["update", &first.to_string(), "--state", "merged"]);
    let out = r.ok_as("cli", &["admiral"]);
    assert!(
        out.contains(&format!(
            "{second}\t🅰️\tpawn: nothing: a pawn is already running"
        )),
        "{out}"
    );
    r.ok_as("cli", &["unlock", &second.to_string()]);
    wait_until("skippers ended", || {
        let locks = r.ok_as("cli", &["locks"]);
        !locks.contains(&format!("{full}\t")) && !locks.contains(&format!("{mini}\t"))
    });
    let out = r.ok_as("cli", &["admiral"]);
    assert!(
        out.contains(&format!("{second}\t🅰️\tpawn launched cloud")),
        "{out}"
    );
}

/// Writes `n` open PRs into the snapshot of the PR watch.
fn open_prs(r: &Root, n: i64) {
    let db = rusqlite::Connection::open(r.dir.join("board.db")).unwrap();
    for i in 1..=n {
        db.execute(
            "INSERT INTO prs (pr_key, repo, branch, sha, state, draft, checks, conflict, comments, \
             reviews, threads, thread_comments, seen_at) VALUES (?1, 'acme/app', 'b', 's', 'open', \
             0, 'none', 0, 0, 0, 0, 0, '2026-12-18T00:00:00Z')",
            [format!("https://github.com/acme/app/pull/{}", 900 + i)],
        )
        .unwrap();
    }
}

/// Specs `epics` "Agent epic at the limit" and "Limit absent": the number of open PRs stops no
/// pawn of an epic, and no command counts them.
#[test]
fn admiral_counts_no_open_pr() {
    let r = Root::new("admiral-no-limit");
    r.set_config("open_prs", serde_json::json!(["no-such-count-command"]));
    let mini = mini_epic(&r, "sweeper", "debt:legacy:Bar");
    r.ok_as("board", &["epic", "validate", &mini.to_string()]);
    let kid = sub_in(&r, mini, "mini:no-limit", "ready");
    let out = r.ok_as("cli", &["admiral"]);
    assert!(
        out.contains(&format!("{kid}\t\tpawn launched cloud")),
        "limit absent: {out}"
    );
    r.set_config("open_prs_max", 15.into());
    open_prs(&r, 15);
    assert!(r
        .ok_as("cli", &["slots"])
        .starts_with("15 / 15 PR slots used, 0 free"));
    let kid2 = sub_in(&r, mini, "mini:limit", "ready");
    let out = r.ok_as("cli", &["admiral"]);
    assert!(
        out.contains(&format!("{kid2}\t\tpawn launched cloud")),
        "agent epic at the limit: {out}"
    );
    assert!(!out.contains("open PRs of the operator"), "{out}");
}

#[test]
fn admiral_skips_subtasks_with_open_questions() {
    let r = Root::new("admiral-questions");
    let e = r.epic("Questions", "🅰️");
    r.ok_as("cli", &["epic", "validate", &e.to_string()]);
    let asked = sub_in(&r, e, "q:1", "ready");
    let on_pr = sub_in(&r, e, "q:2", "ready");
    let free = sub_in(&r, e, "q:3", "ready");
    let url = "https://github.com/acme/app/pull/7";
    let q1 = r.ok_as(
        &format!("skipper-{e}"),
        &["ask", &asked.to_string(), "--question", "Which name?"],
    );
    let q2 = r.ok_as("reviewer", &["ask", "--ref", url, "--question", "Keep it?"]);
    r.ok_as("cli", &["update", &on_pr.to_string(), "--pr", url]);
    let skip = format!("skipper-{e}");
    r.ok_as(&skip, &["ask", &e.to_string(), "--question", "Plan ?"]);
    let (q1, q2) = (q1.trim(), q2.trim());

    let out = r.ok_as("cli", &["admiral"]);
    assert!(
        out.contains(&format!("{e}\t🅰️\tskipper launched ")),
        "{out}"
    );
    assert!(
        out.contains(&format!("{asked}\t🅰️\tpawn: nothing: open question {q1}")),
        "{out}"
    );
    assert!(
        out.contains(&format!("{on_pr}\t🅰️\tpawn: nothing: open question {q2}")),
        "{out}"
    );
    assert!(
        out.contains(&format!("{free}\t🅰️\tpawn launched cloud")),
        "{out}"
    );
    let summary = out.lines().last().unwrap();
    assert!(
        summary.ends_with(&format!(
            "blocked: 🅰️ #{asked} open question {q1}; 🅰️ #{on_pr} open question {q2}."
        )),
        "{summary}"
    );
    assert_eq!(state(&r, asked), "ready");
    wait_until("skipper lock released", || {
        !r.ok_as("cli", &["locks"]).contains(&format!("{e}\t"))
    });
    assert!(
        r.json(&["locks", "--json"])
            .as_array()
            .unwrap()
            .iter()
            .any(|l| l["key"] == free.to_string().as_str()),
        "the cloud pawn keeps its lock"
    );
}

#[test]
fn pawn_on_subtask_sees_only_its_mission() {
    let r = Root::new("epic-pawn");
    let epic = r.epic("Secret dark mode", "🚀");
    let s = sub(&r, &epic.to_string(), "epic:1:a");
    r.ok_as(
        "skipper-1",
        &[
            "update",
            &s.to_string(),
            "--expected",
            "One endpoint.",
            "--limits",
            "Three files at most.",
            "--note",
            "Step 2 of the epic",
        ],
    );
    r.ok_as(
        "skipper-1",
        &["update", &s.to_string(), "--note", "Skipper: retry"],
    );
    r.ok_as(
        "board",
        &[
            "update",
            &s.to_string(),
            "--note",
            "Keep the current format.",
        ],
    );
    r.ok_as("cli", &["launch", &s.to_string(), "--mode", "local"]);
    wait_until("pawn launched", || !r.fake_calls().is_empty());
    let stdin = r.fake_calls()[0]["stdin"].as_str().unwrap().to_lowercase();
    assert!(
        stdin.contains(&format!("<type>/<kebab>-t{s}`")),
        "branch of the task: {stdin}"
    );
    assert_eq!(stdin.matches(&format!("-t{s}")).count(), 1, "{stdin}");
    assert!(stdin.contains("one endpoint.") && stdin.contains("keep the current format."));
    assert!(stdin.contains("## limits\nthree files at most."), "{stdin}");
    assert!(!stdin.contains("10 files"), "{stdin}");
    for word in [
        "skipper",
        "skipper",
        "epic",
        "dark mode",
        "csb",
        "board",
        "🚀",
    ] {
        assert!(
            !stdin.contains(word),
            "'{word}' in the order of the pawn:\n{stdin}"
        );
    }
}

#[test]
fn admiral_skips_a_paused_epic() {
    let r = Root::new("admiral-pause");
    let e = r.epic("En pause", "⏸️");
    let ids = e.to_string();
    r.ok_as("cli", &["epic", "validate", &ids]);
    let kid = sub_in(&r, e, "pause:1", "ready");
    r.ok_as("cli", &["pause", &ids]);
    assert_eq!(state(&r, e), "paused");
    let out = r.ok_as("cli", &["admiral"]);
    assert!(!out.contains(&format!("{e}\t")), "{out}");
    assert!(!out.contains(&format!("{kid}\t")), "{out}");
    assert!(
        out.starts_with("Round: skippers launched: 0, pawns launched: 0"),
        "{out}"
    );
    assert_eq!(
        code(&r, &["epic", "launch", &ids]),
        Some(2),
        "skipper refused"
    );
    assert!(r.fake_calls().is_empty(), "no agent launched");
    assert_eq!(state(&r, kid), "ready");
    let listed = r.json(&["list", "--json"]);
    assert!(
        listed.as_array().unwrap().iter().all(|t| t["id"] != e),
        "{listed}"
    );
    assert_eq!(
        r.ok_as("cli", &["resume", &ids]).trim(),
        format!("{e}: ready")
    );
    let out = r.ok_as("cli", &["admiral"]);
    assert!(out.contains(&format!("{e}\t⏸️\tskipper launched")), "{out}");
    assert!(out.contains(&format!("{kid}\t⏸️\tpawn launched")), "{out}");
}

#[test]
fn epic_of_the_milestones_agent_waits_for_the_person() {
    let r = Root::new("epic-milestones");
    // A private registry that still carries the old right: it loads, and changes nothing.
    let path = r.dir.join("residents.json");
    let raw = std::fs::read_to_string(&path).unwrap();
    let mut reg: serde_json::Value = serde_json::from_str(&raw).unwrap();
    for res in reg["residents"].as_array_mut().unwrap() {
        if res["id"] == "cartographer" {
            res["epics_need_operator"] = true.into();
        }
    }
    std::fs::write(&path, reg.to_string()).unwrap();
    let mini = mini_epic(&r, "cartographer", "milestone:debt:billing").to_string();
    let out = r
        .cmd_as("captain")
        .args(["epic", "validate", &mini])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2), "the captain does not approve");
    assert!(String::from_utf8_lossy(&out.stderr)
        .contains("Only the operator approves the plan of an epic"));
    assert_eq!(state(&r, mini.parse().unwrap()), "proposed");
    r.ok_as("board", &["epic", "validate", &mini]);
    assert_eq!(state(&r, mini.parse().unwrap()), "ready");
}

#[test]
fn epic_candidates_from_the_cli() {
    let r = Root::new("epic-candidates");
    for day in ["2026-11-18", "2026-11-19", "2026-11-20"] {
        for n in 1..=3 {
            r.ok_as(
                "sweeper",
                &[
                    "signal",
                    "note",
                    &format!("debt:p:{n}"),
                    "--title",
                    "debt",
                    "--family",
                    "debt:p",
                    "--count",
                    &(10 * n).to_string(),
                    "--backlog",
                    "--day",
                    day,
                ],
            );
        }
    }
    let big = r.add("refusal:big");
    r.ok_as(
        "board",
        &[
            "update",
            &big.to_string(),
            "--state",
            "ignored",
            "--closed-reason",
            "too-big",
            "--note",
            "Too many PRs.",
        ],
    );
    let mini = mini_epic(&r, "cartographer", "milestone:1");
    let out = r.json(&["epic", "candidates", "--json", "--today", "2026-11-20"]);
    assert_eq!(out["today"], "2026-11-20");
    assert_eq!(out["backlogs"]["total"], 1);
    let s = &out["backlogs"]["entries"][0];
    assert_eq!(
        (&s["family"], &s["count"], &s["members"]),
        (
            &serde_json::json!("debt:p"),
            &serde_json::json!(60),
            &serde_json::json!(3)
        )
    );
    assert_eq!(s["top"][0]["fingerprint"], "debt:p:3");
    assert_eq!(out["families_due"]["total"], 0);
    assert_eq!(
        out["refused_too_big"]["entries"][0]["note"],
        "Too many PRs."
    );
    assert_eq!(out["epics"]["entries"][0]["task_id"], mini);
    assert_eq!(out["epics"]["entries"][0]["creator"], "cartographer");
    let text = r.ok_as("cli", &["epic", "candidates", "--today", "2026-11-20"]);
    assert!(text.contains("## Backlogs: 1 (shown: 1)"), "{text}");
    assert!(text.contains("refusal:big"), "{text}");
}

/// Spec `epics`: "Admiral turn", and the launches asked on a manual epic: `csb epic launch` and
/// "Skipper launches a pawn on the operator's ask".
#[test]
fn admiral_skips_a_manual_epic_and_the_asked_launches_work() {
    let r = Root::new("admiral-manual");
    let auto = r.epic("Automatic", "🅰️");
    let manual = r.epic("Manual", "🖐️");
    let ids = manual.to_string();
    for e in [auto, manual] {
        r.ok_as("cli", &["epic", "validate", &e.to_string()]);
    }
    let auto_kid = sub_in(&r, auto, "auto:1", "ready");
    let kid = sub_in(&r, manual, "manual:1", "ready");
    r.ok_as("cli", &["epic", "skipper-mode", &ids, "manual"]);
    let out = r.ok_as("cli", &["admiral"]);
    assert!(
        out.contains(&format!("{auto}\t🅰️\tskipper launched ")),
        "{out}"
    );
    assert!(
        out.contains(&format!("{manual}\t🖐️\tskipper: nothing: manual epic")),
        "{out}"
    );
    assert!(
        out.contains(&format!("{manual}\t🖐️\tpawns: nothing: manual epic")),
        "{out}"
    );
    assert!(
        out.contains(&format!("{auto_kid}\t🅰️\tpawn launched")),
        "{out}"
    );
    assert!(!out.contains(&format!("{kid}\t")), "{out}");
    assert!(
        out.contains("skippers launched: 1, pawns launched: 1"),
        "{out}"
    );
    assert_eq!(state(&r, kid), "ready");
    let skipper = format!("skipper-{manual}");
    let called = |r: &Root| -> Vec<String> {
        r.fake_calls()
            .iter()
            .map(|c| c["agent"].as_str().unwrap().to_string())
            .collect()
    };
    assert!(
        !called(&r).contains(&skipper),
        "no skipper of the manual epic"
    );
    wait_until("round ended", || {
        r.json(&["locks", "--json"])
            .as_array()
            .unwrap()
            .iter()
            .all(|l| l["key"] != auto.to_string().as_str())
    });
    r.json_as("cli", &["epic", "launch", &ids]);
    wait_until("one pass asked", || called(&r).contains(&skipper));
    assert_eq!(
        r.json(&["show", &ids, "--json"])["skipper_mode"],
        "manual",
        "stays manual"
    );
    r.ok_as(&skipper, &["launch", &kid.to_string(), "--mode", "cloud"]);
    assert_eq!(state(&r, kid), "in-progress");
    wait_until("pawn launched", || {
        called(&r).contains(&format!("pawn-{kid}"))
    });
    let locks = r.json(&["locks", "--json"]);
    assert!(
        locks
            .as_array()
            .unwrap()
            .iter()
            .any(|l| l["key"] == kid.to_string().as_str()),
        "{locks}"
    );
}

/// Spec `epics`: "Skipper sets its epic manual", "Unknown value", "Simple task", "Operator sets
/// an epic manual", "Same mode twice"; spec `cli`: the mode in the reads, "Short view of a manual
/// epic", "Automatic epic", "Pawn of a subtask".
#[test]
fn skipper_mode_command_and_reads() {
    let r = Root::new("epic-mode");
    let e = r.epic("Mode", "🖐️");
    let ids = e.to_string();
    let skipper = format!("skipper-{e}");
    let kid = sub_in(&r, e, "mode:1", "proposed");
    let simple = r.add("mode:simple");
    let run = |author: &str, args: &[&str]| r.cmd_as(author).args(args).output().unwrap();
    let refused = run(&skipper, &["epic", "skipper-mode", &ids, "manual"]);
    assert_eq!(refused.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&refused.stderr).contains("only the operator"));
    let unknown = run("cli", &["epic", "skipper-mode", &ids, "semi"]);
    assert_eq!(unknown.status.code(), Some(2));
    let err = String::from_utf8_lossy(&unknown.stderr).to_string();
    assert!(
        err.contains("'semi'") && err.contains("auto, manual"),
        "{err}"
    );
    let plain = run(
        "cli",
        &["epic", "skipper-mode", &simple.to_string(), "manual"],
    );
    assert_eq!(plain.status.code(), Some(2));
    assert_eq!(
        r.json(&["show", &ids, "--json"])["skipper_mode"],
        "auto",
        "automatic epic"
    );
    assert!(!r
        .ok_as("cli", &["show", &ids, "--brief"])
        .contains("skipper mode"));
    for author in ["cli", "operator", "board"] {
        let mode = if author == "operator" {
            "auto"
        } else {
            "manual"
        };
        let out = r.ok_as(author, &["epic", "skipper-mode", &ids, mode]);
        assert_eq!(out.trim(), format!("{e}: skipper mode {mode}"));
    }
    let again = r.ok_as("cli", &["epic", "skipper-mode", &ids, "manual"]);
    assert_eq!(again.trim(), format!("{e}: skipper mode already manual"));
    let shown = r.json(&["show", &ids, "--json"]);
    assert_eq!(shown["skipper_mode"], "manual");
    assert_eq!(shown["state"], "proposed", "keeps its state");
    let switches: Vec<&serde_json::Value> = shown["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|ev| ev["body"].as_str().unwrap().starts_with("Skipper mode"))
        .collect();
    assert_eq!(
        switches.len(),
        4,
        "the switch of the fixture and three, no event for the same mode"
    );
    assert!(r
        .ok_as(&skipper, &["show", &ids, "--brief"])
        .lines()
        .any(|l| l == "skipper mode: manual"));
    assert!(r
        .ok_as("cli", &["show", &ids])
        .lines()
        .any(|l| l == "skipper mode: manual"));
    let listed = r.json(&["list", "--all", "--json"]);
    let of = |id: i64| {
        listed
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["id"] == id)
            .map(|t| t["skipper_mode"].clone())
    };
    assert_eq!(of(simple), Some("auto".into()));
    let kids = r.json(&["list", "--parent", &ids, "--all", "--json"]);
    assert_eq!(kids[0]["skipper_mode"], "auto");
    assert!(!r
        .ok_as("cli", &["show", &kid.to_string(), "--brief"])
        .contains("skipper mode"));
    r.ok_as("cli", &["launch", &kid.to_string(), "--mode", "local"]);
    wait_until("pawn launched", || !r.fake_calls().is_empty());
    let stdin = r.fake_calls()[0]["stdin"].as_str().unwrap().to_lowercase();
    assert!(!stdin.contains("manual"), "{stdin}");
}

/// Spec `epics`: "Pass on a manual epic", "Pass on an automatic epic", with the template of the
/// repo.
#[test]
fn the_prompt_of_a_pass_says_the_mode() {
    let r = Root::new("epic-mode-prompt");
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    std::fs::copy(
        src.join("prompts/skipper.md"),
        r.dir.join("prompts/skipper.md"),
    )
    .unwrap();
    let auto = r.epic("Automatic", "🅰️");
    let manual = r.epic("Manual", "🖐️");
    r.ok_as(
        "cli",
        &["epic", "skipper-mode", &manual.to_string(), "manual"],
    );
    let sentence = "the engine launches no pawn for the epic";
    for (e, n) in [(auto, 1), (manual, 2)] {
        r.json_as("cli", &["epic", "launch", &e.to_string()]);
        wait_until("skipper launched", || r.fake_calls().len() == n);
    }
    let calls = r.fake_calls();
    let prompt = |id: i64| {
        calls
            .iter()
            .find(|c| c["agent"] == format!("skipper-{id}"))
            .unwrap()["stdin"]
            .as_str()
            .unwrap()
            .to_string()
    };
    let a = prompt(auto);
    assert!(!a.contains(sentence) && !a.contains('{'), "{a}");
    assert!(a.starts_with(&format!(
        "You are the skipper of the epic {auto}. The admiral, the code of the board, launches the \
         skippers and the pawns.\n"
    )));
    let m = prompt(manual);
    assert!(m.contains(&format!("{sentence} {manual}.")), "{m}");
    assert!(m.contains("only when the operator asks"), "{m}");
}

/// The skipper of a manual epic asks the operator in its interactive session: `csb ask` and
/// `csb todo add` refuse it on the epic, on a subtask and on the PR of a subtask. `--force` creates
/// the to-do. Another author, and the skipper of an automatic epic, keep the board.
#[test]
fn the_skipper_of_a_manual_epic_asks_in_its_session() {
    let r = Root::new("epic-manual-ask");
    let manual = r.manual_epic("Manual", "🖐️");
    let auto = r.epic("Automatic", "🅰️");
    let kid = sub_in(&r, manual, "manual-ask:1", "proposed");
    let pr = "https://github.com/acme/app/pull/77";
    r.ok_as("cli", &["update", &kid.to_string(), "--pr", pr]);
    let skipper = format!("skipper-{manual}");
    let sentence = "ask the operator directly in the interactive session";
    let force = "--force allows you to create a to-do anyway, only use with explicit \
                 confirmation of the operator";
    let run = |author: &str, args: &[&str]| r.cmd_as(author).args(args).output().unwrap();
    let (m, k) = (manual.to_string(), kid.to_string());
    let targets: [Vec<&str>; 3] = [vec![&m], vec![&k], vec!["--ref", pr]];
    for target in &targets {
        let mut ask = vec!["ask", "--question", "Split?"];
        ask.extend(target.iter().copied());
        let out = run(&skipper, &ask);
        let err = String::from_utf8_lossy(&out.stderr).to_string();
        assert_eq!(out.status.code(), Some(2), "{target:?}: {err}");
        assert!(err.contains(sentence) && err.contains(&m), "{err}");
        let mut todo = vec![
            "todo", "add", "--kind", "do", "--title", "Rebase", "--body", "b",
        ];
        todo.extend(target.iter().copied());
        let out = run(&skipper, &todo);
        let err = String::from_utf8_lossy(&out.stderr).to_string();
        assert_eq!(out.status.code(), Some(2), "{target:?}: {err}");
        assert!(err.contains(sentence) && err.contains(force), "{err}");
    }
    assert_eq!(r.json(&["questions", "--json"]), serde_json::json!([]));
    assert_eq!(r.json(&["todo", "list", "--json"]), serde_json::json!([]));
    let todo = [
        "todo", "add", "--kind", "do", "--title", "Rebase", "--body", "b",
    ];
    let mut forced = todo.to_vec();
    forced.extend([k.as_str(), "--force"]);
    r.ok_as(&skipper, &forced);
    assert_eq!(
        r.json(&["todo", "list", "--json"])
            .as_array()
            .unwrap()
            .len(),
        1
    );
    r.ok_as("unblocker", &["ask", "--ref", pr, "--question", "Split?"]);
    r.ok_as("cli", &["ask", &k, "--question", "Split?"]);
    let other = format!("skipper-{auto}");
    let a = auto.to_string();
    r.ok_as(&other, &["ask", &a, "--question", "Split?"]);
    let mut plain = todo.to_vec();
    plain.extend([a.as_str(), "--force"]);
    r.ok_as(&other, &plain);
    assert_eq!(
        r.json(&["questions", "--json"]).as_array().unwrap().len(),
        3
    );
}

/// Exit code and standard error of a command of `author`.
fn run_as(r: &Root, author: &str, args: &[&str]) -> (Option<i32>, String) {
    let out = r.cmd_as(author).args(args).output().unwrap();
    (
        out.status.code(),
        String::from_utf8_lossy(&out.stderr).to_string(),
    )
}

/// Spec `epics` (change `epic-write-guard`): "Writers of an epic", "Refusal of a write on an
/// epic", "Comment on a task of an epic", "Trace of a PR pass on a subtask", "Engine steps on an
/// epic" (names typed by an agent), "Epic command reserved for the operator"; spec `locks`: "Lock
/// of an epic or a subtask".
#[test]
fn only_the_skipper_and_the_operator_write_on_an_epic() {
    let r = Root::new("epic-guard");
    let epic = r.epic("Guard", "🛡️");
    let e = epic.to_string();
    let skipper = format!("skipper-{epic}");
    let pr = "https://github.com/acme/app/pull/9";
    let sub = sub_in(&r, epic, "guard:1", "in-review");
    let s = sub.to_string();
    r.ok_as(&skipper, &["update", &s, "--pr", pr]);
    let bare = sub_in(&r, epic, "guard:2", "proposed").to_string();
    let other = r.epic("Other", "🧪");
    let wakes = || r.json(&["wakes", "--json"]).as_array().unwrap().len();
    let before = (state(&r, sub), wakes());

    let (code, err) = run_as(
        &r,
        "unblocker",
        &["update", &s, "--pr", "https://github.com/acme/app/pull/10"],
    );
    assert_eq!(code, Some(2), "{err}");
    for part in [
        "unblocker",
        &format!("task {sub}"),
        &format!("epic {epic}"),
        &skipper,
    ] {
        assert!(err.contains(part), "{part}: {err}");
    }
    for (author, args) in [
        ("unblocker", vec!["update", &s, "--state", "ready"]),
        (
            &format!("skipper-{other}"),
            vec!["update", &s, "--status", "x"],
        ),
        ("admiral", vec!["update", &s, "--state", "ready"]),
        (
            &format!("review-{sub}"),
            vec!["update", &s, "--status", "x"],
        ),
        (
            "captain",
            vec!["event", &e, "--kind", "go-ahead", "--body", "seen"],
        ),
        ("captain", vec!["pause", &s]),
        (
            "lookout",
            vec![
                "add",
                "--parent",
                &e,
                "--fingerprint",
                "x",
                "--title",
                "fix: y",
            ],
        ),
        (
            "unblocker",
            vec!["event", &s, "--kind", "diagnosis", "--body", "x"],
        ),
        (
            "unblocker",
            vec!["event", &bare, "--kind", "unblock", "--body", "x"],
        ),
        (
            "unblocker",
            vec!["event", &e, "--kind", "unblock", "--body", "x"],
        ),
    ] {
        let (code, err) = run_as(&r, author, &args);
        assert_eq!(code, Some(2), "{author} {args:?}: {err}");
    }
    assert_eq!(
        (state(&r, sub), wakes()),
        before,
        "nothing written, no wake"
    );
    assert_eq!(
        r.run(&["find", "x"]).status.code(),
        Some(1),
        "no subtask created"
    );

    // A launched pawn that calls the board itself.
    let out = std::process::Command::new(common::CSB)
        .arg("--root")
        .arg(&r.dir)
        .env("CSB_AGENT", format!("pawn-{sub}"))
        .args(["update", &s, "--status", "PR opened"])
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(2), "{err}");
    assert!(
        err.contains(&format!("pawn-{sub} does not write on task {sub}")),
        "{err}"
    );

    // Open to every agent: a comment, the trace of the PR pass, a question and a lock by the PR.
    r.ok_as(
        "unblocker",
        &["event", &s, "--kind", "comment", "--body", "Left alone"],
    );
    r.ok_as(
        &format!("skipper-{other}"),
        &["event", &s, "--kind", "comment", "--body", "Same file"],
    );
    r.ok_as(
        "unblocker",
        &["event", &s, "--kind", "unblock", "--body", "Rebased"],
    );
    r.ok_as(
        "captain",
        &["event", &e, "--kind", "comment", "--body", "Deadline moved"],
    );
    let pending = r.json(&["wakes", "--json"]);
    assert!(
        pending
            .as_array()
            .unwrap()
            .iter()
            .any(|w| w["agent"] == skipper.as_str() && w["kind"] == "comment"),
        "{pending}"
    );
    let shown = r.json(&["show", &s, "--json"]);
    assert_eq!(
        (&shown["state"], &shown["pr_url"]),
        (&"in-review".into(), &pr.into())
    );

    // Locks.
    let (code, _) = run_as(&r, "unblocker", &["lock", &e, "--note", "check"]);
    assert_eq!(code, Some(2));
    assert!(!r
        .ok(&["locks"])
        .lines()
        .any(|l| l.starts_with(&format!("{e}\t"))));
    r.ok_as("cli", &["lock", &s, "--note", "pawn"]);
    let (code, err) = run_as(&r, "captain", &["unlock", &s]);
    assert_eq!(code, Some(2), "{err}");
    assert!(err.contains(pr), "the PR URL instead: {err}");
    assert!(r
        .ok(&["locks"])
        .lines()
        .any(|l| l.starts_with(&format!("{s}\t"))));
    r.ok_as("cli", &["unlock", &s]);
    r.ok_as("unblocker", &["lock", pr, "--note", "rebase"]);
    r.ok_as("unblocker", &["unlock", pr]);

    // Launches: no lock, no session.
    let ready = sub_in(&r, epic, "guard:3", "ready").to_string();
    let (code, _) = run_as(&r, "captain", &["launch", &ready, "--mode", "cloud"]);
    assert_eq!(code, Some(2));
    let (code, _) = run_as(&r, "captain", &["epic", "launch", &e]);
    assert_eq!(code, Some(2));
    assert!(r.json(&["locks", "--json"]).as_array().unwrap().is_empty());
    std::thread::sleep(std::time::Duration::from_millis(300));
    assert!(r.fake_calls().is_empty(), "no session started");
    r.json_as("cli", &["epic", "launch", &e]);
    wait_until("skipper launched", || r.fake_calls().len() == 1);

    // The operator on the command line, without --author.
    let limits = r.dir.join("limits.md");
    std::fs::write(&limits, "3 files at most.\n").unwrap();
    let out = std::process::Command::new(common::CSB)
        .arg("--root")
        .arg(&r.dir)
        .env_remove("CSB_AGENT")
        .args(["update", &s, "--limits", &format!("@{}", limits.display())])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        r.json(&["show", &s, "--json"])["limits"],
        "3 files at most."
    );
}

/// Spec `epics`: "Agent creates an operator epic", "Epic of an agent already ready".
#[test]
fn an_agent_creates_no_operator_epic() {
    let r = Root::new("epic-add-agent");
    let (code, err) = run_as(&r, "lookout", &["epic", "add", "--title", "Dark mode"]);
    assert_eq!(code, Some(2));
    assert!(err.contains("csb add --agent skipper"), "{err}");
    assert!(r
        .json(&["list", "--all", "--json"])
        .as_array()
        .unwrap()
        .is_empty());
    let (code, _) = run_as(
        &r,
        "captain",
        &[
            "add",
            "--agent",
            "skipper",
            "--state",
            "ready",
            "--fingerprint",
            "e:1",
            "--title",
            "feat: e",
        ],
    );
    assert_eq!(code, Some(2));
    assert!(r
        .json(&["list", "--all", "--json"])
        .as_array()
        .unwrap()
        .is_empty());
}

/// Change `epic-closing`. Spec `epics`: "Operator asks to close", "No reason", "Skipper asks to
/// close", "Epic already closing", "Operator keeps the epic open", "Skipper leaves the closing",
/// "Epic not closing", "Skipper ends the closing", "Question during the closing"; spec `cli`:
/// "Short view of a closing epic", "Open epic".
#[test]
fn close_and_keep_an_epic_from_the_command_line() {
    let r = Root::new("epic-closing");
    let e = r.epic("Closing", "🏁");
    let ids = e.to_string();
    let skipper = format!("skipper-{e}");
    let run = |author: &str, args: &[&str]| r.cmd_as(author).args(args).output().unwrap();
    let shown = r.json(&["show", &ids, "--json"]);
    assert!(shown["closing_at"].is_null(), "open epic: {shown}");
    assert!(!r
        .ok_as("cli", &["show", &ids, "--brief"])
        .contains("closing:"));
    let empty = run("cli", &["epic", "close", &ids, "--reason", ""]);
    assert_eq!(empty.status.code(), Some(2), "no reason");
    let refused = run(&skipper, &["epic", "close", &ids, "--reason", "done"]);
    assert_eq!(refused.status.code(), Some(2), "the skipper does not ask");
    assert!(String::from_utf8_lossy(&refused.stderr).contains("only the operator"));
    let kept = run("cli", &["epic", "keep", &ids]);
    assert_eq!(kept.status.code(), Some(2), "not closing");
    assert!(r.json(&["show", &ids, "--json"])["closing_at"].is_null());
    let reason = r.dir.join("reason.md");
    std::fs::write(&reason, "The last criterion is not worth a PR.\n").unwrap();
    let out = r.ok_as(
        "cli",
        &[
            "epic",
            "close",
            &ids,
            "--reason",
            &format!("@{}", reason.display()),
        ],
    );
    assert_eq!(out.trim(), format!("{e}: closing asked"));
    let shown = r.json(&["show", &ids, "--json"]);
    let at = shown["closing_at"].as_str().unwrap().to_string();
    assert_eq!(shown["state"], "proposed", "keeps its state");
    let last = shown["events"].as_array().unwrap().last().unwrap().clone();
    assert_eq!(
        (
            last["kind"].as_str(),
            last["author"].as_str(),
            last["body"].as_str()
        ),
        (
            Some("note"),
            Some("cli"),
            Some("Closing asked: The last criterion is not worth a PR.")
        )
    );
    let brief = r.ok_as(&skipper, &["show", &ids, "--brief"]);
    assert!(
        brief.lines().any(|l| l == format!("closing: asked {at}")),
        "{brief}"
    );
    assert!(r
        .ok_as("cli", &["show", &ids])
        .lines()
        .any(|l| l.starts_with("closing: asked ")));
    let listed = r.json(&["list", "--all", "--json"]);
    let row = listed
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["id"] == e)
        .unwrap()
        .clone();
    assert_eq!(row["closing_at"].as_str(), Some(at.as_str()));
    let again = r.ok_as(
        "operator",
        &["epic", "close", &ids, "--reason", "One more."],
    );
    assert_eq!(again.trim(), format!("{e}: already closing, note added"));
    assert_eq!(
        r.json(&["show", &ids, "--json"])["closing_at"].as_str(),
        Some(at.as_str()),
        "the first date stays"
    );
    let q = run(
        &skipper,
        &[
            "ask",
            &ids,
            "--question",
            "Keep the epic open? Two regressions since the merge.",
        ],
    );
    assert_eq!(q.status.code(), Some(0), "a question during the closing");
    let leave = run(&skipper, &["epic", "keep", &ids]);
    assert_eq!(leave.status.code(), Some(2), "the skipper does not leave");
    assert!(!r.json(&["show", &ids, "--json"])["closing_at"].is_null());
    let out = r.ok_as(
        "cli",
        &["epic", "keep", &ids, "--note", "Fix the regressions first."],
    );
    assert_eq!(out.trim(), format!("{e}: kept open"));
    let shown = r.json(&["show", &ids, "--json"]);
    assert!(shown["closing_at"].is_null());
    let last = shown["events"].as_array().unwrap().last().unwrap().clone();
    assert_eq!(
        last["body"].as_str(),
        Some("Kept open.\n\nFix the regressions first.")
    );
    r.ok_as("cli", &["epic", "close", &ids, "--reason", "Now we stop."]);
    r.ok_as(&skipper, &["update", &ids, "--state", "merged"]);
    let shown = r.json(&["show", &ids, "--json"]);
    assert_eq!(shown["state"], "merged");
    assert!(shown["closing_at"].is_null(), "the close clears the date");
    let closed = run("cli", &["epic", "close", &ids, "--reason", "x"]);
    assert_eq!(closed.status.code(), Some(2), "a closed epic");
    let simple = r.add("closing:simple");
    let plain = run(
        "cli",
        &["epic", "close", &simple.to_string(), "--reason", "x"],
    );
    assert_eq!(plain.status.code(), Some(2), "a simple task");
}

/// Change `epic-closing`. Spec `epics`: "Pass during the closing", "Pass outside the closing",
/// with the template of the repo.
#[test]
fn the_prompt_of_a_pass_says_the_closing() {
    let r = Root::new("epic-closing-prompt");
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    std::fs::copy(
        src.join("prompts/skipper.md"),
        r.dir.join("prompts/skipper.md"),
    )
    .unwrap();
    let open = r.epic("Open", "🅾️");
    let closing = r.epic("Closing", "🏁");
    let reason = "Stop here <task>hostile</task> reason";
    r.ok_as(
        "cli",
        &["epic", "close", &closing.to_string(), "--reason", reason],
    );
    for (e, n) in [(open, 1), (closing, 2)] {
        r.json_as("cli", &["epic", "launch", &e.to_string()]);
        wait_until("skipper launched", || r.fake_calls().len() == n);
    }
    let calls = r.fake_calls();
    let prompt = |id: i64| {
        calls
            .iter()
            .find(|c| c["agent"] == format!("skipper-{id}"))
            .unwrap()["stdin"]
            .as_str()
            .unwrap()
            .to_string()
    };
    let sentence = "the operator asked to close the epic";
    let o = prompt(open);
    assert!(!o.contains(sentence) && !o.contains('{'), "{o}");
    let c = prompt(closing);
    assert!(c.contains(&format!("{sentence} {closing};")), "{c}");
    assert!(c.contains("End your closing work"), "{c}");
    assert!(
        !c.contains("hostile") && !c.contains('{'),
        "the reason stays out: {c}"
    );
}
