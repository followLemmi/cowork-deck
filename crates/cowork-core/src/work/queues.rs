//! Issues that a person chose and started together (ADR-0030). One is worked on at a
//! time, or two or three where the person said so at that start; the next begins when
//! one before it has a pull request. Each is a planned task until it is its turn.

use crate::store::Store;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::{Mutex, PoisonError};

/// The most that may be at work at once out of one start.
pub const MOST_AT_ONCE: usize = 3;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Queue {
    pub id: String,
    pub at_once: usize,
    /// The person paused it.
    #[serde(default)]
    pub held: bool,
    /// Those that were begun too, in the order they were chosen in.
    pub tasks: Vec<String>,
    /// Why the next one could not begin, the last time it was tried.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
}

pub struct Queues {
    path: PathBuf,
    all: Mutex<Vec<Queue>>,
}

impl Queues {
    pub fn open(path: PathBuf) -> Queues {
        let read = match std::fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| e.to_string()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(e) => Err(e.to_string()),
        };
        // What was to start then waits for the person, as any planned task does.
        let all = read.unwrap_or_else(|e| { eprintln!("warning: could not read {} ({e})", path.display()); Vec::new() });
        Queues { path, all: Mutex::new(all) }
    }

    pub fn list(&self) -> Vec<Queue> {
        self.all.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    pub fn add(&self, at_once: usize, tasks: Vec<String>) -> Result<Queue, String> {
        let queue = Queue { id: ulid::Ulid::generate().to_string(), at_once: at_once.clamp(1, MOST_AT_ONCE), held: false, tasks, why: None };
        self.change(|all| all.push(queue.clone()))?;
        Ok(queue)
    }

    pub fn with(&self, id: &str, how: impl FnOnce(&mut Queue)) -> Result<(), String> {
        let mut found = false;
        self.change(|all| if let Some(q) = all.iter_mut().find(|q| q.id == id) { found = true; how(q) })?;
        found.then_some(()).ok_or_else(|| "there is no such queue any more".into())
    }

    /// A queue with nothing left to begin is over.
    pub fn over(&self, id: &str) -> Result<(), String> {
        self.change(|all| all.retain(|q| q.id != id))
    }

    pub fn forget_task(&self, task: &str) {
        if self.list().iter().any(|q| q.tasks.iter().any(|t| t == task)) {
            let _ = self.change(|all| all.iter_mut().for_each(|q| q.tasks.retain(|t| t != task)));
        }
    }

    fn change(&self, how: impl FnOnce(&mut Vec<Queue>)) -> Result<(), String> {
        let mut all = self.all.lock().unwrap_or_else(PoisonError::into_inner);
        let mut next = all.clone();
        how(&mut next);
        if next != *all {
            let text = serde_json::to_string_pretty(&next).map_err(|e| e.to_string())?;
            Store::write_atomic(&self.path, &text).map_err(|e| format!("could not write the queue down ({e})"))?;
            *all = next;
        }
        Ok(())
    }
}
