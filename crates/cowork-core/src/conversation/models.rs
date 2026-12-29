//! The models a person chooses from by name. A runtime says them when its process starts,
//! each with the version its short name stands for now, so that a new version is in the
//! list once the runtime has it.

use super::runtime::Runtime;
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
}

pub struct Models {
    path: PathBuf,
    known: Mutex<Known>,
}

impl Models {
    pub fn open(path: PathBuf) -> Models {
        let read = std::fs::read_to_string(&path).ok().and_then(|s| serde_json::from_str(&s).ok());
        Models { path, known: Mutex::new(Known { models: read.unwrap_or_default(), asked: None }) }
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

    /// What there is to choose from. Waits for the runtime only if nothing is known at all.
    pub fn get(self: &Arc<Self>, runtime: Arc<dyn Runtime>) -> Vec<Model> {
        let models = {
            let mut known = self.known.lock().unwrap_or_else(PoisonError::into_inner);
            if known.asked.is_some_and(|at| at.elapsed() < FRESH) {
                return known.models.clone();
            }
            known.asked = Some(Instant::now());
            known.models.clone()
        };
        let all = self.clone();
        let ask = move || if let Some(found) = runtime.models() { all.note(found) };
        if models.is_empty() {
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
}
