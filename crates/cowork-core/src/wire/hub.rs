//! The core's events, sent to every client that is attached.

use super::server::{event, Peer};
use crate::events::{
    names, EventSink, ExitPayload, FirePayload, OwnerPayload, RunsChanged, StatePayload,
    TasksChanged,
};
use crate::memory::ModelDownload;
use crate::pty::LiveWork;
use crate::sync::job::SyncState;
use serde::Serialize;
use std::sync::Mutex;

/// A sink with any number of clients behind it, none included.
///
/// Nobody listening is ordinary for a daemon, and an event then goes nowhere: a
/// client that attaches reads the state first and hears what changes after that.
#[derive(Default)]
pub struct Hub(Mutex<Vec<Peer>>);

impl Hub {
    /// Tell this client too, from now until its connection ends.
    pub fn join(&self, peer: Peer) {
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(peer);
    }

    /// Whether no client is attached.
    pub fn nobody(&self) -> bool {
        !self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).iter().any(Peer::is_open)
    }

    /// A session was started, closed or let go of. For a client to read the list
    /// again, whoever did it.
    pub fn sessions_changed(&self) {
        self.all(names::SESSIONS_CHANGED, ());
    }

    /// The tabs of a project are not what they were, or with `""` whether there is a
    /// browser to run.
    pub fn browser_changed(&self, workspace: &str) {
        self.all(names::BROWSER_CHANGED, serde_json::json!({ "workspaceId": workspace }));
    }

    pub fn vault_changed(&self) {
        self.all(names::VAULT_CHANGED, ());
    }

    /// Under the lock throughout, so that every client hears events in one order.
    /// Queueing one never waits.
    fn all(&self, name: &str, data: impl Serialize) {
        let mut peers = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        peers.retain(Peer::is_open);
        if peers.is_empty() {
            return;
        }
        if let Some(frame) = event(name, &data) {
            for p in peers.iter() {
                p.unasked(frame.clone());
            }
        }
    }
}

impl EventSink for Hub {
    fn session_state(&self, e: StatePayload) { self.all(names::SESSION_STATE, e) }
    fn session_exit(&self, e: ExitPayload) { self.all(names::SESSION_EXIT, e) }
    fn session_owner(&self, e: OwnerPayload) { self.all(names::SESSION_OWNER, e) }
    fn usage_changed(&self) { self.all(names::USAGE_CHANGED, ()) }
    fn tasks_changed(&self, e: TasksChanged) { self.all(names::TASKS_CHANGED, e) }
    fn runs_changed(&self, e: RunsChanged) { self.all(names::RUNS_CHANGED, e) }
    fn schedule_fire(&self, e: FirePayload) { self.all(names::SCHEDULE_FIRE, e) }
    fn schedule_broken(&self, why: String) { self.all(names::SCHEDULE_BROKEN, why) }
    fn memory_changed(&self) { self.all(names::MEMORY_CHANGED, ()) }
    fn memory_model(&self, e: ModelDownload) { self.all(names::MEMORY_MODEL, e) }
    fn sync_state(&self, e: SyncState) { self.all(names::SYNC_STATE, e) }
    fn workspaces_changed(&self) { self.all(names::WORKSPACES_CHANGED, ()) }
    fn quit_blocked(&self, work: Vec<LiveWork>) { self.all(names::QUIT_BLOCKED, work) }
}
