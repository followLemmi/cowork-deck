//! Notes in the project's memory: one of a task, whoever worked on it and in whatever
//! runtime (ADR-0027), or one of a chat that is about to go.
//!
//! What was said is read out of the conversations' own logs, so nothing here knows how
//! any runtime keeps its own. The note is written by the cheap model on the memory's
//! queue ([`crate::memory::queue`]), never without the person's word: for this one, or
//! once for every task that is done. What a note has told already is not told again, so a task
//! that was taken up anew gets a note of what is new.

use super::model::Body;
use super::{failed, lock, Conversation, Conversations};
use crate::memory::queue::{JobState, Queue};
use crate::memory::transcript::{Role, Told};
use crate::wire::message::WireError;
use std::path::Path;
use std::sync::Arc;

/// What notes are written with (ADR-0014), as a project's rules call it.
const WRITER: &str = "claude";

/// How it stands with a note of a task or a chat.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NoteOf {
    /// Why there can be none here, or `None` if there can.
    pub not: Option<String>,
    /// What the person said of a note after every task, if they were asked yet.
    pub always: Option<bool>,
    /// Something was said that no note has told.
    pub fresh: bool,
    /// The last one that was asked for.
    pub last: Option<Asked>,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Asked {
    pub job: String,
    pub state: JobState,
    /// The file, unless there was nothing worth one.
    pub path: Option<String>,
    pub error: Option<String>,
}

/// What a note would be of.
struct Subject {
    id: String,
    title: String,
    workspace_id: String,
    /// Each with what it has said since the last note, and how far that goes.
    parts: Vec<(Arc<Conversation>, Vec<Told>, u64)>,
}

impl Subject {
    fn told(&self) -> impl Iterator<Item = &Told> {
        self.parts.iter().flat_map(|(_, told, _)| told)
    }

    /// Both sides said something, as [`crate::memory::transcript::Digest::is_substantive`] has it.
    fn fresh(&self) -> bool {
        [Role::Person, Role::Assistant].iter().all(|r| self.told().any(|t| t.role == *r))
    }
}

impl Conversations {
    fn root(&self) -> &Path {
        self.shared.disk.dir().parent().expect("conversations are in the deck's own folder")
    }

    /// The task a conversation works on, or else the chat it is.
    fn subject(&self, session: &str) -> Result<Subject, WireError> {
        let c = self.get(session)?;
        let meta = lock(&c.state).meta.clone();
        let no_project = || failed("There is no project whose memory it would go to.");
        let (id, title, workspace_id, all) = match &meta.work {
            Some(work) => {
                let task = self.shared.tasks.get(&work.task).map_err(failed)?;
                (task.id, task.title, task.workspace_id, self.on_task(&work.task))
            }
            None => (meta.session, meta.title, meta.workspace_id.ok_or_else(no_project)?, vec![c]),
        };
        let mut parts: Vec<(Option<u32>, _)> = all.into_iter().filter_map(|c| {
            let (agent, review) = { let st = lock(&c.state); (st.meta.work.as_ref().and_then(|w| w.agent), st.meta.review) };
            let (told, upto) = c.untold(agent);
            (!review).then_some((agent, (c, told, upto)))
        }).collect();
        parts.sort_by_key(|(agent, _)| *agent);
        Ok(Subject { id, title, workspace_id, parts: parts.into_iter().map(|(_, p)| p).collect() })
    }

    /// Why no note may be written of what was said in a workspace.
    fn no_note(&self, workspace_id: &str) -> Option<String> {
        let there = crate::core::launch::which_claude().is_some();
        #[cfg(test)]
        let there = there || self.shared.program.is_some();
        if !there {
            return Some("Claude Code, which writes the notes, was not found on this machine.".into());
        }
        // What was said is of the project as its code is, and goes to the same service.
        self.shared.rules(Some(workspace_id)).refuses(WRITER, None)
    }

    pub fn note_of(&self, session: &str) -> Result<NoteOf, WireError> {
        let always = self.shared.core.ui_state().capture_on_close;
        let of = match self.subject(session) {
            Ok(of) => of,
            Err(why) => return Ok(NoteOf { not: Some(why.to_string()), always, fresh: false, last: None }),
        };
        let last = Queue::new(self.root().to_path_buf()).jobs().into_iter().rfind(|j| j.session_id == of.id);
        Ok(NoteOf {
            not: self.no_note(&of.workspace_id),
            always,
            fresh: of.fresh(),
            last: last.map(|j| Asked { job: j.job_id, state: j.state, path: j.note_path, error: j.last_error }),
        })
    }

    /// Have a note written of the task or the chat `session` belongs to, of what no note has
    /// told yet. The person asked for it, or said once that they want one of every task.
    pub fn leave_note(&self, session: &str) -> Result<NoteOf, WireError> {
        let of = self.subject(session)?;
        if let Some(why) = self.no_note(&of.workspace_id) {
            return Err(failed(why));
        }
        if of.fresh() {
            let Subject { id, title, workspace_id, parts } = of;
            let (mut said, mut upto) = (Vec::new(), Vec::new());
            for (c, told, to) in parts {
                said.extend(told);
                upto.push((c, to));
            }
            crate::memory::enqueue_told(self.root(), &id, &workspace_id, title, &said).map_err(failed)?;
            for (c, to) in upto {
                c.with(|st| st.meta.noted = to);
            }
        }
        self.note_of(session)
    }

    /// The same for a task that was just finished, if the person wants one of every task.
    pub(super) fn note_when_done(&self, task: &str) {
        if self.shared.core.ui_state().capture_on_close != Some(true) {
            return;
        }
        let Some(session) = self.on_task(task).first().map(|c| c.session()) else { return };
        if let Err(why) = self.leave_note(&session) {
            eprintln!("warning: the task {task} is finished without a note ({why})");
        }
    }
}

impl Conversation {
    /// What was said in it that no note has told, and the first item after that. Of a
    /// subagent only what the agent made of it is told.
    fn untold(&self, agent: Option<u32>) -> (Vec<Told>, u64) {
        let mut st = lock(&self.state);
        let from = st.meta.noted;
        let me = agent.map_or("agent".to_string(), |n| format!("agent {n}"));
        let (mut told, mut upto) = (Vec::new(), from);
        for item in self.log(&mut st).all().filter(|i| i.id >= from) {
            upto = upto.max(item.id + 1);
            if item.parent.is_some() {
                continue;
            }
            let (who, role, text) = match &item.body {
                Body::Person { text, files, from } => {
                    let who = if from.is_some() { "another session" } else { "person" };
                    (who.to_string(), Role::Person, super::files::told(text, files))
                }
                Body::Text { text } => (me.clone(), Role::Assistant, text.clone()),
                Body::Tool { tool, input, .. } if tool == "AskUserQuestion" && !input["answers"].is_null() => {
                    ("person".into(), Role::Person, format!("Answered: {}", input["answers"]))
                }
                _ => continue,
            };
            if !text.trim().is_empty() {
                told.push(Told { who, role, text });
            }
        }
        (told, upto)
    }
}
