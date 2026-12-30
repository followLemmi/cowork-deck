//! The project's actions, for its agents: `run_action` on the same server as the tools for
//! [other sessions](super::spawn).
//!
//! An agent names one that a person saved and gives nothing else. The deck runs it in the
//! folder the agent works in, with the project's secrets, which the agent does not have, and
//! hides them in what comes back (ADR-0036). A heavy one waits in the machine's queue, by the
//! hook before the tool, as if the agent had typed it.

use super::{lock, Conversation, Shared, State};
use crate::work::actions::Action;
use crate::work::{recipe, secrets};
use serde_json::{json, Value};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

pub const RUN: &str = "mcp__cowork__run_action";

impl Shared {
    /// The project's actions, for one that may change something.
    fn actions_for(&self, st: &State) -> Vec<Action> {
        let ws = st.meta.workspace_id.as_deref().filter(|_| st.meta.work.is_some() || st.meta.pool);
        ws.and_then(|ws| self.actions.of(ws).ok()).map(|book| book.actions).unwrap_or_default()
    }

    pub(super) fn action_named(&self, st: &State, input: &Value) -> Option<Action> {
        let name = input["name"].as_str()?.trim().to_lowercase();
        self.actions_for(st).into_iter().find(|a| a.name.trim().to_lowercase() == name)
    }
}

impl Conversation {
    pub(super) fn told_of_actions(&self) -> Option<String> {
        let (actions, names) = {
            let st = lock(&self.state);
            let actions = self.shared.actions_for(&st);
            let ws = st.meta.workspace_id.clone().filter(|_| !actions.is_empty())?;
            (actions, self.shared.secrets.names(&ws, Path::new(&st.meta.cwd)))
        };
        let list = actions.iter().map(|a| format!("“{}” (`{}`)", a.name, a.command)).collect::<Vec<_>>().join(", ");
        let mut told = format!("The person saved these commands for the project: {list}. `run_action` of the `cowork` server runs one by its \
            name in the folder you work in, and gives you the end of what it printed.");
        if !names.is_empty() {
            told.push_str(&format!(" cowork-deck gives them, and the setup of a copy, these variables: {}. You do not have the values, and they are hidden in \
                what comes back. Do not look for them. Where a command needs one, run it this way, also when it is among the project's checks, and \
                if no action does it, say which one is missing.", names.join(", ")));
        }
        Some(told)
    }

    pub(super) fn action_tools(&self) -> Vec<Value> {
        let names: Vec<String> = self.shared.actions_for(&lock(&self.state)).into_iter().map(|a| a.name).collect();
        if names.is_empty() {
            return Vec::new();
        }
        vec![json!({
            "name": "run_action",
            "description": "Run one of the project's saved commands in the folder you work in, and wait until it ends.",
            "inputSchema": { "type": "object", "required": ["name"], "properties": { "name": { "type": "string", "enum": names } } },
        })]
    }

    /// Run one for the process `number`, and stop it if that is stopped.
    pub(super) fn run_action(&self, number: u64, input: &Value) -> Result<Value, String> {
        self.run_while(input, || {
            let st = lock(&self.state);
            st.turn && st.stopping.is_none() && st.child.as_ref().is_some_and(|c| c.number == number)
        })
    }

    fn run_while(&self, input: &Value, wanted: impl Fn() -> bool + Sync) -> Result<Value, String> {
        let (action, ws, folder, task) = {
            let st = lock(&self.state);
            let action = self.shared.action_named(&st, input).ok_or("The project has no such action.")?;
            (action, st.meta.workspace_id.clone().unwrap_or_default(), st.meta.cwd.clone(), st.meta.work.as_ref().map(|w| w.task.clone()))
        };
        let folder = Path::new(&folder);
        let values = self.shared.secrets.values(&ws, folder).map_err(|why| format!("It did not run. {why}"))?;
        let port = task.and_then(|t| self.shared.tasks.get(&t).ok()).and_then(|t| t.port).unwrap_or(0);
        let env = crate::work::with_port(&self.shared.core.agent_env(Some(&ws)), port);
        let (stop, over) = (AtomicBool::new(false), AtomicBool::new(false));
        let ran = std::thread::scope(|scope| {
            scope.spawn(|| while !over.load(Ordering::SeqCst) {
                stop.fetch_or(!wanted(), Ordering::SeqCst);
                std::thread::sleep(Duration::from_millis(100));
            });
            let ran = recipe::run_until(&action.command, folder, &env, &values, &stop);
            over.store(true, Ordering::SeqCst);
            ran
        });
        Ok(json!({ "action": action.name, "worked": ran.ok, "seconds": ran.ms / 1000, "printed": ran.tail }))
    }
}

impl super::Conversations {
    pub fn secrets(&self, workspace_id: &str) -> Result<Vec<secrets::Seen>, super::WireError> {
        self.folder(workspace_id)?;
        self.shared.secrets.list(workspace_id).map_err(super::failed)
    }

    /// Have a variable be `value` in the project, or in the copy of it at `folder`.
    pub fn set_secret(&self, workspace_id: &str, name: &str, folder: Option<&str>, value: &crate::keep::Token) -> Result<(), super::WireError> {
        self.folder(workspace_id)?;
        let copy = match folder {
            None => None,
            Some(folder) => Some(self.places(workspace_id)?.into_iter().find(|p| p.folder == folder && p.name.is_some())
                .map(|p| (p.folder, p.name.unwrap_or_default())).ok_or_else(|| super::failed("There is no such copy any more."))?),
        };
        self.shared.secrets.set(workspace_id, name, copy, value).map_err(super::failed)
    }

    pub fn remove_secret(&self, workspace_id: &str, id: &str) -> Result<(), super::WireError> {
        self.folder(workspace_id)?;
        self.shared.secrets.remove(workspace_id, id).map_err(super::failed)
    }

    pub fn forget_secrets(&self, workspace_id: &str) {
        self.shared.secrets.forget(workspace_id);
    }
}

#[cfg(test)]
mod tests {
    use super::super::spawn_tests::{read, two};
    use super::super::tests::rest;
    use super::*;
    use crate::keep::Token;

    #[tokio::test(flavor = "multi_thread")]
    async fn an_agent_runs_an_action_with_a_secret_it_is_not_given() {
        let (deck, _kept) = two();
        let action = |id: &str, name: &str, command: &str| Action { id: id.into(), name: name.into(), command: command.into() };
        deck.all.save_actions("a", vec![action("1", "Migrate", "echo to $DB_URL in $(basename $PWD); exit 3"), action("2", "Test", "cargo test"), action("3", "Wait", "sleep 30")]).unwrap();
        deck.all.set_secret("a", "DB_URL", None, &Token::new("postgres://sesame")).unwrap();
        let listed = deck.all.start_session(Some("a".into()), "hello".to_string().into(), None).unwrap();
        let c = deck.all.get(&listed.session).unwrap();
        rest(&c).await;

        // It knows the name, and nothing it was started with has the value.
        assert!(c.told_of_tools().unwrap().contains("these variables: DB_URL"));
        assert!(c.action_tools()[0].to_string().contains("Migrate"));
        let args = read(&deck, "agent.args");
        assert!(args.contains("DB_URL") && !args.contains("sesame"), "{args}");

        let did = c.run_while(&json!({ "name": "migrate" }), || true).unwrap();
        assert_eq!(did["worked"], false);
        assert!(did["printed"].as_str().unwrap().starts_with("to ••• in "), "{did}");
        assert!(c.run_while(&json!({ "name": "rm -rf" }), || true).is_err());
        assert!(c.run_while(&json!({ "name": "Wait" }), || false).unwrap()["printed"].as_str().unwrap().contains("stopped"));

        // It waits in the queue by what it runs, and no person is asked.
        let st = lock(&c.state);
        assert_eq!(c.shared.heavy.list().len(), 0);
        assert_eq!(c.heavy(&st, RUN, &json!({ "name": "Test" }), true).as_deref(), Some("cargo test"));
        assert_eq!(c.heavy(&st, RUN, &json!({ "name": "Migrate" }), true), None);
        assert_eq!(c.may(&st, RUN, &json!({ "name": "Migrate" })), super::super::chat::Verdict::Yes);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_chat_that_only_reads_has_none() {
        let (deck, _kept) = two();
        deck.all.save_actions("a", vec![Action { id: "1".into(), name: "Migrate".into(), command: "true".into() }]).unwrap();
        let c = super::super::spawn_tests::chat(&deck, "a", "hello");
        rest(&c).await;
        assert!(c.told_of_actions().is_none() && c.action_tools().is_empty());
        assert!(c.run_while(&json!({ "name": "Migrate" }), || true).is_err());
    }
}
