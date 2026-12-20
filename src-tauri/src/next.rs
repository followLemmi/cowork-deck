//! The new window (ADR-0021): a client of the daemon, and nothing more.
//!
//! Started by `cowork-deck --next`, beside the app that is there today, until it
//! does all that one does. It starts no core, so it takes no configuration directory
//! and has no second-instance guard: two of these are two clients of one daemon.
//!
//! The frontend's whole access to the machine is [`deck_attach`] and [`deck_call`].
//! Neither knows any method by name. What can be called is the daemon's business
//! (`cowork_core::daemon::methods`), and the same frontend is to reach another
//! machine's daemon, or run in a browser, where these two do not exist.

use cowork_core::daemon::local::{self, Failed};
use cowork_core::wire::client::{Arrival, Client};
use cowork_core::wire::hello::{Hello, Refused};
use cowork_core::wire::message::{Code, WireError};
use serde::Serialize;
use serde_json::Value;
use std::sync::Mutex;
use tauri::ipc::Channel;
use tauri::{AppHandle, Manager, State};

const PAGE: &str = "next.html";

/// Whether this launch asks for the new window.
pub fn wanted() -> bool {
    std::env::args_os().skip(1).any(|a| a == "--next")
}

/// The connection of the page that attached last. A page that was reloaded attaches
/// again, and the connection it left is closed by being replaced here.
#[derive(Default)]
struct Deck(Mutex<Option<Client>>);

impl Deck {
    fn client(&self) -> std::sync::MutexGuard<'_, Option<Client>> {
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

/// What the daemon sends unasked.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
enum Heard {
    Event { event: String, data: Value },
    /// The connection is gone, and nothing follows this.
    Closed,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Attached {
    #[serde(flatten)]
    core: Hello,
    outdated: bool,
}

/// Why there is no connection. `kind` is for the page to say what to do about it,
/// and `message` is for a person.
#[derive(Debug, Serialize)]
struct NotAttached {
    kind: &'static str,
    message: String,
}

impl From<Failed> for NotAttached {
    fn from(why: Failed) -> NotAttached {
        let kind = match why {
            Failed::Refused(Refused::Version { .. }) => "version",
            Failed::Refused(_) => "refused",
            Failed::InUse => "inUse",
            Failed::DidNotStart(_) => "didNotStart",
        };
        NotAttached { kind, message: why.to_string() }
    }
}

/// Connect to this machine's daemon, starting it if need be. What it sends unasked
/// goes to `heard`, for as long as the connection lasts.
#[tauri::command]
async fn deck_attach(app: AppHandle, deck: State<'_, Deck>, heard: Channel<Heard>) -> Result<Attached, NotAttached> {
    let did_not = |why: String| NotAttached::from(Failed::DidNotStart(why));
    let dir = app.path().app_config_dir().map_err(|e| did_not(e.to_string()))?;
    let program = std::env::current_exe().map_err(|e| did_not(e.to_string()))?;
    // A file is in some directory, so this is never the root's `None`.
    let from = program.parent().unwrap_or(&program);

    let found = local::attach(&dir, from).await?;
    let mut arrivals = found.arrivals;
    *deck.client() = Some(found.client);
    tauri::async_runtime::spawn(async move {
        while let Some(arrival) = arrivals.recv().await {
            let _ = match arrival {
                Arrival::Event { event, data } => heard.send(Heard::Event { event, data }),
                // It comes to who asks for it, and this window does not yet.
                Arrival::Output { .. } | Arrival::OutputEnd { .. } => Ok(()),
                Arrival::Refused(why) => {
                    eprintln!("warning: the daemon and this window misunderstand each other: {why}");
                    Ok(())
                }
            };
        }
        let _ = heard.send(Heard::Closed);
    });
    Ok(Attached { core: found.core, outdated: found.outdated })
}

/// Call a method of the daemon.
#[tauri::command]
async fn deck_call(deck: State<'_, Deck>, method: String, params: Value) -> Result<Value, WireError> {
    let client = deck.client().clone();
    match client {
        Some(client) => client.call(&method, params).await,
        None => Err(WireError::new(Code::Closed, "There is no connection yet.")),
    }
}

/// Run the new window until it is closed. The sessions go on without it.
pub fn run(mut context: tauri::Context) {
    for window in &mut context.config_mut().app.windows {
        window.url = tauri::WebviewUrl::App(PAGE.into());
    }
    tauri::Builder::default()
        .plugin(tauri_plugin_window_state::Builder::default().build())
        .plugin(tauri_plugin_opener::init())
        .manage(Deck::default())
        .invoke_handler(tauri::generate_handler![deck_attach, deck_call])
        .run(context)
        .expect("error while running cowork-deck");
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// `src/next/host.ts` is written against these.
    #[test]
    fn what_the_page_is_sent() {
        let event = Heard::Event { event: "sessions://changed".into(), data: Value::Null };
        assert_eq!(json!(event), json!({ "kind": "event", "event": "sessions://changed", "data": null }));
        assert_eq!(json!(Heard::Closed), json!({ "kind": "closed" }));

        let attached = json!(Attached { core: Hello::core("0.6.0"), outdated: true });
        assert_eq!(attached["version"], "0.6.0");
        assert_eq!(attached["outdated"], true);

        let why = json!(NotAttached::from(Failed::InUse));
        assert_eq!(why["kind"], "inUse");
        assert!(why["message"].as_str().unwrap().contains("Close it"));
    }
}
