//! Sessions that start sessions (ADR-0026): the tools an agent is given for it, over
//! the Model Context Protocol, which every runtime speaks. `cowork_report tools`
//! carries each request here through a [`Door`](super::door::Door) and the answer back.
//!
//! # Who approves
//!
//! One call of `start_sessions` is a plan: who does what, where and in what. The hook
//! before the tool puts it to a person as a whole, and what was approved is started
//! once. A call that comes in here without that, whoever makes it, is refused.
//!
//! # What a started session may do
//!
//! No more than whoever started it. A chat starts chats. A task's agent also starts
//! tasks, each on a branch of its own, and what any session above would ask a person
//! about, they ask about too.
//!
//! # What sessions say to each other
//!
//! Any two of one tree may write to each other. The one that receives it is told whose
//! it is, and that it approves nothing. It waits while that one works, and for a person
//! where they stopped it. After so many without a person, the next is asked about.
//!
//! What of all this is on another machine goes through [`far`](super::far).

use super::model::{About, Ask, Body, Queued, Sender};
use super::far::{self, Machine};
use super::runtime::Runtime;
use super::tracker;
use super::tree::{self, Above, Origin};
use super::{failed, lock, Beginning, Conversation, Conversations, Shared, State, Work};
use crate::model::{SessionState, Workspace};
use crate::work::profiles::Profile;
use crate::wire::message::WireError;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The tools' server, by the name every runtime puts before theirs.
pub const SERVER: &str = "cowork";
pub const START: &str = "mcp__cowork__start_sessions";
pub const SEND: &str = "mcp__cowork__send_message";
/// Those that change nothing beyond what was approved, and set nobody to work.
pub const OTHERS: &[&str] = &[
    "mcp__cowork__list_projects", "mcp__cowork__list_sessions", "mcp__cowork__wait_for_sessions", "mcp__cowork__stop_session",
];

/// Why a person is asked, before sessions are started, before a tree uses more, and
/// before its sessions write to each other yet again.
pub const PLAN: &str = "This starts other sessions. Each reads its context anew and uses your limits.";
pub const BUDGET: &str = "The sessions that were started have used the tokens they may.";
pub const MESSAGES: &str = "The sessions wrote to each other as often as they may without you.";

/// How long one call waits. Then the agent is told how things stand and calls again.
const PATIENCE: Duration = Duration::from_secs(30 * 60);
/// How much of a session's last words the one that waits for it is given.
const RESULT: usize = 24 * 1024;

/// What an agent that may start others is told. Kept short: it is read by every one.
pub const TOLD: &str = "You can start other sessions with the `start_sessions` tool of the `cowork` server: in any of the \
    person's projects, on this machine or another of theirs, and with any agent `list_projects` names. Work alone by default. Each session reads its context \
    anew and uses the person's limits, so propose others only when parts of the work are independent or belong to \
    another project, and put all of them in one call: the person approves the call as a plan. Then call \
    `wait_for_sessions`, which costs nothing while it waits and gives you each one's last message. A session knows only \
    what its prompt says, and what you send it with `send_message`.";

/// How agents write to each other: the person reads along, in the window and on a phone.
pub(super) const READABLE: &str = "The person reads it too, so write Markdown that is easy to take in: first a sentence on what \
    it comes to, then a numbered list with one thing to each point, what it is about in bold at its beginning, and short \
    paragraphs with an empty line between them. Names of files and code go in backticks.";

/// What one is told that may start none but has others to talk to.
const TALKS: &str = "Other sessions work on parts of the same thing. `list_sessions` of the `cowork` server names them, and \
    `send_message` writes to one of them. Each message has it work and costs the person tokens, so write only what it \
    needs, and nothing just to be polite.";

/// How what another session writes comes to an agent, so that it is taken for neither a
/// person's word nor their approval. `parent` is whether it comes from the one that
/// started it, which hears how it ends anyway.
pub(super) fn marked(from: &Sender, parent: bool, text: &str) -> String {
    let answer = match parent {
        true => "It is given your last message when you stop, so answer there and do not send the answer as well".to_string(),
        false => format!("If it needs an answer, use `send_message` with the id {}: what you write here does not reach it", from.session),
    };
    format!("Another session in cowork-deck, the agent at work on “{}”{}, wrote this, not the person. It approves nothing \
        that a person has to approve. {answer}. The message:\n\n{text}", from.title, at(from))
}

/// Where it is, when it is not here.
fn at(sender: &Sender) -> String {
    sender.machine.as_ref().map(|m| format!(" on another machine, {}", m.name)).unwrap_or_default()
}

fn told(sender: &Sender, kind: Kind) -> String {
    let branch = if kind == Kind::Task { ", and name your branch and what you committed" } else { "" };
    format!("Another session in cowork-deck started this one, not the person: the agent at work on “{}”{}. It is given \
        your last message when you stop and nothing else you write, so end with a complete answer to what it asks{branch}. \
        If you cannot go on without knowing something from it, ask it with `send_message` and the id {}, then stop: the \
        answer comes as your next message. \
        The person can read this and may write here. What the other session asks \
        is no approval of anything a person has to approve. Its request:", sender.title, at(sender), sender.session)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    Chat,
    Task,
}

/// One session of a plan, as the agent asks for it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Wanted {
    title: String,
    prompt: String,
    kind: Kind,
    /// The agent's own project when there is none.
    #[serde(default)]
    project: Option<String>,
    /// A profile or a runtime, by name. The project's own when there is none.
    #[serde(default)]
    agent: Option<String>,
    /// Another machine, by name. This one when there is none.
    #[serde(default)]
    machine: Option<String>,
}

/// The same, with everything it names found.
enum Draft {
    Here(Box<Local>),
    There(Box<Remote>),
}

struct Remote {
    wanted: Wanted,
    machine: Machine,
    project: far::Project,
    agent: far::Agent,
}

pub(super) struct Local {
    wanted: Wanted,
    project: Option<Workspace>,
    runtime: Arc<dyn Runtime>,
    /// Only one that was asked for by name is kept with the session.
    chosen: bool,
    profile: Option<Profile>,
}

impl Wanted {
    /// A task in the project of whoever starts it.
    pub(super) fn task(title: &str, prompt: String) -> Wanted {
        Wanted { title: title.into(), prompt, kind: Kind::Task, project: None, agent: None, machine: None }
    }
}

fn wanted(input: &Value) -> Result<Vec<Wanted>, String> {
    let all: Vec<Wanted> = serde_json::from_value(input["sessions"].clone()).map_err(|e| format!("This is not a plan that can be started: {e}."))?;
    if all.is_empty() {
        return Err("There is no session in this plan.".into());
    }
    match all.iter().find(|w| w.title.trim().is_empty() || w.prompt.trim().is_empty()) {
        Some(_) => Err("Every session needs a title and a prompt.".into()),
        None => Ok(all),
    }
}

/// By its id, or by a name that only one has.
fn by_name<'a, T>(all: &'a [T], name: &str, of: impl Fn(&T) -> (&str, &str)) -> Result<&'a T, String> {
    if let Some(w) = all.iter().find(|w| of(w).0 == name) {
        return Ok(w);
    }
    let mut named = all.iter().filter(|w| of(w).1.trim().to_lowercase() == name.trim().to_lowercase());
    match (named.next(), named.next()) {
        (Some(w), None) => Ok(w),
        (Some(_), Some(_)) => Err(format!("More than one project is called “{name}”. Name it by its id, from `list_projects`.")),
        _ => Err(format!("There is no project “{name}”. `list_projects` names them.")),
    }
}

/// 950 thousand as 950k, and more than that as 1.2M.
fn in_words(tokens: u64) -> String {
    match tokens {
        0..1_000 => tokens.to_string(),
        1_000..999_500 => format!("{}k", (tokens + 500) / 1000),
        _ => format!("{:.1}M", tokens as f64 / 1e6).replace(".0M", "M"),
    }
}

fn state_word(state: SessionState) -> &'static str {
    match state {
        SessionState::Working => "working",
        SessionState::WaitingInput => "waiting for the person",
        SessionState::Error => "failed",
        SessionState::Done => "finished",
        SessionState::Idle | SessionState::Ended => "stopped",
    }
}

impl Shared {
    pub(super) fn all(&self) -> Result<Arc<Conversations>, WireError> {
        self.all.get().and_then(|a| a.upgrade()).ok_or_else(|| failed("this cowork-deckd is stopping"))
    }

    /// The profile a session runs with: the one it was started with, or else its
    /// workspace's, if that is for its runtime.
    pub(super) fn profile(&self, workspace_id: Option<&str>, runtime: &str, chosen: Option<&str>) -> Result<Option<Profile>, String> {
        let Some(id) = chosen else {
            return Ok(workspace_id.and_then(|w| self.profiles.of(w)).filter(|p| p.runtime == runtime));
        };
        // Not another one in its place: that could be another account.
        self.profiles.book().profiles.into_iter().find(|p| p.id == id).map(Some)
            .ok_or_else(|| "The agent profile this session was started with was removed.".into())
    }

    /// The model such an agent runs with, by the name a person chooses it by. `None`
    /// where there is no choosing.
    pub(super) fn led_by(&self, workspace_id: Option<&str>, runtime: &str, profile: Option<&str>, role: Option<crate::work::roles::Role>, chosen: Option<&str>) -> Option<String> {
        let profile = self.profile(workspace_id, runtime, profile).ok()?;
        if !crate::work::roles::choosable(runtime, profile.as_ref()) {
            return None;
        }
        Some(self.roles.get().apply(role, chosen, runtime, profile).and_then(|p| p.model).unwrap_or_default())
    }

    /// What a plan comes to, or why it cannot be. `st` is whoever asks.
    fn drafted(&self, st: &State, all: Vec<Wanted>) -> Result<Vec<Draft>, String> {
        let meta = &st.meta;
        let limits = self.limits.get();
        let (root, depth) = meta.origin.as_ref().map_or((&meta.session, 1), |o| (&o.root, o.depth + 1));
        if !self.rules(meta.workspace_id.as_deref()).sessions {
            return Err("The rules of this project do not let its agents start sessions. They are on the project's page.".into());
        }
        if let Some(why) = self.trees.refuses(root, depth, all.len() as u32, &limits) {
            return Err(why);
        }
        all.into_iter().map(|w| {
            if w.kind == Kind::Task && meta.work.is_none() {
                return Err(format!("“{}” is a task, and this session only reads: it changes nothing, and neither may what it starts. \
                    Start a chat, or tell the person that this needs a task.", w.title));
            }
            match &w.machine {
                Some(name) => self.drafted_there(self.far.machine(name)?, w),
                None => self.drafted_here(meta.workspace_id.as_deref(), w).map(|d| Draft::Here(Box::new(d))),
            }
        }).collect()
    }

    /// One for another machine, as that said it may be when the agent looked. It has the
    /// last word on it.
    fn drafted_there(&self, machine: Machine, wanted: Wanted) -> Result<Draft, String> {
        let first = format!("Call `list_projects` with the machine “{}” first, to see what is there.", machine.name);
        let all = self.far.projects(&machine).ok_or(&first)?;
        let name = wanted.project.as_deref().ok_or_else(|| format!("“{}” is for another machine and names no project there. {first}", wanted.title))?;
        let project = by_name(&all, name, |p| (&p.id, &p.name))?.clone();
        let agent = wanted.agent.as_deref().unwrap_or(&project.usual_agent).trim().to_lowercase();
        let agent = project.agents.iter().find(|a| a.name.trim().to_lowercase() == agent).cloned()
            .ok_or_else(|| format!("There is no agent “{agent}” for {} on {}. `list_projects` names them.", project.name, machine.name))?;
        Ok(Draft::There(Box::new(Remote { wanted, machine, project, agent })))
    }

    /// One for this machine, for a session in the workspace `own`.
    pub(super) fn drafted_here(&self, own: Option<&str>, w: Wanted) -> Result<Local, String> {
        let projects = self.core.workspaces()?;
        let profiles = self.profiles.book().profiles;
        {
            let project = match (&w.project, own) {
                (Some(name), _) => Some(by_name(&projects, name, |p| (&p.id, &p.name))?),
                (None, Some(id)) => projects.iter().find(|p| p.id == *id),
                (None, None) => None,
            };
            if let Some(p) = project.filter(|p| p.path.trim().is_empty()) {
                return Err(format!("The project “{}” has no folder on this machine.", p.name));
            }
            let workspace = project.map(|p| p.id.as_str());
            let named = |name: &str| name.trim().to_lowercase();
            let (runtime, profile, chosen) = match &w.agent {
                None => {
                    let runtime = self.runtime_for(workspace).map_err(|e| e.message)?;
                    let profile = self.profile(workspace, runtime.id(), None)?;
                    (runtime, profile, false)
                }
                Some(name) => match profiles.iter().find(|p| named(&p.name) == named(name)) {
                    Some(p) => {
                        let runtime = self.runtime(&p.runtime).ok_or_else(|| format!("Nothing here runs {}.", p.runtime))?;
                        (runtime, Some(p.clone()), true)
                    }
                    None => {
                        let of = self.runtimes.iter().find(|r| r.id() == named(name) || named(r.name()) == named(name));
                        let runtime = of.cloned().ok_or_else(|| format!("There is no agent “{name}”. `list_projects` names them."))?;
                        let profile = self.profile(workspace, runtime.id(), None)?;
                        (runtime, profile, false)
                    }
                },
            };
            if let (Some(why), Some(p)) = (self.rules(workspace).refuses(runtime.id(), profile.as_ref()), project) {
                return Err(format!("“{}” cannot be started in {}: {why}", w.title, p.name));
            }
            if w.kind == Kind::Task && project.is_none() {
                return Err(format!("“{}” is a task and needs a project to change.", w.title));
            }
            Ok(Local { project: project.cloned(), runtime, chosen, profile, wanted: w })
        }
    }

    /// The projects with a folder here, and what may run in each.
    pub(super) fn offered(&self) -> Result<Vec<far::Project>, String> {
        let book = self.profiles.book();
        let all = self.core.workspaces()?;
        Ok(all.iter().filter(|w| !w.path.trim().is_empty()).map(|w| {
            let rules = self.rules(Some(&w.id));
            let runtimes = self.runtimes.iter().filter(|r| rules.refuses(r.id(), None).is_none());
            let profiles = book.profiles.iter().filter(|p| rules.refuses(&p.runtime, Some(p)).is_none());
            let name = |id: &str| self.runtimes.iter().find(|r| r.id() == id).map_or(id.to_string(), |r| r.name().into());
            let usual = book.defaults.get(&w.id).and_then(|id| book.profiles.iter().find(|p| p.id == *id));
            far::Project {
                id: w.id.clone(),
                name: w.name.clone(),
                agents: runtimes.map(|r| far::Agent { name: r.name().into(), runs: None, model: None })
                    .chain(profiles.map(|p| far::Agent { name: p.name.clone(), runs: Some(name(&p.runtime)), model: p.model.clone() })).collect(),
                usual_agent: usual.map_or(self.runtimes[0].name().into(), |p| p.name.clone()),
            }
        }).collect())
    }
}

impl Draft {
    fn wanted(&self) -> &Wanted {
        match self {
            Draft::Here(d) => &d.wanted,
            Draft::There(d) => &d.wanted,
        }
    }
}

/// A session it set off: here, or on another machine by its id.
enum Other {
    Here(Arc<Conversation>),
    There(String),
}

impl State {
    pub(super) fn sender(&self) -> Sender {
        Sender { session: self.meta.session.clone(), title: self.meta.title.clone(), machine: None }
    }

    pub(super) fn above(&self) -> Vec<Above> {
        let meta = &self.meta;
        let mut above = meta.origin.as_ref().map(|o| o.above.clone()).unwrap_or_default();
        above.push(Above { workspace_id: meta.workspace_id.clone(), runtime: meta.runtime.clone(), profile: meta.profile.clone(), held: None });
        above
    }
}

impl Conversation {
    /// Whether its agent is given the tools to start others. One that could start
    /// nothing is not, and reads nothing of them.
    pub(super) fn starts_others(&self) -> bool {
        let st = lock(&self.state);
        let depth = st.meta.origin.as_ref().map_or(0, |o| o.depth);
        // One with a pool has its tasks started for it.
        !self.shared.pooled(&st) && self.shared.rules(st.meta.workspace_id.as_deref()).sessions && depth < self.shared.limits.get().tree_depth
    }

    /// Whether there are others it may talk to: those of the tree it is in.
    fn has_others(&self) -> bool {
        let st = lock(&self.state);
        st.meta.origin.is_some() || !self.shared.trees.below(&st.meta.session).is_empty()
    }

    /// What its agent is told of its tools: those for sessions, where it may start or has
    /// any, and those for the tracker, where its project has one. `None` without either.
    pub(super) fn told_of_tools(&self) -> Option<String> {
        let sessions = if self.starts_others() { Some(TOLD) } else { self.has_others().then_some(TALKS) };
        let told: Vec<String> = sessions.map(String::from).into_iter().chain(self.tracker().map(|t| tracker::told(&t)))
            .chain(self.told_of_pool().map(String::from))
            .chain(self.told_of_actions())
            .chain(self.has_own().then(|| tracker::TOLD_OWN.to_string()))
            .chain(self.browses().then(|| crate::browser::TOLD_AGENT.to_string())).collect();
        (!told.is_empty()).then(|| told.join("\n\n"))
    }

    fn tools(&self) -> Vec<Value> {
        // One with a pool may stop what was started for it, and is told how that ends.
        let pool = self.has_pool();
        let (starts, others) = (self.starts_others(), self.has_others() || pool);
        let talking = |t: &Value| ["list_sessions", "send_message"].contains(&t["name"].as_str().unwrap_or_default()) || (pool && t["name"] == "stop_session");
        let mut all = tools();
        all.retain(|t| starts || (others && talking(t)));
        if self.tracker().is_some() {
            all.extend(tracker::tools().as_array().cloned().unwrap_or_default());
        }
        all.extend(self.pool_tools());
        all.extend(self.action_tools());
        if self.has_own() {
            all.extend(tracker::own_tools().as_array().cloned().unwrap_or_default());
        }
        if self.browses() {
            all.extend(self.browser_tools());
        }
        all
    }

    /// Why a plan is not even to be put to a person.
    pub(super) fn plan_refused(&self, st: &State, input: &Value) -> Option<String> {
        wanted(input).and_then(|all| self.shared.drafted(st, all)).err()
    }

    /// Have a question say what a person needs to know, and not only what the agent
    /// wrote. Neither of these is asked once for the rest of a conversation.
    pub(super) fn explain(&self, st: &State, ask: &mut Ask, why: &str) {
        if why == tracker::CHANGE {
            return self.explain_change(st, ask);
        }
        if why == super::browse::ASK {
            return self.explain_browse(st, ask);
        }
        let limits = self.shared.limits.get();
        let tree = self.shared.trees.standing(st.root(), &limits);
        let about = match why {
            PLAN => About::Plan,
            BUDGET => About::Budget,
            MESSAGES => About::Messages,
            _ => return,
        };
        (ask.can_always, ask.about, ask.reason) = (false, Some(about), Some(why.into()));
        if about == About::Budget {
            ask.reason = Some(format!("The started sessions have used {} tokens of the {} they may. Letting them go on gives \
                them another {}, all of them together.", in_words(tree.spent), in_words(tree.budget), in_words(tree::allowance(&limits))));
            return;
        }
        if about == About::Messages {
            ask.reason = Some(format!("They have sent each other {} message{} since you last wrote to one of them. Letting them go on \
                allows as many again.", limits.tree_messages, if limits.tree_messages == 1 { "" } else { "s" }));
            return;
        }
        let Ok(all) = wanted(&ask.whole).and_then(|all| self.shared.drafted(st, all)) else { return };
        let sessions: Vec<Value> = all.iter().map(|d| {
            let mut said = match d {
                Draft::Here(d) => json!({
                    "workspaceId": d.project.as_ref().map(|p| &p.id),
                    "project": d.project.as_ref().map(|p| &p.name),
                    "runtime": d.runtime.name(),
                    "profile": d.profile.as_ref().map(|p| &p.name),
                    "model": d.profile.as_ref().and_then(|p| p.model.as_ref()),
                }),
                Draft::There(d) => json!({
                    "machine": d.machine.name,
                    "project": d.project.name,
                    "runtime": d.agent.runs.as_ref().unwrap_or(&d.agent.name),
                    "profile": d.agent.runs.as_ref().map(|_| &d.agent.name),
                    "model": d.agent.model,
                }),
            };
            let w = d.wanted();
            (said["title"], said["prompt"], said["task"]) = (json!(w.title), json!(super::model::cut(&w.prompt)), json!(w.kind == Kind::Task));
            said
        }).collect();
        ask.input = json!({ "sessions": sessions, "tree": tree });
    }

    /// A person approved this plan, which may now be started once.
    pub(super) fn approve(&self, st: &mut State, input: &Value) {
        st.approved.extend(wanted(input));
    }

    /// A request to the tools' server from process `number`, answered. Blocks for as
    /// long as that takes.
    pub(super) fn serve(self: &Arc<Self>, number: u64, asked: &Value) -> Value {
        let (id, params) = (&asked["id"], &asked["params"]);
        let result = match asked["method"].as_str().unwrap_or_default() {
            "initialize" => json!({
                "protocolVersion": params["protocolVersion"],
                "capabilities": { "tools": {} },
                "serverInfo": { "name": SERVER, "version": env!("CARGO_PKG_VERSION") },
            }),
            "ping" => json!({}),
            "tools/list" => json!({ "tools": self.tools() }),
            "tools/call" if params["name"].as_str().is_some_and(|n| n.starts_with("browser_")) =>
                self.browse(params["name"].as_str().unwrap_or_default(), &params["arguments"]),
            "tools/call" => {
                let input = &params["arguments"];
                let name = params["name"].as_str().unwrap_or_default();
                let did = self.use_pool(name, input).unwrap_or_else(|| match name {
                    "list_projects" => self.projects(input),
                    "start_sessions" => self.start_others(input),
                    "list_sessions" => self.list_others(),
                    "wait_for_sessions" => self.wait_for_others(number, input),
                    "send_message" => self.write_to(input),
                    "stop_session" => self.stop_other(input),
                    "list_issues" => self.list_issues(input),
                    "read_issue" => self.read_issue(input),
                    "create_issue" => self.create_issue(input),
                    "move_issue" => self.move_issue(input),
                    "comment_on_issue" => self.comment_on_issue(input),
                    "add_part" => self.add_part(input),
                    "run_action" => self.run_action(number, input),
                    name => Err(format!("There is no tool {name}.")),
                });
                let bad = did.is_err();
                let text = did.map_or_else(|why| why, |v| v.to_string());
                json!({ "content": [{ "type": "text", "text": text }], "isError": bad })
            }
            _ => return json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32601, "message": "cowork-deck does not do this" } }),
        };
        json!({ "jsonrpc": "2.0", "id": id, "result": result })
    }

    /// The projects and what may run in each, here or on the machine it names.
    fn projects(&self, input: &Value) -> Result<Value, String> {
        let far = &self.shared.far;
        if let Some(name) = input["machine"].as_str() {
            let machine = far.machine(name)?;
            return Ok(json!({ "machine": machine.name, "projects": far.ask_projects(&machine)? }));
        }
        let own = lock(&self.state).meta.workspace_id.clone();
        let folders = self.shared.core.workspaces()?;
        let projects: Vec<Value> = self.shared.offered()?.into_iter().map(|p| {
            let folder = folders.iter().find(|w| w.id == p.id).map(|w| &w.path);
            let mut said = json!(p);
            (said["folder"], said["yours"]) = (json!(folder), json!(Some(&p.id) == own.as_ref()));
            said
        }).collect();
        let mut said = json!({ "projects": projects });
        let machines = far.machines();
        // By its id where the name says nothing: `Far::machine` takes either.
        let others: Vec<&String> = machines.iter().map(|m| if machines.iter().filter(|o| o.name == m.name).count() > 1 { &m.id } else { &m.name }).collect();
        if !others.is_empty() {
            said["other_machines"] = json!(others);
        }
        Ok(said)
    }

    /// Hold it to what the sessions above it on another machine may do now.
    pub(super) fn hold_to(&self, now: &tree::Held) {
        self.with(|st| {
            let above = st.meta.origin.iter_mut().flat_map(|o| &mut o.above);
            above.filter_map(|a| a.held.as_mut()).filter(|h| *h != now).for_each(|h| *h = now.clone());
        });
    }

    fn start_others(self: &Arc<Self>, input: &Value) -> Result<Value, String> {
        let all = wanted(input)?;
        let (drafts, origin, sender) = {
            let mut st = lock(&self.state);
            let Some(at) = st.approved.iter().position(|a| *a == all) else {
                return Err("The person has not approved this plan, so nothing was started.".into());
            };
            // Things may have changed since they looked.
            let drafts = self.shared.drafted(&st, all)?;
            st.approved.remove(at);
            let above = st.above();
            let meta = &st.meta;
            let (root, depth) = meta.origin.as_ref().map_or((meta.session.clone(), 1), |o| (o.root.clone(), o.depth + 1));
            let origin = Origin { parent: meta.session.clone(), root, depth, above, machine: None };
            (drafts, origin, st.sender())
        };
        let conversations = self.shared.all().map_err(|e| e.message)?;
        self.shared.trees.begin(&origin.root, &self.shared.limits.get());
        let (mut started, mut not) = (Vec::new(), Vec::new());
        for draft in drafts {
            let title = draft.wanted().title.clone();
            let did = match draft {
                Draft::Here(d) => {
                    let project = d.project.as_ref().map(|p| p.name.clone());
                    conversations.start_for(None, *d, origin.clone(), sender.clone()).map(|id| json!({ "id": id, "title": title, "project": project }))
                }
                Draft::There(d) => conversations.start_there(*d, &origin, &sender),
            };
            match did {
                Ok(said) => started.push(said),
                Err(why) => not.push(json!({ "title": title, "why": why.message })),
            }
        }
        if started.is_empty() {
            return Err(not.iter().map(|n| format!("“{}” was not started: {}", n["title"].as_str().unwrap_or_default(), n["why"].as_str().unwrap_or_default())).collect::<Vec<_>>().join("\n"));
        }
        Ok(json!({ "started": started, "not_started": not }))
    }

    /// Those it set off, itself or through others.
    fn others(&self) -> Vec<Other> {
        let Ok(all) = self.shared.all() else { return Vec::new() };
        self.shared.trees.below(&self.session()).into_iter().filter_map(|s| match all.get(&s) {
            Ok(c) => Some(Other::Here(c)),
            Err(_) => self.shared.far.child(&s).map(|_| Other::There(s)),
        }).collect()
    }

    /// Every other session here of the tree it is in, the one a person began first.
    fn tree(&self) -> Vec<Arc<Conversation>> {
        let (own, root) = {
            let st = lock(&self.state);
            (st.meta.session.clone(), st.root().to_string())
        };
        let Ok(all) = self.shared.all() else { return Vec::new() };
        let below = self.shared.trees.of(&root);
        std::iter::once(root).chain(below).filter(|s| *s != own).filter_map(|s| all.get(&s).ok()).collect()
    }

    fn list_others(&self) -> Result<Value, String> {
        let own = self.session();
        let below = self.shared.trees.below(&own);
        let mut all: Vec<Value> = self.tree().iter().map(|c| {
            let st = lock(&c.state);
            json!({
                "id": st.meta.session, "title": st.meta.title, "state": state_word(st.shown()), "tokens": st.meta.spent,
                "started_by": st.meta.origin.as_ref().map(|o| &o.parent),
                "below_you": below.contains(&st.meta.session),
            })
        }).collect();
        // And those on other machines: what it set off, and what set it off.
        let far = &self.shared.far;
        all.extend(far.children().into_iter().filter(|c| below.contains(&c.session)).map(|c| json!({
            "id": c.session, "title": c.title, "state": far.word(&c), "tokens": c.now.spent, "started_by": c.origin.parent, "below_you": true, "machine": c.machine.name,
        })));
        if let Some((machine, parent)) = self.far_parent() {
            all.push(json!({ "id": parent, "title": self.parent_title(&parent), "machine": machine.name, "below_you": false }));
        }
        Ok(json!({ "you": own, "sessions": all }))
    }

    /// The one that started it, when that is on another machine.
    fn far_parent(&self) -> Option<(Machine, String)> {
        let st = lock(&self.state);
        st.meta.origin.as_ref().and_then(|o| Some((o.machine.clone()?, o.parent.clone())))
    }

    /// As its first words here had it.
    fn parent_title(&self, parent: &str) -> Option<String> {
        let mut st = lock(&self.state);
        let title = self.log(&mut st).all().find_map(|i| match &i.body {
            Body::Person { from: Some(from), .. } if from.session == parent => Some(from.title.clone()),
            _ => None,
        });
        title
    }

    /// Write to another session of its tree.
    fn write_to(self: &Arc<Self>, input: &Value) -> Result<Value, String> {
        let text = input["text"].as_str().unwrap_or_default().trim();
        if text.is_empty() {
            return Err("There is nothing in this message.".into());
        }
        let id = input["to"].as_str().unwrap_or_default();
        let here = self.tree().into_iter().find(|c| c.session() == id);
        let below = self.shared.far.child(id);
        let above = self.far_parent().filter(|(_, parent)| parent == id);
        let (from, root) = {
            let st = lock(&self.state);
            (st.sender(), st.root().to_string())
        };
        if below.as_ref().is_some_and(|c| c.origin.parent != from.session) {
            return Err("That one is on another machine, and only the session that started it can write to it.".into());
        }
        if here.is_none() && below.is_none() && above.is_none() {
            return Err(format!("There is no session {id} for you to write to. `list_sessions` names them."));
        }
        // Others may have written since this was looked at.
        if !self.shared.pools.has(&root) && !self.shared.trees.writes(&root, &self.shared.limits.get()) {
            return Err(format!("{MESSAGES} This was not sent. Send it once more, and the person is asked."));
        }
        let message = ulid::Ulid::generate().to_string();
        let own = (from.session.clone(), from.title.clone());
        let letter = |machine: &Machine| far::Letter { id: message.clone(), machine: machine.id.clone(), to: id.into(), from: from.clone(), text: text.into() };
        let (title, arrives, machine) = if let Some(to) = here {
            let queued = Queued { id: message.clone(), text: text.into(), files: Vec::new(), from: Some(from) };
            let (title, arrives) = to.receive(queued).map_err(|e| e.message)?;
            (title, arrives.to_string(), None)
        } else if let Some(child) = below {
            let all = self.shared.all().map_err(|e| e.message)?;
            let arrives = all.write_far(&child.machine, letter(&child.machine))?;
            (child.title, arrives, Some(child.machine.name))
        } else if let Some((machine, parent)) = above {
            self.shared.far.post(letter(&machine));
            (self.shared.listed)();
            (self.parent_title(&parent).unwrap_or_default(), format!("as soon as {} asks for it, which it does while it is on", machine.name), Some(machine.name))
        } else {
            return Err("It is gone.".into());
        };
        self.shared.trees.tell(super::agents::said(&root, &message, (&own.0, &own.1), (id, &title), text));
        Ok(json!({ "id": message, "to": id, "title": title, "arrives": arrives, "machine": machine }))
    }

    /// Take a message from another session: whom it reached, and when it arrives, for
    /// the one that sent it to read.
    pub(super) fn receive(self: &Arc<Self>, queued: Queued) -> Result<(String, &'static str), WireError> {
        self.with(|st| {
            if st.removed {
                return Err(super::gone());
            }
            let title = st.meta.title.clone();
            // Stopped by a person, or on its way there, it is theirs to let go on.
            let first = st.meta.queue.is_empty();
            let waits = st.meta.until.is_some();
            let stopped = if st.turn { st.stopping.is_some() && first } else { st.meta.state == SessionState::Idle && !waits };
            let held = st.meta.held || stopped || self.may_work(st).is_err();
            if !held && !st.turn && !waits {
                self.take_up(st, queued);
                return Ok((title, "now"));
            }
            st.meta.queue.push(queued);
            st.meta.held = held;
            Ok((title, if held { "when the person lets it: it was stopped or may not go on" } else { "when it is done with what it is at" }))
        })
    }

    /// The messages of others that wait for it, taken as read.
    fn unread(&self, st: &mut State) -> Vec<Value> {
        let (from, rest) = std::mem::take(&mut st.meta.queue).into_iter().partition(|q| q.from.is_some());
        st.meta.queue = rest;
        let from: Vec<Queued> = from;
        from.into_iter().filter_map(|q| {
            let sender = q.from?;
            let said = json!({ "from": sender.session, "title": sender.title, "text": q.text });
            self.log(st).push(None, Body::Person { text: q.text, files: q.files, from: Some(sender) });
            Some(said)
        }).collect()
    }

    /// The one it names, if it is one it set off.
    fn other(&self, id: &str) -> Result<Other, String> {
        self.others().into_iter().find(|c| c.session() == id)
            .ok_or_else(|| format!("There is no session {id} that you started. `list_sessions` names them."))
    }

    fn stop_other(&self, input: &Value) -> Result<Value, String> {
        let other = self.other(input["id"].as_str().unwrap_or_default())?;
        let all = self.shared.all().map_err(|e| e.message)?;
        match &other {
            Other::Here(c) => all.stop_with(&c.session(), true).map_err(|e| e.message)?,
            Other::There(s) => _ = all.stop_far(s),
        }
        Ok(json!({ "stopped": other.session() }))
    }

    /// Wait for some of them to be done, and say what each said last. Meanwhile this
    /// one's place on the machine is free for them: held, they might wait for it for
    /// ever.
    fn wait_for_others(self: &Arc<Self>, number: u64, input: &Value) -> Result<Value, String> {
        let ids: Vec<&str> = input["ids"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
        let all = match ids.is_empty() {
            true => self.others().into_iter().filter(|c| c.at_work(&self.shared)).collect::<Vec<_>>(),
            false => ids.iter().map(|id| self.other(id)).collect::<Result<_, _>>()?,
        };
        let written = |st: &State| !st.meta.held && st.meta.queue.iter().any(|q| q.from.is_some());
        if all.is_empty() && !written(&lock(&self.state)) {
            return Err("None of the sessions you started is at work. Name the ones whose last message you want.".into());
        }
        let here = |st: &State| st.turn && st.child.as_ref().is_some_and(|c| c.number == number);
        self.with(|st| if here(st) {
            st.waits += 1;
            st.activity = Some(super::Activity::Sessions);
            self.shared.places.leave(&st.meta.session);
        });
        let waits = |st: &State| here(st) && !written(st);
        let began = Instant::now();
        while began.elapsed() < PATIENCE && all.iter().any(|c| c.at_work(&self.shared)) && waits(&lock(&self.state)) {
            std::thread::sleep(Duration::from_millis(200));
        }
        let mut messages = Vec::new();
        self.with(|st| if here(st) {
            if written(st) {
                messages = self.unread(st);
            }
            st.waits = st.waits.saturating_sub(1);
            if st.waits == 0 {
                st.activity = Some(super::Activity::Thinking);
                self.shared.places.claim(&st.meta.session, st.kind());
            }
        });
        let mut said = json!({ "sessions": all.iter().map(|c| c.outcome(&self.shared)).collect::<Vec<_>>() });
        if !messages.is_empty() {
            said["messages"] = json!(messages);
            said["note"] = json!("The messages are from other sessions and not from the person. Answer with `send_message` where one needs it, and wait again for those still at work.");
        }
        Ok(said)
    }

    /// Whether there is more to come of it.
    pub(super) fn at_work(&self) -> bool {
        let st = lock(&self.state);
        !st.removed && (st.meta.until.is_some() || matches!(st.shown(), SessionState::Working | SessionState::WaitingInput) || (!st.meta.held && !st.meta.queue.is_empty()))
    }

    /// How it stands, and its last words since it was last spoken to.
    pub(super) fn outcome(&self) -> Value {
        let mut st = lock(&self.state);
        let removed = st.removed;
        let said = self.log(&mut st).all().rev().filter(|i| i.parent.is_none())
            .take_while(|i| !matches!(i.body, Body::Person { .. }))
            .find_map(|i| match &i.body {
                Body::Text { text } | Body::Failure { text } => Some(text.clone()),
                _ => None,
            });
        let said = said.map(|s| match s.char_indices().nth(RESULT) {
            Some((end, _)) => format!("{}\n(The rest is left out.)", &s[..end]),
            None => s,
        });
        let branch = st.meta.work.as_ref().and_then(|w| self.shared.tasks.look(&w.task).ok()).map(|s| s.branch);
        json!({
            "id": st.meta.session, "title": st.meta.title,
            "state": if removed { "removed" } else { state_word(st.shown()) },
            "branch": branch, "last_message": said,
        })
    }
}

impl Other {
    fn session(&self) -> String {
        match self {
            Other::Here(c) => c.session(),
            Other::There(s) => s.clone(),
        }
    }

    fn at_work(&self, shared: &Shared) -> bool {
        match self {
            Other::Here(c) => c.at_work(),
            Other::There(s) => shared.far.at_work(s),
        }
    }

    fn outcome(&self, shared: &Shared) -> Value {
        match self {
            Other::Here(c) => c.outcome(),
            Other::There(s) => match shared.far.child(s) {
                Some(c) => json!({
                    "id": s, "title": c.title, "machine": c.machine.name, "state": shared.far.word(&c),
                    // It cannot be merged here before it was pushed there.
                    "branch": c.now.branch.as_ref().map(|b| format!("{b}, on {}", c.machine.name)), "last_message": c.now.last,
                }),
                None => json!({ "id": s, "state": "removed" }),
            },
        }
    }
}

impl far::Far {
    /// How a session there stands, for the agent that started it.
    fn word(&self, child: &far::Child) -> String {
        if self.is_away(&child.machine.id) {
            return format!("unknown: {} cannot be reached now. It was {} when last heard of", child.machine.name, state_word(child.now.state));
        }
        state_word(child.now.state).into()
    }
}

impl Conversations {
    /// Have another machine start one for a session here.
    fn start_there(self: &Arc<Self>, draft: Remote, origin: &Origin, sender: &Sender) -> Result<Value, WireError> {
        let Remote { wanted, machine, project, .. } = draft;
        let session = ulid::Ulid::generate().to_string();
        let (title, task) = (wanted.title.clone(), wanted.kind == Kind::Task);
        let start = far::Start {
            session: session.clone(),
            wanted: Wanted { machine: None, project: Some(project.id), ..wanted },
            parent: origin.parent.clone(),
            root: origin.root.clone(),
            depth: origin.depth,
            held: self.shared.held(&origin.above),
            sender: sender.clone(),
        };
        let mut said = json!({ "id": session, "title": title, "project": project.name, "machine": machine.name });
        match self.shared.far.call(&machine, "far_start", json!(start)) {
            // It may have been started all the same, which is seen as soon as that
            // machine answers again.
            Err(far::Missed::Lost(_)) => said["note"] = json!(format!("{} did not say that it has started it. list_sessions tells once it is known.", machine.name)),
            Err(e) => return Err(failed(e.to_string())),
            Ok(_) => {}
        }
        self.has_child(far::Child {
            session,
            machine,
            title,
            project: Some(project.name),
            task,
            started_ms: chrono::Utc::now().timestamp_millis(),
            origin: origin.clone(),
            now: far::Now { state: SessionState::Working, live: true, working: 1, spent: 0, last: None, branch: None, unread: Vec::new() },
            stop: false,
        });
        Ok(said)
    }

    /// Start one here for a session on another machine, as far as this one's own limits
    /// and rules let it.
    pub(super) fn start_from_far(&self, session: String, wanted: Wanted, origin: Origin, sender: Sender) -> Result<(), WireError> {
        if self.get(&session).is_ok() {
            return Ok(());
        }
        let limits = self.shared.limits.get();
        if let Some(why) = self.shared.trees.refuses(&origin.root, origin.depth, 1, &limits) {
            return Err(failed(why));
        }
        let draft = self.shared.drafted_here(None, wanted).map_err(failed)?;
        self.shared.trees.begin(&origin.root, &limits);
        self.start_for(Some(session), draft, origin, sender).map(|_| ())
    }

    pub(super) fn start_for(&self, session: Option<String>, draft: Local, origin: Origin, sender: Sender) -> Result<String, WireError> {
        self.start_as(session, draft, origin, sender, None)
    }

    pub(super) fn start_as(&self, session: Option<String>, draft: Local, origin: Origin, sender: Sender, role: Option<crate::work::roles::Role>) -> Result<String, WireError> {
        let Local { wanted, project, runtime, chosen, profile } = draft;
        let workspace_id = project.as_ref().map(|p| p.id.clone());
        let cwd = match &project {
            Some(p) => p.path.clone(),
            None => self.shared.disk.nowhere().to_string_lossy().into_owned(),
        };
        let title: String = wanted.title.trim().chars().take(super::TITLE).collect();
        let work = match (wanted.kind, &workspace_id) {
            (Kind::Task, Some(id)) => Some(self.shared.tasks.add(title.clone(), id.clone(), Path::new(&cwd)).map_err(failed)?),
            _ => None,
        };
        let task = work.as_ref().map(|t| t.id.clone());
        let begun = self.begin(Beginning {
            pool: false, after: None, chosen: None,
            note: None,
            told: told(&sender, wanted.kind),
            title,
            workspace_id,
            cwd: work.as_ref().map_or(cwd, |t| t.copy.folder()),
            work: work.map(|t| Work { task: t.id, copy: t.copy.path }),
            words: wanted.prompt.into(),
            origin: Some((origin, sender)),
            session,
            runs: Some((runtime, profile.filter(|_| chosen).map(|p| p.id))),
            review: false,
            automation: None, role,
        });
        if let (Err(_), Some(task)) = (&begun, task) {
            // Nothing was made yet but the note that it is to be.
            let _ = self.shared.tasks.remove(&task, false, || Ok(()));
        }
        begun.map(|l| l.session)
    }

    /// Stop a session, and with `below` whatever it set off as well.
    pub fn stop_with(self: &Arc<Self>, session: &str, below: bool) -> Result<(), WireError> {
        let first = self.get(session)?;
        let others = if below { self.shared.trees.below(session) } else { Vec::new() };
        // From the top, so that nobody is told of an end and goes on from it.
        first.stop();
        for other in &others {
            match self.get(other) {
                Ok(c) => c.stop(),
                Err(_) => _ = self.stop_far(other),
            }
        }
        Ok(())
    }
}

/// The tools for sessions, of which one that may start none gets those to talk with.
fn tools() -> Vec<Value> {
    let ids = |about: &str| json!({ "type": "array", "items": { "type": "string" }, "description": about });
    let all = json!([
        {
            "name": "list_projects",
            "description": "The person's projects on this machine, the agents that may work in each, and the names of their other machines. With `machine`, the projects there.",
            "inputSchema": { "type": "object", "properties": {
                "machine": { "type": "string", "description": "Another machine, by its name in other_machines." },
            } },
        },
        {
            "name": "start_sessions",
            "description": "Start other sessions, each an agent of its own that works on what its prompt says. The person sees \
                the whole call as a plan and approves or refuses it. Returns at once with their ids.",
            "inputSchema": { "type": "object", "required": ["sessions"], "properties": { "sessions": {
                "type": "array", "minItems": 1,
                "items": { "type": "object", "required": ["title", "prompt", "kind"], "properties": {
                    "title": { "type": "string", "description": "A few words, for the person." },
                    "prompt": { "type": "string", "description": "Everything it needs to know: it sees nothing of this conversation. Say what to answer with." },
                    "kind": { "type": "string", "enum": ["chat", "task"], "description": "A chat reads and changes nothing. A task changes code, in a copy and on a branch of its own." },
                    "project": { "type": "string", "description": "By its name in list_projects. Yours if left out." },
                    "agent": { "type": "string", "description": "By its name in list_projects. The project's usual one if left out." },
                    "machine": { "type": "string", "description": "Another machine, whose projects list_projects gave you. Needs a project of it. It sees no files of this machine, and a branch it makes is there." },
                } },
            } } },
        },
        {
            "name": "list_sessions",
            "description": "The other sessions at work on this with you, their state and the tokens they used. Those `below_you` you can wait for and stop.",
            "inputSchema": { "type": "object", "properties": {} },
        },
        {
            "name": "wait_for_sessions",
            "description": "Wait until sessions you started have stopped, and get the last message of each. Returns sooner when another session writes to you. May take long.",
            "inputSchema": { "type": "object", "properties": { "ids": ids("Which. All that are at work if left out.") } },
        },
        {
            "name": "stop_session",
            "description": "Stop a session you started, and what it started.",
            "inputSchema": { "type": "object", "required": ["id"], "properties": { "id": { "type": "string" } } },
        },
        {
            "name": "send_message",
            "description": "Write to another session named by list_sessions. It gets this once it is done with what it is at, and \
                goes to work on it. From one you started, wait_for_sessions then gives you the answer. From another it comes as a message, \
                there or once you stop.",
            "inputSchema": { "type": "object", "required": ["to", "text"], "properties": {
                "to": { "type": "string", "description": "Its id." },
                "text": { "type": "string", "description": format!("Everything it needs to know: it sees nothing of this conversation. {READABLE}") },
            } },
        },
    ]);
    all.as_array().cloned().unwrap_or_default()
}
