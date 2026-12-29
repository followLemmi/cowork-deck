//! What a conversation is made of, whatever runtime it is with (ADR-0020).

use crate::model::SessionState;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// How much of one text is kept: a tool's output, a file it wrote. What is past it
/// is on disk where the agent put it.
const LONGEST: usize = 64 * 1024;

/// One thing in a conversation. It may change after it was first seen, and keeps
/// its id and its place.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Item {
    pub id: u64,
    /// The [`Body::Subagent`] this belongs to, when it is not the main agent's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<u64>,
    #[serde(flatten)]
    pub body: Body,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Body {
    /// What the person wrote. For a subagent, what it was asked.
    Person {
        text: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        files: Vec<Attached>,
        /// The session that said it, when it was no person.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        from: Option<Sender>,
    },
    /// What the agent wrote, in Markdown.
    Text { text: String },
    Tool { tool: String, input: Value, progress: Progress, output: Option<String> },
    Subagent {
        title: String,
        agent_type: String,
        progress: Progress,
        /// What it is at, in its own words.
        now: Option<String>,
        tokens: u64,
    },
    /// Something that happened to the conversation and not in it.
    Note { text: String },
    /// Another agent's work, brought into the task's branch or in conflict with it.
    Merge {
        agent: u32,
        files: Vec<String>,
        /// The merge, when there was one.
        commit: Option<String>,
        /// Both sides, as git left them, when there was a conflict.
        conflict: Option<String>,
        /// What the merge that ended a conflict made of the files, as a diff.
        settled: Option<String>,
    },
    Failure { text: String },
    /// What the runtime sent and nothing here knows. Kept, so that a newer runtime
    /// is seen to say something this cannot show.
    Other { name: String, data: Value },
}

/// A session that says something to another.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Sender {
    pub session: String,
    /// As it was then: the session may be gone by now.
    pub title: String,
    /// Where it is, when that is another machine.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine: Option<super::far::Machine>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Progress {
    Running,
    Done,
    /// It failed, was refused, or was cut off.
    Failed,
}

/// Something the agent may not go on without.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Ask {
    pub id: String,
    /// The runtime's name for the call.
    #[serde(skip)]
    pub call: String,
    /// The [`Body::Tool`] it is about.
    pub item: Option<u64>,
    pub tool: String,
    pub input: Value,
    /// `input` as it came, which is what has to be sent back.
    #[serde(skip)]
    pub whole: Value,
    pub reason: Option<String>,
    /// It is about sessions one started, and not only about the call.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub about: Option<About>,
    /// The subagent that asks, by its title.
    pub by: Option<String>,
    /// Whether it can be allowed for the rest of the conversation.
    pub can_always: bool,
    /// What allowing it for the rest of the conversation comes to.
    #[serde(skip)]
    pub always: Value,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum About {
    /// Whether to start these. `input` has them as they would run.
    Plan,
    /// Whether those that were started may use more tokens.
    Budget,
    /// Whether sessions may go on writing to each other.
    Messages,
}

/// What a person makes of an [`Ask`].
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Reply {
    pub allow: bool,
    pub always: bool,
    /// Why not, for the agent to read.
    pub message: Option<String>,
    /// By question, when it asked some.
    pub answers: Option<Value>,
}

/// A message that waits for the agent to finish.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Queued {
    pub id: String,
    pub text: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<Attached>,
    /// The session that said it, when it was no person.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<Sender>,
}

/// A file that came with a message, on the machine the agent is on.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Attached {
    pub id: String,
    pub name: String,
    pub path: String,
    pub size: u64,
    /// It is a picture, and small enough to be shown.
    pub image: bool,
}

/// What a person says: words, files or both. The files were attached before, and are
/// named by their ids.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub struct Words {
    pub text: String,
    #[serde(default)]
    pub files: Vec<String>,
}

impl<T: Into<String>> From<T> for Words {
    fn from(text: T) -> Words {
        Words { text: text.into(), files: Vec::new() }
    }
}

/// What the agent is at between two items.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Activity {
    /// The task's copy of the project is being made.
    Copying,
    /// It waits for a place among the agents at work on this machine.
    Waiting,
    Starting,
    Thinking,
    /// It waits for sessions it started.
    Sessions,
    /// It is writing out a call to a tool.
    Preparing,
    Writing,
}

/// How far the agent goes without asking. The deck's hook keeps to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Mode {
    /// A chat: it reads and changes nothing.
    Reads,
    /// A task, asked about before every change.
    Asks,
    /// A task, with a free hand in its own copy.
    Edits,
}

/// A conversation as a list shows it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Listed {
    pub session: String,
    pub title: String,
    pub workspace_id: Option<String>,
    pub cwd: String,
    pub started_ms: i64,
    pub state: SessionState,
    /// The task it works on, or `None` for a chat.
    pub task: Option<String>,
    /// Which of the task's agents it is, if not the first.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent: Option<u32>,
    /// The session that started it, which may be gone.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    /// The machine that one is on, if it is another.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent_on: Option<super::far::Machine>,
    /// Tokens it has used so far.
    pub spent: u64,
    /// It reviews the changes of the task its parent works on.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub review: bool,
    /// The automation it is a run of, by its id.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub automation: Option<String>,
    /// The messages of other sessions that wait for it, by their ids.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub unread: Vec<String>,
    /// It goes on by itself then, when the model's limits renew.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub until: Option<i64>,
    /// It went on in another conversation, and nothing was said in it since.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gone_on: Option<super::talks::GoneOn>,
}

/// Cut a text to what is kept, between two characters.
pub fn cut(text: &str) -> String {
    if text.len() <= LONGEST {
        return text.to_string();
    }
    let end = (0..=LONGEST).rev().find(|&i| text.is_char_boundary(i)).unwrap_or(0);
    format!("{}\n… {} more bytes", &text[..end], text.len() - end)
}

/// [`cut`], for every text in a value.
pub fn cut_all(value: &Value) -> Value {
    match value {
        Value::String(s) => Value::String(cut(s)),
        Value::Array(all) => all.iter().map(cut_all).collect(),
        Value::Object(all) => all.iter().map(|(k, v)| (k.clone(), cut_all(v))).collect(),
        other => other.clone(),
    }
}
