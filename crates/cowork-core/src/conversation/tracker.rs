//! The tools an agent has for its project's tracker (ADR-0025), on the same server as
//! those for [other sessions](super::spawn).
//!
//! None of them takes a tracker, a project or a repository. Which one it is follows
//! from the conversation's workspace, here and not in what the agent says, so there is
//! no way to name another. An id that is not of that tracker is not found in it.
//!
//! Reading is free. Each change is put to a person by the hook before the tool, and what
//! they allowed is done once: a call that comes in without that is refused.

use super::model::{cut, Ask};
use super::{lock, Conversation, State};
use crate::core::tracker::MAX_PAGE_LIMIT;
use crate::tasks::model::Task;
use serde::Deserialize;
use serde_json::{json, Value};

pub const CREATE: &str = "mcp__cowork__create_issue";
pub const MOVE: &str = "mcp__cowork__move_issue";
pub const READS: &[&str] = &["mcp__cowork__list_issues", "mcp__cowork__read_issue"];

/// Why a person is asked. What they are shown says where as well.
pub const CHANGE: &str = "This changes the project's tracker.";

/// How many issues are listed where the agent does not say.
const PAGE: usize = 50;

/// Something to be done to the tracker, as the agent asks for it.
#[derive(Debug, Clone, PartialEq)]
pub enum Change {
    Create(New),
    Move(To),
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct New {
    title: String,
    #[serde(default)]
    body: String,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct To {
    id: String,
    state: String,
}

/// What a call of `tool` is to do, or what is wrong with it.
fn change(tool: &str, input: &Value) -> Result<Change, String> {
    let bad = |e: serde_json::Error| format!("This is not how it is called: {e}.");
    if tool == MOVE {
        let mut to: To = serde_json::from_value(input.clone()).map_err(bad)?;
        to.id = plain(&to.id);
        return Ok(Change::Move(to));
    }
    let new: New = serde_json::from_value(input.clone()).map_err(bad)?;
    if new.title.trim().is_empty() {
        return Err("An issue needs a title.".into());
    }
    Ok(Change::Create(new))
}

/// `#12` is how a person calls 12.
fn plain(id: &str) -> String {
    let id = id.trim();
    id.strip_prefix('#').unwrap_or(id).to_string()
}

impl Conversation {
    /// The tracker of its workspace as a person would call it, if there is one to use.
    /// A review has its own work to do and is not given it.
    pub(super) fn tracker(&self) -> Option<String> {
        let ws = {
            let st = lock(&self.state);
            st.meta.workspace_id.clone().filter(|_| !st.meta.review)?
        };
        self.shared.core.tracker_name(&ws)
    }

    fn tracked(&self) -> Result<String, String> {
        lock(&self.state).meta.workspace_id.clone().ok_or_else(|| "This chat belongs to no project, so it has no tracker.".into())
    }

    /// Why a change is not even to be put to a person. An issue has to have been read
    /// first: then it is known to be of this tracker, and what it is called.
    pub(super) fn change_refused(&self, st: &State, tool: &str, input: &Value) -> Option<String> {
        let check = || -> Result<(), String> {
            let ws = st.meta.workspace_id.as_deref().ok_or("This chat belongs to no project, so it has no tracker.")?;
            if let Change::Move(m) = change(tool, input)? {
                self.shared.core.tasks_step(ws, &m.state)?;
                if self.title(st, &m.id).is_none() {
                    return Err(format!("Read issue {} with `read_issue` first. Only issues of this project's own tracker can be moved.", m.id));
                }
            }
            Ok(())
        };
        check().err()
    }

    /// What an issue it knows of is called.
    fn title(&self, st: &State, id: &str) -> Option<String> {
        let own = || {
            let work = st.meta.work.as_ref()?;
            self.shared.tasks.get(&work.task).ok()?.issue.filter(|i| i.id == id).map(|i| i.title)
        };
        st.issues.get(id).cloned().or_else(own)
    }

    /// Have the question say what a person needs to know. It is asked every time.
    pub(super) fn explain_change(&self, st: &State, ask: &mut Ask) {
        ask.can_always = false;
        let Some(ws) = st.meta.workspace_id.as_deref() else { return };
        ask.reason = self.shared.core.tracker_name(ws).map(|name| format!("In {name}."));
        match change(&ask.tool, &ask.whole) {
            Ok(Change::Create(new)) => ask.input = json!({ "title": new.title, "body": cut(&new.body) }),
            Ok(Change::Move(m)) => {
                let step = self.shared.core.tasks_step(ws, &m.state).map_or(m.state, |s| s.label);
                ask.input = json!({ "id": m.id, "title": self.title(st, &m.id), "state": step });
            }
            Err(_) => {}
        }
    }

    /// A person allowed this one, which may now be done once.
    pub(super) fn allow_change(&self, st: &mut State, tool: &str, input: &Value) {
        st.agreed.extend(change(tool, input));
    }

    fn agreed(&self, change: &Change) -> Result<(), String> {
        let mut st = lock(&self.state);
        let at = st.agreed.iter().position(|a| a == change).ok_or("The person has not allowed this, so nothing was changed.")?;
        st.agreed.remove(at);
        Ok(())
    }

    /// It has seen these, so it may ask to move them.
    fn seen(&self, cards: &[Task]) {
        lock(&self.state).issues.extend(cards.iter().map(|c| (c.id.clone(), c.title.clone())));
    }

    pub(super) fn list_issues(&self, input: &Value) -> Result<Value, String> {
        let ws = self.tracked()?;
        let limit = input["limit"].as_u64().map_or(PAGE, |n| (n as usize).clamp(1, MAX_PAGE_LIMIT));
        let core = &self.shared.core;
        let mut cards = core.tasks_list(ws.clone(), Some(limit))?;
        // One that cannot be read may be of any project that keeps its cards there.
        cards.retain(|c| c.damaged.is_none() && c.resolved.is_some() == (input["closed"] == true));
        let full = cards.len() >= limit && limit < MAX_PAGE_LIMIT;
        cards.truncate(limit);
        self.seen(&cards);
        let issues: Vec<Value> = cards.iter().map(|c| {
            let mut said = json!({ "id": c.id, "title": c.title, "state": c.status });
            if !c.labels.is_empty() {
                said["labels"] = json!(c.labels);
            }
            said
        }).collect();
        let mut said = json!({ "tracker": core.tracker_name(&ws), "states": core.tasks_steps(&ws)?, "issues": issues });
        if full {
            said["note"] = json!("There may be more. Ask with a higher limit to see them.");
        }
        Ok(said)
    }

    pub(super) fn read_issue(&self, input: &Value) -> Result<Value, String> {
        let id = plain(input["id"].as_str().ok_or("Say which, by its id in list_issues.")?);
        let card = self.shared.core.tasks_read(&self.tracked()?, &id)?;
        self.seen(std::slice::from_ref(&card));
        Ok(json!({
            "id": card.id, "title": card.title, "state": card.status, "labels": card.labels, "created": card.created,
            "url": super::tasks::issue_of(&card).url, "body": card.body,
        }))
    }

    pub(super) fn create_issue(&self, input: &Value) -> Result<Value, String> {
        let wanted = change(CREATE, input)?;
        self.agreed(&wanted)?;
        let Change::Create(new) = wanted else { return Err("This is not an issue.".into()) };
        let card = self.shared.core.tasks_file(&self.tracked()?, new.title.trim(), &new.body, &self.session())?;
        // Some trackers do not say what they called it.
        if card.id.is_empty() {
            return Ok(json!({ "created": { "title": card.title }, "note": "Its id is in list_issues." }));
        }
        self.seen(std::slice::from_ref(&card));
        Ok(json!({ "created": super::tasks::issue_of(&card) }))
    }

    pub(super) fn move_issue(&self, input: &Value) -> Result<Value, String> {
        let wanted = change(MOVE, input)?;
        self.agreed(&wanted)?;
        let Change::Move(m) = wanted else { return Err("This is not a move.".into()) };
        let card = self.shared.core.tasks_move(&self.tracked()?, &m.id, &m.state)?;
        Ok(json!({ "moved": super::tasks::issue_of(&card), "state": card.status }))
    }
}

/// What an agent is told that has these.
pub(super) fn told(tracker: &str) -> String {
    format!("The project's issues are {tracker}. Read them with `list_issues` and `read_issue` of the `cowork` server, and use \
        `create_issue` and `move_issue` to change them, not another tool or a command. The person is asked about each \
        change, so make one only when it is wanted.")
}

pub(super) fn tools() -> Value {
    let id = json!({ "type": "string", "description": "Its id in list_issues." });
    json!([
        {
            "name": "list_issues",
            "description": "The open issues in the project's tracker, and the states an issue can be in.",
            "inputSchema": { "type": "object", "properties": {
                "closed": { "type": "boolean", "description": "Those that are closed, in place of the open ones." },
                "limit": { "type": "integer", "description": "How many, 50 if left out." },
            } },
        },
        {
            "name": "read_issue",
            "description": "One issue of the project's tracker, with all it says.",
            "inputSchema": { "type": "object", "required": ["id"], "properties": { "id": id } },
        },
        {
            "name": "create_issue",
            "description": "File an issue in the project's tracker. The person sees it first and allows it or not.",
            "inputSchema": { "type": "object", "required": ["title", "body"], "properties": {
                "title": { "type": "string" },
                "body": { "type": "string", "description": "Markdown. What is wrong or wanted, and how to tell it is done." },
            } },
        },
        {
            "name": "move_issue",
            "description": "Put an issue of the project's tracker into another state. The person is asked first.",
            "inputSchema": { "type": "object", "required": ["id", "state"], "properties": {
                "id": id,
                "state": { "type": "string", "description": "One of the states list_issues gives." },
            } },
        },
    ])
}
