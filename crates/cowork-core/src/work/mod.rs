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
pub mod recipe;
pub mod watch;

use crate::store::Store;
use copy::Standing;
use recipe::{Ran, Recipe};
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
    /// The copy's own port, in [`recipe::PORT`], so that two copies of a server do not
    /// want the same one. Given when the copy is first made.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    /// How the recipe's checks went last.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checked: Option<Checked>,
    /// Its pull request, as it was last seen.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pull: Option<watch::Pull>,
    /// What it waits for a person to decide, until they say something in it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub waiting: Option<watch::Waiting>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Checked {
    pub at_ms: i64,
    pub ran: Vec<Ran>,
}

/// What [`Tasks::take_up`] has to say.
#[derive(Debug, Default, PartialEq)]
pub struct Taken {
    /// For the person, about a copy that was made.
    pub note: Option<String>,
    /// For the agent, about a setup that failed.
    pub agent: Option<String>,
    pub port: u16,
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
        let task = Task { id: id.clone(), title, workspace_id, started_ms, done_ms: None, chat, copy, port: None, checked: None, pull: None, waiting: None };
        self.save(&task)?;
        all.insert(id, Entry::of(task.clone()));
        Ok(task)
    }

    /// Somebody is to work on it: have its copy there, made ready by `recipe` if it is
    /// new, and have it open again if it was finished. Blocks, for as long as setup takes.
    pub fn take_up(&self, id: &str, env: &[(String, String)], recipe: Option<&Recipe>) -> Result<Taken, String> {
        let entry = self.entry(id)?;
        let _hands = lock(&entry.hands);
        // It may have been removed while the hands were busy.
        self.entry(id)?;
        let mut task = lock(&entry.task).clone();
        let before = task.clone();
        if task.port.is_none() {
            let taken: Vec<u16> = lock(&self.all).values().filter_map(|e| lock(&e.task).port).collect();
            task.port = recipe::free_port(&taken);
        }
        let port = task.port.unwrap_or_default();
        let mut taken = Taken { port, ..Taken::default() };
        taken.note = copy::make(&mut task.copy, env)?;
        task.done_ms = None;
        if task != before {
            // Only what is changed here: the record may have changed while the copy was made.
            let (copy, port) = (task.copy.clone(), task.port);
            self.change(id, |t| {
                t.copy = copy;
                t.port = port;
                t.done_ms = None;
            })?;
        }
        if let (Some(_), Some(recipe)) = (&taken.note, recipe) {
            let project = Path::new(&task.copy.project).join(&task.copy.inside);
            let env = with_port(env, port);
            let prepared = recipe::prepare(recipe, &project, Path::new(&task.copy.folder()), &env);
            taken.note = [taken.note.take(), prepared.note].into_iter().flatten().reduce(|a, b| format!("{a} {b}"));
            taken.agent = prepared.agent;
        }
        Ok(taken)
    }

    /// Run the recipe's checks in the task's copy, and note down how they went. Blocks,
    /// and whoever is to remove the copy meanwhile waits.
    pub fn check(&self, id: &str, recipe: &Recipe, env: &[(String, String)]) -> Result<Checked, String> {
        let entry = self.entry(id)?;
        let _hands = lock(&entry.hands);
        let task = lock(&entry.task).clone();
        if recipe.checks.is_empty() {
            return Err("The project's recipe has no checks.".into());
        }
        if !Path::new(&task.copy.path).join(".git").exists() {
            return Err("Its copy is not there.".into());
        }
        let ran = recipe::check(recipe, Path::new(&task.copy.folder()), &with_port(env, task.port.unwrap_or_default()));
        let checked = Checked { at_ms: chrono::Utc::now().timestamp_millis(), ran };
        self.change(id, |t| t.checked = Some(checked.clone()))?;
        Ok(checked)
    }

    /// Note down how its pull request was seen, and what now waits for a person if
    /// something does. What waited before is replaced: the newest is what matters.
    pub fn seen(&self, id: &str, pull: watch::Pull, waiting: Option<watch::Waiting>) -> Result<(), String> {
        self.change(id, |task| {
            task.pull = Some(pull);
            if waiting.is_some() {
                task.waiting = waiting;
                // It is brought back.
                task.done_ms = None;
            }
        })
    }

    /// A person has said something in it, which answers whatever it waited for.
    pub fn heard(&self, id: &str) -> Result<(), String> {
        self.change(id, |task| task.waiting = None)
    }

    /// Change the record, and write it down if anything changed. Not for the copy.
    fn change(&self, id: &str, how: impl FnOnce(&mut Task)) -> Result<(), String> {
        let entry = self.entry(id)?;
        let mut task = lock(&entry.task);
        let mut changed = task.clone();
        how(&mut changed);
        if changed != *task {
            self.save(&changed)?;
            *task = changed;
        }
        Ok(())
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
        let mut copy = lock(&entry.task).copy.clone();
        let mut standing = copy::look(&copy)?;
        // To find it again by.
        copy.branch = standing.branch.clone();
        self.change(id, |t| {
            t.copy.branch = standing.branch.clone();
            t.done_ms = Some(chrono::Utc::now().timestamp_millis());
            // Nothing waits for a person in what is done.
            t.waiting = None;
        })?;
        if standing.here && standing.uncommitted == 0 {
            copy::remove(&copy)?;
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

/// `env` with a copy's port in it.
pub fn with_port(env: &[(String, String)], port: u16) -> Vec<(String, String)> {
    let mut env = env.to_vec();
    if port != 0 {
        env.push((recipe::PORT.into(), port.to_string()));
    }
    env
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
        assert!(all.take_up(&task.id, &[], None).unwrap().note.is_some());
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
        again.take_up(&task.id, &[], None).unwrap();
        assert!(path.join("b.txt").exists());
        assert_eq!(again.get(&task.id).unwrap().done_ms, None);
    }

    #[test]
    fn removing_one_loses_no_work_unasked() {
        let (dir, shop) = project();
        let all = tasks(dir.path());
        let add = |title: &str| {
            let task = all.add(title.into(), "w".into(), &shop, None).unwrap();
            all.take_up(&task.id, &[], None).unwrap();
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
        assert!(all.take_up(&some.id, &[], None).is_err());
    }

    #[test]
    fn a_copy_is_made_ready_by_the_recipe_and_checked() {
        let (dir, shop) = project();
        let all = tasks(dir.path());
        let recipe = Recipe {
            files: vec![],
            setup: vec!["echo \"$COWORK_PORT\" > port".into()],
            checks: vec!["test -f port".into(), "false".into()],
        };
        let task = all.add("Ready".into(), "w".into(), &shop.join("api"), None).unwrap();
        assert!(all.check(&task.id, &recipe, &[]).unwrap_err().contains("not there"));
        let taken = all.take_up(&task.id, &[], Some(&recipe)).unwrap();
        assert!(taken.port > 0 && taken.agent.is_none());
        let folder = PathBuf::from(all.get(&task.id).unwrap().copy.folder());
        assert_eq!(std::fs::read_to_string(folder.join("port")).unwrap(), format!("{}\n", taken.port));
        assert_eq!(all.take_up(&task.id, &[], Some(&recipe)).unwrap(), Taken { port: taken.port, ..Taken::default() }, "set up once");

        let checked = all.check(&task.id, &recipe, &[]).unwrap();
        assert_eq!(checked.ran.iter().map(|r| r.ok).collect::<Vec<_>>(), [true, false]);
        assert_eq!(tasks(dir.path()).get(&task.id).unwrap().checked, Some(checked));
        assert!(all.check(&task.id, &Recipe::default(), &[]).unwrap_err().contains("no checks"));

        let other = all.add("Other".into(), "w".into(), &shop, None).unwrap();
        assert_ne!(all.take_up(&other.id, &[], None).unwrap().port, taken.port);
    }

    #[test]
    fn two_begun_at_once_have_a_folder_each() {
        let (dir, shop) = project();
        let all = tasks(dir.path());
        let copies: Vec<_> = (0..3).map(|_| all.add("Same".into(), "w".into(), &shop, None).unwrap().copy.path).collect();
        assert!(copies[0] != copies[1] && copies[1] != copies[2]);
    }
}
