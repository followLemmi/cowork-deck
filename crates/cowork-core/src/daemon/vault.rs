//! The sync between a person's machines, as the daemon keeps it going. What it does is
//! in [`crate::core::vault`].

use super::Daemon;
use crate::events::EventSink;
use serde_json::json;
use std::sync::{mpsc, Arc};
use std::time::Duration;

/// How often a machine asks what is new, which is one request.
const EVERY: Duration = Duration::from_secs(60);

impl Daemon {
    /// Sync now and then, for as long as the daemon runs, and at once when it is asked.
    pub fn keep_in_step(self: &Arc<Self>) {
        let (tx, wanted) = mpsc::channel();
        if self.step.set(tx).is_err() {
            return;
        }
        let daemon = self.clone();
        std::thread::spawn(move || {
            let mut asked = false;
            loop {
                daemon.step(asked);
                asked = wanted.recv_timeout(EVERY).is_ok();
                while wanted.try_recv().is_ok() {}
            }
        });
    }

    /// One round, told to the clients where it changed something, or in any case.
    pub(super) fn step(&self, tell: bool) {
        let came = self.core.sync_vault();
        if came.projects {
            self.ear.workspaces_changed();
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
        if let Some(step) = self.step.get() {
            let _ = step.send(());
        }
    }

    /// Let in a machine this one reaches, with a code nobody has to type.
    pub(super) fn add_to_vault(&self, machine: &str) -> Result<(), String> {
        let far = self.conversations.far();
        let machine = far.machine(machine)?;
        let code = self.core.invite_to_vault()?;
        far.call(&machine, "join_vault", json!({ "code": code, "every": self.core.shares_every()? })).map_err(|e| e.to_string())?;
        Ok(())
    }
}
