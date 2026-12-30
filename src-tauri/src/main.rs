//! The window (ADR-0021): a client of the daemon, and nothing more.
//!
//! It starts no core, so it takes no configuration directory and has no
//! second-instance guard: two of these are two clients of one daemon.
//!
//! The frontend's whole access to the machine is [`deck_attach`] and [`deck_call`],
//! and [`deck_forward`] for a port of another machine.
//! Neither knows any method by name. What can be called is the daemon's business
//! (`cowork_core::daemon::methods`). Both take a `machine`: none for this one's
//! daemon, or the id of another that paired this one, reached through
//! `cowork_core::peer` with this machine's key.

mod editors;

use cowork_core::daemon::local::{self, Failed};
use cowork_core::peer::{self, Caller, Reach};
use cowork_core::wire::client::{self, Arrival, Arrivals, Client};
use cowork_core::wire::hello::{Hello, Refused};
use cowork_core::wire::message::{Code, WireError};
use serde::Serialize;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;
use tauri::ipc::Channel;
use base64::{prelude::BASE64_STANDARD, Engine};
use tauri::{AppHandle, Manager, State};
use tauri_plugin_updater::{Update, UpdaterExt};

/// The connection to each machine, by its id or `""` for this one, as the page
/// attached last. A page that was reloaded attaches again, and the connection it
/// left is closed by being replaced here.
#[derive(Default)]
struct Deck {
    clients: Mutex<HashMap<String, Client>>,
    /// The way out to other machines past a daemon of an earlier release, which opens
    /// none for a window. Made when one is first asked for.
    caller: tokio::sync::OnceCell<Caller>,
    /// Ports of other machines opened here, by machine and their port there. Each
    /// ends with its own connection, and they all end with the window.
    forwards: Mutex<HashMap<String, HashMap<u16, peer::forward::Forward>>>,
}

impl Deck {
    fn clients(&self) -> std::sync::MutexGuard<'_, HashMap<String, Client>> {
        self.clients.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn forwards(&self) -> std::sync::MutexGuard<'_, HashMap<String, HashMap<u16, peer::forward::Forward>>> {
        self.forwards.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Ask this machine's daemon for something to do with another. None if it is of a
    /// release that does not know how.
    async fn through_ours(&self, method: &str, params: Value) -> Option<Result<(Client, Value), WireError>> {
        let Some(ours) = self.clients().get("").cloned() else {
            return Some(Err(WireError::new(Code::Closed, "This machine's own background service is not connected.")));
        };
        match ours.call(method, params).await {
            Err(e) if e.code == Code::UnknownMethod => None,
            said => Some(said.map(|v| (ours, v))),
        }
    }

    async fn caller(&self, app: &AppHandle) -> Result<&Caller, String> {
        let dir = app.path().app_config_dir().map_err(|e| e.to_string())?;
        self.caller.get_or_try_init(|| async {
            Caller::open(&dir, Reach::Client).map_err(|e| format!("this machine cannot reach others ({e})"))
        }).await
    }
}

/// How another machine is reached: by the way this machine's daemon opened, as that
/// calls it, or by this process itself.
enum Link {
    Ours(Client, Value),
    Own(peer::Link),
}

impl Link {
    async fn way(&self) -> Option<Value> {
        match self {
            Link::Own(link) => serde_json::to_value(link.way()).ok(),
            Link::Ours(ours, way) => {
                let looked = ours.call("look_at_way", serde_json::json!({ "way": way })).await.ok()?;
                Some(looked["way"].clone()).filter(|w| !w.is_null())
            }
        }
    }
}

/// What the daemon sends unasked.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
enum Heard {
    Event { event: String, data: Value },
    /// What a shell printed, in base64 since it need not be text, and where that is
    /// in all it printed.
    Output { session: String, offset: u64, data: String },
    /// It prints nothing more.
    Ended { session: String },
    /// Which way the connection to another machine goes. Said when it is made and
    /// whenever that changes.
    Route { way: Value },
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

/// Connect to the daemon of `machine`, or to this machine's, starting it if need
/// be. What it sends unasked goes to `heard`, for as long as the connection lasts.
#[tauri::command]
async fn deck_attach(app: AppHandle, deck: State<'_, Deck>, machine: Option<String>, heard: Channel<Heard>) -> Result<Attached, NotAttached> {
    let did_not = |why: String| NotAttached::from(Failed::DidNotStart(why));
    let dir = app.path().app_config_dir().map_err(|e| did_not(e.to_string()))?;
    let Some(machine) = machine.filter(|m| !m.is_empty()) else {
        let program = std::env::current_exe().map_err(|e| did_not(e.to_string()))?;
        // A file is in some directory, so this is never the root's `None`.
        let from = program.parent().unwrap_or(&program);
        let found = local::attach(&dir, from).await?;
        deck.clients().insert(String::new(), found.client);
        tauri::async_runtime::spawn(pass_on(found.arrivals, heard, None));
        return Ok(Attached { core: found.core, outdated: found.outdated });
    };

    let unreachable = |why: String| NotAttached { kind: "unreachable", message: format!("The machine could not be reached: {why}") };
    let host: peer::EndpointId = machine.parse().map_err(|_| unreachable(format!("`{machine}` is not a machine's id")))?;
    let me = Hello::client(cowork_core::version());
    let refused = |said: String| NotAttached { kind: "notPaired", message: said };
    let (link, client, arrivals, core) = match deck.through_ours("open_way", serde_json::json!({ "machine": machine })).await {
        Some(opened) => {
            let (ours, opened) = opened.map_err(|e| unreachable(e.message))?;
            if let Some(said) = opened["refused"].as_str() {
                return Err(refused(said.into()));
            }
            let way = opened["way"].clone();
            let socket = opened["socket"].as_str().unwrap_or_default();
            let greeted = match tokio::net::UnixStream::connect(socket).await {
                Ok(stream) => client::connect(stream, &me).await.map_err(|e| e.to_string()),
                Err(e) => Err(e.to_string()),
            };
            match greeted {
                Ok((client, arrivals, core)) => (Link::Ours(ours, way), client, arrivals, core),
                Err(why) => {
                    let ended = ours.call("look_at_way", serde_json::json!({ "way": way, "ended": true })).await.unwrap_or_default();
                    return Err(ended["refused"].as_str().map_or_else(|| unreachable(why), |said| refused(said.into())));
                }
            }
        }
        None => {
            let caller = deck.caller(&app).await.map_err(unreachable)?;
            let peer::Reached { link, client, arrivals, core } = caller.attach(host, &me).await.map_err(|why| match why {
                peer::Unreached::NotPaired(said) => refused(said),
                peer::Unreached::Unreachable(said) => unreachable(said),
            })?;
            (Link::Own(link), client, arrivals, core)
        }
    };
    // A page attaches again when it was reloaded, and knows of no forward then.
    deck.forwards().remove(&machine);
    deck.clients().insert(machine, client);
    let outdated = core.version != cowork_core::version();
    tauri::async_runtime::spawn(pass_on(arrivals, heard, Some(link)));
    Ok(Attached { core, outdated })
}

/// What the daemon sends, to the page, until the connection ends. From another
/// machine also which way it comes, looked at every two seconds.
async fn pass_on(mut arrivals: Arrivals, heard: Channel<Heard>, link: Option<Link>) {
    let mut said = None;
    let mut look = tokio::time::interval(Duration::from_secs(2));
    loop {
        tokio::select! {
            arrival = arrivals.recv() => {
                let Some(arrival) = arrival else { break };
                let _ = match arrival {
                    Arrival::Event { event, data } => heard.send(Heard::Event { event, data }),
                    Arrival::Output { session, offset, bytes } => heard.send(Heard::Output { session, offset, data: BASE64_STANDARD.encode(bytes) }),
                    Arrival::OutputEnd { session, .. } => heard.send(Heard::Ended { session }),
                    Arrival::Refused(why) => {
                        eprintln!("warning: the daemon and this window misunderstand each other: {why}");
                        Ok(())
                    }
                };
            }
            _ = look.tick(), if link.is_some() => {
                let way = match &link {
                    Some(link) => link.way().await,
                    None => None,
                };
                if let Some(way) = way.filter(|w| said.as_ref() != Some(w)) {
                    said = Some(way.clone());
                    let _ = heard.send(Heard::Route { way });
                }
            }
        }
    }
    let _ = heard.send(Heard::Closed);
}

/// Call a method of the daemon of `machine`, or of this machine's.
#[tauri::command]
async fn deck_call(deck: State<'_, Deck>, machine: Option<String>, method: String, params: Value) -> Result<Value, WireError> {
    let client = deck.clients().get(machine.as_deref().unwrap_or("")).cloned();
    match client {
        Some(client) => client.call(&method, params).await,
        None => Err(WireError::new(Code::Closed, "There is no connection yet.")),
    }
}

/// Open `port` of `machine` on this machine's `localhost`, and the port it has here:
/// the same where that was free. This machine's own ports need nothing.
#[tauri::command]
async fn deck_forward(app: AppHandle, deck: State<'_, Deck>, machine: Option<String>, port: u16) -> Result<u16, String> {
    let Some(machine) = machine.filter(|m| !m.is_empty()) else { return Ok(port) };
    if let Some(opened) = deck.through_ours("open_port", serde_json::json!({ "machine": machine, "port": port })).await {
        let (_, local) = opened.map_err(|e| e.message)?;
        return serde_json::from_value(local).map_err(|e| e.to_string());
    }
    if let Some(open) = deck.forwards().get_mut(&machine).and_then(|f| {
        f.retain(|_, forward| !forward.ended());
        f.get(&port).map(|forward| forward.local)
    }) {
        return Ok(open);
    }
    let host: peer::EndpointId = machine.parse().map_err(|_| format!("`{machine}` is not a machine's id"))?;
    let forward = deck.caller(&app).await?.forward(host, port).await?;
    let local = forward.local;
    deck.forwards().entry(machine).or_default().insert(port, forward);
    Ok(local)
}

/// Stop opening `port` of `machine` here.
#[tauri::command]
async fn deck_unforward(deck: State<'_, Deck>, machine: Option<String>, port: u16) -> Result<(), WireError> {
    let to = serde_json::json!({ "machine": machine.as_deref().unwrap_or(""), "port": port });
    if let Some(closed) = deck.through_ours("close_port", to).await {
        return closed.map(drop);
    }
    if let Some(forwards) = deck.forwards().get_mut(machine.as_deref().unwrap_or("")) {
        forwards.remove(&port);
    }
    Ok(())
}

/// Tell the person at this machine, and whether they clicked on it, which is known
/// once the notification is gone. A click brings the window to the front.
#[tauri::command]
async fn deck_notify(app: AppHandle, title: String, body: String) -> bool {
    let clicked = shown(&app, title, body).await;
    if clicked {
        if let Some(window) = app.webview_windows().into_values().next() {
            let _ = window.unminimize();
            let _ = window.show();
            let _ = window.set_focus();
        }
    }
    clicked
}

#[cfg(target_os = "linux")]
async fn shown(_: &AppHandle, title: String, body: String) -> bool {
    let (tell, told) = tokio::sync::oneshot::channel();
    // One may stay for as long as the person leaves it there.
    std::thread::spawn(move || {
        // The body is markup.
        let body = body.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
        let shown = notify_rust::Notification::new()
            .appname("Cowork").icon("cowork-deck").summary(&title).body(&body).action("default", "Open").show();
        match shown {
            Ok(notification) => notification.wait_for_action(|action| { let _ = tell.send(action == "default"); }),
            Err(e) => eprintln!("warning: could not show a notification ({e})"),
        }
    });
    told.await.unwrap_or(false)
}

#[cfg(not(target_os = "linux"))]
async fn shown(app: &AppHandle, title: String, body: String) -> bool {
    use tauri_plugin_notification::NotificationExt;
    if let Err(e) = app.notification().builder().title(title).body(body).show() {
        eprintln!("warning: could not show a notification ({e})");
    }
    false
}

/// The code editors on this machine.
#[tauri::command]
async fn deck_editors() -> Vec<editors::Editor> {
    tauri::async_runtime::spawn_blocking(editors::all).await.unwrap_or_default()
}

/// Open a file of this machine in one of them.
#[tauri::command]
async fn deck_edit(editor: String, folder: String, path: String, line: u32) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || editors::open(&editor, &folder, &path, line)).await.map_err(|e| e.to_string())?
}

/// Draw the page `by` times as large. The engine does it, so that what the page measures
/// stays what it is drawn at.
#[tauri::command]
fn deck_zoom(window: tauri::WebviewWindow, by: f64) -> Result<(), String> {
    window.set_zoom(by.clamp(0.5, 3.0)).map_err(|e| e.to_string())
}

/// How many sessions need the person, on the dock or the taskbar. None is no number.
#[tauri::command]
fn deck_badge(window: tauri::WebviewWindow, count: u32) -> Result<(), String> {
    window.set_badge_count((count > 0).then_some(i64::from(count))).map_err(|e| e.to_string())
}

/// The version of a newer release, if there is one. None also for a copy that no
/// installer put here, which has nothing an update could replace.
#[tauri::command]
async fn deck_update(app: AppHandle) -> Result<Option<Newer>, String> {
    use tauri::utils::config::BundleType;
    let Some(bundle) = tauri::utils::platform::bundle_type().filter(|_| !cfg!(debug_assertions)) else { return Ok(None) };
    let alone = matches!(bundle, BundleType::AppImage | BundleType::App | BundleType::Dmg);
    Ok(newer(&app).await?.map(|update| Newer { version: update.version, alone }))
}

/// A newer release of the app.
#[derive(Debug, Serialize)]
struct Newer {
    version: String,
    /// It can be installed with nobody there: a package of the system asks for a password.
    alone: bool,
}

async fn newer(app: &AppHandle) -> Result<Option<Update>, String> {
    app.updater().map_err(|e| e.to_string())?.check().await.map_err(|e| e.to_string())
}

/// Put the newer release in the place of this one and start it. It is taken only with
/// the signature of `tauri.conf.json`. The daemon and its sessions go on meanwhile.
#[tauri::command]
async fn deck_install(app: AppHandle) -> Result<(), String> {
    let update = newer(&app).await?.ok_or("There is no newer release any more.")?;
    update.download_and_install(|_, _| {}, || {}).await.map_err(|e| e.to_string())?;
    let Some(mut anew) = cowork_core::appimage::anew() else { app.restart() };
    anew.args(std::env::args_os().skip(1)).spawn().map_err(|e| format!("It is installed, but did not start: {e}"))?;
    app.exit(0);
    Ok(())
}

/// Run the window until it is closed. The sessions go on without it.
/// The version of the WebKitGTK this runs with.
#[cfg(target_os = "linux")]
fn engine() -> [u32; 3] {
    extern "C" {
        fn webkit_get_major_version() -> std::ffi::c_uint;
        fn webkit_get_minor_version() -> std::ffi::c_uint;
        fn webkit_get_micro_version() -> std::ffi::c_uint;
    }
    // SAFETY: they take nothing and answer with a constant of the library.
    unsafe { [webkit_get_major_version(), webkit_get_minor_version(), webkit_get_micro_version()] }
}

fn main() {
    #[cfg(target_os = "linux")]
    {
        let engine = engine();
        if std::env::args_os().nth(1).is_some_and(|a| a == cowork_core::appimage::ENGINE) {
            return println!("{}", engine.map(|n| n.to_string()).join("."));
        }
        cowork_core::appimage::system_engine(engine);
    }
    #[cfg(target_os = "linux")]
    let old = engine() < [2, 52, 0];
    #[cfg(not(target_os = "linux"))]
    let old = false;
    cowork_core::appimage::quiet_driver();
    cowork_core::moved::take_over();
    let mut context: tauri::Context = tauri::generate_context!();
    // What a browser's tab shows comes over a socket of the daemon's on this machine,
    // or through a port of another one opened here (`cowork_core::browser`).
    let security = &mut context.config_mut().app.security;
    for policy in [&mut security.csp, &mut security.dev_csp] {
        if let Some(tauri::utils::config::Csp::Policy(policy)) = policy {
            *policy = policy.replace("connect-src 'self'", "connect-src 'self' ws://127.0.0.1:*");
        }
    }
    tauri::Builder::default()
        // The frame for pages agents made, which has rules of its own: under the
        // window's nothing in them would run.
        .register_uri_scheme_protocol("mockup", |_, _| {
            tauri::http::Response::builder().header("Content-Type", "text/html; charset=utf-8")
                .body(include_bytes!("../../phone/public/mockup.html").as_slice()).expect("it is made of constants")
        })
        // The page leaves out what an old WebKitGTK is too slow for (`appearance.ts`).
        .plugin(tauri::plugin::Builder::<tauri::Wry>::new("engine").js_init_script(if old { "window.OLD_ENGINE = true;" } else { "" }).build())
        .plugin(tauri_plugin_window_state::Builder::default().build())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(Deck::default())
        .invoke_handler(tauri::generate_handler![deck_attach, deck_call, deck_forward, deck_unforward, deck_notify, deck_editors, deck_edit, deck_zoom, deck_badge, deck_update, deck_install])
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
        let output = Heard::Output { session: "s".into(), offset: 3, data: "aGk=".into() };
        assert_eq!(json!(output), json!({ "kind": "output", "session": "s", "offset": 3, "data": "aGk=" }));
        assert_eq!(json!(Heard::Ended { session: "s".into() }), json!({ "kind": "ended", "session": "s" }));
        assert_eq!(json!(Heard::Closed), json!({ "kind": "closed" }));
        assert_eq!(json!(Heard::Route { way: json!(peer::Way::Ssh) }), json!({ "kind": "route", "way": "ssh" }));

        let attached = json!(Attached { core: Hello::core("0.6.0"), outdated: true });
        assert_eq!(attached["version"], "0.6.0");
        assert_eq!(attached["outdated"], true);

        // `main` adds the browser's sockets after this, and would add nothing without it.
        let config = include_str!("../tauri.conf.json");
        assert_eq!(config.matches("connect-src 'self'").count(), 2);

        let why = json!(NotAttached::from(Failed::InUse));
        assert_eq!(why["kind"], "inUse");
        assert!(why["message"].as_str().unwrap().contains("Close it"));
    }
}
