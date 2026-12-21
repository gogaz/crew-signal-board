//! Assembly of the skills and the routines (`csb skills sync`).
//!
//! The merged registry names what is assembled: the skill of each resident (`skill`, default its
//! `id`), the contract skill (`contract`) and the skill of the skipper. `local/` mirrors the tree
//! of the root: a file of `local/` fully replaces the base file at the same path. The body of the
//! contract skill goes into each other `SKILL.md`, between the YAML header and the body. Each
//! resident gets `out/routines/<routine>.md`: its own file `routines/<routine>.md` when one exists,
//! else the template `prompts/routine.md` rendered with `{agent}`, `{routine}` and `{skill}`. The
//! variables of `vars` are replaced in one pass. The output goes to `out/`, read-only; one link
//! per skill can publish it in the skills folder of the harness (`skills_dir` of
//! `local/harness.json`). The fields `skills_dir` and `memory_dir` of the declaration are also
//! variables, which come before those of `vars`.

use crate::config::{expand_home, Assembly, Paths};
use crate::harness::{self, Harness};
use crate::residents::Residents;
use crate::{agents, db, AppError, Result};
use rusqlite::Connection;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Tool of the outage opened when the assembly fails at the lock of a pass.
pub const OUTAGE_TOOL: &str = "csb:skills";
/// Skill of the skipper, assembled when the root or `local/` has it.
pub const SKIPPER_SKILL: &str = "skipper";
/// Template of the routine of a resident without its own file.
pub const ROUTINE_TEMPLATE: &str = "routine";
/// Prefix of a temporary file of the atomic write.
const TMP_PREFIX: &str = ".csb-tmp-";
/// Age after which a forgotten temporary file (killed process) is removed.
const TMP_MAX_AGE: Duration = Duration::from_secs(600);
/// Mode of the files of `out/`: read-only for all.
const READ_ONLY: u32 = 0o444;

/// What the assembly did, for the text output and `--json`.
#[derive(Serialize, Debug, Default)]
pub struct Report {
    /// Files of `out/` created or changed.
    pub written: Vec<String>,
    /// Files of `out/` removed: their source is gone.
    pub removed: Vec<String>,
    /// Base files that a file of `local/` replaces.
    pub replaced: Vec<String>,
    /// Links of the skills folder of the harness created, replaced or removed.
    pub links: Vec<Link>,
    /// Names already taken in the skills folder, left intact.
    pub conflicts: Vec<String>,
}

#[derive(Serialize, Debug, PartialEq, Eq)]
pub struct Link {
    pub skill: String,
    /// `created`, `replaced` or `removed`.
    pub action: &'static str,
    pub path: String,
}

/// `csb skills sync`: assembles `out/`, then manages the links of `skills_dir`. A link conflict
/// stays in the report: the caller exits with code 2. Without a declaration, no link.
pub fn sync(
    paths: &Paths,
    settings: &Assembly,
    decl: Option<&Harness>,
    registry: &Residents,
) -> Result<Report> {
    let dirs = harness::dir_values(decl);
    let mut report = assemble(paths, &settings.vars, &dirs, registry)?;
    if let Some(dir) = decl.and_then(|h| h.harness.skills_dir.as_ref()) {
        let names = skill_names(&paths.out_dir().join("skills"))?;
        link_skills(paths, &expand_home(dir), &names, &mut report)?;
    }
    Ok(report)
}

/// Assembly before the launch of an agent: a failure refuses the launch (code 2).
pub fn before_launch(
    paths: &Paths,
    vars: &BTreeMap<String, String>,
    dirs: &[(&str, String)],
    registry: &Residents,
) -> Result<()> {
    assemble(paths, vars, dirs, registry)
        .map(|_| ())
        .map_err(|e| AppError::usage(format!("skills assembly failed: {}", e.message)))
}

/// Assembly at the lock of a pass (`pass:<routine>`): a failure opens the outage `csb:skills`
/// without refusing the lock; a success resolves it. The harness declaration is optional here.
pub fn at_lock(paths: &Paths, conn: &mut Connection, registry: &Residents, author: &str) {
    let done = Assembly::load(paths).and_then(|s| {
        let decl = harness::load_optional(paths)?;
        assemble(
            paths,
            &s.vars,
            &harness::dir_values(decl.as_ref()),
            registry,
        )
    });
    let outcome = match done {
        Ok(_) => match db::resolve_outage(conn, OUTAGE_TOOL, author, "Assembly succeeded.") {
            Err(e) if e.code != crate::EXIT_NOT_FOUND => Err(e),
            _ => Ok(()),
        },
        Err(e) => db::report_outage(
            conn,
            OUTAGE_TOOL,
            &format!(
                "The skills assembly failed at the lock of a pass: {}. The pass runs with the previous output of out/.",
                e.message
            ),
            "Fix the named file, then run `csb skills sync`.",
            author,
        )
        .map(|_| ()),
    };
    if let Err(e) = outcome {
        eprintln!("warning: outage {OUTAGE_TOOL} not written: {e}");
    }
}

/// Skills to assemble, with the residents that name each one: the skill of each resident, the
/// contract and the skill of the skipper.
fn named_skills(registry: &Residents) -> BTreeMap<String, Vec<String>> {
    let mut out: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for r in &registry.residents {
        out.entry(r.skill_name().to_string())
            .or_default()
            .push(r.id.clone());
    }
    if let Some(c) = &registry.contract {
        out.entry(c.clone()).or_default();
    }
    out.entry(SKIPPER_SKILL.to_string()).or_default();
    out
}

/// Writes `out/skills/` and `out/routines/`; removes an assembled file whose source is gone.
/// `dirs`: folder variables of the harness, which come before `vars`.
pub fn assemble(
    paths: &Paths,
    vars: &BTreeMap<String, String>,
    dirs: &[(&str, String)],
    registry: &Residents,
) -> Result<Report> {
    let mut values = agents::user_values(vars);
    values.extend(dirs.iter().map(|(k, v)| (*k, v.clone())));
    let base = &paths.root;
    let local = paths.local_dir();
    let mut skills: BTreeMap<PathBuf, PathBuf> = BTreeMap::new();
    for (name, residents) in named_skills(registry) {
        let found = sources(
            &base.join("skills").join(&name),
            &local.join("skills").join(&name),
        )?;
        if found.is_empty() {
            if registry.contract.as_deref() == Some(name.as_str()) {
                return Err(AppError::usage(format!(
                    "unknown contract: {name} (no skill {name}/SKILL.md in the root or local/)"
                )));
            }
            if let Some(id) = residents.first() {
                return Err(AppError::usage(format!(
                    "resident {id}: skill {name} not found (no skills/{name}/ in the root or local/)"
                )));
            }
            continue;
        }
        for (rel, src) in found {
            skills.insert(Path::new(&name).join(rel), src);
        }
    }
    let contract_body = match registry.contract.as_deref() {
        None => None,
        Some(name) => {
            let file = skills
                .get(&Path::new(name).join("SKILL.md"))
                .ok_or_else(|| {
                    AppError::usage(format!(
                        "unknown contract: {name} (no skill {name}/SKILL.md in the registry)"
                    ))
                })?;
            let text = read_text(file)?;
            Some((name, split_front_matter(&text).1.to_string()))
        }
    };
    let mut expected: BTreeMap<PathBuf, Vec<u8>> = BTreeMap::new();
    for (rel, src) in &skills {
        let mut bytes = read(src)?;
        let skill = rel.components().next().map(|c| c.as_os_str());
        if let Some((name, body)) = &contract_body {
            let is_skill_md = rel.parent().is_some_and(|p| p.components().count() == 1)
                && rel.file_name().is_some_and(|f| f == "SKILL.md");
            if is_skill_md && skill.is_some_and(|s| s != *name) {
                bytes = with_contract(&read_text(src)?, body).into_bytes();
            }
        }
        expected.insert(Path::new("skills").join(rel), substitute(bytes, &values));
    }
    let mut template: Option<String> = None;
    for r in &registry.residents {
        let routine = r.routine_name();
        let rel = Path::new("routines").join(format!("{routine}.md"));
        let own = paths.routine_source(routine);
        let bytes = if own.is_file() {
            substitute(read(&own)?, &values)
        } else {
            if template.is_none() {
                let path = paths.template(ROUTINE_TEMPLATE);
                template = Some(read_text(&path).map_err(|e| {
                    AppError::usage(format!(
                        "resident {}: no routines/{routine}.md and no routine template ({})",
                        r.id, e.message
                    ))
                })?);
            }
            let mut v = values.clone();
            v.insert("agent", r.id.clone());
            v.insert("routine", routine.to_string());
            v.insert("skill", r.skill_name().to_string());
            agents::render(template.as_deref().unwrap_or_default(), &v).into_bytes()
        };
        expected.insert(rel, bytes);
    }
    let out = paths.out_dir();
    let mut report = Report {
        replaced: replaced(paths)?,
        ..Report::default()
    };
    for (rel, bytes) in &expected {
        if write_if_changed(&out.join(rel), bytes)? {
            report.written.push(shown(paths, &out.join(rel)));
        }
    }
    for sub in ["skills", "routines"] {
        remove_stale(paths, &out.join(sub), &out, &expected, &mut report)?;
    }
    Ok(report)
}

/// Relative files under the base folder and under the `local/` folder, with the chosen file:
/// the `local/` one when both exist.
fn sources(base: &Path, local: &Path) -> Result<BTreeMap<PathBuf, PathBuf>> {
    let mut out = BTreeMap::new();
    for dir in [base, local] {
        for rel in files_under(dir)? {
            out.insert(rel.clone(), dir.join(rel));
        }
    }
    Ok(out)
}

/// Files under `dir`, relative to `dir`, recursively, outside any `.git` folder. Missing folder:
/// none.
fn files_under(dir: &Path) -> Result<Vec<PathBuf>> {
    let mut out = Vec::new();
    let mut stack = vec![PathBuf::new()];
    while let Some(rel) = stack.pop() {
        let entries = match std::fs::read_dir(dir.join(&rel)) {
            Ok(e) => e,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(io_error(&dir.join(&rel), e)),
        };
        for e in entries {
            let e = e.map_err(|e| io_error(&dir.join(&rel), e))?;
            let child = rel.join(e.file_name());
            if e.path().is_dir() {
                if e.file_name() != ".git" {
                    stack.push(child);
                }
            } else {
                out.push(child);
            }
        }
    }
    out.sort();
    Ok(out)
}

/// YAML header (`---` … `---`, line ends included) and body. Without a header: body only.
pub fn split_front_matter(text: &str) -> (&str, &str) {
    if let Some(rest) = text.strip_prefix("---\n") {
        if let Some(i) = rest.find("\n---\n") {
            let end = 4 + i + 5;
            return (&text[..end], &text[end..]);
        }
        if rest.ends_with("\n---") {
            return (text, "");
        }
    }
    ("", text)
}

/// Header of the skill, body of the contract, then body of the skill.
fn with_contract(skill: &str, contract_body: &str) -> String {
    let (header, body) = split_front_matter(skill);
    format!(
        "{header}{}\n\n{}",
        contract_body.trim_end_matches('\n'),
        body.trim_start_matches('\n')
    )
}

/// Replaces the variables of a UTF-8 text; a binary file stays as is.
fn substitute(bytes: Vec<u8>, values: &HashMap<&str, String>) -> Vec<u8> {
    if values.is_empty() {
        return bytes;
    }
    match String::from_utf8(bytes) {
        Ok(text) => agents::render(&text, values).into_bytes(),
        Err(e) => e.into_bytes(),
    }
}

/// Root files that a file of `local/` replaces, relative to the root. The registry of the
/// residents (`residents.json`) is merged: it is not listed.
fn replaced(paths: &Paths) -> Result<Vec<String>> {
    let local = paths.local_dir();
    let mut out = Vec::new();
    for rel in files_under(&local)? {
        let merged = rel == Path::new(crate::residents::FILE);
        if !merged && paths.root.join(&rel).is_file() {
            out.push(rel.display().to_string());
        }
    }
    Ok(out)
}

/// Writes `bytes` through a temporary file then a rename, only when the content changes.
/// True when the file changed. The final file is read-only.
fn write_if_changed(path: &Path, bytes: &[u8]) -> Result<bool> {
    if let Ok(old) = std::fs::read(path) {
        if old == bytes {
            let meta = std::fs::metadata(path).map_err(|e| io_error(path, e))?;
            if meta.permissions().mode() & 0o777 != READ_ONLY {
                set_read_only(path)?;
            }
            return Ok(false);
        }
    }
    let dir = path
        .parent()
        .ok_or_else(|| AppError::usage(format!("path without a folder: {}", path.display())))?;
    std::fs::create_dir_all(dir).map_err(|e| io_error(dir, e))?;
    let tmp = dir.join(format!(
        "{TMP_PREFIX}{}-{}",
        std::process::id(),
        agents::random_hex(4)?
    ));
    std::fs::write(&tmp, bytes).map_err(|e| io_error(&tmp, e))?;
    set_read_only(&tmp)?;
    std::fs::rename(&tmp, path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        io_error(path, e)
    })?;
    Ok(true)
}

fn set_read_only(path: &Path) -> Result<()> {
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(READ_ONLY))
        .map_err(|e| io_error(path, e))
}

/// Removes under `dir` each file missing from `expected`, then the empty folders. A recent
/// temporary file belongs to a running assembly: it stays.
fn remove_stale(
    paths: &Paths,
    dir: &Path,
    out: &Path,
    expected: &BTreeMap<PathBuf, Vec<u8>>,
    report: &mut Report,
) -> Result<()> {
    for rel in files_under(dir)? {
        let path = dir.join(&rel);
        let key = path.strip_prefix(out).unwrap_or(&path).to_path_buf();
        if expected.contains_key(&key) || fresh_temp(&path) {
            continue;
        }
        std::fs::remove_file(&path).map_err(|e| io_error(&path, e))?;
        if !rel
            .file_name()
            .is_some_and(|f| f.to_string_lossy().starts_with(TMP_PREFIX))
        {
            report.removed.push(shown(paths, &path));
        }
    }
    remove_empty_dirs(dir)?;
    Ok(())
}

fn fresh_temp(path: &Path) -> bool {
    let is_temp = path
        .file_name()
        .is_some_and(|f| f.to_string_lossy().starts_with(TMP_PREFIX));
    let age = std::fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.elapsed().ok());
    is_temp && age.is_none_or(|a| a < TMP_MAX_AGE)
}

/// Removes the empty subfolders of `dir`, from the deepest to the least deep.
fn remove_empty_dirs(dir: &Path) -> Result<()> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Ok(());
    };
    for e in entries.flatten() {
        let p = e.path();
        if e.file_type().is_ok_and(|t| t.is_dir()) {
            remove_empty_dirs(&p)?;
            if std::fs::read_dir(&p).is_ok_and(|mut r| r.next().is_none()) {
                // A concurrent assembly can write there in the meantime: the failure has no effect.
                let _ = std::fs::remove_dir(&p);
            }
        }
    }
    Ok(())
}

/// Names of the folders of `out/skills/`.
fn skill_names(dir: &Path) -> Result<BTreeSet<String>> {
    let mut out = BTreeSet::new();
    let entries = match std::fs::read_dir(dir) {
        Ok(e) => e,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(out),
        Err(e) => return Err(io_error(dir, e)),
    };
    for e in entries.flatten() {
        if e.file_type().is_ok_and(|t| t.is_dir()) {
            out.insert(e.file_name().to_string_lossy().into_owned());
        }
    }
    Ok(out)
}

/// One link per skill of `out/skills/` in `dir`. csb creates a missing link, replaces a link that
/// points under its root, removes a link to a skill gone from `out/skills/`. Everything else
/// is a conflict, never overwritten.
fn link_skills(
    paths: &Paths,
    dir: &Path,
    names: &BTreeSet<String>,
    report: &mut Report,
) -> Result<()> {
    std::fs::create_dir_all(dir).map_err(|e| io_error(dir, e))?;
    let out_skills = paths.out_dir().join("skills");
    for name in names {
        let link = dir.join(name);
        let target = out_skills.join(name);
        let shown_link = link.display().to_string();
        match std::fs::symlink_metadata(&link) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                std::os::unix::fs::symlink(&target, &link).map_err(|e| io_error(&link, e))?;
                report.links.push(Link {
                    skill: name.clone(),
                    action: "created",
                    path: shown_link,
                });
            }
            Err(e) => return Err(io_error(&link, e)),
            Ok(m) if m.file_type().is_symlink() => {
                let current = link_target(&link)?;
                if current == target {
                    continue;
                }
                if !under(&current, &paths.root) {
                    report.conflicts.push(format!(
                        "{shown_link}: link to {}, outside the board root",
                        current.display()
                    ));
                    continue;
                }
                replace_link(&link, &target)?;
                report.links.push(Link {
                    skill: name.clone(),
                    action: "replaced",
                    path: shown_link,
                });
            }
            Ok(_) => report
                .conflicts
                .push(format!("{shown_link}: real file or folder, left intact")),
        }
    }
    for e in std::fs::read_dir(dir)
        .map_err(|e| io_error(dir, e))?
        .flatten()
    {
        let name = e.file_name().to_string_lossy().into_owned();
        if names.contains(&name) || !e.file_type().is_ok_and(|t| t.is_symlink()) {
            continue;
        }
        let link = e.path();
        if under(&link_target(&link)?, &out_skills) {
            std::fs::remove_file(&link).map_err(|e| io_error(&link, e))?;
            report.links.push(Link {
                skill: name,
                action: "removed",
                path: link.display().to_string(),
            });
        }
    }
    Ok(())
}

/// Absolute target of a link (a relative target starts from the folder of the link).
fn link_target(link: &Path) -> Result<PathBuf> {
    let t = std::fs::read_link(link).map_err(|e| io_error(link, e))?;
    Ok(match link.parent() {
        Some(p) if t.is_relative() => p.join(t),
        _ => t,
    })
}

/// True when `path` is under `dir`, once resolved (or normalized when it does not exist).
fn under(path: &Path, dir: &Path) -> bool {
    let real = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| normalize(p));
    let path = real(path);
    path.starts_with(real(dir)) || path.starts_with(normalize(dir))
}

/// Removes `.` and applies `..` without reading the disk.
fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in path.components() {
        match c {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                out.pop();
            }
            other => out.push(other),
        }
    }
    out
}

/// Replaces a link with a rename: the name always points to a skill.
fn replace_link(link: &Path, target: &Path) -> Result<()> {
    let dir = link.parent().unwrap_or(Path::new("."));
    let tmp = dir.join(format!(
        "{TMP_PREFIX}{}-{}",
        std::process::id(),
        agents::random_hex(4)?
    ));
    std::os::unix::fs::symlink(target, &tmp).map_err(|e| io_error(&tmp, e))?;
    std::fs::rename(&tmp, link).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        io_error(link, e)
    })
}

/// Displayed path: relative to the root when it is under it.
fn shown(paths: &Paths, path: &Path) -> String {
    path.strip_prefix(&paths.root)
        .unwrap_or(path)
        .display()
        .to_string()
}

fn read(path: &Path) -> Result<Vec<u8>> {
    std::fs::read(path).map_err(|e| io_error(path, e))
}

fn read_text(path: &Path) -> Result<String> {
    String::from_utf8(read(path)?)
        .map_err(|_| AppError::usage(format!("{}: UTF-8 text expected", path.display())))
}

fn io_error(path: &Path, e: std::io::Error) -> AppError {
    AppError::usage(format!("{}: {e}", path.display()))
}

/// Text output of `csb skills sync`.
pub fn report_text(r: &Report) -> String {
    let mut s = String::new();
    let mut section = |title: &str, lines: Vec<String>| {
        if !lines.is_empty() {
            s.push_str(&format!("{title} ({}):\n", lines.len()));
            for l in lines {
                s.push_str(&format!("  {l}\n"));
            }
        }
    };
    section("Written", r.written.clone());
    section("Removed", r.removed.clone());
    section("Base files replaced by local/", r.replaced.clone());
    section(
        "Links",
        r.links
            .iter()
            .map(|l| format!("{}: {}", l.action, l.path))
            .collect(),
    );
    section("Conflicts", r.conflicts.clone());
    if s.is_empty() {
        s.push_str("out/ up to date, nothing to change.\n");
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Tmp(PathBuf);
    impl Drop for Tmp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn root(name: &str) -> (Tmp, Paths) {
        let dir = std::env::temp_dir().join(format!("csb-skills-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let p = Paths::new(Some(dir.clone()));
        (Tmp(p.root.clone()), p)
    }

    fn put(p: &Paths, rel: &str, text: &str) {
        let f = p.root.join(rel);
        std::fs::create_dir_all(f.parent().unwrap()).unwrap();
        std::fs::write(f, text).unwrap();
    }

    fn out(p: &Paths, rel: &str) -> String {
        std::fs::read_to_string(p.out_dir().join(rel)).unwrap()
    }

    fn reg(json: &str) -> Residents {
        serde_json::from_str(json).unwrap()
    }

    fn one(skill: &str) -> Residents {
        reg(&format!(
            r#"{{"residents": [{{"id": "a", "icon": "x", "skill": "{skill}"}}]}}"#
        ))
    }

    const SKILLS: &str = "skills";
    const TEMPLATE: &str = "lock pass:{routine} as {agent}, skill {skill}, {main_branch}\n";

    #[test]
    fn under_resolves_parent_components() {
        let root = Path::new("/r/board");
        assert!(under(Path::new("/r/board/out/skills/a"), root));
        assert!(!under(Path::new("/r/board/../other/a"), root));
        assert!(!under(Path::new("/r/board-bis/a"), root));
    }

    #[test]
    fn front_matter_split() {
        assert_eq!(
            split_front_matter("---\nname: a\n---\n\n# A\n"),
            ("---\nname: a\n---\n", "\n# A\n")
        );
        assert_eq!(split_front_matter("# A\n"), ("", "# A\n"));
        assert_eq!(split_front_matter("---\nx\n"), ("", "---\nx\n"));
    }

    #[test]
    fn order_is_header_contract_body() {
        let (_t, p) = root("order");
        put(&p, "routines/a.md", "own\n");
        put(
            &p,
            &format!("{SKILLS}/contract/SKILL.md"),
            "---\nname: contract\n---\n\nRules.\n",
        );
        put(
            &p,
            &format!("{SKILLS}/a/SKILL.md"),
            "---\nname: a\n---\n\n# A base\n",
        );
        put(
            &p,
            &format!("local/{SKILLS}/a/SKILL.md"),
            "---\nname: a-private\n---\n\n# A private\n",
        );
        put(&p, &format!("{SKILLS}/a/annex.md"), "annex {x}\n");
        let mut r = one("a");
        r.contract = Some("contract".into());
        assemble(&p, &BTreeMap::new(), &[], &r).unwrap();
        assert_eq!(
            out(&p, "skills/a/SKILL.md"),
            "---\nname: a-private\n---\n\nRules.\n\n# A private\n"
        );
        assert_eq!(out(&p, "skills/a/annex.md"), "annex {x}\n", "annex copied");
        assert_eq!(
            out(&p, "skills/contract/SKILL.md"),
            "---\nname: contract\n---\n\nRules.\n",
            "contract not added to itself"
        );
    }

    #[test]
    fn skill_without_front_matter_gets_the_contract_first() {
        let (_t, p) = root("no-header");
        put(&p, "routines/a.md", "own\n");
        put(&p, &format!("{SKILLS}/contract/SKILL.md"), "Rules.\n");
        put(&p, &format!("{SKILLS}/a/SKILL.md"), "# A\n");
        let mut r = one("a");
        r.contract = Some("contract".into());
        assemble(&p, &BTreeMap::new(), &[], &r).unwrap();
        assert_eq!(out(&p, "skills/a/SKILL.md"), "Rules.\n\n# A\n");
    }

    #[test]
    fn unknown_contract_is_refused() {
        let (_t, p) = root("unknown-contract");
        put(&p, "routines/a.md", "own\n");
        put(&p, &format!("{SKILLS}/a/SKILL.md"), "# A\n");
        let mut r = one("a");
        r.contract = Some("absent".into());
        let e = assemble(&p, &BTreeMap::new(), &[], &r).unwrap_err();
        assert_eq!(e.code, 2);
        assert!(e.message.contains("absent"), "{}", e.message);
    }

    #[test]
    fn missing_skill_cites_the_resident_and_the_skill() {
        let (_t, p) = root("missing-skill");
        put(&p, "routines/a.md", "own\n");
        let e = assemble(&p, &BTreeMap::new(), &[], &one("absent")).unwrap_err();
        assert_eq!(e.code, 2);
        assert!(
            e.message.contains("resident a") && e.message.contains("absent"),
            "{}",
            e.message
        );
    }

    #[test]
    fn only_named_skills_are_assembled() {
        let (_t, p) = root("named");
        put(&p, "routines/a.md", "own\n");
        put(&p, &format!("{SKILLS}/a/SKILL.md"), "# A\n");
        put(&p, &format!("{SKILLS}/unused/SKILL.md"), "# U\n");
        put(&p, &format!("{SKILLS}/skipper/SKILL.md"), "# S\n");
        let r = reg(
            r#"{"residents": [{"id": "a", "icon": "x"}, {"id": "b", "icon": "y", "skill": "a",
                "routine": "a"}]}"#,
        );
        assemble(&p, &BTreeMap::new(), &[], &r).unwrap();
        let mut names: Vec<String> = std::fs::read_dir(p.out_dir().join("skills"))
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        assert_eq!(names, ["a", "skipper"]);
    }

    #[test]
    fn routines_are_generated_unless_a_file_exists() {
        let (_t, p) = root("routines");
        put(&p, "prompts/routine.md", TEMPLATE);
        for s in ["captain", "lookout", "pr-driver"] {
            put(&p, &format!("{SKILLS}/{s}/SKILL.md"), "# S\n");
        }
        put(
            &p,
            "local/routines/nightly-unblock.md",
            "Own {main_branch}\n",
        );
        let r = reg(
            r#"{"residents": [{"id": "captain", "icon": "x"}, {"id": "lookout", "icon": "y"},
                {"id": "unblocker", "icon": "z", "skill": "pr-driver",
                 "routine": "nightly-unblock"}]}"#,
        );
        let vars: BTreeMap<String, String> =
            [("main_branch".to_string(), "main".to_string())].into();
        assemble(&p, &vars, &[], &r).unwrap();
        assert_eq!(
            out(&p, "routines/captain.md"),
            "lock pass:captain as captain, skill captain, main\n"
        );
        assert_eq!(
            out(&p, "routines/lookout.md"),
            "lock pass:lookout as lookout, skill lookout, main\n"
        );
        assert_eq!(out(&p, "routines/nightly-unblock.md"), "Own main\n");
        put(&p, "local/prompts/routine.md", "Private {agent}\n");
        assemble(&p, &vars, &[], &r).unwrap();
        assert_eq!(out(&p, "routines/captain.md"), "Private captain\n");
    }

    #[test]
    fn missing_routine_template_is_refused() {
        let (_t, p) = root("no-template");
        put(&p, &format!("{SKILLS}/a/SKILL.md"), "# A\n");
        let e = assemble(&p, &BTreeMap::new(), &[], &one("a")).unwrap_err();
        assert_eq!(e.code, 2);
        assert!(e.message.contains("resident a"), "{}", e.message);
    }

    #[test]
    fn local_file_replaces_and_is_listed() {
        let (_t, p) = root("replace");
        put(&p, "prompts/routine.md", TEMPLATE);
        put(&p, &format!("{SKILLS}/a/SKILL.md"), "base\n");
        put(&p, &format!("local/{SKILLS}/a/SKILL.md"), "private\n");
        put(&p, "residents.json", "{}");
        put(&p, "local/residents.json", "{}");
        put(&p, ".git/HEAD", "ref\n");
        put(&p, "local/.git/HEAD", "ref\n");
        let r = assemble(&p, &BTreeMap::new(), &[], &one("a")).unwrap();
        assert_eq!(out(&p, "skills/a/SKILL.md"), "private\n");
        assert_eq!(r.replaced, [format!("{SKILLS}/a/SKILL.md")]);
    }

    #[test]
    fn vars_replace_known_names_only() {
        let (_t, p) = root("vars");
        put(&p, "routines/a.md", "own\n");
        put(
            &p,
            &format!("{SKILLS}/a/SKILL.md"),
            "rebase on `{main_branch}`, jq '{id, title}', {board}\n",
        );
        let vars: BTreeMap<String, String> =
            [("main_branch".to_string(), "develop".to_string())].into();
        assemble(&p, &vars, &[], &one("a")).unwrap();
        assert_eq!(
            out(&p, "skills/a/SKILL.md"),
            "rebase on `develop`, jq '{id, title}', {board}\n"
        );
    }

    #[test]
    fn harness_dirs_are_variables_before_vars() {
        let (_t, p) = root("dirs");
        let text = "Memory: `{memory_dir}/notes.md`, skills: {skills_dir}\n";
        put(&p, &format!("{SKILLS}/a/SKILL.md"), text);
        put(&p, "routines/a.md", text);
        let vars = BTreeMap::new();
        assemble(&p, &vars, &[], &one("a")).unwrap();
        assert_eq!(
            out(&p, "skills/a/SKILL.md"),
            text,
            "missing field: text intact"
        );
        let dirs = [
            ("memory_dir", "~/.agent/memory".to_string()),
            ("skills_dir", "~/.agent/skills".to_string()),
        ];
        assemble(&p, &vars, &dirs, &one("a")).unwrap();
        let want = "Memory: `~/.agent/memory/notes.md`, skills: ~/.agent/skills\n";
        assert_eq!(out(&p, "skills/a/SKILL.md"), want);
        assert_eq!(out(&p, "routines/a.md"), want);
    }
}
