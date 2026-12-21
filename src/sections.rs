//! Splits a markdown body into the sections of a task (`## Facts`, `## Expected`…).

/// Section title (lower case) → column.
const SECTIONS: [(&str, &str); 8] = [
    ("fingerprint", "fingerprint"),
    ("source", "source"),
    ("facts", "facts"),
    ("expected", "expected"),
    ("limits", "limits"),
    ("out of scope", "out_of_scope"),
    ("ranking", "ranking"),
    ("follow-up", "follow_up"),
];

fn column(title: &str) -> Option<&'static str> {
    let t = title.trim().to_lowercase();
    SECTIONS.iter().find(|(k, _)| *k == t).map(|(_, c)| *c)
}

/// Returns `(column, text)` for each known section. Text outside a known section
/// (preamble, unknown section with its title) goes to the end of `follow_up`.
pub fn parse_sections(markdown: &str) -> Vec<(&'static str, String)> {
    let mut fields: Vec<(&'static str, Vec<&str>)> = Vec::new();
    let mut current: Option<usize> = None;
    let mut extra: Vec<&str> = Vec::new();
    let text = markdown.replace("\r\n", "\n");
    for line in text.split('\n') {
        if let Some(title) = line
            .strip_prefix("##")
            .filter(|r| r.starts_with([' ', '\t']))
        {
            if let Some(col) = column(title) {
                current = Some(match fields.iter().position(|(c, _)| *c == col) {
                    Some(i) => i,
                    None => {
                        fields.push((col, Vec::new()));
                        fields.len() - 1
                    }
                });
                continue;
            }
            current = None;
            extra.push(line);
            continue;
        }
        match current {
            Some(i) => fields[i].1.push(line),
            None if !extra.is_empty() || !line.trim().is_empty() => extra.push(line),
            None => {}
        }
    }
    let mut out: Vec<(&'static str, String)> = fields
        .into_iter()
        .map(|(c, lines)| (c, lines.join("\n").trim().to_string()))
        .collect();
    let extra = extra.join("\n").trim().to_string();
    if !extra.is_empty() {
        match out.iter_mut().find(|(c, _)| *c == "follow_up") {
            Some((_, s)) if !s.is_empty() => *s = format!("{s}\n\n{extra}"),
            Some((_, s)) => *s = extra,
            None => out.push(("follow_up", extra)),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_known_sections_and_keeps_extra() {
        let md =
            "intro\n\n## Fingerprint\nsentry:A-1\n\n## Out of scope\n- x\n## Other\nz\n## Follow-up\ns";
        let out = parse_sections(md);
        let get = |c: &str| out.iter().find(|(k, _)| *k == c).map(|(_, v)| v.as_str());
        assert_eq!(get("fingerprint"), Some("sentry:A-1"));
        assert_eq!(get("out_of_scope"), Some("- x"));
        assert_eq!(get("follow_up"), Some("s\n\nintro\n\n## Other\nz"));
    }

    #[test]
    fn titles_ignore_case() {
        let out = parse_sections("## FACTS\nf\n## expected\ne\n## Out Of Scope\no");
        assert_eq!(
            out,
            vec![
                ("facts", "f".to_string()),
                ("expected", "e".to_string()),
                ("out_of_scope", "o".to_string())
            ]
        );
    }

    #[test]
    fn an_old_title_is_an_unknown_section() {
        let out = parse_sections("## Background\nx\n## Facts\ny");
        assert_eq!(
            out,
            vec![
                ("facts", "y".to_string()),
                ("follow_up", "## Background\nx".to_string())
            ]
        );
    }

    #[test]
    fn heading_needs_space() {
        let out = parse_sections("##Facts\nx");
        assert_eq!(out, vec![("follow_up", "##Facts\nx".to_string())]);
    }
}
