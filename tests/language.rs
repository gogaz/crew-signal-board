//! Language guard: what the public repo ships is in English. A French accented letter in a file of
//! the repo fails the test, unless `ALLOWED` lists it. The scan covers the whole repo except what
//! git ignores (`local/`, `target/`, `out/`, `runs/`, `backup/`, `uploads/`, the database), `.git/`,
//! `web/vendor/` and the symbolic links (`tests/local_*` into `local/`, `.claude/skills/openspec-*`
//! into `.agents/`). The letters are written as escapes, so this file passes its own scan. A French
//! sentence without an accent passes: the review of the diff covers it.

use std::path::{Path, PathBuf};

const SKIPPED: [&str; 10] = [
    ".git",
    "target",
    "local",
    "out",
    "runs",
    "backup",
    "uploads",
    ".prototype",
    "web/vendor",
    "openspec/changes",
];

const LETTERS: [char; 13] = [
    '\u{e9}', '\u{e8}', '\u{ea}', '\u{e0}', '\u{e2}', '\u{e7}', '\u{f9}', '\u{fb}', '\u{ee}',
    '\u{f4}', '\u{153}', '\u{ab}', '\u{bb}',
];

/// Wanted accented text, file by file: the line that contains the fragment passes.
const ALLOWED: [(&str, &str); 0] = [];

fn files(root: &Path, dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let p = e.path();
        let rel = p.strip_prefix(root).unwrap().to_string_lossy().to_string();
        if SKIPPED.contains(&rel.as_str()) || rel.starts_with("board.db") || p.is_symlink() {
            continue;
        }
        if p.is_dir() {
            files(root, &p, out);
        } else {
            out.push(p);
        }
    }
}

/// One line `<file>:<line>: <text>` for each line with a French accented letter.
fn findings(root: &Path, allowed: &[(&str, &str)]) -> Vec<String> {
    let mut all = Vec::new();
    files(root, root, &mut all);
    all.sort();
    let mut out = Vec::new();
    for f in all {
        let Ok(text) = std::fs::read_to_string(&f) else {
            continue;
        };
        let rel = f.strip_prefix(root).unwrap().display().to_string();
        for (i, line) in text.lines().enumerate() {
            if !line
                .chars()
                .flat_map(char::to_lowercase)
                .any(|c| LETTERS.contains(&c))
            {
                continue;
            }
            if allowed
                .iter()
                .any(|(file, frag)| *file == rel && line.contains(frag))
            {
                continue;
            }
            out.push(format!("{rel}:{}: {}", i + 1, line.trim()));
        }
    }
    out
}

#[test]
fn shipped_files_are_in_english() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let found = findings(root, &ALLOWED);
    assert!(
        found.is_empty(),
        "French text in a shipped file. Translate it, or add a wanted case to ALLOWED in \
         tests/language.rs.\n{}",
        found.join("\n")
    );
}

#[test]
fn a_french_line_is_found_with_its_file_and_line() {
    let root = std::env::temp_dir().join(format!("csb-test-language-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    for d in [
        "src",
        "web/vendor",
        "tests",
        "docs",
        "local",
        "openspec",
        ".claude",
    ] {
        std::fs::create_dir_all(root.join(d)).unwrap();
    }
    std::fs::write(
        root.join("src/db.rs"),
        "fn f() {}\nlet m = \"t\u{e2}che introuvable\";\n",
    )
    .unwrap();
    std::fs::write(root.join("web/vendor/lib.js"), "d\u{e9}j\u{e0}\n").unwrap();
    std::fs::write(root.join("local/notes.md"), "d\u{e9}j\u{e0}\n").unwrap();
    std::fs::write(root.join("tests/cli.rs"), "\"titre accentu\u{e9}\"\n").unwrap();
    std::fs::write(root.join("docs/A.md"), "Une ligne. \u{ab} Non. \u{bb}\n").unwrap();
    std::fs::write(root.join("openspec/spec.md"), "Sc\u{e9}nario\n").unwrap();
    std::fs::write(root.join(".claude/SKILL.md"), "R\u{e9}sum\u{e9}\n").unwrap();
    std::fs::write(root.join("README.md"), "\u{c9}TAT\n").unwrap();
    std::fs::write(root.join("notes.txt"), "\u{e9}t\u{e9}\n").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(root.join("local/notes.md"), root.join("tests/local_x.rs")).unwrap();
    assert_eq!(
        findings(&root, &[]),
        [
            ".claude/SKILL.md:1: R\u{e9}sum\u{e9}",
            "README.md:1: \u{c9}TAT",
            "docs/A.md:1: Une ligne. \u{ab} Non. \u{bb}",
            "notes.txt:1: \u{e9}t\u{e9}",
            "openspec/spec.md:1: Sc\u{e9}nario",
            "src/db.rs:2: let m = \"t\u{e2}che introuvable\";",
            "tests/cli.rs:1: \"titre accentu\u{e9}\"",
        ]
    );
    assert_eq!(
        findings(
            &root,
            &[
                ("docs/A.md", "\u{ab} Non. \u{bb}"),
                ("src/db.rs", "t\u{e2}che"),
                ("tests/cli.rs", "titre"),
            ]
        ),
        [
            ".claude/SKILL.md:1: R\u{e9}sum\u{e9}",
            "README.md:1: \u{c9}TAT",
            "notes.txt:1: \u{e9}t\u{e9}",
            "openspec/spec.md:1: Sc\u{e9}nario",
        ]
    );
    std::fs::remove_dir_all(&root).unwrap();
}
