//! The pool of a session: its tasks, and what its agents want to know (ADR-0035).
//!
//! It is the deck's record and not the agent's memory, so it is the same after a
//! conversation is compacted or started again. What is here is only the record. Who
//! works on a task, and when, is [`crate::conversation`]'s.

use super::roles::Role;
use crate::store::Store;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, PoisonError};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Stage {
    /// It starts as soon as it may.
    Ready,
    Started,
    /// It did not work out, and a question says what is needed.
    Aside,
    Done,
    /// Not wanted any more.
    Dropped,
}

/// What a finished task comes to, for the person.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    /// What is different now, in a sentence.
    pub changed: String,
    /// How it is known to work.
    pub checked: String,
    /// Why nobody reviewed it, if nobody did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unreviewed: Option<String>,
    /// How it looks, before and after, where it can be seen.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pictures: Vec<Picture>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Picture {
    pub about: String,
    /// Kept with the session of the pool.
    pub file: crate::conversation::model::Attached,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub n: u32,
    pub title: String,
    /// What to build, and how to tell that it is done.
    pub brief: String,
    /// Those that are to be done before it starts.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub after: Vec<u32>,
    /// The session does it itself, in the project's folder.
    #[serde(default)]
    pub own: bool,
    #[serde(default)]
    pub role: Role,
    /// The task whose changes it reviews.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub of: Option<u32>,
    /// The page of the issue it is the work of.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub issue: Option<String>,
    /// What was tried and did not work out, each time.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tried: Vec<String>,
    /// Why it is to be reviewed before it is merged, as its changes were last seen.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub risk: Option<String>,
    pub stage: Stage,
    /// Who works on it, and on which of the deck's tasks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<String>,
    /// Why it could not be started, if it could not.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trouble: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub report: Option<Report>,
    /// The person has seen how it ended.
    #[serde(default)]
    pub accepted: bool,
}

/// How a question was closed: by the person's answer, or by what the agent found.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Closed {
    pub person: bool,
    pub how: String,
    pub at_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Question {
    pub n: u32,
    /// The task it is about. Without one it is about all of them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<u32>,
    /// The session that asks.
    pub from: String,
    pub text: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<String>,
    /// What the agent does until it is answered. Without it the task stands.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chose: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
    /// It is dear to change later, so nothing is merged before the answer.
    #[serde(default)]
    pub dear: bool,
    /// The deck asks this itself: whether the task's working copy may be deleted.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub copy: bool,
    pub asked_ms: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub closed: Option<Closed>,
}

impl Question {
    /// Its task stands until the person answers.
    pub fn waits(&self) -> bool {
        self.closed.is_none() && self.chose.is_none()
    }

    /// Nothing of its task is merged before the person answers.
    pub fn bars_merging(&self) -> bool {
        self.closed.is_none() && (self.dear || self.chose.is_none())
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Pool {
    pub tasks: Vec<Entry>,
    pub questions: Vec<Question>,
}

/// A task as the agent adds it.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct New {
    pub title: String,
    pub brief: String,
    #[serde(default)]
    pub after: Vec<u32>,
    #[serde(default)]
    pub own: bool,
    #[serde(default)]
    pub role: Role,
    #[serde(default)]
    pub of: Option<u32>,
    #[serde(default)]
    pub issue: Option<String>,
}

/// The answer that has the deck delete a task's working copy.
pub const DELETE_COPY: &str = "Delete it";

/// A question as an agent puts it.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Asked {
    #[serde(default)]
    pub task: Option<u32>,
    pub text: String,
    #[serde(default)]
    pub options: Vec<String>,
    #[serde(default)]
    pub chose: Option<String>,
    #[serde(default)]
    pub why: Option<String>,
    #[serde(default)]
    pub dear: bool,
}

fn now() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

fn said(text: &str) -> bool {
    !text.trim().is_empty()
}

impl Pool {
    pub fn task(&self, n: u32) -> Result<&Entry, String> {
        self.tasks.iter().find(|t| t.n == n).ok_or_else(|| format!("There is no task {n} in this pool."))
    }

    pub fn task_mut(&mut self, n: u32) -> Result<&mut Entry, String> {
        self.tasks.iter_mut().find(|t| t.n == n).ok_or_else(|| format!("There is no task {n} in this pool."))
    }

    /// Add tasks, all or none. `after` may name those that come before in the same call,
    /// by the numbers they get. A task that waits for one that is not there, or for
    /// itself, would wait for ever.
    pub fn add(&mut self, new: Vec<New>) -> Result<Vec<u32>, String> {
        let first = self.tasks.last().map_or(1, |t| t.n + 1);
        let mut added = Vec::new();
        for (n, t) in (first..).zip(new) {
            if !said(&t.title) || !said(&t.brief) {
                return Err("Every task needs a title and a brief.".into());
            }
            if let Some(bad) = t.after.iter().find(|a| **a >= n || (**a < first && self.task(**a).is_err())) {
                return Err(format!("“{}” would get number {n} and is to come after {bad}, which is not a task before it.", t.title));
            }
            if let Some(bad) = t.issue.as_ref().filter(|url| crate::core::Core::issue_at(url).is_none_or(|(_, key)| key.contains("/milestone/"))) {
                return Err(format!("“{bad}” is not the page of an issue. Give its whole address."));
            }
            if t.role == Role::Lead {
                return Err("You lead this session. No task does.".into());
            }
            if (t.role == Role::Review) != t.of.is_some() {
                return Err(format!("“{}”: a review says with `of` which task it is of, and nothing else has that.", t.title));
            }
            if let Some(of) = t.of {
                let of = self.task(of)?;
                if of.own || of.of.is_some() {
                    return Err(format!("Task {} has no changes of its own to review.", of.n));
                }
            }
            added.push(Entry {
                n, title: t.title.trim().into(), brief: t.brief, after: t.after, own: t.own && t.of.is_none(),
                role: t.role, of: t.of, issue: t.issue, tried: Vec::new(), risk: None,
                stage: if t.own && t.of.is_none() { Stage::Started } else { Stage::Ready },
                session: None, task: None, trouble: None, report: None, accepted: false,
            });
        }
        if added.is_empty() {
            return Err("There is no task in this call.".into());
        }
        let numbers = added.iter().map(|t| t.n).collect();
        self.tasks.extend(added);
        Ok(numbers)
    }

    /// Those that may start now, in order: nothing before them is left to do, and no
    /// question holds them. One that waits for a dropped task goes ahead without it.
    pub fn ready(&self) -> Vec<u32> {
        let over = |n: &u32| self.task(*n).is_ok_and(|t| matches!(t.stage, Stage::Done | Stage::Dropped));
        let held = |n: u32| self.questions.iter().any(|q| q.waits() && q.task == Some(n));
        self.tasks.iter().filter(|t| t.stage == Stage::Ready && t.after.iter().all(over) && !held(t.n)).map(|t| t.n).collect()
    }

    pub fn ask(&mut self, from: &str, asked: Asked) -> Result<u32, String> {
        if !said(&asked.text) {
            return Err("There is nothing in this question.".into());
        }
        if let Some(n) = asked.task {
            self.task(n)?;
        }
        let some = |t: Option<String>| t.filter(|t| said(t));
        let n = self.questions.last().map_or(1, |q| q.n + 1);
        self.questions.push(Question {
            n, task: asked.task, from: from.into(), text: asked.text, options: asked.options, chose: some(asked.chose),
            why: some(asked.why), dear: asked.dear, copy: false, asked_ms: now(), closed: None,
        });
        Ok(n)
    }

    /// Ask, once, whether the working copy of a task that is over may be deleted with what
    /// is saved nowhere else.
    pub fn ask_of_copy(&mut self, n: u32, from: &str, files: usize) -> Result<bool, String> {
        if self.questions.iter().any(|q| q.copy && q.task == Some(n)) {
            return Ok(false);
        }
        let over = if self.task(n)?.stage == Stage::Dropped { "is not wanted any more" } else { "is done" };
        let files = if files == 1 { "a change that is".to_string() } else { format!("{files} changes that are") };
        let asked = self.ask(from, Asked {
            task: Some(n), text: format!("This task {over}, and its working copy has {files} saved nowhere else. Delete the copy?"),
            options: vec![DELETE_COPY.into()], chose: Some("It is kept".into()), why: None, dear: false,
        })?;
        self.questions.iter_mut().filter(|q| q.n == asked).for_each(|q| q.copy = true);
        Ok(true)
    }

    /// Close a question, once. `None` for the answer is the person's yes to what the
    /// agent chose.
    pub fn close(&mut self, n: u32, person: bool, how: Option<&str>) -> Result<Question, String> {
        let q = self.questions.iter_mut().find(|q| q.n == n).ok_or_else(|| format!("There is no question {n} in this pool."))?;
        if q.closed.is_some() {
            return Err("This question is closed already.".into());
        }
        let how = how.filter(|h| said(h)).map(|h| h.trim().to_string());
        let how = match (how, person, &q.chose) {
            (Some(how), ..) => how,
            (None, true, Some(chose)) => chose.clone(),
            _ => return Err("There is no answer in this.".into()),
        };
        q.closed = Some(Closed { person, how, at_ms: now() });
        Ok(q.clone())
    }

    /// The task a session works on.
    pub fn of(&self, session: &str) -> Option<&Entry> {
        self.tasks.iter().find(|t| t.session.as_deref() == Some(session))
    }

    /// Another agent has read what it changed.
    pub fn reviewed(&self, n: u32) -> bool {
        self.tasks.iter().any(|t| t.of == Some(n) && t.stage == Stage::Done)
    }

    /// Note down that a task did not work out, and say how often that was.
    pub fn failed(&mut self, n: u32, tried: &str) -> Result<usize, String> {
        if !said(tried) {
            return Err("Say what was tried, for whoever takes it up next.".into());
        }
        let task = self.task_mut(n)?;
        if task.session.is_none() || task.stage != Stage::Started {
            return Err(format!("No agent is on task {n}."));
        }
        task.tried.push(tried.trim().into());
        // The strong one has its try once, whenever it began.
        if task.tried.len() == 2 && task.role == Role::Hard {
            task.tried.push("The strong model had it from the start.".into());
        }
        match task.tried.len() {
            1 => {}
            2 => task.role = Role::Hard,
            _ => task.stage = Stage::Aside,
        }
        Ok(task.tried.len())
    }

    /// The question that has a task stay unmerged, if one does.
    pub fn bar(&self, n: u32) -> Option<&Question> {
        self.questions.iter().find(|q| q.task == Some(n) && q.bars_merging())
    }
}

pub struct Pools {
    dir: PathBuf,
    all: Mutex<BTreeMap<String, Pool>>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Pools {
    pub fn open(dir: PathBuf) -> Pools {
        let files = std::fs::read_dir(&dir).into_iter().flatten().flatten().map(|f| f.path());
        let all = files.filter(|p| p.extension().is_some_and(|e| e == "json")).filter_map(|p| {
            let read = std::fs::read_to_string(&p).map_err(|e| e.to_string())
                .and_then(|s| serde_json::from_str::<Pool>(&s).map_err(|e| e.to_string()));
            let pool = read.inspect_err(|e| eprintln!("warning: could not read {} ({e})", p.display())).ok()?;
            Some((p.file_stem()?.to_str()?.to_string(), pool))
        }).collect();
        Pools { dir, all: Mutex::new(all) }
    }

    pub fn has(&self, session: &str) -> bool {
        lock(&self.all).contains_key(session)
    }

    pub fn get(&self, session: &str) -> Option<Pool> {
        lock(&self.all).get(session).cloned()
    }

    pub fn all(&self) -> Vec<(String, Pool)> {
        lock(&self.all).iter().map(|(s, p)| (s.clone(), p.clone())).collect()
    }

    /// Begin the pool of a session, which is empty.
    pub fn begin(&self, session: &str) -> Result<(), String> {
        let mut all = lock(&self.all);
        self.save(session, &Pool::default())?;
        all.insert(session.into(), Pool::default());
        Ok(())
    }

    pub fn change<T>(&self, session: &str, how: impl FnOnce(&mut Pool) -> Result<T, String>) -> Result<T, String> {
        let mut all = lock(&self.all);
        let pool = all.get_mut(session).ok_or("This session has no pool.")?;
        let mut changed = pool.clone();
        let did = how(&mut changed)?;
        if changed != *pool {
            self.save(session, &changed)?;
            *pool = changed;
        }
        Ok(did)
    }

    pub fn forget(&self, session: &str) {
        if lock(&self.all).remove(session).is_some() {
            let _ = std::fs::remove_file(self.dir.join(format!("{session}.json")));
        }
    }

    fn save(&self, session: &str, pool: &Pool) -> Result<(), String> {
        let saved = std::fs::create_dir_all(&self.dir)
            .and_then(|()| Store::write_atomic(&self.dir.join(format!("{session}.json")), &serde_json::to_string_pretty(pool)?));
        saved.map_err(|e| format!("could not write the pool down ({e})"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn new(title: &str, after: &[u32]) -> New {
        New { title: title.into(), brief: "b".into(), after: after.into(), own: false, role: Role::Code, of: None, issue: None }
    }

    fn asked(task: u32, chose: Option<&str>, dear: bool) -> Asked {
        Asked { task: Some(task), text: "Which?".into(), options: vec![], chose: chose.map(Into::into), why: None, dear }
    }

    #[test]
    fn tasks_start_in_order_and_not_while_a_question_holds_them() {
        let mut pool = Pool::default();
        assert_eq!(pool.add(vec![new("a", &[]), new("b", &[1]), new("c", &[])]).unwrap(), [1, 2, 3]);
        assert_eq!(pool.ready(), [1, 3]);
        let q = pool.ask("s", asked(3, None, false)).unwrap();
        assert_eq!(pool.ready(), [1]);
        // One that the agent settled for now holds nothing up.
        pool.ask("s", asked(1, Some("this"), false)).unwrap();
        assert_eq!(pool.ready(), [1]);
        pool.close(q, true, Some("that")).unwrap();
        pool.task_mut(1).unwrap().stage = Stage::Done;
        assert_eq!(pool.ready(), [2, 3]);
    }

    #[test]
    fn a_task_cannot_wait_for_what_is_not_before_it() {
        let mut pool = Pool::default();
        assert!(pool.add(vec![new("a", &[1])]).is_err());
        assert!(pool.add(vec![new("a", &[]), new("b", &[7])]).is_err());
        assert!(pool.tasks.is_empty(), "all or none");
    }

    #[test]
    fn a_question_is_closed_once_and_a_yes_is_what_was_chosen() {
        let mut pool = Pool::default();
        pool.add(vec![new("a", &[])]).unwrap();
        let dear = pool.ask("s", asked(1, Some("this"), true)).unwrap();
        assert!(pool.bar(1).is_some());
        assert_eq!(pool.close(dear, true, None).unwrap().closed.unwrap().how, "this");
        assert!(pool.bar(1).is_none());
        assert!(pool.close(dear, true, Some("no")).is_err());
        let open = pool.ask("s", asked(1, None, false)).unwrap();
        assert!(pool.close(open, true, None).is_err(), "nothing was chosen to say yes to");
        assert!(pool.close(open, false, Some(" ")).is_err(), "it never vanishes in silence");
    }

    #[test]
    fn a_pool_is_there_after_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let pools = Pools::open(dir.path().into());
        pools.begin("s").unwrap();
        pools.change("s", |p| p.add(vec![new("a", &[])])).unwrap();
        assert!(pools.change("s", |p| p.add(vec![new("b", &[9])])).is_err());
        let again = Pools::open(dir.path().into());
        assert_eq!(again.get("s").unwrap().tasks.len(), 1);
        again.forget("s");
        assert!(!Pools::open(dir.path().into()).has("s"));
    }
}
