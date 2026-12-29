//! What the core tells whoever is watching it.
//!
//! The core used to name the mechanism: it held an `AppHandle` and called `emit`
//! with a string in the middle of its logic. Only a webview can hear that, and
//! the core is about to have listeners that are not webviews (ADR-0019). So it
//! holds an [`EventSink`] instead, and says **what happened**; how that reaches
//! anybody is the sink's business. `tauri_sink` is the one that reaches today's
//! windows, and [`crate::wire::hub`] the one that reaches clients.
//!
//! One method per event rather than one method taking a name. A misspelt event
//! name compiles, is emitted, and is heard by nobody, at both ends and in
//! silence; a misspelt method does not compile. And no method has a default
//! body, so a new event is a decision every sink is made to take.
//!
//! What belongs here is a fact about the core's own state. What one window tells
//! another, the tray panel included, stays with the shell that owns the windows:
//! see the second half of `tauri_sink`.

use crate::memory::ModelDownload;
use crate::model::SessionState;
use crate::pty::{Exit, LiveWork};
use crate::sync::job::SyncState;
use serde::Serialize;
use std::sync::Arc;

/// What each event is called where it has to be a string: in a webview and on the
/// wire. One list, because the frontend listens for the same names whichever of the
/// two they come by.
pub mod names {
    pub const SESSION_STATE: &str = "session://state";
    pub const SESSION_EXIT: &str = "session://exit";
    pub const SESSION_OWNER: &str = "session://owner";
    /// The list of sessions is not what it was, or who holds one of them. The
    /// daemon's alone: a window knows what it started.
    pub const SESSIONS_CHANGED: &str = "sessions://changed";
    /// The tabs of a project, or getting a browser at all. The daemon's alone too.
    pub const BROWSER_CHANGED: &str = "browser://changed";
    /// What is shared with the person's other machines, or how that goes. The daemon's too.
    pub const VAULT_CHANGED: &str = "vault://changed";
    pub const USAGE_CHANGED: &str = "usage://changed";
    pub const TASKS_CHANGED: &str = "tasks://changed";
    pub const RUNS_CHANGED: &str = "runs://changed";
    pub const SCHEDULE_FIRE: &str = "schedule://fire";
    pub const SCHEDULE_BROKEN: &str = "schedule://broken";
    pub const MEMORY_CHANGED: &str = "memory://changed";
    pub const MEMORY_MODEL: &str = "memory://model";
    pub const SYNC_STATE: &str = "sync://state";
    pub const WORKSPACES_CHANGED: &str = "workspaces://changed";
    pub const QUIT_BLOCKED: &str = "app://quit-blocked";
}

/// How the core holds its sink. Shared rather than borrowed, because a session's
/// exit is reported from the thread that waited for the process, long after the
/// call that started it has returned.
pub type Events = Arc<dyn EventSink>;

/// Somebody to tell.
///
/// Nothing here returns a result, and that is the contract rather than an
/// omission: the core carries on whether or not anyone heard. A sink that can
/// fail deals with the failure itself. It must not block either, since a caller
/// may be the thread draining a pty.
pub trait EventSink: Send + Sync + 'static {
    /// A session's two-word summary changed.
    fn session_state(&self, e: StatePayload);
    /// A session has put a question to the person that its work waits for.
    fn person_asked(&self, _session: &str) {}
    /// A session's process is gone, and how it went.
    fn session_exit(&self, e: ExitPayload);
    /// A session is now held by another window.
    fn session_owner(&self, e: OwnerPayload);
    /// A session's output said something about a usage limit.
    fn usage_changed(&self);
    /// The cards under a workspace's tracker root changed on disk.
    fn tasks_changed(&self, e: TasksChanged);
    /// A run of this scenario was opened or closed in the journal.
    fn runs_changed(&self, e: RunsChanged);
    /// A scheduled scenario is due. Whoever hears it launches the session and
    /// answers through `schedule_ack`, so this is the one event that is **owed**
    /// to somebody: see the readiness handshake on `scheduler::run`.
    fn schedule_fire(&self, e: FirePayload);
    /// Schedules cannot fire at all, and the sentence that says why.
    fn schedule_broken(&self, why: String);
    /// The queue of closed sessions' summaries moved.
    fn memory_changed(&self);
    /// The embedding model is being fetched, is ready, or failed.
    fn memory_model(&self, e: ModelDownload);
    /// A sync cycle finished, and what it left to show.
    fn sync_state(&self, e: SyncState);
    /// The set of workspaces is not what it was at boot.
    fn workspaces_changed(&self);
    /// A quit was refused because this work would have died with it.
    fn quit_blocked(&self, work: Vec<LiveWork>);
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct StatePayload {
    pub session: String,
    pub state: SessionState,
}

/// What `session_exit` carries.
///
/// `ok` alone was the whole payload, and it made three different things look
/// identical: a command that failed, a process the app hung up at shutdown, and
/// a `wait()` the app could not read. The frontend now gets the fact rather than
/// a verdict — see `pty::Exit`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ExitPayload {
    pub session: String,
    pub ok: bool,
    pub code: Option<i32>,
    pub signal: Option<String>,
    pub unknown: bool,
}

impl ExitPayload {
    pub fn new(session: String, exit: &Exit) -> ExitPayload {
        ExitPayload {
            session,
            ok: exit.ok(),
            code: exit.code,
            signal: exit.signal.clone(),
            unknown: exit.unknown,
        }
    }
}

/// What `session_owner` carries: a session and the window that now holds it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct OwnerPayload {
    pub session: String,
    pub owner: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TasksChanged {
    pub workspace_id: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RunsChanged {
    pub skill_id: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FirePayload {
    pub skill_id: String,
    /// Which workspace the run belongs in, resolved by the scheduler
    /// (`resolve_workspace`) rather than left to the frontend. `None` when the
    /// scenario's pin names no workspace that exists: the fire still goes out, so
    /// the refusal is journalled as `no-workspace` instead of the schedule going
    /// quiet.
    pub workspace_id: Option<String>,
    /// The occurrence being fired for. The frontend echoes it back through
    /// `schedule_ack` so a late or duplicated ack cannot stamp the wrong run.
    pub occurrence_ms: i64,
    /// True when this fire is making up for a missed occurrence, so the tile
    /// can say why it appeared at a time nobody scheduled.
    pub catch_up: bool,
}

/// A sink that writes down what it was told, for tests that drive the core with
/// nobody attached.
#[cfg(test)]
pub mod recording {
    use super::*;
    use std::sync::Mutex;

    #[derive(Debug, Clone, PartialEq)]
    pub enum Heard {
        SessionState(StatePayload),
        SessionExit(ExitPayload),
        SessionOwner(OwnerPayload),
        UsageChanged,
        TasksChanged(TasksChanged),
        RunsChanged(RunsChanged),
        ScheduleFire(FirePayload),
        ScheduleBroken(String),
        MemoryChanged,
        MemoryModel(String),
        SyncState(SyncState),
        WorkspacesChanged,
        QuitBlocked(usize),
    }

    #[derive(Default)]
    pub struct Recorder(Mutex<Vec<Heard>>);

    impl Recorder {
        pub fn heard(&self) -> Vec<Heard> {
            self.0.lock().unwrap().clone()
        }
        fn note(&self, h: Heard) {
            self.0.lock().unwrap().push(h);
        }
    }

    impl EventSink for Recorder {
        fn session_state(&self, e: StatePayload) { self.note(Heard::SessionState(e)) }
        fn session_exit(&self, e: ExitPayload) { self.note(Heard::SessionExit(e)) }
        fn session_owner(&self, e: OwnerPayload) { self.note(Heard::SessionOwner(e)) }
        fn usage_changed(&self) { self.note(Heard::UsageChanged) }
        fn tasks_changed(&self, e: TasksChanged) { self.note(Heard::TasksChanged(e)) }
        fn runs_changed(&self, e: RunsChanged) { self.note(Heard::RunsChanged(e)) }
        fn schedule_fire(&self, e: FirePayload) { self.note(Heard::ScheduleFire(e)) }
        fn schedule_broken(&self, why: String) { self.note(Heard::ScheduleBroken(why)) }
        fn memory_changed(&self) { self.note(Heard::MemoryChanged) }
        fn memory_model(&self, e: ModelDownload) { self.note(Heard::MemoryModel(e.phase)) }
        fn sync_state(&self, e: SyncState) { self.note(Heard::SyncState(e)) }
        fn workspaces_changed(&self) { self.note(Heard::WorkspacesChanged) }
        fn quit_blocked(&self, work: Vec<LiveWork>) { self.note(Heard::QuitBlocked(work.len())) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// The frontend reads these shapes by name, and nothing else checks them: the
    /// structs moved here from four files, one of which spelled its renames out
    /// field by field.
    #[test]
    fn payloads_keep_the_shape_the_frontend_reads() {
        let json = |v: serde_json::Result<serde_json::Value>| v.unwrap();
        assert_eq!(
            json(serde_json::to_value(FirePayload {
                skill_id: "s".into(), workspace_id: None, occurrence_ms: 7, catch_up: true,
            })),
            json!({ "skillId": "s", "workspaceId": null, "occurrenceMs": 7, "catchUp": true }),
        );
        assert_eq!(
            json(serde_json::to_value(TasksChanged { workspace_id: "w".into() })),
            json!({ "workspaceId": "w" }),
        );
        assert_eq!(
            json(serde_json::to_value(RunsChanged { skill_id: "s".into() })),
            json!({ "skillId": "s" }),
        );
        assert_eq!(
            json(serde_json::to_value(OwnerPayload { session: "a".into(), owner: "main".into() })),
            json!({ "session": "a", "owner": "main" }),
        );
        assert_eq!(
            json(serde_json::to_value(ExitPayload {
                session: "a".into(), ok: false, code: None, signal: Some("SIGHUP".into()), unknown: false,
            })),
            json!({ "session": "a", "ok": false, "code": null, "signal": "SIGHUP", "unknown": false }),
        );
        assert_eq!(
            json(serde_json::to_value(StatePayload { session: "a".into(), state: SessionState::Ended })),
            json!({ "session": "a", "state": "ended" }),
        );
    }
}
