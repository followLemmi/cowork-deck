//! An agent runtime, as the conversations see it (ADR-0020): a program that runs
//! tools and edits files, driven through its structured interface. Everything one
//! runtime does its own way is behind [`Runtime`]: where it is, how it is started,
//! what its messages look like and what it can do. The conversations speak to it in
//! [`Said`] and hear [`Heard`] back, and know nothing more of it.
//!
//! What the deck tells an agent, whichever runtime it is, is in
//! [`super::instructions`].

use super::chat::Verdict;
use super::door::Door;
use super::log::Log;
use super::model::{Activity, Ask, Reply};
use serde::Serialize;
use serde_json::Value;

/// What a runtime can do. What it cannot is not offered, never imitated.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Capabilities {
    /// A conversation goes on in a new process, from where it was.
    pub resume: bool,
    /// The turn can be stopped and the process kept.
    pub interrupt: bool,
    /// Our hook is asked before every tool, which the rules of a chat, a task and a
    /// project and the queue of heavy commands rest on.
    pub gate: bool,
    /// What our hook leaves to a person, it asks them about itself. Otherwise the deck
    /// asks, and our hook answers with what they said.
    pub asks: bool,
    /// Our hook hears when a command is over, which the queue needs to let the next
    /// one run before it gives up waiting.
    pub ran: bool,
    /// It sets subagents to work, which the conversation shows.
    pub subagents: bool,
    /// The memory's tools reach it.
    pub memory: bool,
}

/// How a process is to be started: what the deck tells the agent, and what it goes on
/// from.
#[derive(Default)]
pub struct Start<'a> {
    /// The program that carries what a hook or a tool is asked to the deck, and the answer back.
    pub reporter: &'a str,
    pub cwd: &'a str,
    /// It works on a task, in the task's own copy. Otherwise it only reads.
    pub task: bool,
    /// The runtime's own name for the conversation, to go on with it.
    pub resume: Option<&'a str>,
    /// Everything the agent is to keep in mind, from [`super::instructions`].
    pub instructions: String,
    /// The program and arguments of the server of the deck's own tools, if this agent
    /// gets them. It is called [`super::spawn::SERVER`].
    pub tools: Option<(String, Vec<String>)>,
    /// The memory's server, if this agent is to reach it. It is called
    /// [`crate::memory::SERVER`].
    pub memory: Option<crate::memory::Server>,
    /// The command that is given each message before the agent, as a `UserPromptSubmit`
    /// hook, and answers with what memory has on it.
    pub recall: Option<String>,
    /// The workspace's agent profile, if it has one for this runtime: its model and how freely it edits.
    pub profile: Option<&'a crate::work::profiles::Profile>,
}

/// What the conversations say to a runtime's process.
pub enum Said<'a> {
    /// Before anything else, as request `id`; nothing may be asked of it until that
    /// is answered.
    Start { id: &'a str },
    /// A person's message, under a name from [`Runtime::name`], which comes back with
    /// the end of the turn it began.
    Message { name: &'a str, text: &'a str },
    /// Stop the turn, as request `id`.
    Interrupt { id: &'a str },
    /// Go on with another model, as request `id`. An empty one is what it is set to.
    Model { id: &'a str, model: &'a str },
    /// What a person said to what it asked.
    Reply { ask: &'a Ask, reply: &'a Reply },
    /// Our hook's answer about a tool.
    Gate { id: &'a str, verdict: &'a Verdict },
    /// Our hook lets the call run as changed: at once if `allowed`, or once the
    /// person allows it, for `why`.
    Changed { id: &'a str, allowed: bool, why: &'a str, input: &'a Value },
    /// Our hook refuses, for a reason the agent reads.
    Deny { id: &'a str, why: &'a str },
    /// Our hook after a command has nothing to say.
    Heard { id: &'a str },
    /// No to what it asked, for a reason it reads.
    Refuse { id: &'a str, why: &'a str },
    /// It asked for something the deck does not do.
    Unsupported { id: &'a str },
}

/// What a message asks of whoever runs the conversation.
#[derive(Debug, PartialEq)]
pub enum Heard {
    /// It is in the log, or is of no interest.
    Nothing,
    /// The name it has for this conversation, to resume it by.
    Session(String),
    /// It answered a request of ours.
    Answered { id: String, error: Option<String> },
    /// Our hook is asked about a tool. `call` names the call, `item` is where it is in
    /// the log if it is there yet, and `subagent` says a subagent makes it.
    Gate { id: String, tool: String, input: Value, call: String, item: Option<u64>, subagent: bool },
    /// It ran this without asking our hook, and so is not to run on.
    Unasked(String),
    /// This is to be told it at once, and is nobody else's concern.
    Tell(Vec<Value>),
    /// A command is over, and printed this.
    Ran { id: String, call: String, printed: String },
    Ask(Ask),
    /// What it asked needs no answer any more.
    Withdrawn(String),
    /// It asks for something we do not do.
    Unsupported(String),
    /// The main agent is at something, whoever set it off.
    Busy(Activity),
    /// The turn is over: the one these messages began, or one it began by itself when
    /// a subagent in the background was done.
    Over { stopped: bool, error: Option<String>, of: Of },
}

#[derive(Debug, PartialEq)]
pub enum Of {
    Messages(Vec<String>),
    Itself,
    /// It does not say, as older ones do not.
    Unsaid,
}

/// Tokens a conversation used, as [`super::disk::Meta::spent`] counts them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Spent {
    /// On top of what was said before.
    More(u64),
    /// In the whole conversation, over all its processes.
    All(u64),
}

/// One process's side of the talk, with whatever has to be remembered between two
/// messages.
pub trait Link: Send {
    /// Take in a message of its, into the log as far as it belongs there.
    fn read(&mut self, m: &Value, log: &mut Log) -> Heard;
    /// What that is in its own words, which may take none or several.
    fn say(&mut self, said: Said) -> Vec<Value>;
    /// Whether a message is a piece of a text still being written, which is not worth
    /// a write to the disk.
    fn passing(&self, m: &Value) -> bool;
    /// What the message just read said of tokens, if anything.
    fn spent(&mut self) -> Option<Spent>;
    /// And which model it named, if it did.
    fn model(&self, m: &Value) -> Option<String>;
    /// And of what can be written after a slash.
    fn commands(&self, _m: &Value) -> Option<Vec<super::commands::Command>> {
        None
    }
    /// And of the models a person may choose from.
    fn models(&self, _m: &Value) -> Option<Vec<super::models::Model>> {
        None
    }
    /// What it runs in the background and will go on after, in words for a person.
    fn waits_for(&self) -> Option<&str> {
        None
    }
    /// And of its limits.
    fn limits(&self, _m: &Value) -> Option<super::budget::Said> {
        None
    }
}

/// How to start a process, and how to talk to it.
pub struct Opened {
    /// After the program's name.
    pub args: Vec<String>,
    pub link: Box<dyn Link>,
    /// Where its hooks come in, if they are commands.
    pub door: Option<Door>,
}

pub trait Runtime: Send + Sync {
    /// Its name in a project's rules.
    fn id(&self) -> &'static str;
    /// Its name for a person.
    fn name(&self) -> &'static str;
    fn capabilities(&self) -> Capabilities;
    /// Where it is on this machine, and what it needs in its environment beside what
    /// every agent gets. `None` if it is not there.
    fn locate(&self) -> Option<(String, Vec<(String, String)>)>;
    fn open(&self, start: &Start) -> Result<Opened, String>;
    /// The variables that point it at an endpoint other than its own.
    fn endpoint(&self, address: &str) -> Vec<(String, String)>;
    /// The variable it reads a key from, offered when a profile is made.
    fn key(&self) -> &'static str;
    /// The variables that take it to an account other than its own login's, so that the
    /// limits of that login are not taken for a profile's.
    fn elsewhere(&self) -> &'static [&'static str];
    /// Variables it must not inherit from the daemon's environment.
    fn unset(&self, inherited: &mut dyn Iterator<Item = String>) -> Vec<String>;
    /// A new name for a message.
    fn name_message(&self) -> String;
    /// The models a person may choose from, asked of it by itself. Takes seconds.
    fn models(&self) -> Option<Vec<super::models::Model>> {
        None
    }
    /// Which program it is now, so that an update of it is noticed.
    fn stamp(&self) -> Option<String> {
        None
    }
    /// Whether it failed because it no longer has the conversation it was to resume.
    fn forgotten(&self, complaint: &str) -> bool;
}

/// Every runtime there is. The first is what a project without a profile uses.
pub fn all() -> Vec<std::sync::Arc<dyn Runtime>> {
    vec![std::sync::Arc::new(super::claude::ClaudeCode), std::sync::Arc::new(super::codex::Codex)]
}

#[cfg(test)]
mod tests {
    /// The engine's own files, which are to know nothing of how a runtime is found,
    /// started or spoken to. Its tests speak its protocol through a stand-in, so they
    /// are not among them.
    const ENGINE: &[(&str, &str)] = &[
        ("mod.rs", include_str!("mod.rs")),
        ("process.rs", include_str!("process.rs")),
        ("instructions.rs", include_str!("instructions.rs")),
        ("spawn.rs", include_str!("spawn.rs")),
        ("tree.rs", include_str!("tree.rs")),
        ("tasks.rs", include_str!("tasks.rs")),
        ("heavy.rs", include_str!("heavy.rs")),
        ("machine.rs", include_str!("machine.rs")),
        ("containers.rs", include_str!("containers.rs")),
        ("log.rs", include_str!("log.rs")),
        ("disk.rs", include_str!("disk.rs")),
    ];

    #[test]
    fn nothing_but_its_adapter_knows_how_a_runtime_is_started_or_spoken_to() {
        let words = [
            "claude::", "which_claude", "--resume", "--append-system-prompt", "--settings", "stream-json", "control_request",
            "control_response", "hookSpecificOutput", "permissionDecision", "memory::SERVER", "CLAUDECODE",
            "Claude Code", "codex::", "Codex", "which_codex", "app-server", "requestApproval", "turn/", "thread/",
        ];
        for (file, text) in ENGINE {
            for word in words {
                assert!(!text.contains(word), "{file} knows `{word}`, which is the adapter's to know");
            }
        }
    }

    #[test]
    fn every_runtime_has_a_name_in_the_rules_and_one_for_a_person() {
        let all = super::all();
        assert_eq!(all.iter().map(|r| r.id()).collect::<Vec<_>>(), ["claude", "codex"]);
        for r in all {
            assert!(crate::work::rules::RUNTIMES.contains(&(r.id(), r.name())), "{} is in the rules", r.id());
        }
    }
}
