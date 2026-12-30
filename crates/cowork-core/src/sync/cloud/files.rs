//! Which files travel through the vault, and what of each.
//!
//! What is not named here stays, so a file added to the config directory later stays
//! until somebody says otherwise. The git sync has a list of its own
//! (`sync::manifest`), which also carried the journal of runs. Nothing reads another
//! machine's journal, so here it is not sent.

use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::Path;

/// How two versions of a file become one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Lines,
    Json,
    /// Prose, of which both versions are kept.
    Note,
    /// A piece of a conversation, which one machine alone writes.
    Talk,
}

/// Where the conversations of other machines are kept, in their project's folder or, for
/// those about none, at the top.
pub const FOLDER: &str = "Talks";

/// The session a path is a piece of the conversation of.
pub fn talk(path: &str) -> Option<&str> {
    let parts: Vec<&str> = path.split('/').collect();
    let ([FOLDER, session, name] | [_, FOLDER, session, name]) = parts[..] else { return None };
    let good = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric());
    let piece = name == "talk.json" || name.strip_suffix(".jsonl").is_some_and(good);
    (piece && good(session)).then_some(session)
}

/// What a path under the config directory is, if it may travel.
pub fn kind(path: &str) -> Option<Kind> {
    let parts: Vec<&str> = path.split('/').collect();
    // It becomes a path on every machine, so nothing in it may lead elsewhere.
    if parts.iter().any(|p| p.is_empty() || p.starts_with('.') || p.contains(['\\', '\0'])) {
        return None;
    }
    if talk(path).is_some() {
        return Some(Kind::Talk);
    }
    let md = |p: &str| p.ends_with(".md");
    match parts[..] {
        ["plans.json"] => Some(Kind::Json),
        ["scenarios", s] => s.ends_with(".json").then_some(Kind::Json),
        ["Diaries", _, "room.json"] => Some(Kind::Json),
        ["Diaries", _, d] => md(d).then_some(Kind::Lines),
        ["Diaries" | "scenarios" | FOLDER | "runs" | "conversations" | "browser" | "bin" | "run", ..] => None,
        [_, "workspace.json"] => Some(Kind::Json),
        [_, "Facts.md"] => Some(Kind::Lines),
        [_, "Sessions", .., n] => md(n).then_some(Kind::Note),
        _ => None,
    }
}

/// The project a file belongs to by where it is.
pub fn project(path: &str) -> Option<&str> {
    match path.split_once('/') {
        Some((first, _)) if !matches!(first, "Diaries" | "scenarios" | FOLDER) => Some(first),
        _ => None,
    }
}

/// The project a file belongs to by where it is, or by what a scenario says.
pub fn owner(path: &str, text: &str) -> Option<String> {
    if path.starts_with("scenarios/") {
        let of: Value = serde_json::from_str(text).ok()?;
        return of.get("workspaceId").and_then(Value::as_str).map(str::to_string);
    }
    project(path).map(str::to_string)
}

/// Whether a file is of no project. Those travel between machines that share all they
/// have, since nobody chose them otherwise. A lesson says itself whose it is.
pub fn loose(path: &str, text: &str) -> bool {
    path == "plans.json" || path.starts_with(&format!("{FOLDER}/")) || path.starts_with("scenarios/") && owner(path, text).is_none()
}

/// The projects whose own files travel, and what the others are called.
#[derive(Debug, Clone, Default)]
pub struct Choice {
    pub on: BTreeSet<String>,
    /// The names of those that do not, which is how a lesson says whose it is.
    pub off: BTreeSet<String>,
}

impl Choice {
    /// Whether this line of a file is not to leave this machine.
    pub fn hides(&self, path: &str, line: &str) -> bool {
        // `- 2026-12-28 | shop | high | …`, as `memory::corpus::DiaryEntry` writes it.
        path.starts_with("Diaries/") && line.split(" | ").nth(1).is_some_and(|name| self.off.contains(name.trim()))
    }

    /// What of `text` may leave this machine, if anything.
    pub fn sends(&self, path: &str, text: &str) -> Option<String> {
        if path.starts_with("scenarios/") && serde_json::from_str::<Value>(text).is_err() {
            return None;
        }
        if owner(path, text).is_some_and(|p| !self.on.contains(&p)) {
            return None;
        }
        if !text.lines().any(|l| self.hides(path, l)) {
            return Some(text.into());
        }
        Some(text.lines().filter(|l| !self.hides(path, l)).map(|l| format!("{l}\n")).collect())
    }
}

/// As much text as one file may have to travel.
pub const LARGEST: usize = 1_000_000;

/// The files under a config directory that may travel.
#[derive(Debug, Default)]
pub struct Found {
    pub texts: BTreeMap<String, String>,
    /// Those that are there and cannot: too large, or not text.
    pub odd: BTreeSet<String>,
}

/// One that cannot be read is an error, since a file that seems gone would be deleted
/// everywhere.
pub fn scan(root: &Path) -> io::Result<Found> {
    let mut found = Found::default();
    walk(root, "", 0, &mut found)?;
    Ok(found)
}

fn walk(dir: &Path, at: &str, deep: usize, found: &mut Found) -> io::Result<()> {
    // The deepest that travels is a note in its month.
    if deep > 6 {
        return Ok(());
    }
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let Ok(name) = entry.file_name().into_string() else { continue };
        let path = if at.is_empty() { name.clone() } else { format!("{at}/{name}") };
        let kind_of = entry.file_type()?;
        // Not through a link, which may lead out of here.
        if kind_of.is_dir() {
            // Those that came are read by whoever shows them, and are not written here.
            let skip = name.starts_with('.') || deep <= 1 && name == FOLDER || deep == 0 && matches!(name.as_str(), "bin" | "browser" | "conversations" | "run" | "runs");
            if !skip {
                walk(&entry.path(), &path, deep + 1, found)?;
            }
        } else if kind_of.is_file() && kind(&path).is_some() {
            match std::fs::read(entry.path()) {
                Ok(bytes) => match String::from_utf8(bytes) {
                    Ok(text) if text.len() <= LARGEST => { found.texts.insert(path, text); }
                    _ => { found.odd.insert(path); }
                },
                // It went between the two looks.
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => return Err(io::Error::new(e.kind(), format!("{path}: {e}"))),
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_is_named_travels() {
        for (path, is) in [
            ("plans.json", Kind::Json), ("scenarios/a.json", Kind::Json),
            ("ws/workspace.json", Kind::Json), ("ws/Facts.md", Kind::Lines), ("ws/Sessions/2026-12/28 note.md", Kind::Note),
            ("Diaries/reviewer/2026-12.md", Kind::Lines), ("Diaries/reviewer/room.json", Kind::Json),
            ("ws/Talks/01ABC/talk.json", Kind::Talk), ("ws/Talks/01ABC/0000.jsonl", Kind::Talk), ("Talks/01ABC/talk.json", Kind::Talk),
        ] {
            assert_eq!(kind(path), Some(is), "{path}");
        }
        for path in [
            "workspaces.json", "identity.json", "device.key", "jira-accounts.json", "relay.json", "hosts.json", ".sync/state.json", "runs.jsonl",
            "runs/m/runs.jsonl", "conversations/a/Facts.md", "browser/ws/workspace.json", "ws/Sessions/a.txt", "ws/other.md",
            "../x/Facts.md", "ws/Sessions/../../../.bashrc.md", "/etc/Facts.md", "ws//Sessions/a.md", "ws/Sessions/.hidden.md", "ws\\x/Facts.md", "",
            "ws/Talks/a.json", "ws/Talks/../talk.json", "ws/Talks/01ABC/other.json", "ws/a/Talks/01ABC/talk.json", "Talks/Facts.md",
        ] {
            assert_eq!(kind(path), None, "{path}");
        }
    }

    #[test]
    fn what_is_of_no_project_is_told_apart() {
        for (path, text, is) in [
            ("plans.json", "{}", true), ("scenarios/1.json", "{}", true), ("Talks/01A/talk.json", "{}", true),
            ("scenarios/1.json", "{\"workspaceId\":\"shop\"}", false), ("shop/Facts.md", "", false), ("shop/Talks/01A/talk.json", "{}", false), ("Diaries/r/2026-12.md", "", false),
        ] {
            assert_eq!(loose(path, text), is, "{path}");
        }
    }

    #[test]
    fn a_project_that_was_not_chosen_leaves_nothing() {
        let choice = Choice { on: ["shop".to_string()].into(), off: ["secret".to_string()].into() };
        assert_eq!(choice.sends("shop/Facts.md", "- a\n"), Some("- a\n".into()));
        assert_eq!(choice.sends("other/Facts.md", "- a\n"), None);
        assert_eq!(choice.sends("scenarios/1.json", "{\"workspaceId\":\"other\"}"), None);
        assert!(choice.sends("scenarios/1.json", "{\"workspaceId\":\"shop\"}").is_some() && choice.sends("scenarios/1.json", "{}").is_some());
        let diary = "# 2026-12\n\n- 2026-12-01 | shop | low | c | a | b\n- 2026-12-02 | secret | low | c | a | b\n";
        assert_eq!(choice.sends("Diaries/r/2026-12.md", diary), Some("# 2026-12\n\n- 2026-12-01 | shop | low | c | a | b\n".into()));
    }
}
