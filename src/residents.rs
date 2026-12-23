//! Registry of the residents: the permanent agents read from `residents.json`, with their rights.
//! `local/residents.json` adds to it: merge by resident `id`.
//!
//! The engine knows no resident: it reads their ids and their rights here.
//! `main` reads the registry once and installs it; `db`, `signals` and `server` read it with `get`.
//! `pawn`, `skipper` and `admiral` are engine roles: no resident takes their id.

use crate::config::Paths;
use crate::{AppError, Result};
use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

/// A resident of the registry. Its `id` is also the name the page shows.
#[derive(Deserialize, Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Resident {
    /// Id in the database and in the CLI (agent of a task, author), and displayed name.
    pub id: String,
    pub icon: String,
    /// Folder of its skill (`skills/<skill>/`). Default: the `id`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skill: Option<String>,
    /// Id of its routine (`out/routines/<routine>.md`), also the agent of its passes. Default: the
    /// `id`.
    #[serde(default)]
    pub routine: Option<String>,
    /// Can note a signal (`csb signal note`).
    #[serde(default)]
    pub notes_signals: bool,
    /// Can be the agent of a task (`csb add --agent`).
    #[serde(default)]
    pub creates_tasks: bool,
    /// Pauses and resumes a task outside an epic. It approves no plan of an epic.
    #[serde(default)]
    pub arbiter: bool,
    /// "Launch" button of the page.
    #[serde(default)]
    pub launchable: bool,
    /// Former right, without effect: the operator alone approves the plan of every epic. Still
    /// accepted so that a private registry that carries it loads; `csb check` warns about it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub epics_need_operator: bool,
    /// Pass limited to one PR from the page: `unblock` or `review`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pr_pass: Option<String>,
    /// Kinds of wake events (`wakes::KINDS`) that wake this resident when nobody is addressed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub wake_on: Vec<String>,
    /// Also woken by the events of an epic and of its subtasks (skipper of the epic first).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub wake_epics: bool,
    /// The tick keeps its wakes about an open PR whose checks run, up to `wake.checks_wait_min`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub wake_after_checks: bool,
    /// Name of its list of `models` in `local/harness.json`. Default: `default`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// Name of its list of `permissions` in `local/harness.json`. Default: `default`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub permissions: Option<String>,
    /// Extra arguments of its sessions, the last ones of the command.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub args: Vec<String>,
}

#[derive(Deserialize, Serialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Residents {
    pub residents: Vec<Resident>,
    /// Icon of the "code" roles of the engine, launch settings of the others. A missing role takes
    /// its neutral default.
    #[serde(default)]
    pub roles: Roles,
    /// Skill of the shared contract: `csb skills sync` puts its body in each other skill.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contract: Option<String>,
}

impl Resident {
    /// Folder of its skill: `skill`, else the `id`.
    pub fn skill_name(&self) -> &str {
        self.skill.as_deref().unwrap_or(&self.id)
    }

    /// Its routine: `routine`, else the `id`.
    pub fn routine_name(&self) -> &str {
        self.routine.as_deref().unwrap_or(&self.id)
    }

    /// Settings of its sessions.
    pub fn settings(&self) -> Settings {
        Settings {
            model: self.model.clone(),
            permissions: self.permissions.clone(),
            args: self.args.clone(),
        }
    }
}

/// How csb launches an agent: names of `local/harness.json` and extra arguments. A resident
/// carries the same three fields.
#[derive(Deserialize, Serialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub permissions: Option<String>,
    #[serde(default)]
    pub args: Vec<String>,
}

/// Displayed icon of an engine role; its id is its name.
#[derive(Deserialize, Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Role {
    pub icon: String,
}

/// "Code" roles of the engine: the collect (`csb collect`) and the audit of the outcomes
/// (`csb outcome`). Their id is fixed; the registry chooses their icon. The roles that csb launches
/// (`pawn`, `skipper`, `review`) carry the settings of their sessions.
#[derive(Deserialize, Serialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Roles {
    #[serde(default)]
    pub collector: Option<Role>,
    #[serde(default)]
    pub auditor: Option<Role>,
    /// Local and cloud pawns. The cloud takes the model only.
    #[serde(default)]
    pub pawn: Option<Settings>,
    #[serde(default)]
    pub skipper: Option<Settings>,
    #[serde(default)]
    pub review: Option<Settings>,
}

/// Id of the pawn role.
pub const PAWN_ROLE: &str = "pawn";
/// Id of the skipper role.
pub const SKIPPER_ROLE: &str = "skipper";

/// Place of a role in `residents.json`: `roles.<role>`.
pub fn role_key(role: &str) -> String {
    format!("roles.{role}")
}

/// Id of the collector role: author of the passes and the outages of `csb collect`.
pub const COLLECTOR_ROLE: &str = "collector";
/// Id of the auditor role: author of the events, questions and passes of `csb outcome`.
pub const AUDITOR_ROLE: &str = "auditor";
/// Id of the review role: the agent of a `review-asked` wake, served by the review pawns.
pub const REVIEW_ROLE: &str = "review";
/// Ids reserved for the engine: engine roles and reserved authors. No resident uses them.
pub const RESERVED: [&str; 10] = [
    PAWN_ROLE,
    SKIPPER_ROLE,
    "admiral",
    COLLECTOR_ROLE,
    AUDITOR_ROLE,
    REVIEW_ROLE,
    "board",
    "operator",
    "cli",
    "timer",
];

/// Agent of a session that csb launches: `<launch type>-<n>` (`pawn-40`, `skipper-12`).
pub fn is_launch_agent(name: &str) -> bool {
    crate::agents::Kind::ALL.iter().any(|k| {
        name.strip_prefix(k.name())
            .and_then(|r| r.strip_prefix('-'))
            .is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
    })
}

/// The forms of `is_launch_agent`, each with an example, for a refusal message.
pub fn launch_forms() -> Vec<String> {
    let types: Vec<&str> = crate::agents::Kind::ALL.iter().map(|k| k.name()).collect();
    vec![
        format!(
            "<launch type>-<id> with a launch type of {} (pawn-40)",
            types.join(", ")
        ),
        "skipper-<epic id> (skipper-12)".to_string(),
    ]
}

/// Passes limited to one PR that a resident can carry. The review of a PR is a pawn of the
/// engine (key `review` of a repo), never a resident.
pub const PR_PASSES: [&str; 1] = ["unblock"];

/// File of the registry, relative to the root and to `local/`.
pub const FILE: &str = "residents.json";

static RESIDENTS: OnceLock<Residents> = OnceLock::new();

/// Reads a registry; `None` when the file is missing.
fn read_registry(path: &std::path::Path) -> Result<Option<Residents>> {
    let raw = match std::fs::read_to_string(path) {
        Ok(raw) => raw,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => {
            return Err(AppError::usage(format!(
                "registry of the residents unreadable: {} ({e})",
                path.display()
            )))
        }
    };
    serde_json::from_str(&raw)
        .map(Some)
        .map_err(|e| AppError::usage(format!("{} invalid: {e}", path.display())))
}

/// The file that gives the agent `who` of the merged registry (a resident id, or `roles.<role>`):
/// `local/residents.json` when the private registry carries it (it replaces the root one), else
/// `residents.json` of the root.
pub fn file_of(paths: &Paths, who: &str) -> std::path::PathBuf {
    let local = paths.local_dir().join(FILE);
    match read_registry(&local) {
        Ok(Some(r)) if r.launched().iter().any(|(w, _)| w == who) => local,
        _ => paths.root.join(FILE),
    }
}

/// Installs the registry of the process. A second call has no effect.
pub fn install(residents: Residents) {
    let _ = RESIDENTS.set(residents);
}

/// Installed registry; in the unit tests, the test registry.
pub fn get() -> &'static Residents {
    RESIDENTS.get_or_init(default_registry)
}

#[cfg(not(test))]
fn default_registry() -> Residents {
    Residents::default()
}

#[cfg(test)]
fn default_registry() -> Residents {
    Residents::fixture()
}

impl Residents {
    /// Reads `residents.json` and `local/residents.json`, merges the registries found, then
    /// checks the merge. Neither of the two: code 2.
    pub fn load(paths: &Paths) -> Result<Residents> {
        let base_path = paths.root.join(FILE);
        let local_path = paths.local_dir().join(FILE);
        let base = read_registry(&base_path)?;
        let local = read_registry(&local_path)?;
        let (residents, cited) = match (base, local) {
            (Some(b), Some(l)) => (
                b.merge(l),
                format!("{} + {}", base_path.display(), local_path.display()),
            ),
            (Some(b), None) => (b, base_path.display().to_string()),
            (None, Some(l)) => (l, local_path.display().to_string()),
            (None, None) => {
                return Err(AppError::usage(format!(
                    "registry of the residents not found: neither {} nor {}",
                    base_path.display(),
                    local_path.display()
                )))
            }
        };
        residents
            .check()
            .map_err(|e| AppError::usage(format!("{cited}: {}", e.message)))?;
        Ok(residents)
    }

    /// Merge of the private registry: a resident with the same `id` replaces the root one in place,
    /// a new resident follows the root ones; a private role (as a whole) and a private contract
    /// replace the root ones.
    pub fn merge(mut self, local: Residents) -> Residents {
        for a in local.residents {
            match self.residents.iter_mut().find(|b| b.id == a.id) {
                Some(b) => *b = a,
                None => self.residents.push(a),
            }
        }
        let (base, own) = (self.roles, local.roles);
        self.roles = Roles {
            collector: own.collector.or(base.collector),
            auditor: own.auditor.or(base.auditor),
            pawn: own.pawn.or(base.pawn),
            skipper: own.skipper.or(base.skipper),
            review: own.review.or(base.review),
        };
        if local.contract.is_some() {
            self.contract = local.contract;
        }
        self
    }

    /// Refuses an empty, malformed or duplicate id, an id reserved for the engine, an unknown pass.
    pub fn check(&self) -> Result<()> {
        for (i, a) in self.residents.iter().enumerate() {
            crate::db::check_agent(&a.id)?;
            if RESERVED.contains(&a.id.as_str()) {
                return Err(AppError::usage(format!(
                    "id reserved for the engine: {}",
                    a.id
                )));
            }
            if self.residents[..i].iter().any(|b| b.id == a.id) {
                return Err(AppError::usage(format!("duplicate id: {}", a.id)));
            }
            if a.icon.trim().is_empty() {
                return Err(AppError::usage(format!("{}: icon required", a.id)));
            }
            if let Some(t) = &a.routine {
                crate::db::check_agent(t)?;
            }
            if let Some(k) = &a.skill {
                crate::db::check_agent(k)
                    .map_err(|e| AppError::usage(format!("{}: skill {}", a.id, e.message)))?;
            }
            if a.wake_on.iter().any(|k| k == crate::wakes::SCHEDULED) {
                return Err(AppError::usage(format!(
                    "{}: wake_on: '{}' is not a subscription: a schedule names its agent (csb \
                     schedule add --resident {})",
                    a.id,
                    crate::wakes::SCHEDULED,
                    a.id
                )));
            }
            if let Some(k) = a
                .wake_on
                .iter()
                .find(|k| !crate::wakes::KINDS.contains(&k.as_str()))
            {
                return Err(AppError::usage(format!(
                    "{}: wake_on: unknown event kind '{k}'; event kinds: {}",
                    a.id,
                    crate::wakes::KINDS.join(", ")
                )));
            }
            if let Some(p) = &a.pr_pass {
                if p == "review" {
                    return Err(AppError::usage(format!(
                        "{}: pr_pass review is removed: the review of a PR is a pawn of the \
                         engine, set by the key review of a repo in config.json (pr_pass: {})",
                        a.id,
                        PR_PASSES.join(", ")
                    )));
                }
                if !PR_PASSES.contains(&p.as_str()) {
                    return Err(AppError::usage(format!(
                        "{}: pr_pass {} only (got '{p}')",
                        a.id,
                        PR_PASSES.join(", ")
                    )));
                }
                if self.residents[..i]
                    .iter()
                    .any(|b| b.pr_pass.as_deref() == Some(p))
                {
                    return Err(AppError::usage(format!("duplicate pr_pass {p}")));
                }
            }
        }
        for (id, r) in [
            (COLLECTOR_ROLE, &self.roles.collector),
            (AUDITOR_ROLE, &self.roles.auditor),
        ] {
            if r.as_ref().is_some_and(|r| r.icon.trim().is_empty()) {
                return Err(AppError::usage(format!("roles.{id}: icon required")));
            }
        }
        Ok(())
    }

    /// Icon of each engine role, with the neutral default of a missing role.
    pub fn roles(&self) -> std::collections::BTreeMap<&'static str, Role> {
        let or =
            |r: &Option<Role>, icon: &str| r.clone().unwrap_or_else(|| Role { icon: icon.into() });
        [
            (COLLECTOR_ROLE, or(&self.roles.collector, "🤖")),
            (AUDITOR_ROLE, or(&self.roles.auditor, "🔎")),
        ]
        .into_iter()
        .collect()
    }

    /// Settings of the role `pawn`, `skipper` or `review`; a missing role takes the defaults.
    pub fn role_settings(&self, role: &str) -> Settings {
        let r = match role {
            PAWN_ROLE => &self.roles.pawn,
            SKIPPER_ROLE => &self.roles.skipper,
            REVIEW_ROLE => &self.roles.review,
            _ => &None,
        };
        r.clone().unwrap_or_default()
    }

    /// The agents that the registry declares and csb launches, each with its settings: the
    /// residents by id, then the declared roles by `roles.<role>`.
    pub fn launched(&self) -> Vec<(String, Settings)> {
        let residents = self.residents.iter().map(|r| (r.id.clone(), r.settings()));
        let roles = [
            (PAWN_ROLE, &self.roles.pawn),
            (SKIPPER_ROLE, &self.roles.skipper),
            (REVIEW_ROLE, &self.roles.review),
        ];
        let roles = roles
            .into_iter()
            .filter_map(|(id, r)| Some((role_key(id), r.clone()?)));
        residents.chain(roles).collect()
    }

    pub fn resident(&self, id: &str) -> Option<&Resident> {
        self.residents.iter().find(|a| a.id == id)
    }

    /// Ids of the residents that note a signal.
    pub fn noters(&self) -> Vec<&str> {
        self.ids(|a| a.notes_signals)
    }

    /// Ids of the residents that can be the agent of a task.
    pub fn task_agents(&self) -> Vec<&str> {
        self.ids(|a| a.creates_tasks)
    }

    pub fn is_noter(&self, id: &str) -> bool {
        self.resident(id).is_some_and(|a| a.notes_signals)
    }

    pub fn is_arbiter(&self, id: &str) -> bool {
        self.resident(id).is_some_and(|a| a.arbiter)
    }

    /// The first arbiter of the registry, in its order: the agent of a task that the operator creates.
    pub fn first_arbiter(&self) -> Option<&str> {
        self.residents
            .iter()
            .find(|a| a.arbiter)
            .map(|a| a.id.as_str())
    }

    /// Resident whose id or routine is `name`: the agent of its wakes is its id.
    pub fn by_agent(&self, name: &str) -> Option<&Resident> {
        self.residents
            .iter()
            .find(|a| a.id == name || a.routine_name() == name)
    }

    /// Resident that carries the pass limited to one PR `pass` (`unblock`, `review`).
    pub fn pr_pass(&self, pass: &str) -> Option<&Resident> {
        self.residents
            .iter()
            .find(|a| a.pr_pass.as_deref() == Some(pass))
    }

    /// Routines of the residents, in the order of the registry.
    pub fn routines(&self) -> Vec<&str> {
        self.residents.iter().map(Resident::routine_name).collect()
    }

    /// Ids and routines of the residents, once each: the agents of their passes.
    pub fn pass_agents(&self) -> Vec<&str> {
        let mut out: Vec<&str> = Vec::new();
        for a in &self.residents {
            for name in [a.id.as_str(), a.routine_name()] {
                if !out.contains(&name) {
                    out.push(name);
                }
            }
        }
        out
    }

    /// True when `name` can sign a write: a name of the engine, a resident id or routine, a name
    /// of the config key `authors`, or the agent of a launch (`pawn-40`, `skipper-12`).
    pub fn author_ok(&self, name: &str, authors: &[String]) -> bool {
        RESERVED.contains(&name)
            || is_launch_agent(name)
            || self.pass_agents().contains(&name)
            || authors.iter().any(|a| a == name)
    }

    /// The valid authors of a refusal: the forms of a launch with an example, the names of the
    /// engine, the residents and their routines, then `authors`.
    pub fn author_forms(&self, authors: &[String]) -> Vec<String> {
        let mut out = launch_forms();
        out.extend(RESERVED.iter().map(|n| n.to_string()));
        out.extend(self.pass_agents().into_iter().map(String::from));
        out.extend(authors.iter().cloned());
        out
    }

    fn ids(&self, keep: impl Fn(&Resident) -> bool) -> Vec<&str> {
        self.residents
            .iter()
            .filter(|a| keep(a))
            .map(|a| a.id.as_str())
            .collect()
    }

    /// Registry of the unit tests: neutral ids, the same rights as the real registry.
    #[cfg(test)]
    pub fn fixture() -> Residents {
        let resident = |id: &str, routine: &str, signals: bool, pr: Option<&str>| Resident {
            id: id.into(),
            icon: "🧪".into(),
            skill: None,
            routine: Some(routine.into()),
            notes_signals: signals,
            creates_tasks: true,
            arbiter: false,
            launchable: false,
            epics_need_operator: false,
            pr_pass: pr.map(String::from),
            wake_on: Vec::new(),
            wake_epics: false,
            wake_after_checks: false,
            model: None,
            permissions: None,
            args: Vec::new(),
        };
        let mut captain = resident("captain", "captain-test", false, None);
        captain.arbiter = true;
        captain.launchable = true;
        let mut cartographer = resident("cartographer", "cartographer-test", false, None);
        cartographer.launchable = true;
        Residents {
            residents: vec![
                captain,
                cartographer,
                resident("sentinel", "routine-sentinel", true, None),
                resident("listener", "routine-listener", true, None),
                resident("unblocker", "routine-unblocker", true, Some("unblock")),
                resident("sweeper", "routine-sweeper", true, None),
                resident("tracker", "routine-tracker", true, None),
                resident("reviewer", "routine-reviewer", true, None),
            ],
            roles: Roles::default(),
            contract: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(raw: &str) -> Result<Residents> {
        let t: Residents = serde_json::from_str(raw).map_err(|e| AppError::usage(e.to_string()))?;
        t.check()?;
        Ok(t)
    }

    #[test]
    fn rights_come_from_flags() {
        let t = Residents::fixture();
        assert!(t.is_noter("sentinel"));
        assert!(!t.is_noter("captain"));
        assert!(t.is_arbiter("captain"));
        assert!(!t.is_arbiter("sentinel"));
        assert_eq!(t.pr_pass("unblock").unwrap().id, "unblocker");
        assert!(t.pr_pass("review").is_none());
        assert!(t.task_agents().contains(&"captain"));
        assert_eq!(t.noters().len(), 6);
        assert_eq!(t.routines()[0], "captain-test");
    }

    #[test]
    fn check_refuses_bad_registries() {
        let ok = r#"{"residents": [{"id": "a", "icon": "x"}]}"#;
        assert!(parse(ok).is_ok());
        for bad in [
            r#"{"residents": [{"id": "a", "icon": "x"}, {"id": "a", "icon": "y"}]}"#,
            r#"{"residents": [], "roles": {"collector": {"icon": ""}}}"#,
            r#"{"residents": [], "roles": {"other": {"icon": "x"}}}"#,
            r#"{"residents": [], "roles": {"auditor": {"name": "A", "icon": "x"}}}"#,
            r#"{"residents": [{"id": "A b", "icon": "x"}]}"#,
            r#"{"residents": [{"id": "a", "icon": ""}]}"#,
            r#"{"residents": [{"id": "a", "icon": "x", "pr_pass": "merge"}]}"#,
            r#"{"residents": [{"id": "a", "icon": "x", "pr_pass": "unblock"},
                              {"id": "b", "icon": "y", "pr_pass": "unblock"}]}"#,
            r#"{"residents": [{"id": "a", "icon": "x", "unknown": true}]}"#,
            r#"{"agents": [{"id": "a", "icon": "x"}]}"#,
        ] {
            assert_eq!(parse(bad).unwrap_err().code, 2, "{bad}");
        }
    }

    /// Spec `team`, "Right without effect": the key still loads, and nothing reads it.
    #[test]
    fn the_old_right_of_the_epics_still_loads() {
        let raw = r#"{"residents": [{"id": "scout", "icon": "x", "epics_need_operator": true}]}"#;
        let t = parse(raw).unwrap();
        assert!(t.resident("scout").unwrap().epics_need_operator);
        let base: Residents = serde_json::from_str(include_str!("../residents.json")).unwrap();
        assert!(base.residents.iter().all(|a| !a.epics_need_operator));
    }

    #[test]
    fn reserved_ids_are_refused() {
        for id in RESERVED {
            let raw = format!(r#"{{"residents": [{{"id": "{id}", "icon": "x"}}]}}"#);
            let err = parse(&raw).unwrap_err();
            assert_eq!(err.code, 2, "{id}");
            assert!(
                err.message.contains("reserved for the engine"),
                "{}",
                err.message
            );
        }
    }

    #[test]
    fn a_name_field_is_refused() {
        let raw = r#"{"residents": [{"id": "reviewer", "name": "Reviewer", "icon": "x"}]}"#;
        let err = serde_json::from_str::<Residents>(raw).unwrap_err();
        assert!(err.to_string().contains("`name`"), "{err}");
    }

    #[test]
    fn fixture_registry_is_valid() {
        let raw = include_str!("../tests/fixtures/residents.json");
        let t = parse(raw).unwrap();
        assert!(!t.noters().is_empty());
        assert!(t.residents.iter().any(|a| a.arbiter && a.launchable));
        assert!(t.pr_pass("unblock").is_some() && t.pr_pass("review").is_none());
        assert!(t.roles.collector.is_some() && t.roles.auditor.is_some());
        assert!(t
            .residents
            .iter()
            .any(|a| a.creates_tasks && a.launchable && !a.notes_signals && !a.arbiter));
        assert!(t.residents.iter().all(|a| !a.epics_need_operator));
    }

    fn resident(id: &str, icon: &str) -> Resident {
        Resident {
            id: id.into(),
            icon: icon.into(),
            skill: None,
            routine: None,
            notes_signals: false,
            creates_tasks: false,
            arbiter: false,
            launchable: false,
            epics_need_operator: false,
            pr_pass: None,
            wake_on: Vec::new(),
            wake_epics: false,
            wake_after_checks: false,
            model: None,
            permissions: None,
            args: Vec::new(),
        }
    }

    fn registry(residents: Vec<Resident>) -> Residents {
        Residents {
            residents,
            ..Residents::default()
        }
    }

    #[test]
    fn merge_replaces_in_place_and_appends() {
        let base = registry(vec![resident("a", "A"), resident("b", "B")]);
        let mut local = registry(vec![resident("c", "C"), resident("a", "Private")]);
        local.contract = Some("contract".into());
        local.roles.auditor = Some(Role { icon: "v".into() });
        let mut base = base;
        base.roles.collector = Some(Role { icon: "k".into() });
        let m = base.merge(local);
        let ids: Vec<(&str, &str)> = m
            .residents
            .iter()
            .map(|a| (a.id.as_str(), a.icon.as_str()))
            .collect();
        assert_eq!(ids, [("a", "Private"), ("b", "B"), ("c", "C")]);
        assert_eq!(m.contract.as_deref(), Some("contract"));
        assert_eq!(m.roles.collector.unwrap().icon, "k", "root role kept");
        assert_eq!(m.roles.auditor.unwrap().icon, "v", "private role");
        let kept = registry(vec![]).merge(registry(vec![]));
        assert_eq!(kept.contract, None);
    }

    /// Spec `team`, "Settings of an agent": a resident and the three launched roles carry them; a
    /// private role replaces the base one as a whole.
    #[test]
    fn settings_of_residents_and_roles() {
        let base = parse(
            r#"{"residents": [{"id": "a", "icon": "x", "model": "strong", "args": ["--add-dir", "/d"]}],
                "roles": {"skipper": {"permissions": "wide", "args": ["-x"]},
                          "review": {"permissions": "read-only"}}}"#,
        )
        .unwrap();
        let local = parse(
            r#"{"residents": [], "roles": {"skipper": {"model": "light"}, "pawn": {"model": "b"}}}"#,
        )
        .unwrap();
        let m = base.merge(local);
        let settings = |model: Option<&str>, permissions: Option<&str>, args: &[&str]| Settings {
            model: model.map(String::from),
            permissions: permissions.map(String::from),
            args: args.iter().map(|a| a.to_string()).collect(),
        };
        assert_eq!(
            m.launched(),
            [
                (
                    "a".into(),
                    settings(Some("strong"), None, &["--add-dir", "/d"])
                ),
                ("roles.pawn".into(), settings(Some("b"), None, &[])),
                ("roles.skipper".into(), settings(Some("light"), None, &[])),
                (
                    "roles.review".into(),
                    settings(None, Some("read-only"), &[])
                ),
            ]
        );
        assert_eq!(
            Residents::default().role_settings(PAWN_ROLE),
            Settings::default()
        );
        for bad in [
            r#"{"residents": [], "roles": {"pawn": {"icon": "x"}}}"#,
            r#"{"residents": [], "roles": {"auditor": {"icon": "x", "model": "a"}}}"#,
            r#"{"residents": [{"id": "a", "icon": "x", "args": "--add-dir /d"}]}"#,
        ] {
            assert_eq!(parse(bad).unwrap_err().code, 2, "{bad}");
        }
    }

    #[test]
    fn merged_registry_is_checked() {
        // Spec `team`, "Two identical passes after the merge".
        let mut a = resident("a", "A");
        a.pr_pass = Some("unblock".into());
        let mut b = resident("b", "B");
        b.pr_pass = Some("unblock".into());
        let err = registry(vec![a])
            .merge(registry(vec![b]))
            .check()
            .unwrap_err();
        assert!(
            err.message.contains("duplicate pr_pass unblock"),
            "{}",
            err.message
        );
    }

    /// Spec `team`, "Review pass of a former registry": code 2, the file, the resident, and the
    /// review is a pawn of the engine.
    #[test]
    fn a_review_pass_is_refused() {
        let dir = std::env::temp_dir().join(format!("csb-review-pass-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("local")).unwrap();
        std::fs::write(
            dir.join(FILE),
            r#"{"residents": [{"id": "captain", "icon": "x"}]}"#,
        )
        .unwrap();
        std::fs::write(
            dir.join("local").join(FILE),
            r#"{"residents": [{"id": "reviewer", "icon": "y", "pr_pass": "review"}]}"#,
        )
        .unwrap();
        let err = Residents::load(&Paths::new(Some(dir.clone()))).unwrap_err();
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(err.code, 2);
        for cited in [
            "local/residents.json",
            "reviewer",
            "pawn of the engine",
            "key review",
        ] {
            assert!(err.message.contains(cited), "{cited}: {}", err.message);
        }
    }

    #[test]
    fn skill_and_routine_default_to_the_id() {
        let t = parse(
            r#"{"residents": [
                {"id": "a", "icon": "x"},
                {"id": "b", "icon": "y", "skill": "pr-driver", "routine": "nightly-b"},
                {"id": "c", "icon": "z", "skill": "pr-driver"}
            ]}"#,
        )
        .unwrap();
        let a = t.resident("a").unwrap();
        assert_eq!((a.skill_name(), a.routine_name()), ("a", "a"));
        let b = t.resident("b").unwrap();
        assert_eq!(
            (b.skill_name(), b.routine_name()),
            ("pr-driver", "nightly-b")
        );
        assert_eq!(t.resident("c").unwrap().skill_name(), "pr-driver");
        assert_eq!(t.routines(), ["a", "nightly-b", "c"]);
        let bad = r#"{"residents": [{"id": "a", "icon": "x", "skill": "../x"}]}"#;
        assert_eq!(parse(bad).unwrap_err().code, 2);
    }

    #[test]
    fn contract_is_optional() {
        assert!(parse(r#"{"residents": [], "contract": "contract"}"#).is_ok());
        assert_eq!(parse(r#"{"residents": []}"#).unwrap().contract, None);
    }

    #[test]
    fn load_reads_base_local_or_both() {
        let dir = std::env::temp_dir().join(format!("csb-residents-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("local")).unwrap();
        std::fs::create_dir_all(dir.join("teams/x")).unwrap();
        let p = Paths::new(Some(dir.clone()));
        let err = Residents::load(&p).unwrap_err();
        assert_eq!(err.code, 2);
        assert!(err.message.contains("/residents.json"), "{}", err.message);
        assert!(
            err.message.contains("local/residents.json"),
            "{}",
            err.message
        );
        let reg = |id: &str| format!(r#"{{"residents": [{{"id": "{id}", "icon": "x"}}]}}"#);
        std::fs::write(dir.join("teams/x/residents.json"), reg("elsewhere")).unwrap();
        assert_eq!(
            Residents::load(&p).unwrap_err().code,
            2,
            "teams/ is not read"
        );
        std::fs::write(dir.join("local/residents.json"), reg("private")).unwrap();
        assert_eq!(
            Residents::load(&p).unwrap().residents[0].id,
            "private",
            "private only"
        );
        std::fs::write(dir.join("residents.json"), reg("root")).unwrap();
        let ids: Vec<String> = Residents::load(&p)
            .unwrap()
            .residents
            .into_iter()
            .map(|a| a.id)
            .collect();
        assert_eq!(ids, ["root", "private"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn authors_of_the_engine_the_registry_and_the_config() {
        let t = Residents::fixture();
        let authors = vec!["release-script".to_string()];
        for ok in [
            "skipper-12",
            "pawn-40",
            "board",
            "sentinel",
            "routine-sentinel",
            "release-script",
        ] {
            assert!(t.author_ok(ok, &authors), "{ok}");
        }
        for bad in ["lookut", "skipper-", "pawn-x", "release-script2"] {
            assert!(!t.author_ok(bad, &authors), "{bad}");
        }
        assert!(t.pass_agents().contains(&"captain-test"));
        let forms = t.author_forms(&authors).join(", ");
        for word in ["pawn-40", "skipper-12", "sentinel", "release-script"] {
            assert!(forms.contains(word), "{forms}");
        }
    }

    /// Spec `team`, "Wake subscription of a resident"; spec `wake-events`, "Unknown kind in the
    /// registry".
    #[test]
    fn wake_subscription_is_checked() {
        let t = parse(
            r#"{"residents": [{"id": "scout", "icon": "x", "wake_on": ["pr-merged"]},
                              {"id": "b", "icon": "y", "wake_on": ["task-proposed"], "wake_epics": true}]}"#,
        )
        .unwrap();
        assert_eq!(t.residents[0].wake_on, ["pr-merged"]);
        assert!(!t.residents[0].wake_epics, "false by default");
        assert!(t.residents[1].wake_epics);
        for raw in [
            r#"{"residents": [{"id": "a", "icon": "x", "wake_on": ["deploy"]}]}"#,
            r#"{"residents": [{"id": "a", "icon": "x", "wake_on": ["pr-merged", "deploy"]}]}"#,
        ] {
            let err = parse(raw).unwrap_err();
            assert_eq!(err.code, 2);
            assert!(err.message.contains("'deploy'"), "{}", err.message);
            for kind in crate::wakes::KINDS {
                assert!(err.message.contains(kind), "{}", err.message);
            }
        }
        // Spec `wake-events`, "Former kind of the health score".
        let err = parse(r#"{"residents": [{"id": "a", "icon": "x", "wake_on": ["health"]}]}"#)
            .unwrap_err();
        assert_eq!(err.code, 2);
        assert!(
            err.message.contains("'health'") && err.message.contains("pr-verdict"),
            "{}",
            err.message
        );
        for raw in [
            r#"{"residents": [{"id": "a", "icon": "x", "wake_on": "pr-merged"}]}"#,
            r#"{"residents": [{"id": "a", "icon": "x", "wake_epics": "yes"}]}"#,
        ] {
            assert!(parse(raw).is_err(), "{raw}");
        }
        let base = parse(include_str!("../residents.json")).unwrap();
        assert!(
            base.residents.iter().all(|r| r.wake_on.is_empty()),
            "base registry: no subscription"
        );
    }

    #[test]
    fn unknown_wake_kind_cites_the_file() {
        let dir = std::env::temp_dir().join(format!("csb-wake-on-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("local")).unwrap();
        std::fs::write(
            dir.join("local/residents.json"),
            r#"{"residents": [{"id": "scout", "icon": "x", "wake_on": ["deploy"]}]}"#,
        )
        .unwrap();
        let err = Residents::load(&Paths::new(Some(dir.clone()))).unwrap_err();
        assert_eq!(err.code, 2);
        assert!(
            err.message.contains("local/residents.json"),
            "{}",
            err.message
        );
        assert!(err.message.contains("deploy") && err.message.contains("pr-merged"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Spec `team`, "Wait flag of another type", and a private resident that carries the flag.
    #[test]
    fn wake_after_checks_is_a_boolean_of_the_registry() {
        let dir = std::env::temp_dir().join(format!("csb-wait-flag-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("local")).unwrap();
        let local = dir.join("local/residents.json");
        std::fs::write(
            &local,
            r#"{"residents": [{"id": "scout", "icon": "x", "wake_on": ["pr-commented"],
                               "wake_after_checks": "yes"}]}"#,
        )
        .unwrap();
        let err = Residents::load(&Paths::new(Some(dir.clone()))).unwrap_err();
        assert_eq!(err.code, 2);
        assert!(
            err.message.contains("local/residents.json"),
            "{}",
            err.message
        );
        std::fs::write(
            &local,
            r#"{"residents": [{"id": "scout", "icon": "x", "wake_on": ["pr-commented"],
                               "wake_after_checks": true}, {"id": "b", "icon": "y"}]}"#,
        )
        .unwrap();
        let t = Residents::load(&Paths::new(Some(dir.clone()))).unwrap();
        assert!(t.resident("scout").unwrap().wake_after_checks);
        assert!(
            !t.resident("b").unwrap().wake_after_checks,
            "false by default"
        );
        let base = parse(include_str!("../residents.json")).unwrap();
        assert!(base.residents.iter().all(|r| !r.wake_after_checks));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn roles_have_neutral_defaults() {
        let t = parse(r#"{"residents": [], "roles": {"auditor": {"icon": "v"}}}"#).unwrap();
        let r = t.roles();
        assert_eq!(r["collector"].icon, "🤖");
        assert_eq!(r["auditor"].icon, "v");
    }
}
