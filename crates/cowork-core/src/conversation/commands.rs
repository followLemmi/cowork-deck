//! What can be written after a slash, by the project it was heard in. A runtime says it
//! when its process starts, and a person writes when none runs yet.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Mutex, PoisonError};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Command {
    pub name: String,
    pub about: String,
    /// What it takes, in the runtime's words.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub takes: String,
}

/// How much is kept of what one says about itself.
const ABOUT: usize = 300;

/// Claude Code's own that are of use here. The others change what the deck decides,
/// belong to its terminal, or cost money beyond the plan. A person may still write them.
const OWN: [&str; 12] = [
    "compact", "context", "usage", "recap", "code-review", "security-review", "simplify", "verify", "run", "debug", "deep-research", "init",
];

/// Claude Code's answer to being initialized.
pub fn read(m: &Value) -> Option<Vec<Command>> {
    let all = m["response"]["response"]["commands"].as_array().filter(|_| m["type"] == "control_response")?;
    let cut = |v: &Value| v.as_str().unwrap_or_default().chars().take(ABOUT).collect::<String>();
    let mut found: Vec<Command> = all.iter().filter_map(|c| {
        let name = c["name"].as_str().filter(|n| !n.is_empty() && !n.starts_with("mcp__") && !n.contains(char::is_whitespace))?;
        let wanted = c["builtin"] != true || OWN.contains(&name);
        wanted.then(|| Command { name: name.into(), about: cut(&c["description"]), takes: cut(&c["argumentHint"]) })
    }).collect();
    found.sort_by_key(|c| OWN.iter().position(|o| *o == c.name).unwrap_or(OWN.len()));
    Some(found)
}

/// By runtime and project.
type Heard = BTreeMap<String, Vec<Command>>;

pub struct Commands {
    path: PathBuf,
    heard: Mutex<Heard>,
}

impl Commands {
    pub fn open(path: PathBuf) -> Commands {
        let read = std::fs::read_to_string(&path).ok().and_then(|s| serde_json::from_str(&s).ok());
        Commands { path, heard: Mutex::new(read.unwrap_or_default()) }
    }

    fn key(runtime: &str, workspace: Option<&str>) -> String {
        format!("{runtime} {}", workspace.unwrap_or_default())
    }

    pub fn note(&self, runtime: &str, workspace: Option<&str>, commands: Vec<Command>) {
        let mut heard = self.heard.lock().unwrap_or_else(PoisonError::into_inner);
        let was = heard.insert(Self::key(runtime, workspace), commands.clone());
        if was.as_ref() != Some(&commands) {
            if let Ok(body) = serde_json::to_string(&*heard) {
                // Without it they are heard again with the next process.
                let _ = crate::store::Store::write_atomic(&self.path, &body);
            }
        }
    }

    /// Those of the project. Where none was heard yet, what the runtime has everywhere.
    pub fn of(&self, runtime: &str, workspace: Option<&str>) -> Vec<Command> {
        let heard = self.heard.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(own) = heard.get(&Self::key(runtime, workspace)) {
            return own.clone();
        }
        let begins = format!("{runtime} ");
        let any = heard.iter().find(|(k, _)| k.starts_with(&begins)).map(|(_, c)| c.as_slice()).unwrap_or_default();
        any.iter().filter(|c| OWN.contains(&c.name.as_str())).cloned().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn what_is_of_use_is_kept_by_project_and_across_a_restart() {
        let said = json!({ "type": "control_response", "response": { "subtype": "success", "request_id": "first", "response": { "commands": [
            { "name": "release", "description": "Ours", "argumentHint": "<version>" },
            { "name": "clear", "description": "Start over", "builtin": true },
            { "name": "mcp__a__b", "description": "" },
            { "name": "compact", "description": "я".repeat(400), "builtin": true },
        ] } } });
        let found = read(&said).unwrap();
        assert_eq!(found.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["compact", "release"]);
        // Characters, and not bytes.
        assert_eq!(found[0].about.chars().count(), ABOUT);
        assert_eq!(read(&json!({ "type": "control_response", "response": { "response": {} } })), None);

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("commands.json");
        Commands::open(path.clone()).note("claude", Some("shop"), found.clone());
        let again = Commands::open(path);
        assert_eq!(again.of("claude", Some("shop")), found);
        assert_eq!(again.of("claude", Some("other")).iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["compact"]);
        assert_eq!(again.of("codex", Some("shop")), []);
    }
}
