//! `csb check`: every unit reported in one run, code 2 on an error, warnings without effect on
//! the code, no write to the database, the starter crew valid.

mod common;
use common::{copy_dir, Root};
use serde_json::{json, Value};
use std::path::Path;
use std::process::{Command, Output};

/// `csb check --json` and `csb check` on the root, with an optional `PATH`.
fn check(r: &Root, path_var: Option<&str>) -> (Option<i32>, Value, String) {
    let run = |args: &[&str]| -> Output {
        let mut c = r.cmd();
        c.args(args);
        if let Some(p) = path_var {
            c.env("PATH", p);
        }
        c.output().unwrap()
    };
    let json = run(&["check", "--json"]);
    let text = run(&["check"]);
    assert_eq!(json.status.code(), text.status.code());
    let v: Value = serde_json::from_slice(&json.stdout)
        .unwrap_or_else(|e| panic!("{e}: {}", String::from_utf8_lossy(&json.stdout)));
    (
        json.status.code(),
        v,
        String::from_utf8_lossy(&text.stdout).to_string(),
    )
}

fn messages(v: &Value, level: &str) -> Vec<String> {
    v[level]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| format!("{}\t{}\t{}", p["file"], p["key"], p["message"]))
        .collect()
}

fn write_local_config(r: &Root, edit: impl FnOnce(&mut Value)) {
    let mut cfg: Value =
        serde_json::from_str(&std::fs::read_to_string(r.dir.join("config.json")).unwrap()).unwrap();
    edit(&mut cfg);
    std::fs::create_dir_all(r.dir.join("local")).unwrap();
    std::fs::write(r.dir.join("local/config.json"), cfg.to_string()).unwrap();
}

/// The test harness without `sessions_dir`: no routine warning.
fn harness_without_sessions(r: &Root) -> Value {
    let mut h = r.test_harness();
    h.as_object_mut().unwrap().remove("sessions_dir");
    h
}

#[test]
fn valid_root_is_ok_and_private_notes_are_not_reported() {
    let r = Root::new("check-ok");
    r.set_harness(harness_without_sessions(&r));
    let (code, v, text) = check(&r, None);
    assert_eq!(code, Some(0), "{v}");
    assert_eq!(text, "check: ok\n");
    assert!(
        r.dir.join("out/skills/sentinel/SKILL.md").is_file(),
        "out/ refreshed"
    );

    std::fs::create_dir_all(r.dir.join("local/prompts")).unwrap();
    std::fs::write(r.dir.join("local/prompts/pawm.md"), "typo\n").unwrap();
    std::fs::create_dir_all(r.dir.join("local/docs")).unwrap();
    std::fs::write(r.dir.join("local/docs/notes.json"), "{}").unwrap();
    std::fs::write(r.dir.join("local/WORKFLOW.md"), "notes\n").unwrap();
    let (code, v, text) = check(&r, None);
    assert_eq!(code, Some(0), "{v}");
    assert!(messages(&v, "errors").is_empty(), "{v}");
    let warnings = messages(&v, "warnings");
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(
        warnings[0].contains("local/prompts/pawm.md"),
        "{warnings:?}"
    );
    assert!(warnings[0].contains("never read"), "{warnings:?}");
    assert!(warnings[0].contains("pass, pawn, review"), "{warnings:?}");
    assert!(!warnings[0].contains("pr-pass"), "{warnings:?}");
    assert!(text.ends_with("check: 0 errors, 1 warnings\n"), "{text}");
    assert!(
        text.starts_with("warning\tlocal/prompts/pawm.md\t-\t"),
        "{text}"
    );

    std::fs::write(r.dir.join("local/team.json"), "{}").unwrap();
    let (code, v, _) = check(&r, None);
    assert_eq!(code, Some(0));
    assert!(messages(&v, "warnings")
        .iter()
        .any(|w| w.contains("local/team.json") && w.contains("never read")));
}

#[test]
fn broken_registry_does_not_stop_the_check() {
    let r = Root::new("check-registry");
    std::fs::write(r.dir.join("local/residents.json"), "{ not json").unwrap();
    let mut h = r.test_harness();
    h["model"] = "m".into();
    r.set_harness(h);
    write_local_config(&r, |c| c["default_repo"] = "x".into());
    let (code, v, _) = check(&r, None);
    assert_eq!(code, Some(2), "{v}");
    let errors = messages(&v, "errors");
    assert!(
        errors
            .iter()
            .any(|e| e.contains("local/residents.json") && e.contains("invalid")),
        "{errors:?}"
    );
    assert!(
        errors
            .iter()
            .any(|e| e.contains("unknown key 'default_repo'")),
        "{errors:?}"
    );
    assert!(
        errors
            .iter()
            .any(|e| e.contains("local/harness.json") && e.contains("model")),
        "{errors:?}"
    );
    let warnings = messages(&v, "warnings").join("\n");
    for unit in ["collectors", "skills"] {
        assert!(
            warnings.contains(&format!("skipped: the {unit} need")),
            "{warnings}"
        );
    }
}

#[test]
fn config_values_are_checked_in_one_run() {
    let r = Root::new("check-config");
    write_local_config(&r, |c| {
        c["default_repo"] = "x".into();
        c["default_repo_dir"] = "/nonexistent/csb-check".into();
        c["backup"] = json!({ "command": ["missing-bin", "{file}"] });
    });
    let (code, v, text) = check(&r, None);
    assert_eq!(code, Some(2));
    let errors = messages(&v, "errors");
    assert_eq!(errors.len(), 3, "{errors:?}");
    assert!(
        errors[0].contains("\"local/config.json\"")
            && errors[0].contains("unknown key 'default_repo'")
            && errors[0].contains("known keys: port, default_repo_dir"),
        "{errors:?}"
    );
    assert!(errors[1].contains("\"default_repo_dir\""), "{errors:?}");
    assert!(
        errors[2].contains("\"backup.command\"") && errors[2].contains("missing-bin"),
        "{errors:?}"
    );
    assert!(text.contains("check: 3 errors, "), "{text}");
}

#[test]
fn closed_config_values_need_the_registry() {
    let r = Root::new("check-closed");
    write_local_config(&r, |c| {
        c["signals"] = json!({ "agents": { "lookut": { "min_days": 1 } } });
    });
    let (code, v, _) = check(&r, None);
    assert_eq!(code, Some(2));
    let errors = messages(&v, "errors");
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(
        errors[0].contains("local/config.json")
            && errors[0].contains("signals.agents.lookut")
            && errors[0].contains("sentinel, listener"),
        "{errors:?}"
    );
    let due = r.run(&["signal", "due"]);
    assert_eq!(due.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&due.stderr).contains("signals.agents.lookut"));

    write_local_config(&r, |c| c["admiral_pawn_mode"] = "clod".into());
    let admiral = r.run(&["admiral"]);
    assert_eq!(admiral.status.code(), Some(2));
    let err = String::from_utf8_lossy(&admiral.stderr);
    assert!(
        err.contains("admiral_pawn_mode") && err.contains("local") && err.contains("cloud"),
        "{err}"
    );
    assert!(r.fake_calls().is_empty(), "no launch");
    let (code, v, _) = check(&r, None);
    assert_eq!(code, Some(2));
    assert!(messages(&v, "errors").join("\n").contains("clod"), "{v}");
}

#[test]
fn open_family_without_an_owner_is_reported() {
    let r = Root::new("check-family");
    write_local_config(&r, |c| {
        c["signals"] = json!({ "families": { "tool": { "min_days": 1, "open": true } } });
    });
    let (code, v, _) = check(&r, None);
    assert_eq!(code, Some(2));
    let errors = messages(&v, "errors");
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(
        errors[0].contains("local/config.json")
            && errors[0].contains("signals.families.tool.owner")
            && errors[0].contains("sentinel"),
        "{errors:?}"
    );
    let due = r.run(&["signal", "due"]);
    assert_eq!(due.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&due.stderr).contains("signals.families.tool.owner"));
    write_local_config(&r, |c| {
        c["signals"] =
            json!({ "families": { "tool": { "min_days": 1, "owner": "lookout", "open": true } } });
    });
    let (code, v, _) = check(&r, None);
    assert!(messages(&v, "errors").is_empty(), "{v}");
    assert_ne!(code, Some(2));
}

#[test]
fn harness_binary_and_variables() {
    let r = Root::new("check-harness");
    let mut h = harness_without_sessions(&r);
    h["bin"] = "claud".into();
    h["permissions"]["default"] = json!(["Bash({bord} *)"]);
    r.set_harness(h);
    let empty = r.dir.join("empty-path");
    std::fs::create_dir_all(&empty).unwrap();
    let path_var = format!("{}:/usr/bin:/bin", empty.display());
    let (code, v, _) = check(&r, Some(&path_var));
    assert_eq!(code, Some(2));
    let errors = messages(&v, "errors");
    assert_eq!(errors.len(), 2, "{errors:?}");
    assert!(
        errors[0].contains("\"local/harness.json\"\t\"bin\"") && errors[0].contains("claud"),
        "{errors:?}"
    );
    assert!(
        errors[1].contains("\"permissions.default\"")
            && errors[1].contains("{bord}")
            && errors[1].contains("{board}"),
        "{errors:?}"
    );
}

/// Spec `config-check`, "Unknown model", "Unused permissions", "Former harness file" and the merged
/// roles: each name of an agent exists in the harness, each name of the harness is used.
#[test]
fn names_of_models_and_permissions_are_checked() {
    let r = Root::new("check-names");
    let mut h = harness_without_sessions(&r);
    h["models"] = json!({ "default": ["-m", "a"], "strong": ["-m", "b"], "light": ["-m", "c"] });
    h["permissions"]["old"] = json!(["-x"]);
    r.set_harness(h);
    let private = |v: Value| {
        std::fs::write(r.dir.join("local/residents.json"), v.to_string()).unwrap();
    };
    let roles = |pawn: Value| {
        json!({ "residents": [{ "id": "lookout", "icon": "x", "routine": "lookout-watch",
                                "notes_signals": true, "model": "strong" }],
                "roles": { "pawn": pawn } })
    };
    private(roles(json!({ "model": "light" })));
    let (code, v, _) = check(&r, None);
    assert_eq!(code, Some(0), "{v}");
    let warnings = messages(&v, "warnings");
    let unused: Vec<&String> = warnings.iter().filter(|w| w.contains("names it")).collect();
    assert_eq!(unused.len(), 1, "{warnings:?}");
    assert!(unused[0].contains("local/harness.json") && unused[0].contains("permissions.old"));

    private(roles(json!({ "model": "huge", "permissions": "open" })));
    let (code, v, _) = check(&r, None);
    assert_eq!(code, Some(2), "{v}");
    let errors = messages(&v, "errors");
    assert_eq!(errors.len(), 2, "{errors:?}");
    for (error, words) in errors.iter().zip([
        ["roles.pawn.model", "'huge'", "default, light, strong"],
        [
            "roles.pawn.permissions",
            "'open'",
            "default, old, read-only, skipper",
        ],
    ]) {
        assert!(error.contains("local/residents.json"), "{error}");
        for word in words {
            assert!(error.contains(word), "{word}: {error}");
        }
    }

    r.set_harness(json!({ "harness": { "bin": "x", "profiles": { "review": ["{bin}"] } } }));
    let (code, v, _) = check(&r, None);
    assert_eq!(code, Some(2), "{v}");
    let errors = messages(&v, "errors").join("\n");
    for word in ["models", "permissions", "roles.review"] {
        assert!(errors.contains(word), "{word}: {errors}");
    }
}

#[test]
fn collectors_are_checked_without_running() {
    let r = Root::new("check-collectors");
    r.set_harness(harness_without_sessions(&r));
    let dir = r.dir.join("local/collectors");
    std::fs::create_dir_all(&dir).unwrap();
    let marker = r.dir.join("ran");
    std::fs::write(
        dir.join("demo.json"),
        json!({ "argv": ["./demo.sh"], "author": "sentinel" }).to_string(),
    )
    .unwrap();
    std::fs::write(
        dir.join("other.json"),
        json!({ "argv": ["touch", marker], "author": "lookut" }).to_string(),
    )
    .unwrap();
    let (code, v, _) = check(&r, None);
    assert_eq!(code, Some(2));
    let errors = messages(&v, "errors");
    assert_eq!(errors.len(), 2, "{errors:?}");
    assert!(
        errors[0].contains("local/collectors/demo.json")
            && errors[0].contains("source demo")
            && errors[0].contains("demo.sh"),
        "{errors:?}"
    );
    assert!(
        errors[1].contains("local/collectors/other.json")
            && errors[1].contains("lookut")
            && errors[1].contains("sentinel, listener"),
        "{errors:?}"
    );
    assert!(!marker.exists(), "no collector runs");
}

#[test]
fn skills_are_assembled_without_a_database_write() {
    let r = Root::new("check-skills");
    r.set_harness(harness_without_sessions(&r));
    r.ok(&["list"]);
    let db = r.dir.join("board.db");
    let before = std::fs::metadata(&db).unwrap();
    r.add_resident(json!({ "id": "ghost", "icon": "x" }));
    let (code, v, _) = check(&r, None);
    assert_eq!(code, Some(2));
    let errors = messages(&v, "errors");
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(
        errors[0].contains("resident ghost") && errors[0].contains("skill ghost"),
        "{errors:?}"
    );
    let after = std::fs::metadata(&db).unwrap();
    assert_eq!(before.len(), after.len());
    assert_eq!(before.modified().unwrap(), after.modified().unwrap());
}

#[test]
fn routines_without_a_schedule_are_warnings() {
    let r = Root::new("check-routines");
    let tasks = r.dir.join("desktop/a/b");
    std::fs::create_dir_all(&tasks).unwrap();
    std::fs::write(
        tasks.join("scheduled-tasks.json"),
        json!({ "scheduledTasks": [
            { "id": "sentinel-watch", "cronExpression": "0 7 * * 1-5", "enabled": true },
            { "id": "listener-watch", "cronExpression": "61 7 * * *", "enabled": true },
        ] })
        .to_string(),
    )
    .unwrap();
    let collectors = r.dir.join("collectors");
    std::fs::create_dir_all(&collectors).unwrap();
    std::fs::write(collectors.join("x.sh"), "#!/bin/sh\nexit 0\n").unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(
        collectors.join("x.sh"),
        std::fs::Permissions::from_mode(0o755),
    )
    .unwrap();
    std::fs::write(
        collectors.join("routes.json"),
        json!({ "argv": ["./x.sh"], "author": "usage", "wake": "usage" }).to_string(),
    )
    .unwrap();
    let (code, v, _) = check(&r, None);
    assert_eq!(code, Some(0), "{v}");
    let warnings = messages(&v, "warnings").join("\n");
    assert!(
        warnings.contains("routine captain-watch of the resident captain: no scheduled task"),
        "{warnings}"
    );
    assert!(
        !warnings.contains("resident usage"),
        "a collect wakes it: {warnings}"
    );
    assert!(!warnings.contains("routine sentinel-watch"), "{warnings}");
    assert!(
        warnings.contains("routine listener-watch: cron expression '61 7 * * *'"),
        "{warnings}"
    );
}

/// Spec `config-check`, "Resident woken by events".
#[test]
fn a_resident_woken_by_events_needs_no_schedule() {
    let r = Root::new("check-wake-on");
    std::fs::create_dir_all(r.dir.join("desktop")).unwrap();
    std::fs::create_dir_all(r.dir.join("local")).unwrap();
    std::fs::write(
        r.dir.join("local/residents.json"),
        json!({ "residents": [{ "id": "captain", "icon": "👑", "routine": "captain-watch",
            "creates_tasks": true, "arbiter": true, "launchable": true,
            "wake_on": ["task-proposed"] }] })
        .to_string(),
    )
    .unwrap();
    let (code, v, _) = check(&r, None);
    assert_eq!(code, Some(0), "{v}");
    let warnings = messages(&v, "warnings").join("\n");
    assert!(!warnings.contains("captain-watch"), "{warnings}");
    assert!(warnings.contains("routine sentinel-watch"), "{warnings}");
}

/// Spec `config-check` "Old key": `open_prs` gives one warning, code 0, and its program is not
/// searched in the `PATH`.
#[test]
fn old_open_prs_key_is_one_warning() {
    let r = Root::new("check-open-prs");
    r.set_harness(harness_without_sessions(&r));
    write_local_config(&r, |c| {
        c["open_prs"] = json!(["no-such-count-command", "{github}"])
    });
    let (code, v, text) = check(&r, None);
    assert_eq!(code, Some(0), "{v}");
    let warnings = messages(&v, "warnings");
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(warnings[0].contains("\"open_prs\""), "{warnings:?}");
    assert!(warnings[0].contains("PR watch"), "{warnings:?}");
    assert!(!text.contains("no-such-count-command"), "{text}");
}

/// Spec `config-check`, "Unknown day", and the other keys of the tick; `wake_on` with an unknown
/// kind.
#[test]
fn wake_settings_are_checked() {
    let r = Root::new("check-wake");
    r.set_harness(harness_without_sessions(&r));
    write_local_config(&r, |c| c["wake"] = json!({ "days": ["mon", "funday"] }));
    let (code, v, _) = check(&r, None);
    assert_eq!(code, Some(2), "{v}");
    let errors = messages(&v, "errors").join("\n");
    assert!(errors.contains("wake.days"), "{errors}");
    assert!(
        errors.contains("mon, tue, wed, thu, fri, sat, sun"),
        "{errors}"
    );
    for (key, value, cited) in [
        ("pr_watch", json!([]), "pr_watch"),
        ("open_prs_max", json!(0), "open_prs_max"),
        (
            "pawn_report",
            json!({ "read_at_min": [90, 30] }),
            "read_at_min",
        ),
        ("wake", json!({ "interval_min": 0 }), "wake.interval_min"),
        (
            "wake",
            json!({ "checks_wait_min": 0 }),
            "wake.checks_wait_min",
        ),
        (
            "wake",
            json!({ "checks_wait_min": "45" }),
            "wake.checks_wait_min",
        ),
    ] {
        write_local_config(&r, |c| c[key] = value.clone());
        let (code, v, _) = check(&r, None);
        assert_eq!(code, Some(2), "{key}: {v}");
        assert!(
            messages(&v, "errors").join("\n").contains(cited),
            "{key}: {v}"
        );
    }
    std::fs::remove_file(r.dir.join("local/config.json")).unwrap();
    std::fs::write(
        r.dir.join("local/residents.json"),
        json!({ "residents": [{ "id": "scout", "icon": "x", "wake_on": ["deploy"] }] }).to_string(),
    )
    .unwrap();
    let (code, v, _) = check(&r, None);
    assert_eq!(code, Some(2), "{v}");
    let errors = messages(&v, "errors").join("\n");
    assert!(
        errors.contains("deploy") && errors.contains("pr-merged"),
        "{errors}"
    );
}

// spec: config-check / Command of "Ready for review" checked / Missing variable
#[test]
fn pr_ready_without_the_pr_is_refused() {
    let r = Root::new("check-pr-ready");
    r.set_harness(harness_without_sessions(&r));
    for bad in [json!(["gh", "pr", "ready"]), json!([])] {
        write_local_config(&r, |c| c["pr_ready"] = bad.clone());
        let (code, v, _) = check(&r, None);
        assert_eq!(code, Some(2), "{bad}: {v}");
        let errors = messages(&v, "errors").join("\n");
        assert!(
            errors.contains("pr_ready") && errors.contains("{pr}"),
            "{errors}"
        );
    }
}

// spec: config-check / Command of "Ready for review" checked / Key absent
#[test]
fn an_absent_pr_ready_is_not_reported() {
    let r = Root::new("check-pr-ready-absent");
    r.set_harness(harness_without_sessions(&r));
    write_local_config(&r, |c| {
        c.as_object_mut().unwrap().remove("pr_ready");
    });
    let (code, v, text) = check(&r, None);
    assert_eq!(code, Some(0), "{v}");
    assert!(!text.contains("pr_ready"), "{text}");
}

/// Spec `config-check`, "Flag without a subscription": one warning, code 0; none with `wake_on`.
#[test]
fn wait_flag_without_a_subscription_is_a_warning() {
    let r = Root::new("check-wait-flag");
    r.set_harness(harness_without_sessions(&r));
    let captain = |wake_on: Value| {
        json!({ "residents": [{ "id": "captain", "icon": "👑", "routine": "captain-watch",
            "creates_tasks": true, "arbiter": true, "launchable": true,
            "wake_after_checks": true, "wake_on": wake_on }] })
        .to_string()
    };
    std::fs::create_dir_all(r.dir.join("local")).unwrap();
    std::fs::write(r.dir.join("local/residents.json"), captain(json!([]))).unwrap();
    let (code, v, _) = check(&r, None);
    assert_eq!(code, Some(0), "{v}");
    let flagged: Vec<String> = messages(&v, "warnings")
        .into_iter()
        .filter(|m| m.contains("wake_after_checks"))
        .collect();
    assert_eq!(flagged.len(), 1, "{flagged:?}");
    assert!(flagged[0].contains("captain"), "{flagged:?}");
    std::fs::write(
        r.dir.join("local/residents.json"),
        captain(json!(["pr-commented"])),
    )
    .unwrap();
    let (code, v, _) = check(&r, None);
    assert_eq!(code, Some(0), "{v}");
    assert!(
        !messages(&v, "warnings")
            .join("\n")
            .contains("wake_after_checks"),
        "{v}"
    );
}

/// Spec `config-check`, "Private pawn template from before the change", "Report argv without the
/// session".
#[test]
fn pawn_template_and_report_argv_are_checked() {
    let r = Root::new("check-pawn");
    r.set_harness(harness_without_sessions(&r));
    std::fs::create_dir_all(r.dir.join("local/prompts")).unwrap();
    std::fs::write(
        r.dir.join("local/prompts/pawn.md"),
        "Mission: {task}\nBranch `<type>/<kebab>`. End with the link of the PR.\n",
    )
    .unwrap();
    let (code, v, _) = check(&r, None);
    assert_eq!(code, Some(0), "{v}");
    let warnings = messages(&v, "warnings");
    assert_eq!(warnings.len(), 2, "{warnings:?}");
    assert!(warnings.iter().all(|w| w.contains("local/prompts/pawn.md")));
    assert!(warnings.iter().any(|w| w.contains("{branch_suffix}")));
    assert!(warnings.iter().any(|w| w.contains("outcome:")));
    std::fs::remove_file(r.dir.join("local/prompts/pawn.md")).unwrap();
    let mut h = harness_without_sessions(&r);
    h["cloud"]["report"] = json!("/opt/absent/report.sh");
    r.set_harness(h.clone());
    let (code, v, _) = check(&r, None);
    assert_eq!(code, Some(2), "{v}");
    let errors = messages(&v, "errors").join("\n");
    assert!(
        errors.contains("cloud.report") && errors.contains("/opt/absent/report.sh"),
        "{errors}"
    );
    h["cloud"].as_object_mut().unwrap().remove("report");
    r.set_harness(h);
    let (code, v, _) = check(&r, None);
    assert_eq!(code, Some(0), "{v}");
    assert!(messages(&v, "warnings")
        .iter()
        .any(|w| w.contains("cloud.report") && w.contains("missing")));
}

/// Change `queued-wakes-tab`, "Private template without the sentence": a private wake template
/// that does not name `unblock-asked` is one warning that cites it, code 0; the shipped one none.
/// Change `schedules`: the same template without `scheduled` is a second warning.
#[test]
fn a_wake_template_without_the_asked_kind_is_a_warning() {
    let r = Root::new("check-wake-template");
    r.set_harness(harness_without_sessions(&r));
    let (code, v, _) = check(&r, None);
    assert_eq!((code, messages(&v, "warnings").len()), (Some(0), 0), "{v}");
    std::fs::create_dir_all(r.dir.join("local/prompts")).unwrap();
    std::fs::write(
        r.dir.join("local/prompts/wake-events.md"),
        "Read {file}, then handle:\n<events>\n{events}\n</events>\n",
    )
    .unwrap();
    let (code, v, _) = check(&r, None);
    assert_eq!(code, Some(0), "{v}");
    let warnings = messages(&v, "warnings");
    assert_eq!(warnings.len(), 2, "{warnings:?}");
    assert!(
        warnings[0].contains("local/prompts/wake-events.md")
            && warnings[0].contains("does not name scheduled"),
        "{warnings:?}"
    );
    assert!(
        warnings[1].contains("local/prompts/wake-events.md")
            && warnings[1].contains("unblock-asked"),
        "{warnings:?}"
    );
}

/// `csb check --json` with `HOME` on a throwaway folder: the link of the tick timer is under it.
fn check_home(r: &Root, home: &Path) -> (Option<i32>, Value) {
    let out = r
        .cmd()
        .args(["check", "--json"])
        .env("HOME", home)
        .output()
        .unwrap();
    let v: Value = serde_json::from_slice(&out.stdout)
        .unwrap_or_else(|e| panic!("{e}: {}", String::from_utf8_lossy(&out.stdout)));
    (out.status.code(), v)
}

/// Spec `config-check`, "Review settings checked": "Template not found", "Review without permissions",
/// "Private template without the verdict line", the values of `review` and the tick timer.
#[test]
fn review_settings_are_checked() {
    let r = Root::new("check-review");
    let home = r.dir.join("home");
    std::fs::create_dir_all(home.join(".config/systemd/user/timers.target.wants")).unwrap();
    r.set_harness(harness_without_sessions(&r));
    let set_review = |review: Value| {
        let mut repos = json!({ "app": { "path": r.dir, "github": "acme/app", "status": "home",
                                         "base": "main" } });
        repos["app"]["review"] = review;
        r.set_config("repos", repos);
    };
    set_review(json!({ "template": "review" }));
    let (code, v) = check_home(&r, &home);
    assert_eq!(code, Some(0), "{v}");
    let warnings = messages(&v, "warnings");
    assert!(
        warnings.iter().any(|w| w.contains("csb-tick.timer")),
        "{warnings:?}"
    );
    std::os::unix::fs::symlink(
        "/dev/null",
        home.join(".config/systemd/user/timers.target.wants/csb-tick.timer"),
    )
    .unwrap();
    let (code, v) = check_home(&r, &home);
    assert_eq!((code, messages(&v, "warnings").len()), (Some(0), 0), "{v}");
    set_review(json!({ "template": "review-full" }));
    let (code, v) = check_home(&r, &home);
    assert_eq!(code, Some(2), "{v}");
    let errors = messages(&v, "errors").join("\n");
    assert!(
        errors.contains("repo app") && errors.contains("prompts/review-full.md"),
        "{errors}"
    );
    // A review never takes the default permissions in place of missing ones.
    let private = r.dir.join("local/residents.json");
    std::fs::write(&private, r#"{"residents": [], "roles": {"review": {}}}"#).unwrap();
    let (code, v) = check_home(&r, &home);
    assert_eq!(code, Some(2), "{v}");
    let errors = messages(&v, "errors").join("\n");
    assert!(errors.contains("roles.review.permissions"), "{errors}");
    std::fs::remove_file(&private).unwrap();
    set_review(json!({ "template": "review" }));
    std::fs::create_dir_all(r.dir.join("local/prompts")).unwrap();
    std::fs::write(r.dir.join("local/prompts/review.md"), "Review {pr}.\n").unwrap();
    let (code, v) = check_home(&r, &home);
    assert_eq!(code, Some(0), "{v}");
    let warnings = messages(&v, "warnings");
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(
        warnings[0].contains("local/prompts/review.md") && warnings[0].contains("verdict:"),
        "{warnings:?}"
    );
    for (review, cited) in [
        (json!({"settle_min": 1441}), "review.settle_min"),
        (json!({"max_running": 0}), "review.max_running"),
        (json!({"cap": 2}), "cap"),
    ] {
        r.set_config("review", review);
        let (code, v) = check_home(&r, &home);
        assert_eq!(code, Some(2), "{v}");
        assert!(messages(&v, "errors").join("\n").contains(cited), "{v}");
    }
}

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

#[test]
fn starter_crew_passes_the_check() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR"));
    let r = Root::new("check-starter");
    let fresh = r.dir.join("fresh");
    copy_dir(&src.join("prompts"), &fresh.join("prompts"));
    copy_dir(&src.join("examples/starter"), &fresh.join("local"));
    copy_dir(
        &src.join("examples/harness"),
        &fresh.join("examples/harness"),
    );
    let clone = r.dir.join("clone");
    std::fs::create_dir_all(&clone).unwrap();
    git(&clone, &["init", "-q"]);
    git(
        &clone,
        &["remote", "add", "origin", "https://github.com/acme/app.git"],
    );
    git(
        &clone,
        &[
            "symbolic-ref",
            "refs/remotes/origin/HEAD",
            "refs/remotes/origin/main",
        ],
    );
    std::fs::write(
        fresh.join("local/config.json"),
        json!({ "default_repo_dir": clone }).to_string(),
    )
    .unwrap();
    let path = fresh.join("local/harness.json");
    let mut h: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    h["bin"] = src
        .join("tests/fake-claude.sh")
        .display()
        .to_string()
        .into();
    std::fs::write(&path, h.to_string()).unwrap();
    let home = r.dir.join("home");
    std::fs::create_dir_all(&home).unwrap();
    let out = Command::new(common::CSB)
        .arg("--root")
        .arg(&fresh)
        .args(["check", "--json"])
        .env("HOME", &home)
        .output()
        .unwrap();
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(out.status.code(), Some(0), "{v}");
    assert_eq!(v["errors"], json!([]), "{v}");
}

#[test]
fn an_author_of_the_config_that_is_a_resident_is_an_error() {
    let r = Root::new("check-authors");
    r.set_harness(harness_without_sessions(&r));
    write_local_config(&r, |c| c["authors"] = json!(["test", "lookout"]));
    let (code, v, _) = check(&r, None);
    assert_eq!(code, Some(2), "{v}");
    let errors = messages(&v, "errors");
    assert_eq!(errors.len(), 1, "{errors:?}");
    for word in ["local/config.json", "\"authors\"", "lookout"] {
        assert!(errors[0].contains(word), "{errors:?}");
    }
}

/// Spec `config-check` (change `epic-write-guard`): "Private registry with the old right". Spec
/// `team`: "Right without effect": the registry still loads.
#[test]
fn the_old_right_of_the_epics_is_a_warning() {
    let r = Root::new("check-old-right");
    r.set_harness(harness_without_sessions(&r));
    std::fs::create_dir_all(r.dir.join("local/skills/scout")).unwrap();
    std::fs::write(
        r.dir.join("local/skills/scout/SKILL.md"),
        "---\nname: scout\ndescription: A scout of the tests, with the old right.\n---\n# Scout\n",
    )
    .unwrap();
    std::fs::write(
        r.dir.join("local/residents.json"),
        json!({ "residents": [{ "id": "scout", "icon": "🧭", "creates_tasks": true,
            "epics_need_operator": true }] })
        .to_string(),
    )
    .unwrap();
    let (code, v, text) = check(&r, None);
    assert_eq!(code, Some(0), "{v}");
    let flagged: Vec<String> = messages(&v, "warnings")
        .into_iter()
        .filter(|m| m.contains("epics_need_operator"))
        .collect();
    assert_eq!(flagged.len(), 1, "{v}");
    for part in [
        "local/residents.json",
        "scout",
        "only the operator approves the plan",
    ] {
        assert!(flagged[0].contains(part), "{part}: {flagged:?}");
    }
    assert!(text.contains("warning"), "{text}");
    r.ok(&["list"]);
}

/// The investigation from the page is gone. A private template of it is read by nothing: the board
/// starts, and `csb check` warns that it does nothing.
#[test]
fn private_investigation_template_is_a_warning() {
    let r = Root::new("check-investigation");
    std::fs::create_dir_all(r.dir.join("local/prompts")).unwrap();
    std::fs::write(
        r.dir.join("local/prompts/investigation.md"),
        "Investigate task {id}.\n",
    )
    .unwrap();
    let (code, v, _) = check(&r, None);
    assert_eq!(code, Some(0), "{v}");
    assert!(messages(&v, "errors").is_empty(), "{v}");
    let warnings: Vec<String> = messages(&v, "warnings")
        .into_iter()
        .filter(|w| w.contains("local/prompts/"))
        .collect();
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(
        warnings[0].contains("local/prompts/investigation.md")
            && warnings[0].contains("never read"),
        "{warnings:?}"
    );
    r.ok(&["list"]);
}

/// Change `schedules`, spec `config-check`: "Resident with a schedule of the board" (no warning,
/// with and without `sessions_dir`), "Two schedulers for one routine" (one warning that names
/// both), and the database left as it was.
#[test]
fn a_schedule_of_the_board_schedules_a_resident() {
    let r = Root::new("check-board-schedule");
    let tasks = r.dir.join("desktop/a/b");
    std::fs::create_dir_all(&tasks).unwrap();
    std::fs::write(
        tasks.join("scheduled-tasks.json"),
        json!({ "scheduledTasks": [
            { "id": "sentinel-watch", "cronExpression": "0 7 * * 1-5", "enabled": true },
        ] })
        .to_string(),
    )
    .unwrap();
    r.ok_as(
        "cli",
        &[
            "schedule",
            "add",
            "--resident",
            "listener",
            "--cron",
            "0 9 * * 1-5",
        ],
    );
    let (code, v, _) = check(&r, None);
    assert_eq!(code, Some(0), "{v}");
    let warnings = messages(&v, "warnings").join("\n");
    assert!(!warnings.contains("routine listener-watch"), "{warnings}");
    assert!(warnings.contains("routine captain-watch"), "{warnings}");
    assert!(!warnings.contains("run twice"), "{warnings}");
    // A schedule of the board and an enabled scheduled task: one warning that names both.
    r.ok_as(
        "cli",
        &[
            "schedule",
            "add",
            "--resident",
            "sentinel",
            "--cron",
            "0 9 * * 1-5",
        ],
    );
    let db = r.dir.join("board.db");
    let before = std::fs::metadata(&db).unwrap();
    let (code, v, _) = check(&r, None);
    assert_eq!(code, Some(0), "{v}");
    let twice: Vec<String> = messages(&v, "warnings")
        .into_iter()
        .filter(|w| w.contains("run twice"))
        .collect();
    assert_eq!(twice.len(), 1, "{twice:?}");
    assert!(
        twice[0].contains("resident sentinel")
            && twice[0].contains("schedule 2 of the board")
            && twice[0].contains("scheduled task sentinel-watch"),
        "{twice:?}"
    );
    let after = std::fs::metadata(&db).unwrap();
    assert_eq!(before.len(), after.len());
    assert_eq!(before.modified().unwrap(), after.modified().unwrap());
    // Without `sessions_dir`: nothing for the resident with a schedule.
    r.set_harness(harness_without_sessions(&r));
    let (_, v, _) = check(&r, None);
    assert!(
        !messages(&v, "warnings").join("\n").contains("listener"),
        "{v}"
    );
}

/// Change `schedules`, spec `config-check`: "Job without its file", "Schedule of a removed
/// source".
#[test]
fn jobs_and_schedules_are_checked() {
    let r = Root::new("check-jobs");
    r.set_harness(harness_without_sessions(&r));
    let collectors = r.dir.join("collectors");
    std::fs::create_dir_all(&collectors).unwrap();
    let script = collectors.join("usage.sh");
    std::fs::write(&script, "#!/bin/sh\nexit 0\n").unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::write(
        collectors.join("usage.json"),
        json!({ "argv": ["./usage.sh"], "author": "usage" }).to_string(),
    )
    .unwrap();
    let n = r
        .ok_as(
            "cli",
            &[
                "schedule",
                "add",
                "--collector",
                "usage",
                "--cron",
                "0 8 * * 1-5",
            ],
        )
        .trim()
        .to_string();
    let (code, v, _) = check(&r, None);
    assert_eq!((code, messages(&v, "warnings").len()), (Some(0), 0), "{v}");
    std::fs::remove_file(collectors.join("usage.json")).unwrap();
    write_local_config(&r, |c| {
        c["jobs"] = json!({ "sweep": { "argv": ["/nonexistent/sweep"] } })
    });
    let (code, v, _) = check(&r, None);
    assert_eq!(code, Some(2), "{v}");
    let errors = messages(&v, "errors");
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(
        errors[0].contains("jobs.sweep.argv") && errors[0].contains("/nonexistent/sweep"),
        "{errors:?}"
    );
    let warnings = messages(&v, "warnings");
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(
        warnings[0].contains(&format!("schedule {n} (collector usage)"))
            && warnings[0].contains("no longer declared"),
        "{warnings:?}"
    );
}

/// Spec `config-check`, "Unknown model of a schedule": the enabled schedule only; a model that a
/// schedule names is used.
#[test]
fn models_of_the_schedules_are_checked() {
    let r = Root::new("check-schedule-model");
    let mut h = harness_without_sessions(&r);
    h["models"] = json!({ "default": ["-m", "a"], "huge": ["-m", "b"] });
    r.set_harness(h.clone());
    let add = |cron: &str, more: &[&str]| {
        let args = ["schedule", "add", "--resident", "listener", "--cron", cron];
        let args = [&args[..], &["--model", "huge"], more].concat();
        r.ok_as("cli", &args).trim().to_string()
    };
    let n = add("0 9 * * 1", &[]);
    add("0 9 * * 2", &["--disabled"]);
    let (code, v, _) = check(&r, None);
    assert_eq!(code, Some(0), "{v}");
    assert!(!v.to_string().contains("models.huge"), "used: {v}");
    h["models"].as_object_mut().unwrap().remove("huge");
    r.set_harness(h);
    let (code, v, _) = check(&r, None);
    assert_eq!(code, Some(2), "{v}");
    let errors = messages(&v, "errors");
    assert_eq!(errors.len(), 1, "{errors:?}");
    for word in ["board.db", &format!("schedule {n} "), "'huge'"] {
        assert!(errors[0].contains(word), "{word}: {errors:?}");
    }
}
