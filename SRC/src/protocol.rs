//! Protocol identity and manual reading.
//!
//! The runtime speaks by protocol, not by brand: a protocol is the thing
//! that gets advertised and trunked, and a vendor is just one
//! implementation of it found in the repertoire.

use crate::sdk::{Family, ManualDigest};

/// Canonical identity derived from a protocol folder name.
#[derive(Debug, Clone)]
pub struct Canonical {
    pub id: String,
    pub name: String,
    pub family: Family,
}

impl Canonical {
    fn new(id: &str, name: &str, family: Family) -> Self {
        Canonical { id: id.to_string(), name: name.to_string(), family }
    }
}

/// One row of `data/protocols.json`.
#[derive(Debug, Clone, serde::Deserialize)]
struct Row {
    alias: String,
    #[serde(default)]
    prefix: bool,
    id: String,
    name: String,
    family: Family,
}

#[derive(serde::Deserialize)]
struct Table {
    protocols: Vec<Row>,
}

/// The protocol table, baked in from `data/protocols.json` — data, not a
/// list in code. A malformed file is a build defect the tests catch.
static TABLE: std::sync::LazyLock<Vec<Row>> = std::sync::LazyLock::new(|| {
    serde_json::from_str::<Table>(include_str!("../data/protocols.json")).map(|t| t.protocols).unwrap_or_default()
});

/// The canonical identity of a protocol folder, and the flavour its name
/// carries after a `prefix` alias (`2-Wire-Encore` → `2-wire`, `Encore`).
/// `TRUNK-*` folders are never protocols; an unknown name is kept as itself.
pub fn canonicalize(folder: &str) -> Option<(Canonical, Option<String>)> {
    let trimmed = folder.trim();
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("trunk-") {
        return None;
    }
    for row in TABLE.iter() {
        if row.prefix {
            if let Some(rest) = lower.strip_prefix(row.alias.as_str()) {
                let flavor_len = rest.trim_start_matches('-').len();
                let flavor = (flavor_len > 0).then(|| trimmed[trimmed.len() - flavor_len..].to_string());
                return Some((Canonical::new(&row.id, &row.name, row.family), flavor));
            }
        } else if lower == row.alias {
            return Some((Canonical::new(&row.id, &row.name, row.family), None));
        }
    }
    Some((unknown(trimmed), None))
}

/// True when a folder name is a protocol the table knows.
pub fn is_known(folder: &str) -> bool {
    let lower = folder.trim().to_ascii_lowercase();
    TABLE.iter().any(|r| if r.prefix { lower.starts_with(r.alias.as_str()) } else { lower == r.alias })
}

fn unknown(folder: &str) -> Canonical {
    let slug: String = folder
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '-' })
        .collect::<String>()
        .trim_matches('-')
        .to_string();
    Canonical { id: slug, name: folder.to_string(), family: Family::Other }
}

/// Read what a vendor manual says. Manuals are Markdown with a
/// `**Type:**` line and `##` sections such as "Trunking notes" and
/// "Talking to the panel".
pub fn digest_manual(text: &str) -> ManualDigest {
    let mut d = ManualDigest::default();
    let mut current: Option<String> = None;
    let mut body: Vec<String> = Vec::new();

    let flush = |d: &mut ManualDigest, heading: &Option<String>, body: &mut Vec<String>| {
        if let Some(h) = heading {
            let text = body.join("\n").trim().to_string();
            let key = h.to_ascii_lowercase();
            if key.contains("trunking") {
                d.trunking_notes = Some(text);
            } else if key.contains("panel") {
                d.panel_notes = Some(text);
            }
        }
        body.clear();
    };

    for line in text.lines() {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix("**Type:**") {
            d.kind = Some(rest.trim().to_string());
            continue;
        }
        if let Some(h) = t.strip_prefix("## ") {
            flush(&mut d, &current, &mut body);
            current = Some(h.trim().to_string());
            d.sections.push(h.trim().to_string());
            continue;
        }
        if t.starts_with("# ") {
            continue;
        }
        if current.is_some() {
            body.push(t.to_string());
        }
    }
    flush(&mut d, &current, &mut body);
    d
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_wire_flavours_collapse_to_one_protocol() {
        for (folder, flavor) in [
            ("2-Wire", None),
            ("2-Wire-Encore", Some("Encore")),
            ("2-Wire-TW", Some("TW")),
            ("2-Wire-Performer", Some("Performer")),
        ] {
            let (c, f) = canonicalize(folder).unwrap();
            assert_eq!(c.id, "2-wire");
            assert_eq!(f.as_deref(), flavor);
        }
    }

    #[test]
    fn trunk_folders_are_not_protocols() {
        assert!(canonicalize("TRUNK-USERS").is_none());
        assert!(canonicalize("TRUNK-CASTER-INTERFACE").is_none());
    }

    #[test]
    fn unknown_folders_are_kept() {
        let (c, _) = canonicalize("Some New Thing").unwrap();
        assert_eq!(c.id, "some-new-thing");
        assert_eq!(c.family, Family::Other);
    }

    #[test]
    fn digest_reads_type_and_sections() {
        let md = "# V - Dante\n\n**Type:** IP audio.\n\n## Talking to the panel\n- keyed\n\n## Trunking notes\nEasy trunk.\n";
        let d = digest_manual(md);
        assert_eq!(d.kind.as_deref(), Some("IP audio."));
        assert_eq!(d.trunking_notes.as_deref(), Some("Easy trunk."));
        assert_eq!(d.panel_notes.as_deref(), Some("- keyed"));
        assert_eq!(d.sections, vec!["Talking to the panel", "Trunking notes"]);
    }
}
