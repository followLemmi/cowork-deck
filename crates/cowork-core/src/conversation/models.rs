//! The models a person chooses from by name. A runtime says them when its process starts,
//! each with the version its short name stands for now, so that a new version is in the
//! list once the runtime has it.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Model {
    /// What its command line takes: `opus`, whichever is the latest of them.
    pub id: String,
    /// For a person: `Opus 5.6`.
    pub name: String,
}

/// Claude Code's answer to being initialized: the latest of each. The earlier ones it has
/// too are left out, and so is its own default, which is a choice of its settings.
pub fn read(m: &Value) -> Option<Vec<Model>> {
    let all = m["response"]["response"]["models"].as_array().filter(|_| m["type"] == "control_response")?;
    let found: Vec<Model> = all.iter().filter(|m| m["overflow"] != true && m["value"] != "default").filter_map(|m| {
        let id = crate::work::roles::named(m["value"].as_str()?).ok().filter(|id| !id.is_empty())?;
        let name = m["displayName"].as_str()?.chars().take(60).collect();
        Some(Model { id, name })
    }).collect();
    (!found.is_empty()).then_some(found)
}

/// How long what is known is taken for so, before it is asked again beside the answer.
const FRESH: Duration = Duration::from_secs(3600);

struct Known {
    models: Vec<Model>,
    asked: Option<Instant>,
    /// The program that was asked, as [`stamp`] tells it.
    of: Option<String>,
}

/// A program's file as it is now: another one after an update, whoever made it.
pub fn stamp(program: &str) -> Option<String> {
    let file = std::fs::canonicalize(program).ok()?;
    let about = std::fs::metadata(&file).ok()?;
    // A package may give its files a time that never changes. When it was put here does.
    #[cfg(unix)]
    let at = { use std::os::unix::fs::MetadataExt; (about.ctime(), about.ctime_nsec()) };
    #[cfg(not(unix))]
    let at = about.modified().ok()?;
    Some(format!("{} {} {at:?}", file.display(), about.len()))
}

pub struct Models {
    path: PathBuf,
    known: Mutex<Known>,
}

impl Models {
    pub fn open(path: PathBuf) -> Models {
        let read = std::fs::read_to_string(&path).ok().and_then(|s| serde_json::from_str(&s).ok());
        Models { path, known: Mutex::new(Known { models: read.unwrap_or_default(), asked: None, of: None }) }
    }

    pub fn note(&self, models: Vec<Model>) {
        let mut known = self.known.lock().unwrap_or_else(PoisonError::into_inner);
        known.asked = Some(Instant::now());
        if known.models != models {
            if let Ok(body) = serde_json::to_string(&models) {
                // Without it they are asked for again after a restart.
                let _ = crate::store::Store::write_atomic(&self.path, &body);
            }
            known.models = models;
        }
    }

    /// What there is to choose from. Waits for the runtime if nothing is known at
    /// all, or what is known was said by another version of it.
    pub fn get(self: &Arc<Self>, of: Option<String>, find: impl FnOnce() -> Option<Vec<Model>> + Send + 'static) -> Vec<Model> {
        let (models, same) = {
            let mut known = self.known.lock().unwrap_or_else(PoisonError::into_inner);
            let same = known.of == of;
            if same && known.asked.is_some_and(|at| at.elapsed() < FRESH) {
                return known.models.clone();
            }
            known.asked = Some(Instant::now());
            known.of = of;
            (known.models.clone(), same)
        };
        let all = self.clone();
        let ask = move || if let Some(found) = find() { all.note(found) };
        if models.is_empty() || !same {
            ask();
            return self.known.lock().unwrap_or_else(PoisonError::into_inner).models.clone();
        }
        std::thread::spawn(ask);
        models
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_latest_of_each_is_kept_by_the_name_that_stays() {
        let said = json!({ "type": "control_response", "response": { "response": { "models": [
            { "value": "default", "displayName": "Default (recommended)" },
            { "value": "opus", "displayName": "Opus 5.6" },
            { "value": "claude-opus-5-5", "displayName": "Opus 5.5", "overflow": true },
            { "value": "--dangerous", "displayName": "No name" },
            { "value": "haiku", "displayName": "Haiku 5.5" },
        ] } } });
        let found = read(&said).unwrap();
        assert_eq!(found.iter().map(|m| (m.id.as_str(), m.name.as_str())).collect::<Vec<_>>(), [("opus", "Opus 5.6"), ("haiku", "Haiku 5.5")]);
        assert_eq!(read(&json!({ "type": "control_response", "response": { "response": {} } })), None, "an older one does not say");

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("models.json");
        Models::open(path.clone()).note(found.clone());
        assert_eq!(Models::open(path).known.lock().unwrap().models, found);
    }

    #[test]
    fn an_update_is_asked_at_once_and_the_same_one_is_not() {
        let dir = tempfile::tempdir().unwrap();
        let one = |name: &str| vec![Model { id: "opus".into(), name: name.into() }];
        let path = dir.path().join("models.json");
        let all = Arc::new(Models::open(path.clone()));
        let get = |all: &Arc<Models>, of: &str, said: Option<&str>| {
            let said = said.map(one);
            all.get(Some(of.into()), move || said)
        };
        assert_eq!(get(&all, "1", Some("Opus 5.5")), one("Opus 5.5"));
        assert_eq!(get(&all, "1", Some("not asked")), one("Opus 5.5"));
        assert_eq!(get(&all, "2", Some("Opus 5.6")), one("Opus 5.6"));
        assert_eq!(get(&all, "3", None), one("Opus 5.6"), "one that does not answer takes nothing away");
        // It may have been updated while nobody was here to see.
        assert_eq!(get(&Arc::new(Models::open(path)), "4", Some("Opus 6")), one("Opus 6"));
    }

    #[cfg(unix)]
    #[test]
    fn an_updated_program_is_another_one() {
        let dir = tempfile::tempdir().unwrap();
        let [old, new, link] = ["1", "2", "claude"].map(|n| dir.path().join(n));
        std::fs::write(&old, "same").unwrap();
        std::fs::write(&new, "same").unwrap();
        std::os::unix::fs::symlink(&old, &link).unwrap();
        let of = || stamp(link.to_str().unwrap());
        let before = of();
        assert!(before.is_some());
        assert_eq!(of(), before);
        std::fs::remove_file(&link).unwrap();
        std::os::unix::fs::symlink(&new, &link).unwrap();
        assert_ne!(of(), before);
        std::fs::remove_file(&link).unwrap();
        assert_eq!(of(), None);
    }
}
