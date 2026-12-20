//! Tasks: pieces of work with a result, each with a copy of its project and a branch
//! of its own (ADR-0027). Not [`crate::tasks`], which are the cards in a tracker.
//!
//! What is here is the record and the copy. Who works on a task is a conversation,
//! which names it, and [`crate::conversation`] starts and ends those.
//!
//! # Locks
//!
//! Making a copy of a large project takes minutes. So each task has two locks: `hands`
//! for whoever does something to its copy, and one for the record, which is never held
//! for long, so that a list of tasks never waits.

pub mod copy;

use crate::store::Store;
use copy::Standing;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Copy {
    /// The repository it is a copy of.
    pub project: String,
    pub path: String,
    /// The folder in it the workspace is, with a slash at the end, or nothing.
    pub inside: String,
    /// As it was last seen: an agent may rename it.
    pub branch: String,
    /// What the branch started from, and `None` until it has.
    pub base: Option<String>,
}

impl Copy {
    /// Where an agent works.
    pub fn folder(&self) -> String {
        let path = Path::new(&self.path);
        if self.inside.is_empty() { path.into() } else { path.join(&self.inside) }.to_string_lossy().into_owned()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Task {
    pub id: String,
    pub title: String,
    pub workspace_id: String,
    pub started_ms: i64,
    /// When it was finished, if it is.
    pub done_ms: Option<i64>,
    /// The chat it came out of.
    pub chat: Option<String>,
    pub copy: Copy,
}

struct Entry {
    task: Mutex<Task>,
    hands: Mutex<()>,
}

pub struct Tasks {
    dir: PathBuf,
    all: Mutex<BTreeMap<String, Arc<Entry>>>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

fn gone() -> String {
    "there is no such task".into()
}

impl Tasks {
    pub fn open(dir: PathBuf) -> Tasks {
        let files = std::fs::read_dir(&dir).into_iter().flatten().flatten().map(|f| f.path());
        let all = files.filter(|p| p.extension().is_some_and(|e| e == "json")).filter_map(|p| {
            let read = std::fs::read_to_string(&p).map_err(|e| e.to_string())
                .and_then(|s| serde_json::from_str::<Task>(&s).map_err(|e| e.to_string()));
            // Left where it is: it may be of a later release.
            let task = read.inspect_err(|e| eprintln!("warning: could not read {} ({e})", p.display())).ok()?;
            Some((task.id.clone(), Entry::of(task)))
        }).collect();
        Tasks { dir, all: Mutex::new(all) }
    }

    /// Oldest first, which is the order of their ids.
    pub fn list(&self) -> Vec<Task> {
        lock(&self.all).values().map(|e| lock(&e.task).clone()).collect()
    }

    pub fn get(&self, id: &str) -> Result<Task, String> {
        Ok(lock(&self.entry(id)?.task).clone())
    }

    fn entry(&self, id: &str) -> Result<Arc<Entry>, String> {
        lock(&self.all).get(id).cloned().ok_or_else(gone)
    }

    fn save(&self, task: &Task) -> Result<(), String> {
        let saved = std::fs::create_dir_all(&self.dir).and_then(|()| {
            Store::write_atomic(&self.path(&task.id), &serde_json::to_string_pretty(task)?)
        });
        saved.map_err(|e| format!("could not write the task down ({e})"))
    }

    fn path(&self, id: &str) -> PathBuf {
        self.dir.join(format!("{id}.json"))
    }

    /// Note down a new task. Its copy is made when somebody is to work in it.
    pub fn add(&self, title: String, workspace_id: String, project: &Path, chat: Option<String>) -> Result<Task, String> {
        let id = ulid::Ulid::generate().to_string();
        // One at a time, so that no two are given the same folder.
        let mut all = lock(&self.all);
        let taken: Vec<String> = all.values().map(|e| lock(&e.task).copy.path.clone()).collect();
        let copy = copy::plan(project, &title, &id, &taken)?;
        let started_ms = chrono::Utc::now().timestamp_millis();
        let task = Task { id: id.clone(), title, workspace_id, started_ms, done_ms: None, chat, copy };
        self.save(&task)?;
        all.insert(id, Entry::of(task.clone()));
        Ok(task)
    }

    /// Somebody is to work on it: have its copy there, and have it open again if it
    /// was finished. Says what a person should know of a copy that was made. Blocks.
    pub fn take_up(&self, id: &str, env: &[(String, String)]) -> Result<Option<String>, String> {
        let entry = self.entry(id)?;
        let _hands = lock(&entry.hands);
        // It may have been removed while the hands were busy.
        self.entry(id)?;
        let mut task = lock(&entry.task).clone();
        let before = task.clone();
        let said = copy::make(&mut task.copy, env)?;
        task.done_ms = None;
        if task != before {
            self.save(&task)?;
            *lock(&entry.task) = task;
        }
        Ok(said)
    }

    pub fn look(&self, id: &str) -> Result<Standing, String> {
        copy::look(&self.get(id)?.copy)
    }

    /// Set it down as done, and delete its copy unless there are changes in it that
    /// are not committed. `free` sees to it that nobody is at work in it, or refuses.
    pub fn finish(&self, id: &str, free: impl FnOnce() -> Result<(), String>) -> Result<Standing, String> {
        let entry = self.entry(id)?;
        // Whoever begins to work from here on waits in `take_up`, and has the copy made
        // again.
        let _hands = lock(&entry.hands);
        free()?;
        let mut task = lock(&entry.task).clone();
        let mut standing = copy::look(&task.copy)?;
        // To find it again by.
        task.copy.branch = standing.branch.clone();
        task.done_ms = Some(chrono::Utc::now().timestamp_millis());
        self.save(&task)?;
        *lock(&entry.task) = task.clone();
        if standing.here && standing.uncommitted == 0 {
            copy::remove(&task.copy)?;
            standing.here = false;
        }
        Ok(standing)
    }

    /// Forget it and delete its copy. With changes that are not committed only if
    /// they are `meant` to go too. A branch with commits of its own stays. `free` as with
    /// [`Tasks::finish`], and not called when there is something to lose.
    pub fn remove(&self, id: &str, meant: bool, free: impl FnOnce() -> Result<(), String>) -> Result<(), String> {
        let entry = self.entry(id)?;
        let _hands = lock(&entry.hands);
        let mut copy = lock(&entry.task).copy.clone();
        // A project that is gone holds nothing that could be lost.
        let there = Path::new(&copy.project).is_dir();
        let look = || match copy::look(&copy)? {
            standing if standing.uncommitted > 0 && !meant => Err(UNCOMMITTED.to_string()),
            standing => Ok(standing),
        };
        if there {
            look()?;
        }
        free()?;
        if there {
            // Once more, now that nobody adds to it.
            let standing = look()?;
            copy.branch = standing.branch;
            copy::remove(&copy)?;
            if standing.commits == 0 && copy.base.is_some() {
                copy::drop_branch(&copy)?;
            }
        }
        match std::fs::remove_file(self.path(id)) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(format!("could not remove it ({e})")),
            _ => {}
        }
        lock(&self.all).remove(id);
        Ok(())
    }
}

/// What [`Tasks::remove`] says when it was not meant.
pub const UNCOMMITTED: &str = "Its copy has changes that are not committed.";

impl Entry {
    fn of(task: Task) -> Arc<Entry> {
        Arc::new(Entry { task: Mutex::new(task), hands: Mutex::new(()) })
    }
}

#[cfg(test)]
mod tests {
    use super::copy::tests::{commit, project, run};
    use super::*;

    fn tasks(dir: &Path) -> Tasks {
        Tasks::open(dir.join("config/work"))
    }

    #[test]
    fn a_finished_task_leaves_its_branch_and_can_be_taken_up_again() {
        let (dir, shop) = project();
        let all = tasks(dir.path());
        let task = all.add("Fix".into(), "w".into(), &shop.join("api"), None).unwrap();
        assert!(all.take_up(&task.id, &[]).unwrap().is_some());
        let path = PathBuf::from(&task.copy.path);
        assert!(task.copy.folder().ends_with("shop-tasks/fix/api/"));
        run(&path, &["switch", "-q", "-c", "better"]);
        std::fs::write(path.join("b.txt"), "b").unwrap();

        assert!(all.finish(&task.id, || Ok(())).unwrap().here, "not with changes in it");
        assert!(path.exists() && all.get(&task.id).unwrap().done_ms.is_some());
        commit(&path, "work");
        assert!(!all.finish(&task.id, || Ok(())).unwrap().here);
        assert!(!path.exists());

        let again = tasks(dir.path());
        assert_eq!(again.list(), all.list());
        again.take_up(&task.id, &[]).unwrap();
        assert!(path.join("b.txt").exists());
        assert_eq!(again.get(&task.id).unwrap().done_ms, None);
    }

    #[test]
    fn removing_one_loses_no_work_unasked() {
        let (dir, shop) = project();
        let all = tasks(dir.path());
        let add = |title: &str| {
            let task = all.add(title.into(), "w".into(), &shop, None).unwrap();
            all.take_up(&task.id, &[]).unwrap();
            task
        };
        let branches = || run(&shop, &["branch", "--format=%(refname:short)"]);

        let nothing = add("nothing");
        all.remove(&nothing.id, false, || Ok(())).unwrap();
        assert_eq!(branches(), "trunk");

        let some = add("some");
        std::fs::write(Path::new(&some.copy.path).join("b.txt"), "b").unwrap();
        assert_eq!(all.remove(&some.id, false, || Ok(())), Err(UNCOMMITTED.into()));
        commit(Path::new(&some.copy.path), "work");
        std::fs::write(Path::new(&some.copy.path).join("c.txt"), "c").unwrap();
        all.remove(&some.id, true, || Ok(())).unwrap();
        assert!(!Path::new(&some.copy.path).exists());
        assert_eq!(branches(), "some\ntrunk", "what was committed stays");
        assert!(all.list().is_empty() && tasks(dir.path()).list().is_empty());
        assert!(all.take_up(&some.id, &[]).is_err());
    }

    #[test]
    fn two_begun_at_once_have_a_folder_each() {
        let (dir, shop) = project();
        let all = tasks(dir.path());
        let copies: Vec<_> = (0..3).map(|_| all.add("Same".into(), "w".into(), &shop, None).unwrap().copy.path).collect();
        assert!(copies[0] != copies[1] && copies[1] != copies[2]);
    }
}
