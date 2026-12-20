//! What the daemon keeps about each session: what a client that has just attached
//! needs to be shown, and what has no one else to keep it.

use crate::events::{ExitPayload, StatePayload};
use crate::model::SessionState;
use crate::wire::message::{Code, WireError};
use crate::wire::output::OutputLog;
use serde::Serialize;
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

/// How many bytes of input may wait for a process that is not reading any.
const MAX_UNREAD: usize = 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    Agent,
    Command,
    Shell,
}

/// A session, as a client is told of it.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Info {
    pub session: String,
    pub kind: Kind,
    /// Where it was started. Where it works now is `session_cwds`.
    pub cwd: String,
    pub workspace_id: Option<String>,
    /// The scenario whose schedule started it, when nobody else did.
    pub scheduled_skill_id: Option<String>,
    pub started_ms: i64,
    pub state: SessionState,
    /// How its process ended. A session stays listed after that, so that what it
    /// printed can still be read, until somebody closes it.
    pub exit: Option<ExitPayload>,
}

impl Info {
    pub fn new(session: &str, kind: Kind, cwd: &str, workspace_id: Option<&str>) -> Info {
        Info {
            session: session.to_string(),
            kind,
            cwd: cwd.to_string(),
            workspace_id: workspace_id.map(str::to_string),
            scheduled_skill_id: None,
            started_ms: chrono::Utc::now().timestamp_millis(),
            state: SessionState::Idle,
            exit: None,
        }
    }
}

struct Entry {
    info: Info,
    log: Arc<OutputLog>,
    input: Arc<Input>,
}

impl Drop for Entry {
    /// However a session leaves the list, nobody is left waiting for more of it.
    fn drop(&mut self) {
        self.log.end();
        self.input.close();
    }
}

#[derive(Default)]
pub struct Sessions {
    all: Mutex<HashMap<String, Entry>>,
    /// No more may be started. Only read and set while `all` is held.
    closed: AtomicBool,
}

/// A session being started. Listed already, because its first output and even its
/// exit can come before the call that started it returns; taken off again unless
/// [`Starting::done`] is reached.
pub struct Starting<'a> {
    sessions: &'a Sessions,
    log: Arc<OutputLog>,
    session: String,
    /// What was listed under this id before.
    before: Option<Entry>,
    /// Whether that one still runs, asked when the start has failed.
    survived: &'a dyn Fn(&str) -> bool,
    done: bool,
}

/// The log's writing end, for the callback a session prints to. The pty lets go of
/// it when there is no more output, and that ends the log.
pub struct Writer(Arc<OutputLog>);

impl Writer {
    pub fn write(&self, bytes: &[u8]) {
        self.0.write(bytes);
    }
}

impl Drop for Writer {
    fn drop(&mut self) {
        self.0.end();
    }
}

fn no_session() -> WireError {
    WireError::from(crate::ownership::NO_SESSION.to_string())
}

impl Sessions {
    fn all(&self) -> std::sync::MutexGuard<'_, HashMap<String, Entry>> {
        self.all.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Take no more sessions, unless one is running or being started.
    pub fn close_if_idle(&self) -> bool {
        let all = self.all();
        let idle = all.values().all(|e| e.info.exit.is_some());
        if idle {
            self.closed.store(true, Ordering::SeqCst);
        }
        idle
    }

    /// List a session that is about to be started. `replace` says that one with this
    /// id may be running and is to give way.
    pub fn begin<'a>(
        &'a self, info: Info, replace: bool, survived: &'a dyn Fn(&str) -> bool,
    ) -> Result<(Starting<'a>, Writer), WireError> {
        let session = info.session.clone();
        // It names the output on the wire, where there is one byte for its length.
        if session.is_empty() || session.len() > u8::MAX as usize {
            return Err(WireError::new(Code::BadParams, "a session's id is 1 to 255 bytes long"));
        }
        let mut all = self.all();
        if self.closed.load(Ordering::SeqCst) {
            return Err(WireError::new(Code::Failed, "this cowork-deckd is being replaced by a newer one"));
        }
        if !replace && all.contains_key(&session) {
            return Err(WireError::new(Code::Failed, format!("session {session} is already running")));
        }
        let log = Arc::new(OutputLog::default());
        let before = all.insert(session.clone(), Entry { info, log: log.clone(), input: Default::default() });
        Ok((Starting { sessions: self, log: log.clone(), session, before, survived, done: false }, Writer(log)))
    }

    pub fn list(&self) -> Vec<Info> {
        let mut list: Vec<Info> = self.all().values().map(|e| e.info.clone()).collect();
        list.sort_by(|a, b| (a.started_ms, &a.session).cmp(&(b.started_ms, &b.session)));
        list
    }

    pub fn log(&self, session: &str) -> Result<Arc<OutputLog>, WireError> {
        self.all().get(session).map(|e| e.log.clone()).ok_or_else(no_session)
    }

    /// Where to put input for a session, as long as its process is there to read it.
    pub fn input(&self, session: &str) -> Result<Arc<Input>, WireError> {
        self.all().get(session).filter(|e| e.info.exit.is_none()).map(|e| e.input.clone()).ok_or_else(no_session)
    }

    pub fn remove(&self, session: &str) {
        self.all().remove(session);
    }

    pub fn note_state(&self, e: &StatePayload) {
        if let Some(entry) = self.all().get_mut(&e.session) {
            entry.info.state = e.state;
        }
    }

    pub fn note_exit(&self, e: &ExitPayload) {
        if let Some(entry) = self.all().get_mut(&e.session) {
            entry.info.exit = Some(e.clone());
            entry.input.close();
        }
    }
}

impl Starting<'_> {
    /// It runs, and whatever was there before is over.
    pub fn done(mut self) -> Arc<OutputLog> {
        self.done = true;
        self.log.clone()
    }
}

impl Drop for Starting<'_> {
    fn drop(&mut self) {
        if self.done {
            return;
        }
        let mut all = self.sessions.all();
        // Somebody else may have started it again in the meantime.
        if !all.get(&self.session).is_some_and(|e| Arc::ptr_eq(&e.log, &self.log)) {
            return;
        }
        all.remove(&self.session);
        if let Some(before) = self.before.take() {
            if (self.survived)(&self.session) {
                all.insert(self.session.clone(), before);
            }
        }
    }
}

/// What was typed and has not reached the process yet.
///
/// A process that does not read its input blocks whoever writes to it. That must be
/// neither the connection, which would stop answering everything else, nor a request
/// of its own for every key, since those would run out. So a key is taken at once,
/// in order, and one task per session hands them over.
#[derive(Default)]
pub struct Input(Mutex<Pending>);

#[derive(Default)]
struct Pending {
    waiting: VecDeque<Vec<u8>>,
    bytes: usize,
    /// Somebody is handing it over, and will come back for what is added.
    handing: bool,
    closed: bool,
}

impl Input {
    fn pending(&self) -> std::sync::MutexGuard<'_, Pending> {
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Take `data`, to be given to `write` after everything taken before it.
    pub fn push(
        self: &Arc<Input>, data: Vec<u8>, write: impl Fn(&[u8]) -> Result<(), String> + Send + 'static,
    ) -> Result<(), WireError> {
        let mut p = self.pending();
        if p.closed {
            return Err(no_session());
        }
        // One paste may be larger than the limit. What is refused is adding to a heap.
        if p.bytes > 0 && p.bytes + data.len() > MAX_UNREAD {
            return Err(WireError::new(Code::Failed, "the session is not reading its input"));
        }
        p.bytes += data.len();
        p.waiting.push_back(data);
        if !std::mem::replace(&mut p.handing, true) {
            let input = self.clone();
            tokio::task::spawn_blocking(move || input.hand_over(write));
        }
        Ok(())
    }

    fn hand_over(&self, write: impl Fn(&[u8]) -> Result<(), String>) {
        loop {
            let data = {
                let mut p = self.pending();
                match p.waiting.pop_front() {
                    Some(data) => data,
                    None => {
                        p.handing = false;
                        return;
                    }
                }
            };
            if write(&data).is_err() {
                return self.close();
            }
            let mut p = self.pending();
            p.bytes = p.bytes.saturating_sub(data.len());
        }
    }

    /// There is nobody to read it any more.
    fn close(&self) {
        let mut p = self.pending();
        p.closed = true;
        p.waiting.clear();
        p.bytes = 0;
    }
}
