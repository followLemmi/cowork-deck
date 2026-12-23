//! Goals: what several tasks add up to (ADR-0027), made from a chat's plan
//! (ADR-0029). A goal keeps its tasks in the order they are to be done, and a
//! summary of the discussion they came out of, which each of them starts from.
//!
//! An item of a tracker that has parts is a goal too, once one of them is begun
//! (ADR-0030). What it is called and how far it has got is the tracker's to say.

use crate::store::Store;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, PoisonError};

/// An item of a tracker, as plans name one: by its site and its key there.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Item {
    pub site: String,
    pub key: String,
    #[serde(skip)]
    pub title: String,
    pub url: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Goal {
    pub id: String,
    pub title: String,
    /// Where it was made. The tasks of a tracker's item can be in others.
    pub workspace_id: String,
    /// The chat whose plan it is.
    pub chat: Option<String>,
    pub created_ms: i64,
    /// Its tasks, in the order they are to be done.
    pub tasks: Vec<String>,
    /// What the discussion settled, as the cheap model put it. `None` until it has
    /// answered, or when it could not.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    /// The person paused it: its next task waits for them.
    #[serde(default)]
    pub held: bool,
    /// What it is in a tracker. `None` for one that a chat's plan made.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item: Option<Item>,
}

pub struct Goals {
    dir: PathBuf,
    all: Mutex<BTreeMap<String, Goal>>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Goals {
    pub fn open(dir: PathBuf) -> Goals {
        let files = std::fs::read_dir(&dir).into_iter().flatten().flatten().map(|f| f.path());
        let all = files.filter(|p| p.extension().is_some_and(|e| e == "json")).filter_map(|p| {
            let read = std::fs::read_to_string(&p).map_err(|e| e.to_string())
                .and_then(|s| serde_json::from_str::<Goal>(&s).map_err(|e| e.to_string()));
            let goal = read.inspect_err(|e| eprintln!("warning: could not read {} ({e})", p.display())).ok()?;
            Some((goal.id.clone(), goal))
        }).collect();
        Goals { dir, all: Mutex::new(all) }
    }

    /// Oldest first.
    pub fn list(&self) -> Vec<Goal> {
        lock(&self.all).values().cloned().collect()
    }

    pub fn get(&self, id: &str) -> Option<Goal> {
        lock(&self.all).get(id).cloned()
    }

    pub fn add(&self, title: String, workspace_id: String, chat: Option<String>, tasks: Vec<String>) -> Result<Goal, String> {
        let goal = Goal {
            id: ulid::Ulid::generate().to_string(),
            title,
            workspace_id,
            chat,
            created_ms: chrono::Utc::now().timestamp_millis(),
            tasks,
            summary: None,
            held: false,
            item: None,
        };
        self.save(&goal)?;
        lock(&self.all).insert(goal.id.clone(), goal.clone());
        Ok(goal)
    }

    /// The goal that an item of a tracker is, if anything of it was begun.
    pub fn of_item(&self, site: &str, key: &str) -> Option<Goal> {
        lock(&self.all).values().find(|g| g.item.as_ref().is_some_and(|i| i.site == site && i.key == key)).cloned()
    }

    /// Put tasks under an item of a tracker, which is a goal from then on.
    pub fn gather(&self, item: Item, workspace_id: String, tasks: Vec<String>) -> Result<Goal, String> {
        let mut all = lock(&self.all);
        let had = all.values().find(|g| g.item.as_ref().is_some_and(|i| i.site == item.site && i.key == item.key)).cloned();
        let mut goal = had.unwrap_or_else(|| Goal {
            id: ulid::Ulid::generate().to_string(), title: String::new(), workspace_id, chat: None,
            created_ms: chrono::Utc::now().timestamp_millis(), tasks: Vec::new(), summary: None, held: false, item: None,
        });
        goal.title.clone_from(&item.title);
        goal.item = Some(item);
        for task in tasks {
            if !goal.tasks.contains(&task) {
                goal.tasks.push(task);
            }
        }
        self.save(&goal)?;
        all.insert(goal.id.clone(), goal.clone());
        Ok(goal)
    }

    /// One more task, after the others.
    pub fn join(&self, id: &str, task: &str) -> Result<(), String> {
        self.change(id, |g| g.tasks.push(task.to_string()))
    }

    pub fn hold(&self, id: &str, held: bool) -> Result<(), String> {
        self.change(id, |g| g.held = held)
    }

    pub fn summarised(&self, id: &str, summary: String) -> Result<(), String> {
        self.change(id, |g| g.summary = Some(summary))
    }

    /// A task is gone: it is no longer among the goal's.
    pub fn forget_task(&self, task: &str) {
        let ids: Vec<String> = lock(&self.all).values().filter(|g| g.tasks.iter().any(|t| t == task)).map(|g| g.id.clone()).collect();
        for id in ids {
            let _ = self.change(&id, |g| g.tasks.retain(|t| t != task));
        }
    }

    fn change(&self, id: &str, how: impl FnOnce(&mut Goal)) -> Result<(), String> {
        let mut all = lock(&self.all);
        let goal = all.get_mut(id).ok_or("there is no such goal")?;
        let mut changed = goal.clone();
        how(&mut changed);
        self.save(&changed)?;
        *goal = changed;
        Ok(())
    }

    fn save(&self, goal: &Goal) -> Result<(), String> {
        let saved = std::fs::create_dir_all(&self.dir).and_then(|()| {
            Store::write_atomic(&self.dir.join(format!("{}.json", goal.id)), &serde_json::to_string_pretty(goal)?)
        });
        saved.map_err(|e| format!("could not write the goal down ({e})"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_goal_keeps_its_tasks_in_order_and_its_summary_across_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let goals = Goals::open(dir.path().to_path_buf());
        let goal = goals.add("Refunds".into(), "w".into(), Some("c".into()), vec!["a".into(), "b".into(), "c".into()]).unwrap();
        goals.summarised(&goal.id, "Refunds are retried once.".into()).unwrap();
        goals.forget_task("b");
        let again = Goals::open(dir.path().to_path_buf()).get(&goal.id).unwrap();
        assert_eq!(again.tasks, ["a", "c"]);
        assert_eq!(again.summary.as_deref(), Some("Refunds are retried once."));
    }

    #[test]
    fn an_item_of_a_tracker_is_one_goal_whatever_projects_its_parts_are_in() {
        let dir = tempfile::tempdir().unwrap();
        let goals = Goals::open(dir.path().to_path_buf());
        let item = |title: &str| Item { site: "acme.atlassian.net".into(), key: "SHOP-1".into(), title: title.into(), url: "https://acme.atlassian.net/browse/SHOP-1".into() };
        let one = goals.gather(item("Pay by card"), "w".into(), vec!["a".into()]).unwrap();
        let two = goals.gather(item("Pay by any card"), "v".into(), vec!["a".into(), "b".into()]).unwrap();
        assert_eq!((one.id, two.tasks.len(), two.title.as_str()), (two.id.clone(), 2, "Pay by any card"));
        let again = Goals::open(dir.path().to_path_buf()).of_item("acme.atlassian.net", "SHOP-1").unwrap();
        assert_eq!((again.id, again.workspace_id.as_str()), (two.id, "w"));
        assert!(goals.of_item("other.atlassian.net", "SHOP-1").is_none());
    }
}
