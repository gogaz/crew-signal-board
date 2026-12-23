//! Repo registry: where the pawn of a task works, and in what role.
//!
//! Read from `config.json` (key `repos`). A repo is "home" (the operator's scope) or
//! "guest" (out of bounds: the operator does not maintain it and only does there what they
//! ask). The default repo is the one whose path is `default_repo_dir`; a task without a repo (empty
//! `repo` column) works there. Without a `repos` key, the registry has only the implicit repo `main`, built
//! on `default_repo_dir`: its GitHub slug and its base branch are read from the git clone, on first request.
//!
//! `main` reads the registry once and installs it; `db`, `agents`, `admiral`, `text` and `server`
//! read it through `get`.

use crate::config::{expand_home, Paths};
use crate::{AppError, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::OnceLock;

/// Status of a repo in the operator's scope.
pub const HOME: &str = "home";
/// Status of an out-of-bounds repo: only a task the operator asked for works there.
pub const GUEST: &str = "guest";
const STATUSES: [&str; 2] = [HOME, GUEST];

/// A repo of the registry.
#[derive(Deserialize, Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Repo {
    /// Local clone: working folder of the pawn (`~/` allowed).
    pub path: String,
    /// `<organization>/<repo>` on GitHub. Read by `github()`.
    github: String,
    /// `home` or `guest`.
    pub status: String,
    /// Base branch of the PRs. Read by `base()`.
    base: String,
    /// Convention files to read before any change, relative to the repo.
    #[serde(default)]
    pub conventions: Vec<String>,
    /// Review profile: the PRs of this repo get a review pawn. Absent: no review.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review: Option<ReviewProfile>,
    /// Implicit repo: `github` and `base` come from the git clone of `path`.
    #[serde(skip)]
    from_git: bool,
    /// Values read from git, only once.
    #[serde(skip)]
    git: OnceLock<GitRemote>,
}

/// Review profile of a repo: the template `prompts/<template>.md` (replaceable in `local/prompts/`).
/// The model and the permissions of the review pawns are those of the role `review`.
#[derive(Deserialize, Serialize, Clone, Debug, PartialEq, Eq, Default)]
#[serde(deny_unknown_fields)]
pub struct ReviewProfile {
    #[serde(default)]
    pub template: String,
    /// Former field, refused with what to do.
    #[serde(default, skip_serializing)]
    harness: Option<serde_json::Value>,
}

/// A name of a template, of a model or of permissions: lowercase letters, digits and `-`.
pub fn valid_name(s: &str) -> bool {
    !s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// GitHub slug and base branch read from a clone; empty when the read fails.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct GitRemote {
    github: String,
    base: String,
}

impl Repo {
    fn remote(&self) -> Option<&GitRemote> {
        self.from_git
            .then(|| self.git.get_or_init(|| read_git(&self.path)))
    }

    /// `<organization>/<repo>`; empty for an implicit repo whose remote cannot be read.
    pub fn github(&self) -> &str {
        self.remote().map_or(&self.github, |g| &g.github)
    }

    /// Base branch; empty for an implicit repo without `origin/HEAD`.
    pub fn base(&self) -> &str {
        self.remote().map_or(&self.base, |g| &g.base)
    }

    /// GitHub slug, or code 2 that asks for the `repos` key.
    pub fn need_github(&self) -> Result<&str> {
        let github = self.github();
        if github.is_empty() {
            return Err(AppError::usage(format!(
                "repo {}: unknown GitHub slug. This folder is not a git clone, or its remote \
                 origin is not on GitHub. Declare this repo in the `repos` key of config.json.",
                self.path
            )));
        }
        Ok(github)
    }

    /// Base branch, or code 2 that asks for the `repos` key.
    pub fn need_base(&self) -> Result<&str> {
        let base = self.base();
        if base.is_empty() {
            return Err(AppError::usage(format!(
                "repo {}: unknown base branch, origin/HEAD is missing. Run \
                 `git remote set-head origin --auto` in this clone, or declare this repo in the \
                 `repos` key of config.json.",
                self.path
            )));
        }
        Ok(base)
    }

    pub fn is_guest(&self) -> bool {
        self.status == GUEST
    }

    /// Conventions as prompt text: "`CLAUDE.md`, `.cursor/rules`".
    pub fn conventions_text(&self) -> String {
        if self.conventions.is_empty() {
            return "the repo `README`".into();
        }
        self.conventions
            .iter()
            .map(|c| format!("`{c}`"))
            .collect::<Vec<_>>()
            .join(", ")
    }
}

/// The registry: repos by key, and the key of the default repo.
#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
pub struct Registry {
    pub default: String,
    pub repos: BTreeMap<String, Repo>,
}

static REGISTRY: OnceLock<Registry> = OnceLock::new();

/// Installs the registry of the process. A second call has no effect.
pub fn install(r: Registry) {
    let _ = REGISTRY.set(r);
}

/// Installed registry; without installation, only the default repo. In the unit tests, the
/// repo `app` (`acme/app`).
pub fn get() -> &'static Registry {
    REGISTRY.get_or_init(default_registry)
}

#[cfg(not(test))]
fn default_registry() -> Registry {
    Registry::implicit("")
}

#[cfg(test)]
fn default_registry() -> Registry {
    let repo = Repo {
        path: String::new(),
        github: "acme/app".into(),
        status: HOME.into(),
        base: "main".into(),
        conventions: vec![],
        review: None,
        from_git: false,
        git: OnceLock::new(),
    };
    Registry {
        default: "app".into(),
        repos: [("app".to_string(), repo)].into_iter().collect(),
    }
}

/// PR key of `url` in the installed registry (`Registry::pr_key`).
pub fn pr_key(url: &str) -> Option<String> {
    get().pr_key(url)
}

/// Key of the implicit repo, when `config.json` has no `repos` key.
pub const IMPLICIT: &str = "main";

impl Registry {
    /// A single home repo, at the path `default_repo_dir`, without conventions. Its slug and base are read
    /// from git on first request: nothing runs here.
    pub fn implicit(default_dir: &str) -> Registry {
        let repo = Repo {
            path: default_dir.into(),
            github: String::new(),
            status: HOME.into(),
            base: String::new(),
            conventions: vec![],
            review: None,
            from_git: true,
            git: OnceLock::new(),
        };
        Registry {
            default: IMPLICIT.into(),
            repos: [(IMPLICIT.to_string(), repo)].into_iter().collect(),
        }
    }

    /// Builds the registry from `default_repo_dir` and the `repos` key: the default repo is the one whose
    /// path is `default_repo_dir`, and it is home.
    pub fn build(default_dir: &str, repos: Option<BTreeMap<String, Repo>>) -> Result<Registry> {
        let Some(repos) = repos else {
            return Ok(Registry::implicit(default_dir));
        };
        for (key, r) in &repos {
            check_key(key)?;
            let bad = |what: &str| AppError::usage(format!("config.json, repos.{key}: {what}"));
            if r.path.trim().is_empty() || r.base.trim().is_empty() {
                return Err(bad("path and base required"));
            }
            if !STATUSES.contains(&r.status.as_str()) {
                return Err(bad(&format!(
                    "status {HOME} or {GUEST} (got '{}')",
                    r.status
                )));
            }
            if !valid_slug(&r.github) {
                return Err(bad("github in the form <organization>/<repo>"));
            }
            if let Some(p) = &r.review {
                if p.harness.is_some() {
                    return Err(bad(
                        "remove review.harness: the role review of residents.json names the model \
                         and the permissions of the review pawns",
                    ));
                }
                if !valid_name(&p.template) {
                    return Err(bad(&format!(
                        "review.template required, a name of lowercase letters, digits and - \
                         (got '{}'), such as {{\"template\": \"review\"}}",
                        p.template
                    )));
                }
            }
        }
        let want = expand_home(default_dir);
        let default = repos
            .iter()
            .find(|(_, r)| expand_home(&r.path) == want)
            .map(|(k, _)| k.clone())
            .ok_or_else(|| {
                AppError::usage(format!(
                    "config.json, repos: no repo has the path of default_repo_dir ({default_dir}); that is the default repo"
                ))
            })?;
        if repos[&default].is_guest() {
            return Err(AppError::usage(format!(
                "config.json, repos.{default}: the default repo (default_repo_dir) is {HOME}, never {GUEST}"
            )));
        }
        Ok(Registry { default, repos })
    }

    /// Reads only `default_repo_dir` and `repos` of `config.json`; without a file, the implicit repo.
    pub fn load(paths: &Paths) -> Result<Registry> {
        #[derive(Deserialize)]
        struct Only {
            #[serde(default)]
            default_repo_dir: String,
            #[serde(default)]
            repos: Option<BTreeMap<String, Repo>>,
        }
        let path = paths.config();
        match std::fs::read_to_string(&path) {
            Ok(raw) => {
                crate::config::check_keys(&raw, &path)?;
                let o: Only = serde_json::from_str(&raw)
                    .map_err(|e| AppError::usage(format!("invalid {}: {e}", path.display())))?;
                Registry::build(&o.default_repo_dir, o.repos)
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Registry::implicit("")),
            Err(e) => Err(AppError::usage(format!(
                "cannot read {}: {e}",
                path.display()
            ))),
        }
    }

    /// Repo of a task: its key (empty: the default) and the repo. Code 2 for an unknown key.
    pub fn resolve(&self, key: &str) -> Result<(&str, &Repo)> {
        let key = if key.is_empty() { &self.default } else { key };
        self.repos
            .get_key_value(key)
            .map(|(k, r)| (k.as_str(), r))
            .ok_or_else(|| {
                AppError::usage(format!(
                    "unknown repo: {key} (registry: {})",
                    self.repos.keys().cloned().collect::<Vec<_>>().join(", ")
                ))
            })
    }

    /// Value to write in the `repo` column: empty for the default repo.
    pub fn normalize<'a>(&self, key: &'a str) -> &'a str {
        if key == self.default {
            ""
        } else {
            key
        }
    }

    /// One line per repo, for the skipper template (`{repos}`): key, status, slug, path,
    /// base and conventions.
    pub fn prompt_lines(&self) -> String {
        self.repos
            .iter()
            .map(|(k, r)| {
                let status = match (k == &self.default, r.is_guest()) {
                    (true, _) => "default, home",
                    (false, true) => "guest 🧳",
                    (false, false) => "home",
                };
                format!(
                    "- `{k}` ({status}): `{}`, `{}`, base `{}`, conventions {}.",
                    r.github(),
                    expand_home(&r.path).display(),
                    r.base(),
                    r.conventions_text()
                )
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// Repo of a GitHub PR URL (`https://github.com/<o>/<r>/pull/<n>`), found by its slug,
    /// case-insensitive. `None` outside the registry or for a URL that is not a PR.
    pub fn for_pr_url(&self, url: &str) -> Option<(&str, &Repo)> {
        let rest = url.trim().strip_prefix("https://github.com/")?;
        let parts: Vec<&str> = rest.split('/').collect();
        if parts.len() < 4 || parts[2] != "pull" {
            return None;
        }
        let slug = format!("{}/{}", parts[0], parts[1]);
        self.repos
            .iter()
            .find(|(_, r)| r.github().eq_ignore_ascii_case(&slug))
            .map(|(k, r)| (k.as_str(), r))
    }

    /// PR key of a PR URL of a registry repo: `https://github.com/<slug of the registry>/pull/<n>`,
    /// whatever the case of the slug and the tail after the number. `None` outside the
    /// registry, for an issue, or without digits after `pull/`.
    pub fn pr_key(&self, url: &str) -> Option<String> {
        let (_, repo) = self.for_pr_url(url)?;
        let rest = url.trim().strip_prefix("https://github.com/")?;
        let number = rest.split('/').nth(3)?;
        let digits: String = number.chars().take_while(char::is_ascii_digit).collect();
        let tail = &number[digits.len()..];
        if digits.is_empty() || !(tail.is_empty() || tail.starts_with('#') || tail.starts_with('?'))
        {
            return None;
        }
        Some(format!(
            "https://github.com/{}/pull/{digits}",
            repo.github()
        ))
    }

    /// Label of a task outside the default repo, for `csb list` and `csb show`: "🧳 guest ·
    /// <slug>" for a guest repo, "📦 <slug>" for a home repo. `None` for the default repo; a
    /// key unknown to the registry stays visible.
    pub fn label(&self, key: &str) -> Option<String> {
        if key.is_empty() || key == self.default {
            return None;
        }
        Some(match self.repos.get(key) {
            Some(r) if r.is_guest() => format!("🧳 guest · {}", r.github()),
            Some(r) => format!("📦 {}", r.github()),
            None => format!("❔ unknown repo · {key}"),
        })
    }
}

/// `<organization>/<repo>`: two non-empty parts, in letters, digits, `.`, `_` and `-`.
fn valid_slug(s: &str) -> bool {
    let parts: Vec<&str> = s.split('/').collect();
    parts.len() == 2
        && parts.iter().all(|p| {
            !p.is_empty()
                && p.chars()
                    .all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
        })
}

/// Slug of a GitHub remote URL: `git@github.com:<o>/<r>(.git)` or
/// `https://github.com/<o>/<r>(.git)`. `None` for another host.
fn github_slug(url: &str) -> Option<String> {
    let rest = url
        .strip_prefix("git@github.com:")
        .or_else(|| url.strip_prefix("https://github.com/"))?;
    let rest = rest.strip_suffix('/').unwrap_or(rest);
    let rest = rest.strip_suffix(".git").unwrap_or(rest);
    valid_slug(rest).then(|| rest.to_string())
}

/// Reads the GitHub slug (`origin`) and the base branch (`origin/HEAD`) of the clone `dir`. A failure
/// leaves the value empty: the command that needs it refuses later.
fn read_git(dir: &str) -> GitRemote {
    if dir.trim().is_empty() {
        return GitRemote::default();
    }
    let dir = expand_home(dir);
    let github = git(&dir, &["remote", "get-url", "origin"])
        .and_then(|u| github_slug(&u))
        .unwrap_or_default();
    let base = git(
        &dir,
        &["symbolic-ref", "--short", "refs/remotes/origin/HEAD"],
    )
    .and_then(|r| r.strip_prefix("origin/").map(String::from))
    .unwrap_or_default();
    GitRemote { github, base }
}

/// `git -C <dir> <args>` as argv, without input or prompt: trimmed stdout, or `None`.
fn git(dir: &Path, args: &[&str]) -> Option<String> {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let s = String::from_utf8(out.stdout).ok()?.trim().to_string();
    (!s.is_empty()).then_some(s)
}

/// Key of a repo: lowercase letters, digits and `-`.
fn check_key(key: &str) -> Result<()> {
    if key.is_empty()
        || !key
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
    {
        return Err(AppError::usage(format!(
            "config.json, repos: invalid key '{key}' (lowercase letters, digits, -)"
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repo(path: &str, status: &str) -> Repo {
        Repo {
            path: path.into(),
            github: "o/r".into(),
            status: status.into(),
            base: "main".into(),
            conventions: vec![],
            review: None,
            from_git: false,
            git: OnceLock::new(),
        }
    }

    /// Spec `repos`, "Two repos, two choices", "Field missing" and "Former field".
    #[test]
    fn review_profile_of_a_repo() {
        let main: Repo = serde_json::from_str(
            r#"{"path": "/m", "github": "o/main", "status": "home", "base": "main",
                "review": {"template": "review"}}"#,
        )
        .unwrap();
        let data = repo("/d", GUEST);
        let repos: BTreeMap<String, Repo> =
            [("main".to_string(), main), ("data".to_string(), data)]
                .into_iter()
                .collect();
        let r = Registry::build("/m", Some(repos)).unwrap();
        let p = r.repos["main"].review.as_ref().unwrap();
        assert_eq!(p.template, "review");
        assert!(r.repos["data"].review.is_none(), "no review for data");
        assert!(Registry::build("", None).unwrap().repos[IMPLICIT]
            .review
            .is_none());
        for (review, cited) in [
            (r#"{}"#, "review.template"),
            (r#"{"template": ""}"#, "review.template"),
            (r#"{"template": "../x"}"#, "review.template"),
            (
                r#"{"template": "review", "harness": "review"}"#,
                "remove review.harness",
            ),
        ] {
            let json = format!(
                r#"{{"path": "/m", "github": "o/r", "status": "home", "base": "b", "review": {review}}}"#
            );
            let one: Repo = serde_json::from_str(&json).unwrap();
            let err = Registry::build(
                "/m",
                Some([("main".to_string(), one)].into_iter().collect()),
            )
            .unwrap_err();
            assert_eq!(err.code, 2, "{review}");
            assert!(err.message.contains(cited), "{review}: {}", err.message);
        }
        let extra = r#"{"path": "/m", "github": "o/r", "status": "home", "base": "b",
                        "review": {"template": "a", "model": "x"}}"#;
        assert!(
            serde_json::from_str::<Repo>(extra).is_err(),
            "unknown field"
        );
    }

    #[test]
    fn implicit_registry_without_repos() {
        let r = Registry::build("", None).unwrap();
        assert_eq!(r.default, "main");
        let (k, m) = r.resolve("").unwrap();
        assert_eq!((k, m.path.as_str()), (IMPLICIT, ""));
        assert_eq!(m.conventions_text(), "the repo `README`");
        assert_eq!((m.github(), m.base()), ("", ""));
        assert_eq!(m.need_github().unwrap_err().code, 2);
        assert!(m.need_base().unwrap_err().message.contains("`repos`"));
        assert_eq!(r.label(""), None);
        assert_eq!(r.normalize(IMPLICIT), "");
    }

    #[test]
    fn github_slug_of_a_remote() {
        for url in [
            "git@github.com:acme/app.git",
            "git@github.com:acme/app",
            "https://github.com/acme/app.git",
            "https://github.com/acme/app/",
        ] {
            assert_eq!(github_slug(url).as_deref(), Some("acme/app"), "{url}");
        }
        for url in [
            "git@gitlab.com:acme/app.git",
            "https://github.com/acme",
            "https://github.com/acme/app/extra",
            "/srv/git/app.git",
        ] {
            assert_eq!(github_slug(url), None, "{url}");
        }
    }

    #[test]
    fn default_is_the_cwd_repo_and_at_home() {
        let repos: BTreeMap<String, Repo> = [
            ("mono".to_string(), repo("/m", HOME)),
            ("data".to_string(), repo("/d", GUEST)),
        ]
        .into_iter()
        .collect();
        let r = Registry::build("/m", Some(repos.clone())).unwrap();
        assert_eq!(r.default, "mono");
        assert_eq!(r.label("data").as_deref(), Some("🧳 guest · o/r"));
        assert_eq!(r.label("mono"), None);
        assert_eq!(r.label("x").as_deref(), Some("❔ unknown repo · x"));
        assert_eq!(r.normalize("mono"), "");
        assert_eq!(r.normalize("data"), "data");
        assert_eq!(r.resolve("x").unwrap_err().code, 2);
        let mut slugs = repos.clone();
        slugs.get_mut("data").unwrap().github = "o/data".into();
        let s = Registry::build("/m", Some(slugs)).unwrap();
        let key = |u: &str| s.for_pr_url(u).map(|(k, _)| k);
        assert_eq!(key("https://github.com/O/Data/pull/12/files"), Some("data"));
        assert_eq!(key("https://github.com/o/r/pull/3"), Some("mono"));
        assert_eq!(key("https://github.com/o/data/issues/3"), None);
        assert_eq!(key("https://github.com/x/y/pull/3"), None);
        assert_eq!(
            Registry::build("/other", Some(repos.clone()))
                .unwrap_err()
                .code,
            2
        );
        assert_eq!(
            Registry::build("/d", Some(repos)).unwrap_err().code,
            2,
            "default is guest"
        );
    }

    #[test]
    fn pr_key_of_every_spelling() {
        let mut app = repo("/m", HOME);
        app.github = "acme/app".into();
        let r =
            Registry::build("/m", Some([("app".to_string(), app)].into_iter().collect())).unwrap();
        for url in [
            "https://github.com/ACME/App/pull/123/files",
            "https://github.com/acme/app/pull/123#discussion_r1",
            "https://github.com/acme/app/pull/123/",
            " https://github.com/acme/app/pull/123",
        ] {
            assert_eq!(
                r.pr_key(url).as_deref(),
                Some("https://github.com/acme/app/pull/123"),
                "{url}"
            );
        }
        for url in [
            "https://github.com/acme/app/issues/123",
            "https://github.com/other/x/pull/1",
            "https://github.com/acme/app/pull/x",
            "https://github.com/acme/app/pull/12x",
            "https://github.com/acme/app/pull/",
        ] {
            assert_eq!(r.pr_key(url), None, "{url}");
        }
    }

    #[test]
    fn rejects_bad_entries() {
        for (key, r) in [
            ("Data", repo("/m", HOME)),
            ("mono", repo("/m", "friend")),
            (
                "mono",
                Repo {
                    github: "no-slash".into(),
                    ..repo("/m", HOME)
                },
            ),
            (
                "mono",
                Repo {
                    base: " ".into(),
                    ..repo("/m", HOME)
                },
            ),
        ] {
            let repos = [(key.to_string(), r)].into_iter().collect();
            assert_eq!(
                Registry::build("/m", Some(repos)).unwrap_err().code,
                2,
                "{key}"
            );
        }
        let unknown = r#"{"path": "/m", "github": "o/r", "status": "home", "base": "b", "x": 1}"#;
        assert!(serde_json::from_str::<Repo>(unknown).is_err());
    }
}
