//! Everyone who is working, and what they said to each other: the sessions of every
//! tree with their subagents, here and on the machines where sessions here started
//! some. Read by a window every few seconds while it shows them, as what an agent is
//! at changes with every step of its.

use super::far::{Far, Machine, Missed};
use super::log::Log;
use super::model::{Activity, Body, Item, Progress};
use super::tree::Said;
use super::{failed, gone, lock, Conversation, Conversations};
use crate::model::SessionState;
use crate::wire::message::WireError;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How old what another machine said may be while somebody looks at it.
const FRESH: Duration = Duration::from_secs(5);
/// How much is told of what a step is about.
const ABOUT: usize = 200;
/// How much of a message is kept for the list of them, in characters.
const LETTER: usize = 8000;
/// What a step can be about, the plainest first. `src/next/blocks.ts` has the same.
const TELLS: &[&str] = &["description", "file_path", "pattern", "command", "query", "url", "skill"];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Agent {
    pub session: String,
    pub title: String,
    /// The session that started it, which may be gone.
    #[serde(default)]
    pub parent: Option<String>,
    /// Where it is, when that is another machine.
    #[serde(default)]
    pub machine: Option<Machine>,
    /// That machine cannot be reached now, and this is how it was.
    #[serde(default)]
    pub away: bool,
    pub project: Option<String>,
    pub task: bool,
    pub state: SessionState,
    /// By its name for a person.
    pub runtime: Option<String>,
    pub model: Option<String>,
    #[serde(default)]
    pub step: Option<Step>,
    /// How long it has worked, in all its turns.
    pub worked_ms: u64,
    pub spent: u64,
    /// Those of its present turn, or of its last.
    #[serde(default)]
    pub subagents: Vec<Subagent>,
}

/// What it is at. What it is asked about, if it waits for a person.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Step {
    pub activity: Option<Activity>,
    pub tool: Option<String>,
    pub about: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Subagent {
    pub id: u64,
    /// The one that started it, when that is not the session's own agent.
    pub within: Option<u64>,
    pub title: String,
    pub agent_type: String,
    pub progress: Progress,
    pub now: Option<String>,
    pub tokens: u64,
}

fn about(input: &Value, cwd: &str) -> Option<String> {
    let said = TELLS.iter().find_map(|k| input[k].as_str().filter(|s| !s.is_empty()))?;
    Some(said.replace(&format!("{cwd}/"), "").chars().take(ABOUT).collect())
}

/// Those since a person or a session last said something.
fn subagents(log: &Log) -> Vec<Subagent> {
    let spoken = |i: &&Item| !(i.parent.is_none() && matches!(i.body, Body::Person { .. }));
    let mut all: Vec<Subagent> = log.all().rev().take_while(spoken).filter_map(|i| match &i.body {
        Body::Subagent { title, agent_type, progress, now, tokens } => Some(Subagent {
            id: i.id,
            within: i.parent,
            title: title.clone(),
            agent_type: agent_type.clone(),
            progress: *progress,
            now: now.clone(),
            tokens: *tokens,
        }),
        _ => None,
    }).collect();
    all.reverse();
    all
}

impl Conversation {
    pub(super) fn agent(&self, project: impl Fn(&str) -> Option<String>) -> Agent {
        let st = lock(&self.state);
        let running = || st.log.as_ref()?.all().rev().take(30).find_map(|i| match &i.body {
            Body::Tool { tool, input, progress: Progress::Running, .. } if i.parent.is_none() => Some((tool.clone(), about(input, &st.meta.cwd))),
            _ => None,
        });
        let step = match st.asks.first() {
            Some(ask) => Some(Step { activity: None, tool: Some(ask.tool.clone()), about: about(&ask.whole, &st.meta.cwd) }),
            None if st.turn => {
                let (tool, about) = running().unzip();
                Some(Step { activity: st.activity, tool, about: about.flatten() })
            }
            None => st.waits_for().map(|about| Step { activity: Some(Activity::Background), tool: None, about: Some(about.chars().take(ABOUT).collect()) }),
        };
        Agent {
            session: st.meta.session.clone(),
            title: st.meta.title.clone(),
            parent: st.meta.origin.as_ref().map(|o| o.parent.clone()),
            machine: None,
            away: false,
            project: st.meta.workspace_id.as_deref().and_then(project),
            task: st.meta.work.is_some(),
            state: st.shown(),
            runtime: Some(self.runtime.name().into()),
            model: st.meta.model.clone(),
            step,
            worked_ms: st.meta.worked_ms + st.since.map_or(0, |s| s.elapsed().as_millis() as u64),
            spent: st.meta.spent,
            subagents: st.log.as_ref().map(subagents).unwrap_or_default(),
        }
    }
}

impl Conversations {
    /// The names of the projects, for [`Conversation::agent`].
    fn projects_by_id(&self) -> impl Fn(&str) -> Option<String> {
        let all = self.shared.core.workspaces().unwrap_or_default();
        move |id| all.iter().find(|w| w.id == id).map(|w| w.name.clone())
    }

    /// These here, for another machine.
    pub(super) fn agents_of(&self, sessions: &[String]) -> Vec<Agent> {
        let project = self.projects_by_id();
        sessions.iter().filter_map(|s| self.get(s).ok()).map(|c| c.agent(&project)).collect()
    }

    /// Every session that is at work or is of a tree, and what those of a tree wrote to
    /// each other.
    pub fn agents(self: &Arc<Self>) -> Value {
        self.shared.far.stale().iter().for_each(|m| self.look_at(m));
        let project = self.projects_by_id();
        let live = |s: SessionState| matches!(s, SessionState::Working | SessionState::WaitingInput);
        let mut all: Vec<Agent> = self.each().iter().map(|c| c.agent(&project)).collect();
        all.extend(self.shared.far.agents());
        let parents: std::collections::HashSet<String> = all.iter().filter_map(|a| a.parent.clone()).collect();
        all.retain(|a| live(a.state) || a.parent.is_some() || parents.contains(&a.session));
        // By when they began, which their names begin with.
        all.sort_by(|a, b| a.session.cmp(&b.session));
        json!({ "agents": all, "messages": self.shared.trees.said() })
    }

    /// Say something to one on another machine, or stop it, for the person who is here.
    pub fn to_far(self: &Arc<Self>, session: &str, method: &str, params: Value) -> Result<(), WireError> {
        let far = &self.shared.far;
        let machine = far.machine_of(session).ok_or_else(gone)?;
        far.call(&machine, method, params).map_err(|e| match e {
            Missed::Said(e) => e,
            e => failed(e.to_string()),
        })?;
        self.look_at(&machine);
        Ok(())
    }

    pub fn say_far(self: &Arc<Self>, session: &str, text: &str) -> Result<(), WireError> {
        self.to_far(session, "send_message", json!({ "session": session, "text": text }))
    }
}

impl Far {
    /// The machines with some at work that have not said for a while what those are at.
    /// Each is named once in that time, as it takes a while to answer.
    fn stale(&self) -> Vec<Machine> {
        let mut looked = lock(&self.looked);
        let mut all = Vec::new();
        for c in self.children().into_iter().filter(|c| c.now.live && !self.is_away(&c.machine.id)) {
            if looked.get(&c.machine.id).is_none_or(|at| at.elapsed() > FRESH) {
                looked.insert(c.machine.id.clone(), Instant::now());
                all.push(c.machine);
            }
        }
        all
    }

    /// As their machines last said, or as much as is known of one that has not yet.
    fn agents(&self) -> Vec<Agent> {
        let heard = self.heard_agents();
        let mut all: Vec<Agent> = heard.into_iter().flat_map(|(machine, agents)| {
            let away = self.is_away(&machine.id);
            agents.into_iter().map(move |a| Agent { machine: Some(machine.clone()), away, ..a })
        }).collect();
        for c in self.children() {
            if !all.iter().any(|a| a.session == c.session) {
                let away = self.is_away(&c.machine.id);
                all.push(Agent {
                    session: c.session, title: c.title, parent: Some(c.origin.parent), machine: Some(c.machine), away, project: c.project, task: c.task,
                    state: c.now.state, runtime: None, model: None, step: None, worked_ms: 0, spent: c.now.spent, subagents: Vec::new(),
                });
            }
        }
        all
    }
}

/// What one session wrote to another, as it is kept.
pub(super) fn said(root: &str, id: &str, from: (&str, &str), to: (&str, &str), text: &str) -> Said {
    Said {
        id: id.into(),
        root: root.into(),
        from: from.0.into(),
        from_title: from.1.into(),
        to: to.0.into(),
        to_title: to.1.into(),
        text: text.chars().take(LETTER).collect(),
        at_ms: chrono::Utc::now().timestamp_millis(),
    }
}
