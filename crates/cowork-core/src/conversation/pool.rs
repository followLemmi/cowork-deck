//! A session and its pool (ADR-0035): the tools its agent keeps the pool with, and who
//! starts the tasks in it.
//!
//! The agent says what there is to do. The deck starts each task as soon as it may, in a
//! session of its own with a copy of the project, and tells the agent when that one
//! stops. So nobody waits in a call, and the person can always talk to the agent.
//!
//! A task's own agent has one of these tools, to ask the person something. What it asks
//! is kept in the pool its task is in.

use super::model::{Queued, Sender, Words};
use super::spawn::{Wanted, READABLE};
use super::tree::Origin;
use super::{failed, lock, Beginning, Conversation, Conversations, Listed, Shared, State};
use crate::model::SessionState;
use crate::wire::message::WireError;
use crate::work::pool::{Asked, DELETE_COPY, Entry, New, Picture, Pool, Question, Report, Stage};
use crate::work::roles::{self, Role};
use crate::work::{copy, watch};
use serde::Serialize;
use serde_json::{json, Value};
use std::sync::Arc;

/// The tools, by the names a hook sees. None reaches beyond the pool, so none is asked
/// about.
pub const TOOLS: &[&str] = &[
    "mcp__cowork__read_pool", "mcp__cowork__add_tasks", "mcp__cowork__change_task", "mcp__cowork__report_task",
    "mcp__cowork__ask_person", "mcp__cowork__close_question", "mcp__cowork__merging_releases",
    "mcp__cowork__name_session", "mcp__cowork__task_failed",
];

/// What the agent of a session is told in place of what a chat or a task is.
pub const SESSION: &str = "You are the orchestrator of a session in cowork-deck. The person talks to you, adds work at any \
    time, related or not, and is often away. You work in the project's own folder.\n\n\
    The pool is the deck's record of this session: its tasks and the questions to the person. It outlives your memory, so \
    keep it true with the tools of the `cowork` server, and read it with `read_pool` when you are not sure how things stand.\n\n\
    - With your first answer, call `name_session`: a few words the person will know this session by.\n\
    - A small change you make yourself, at once, here. A branch you made for it goes once it is merged.\n\
    - Everything longer, and several things at once, goes into the pool with `add_tasks`. The deck starts every task that \
    is clear by itself, each with an agent, a copy of the project and a branch of its own, and you go on talking to the person. \
    An agent knows only its brief: put in it all it needs, where to look, and how to tell that it is done. Two tasks that \
    would change the same places go one `after` the other.\n\
    - When the person gives you work, look into the code first, then answer once: how you split it, and what is unclear. Do not \
    ask whether you may begin.\n\
    - You are told when a task's agent stops. Look at what it did, have it put right with `send_message` what is not right, and see \
    its pull request through its checks and merge, one at a time. Then call `report_task`, with pictures of before and after where the change can be seen. The deck \
    deletes the task's working copy and branch once everything in them is merged.\n\
    - Never make a check pass by weakening or skipping it. When what a task's agent did is not \
    right and its own next try would be a second one, say so with `task_failed`: it counts, gives the task to a stronger model, and in the end sets it aside.\n\
    - Every task that will have a pull request has an issue, which says what and why to whoever looks later. The person may give you \
    issues, as attached files that begin with their address. For the rest make one on GitHub before you add the task, the way the project \
    writes them: with `create_issue` if you have that tool, or else with `gh issue create`. Give its address as `issue`. The deck \
    closes it once the pull request is merged. Where the repository has no issues, or the project keeps them somewhere else than on GitHub, \
    go without, and make none there unless the person says so.\n\
    - `role` says who a task is for: `code` for most, `hard` for what needs a strong model from the start, `gather` for running tests, \
    measuring and looking things up, which changes nothing that stays. A `review` reads what the task `of` changed. Have what touches money, \
    stored data or sign-in reviewed, and what is large; the deck lets none of that be merged without it. For the rest say in the report why nobody reviewed it.\n\n\
    Questions go through `ask_person`, never only in your text, since the person reads them in one list. Where a choice is cheap \
    to undo, choose, say what you chose, and go on. Mark as `dear` what is hard to change later. Leave `chose` out only when \
    nothing can be done without the answer. When you find the answer yourself, close the question and say where you found it.\n\n\
    Four things need the person every time: spending money, deleting data for good, releasing to real users, and writing to \
    other people. Before the first merge in a project, see what happens after one: workflows, hosting, webhooks. If it releases by \
    itself, say so with `merging_releases`, and merging is put to the person from then on. If you cannot tell, ask.";

/// What the agent of a task in a pool is told beside its brief.
const CHILD: &str = "This task is one of a pool. Finish it with a pull request, unless you were told otherwise, and do not merge it: \
    the session that started you does. What only the person can say you ask with the `ask_person` tool of the `cowork` server, with \
    what you chose meanwhile, and you go on. If you cannot go on without the answer, stop after asking: it comes as your next message. \
    If your work can be seen, take a picture before you begin and one after, outside the repository, and end with their paths.";

const TOLD_OWN: &str = "With `list_sessions` of the `cowork` server you see the agents of your tasks, with `send_message` you write to one, \
    and with `stop_session` you stop one.";
const TOLD_CHILD: &str = "`ask_person` of the `cowork` server puts a question to the person. They may answer much later.";

/// A task of a pool as a client shows it: the record, and how it stands now.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskView {
    #[serde(flatten)]
    entry: Entry,
    /// What its agent is at. `None` before one was started.
    #[serde(skip_serializing_if = "Option::is_none")]
    state: Option<SessionState>,
    /// It starts or goes on then, when the model's limits renew.
    #[serde(skip_serializing_if = "Option::is_none")]
    until: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    branch: Option<String>,
    /// Its working copy, while there is one.
    #[serde(skip_serializing_if = "Option::is_none")]
    copy: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pull: Option<watch::Pull>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PoolView {
    session: String,
    tasks: Vec<TaskView>,
    questions: Vec<Question>,
}

impl Shared {
    /// Whether these sessions are those of a pool. They have a person's trust or ask, and
    /// are not stopped to ask for more of the same.
    pub(super) fn pooled(&self, st: &State) -> bool {
        self.pools.has(st.root())
    }

    /// Why nothing of this may be merged yet: a question about it is open. For the task a
    /// session works on, or in the session itself for the one whose pull request is named.
    pub(super) fn bars_merging(&self, st: &State, line: &str) -> Option<String> {
        let pool = self.pools.get(st.root())?;
        let named = |t: &Entry| {
            let Some(task) = t.task.as_ref().and_then(|id| self.tasks.get(id).ok()) else { return false };
            let branch = copy::branch_now(&task.copy).unwrap_or(task.copy.branch);
            task.pull.is_some_and(|p| line.split(|c: char| !c.is_ascii_digit()).any(|w| w == p.number.to_string()))
                || line.split(|c: char| c.is_whitespace() || "'\"".contains(c)).any(|w| w == branch)
        };
        let own = |t: &&Entry| t.session.as_ref() == Some(&st.meta.session);
        let task = pool.tasks.iter().find(own).or_else(|| pool.tasks.iter().find(|t| named(t)))?;
        if let Some(why) = task.risk.as_ref().filter(|_| !pool.reviewed(task.n)) {
            return Some(format!("Task {} is to be reviewed before it is merged, since {why}. Add a task with the role `review` and `of` {}, \
                and have put right what it finds.", task.n, task.n));
        }
        pool.bar(task.n).map(|q| format!("Question {} about this task is not answered, and is dear to change later: “{}” Do not merge \
            before the person has answered. Go on with something else.", q.n, q.text))
    }

    /// Why a session may not change the project's folder now: another one is at it.
    pub(super) fn folder_taken(&self, st: &State) -> Option<String> {
        let mut folders = lock(&self.folders);
        let by = folders.entry(st.meta.cwd.clone()).or_insert_with(|| st.meta.session.clone());
        if *by != st.meta.session {
            let there = self.all.get().and_then(|a| a.upgrade()).and_then(|a| a.get(by).ok());
            // Tried, since it may be asking the same of this one, and more than once, since
            // whatever it does with its state takes a moment and says nothing of its work.
            let busy = there.and_then(|c| {
                for _ in 0..20 {
                    if let Ok(other) = c.state.try_lock() {
                        return (other.turn && !other.removed).then(|| other.meta.title.clone());
                    }
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
                Some("another session".into())
            });
            if let Some(title) = busy {
                return Some(format!("The session “{title}” is at work in this folder now. Give this to a task with `add_tasks`: it gets a \
                    copy of its own."));
            }
            by.clone_from(&st.meta.session);
        }
        None
    }
}

impl Conversation {
    /// Whether it is a session with a pool, and not one of the tasks in it.
    pub(super) fn has_pool(&self) -> bool {
        lock(&self.state).meta.pool
    }

    /// The session whose pool its task is in.
    fn pool_above(&self) -> Option<String> {
        let st = lock(&self.state);
        st.meta.origin.as_ref().filter(|o| o.machine.is_none() && self.shared.pools.has(&o.root)).map(|o| o.root.clone())
    }

    pub(super) fn told_of_pool(&self) -> Option<&'static str> {
        if self.has_pool() { Some(TOLD_OWN) } else { self.pool_above().map(|_| TOLD_CHILD) }
    }

    pub(super) fn pool_tools(&self) -> Vec<Value> {
        let all = tools();
        match (self.has_pool(), self.pool_above()) {
            (true, _) => all,
            (false, Some(_)) => all.into_iter().filter(|t| t["name"] == "ask_person").collect(),
            _ => Vec::new(),
        }
    }

    /// One of [`TOOLS`]. `None` for any other name.
    pub(super) fn use_pool(self: &Arc<Self>, tool: &str, input: &Value) -> Option<Result<Value, String>> {
        if !TOOLS.iter().any(|t| t.strip_prefix("mcp__cowork__") == Some(tool)) {
            return None;
        }
        let own = self.has_pool();
        let Some(root) = own.then(|| self.session()).or_else(|| self.pool_above()) else {
            return Some(Err("This session has no pool.".into()));
        };
        if !own && tool != "ask_person" {
            return Some(Err("The pool is kept by the session that started this one. You may ask the person with `ask_person`.".into()));
        }
        let did = self.shared.all().map_err(|e| e.message).and_then(|all| {
            let did = self.change_pool(&all, &root, tool, input);
            all.advance_pool(&root);
            all.tidy_soon();
            (self.shared.listed)();
            did
        });
        Some(did)
    }

    fn change_pool(&self, all: &Arc<Conversations>, root: &str, tool: &str, input: &Value) -> Result<Value, String> {
        fn bad(e: serde_json::Error) -> String {
            format!("This is not how it is called: {e}.")
        }
        let pools = &self.shared.pools;
        let n = || input["n"].as_u64().map(|n| n as u32).ok_or_else(|| "`n` is the number of one in the pool.".to_string());
        let text = |k: &str| input[k].as_str().map(str::to_string).filter(|t| !t.trim().is_empty());
        match tool {
            "read_pool" => serde_json::to_value(all.pool(root).map_err(|e| e.message)?).map_err(bad),
            "add_tasks" => {
                if lock(&self.state).meta.workspace_id.is_none() {
                    return Err("This session belongs to no project, so there is nothing to make a copy of.".into());
                }
                let new: Vec<New> = serde_json::from_value(input["tasks"].clone()).map_err(bad)?;
                let added = pools.change(root, |p| p.add(new))?;
                Ok(json!({ "added": added, "note": "Those that may start are started. You are told when one stops, so do not wait for it." }))
            }
            "ask_person" => {
                let mut asked: Asked = serde_json::from_value(input.clone()).map_err(bad)?;
                let session = self.session();
                let n = pools.change(root, |p| {
                    if session != root {
                        asked.task = p.of(&session).map(|t| t.n);
                    }
                    p.ask(&session, asked)
                })?;
                if pools.get(root).is_some_and(|p| p.questions.iter().any(|q| q.n == n && q.bars_merging())) {
                    self.shared.core.events.person_asked(root);
                }
                Ok(json!({ "question": n, "note": "The answer comes as a message." }))
            }
            "merging_releases" => {
                // Only this way round: an agent makes the rules stricter and never freer.
                let ws = lock(&self.state).meta.workspace_id.clone().ok_or("This session belongs to no project.")?;
                let rules = self.shared.rules.get(&ws);
                self.shared.rules.save(&ws, crate::work::rules::Rules { merging_releases: true, ..rules })?;
                Ok(json!({ "noted": true, "note": "Merging is put to the person from now on." }))
            }
            "name_session" => {
                let name: String = text("title").ok_or("A name has something in it.")?.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(60).collect();
                self.with(|st| {
                    if st.meta.named {
                        return Err(format!("The person has named it “{}”, and that stays.", st.meta.title));
                    }
                    st.meta.title = name;
                    Ok(json!({ "named": true }))
                })
            }
            "close_question" => {
                let q = pools.change(root, |p| p.close(n()?, false, input["how"].as_str()))?;
                Ok(json!({ "closed": q.n }))
            }
            "task_failed" => {
                let tried = text("tried").unwrap_or_default();
                let (n, times, child) = pools.change(root, |p| {
                    let n = n()?;
                    Ok((n, p.failed(n, &tried)?, p.task(n)?.session.clone()))
                })?;
                let child = child.and_then(|s| all.get(&s).ok());
                let next = match times {
                    1 => "Write to its agent with `send_message` what to do differently.",
                    2 => {
                        if let Some(c) = &child {
                            c.with(|st| {
                                st.meta.role = Some(Role::Hard);
                                // The model is said when a process starts, and the next one goes on from here.
                                if !st.turn { c.end_child(st) }
                            });
                        }
                        "A stronger model takes it from here, with all that was said so far. Write to its agent with `send_message` what to do differently."
                    }
                    _ => {
                        if let Some(c) = &child { c.stop() }
                        "It is set aside. Ask the person with `ask_person` how to go on, and say what was tried."
                    }
                };
                Ok(json!({ "task": n, "times": times, "next": next }))
            }
            "report_task" => {
                let (Some(changed), Some(checked)) = (text("changed"), text("checked")) else {
                    return Err("The person needs to know what changed and how it was checked.".into());
                };
                let (mut pictures, cwd) = (Vec::new(), lock(&self.state).meta.cwd.clone());
                for p in input["pictures"].as_array().into_iter().flatten() {
                    let path = p["path"].as_str().ok_or("A picture needs a `path`.")?;
                    let file = all.shared.disk.1.copy(root, &std::path::Path::new(&cwd).join(path))?;
                    pictures.push(Picture { about: p["about"].as_str().unwrap_or_default().trim().to_string(), file });
                }
                let report = Report { changed, checked, unreviewed: text("unreviewed"), pictures };
                let n = pools.change(root, |p| {
                    let task = p.task_mut(n()?)?;
                    // What was read or looked up is for the session, and nothing for the person to accept.
                    let inner = matches!(task.role, Role::Review | Role::Gather);
                    (task.stage, task.report, task.accepted) = (Stage::Done, Some(report), inner);
                    Ok(task.n)
                })?;
                Ok(json!({ "done": n, "note": pools.get(root).and_then(|p| all.unmerged(p.task(n).ok()?)) }))
            }
            "change_task" => {
                let to = match input["to"].as_str() {
                    None => None,
                    Some("ready") => Some(Stage::Ready),
                    Some("aside") => Some(Stage::Aside),
                    Some("dropped") => Some(Stage::Dropped),
                    Some(other) => return Err(format!("A task is not made {other}. It can be ready, aside or dropped.")),
                };
                let after = input["after"].as_array().map(|a| a.iter().filter_map(Value::as_u64).map(|n| n as u32).collect::<Vec<_>>());
                let (n, stopped) = pools.change(root, |p| {
                    let n = n()?;
                    if let Some(bad) = after.iter().flatten().find(|a| **a >= n || p.task(**a).is_err()) {
                        return Err(format!("{n} cannot come after {bad}."));
                    }
                    let task = p.task_mut(n)?;
                    if (text("brief").is_some() || after.is_some()) && task.session.is_some() {
                        return Err("It has begun. Write to its agent with `send_message`.".into());
                    }
                    task.title = text("title").unwrap_or(std::mem::take(&mut task.title));
                    task.brief = text("brief").unwrap_or(std::mem::take(&mut task.brief));
                    task.after = after.unwrap_or(std::mem::take(&mut task.after));
                    if let Some(to) = to {
                        // What has an agent goes on with that one.
                        task.stage = if to == Stage::Ready && (task.session.is_some() || task.own) { Stage::Started } else { to };
                        task.trouble = None;
                    }
                    Ok((n, task.session.clone().filter(|_| matches!(to, Some(Stage::Aside | Stage::Dropped)))))
                })?;
                if let Some(child) = stopped.and_then(|s| all.get(&s).ok()) {
                    child.stop();
                }
                Ok(json!({ "changed": n }))
            }
            _ => Err(format!("There is no tool {tool}.")),
        }
    }
}

impl Conversations {
    /// Begin a session: a conversation with an orchestrator, in a project or about none.
    pub fn start_session(&self, workspace_id: Option<String>, words: Words, model: Option<String>) -> Result<Listed, WireError> {
        let chosen = model.map(|m| roles::named(&m)).transpose().map_err(failed)?;
        let words = self.shared.something(words, None)?;
        let title = self.shared.title_of(&words);
        let cwd = match &workspace_id {
            None => self.shared.disk.nowhere().to_string_lossy().into_owned(),
            Some(id) => self.folder(id)?,
        };
        self.shared.may_run(workspace_id.as_deref())?;
        self.begin_pooled(Beginning { title, workspace_id, cwd, words, chosen, ..Beginning::default() })
    }

    /// Begin one that hands out work, whatever it comes out of.
    pub(super) fn begin_pooled(&self, beginning: Beginning) -> Result<Listed, WireError> {
        let session = ulid::Ulid::generate().to_string();
        // First: its agent is given its tools by it.
        self.shared.pools.begin(&session).map_err(failed)?;
        let begun = self.begin(Beginning { pool: true, session: Some(session.clone()), ..beginning });
        if begun.is_err() {
            self.shared.pools.forget(&session);
        }
        begun
    }

    pub fn pool(&self, session: &str) -> Result<PoolView, WireError> {
        let pool = self.shared.pools.get(session).ok_or_else(|| failed("this session has no pool"))?;
        Ok(self.viewed(session, pool))
    }

    pub fn pools(&self) -> Vec<PoolView> {
        self.shared.pools.all().into_iter().map(|(s, p)| self.viewed(&s, p)).collect()
    }

    fn viewed(&self, session: &str, pool: Pool) -> PoolView {
        let hold = self.shared.budget.hold(chrono::Utc::now().timestamp_millis());
        let tasks = pool.tasks.into_iter().map(|entry| {
            let task = entry.task.as_ref().and_then(|t| self.shared.tasks.get(t).ok());
            let (state, waits) = entry.session.as_ref().and_then(|s| self.get(s).ok()).map(|c| { let st = lock(&c.state); (st.shown(), st.meta.until) }).unzip();
            let there = task.as_ref().filter(|t| std::path::Path::new(&t.copy.path).is_dir());
            TaskView {
                state,
                until: waits.flatten().or(hold.filter(|_| entry.stage == Stage::Ready).map(|h| h.until)),
                branch: task.as_ref().map(|t| copy::branch_now(&t.copy).unwrap_or_else(|| t.copy.branch.clone())),
                copy: there.map(|t| t.copy.path.clone()),
                pull: task.as_ref().and_then(|t| t.pull.clone()),
                entry,
            }
        }).collect();
        PoolView { session: session.into(), tasks, questions: pool.questions }
    }

    /// What a person is to be told of a session that has come to `state`, if it has a pool or
    /// works for one that has. `Some(None)` is nothing. A task's own agent is the session's to
    /// hear of, and the session's turns are many: what counts is a question that something
    /// waits for, and all of it being done.
    pub fn news_of_pool(&self, session: &str, state: SessionState) -> Option<Option<String>> {
        let Some(pool) = self.shared.pools.get(session) else {
            let child = self.get(session).ok()?.pool_above().is_some();
            // What it may not do without being allowed is put to the person as in any other.
            return (child && state != SessionState::WaitingInput).then_some(None);
        };
        // A question of its own runtime, or a command to be allowed.
        if self.get(session).is_ok_and(|c| lock(&c.state).shown() == SessionState::WaitingInput) || state == SessionState::Error {
            return None;
        }
        if let Some(q) = pool.questions.iter().rev().find(|q| q.bars_merging()) {
            return Some(Some(q.text.trim().chars().take(200).collect()));
        }
        let left = pool.tasks.iter().any(|t| matches!(t.stage, Stage::Ready | Stage::Started));
        if left || state != SessionState::Done {
            return Some(None);
        }
        let seen = pool.tasks.iter().filter(|t| t.stage == Stage::Done && !t.accepted).count();
        // One that did it all itself is told of like any conversation.
        (seen > 0).then(|| Some(format!("Finished, {seen} to look at")))
    }

    /// The person answers a question. Without an answer they agree with what was chosen.
    /// Whoever asked is told, unless they went on with just that.
    pub fn answer_question(self: &Arc<Self>, session: &str, n: u32, answer: Option<&str>) -> Result<(), WireError> {
        let of_copy = self.shared.pools.get(session).and_then(|p| {
            let q = p.questions.iter().find(|q| q.n == n && q.copy && q.closed.is_none())?;
            p.task(q.task?).ok()?.task.clone()
        });
        let delete = of_copy.is_some() && answer.map(str::trim) == Some(DELETE_COPY);
        if let Some(task) = of_copy.filter(|_| delete) {
            self.shared.tasks.discard_copy(&task, || self.put_away(&task, false)).map_err(failed)?;
            let _ = self.shared.tasks.drop_saved_branch(&task);
        }
        let (was, q, task) = self.shared.pools.change(session, |p| {
            let was = p.questions.iter().find(|q| q.n == n).cloned();
            let q = p.close(n, true, answer)?;
            let task = q.task.and_then(|n| p.task(n).ok().cloned());
            Ok((was, q, task))
        }).map_err(failed)?;
        let how = q.closed.map(|c| c.how).unwrap_or_default();
        let settled = q.chose.as_deref() == Some(how.as_str());
        if !delete && (!settled || was.is_some_and(|q| q.bars_merging())) {
            let over = task.as_ref().is_some_and(|t| t.stage == Stage::Done);
            let note = if over { "\n\nThis task is done. If the answer changes what was done, add a task that puts it right." } else { "" };
            // Its own agent, while that one is on it, or else the session.
            let to = task.filter(|t| t.stage == Stage::Started && t.session.as_deref() == Some(&q.from)).and_then(|_| self.get(&q.from).ok());
            let to = to.map_or_else(|| self.get(session), Ok)?;
            to.send(format!("My answer to question {n}, “{}”: {how}{note}", q.text.trim()).into(), false)?;
        }
        self.advance_pool(session);
        (self.shared.listed)();
        Ok(())
    }

    /// The person has seen how a task ended.
    pub fn accept_task(&self, session: &str, n: u32) -> Result<(), WireError> {
        self.shared.pools.change(session, |p| {
            let task = p.task_mut(n)?;
            if task.stage != Stage::Done {
                return Err("This task is not done yet.".into());
            }
            task.accepted = true;
            Ok(())
        }).map_err(failed)?;
        self.tidy_soon();
        (self.shared.listed)();
        Ok(())
    }

    /// The same for every pool that has something to start.
    pub(super) fn advance_pools(self: &Arc<Self>) {
        let some: Vec<String> = self.shared.pools.all().into_iter().filter(|(_, p)| !p.ready().is_empty()).map(|(s, _)| s).collect();
        if some.is_empty() {
            return;
        }
        let all = self.clone();
        std::thread::spawn(move || {
            let started = |p: &PoolView| p.tasks.iter().filter(|t| t.entry.session.is_some()).count();
            for root in some {
                let before = all.pool(&root).map(|p| started(&p)).unwrap_or(0);
                all.advance_pool(&root);
                if all.pool(&root).is_ok_and(|p| started(&p) != before) {
                    (all.shared.listed)();
                }
            }
        });
    }

    /// Start whatever of a pool may start, as many as may change code here at once.
    pub(super) fn advance_pool(&self, root: &str) {
        // One at a time, or two would start the same task.
        let _one = lock(&self.shared.advancing);
        let Ok(session) = self.get(root) else { return };
        let Some(pool) = self.shared.pools.get(root) else { return };
        if self.shared.budget.hold(chrono::Utc::now().timestamp_millis()).is_some() {
            return;
        }
        let limits = self.shared.limits.get();
        let at_work = |t: &&Entry| t.session.as_ref().and_then(|s| self.get(s).ok()).is_some_and(|c| c.at_work());
        // Those of every session here count, and one has to be at work for the rest to wait for.
        let busy = pool.tasks.iter().filter(at_work).count().max(self.shared.places.counted().changing as usize);
        if busy > 0 && super::machine::strained() {
            return;
        }
        let free = (limits.changing as usize).saturating_sub(busy);
        // A review reads what stands still.
        let still = |n: &u32| {
            let of = pool.task(*n).ok().and_then(|t| t.of).and_then(|n| pool.task(n).ok());
            of.is_none_or(|of| of.session.is_some() && !at_work(&of))
        };
        for n in pool.ready().into_iter().filter(still).take(free) {
            let Ok(entry) = pool.task(n) else { continue };
            let did = self.start_entry(&session, &pool, entry);
            let _ = self.shared.pools.change(root, |p| {
                let task = p.task_mut(n)?;
                match did {
                    Ok((child, work)) => (task.stage, task.session, task.task, task.trouble) = (Stage::Started, Some(child), work, None),
                    Err(why) => (task.stage, task.trouble) = (Stage::Aside, Some(why.message)),
                }
                Ok(())
            });
        }
    }

    fn start_entry(&self, session: &Arc<Conversation>, pool: &Pool, entry: &Entry) -> Result<(String, Option<String>), WireError> {
        let (sender, origin, workspace) = {
            let st = lock(&session.state);
            let id = st.meta.session.clone();
            (st.sender(), Origin { parent: id.clone(), root: id, depth: 1, above: st.above(), machine: None }, st.meta.workspace_id.clone())
        };
        if let Some(of) = entry.of {
            let task = pool.task(of).ok().and_then(|t| t.task.clone()).ok_or_else(|| failed("It has no changes to review."))?;
            let task = self.shared.tasks.get(&task).map_err(failed)?;
            let how = format!("{}\n\nEnd with what you found, the serious first: where it is, what is wrong, when it shows, and what to do instead. \
                If there is nothing, say so.", super::reviews::READS);
            let reader = self.read_by_another(&task, entry.title.clone(), &how, &entry.brief, (origin, sender), None, Some(Role::Review))?;
            return Ok((reader.session(), None));
        }
        let issue = entry.issue.as_deref().and_then(|url| Some((url, crate::core::Core::issue_at(url)?.1)));
        let mut brief = vec![entry.brief.clone()];
        if let Some((url, key)) = &issue {
            brief.push(format!("It is the work of the issue {url}."));
            match self.told_of_state(url) {
                Some(state) => brief.push(state),
                None => brief.push(format!("Write `Closes {key}` in the description of the pull request.")),
            }
        }
        brief.push(CHILD.into());
        let wanted = Wanted::task(&entry.title, brief.join("\n\n"));
        let draft = self.shared.drafted_here(workspace.as_deref(), wanted).map_err(failed)?;
        let child = self.start_as(None, draft, origin, sender, Some(entry.role))?;
        let work = self.get(&child).ok().and_then(|c| lock(&c.state).meta.work.as_ref().map(|w| w.task.clone()));
        if let (Some((url, key)), Some(work)) = (issue, &work) {
            let id = key.rsplit_once('#').map_or(key.clone(), |(_, n)| n.into());
            let _ = self.shared.tasks.link_issue(work, crate::work::Issue { id, title: entry.title.clone(), url: Some(url.into()) });
            self.move_issues_soon();
        }
        Ok((child, work))
    }

    /// The agent of a task in a pool has stopped: tell the session it is for, and let the
    /// next one start.
    pub(super) fn task_stopped(&self, child: &Arc<Conversation>) {
        let Some(root) = child.pool_above() else { return };
        // It goes on with what waits for it.
        if child.at_work() {
            return;
        }
        let (id, title) = { let st = lock(&child.state); (st.meta.session.clone(), st.meta.title.clone()) };
        let mut entry = self.shared.pools.get(&root).and_then(|p| p.of(&id).cloned()).filter(|t| t.stage == Stage::Started);
        if let Some(entry) = &mut entry {
            let well = lock(&child.state).shown() == SessionState::Done;
            entry.risk = entry.task.as_ref().and_then(|t| self.shared.tasks.changes(t).ok()).and_then(|c| roles::risk(&c));
            let _ = self.shared.pools.change(&root, |p| p.task_mut(entry.n).map(|t| {
                t.risk = entry.risk.clone().or(t.risk.take());
                // What only looked is over with what it says, and is nothing to look at.
                if well && matches!(t.role, Role::Review | Role::Gather) {
                    (t.stage, t.accepted) = (Stage::Done, true);
                }
            }));
        }
        if let (Some(entry), Ok(session)) = (entry, self.get(&root)) {
            let how = child.outcome();
            let said = |k: &str| how[k].as_str().unwrap_or_default().to_string();
            let last = said("last_message");
            // The window takes these apart (`reportOf` in Letter.tsx): change both together.
            let text = match entry.of {
                Some(of) => format!("The review {} of task {of} is over ({}). It says:\n\n{last}", entry.n, said("state")),
                None => format!("Task {} has stopped ({}), on the branch {}. Its last message:\n\n{last}", entry.n, said("state"), said("branch")),
            };
            let text = match &entry.risk {
                Some(why) if !self.shared.pools.get(&root).is_some_and(|p| p.reviewed(entry.n)) => format!("{text}\n\n(From cowork-deck: have it reviewed before it is merged, since {why}.)"),
                _ => text,
            };
            let from = Sender { session: id, title, machine: None };
            let _ = session.receive(Queued { id: ulid::Ulid::generate().to_string(), text, files: Vec::new(), from: Some(from) });
        }
        self.advance_pool(&root);
        self.tidy_soon();
        (self.shared.listed)();
    }

    /// The checks of a task's pull request are over. Its agent has mostly seen that itself,
    /// and if it no longer works, nobody would tell the session it is for.
    pub(super) fn checks_over(&self, task: &str, number: u64, how: &str) {
        for child in self.on_task(task).into_iter().filter(|c| !c.at_work()) {
            let Some(root) = child.pool_above() else { continue };
            let (id, title) = { let st = lock(&child.state); (st.meta.session.clone(), st.meta.title.clone()) };
            let entry = self.shared.pools.get(&root).and_then(|p| p.of(&id).cloned()).filter(|t| t.stage == Stage::Started && t.of.is_none());
            if let (Some(entry), Ok(session)) = (entry, self.get(&root)) {
                let text = format!("The checks of pull request #{number}, of task {}, have {how}. Its agent has stopped and does not know.", entry.n);
                let from = Sender { session: id, title, machine: None };
                let _ = session.receive(Queued { id: ulid::Ulid::generate().to_string(), text, files: Vec::new(), from: Some(from) });
            }
        }
    }

    /// What is to be known of a task that was called done: work of it that is only in its
    /// own branch.
    fn unmerged(&self, entry: &Entry) -> Option<String> {
        let task = self.shared.tasks.get(entry.task.as_ref()?).ok()?;
        if task.pull.as_ref().is_some_and(|p| p.state != "CLOSED") {
            return None;
        }
        let standing = copy::look(&task.copy).ok().filter(|s| s.commits > 0)?;
        Some(format!("Its branch {} has commits that are not in {}. If there is no pull request with them, it is not done yet.",
            standing.branch, task.copy.base?))
    }

    /// [`Self::tidy_pools`] without anybody waiting for it: it ends processes and asks git.
    fn tidy_soon(&self) {
        if let Ok(all) = self.shared.all() {
            std::thread::spawn(move || all.tidy_pools());
        }
    }

    /// Delete the working copies of tasks that are over, and the branches that are merged.
    /// One with changes that are saved nowhere stays, and the person is asked about it.
    pub(super) fn tidy_pools(&self) {
        let _one = lock(&self.shared.tidying);
        let mut quiet = std::collections::HashSet::new();
        for (root, pool) in self.shared.pools.all() {
            let over = pool.tasks.iter().filter(|t| matches!(t.stage, Stage::Done | Stage::Dropped));
            for (entry, id) in over.filter_map(|t| t.task.clone().map(|id| (t, id))) {
                let read = pool.tasks.iter().any(|t| t.of == Some(entry.n) && t.stage == Stage::Started);
                let there = self.shared.tasks.get(&id).is_ok_and(|t| std::path::Path::new(&t.copy.path).is_dir());
                if there && !read && !self.on_task(&id).iter().any(|c| c.at_work()) {
                    quiet.insert(id.clone());
                }
                match self.tidy_copy(&root, entry, &id) {
                    Ok(true) => (self.shared.listed)(),
                    Ok(false) => {}
                    Err(why) => eprintln!("warning: the working copy of the task {id} stays ({why})"),
                }
            }
        }
        // Not in a test, where what runs is not its own to stop.
        if cfg!(not(test)) {
            self.quiet_down(&quiet);
        }
    }

    /// Whether anything changed.
    fn tidy_copy(&self, root: &str, entry: &Entry, id: &str) -> Result<bool, String> {
        let task = self.shared.tasks.get(id)?;
        if !std::path::Path::new(&task.copy.path).is_dir() || self.on_task(id).iter().any(|c| c.at_work()) {
            return Ok(false);
        }
        let standing = copy::look(&task.copy)?;
        let pull = task.pull.as_ref().map(|p| p.state.as_str());
        // Its commits are safe in its branch, but while it is under way its agent goes on here.
        let over = entry.stage == Stage::Dropped || standing.commits == 0 || pull == Some("MERGED") || (entry.accepted && pull != Some("OPEN"));
        if !over {
            return Ok(false);
        }
        if standing.uncommitted == 0 || task.done_ms.is_none() {
            let left = self.finish_task(id).map_err(|e| e.message)?;
            if !left.here {
                self.shared.tasks.drop_saved_branch(id)?;
                return Ok(true);
            }
        }
        self.shared.pools.change(root, |p| p.ask_of_copy(entry.n, root, standing.uncommitted))
    }

    /// The pull request of a task was merged, by whomever. It is done, and what waited
    /// for it may start. Says whether it is one of a pool.
    pub(super) fn task_merged(&self, task: &str) -> bool {
        let mut pooled = false;
        for (root, pool) in self.shared.pools.all() {
            let Some(entry) = pool.tasks.iter().find(|t| t.task.as_deref() == Some(task)) else { continue };
            pooled = true;
            let n = entry.n;
            if entry.stage == Stage::Done {
                continue;
            }
            let _ = self.shared.pools.change(&root, |p| p.task_mut(n).map(|t| t.stage = Stage::Done));
            self.advance_pool(&root);
        }
        pooled
    }
}

/// The tools for a pool.
fn tools() -> Vec<Value> {
    let text = |about: &str| json!({ "type": "string", "description": about });
    let number = |about: &str| json!({ "type": "integer", "description": about });
    let tool = |name: &str, about: &str, required: &[&str], properties: Value| json!({
        "name": name, "description": about, "inputSchema": { "type": "object", "required": required, "properties": properties },
    });
    vec![
        tool("read_pool", "The tasks of this session and the questions to the person, as they stand now: the agents' states, branches, working copies and pull requests.", &[], json!({})),
        tool("add_tasks", "Add tasks to the pool. Each that waits for nothing is started at once, by an agent of its own.", &["tasks"], json!({ "tasks": {
            "type": "array", "minItems": 1, "items": { "type": "object", "required": ["title", "brief"], "properties": {
                "title": text("A few words, for the person."),
                "brief": text(&format!("Everything its agent needs to know: it sees nothing of this conversation. What to build, where, and how to tell it is done. {READABLE}")),
                "after": { "type": "array", "items": { "type": "integer" }, "description": "The numbers of the tasks that are to be done first. Those of one call are numbered on from the last in the pool." },
                "issue": text("The address of the issue it is the work of, as https://github.com/owner/name/issues/12."),
                "role": { "type": "string", "enum": ["code", "hard", "review", "gather"], "description": "Who it is for. `code` if left out." },
                "of": { "type": "integer", "description": "For a review: the number of the task whose changes it reads." },
                "own": { "type": "boolean", "description": "You do it yourself, in this folder. For what is worth a report but not an agent." },
            } },
        } })),
        tool("change_task", "Change a task that has not begun, set one aside, drop it, or make it ready again. One set aside or dropped is stopped.", &["n"], json!({
            "n": number("Its number."), "to": { "type": "string", "enum": ["ready", "aside", "dropped"] },
            "title": text("Another title."), "brief": text("Another brief."), "after": { "type": "array", "items": { "type": "integer" } },
        })),
        tool("report_task", "Say that a task is done. The person sees this as a card.", &["n", "changed", "checked"], json!({
            "n": number("Its number."), "changed": text("What is different now, in a sentence the person understands without the code."),
            "checked": text("What was run or looked at, and how it came out. Say what was not checked."),
            "unreviewed": text("Why nobody reviewed it, if nobody did."),
            "pictures": { "type": "array", "description": "Where the change can be seen, how it looked before and how it looks now, taken the same way.",
                "items": { "type": "object", "required": ["path", "about"], "properties": { "path": text("The path of a PNG, JPEG, WebP or GIF."), "about": text("`Before`, `After`, or what it shows.") } } },
        })),
        tool("ask_person", "Put a question to the person. It is kept until it is answered, and the answer comes as a message.", &["text"], json!({
            "text": text("The question, which they read without knowing what you are at."),
            "task": number("The task it is about, by its number."),
            "options": { "type": "array", "items": { "type": "string" }, "description": "Answers to pick from, if there are a few." },
            "chose": text("What you do until it is answered. Leave it out only if the task cannot go on."),
            "why": text("Why you chose that."),
            "dear": { "type": "boolean", "description": "It is hard to change later. Nothing of the task is merged before the answer." },
        })),
        tool("merging_releases", "Say that what is merged in this project goes to real users by itself. Merging is then put to the person each time.", &["how"], json!({
            "how": text("How you know."),
        })),
        tool("task_failed", "Say that what a task's agent did is not right and it has to try again. The first time it goes on, the second time a stronger model takes it, and the third time it is set aside.", &["n", "tried"], json!({
            "n": number("Its number."), "tried": text("What was tried, and what came of it."),
        })),
        tool("name_session", "Give this session a short name, unless the person has given it one.", &["title"], json!({
            "title": text("Two to five words, in the person's language."),
        })),
        tool("close_question", "Close a question whose answer you found yourself.", &["n", "how"], json!({
            "n": number("Its number."), "how": text("The answer, and where you found it."),
        })),
    ]
}
