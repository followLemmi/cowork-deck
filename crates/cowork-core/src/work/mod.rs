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

pub mod changes;
pub mod copy;
pub mod files;
pub mod goals;
pub mod look;
pub mod pool;
pub mod profiles;
pub mod queues;
pub mod recipe;
pub mod reviews;
pub mod roles;
pub mod rules;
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
    /// How its pull request is being prepared, or was last.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub round: Option<reviews::Round>,
    /// The issue in the project's tracker it is the work of.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub issue: Option<Issue>,
    /// The other agents at work on it, each in a copy of its own.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub helpers: Vec<Helper>,
    /// The goal it is one of the tasks of.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub goal: Option<String>,
    /// What it is to start from, while nobody has begun it (ADR-0029).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub planned: Option<Planned>,
    /// How far its issue was last moved for it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stage: Option<crate::jira::ways::Stage>,
}

/// A task that is made but not begun.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Planned {
    /// What to build, and when it is done, as the plan said.
    pub brief: String,
    /// The tasks whose pull requests are to be merged before it starts.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub after: Vec<String>,
    /// The account its issue is read by, where a person chose it on the Work page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<String>,
    /// What its issue waits for, as the tracker said last.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub blockers: Vec<Blocker>,
}

/// An issue that has to be done before another.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Blocker {
    pub site: String,
    pub key: String,
    pub title: String,
}

/// An issue in a project's tracker, as a task names it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Issue {
    /// As the tracker knows it: a number on GitHub.
    pub id: String,
    pub title: String,
    /// Where it is on the web, if it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

/// Another agent on a task. Its commits are brought into the task's branch by
/// [`Tasks::bring_in`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Helper {
    /// Its number. The task's first agent is 1.
    pub agent: u32,
    pub copy: Copy,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    /// The files its work last conflicted in, until it is brought in.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub conflict: Vec<String>,
}

/// What [`Tasks::bring_in`] did with one agent's work.
#[derive(Debug, Clone, PartialEq)]
pub enum Joined {
    Merged { agent: u32, commit: String, files: Vec<String>, settled: Option<String> },
    /// Said once for the same files.
    Conflict { agent: u32, files: Vec<String>, shown: String },
}

/// Which copy of a task.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Which {
    Main,
    Helper(u32),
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
    pub fn add(&self, title: String, workspace_id: String, project: &Path, chat: Option<String>, mark: Option<&str>) -> Result<Task, String> {
        let id = ulid::Ulid::generate().to_string();
        // One at a time, so that no two are given the same folder.
        let mut all = lock(&self.all);
        let taken: Vec<String> = all.values().map(|e| lock(&e.task).copy.path.clone()).collect();
        let copy = copy::plan(project, mark, &title, &id, &taken)?;
        let started_ms = chrono::Utc::now().timestamp_millis();
        let task = Task { id: id.clone(), title, workspace_id, started_ms, done_ms: None, chat, copy, port: None, checked: None, round: None, pull: None, waiting: None, issue: None, helpers: Vec::new(), goal: None, planned: None, stage: None };
        self.save(&task)?;
        all.insert(id, Entry::of(task.clone()));
        Ok(task)
    }

    /// Somebody is to work on it in the copy at `at`: have that there, made ready by
    /// `recipe` if it is new, and have the task open again if it was finished. Another
    /// agent's copy starts from the task's, which is made first. Blocks, for as long
    /// as setup takes.
    pub fn take_up(&self, id: &str, env: &[(String, String)], recipe: Option<&Recipe>, at: &str) -> Result<Taken, String> {
        let entry = self.entry(id)?;
        let _hands = lock(&entry.hands);
        // It may have been removed while the hands were busy.
        let task = self.get(id)?;
        let main = self.ready(id, Which::Main, env, recipe)?;
        if task.copy.path == at {
            return Ok(main);
        }
        let helper = task.helpers.iter().find(|h| h.copy.path == at).ok_or_else(gone)?;
        self.ready(id, Which::Helper(helper.agent), env, recipe)
    }

    /// One copy of a task, made if it is not there. The hands are held.
    fn ready(&self, id: &str, which: Which, env: &[(String, String)], recipe: Option<&Recipe>) -> Result<Taken, String> {
        let task = self.get(id)?;
        let (mut copy, mut port) = match which {
            Which::Main => (task.copy.clone(), task.port),
            Which::Helper(n) => task.helpers.iter().find(|h| h.agent == n).map(|h| (h.copy.clone(), h.port)).ok_or_else(gone)?,
        };
        let (before, port_before) = (copy.clone(), port);
        if port.is_none() {
            let taken: Vec<u16> = self.list().iter()
                .flat_map(|t| std::iter::once(t.port).chain(t.helpers.iter().map(|h| h.port)).flatten()).collect();
            port = recipe::free_port(&taken);
        }
        let mut taken = Taken { port: port.unwrap_or_default(), ..Taken::default() };
        taken.note = match which {
            Which::Main => copy::make(&mut copy, env)?,
            Which::Helper(_) => copy::make_beside(&mut copy, &task.copy)?,
        };
        if copy != before || port != port_before || task.done_ms.is_some() {
            let made = copy.clone();
            self.change(id, |t| {
                match which {
                    Which::Main => (t.copy, t.port) = (made, port),
                    Which::Helper(n) => {
                        if let Some(h) = t.helpers.iter_mut().find(|h| h.agent == n) {
                            (h.copy, h.port) = (made, port);
                        }
                    }
                }
                t.done_ms = None;
            })?;
        }
        if let (Some(_), Some(recipe)) = (&taken.note, recipe) {
            let project = Path::new(&copy.project).join(&copy.inside);
            let env = with_port(env, taken.port);
            let prepared = recipe::prepare(recipe, &project, Path::new(&copy.folder()), &env);
            taken.note = [taken.note.take(), prepared.note].into_iter().flatten().reduce(|a, b| format!("{a} {b}"));
            taken.agent = prepared.agent;
        }
        Ok(taken)
    }

    /// Note down another agent for a task. Its copy is made when it is to work.
    pub fn add_helper(&self, id: &str) -> Result<Helper, String> {
        // One at a time, as in `add`.
        let all = lock(&self.all);
        let entry = all.get(id).cloned().ok_or_else(gone)?;
        let taken: Vec<String> = all.values().flat_map(|e| {
            let t = lock(&e.task);
            std::iter::once(t.copy.path.clone()).chain(t.helpers.iter().map(|h| h.copy.path.clone())).collect::<Vec<_>>()
        }).collect();
        drop(all);
        let task = lock(&entry.task).clone();
        let agent = task.helpers.iter().map(|h| h.agent).max().unwrap_or(1) + 1;
        let helper = Helper { agent, copy: copy::plan_beside(&task.copy, agent, &taken), port: None, conflict: Vec::new() };
        let added = helper.clone();
        self.change(id, |t| t.helpers.push(added))?;
        Ok(helper)
    }

    /// Bring what the other agents committed into the task's branch, by git alone.
    /// What conflicts is said once for the same files, and changes nothing.
    pub fn bring_in(&self, id: &str) -> Result<Vec<Joined>, String> {
        let entry = self.entry(id)?;
        let _hands = lock(&entry.hands);
        let task = self.get(id)?;
        let mut done = Vec::new();
        for helper in &task.helpers {
            let n = helper.agent;
            let message = format!("Bring in the work of agent {n}\n\n{}", task.title);
            match copy::bring_in(&task.copy, &helper.copy, &message)? {
                copy::Brought::Merged { commit, files } => {
                    let settled = (!helper.conflict.is_empty()).then(|| copy::settled(&task.copy, &commit, &helper.conflict));
                    self.change(id, |t| t.helpers.iter_mut().filter(|h| h.agent == n).for_each(|h| h.conflict.clear()))?;
                    done.push(Joined::Merged { agent: n, commit, files, settled });
                }
                copy::Brought::Conflict { files, shown } if files != helper.conflict => {
                    let noted = files.clone();
                    self.change(id, |t| t.helpers.iter_mut().filter(|h| h.agent == n).for_each(|h| h.conflict = noted.clone()))?;
                    done.push(Joined::Conflict { agent: n, files, shown });
                }
                _ => {}
            }
        }
        Ok(done)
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

    /// Note down that it is to be done, not yet begun, and of which goal if any.
    pub fn plan(&self, id: &str, goal: Option<&str>, planned: Planned) -> Result<(), String> {
        self.change(id, |task| (task.goal, task.planned) = (goal.map(String::from), Some(planned)))
    }

    /// It is to begin: what it was planned with is told to its agent and kept no
    /// longer. Once only, which is how two who begin it at once are told apart.
    pub fn begin(&self, id: &str) -> Result<Planned, String> {
        let mut had = None;
        self.change(id, |task| {
            had = task.planned.take();
            task.started_ms = chrono::Utc::now().timestamp_millis();
        })?;
        had.ok_or_else(|| "this task is begun already".to_string())
    }

    /// Its issue was moved for this stage, or did not have to be.
    pub fn at_stage(&self, id: &str, stage: crate::jira::ways::Stage) -> Result<(), String> {
        self.change(id, |task| task.stage = Some(stage))
    }

    /// It is one of the tasks of a goal.
    pub fn put_under(&self, id: &str, goal: &str) -> Result<(), String> {
        self.change(id, |task| task.goal = Some(goal.to_string()))
    }

    /// Note down the issue it is the work of.
    pub fn link_issue(&self, id: &str, issue: Issue) -> Result<(), String> {
        self.change(id, |task| task.issue = Some(issue))
    }

    pub fn rename(&self, id: &str, title: &str) -> Result<(), String> {
        self.change(id, |task| task.title = title.to_string())
    }

    pub fn round(&self, id: &str, how: impl FnOnce(&mut Option<reviews::Round>)) -> Result<(), String> {
        self.change(id, |task| {
            let was = task.round.as_ref().is_some_and(reviews::Round::going);
            how(&mut task.round);
            // What it waited for is seen to by what begins now.
            if !was && task.round.as_ref().is_some_and(reviews::Round::going) {
                task.waiting = None;
            }
        })
    }

    /// `run` of its round stops here, and waits for a person to decide.
    pub fn rest_round(&self, id: &str, run: u32, phase: reviews::Phase, why: Option<String>, waiting: watch::Waiting) -> Result<(), String> {
        self.change(id, |task| {
            if let Some(r) = task.round.as_mut().filter(|r| r.going() && r.run == run) {
                (r.phase, r.why, task.waiting) = (phase, why, Some(waiting));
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

    /// Its copy, on the branch it is on now: its agent may have renamed that.
    fn copy_now(&self, id: &str) -> Result<Copy, String> {
        let mut copy = self.get(id)?.copy;
        copy.branch = copy::look(&copy)?.branch;
        Ok(copy)
    }

    pub fn changes(&self, id: &str) -> Result<changes::Changes, String> {
        changes::changes(&self.copy_now(id)?)
    }

    pub fn patch(&self, id: &str, path: &str, was: Option<&str>) -> Result<changes::Patch, String> {
        changes::patch(&self.copy_now(id)?, path, was)
    }

    /// Where its files are.
    pub fn root(&self, id: &str) -> Result<PathBuf, String> {
        let root = PathBuf::from(self.get(id)?.copy.path);
        if !root.join(".git").exists() {
            return Err("The task's copy is gone, so there is no file to open.".into());
        }
        Ok(root)
    }

    pub fn write_file(&self, id: &str, path: &str, text: &str, from: &str) -> Result<files::Written, String> {
        let entry = self.entry(id)?;
        // The copy is not deleted from under it.
        let _hands = lock(&entry.hands);
        files::write(&self.root(id)?, path, text, from)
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
        // The other agents' copies go the same way, and their branches once all of
        // them is in the task's.
        for helper in self.get(id)?.helpers {
            let mut theirs = helper.copy;
            let Ok(standing) = copy::look(&theirs) else { continue };
            theirs.branch = standing.branch;
            if standing.uncommitted == 0 {
                copy::remove(&theirs)?;
                copy::drop_merged(&theirs, &format!("refs/heads/{}", copy.branch))?;
            }
        }
        Ok(standing)
    }

    /// Delete the copy of a task that is over, with whatever is in it. Its branch stays if
    /// it has commits that are nowhere else.
    pub fn discard_copy(&self, id: &str, free: impl FnOnce() -> Result<(), String>) -> Result<(), String> {
        let entry = self.entry(id)?;
        let _hands = lock(&entry.hands);
        free()?;
        let mut copy = lock(&entry.task).copy.clone();
        copy.branch = copy::look(&copy)?.branch;
        copy::remove(&copy)?;
        self.change(id, |t| t.copy.branch = copy.branch.clone())
    }

    /// Delete the branch of a task without a copy, if all of it is where it was to go: in
    /// the branch it started from, or in a pull request that was merged as it is.
    pub fn drop_saved_branch(&self, id: &str) -> Result<(), String> {
        let entry = self.entry(id)?;
        let _hands = lock(&entry.hands);
        let task = lock(&entry.task).clone();
        let repo = Path::new(&task.copy.project);
        let tip = copy::git(repo, &["rev-parse", "--verify", "--quiet", &format!("refs/heads/{}", task.copy.branch)]).ok();
        if tip.is_some() && task.pull.as_ref().is_some_and(|p| p.state == "MERGED" && Some(&p.head) == tip.as_ref()) {
            return copy::drop_branch(&task.copy);
        }
        task.copy.base.as_ref().map_or(Ok(()), |base| copy::drop_merged(&task.copy, base))
    }

    /// Forget it and delete its copy. With changes that are not committed only if
    /// they are `meant` to go too. A branch with commits of its own stays. `free` as with
    /// [`Tasks::finish`], and not called when there is something to lose.
    pub fn remove(&self, id: &str, meant: bool, free: impl FnOnce() -> Result<(), String>) -> Result<(), String> {
        let entry = self.entry(id)?;
        let _hands = lock(&entry.hands);
        let task = lock(&entry.task).clone();
        let copies: Vec<Copy> = std::iter::once(task.copy.clone()).chain(task.helpers.iter().map(|h| h.copy.clone())).collect();
        // A project that is gone holds nothing that could be lost.
        let there = Path::new(&task.copy.project).is_dir();
        let look = || copies.iter().map(|c| match copy::look(c)? {
            standing if standing.uncommitted > 0 && !meant => Err(UNCOMMITTED.to_string()),
            standing => Ok(standing),
        }).collect::<Result<Vec<_>, String>>();
        if there {
            look()?;
        }
        free()?;
        if there {
            // Once more, now that nobody adds to it.
            let standings = look()?;
            let main = &standings[0];
            for (i, (copy, standing)) in copies.into_iter().zip(&standings).enumerate() {
                let copy = Copy { branch: standing.branch.clone(), ..copy };
                copy::remove(&copy)?;
                if i == 0 && standing.commits == 0 && copy.base.is_some() {
                    copy::drop_branch(&copy)?;
                } else if i > 0 {
                    // What is in the task's branch, or in no branch of its own.
                    let into = if main.commits == 0 { copy.base.clone().unwrap_or_default() } else { format!("refs/heads/{}", main.branch) };
                    if standing.commits == 0 { copy::drop_branch(&copy)?; } else { copy::drop_merged(&copy, &into)?; }
                }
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
        let task = all.add("Fix".into(), "w".into(), &shop.join("api"), None, None).unwrap();
        assert!(all.take_up(&task.id, &[], None, &task.copy.path).unwrap().note.is_some());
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
        again.take_up(&task.id, &[], None, &task.copy.path).unwrap();
        assert!(path.join("b.txt").exists());
        assert_eq!(again.get(&task.id).unwrap().done_ms, None);
    }

    #[test]
    fn removing_one_loses_no_work_unasked() {
        let (dir, shop) = project();
        let all = tasks(dir.path());
        let add = |title: &str| {
            let task = all.add(title.into(), "w".into(), &shop, None, None).unwrap();
            all.take_up(&task.id, &[], None, &task.copy.path).unwrap();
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
        assert!(all.take_up(&some.id, &[], None, &some.copy.path).is_err());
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
        let task = all.add("Ready".into(), "w".into(), &shop.join("api"), None, None).unwrap();
        assert!(all.check(&task.id, &recipe, &[]).unwrap_err().contains("not there"));
        let taken = all.take_up(&task.id, &[], Some(&recipe), &task.copy.path).unwrap();
        assert!(taken.port > 0 && taken.agent.is_none());
        let folder = PathBuf::from(all.get(&task.id).unwrap().copy.folder());
        assert_eq!(std::fs::read_to_string(folder.join("port")).unwrap(), format!("{}\n", taken.port));
        assert_eq!(all.take_up(&task.id, &[], Some(&recipe), &task.copy.path).unwrap(), Taken { port: taken.port, ..Taken::default() }, "set up once");

        let checked = all.check(&task.id, &recipe, &[]).unwrap();
        assert_eq!(checked.ran.iter().map(|r| r.ok).collect::<Vec<_>>(), [true, false]);
        assert_eq!(tasks(dir.path()).get(&task.id).unwrap().checked, Some(checked));
        assert!(all.check(&task.id, &Recipe::default(), &[]).unwrap_err().contains("no checks"));

        let other = all.add("Other".into(), "w".into(), &shop, None, None).unwrap();
        assert_ne!(all.take_up(&other.id, &[], None, &other.copy.path).unwrap().port, taken.port);
    }

    #[test]
    fn two_begun_at_once_have_a_folder_each() {
        let (dir, shop) = project();
        let all = tasks(dir.path());
        let copies: Vec<_> = (0..3).map(|_| all.add("Same".into(), "w".into(), &shop, None, None).unwrap().copy.path).collect();
        assert!(copies[0] != copies[1] && copies[1] != copies[2]);
    }
}
