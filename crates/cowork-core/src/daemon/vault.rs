//! The sync between a person's machines, as the daemon keeps it going. What it does is
//! in [`crate::core::vault`].

use super::Daemon;
use crate::events::EventSink;
use serde_json::json;
use std::sync::{mpsc, Arc};
use std::time::Duration;

/// How often a machine asks what is new, which is one request.
const EVERY: Duration = Duration::from_secs(60);
/// How long the reasons for a round are gathered.
const GATHER: Duration = Duration::from_millis(500);

impl Daemon {
    /// Sync now and then, for as long as the daemon runs, and at once when it is asked.
    pub fn keep_in_step(self: &Arc<Self>) {
        let (tx, wanted) = mpsc::channel();
        if self.ear.step.set(tx).is_err() {
            return;
        }
        let daemon = self.clone();
        std::thread::spawn(move || {
            let mut asked = false;
            loop {
                daemon.step(asked);
                let first = wanted.recv_timeout(EVERY);
                if first.is_ok() {
                    // More may follow at once, and what caused it is about to be written.
                    std::thread::sleep(GATHER);
                }
                asked = first.unwrap_or(false);
                while let Ok(also) = wanted.try_recv() {
                    asked |= also;
                }
            }
        });
    }

    /// One round, told to the clients where it changed something, or in any case.
    pub(super) fn step(&self, tell: bool) {
        let came = self.core.sync_vault();
        if came.projects {
            self.ear.workspaces_changed();
        }
        if came.talks {
            self.conversations.talks_came();
        }
        if came.memory {
            self.ear.memory_changed();
        }
        if came.told || tell {
            self.ear.hub.vault_changed();
        }
    }

    /// Have a round soon, and the clients read again.
    pub(super) fn step_soon(&self) {
        self.ear.hub.vault_changed();
        if let Some(step) = self.ear.step.get() {
            let _ = step.send(true);
        }
    }

    /// Let in a machine this one reaches, with a code nobody has to type. It shares nothing
    /// of its own until somebody chooses that there.
    pub(super) fn add_to_vault(&self, machine: &str) -> Result<(), String> {
        let far = self.conversations.far();
        let machine = far.machine(machine)?;
        let code = self.core.invite_to_vault()?;
        far.call(&machine, "join_vault", json!({ "code": code, "every": false })).map_err(|e| e.to_string())?;
        Ok(())
    }
}
