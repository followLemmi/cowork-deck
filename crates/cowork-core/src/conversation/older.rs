//! Sessions the terminal window left (ADR-0026). Each was Claude Code in a terminal, and
//! Claude Code still has its conversation, so it can go on here as a chat: what was said
//! is shown, and the agent resumes it with the next message.

use super::*;
use crate::memory::transcript::{self, Role};
use crate::activity::CliKind;
use crate::model::{NameKind, SessionEntry};
use std::path::PathBuf;

/// As many of the last turns as are shown. The agent has them all.
const SHOWN: usize = 200;

/// How the summary begins that Claude Code writes in the person's name when a
/// conversation is shortened. Nobody said it.
const SHORTENED: &str = "This session is being continued from a previous conversation";

#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Older {
    pub session: String,
    pub title: String,
    pub workspace_id: Option<String>,
    pub cwd: String,
    /// When something was last said in it.
    pub at_ms: Option<i64>,
}

/// The conversation it was in last. After a `/clear` that is not the one it began with.
fn conversation(e: &SessionEntry) -> &str {
    e.resume_id.as_deref().unwrap_or(&e.session_id)
}

impl Conversations {
    /// Those that can go on: of Claude Code, with a conversation, and not running now.
    pub fn older(&self) -> Vec<Older> {
        self.left_behind().into_iter().map(|(e, file)| {
            let at_ms = std::fs::metadata(&file).and_then(|m| m.modified()).ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_millis() as i64);
            Older { title: title(&e, &file), session: e.session_id, workspace_id: e.workspace_id, cwd: e.cwd, at_ms }
        }).collect()
    }

    fn left_behind(&self) -> Vec<(SessionEntry, PathBuf)> {
        let core = &self.shared.core;
        // Not in one breath with what follows, which would hold the store all along.
        let all = core.store().layout();
        all.into_iter()
            .filter(|e| e.cli_kind.as_deref().is_none_or(|k| k == CliKind::Claude.as_str()) && !core.runs_in_a_terminal(&e.session_id))
            .filter_map(|e| self.transcript(conversation(&e)).map(|file| (e, file)))
            .collect()
    }

    fn transcript(&self, id: &str) -> Option<PathBuf> {
        if cfg!(test) {
            return Some(self.shared.core.store().dir.join(format!("{id}.jsonl"))).filter(|p| p.is_file());
        }
        crate::core::transcript::find_transcript(id)
    }

    /// Go on with one here. It is off the terminal window's list from then on, so that
    /// two agents are never in one conversation.
    pub fn take_older(&self, session: &str) -> Result<Listed, WireError> {
        let (e, file) = self.left_behind().into_iter().find(|(e, _)| e.session_id == session)
            .ok_or_else(|| failed("There is no such session, or it is running in a terminal now."))?;
        if !Path::new(&e.cwd).is_dir() {
            return Err(failed(format!("Its folder {} is not there any more.", e.cwd)));
        }
        self.shared.open_for_work()?;
        let runtime = self.shared.runtime(CliKind::Claude.as_str()).ok_or_else(|| failed("Claude Code is not among the runtimes here."))?;
        self.shared.let_in(e.workspace_id.as_deref(), &*runtime, None)?;
        let mut turns = transcript::turns(CliKind::Claude, file.to_str()).map_err(failed)?;
        turns.retain(|t| !(t.role == Role::Person && t.text.starts_with(SHORTENED)));
        let more = turns.len().saturating_sub(SHOWN);
        turns.drain(..more);
        self.shared.core.store().leave_layout(session).map_err(|e| failed(e.to_string()))?;
        let id = ulid::Ulid::generate().to_string();
        self.shared.pools.begin(&id).map_err(failed)?;
        let c = Conversation::new(&self.shared, Meta {
            pool: true,
            named: false,
            until: None,
            composed: Vec::new(),
            session: id,
            title: title(&e, &file),
            workspace_id: e.workspace_id.clone(),
            cwd: e.cwd.clone(),
            started_ms: chrono::Utc::now().timestamp_millis(),
            state: SessionState::Idle,
            runtime: runtime.id().into(),
            runtime_session: Some(conversation(&e).into()),
            queue: Vec::new(),
            held: false,
            unheard: String::new(),
            work: None,
            origin: None,
            profile: None,
            spent: 0,
            worked_ms: 0,
            model: None,
            chosen: None,
            review: false,
            automation: None, role: None,
            noted: 0,
            last_ms: 0,
            from: None,
        }, runtime);
        c.with(|st| {
            let log = c.log(st);
            for t in turns {
                log.push(None, match t.role {
                    Role::Person => Body::Person { text: t.text, files: Vec::new(), from: None },
                    Role::Assistant => Body::Text { text: t.text },
                });
            }
            log.push(None, Body::Note { text: format!(
                "This was a session in a terminal, and goes on here. {}What its tools did is not shown.",
                if more > 0 { "Only the last of what was said is shown, and the agent has it all. " } else { "" },
            ) });
        });
        lock(&self.all).insert(c.session(), c.clone());
        (self.shared.listed)();
        let listed = lock(&c.state).listed();
        Ok(listed)
    }

    /// Take one off the list. Claude Code keeps its conversation.
    pub fn leave_older(&self, session: &str) -> Result<(), WireError> {
        self.shared.core.store().leave_layout(session).map_err(|e| failed(e.to_string()))
    }
}

/// What a person called it, or what it was begun for, or what Claude Code calls it.
fn title(e: &SessionEntry, file: &Path) -> String {
    let own = e.user_name.as_deref().filter(|n| !n.trim().is_empty());
    let given = || Some(e.name.as_str()).filter(|n| e.name_kind != Some(NameKind::Placeholder) && !n.trim().is_empty());
    if let Some(name) = own.or_else(given) {
        return name.trim().to_string();
    }
    let said = std::fs::read(file).ok()
        .and_then(|b| crate::core::transcript::last_title_lines(&String::from_utf8_lossy(&b)).resolved().map(|(t, _)| t));
    said.unwrap_or_else(|| "A session from a terminal".into())
}
