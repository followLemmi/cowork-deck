//! `cowork-deckd`: a [`Core`] with no window, serving whoever attaches (ADR-0019).
//!
//! It owns the sessions, so they go on when the last client leaves. A client is a
//! connection that speaks [`crate::wire`]; what it may call is the table in
//! [`methods`].
//!
//! # Who may connect
//!
//! Whoever can open the socket, and that is the same user of this machine: it is in
//! a directory nobody else can enter. Nothing is asked after that, because a program
//! running as this user could start an agent without us. Another machine comes in
//! over [`crate::peer`], which settles who it is before a byte of this is spoken, and
//! may then do all the same but pair or unpair devices.
//!
//! # Who may type
//!
//! Every client may watch a session and one at a time may write to it, which is
//! `ownership` with a connection where the app has a window. Whoever asks last gets
//! it: there is one person behind all the clients, and the one they are typing in is
//! the right one. A client that leaves lets go of what it held and ends nothing.

pub mod local;
mod methods;
mod road;
mod sessions;
pub mod stdio;
mod ways;
pub mod notices;
mod push;
mod unattended;
mod vault;

#[cfg(test)]
mod tests;

use crate::browser::Browsers;
use crate::conversation::Conversations;
use crate::core::Core;
use crate::events::{
    EventSink, ExitPayload, FirePayload, OwnerPayload, RunsChanged, StatePayload, };
use crate::memory::ModelDownload;
use crate::peer::Peers;
use crate::wire::hello::Hello;
use crate::wire::hub::Hub;
use crate::wire::server;
use sessions::Sessions;
use std::collections::HashSet;
use std::io;
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::UnixListener;

/// What the core tells the daemon: kept where it is state, sent on to the clients,
/// and acted on where it is a schedule that came due.
pub struct Ear {
    hub: Hub,
    sessions: Sessions,
    due: Mutex<mpsc::Sender<FirePayload>>,
    /// For [`Daemon::tell_when_alone`], once it is asked for.
    alone: OnceLock<mpsc::Sender<(Instant, StatePayload)>>,
    /// For [`Daemon::tell_phones`].
    phones: OnceLock<mpsc::Sender<(Instant, StatePayload)>>,
    /// For [`Daemon::keep_in_step`]: a round is wanted now, and whether it is to be told
    /// of in any case.
    step: OnceLock<mpsc::Sender<bool>>,
}

impl Ear {
    /// And the runs that come due, in order, for [`Daemon::launch_due`].
    pub fn new() -> (Arc<Ear>, mpsc::Receiver<FirePayload>) {
        let (due, to_launch) = mpsc::channel();
        (Arc::new(Ear { hub: Hub::default(), sessions: Sessions::default(), due: Mutex::new(due), alone: OnceLock::new(), phones: OnceLock::new(), step: OnceLock::new() }), to_launch)
    }

    /// Only passed on here: the conversation that says so is held meanwhile.
    fn tell(&self, e: &StatePayload) {
        for teller in [&self.alone, &self.phones] {
            if let Some(teller) = teller.get() {
                let _ = teller.send((Instant::now(), e.clone()));
            }
        }
    }
}

impl EventSink for Ear {
    // Kept before it is sent, so a client that reads the list after hearing of a
    // change never reads the state from before it.
    fn session_state(&self, e: StatePayload) {
        self.sessions.note_state(&e);
        self.tell(&e);
        // What was said is on the person's other machines by the time they get there.
        if !matches!(e.state, crate::model::SessionState::Working) {
            if let Some(step) = self.step.get() {
                let _ = step.send(false);
            }
        }
        self.hub.session_state(e);
    }
    fn person_asked(&self, session: &str) {
        // The windows see it in the pool.
        self.tell(&StatePayload { session: session.into(), state: crate::model::SessionState::WaitingInput });
    }
    fn session_exit(&self, e: ExitPayload) {
        self.sessions.note_exit(&e);
        self.hub.session_exit(e);
    }
    /// Not sent on: the daemon launches these itself, and a client that launched
    /// one too would make it two. They hear of the run from `runs_changed`.
    fn schedule_fire(&self, e: FirePayload) {
        let _ = self.due.lock().unwrap_or_else(std::sync::PoisonError::into_inner).send(e);
    }
    fn session_owner(&self, e: OwnerPayload) { self.hub.session_owner(e) }
    fn runs_changed(&self, e: RunsChanged) { self.hub.runs_changed(e) }
    fn schedule_broken(&self, why: String) { self.hub.schedule_broken(why) }
    fn memory_changed(&self) { self.hub.memory_changed() }
    fn memory_model(&self, e: ModelDownload) { self.hub.memory_model(e) }
    fn workspaces_changed(&self) { self.hub.workspaces_changed() }
}

/// A core, the sessions it runs, and the clients on it.
pub struct Daemon {
    core: Arc<Core>,
    ear: Arc<Ear>,
    conversations: Arc<Conversations>,
    browsers: Arc<Browsers>,
    hearing: Arc<crate::hearing::Hearing>,
    /// How many clients there have been, which is what the next one is named after.
    clients: AtomicU64,
    /// Whether the app started it, and may therefore put a newer one in its place.
    for_app: bool,
    /// It is to stop.
    leaving: tokio::sync::Notify,
    /// The program to go on as, once it has stopped.
    next: Mutex<Option<PathBuf>>,
    updates: Arc<crate::update::Updates>,
    /// The other machines that may connect, once it is open to them.
    peers: OnceLock<Arc<Peers>>,
    /// What of those this machine reaches is open for its windows.
    ways: ways::Ways,
    /// The clients with a person at them, by name, as they say themselves.
    present: Mutex<HashSet<String>>,
    /// The devices that are told while there is none.
    phones: push::Phones,
}

impl crate::update::Quiet for Daemon {
    fn close(&self, now: bool) -> bool {
        // At once, those at work are cut off by the stop itself, and marked as such.
        now || self.close_if_idle()
    }

    fn open(&self) {
        self.conversations.resume();
        self.ear.sessions.open();
    }

    fn go_on_as(&self, program: PathBuf) {
        *self.next.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(program);
        self.leaving.notify_one();
    }
}

/// What the id of a shell beside a session begins with. The session's own follows.
/// `src/next/shell.ts` names them so.
const BESIDE: &str = "shell:";

/// Where the socket is, under a config directory.
pub fn socket(dir: &Path) -> PathBuf {
    dir.join("run").join("deckd.sock")
}

/// Open the socket of `dir`. Only for the process that holds `dir`: it takes the
/// place of whatever socket is there, which can then only be one left by a daemon
/// that died.
pub fn listen(dir: &Path) -> io::Result<UnixListener> {
    let path = socket(dir);
    let run = path.parent().expect("a socket is in a directory");
    // The directory keeps others out rather than the socket's own mode, which could
    // only be set after the socket was already there to connect to.
    match std::fs::DirBuilder::new().mode(0o700).create(run) {
        Err(e) if e.kind() != io::ErrorKind::AlreadyExists => return Err(e),
        _ => std::fs::set_permissions(run, std::fs::Permissions::from_mode(0o700))?,
    }
    match std::fs::remove_file(&path) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => UnixListener::bind(&path),
    }
}

impl Daemon {
    /// Over a core that reports to this `ear`.
    pub fn new(core: Arc<Core>, ear: Arc<Ear>, for_app: bool) -> Arc<Daemon> {
        let (hub, tabs) = (ear.clone(), ear.clone());
        let dir = core.store().dir.clone();
        let hearing = crate::hearing::Hearing::new(&dir);
        let browsers = Browsers::open(core.store().dir.join("browser"), move |workspace| tabs.hub.browser_changed(workspace));
        Arc::new_cyclic(|me: &std::sync::Weak<Daemon>| {
            let me = me.clone();
            let conversations = Conversations::open(core.clone(), browsers.clone(), move || {
                hub.hub.sessions_changed();
                if let Some(daemon) = me.upgrade() {
                    daemon.close_left_shells();
                }
            });
            let phones = push::Phones::open(&core.store().dir);
            Daemon { core, ear, conversations, browsers,
            hearing, clients: AtomicU64::new(0), for_app, leaving: Default::default(), next: Default::default(),
            updates: crate::update::Updates::of(&dir), peers: OnceLock::new(),
            ways: Default::default(), present: Default::default(), phones }
        })
    }

    /// End the shells that were opened beside a session that is gone, or in a folder
    /// that is, as a task's copy when the task is done. Not on this thread: a
    /// conversation may be held by whoever says that something changed.
    fn close_left_shells(self: &Arc<Self>) {
        let beside = |s: &sessions::Info| s.session.strip_prefix(BESIDE).map(str::to_string);
        let shells: Vec<_> = self.ear.sessions.list().into_iter().filter_map(|s| Some((beside(&s)?, s))).collect();
        if shells.is_empty() {
            return;
        }
        let daemon = self.clone();
        std::thread::spawn(move || {
            for (of, shell) in shells {
                let there = daemon.conversations.get(&of).is_ok() || daemon.ear.sessions.log(&of).is_ok();
                if !there || !Path::new(&shell.cwd).is_dir() {
                    daemon.close(&shell.session);
                }
            }
        });
    }

    /// Have `say` tell a person of a session that wants them, by a title and a text,
    /// while no client is attached that would.
    pub fn tell_when_alone(self: &Arc<Self>, say: impl Fn(&str, &str) + Send + 'static) {
        let (tx, heard) = mpsc::channel();
        if self.ear.alone.set(tx).is_err() {
            return;
        }
        let (at, here, daemon) = (self.core.store().dir.clone(), self.clone(), self.clone());
        let ask = notices::Ask {
            level: Box::new(move || notices::read(&at).level),
            alone: Box::new(move || here.ear.hub.nobody()),
            find: Box::new(move |session, state| daemon.worth_telling(session, state)),
        };
        std::thread::spawn(move || notices::tell(heard, notices::PAUSE, ask, say));
    }

    /// A session's title and project, if a person is to be told that it is in `state`.
    fn worth_telling(&self, session: &str, state: crate::model::SessionState) -> Option<notices::About> {
        let all = self.conversations.list();
        let waits = |p: &String| all.iter().any(|c| c.session == *p && c.state == crate::model::SessionState::Working);
        // One that a session here started on another machine wants whoever is here.
        if let Some(c) = self.conversations.far_child(session).filter(|c| c.now.state == state) {
            let heard = state == crate::model::SessionState::Done && waits(&c.origin.parent);
            return (!heard).then_some(notices::About { title: c.title, place: Some(c.machine.name), what: None });
        }
        // One that hands out work is as its tasks are, whatever it did last itself.
        let news = self.conversations.news_of_pool(session, state);
        let what = match news {
            Some(None) => return None,
            Some(what) => what,
            None => None,
        };
        let c = all.iter().find(|c| c.session == session && (c.state == state || what.is_some()))?.clone();
        // What a review comes to is for the session that asked for it.
        if state == crate::model::SessionState::Done && c.review {
            return None;
        }
        // And what a session started for itself is for that one, while it is at it.
        if state == crate::model::SessionState::Done && c.parent.as_ref().is_some_and(waits) {
            return None;
        }
        let project = self.core.workspaces().ok()?.into_iter().find(|w| Some(&w.id) == c.workspace_id.as_ref());
        Some(notices::About { title: c.title, place: project.map(|w| w.name), what })
    }

    /// Tell the phones that asked for it of a session that wants a person, while the
    /// person is at no client.
    pub fn tell_phones(self: &Arc<Self>) {
        let (tx, heard) = mpsc::channel();
        if self.ear.phones.set(tx).is_err() {
            return;
        }
        let daemon = self.clone();
        std::thread::spawn(move || {
            let ask = push::Ask {
                level: &|| notices::read(&daemon.core.store().dir).level,
                here: &|| !daemon.present().is_empty(),
                none: &|| daemon.phones.none(),
                find: &|session, state| daemon.worth_telling(session, state),
            };
            push::tell(heard, notices::PAUSE, push::PATIENCE, ask, |session, what, notices::About { title, place, what: own }| {
                let on = crate::peer::machine_name();
                let what = own.unwrap_or_else(|| what.to_string());
                let place = place.map_or_else(|| on.clone(), |p| format!("{p} on {on}"));
                daemon.phones.send(&push::Said {
                    title, body: format!("{what} · {place}"),
                    machine: daemon.peers().ok().map(|p| p.id().to_string()), session: Some(session.into()),
                });
            });
        });
    }

    fn present(&self) -> std::sync::MutexGuard<'_, HashSet<String>> {
        self.present.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Have `say` remind a person, by a title and a text, of the issues they asked to be
    /// reminded of. Their lists are of this machine, so it is told here and once.
    pub fn remind(self: &Arc<Self>, say: impl Fn(&str, &str) + Send + 'static) {
        let daemon = self.clone();
        std::thread::spawn(move || loop {
            if notices::read(&daemon.core.store().dir).level != notices::Level::None {
                for i in daemon.core.lists.due(chrono::Local::now().naive_local()).unwrap_or_default() {
                    if daemon.core.is_done(&i.which.site, &i.which.key) {
                        continue;
                    }
                    let body = i.note.map_or_else(|| format!("You asked to be reminded · {}", i.which.key), |n| format!("{n} · {}", i.which.key));
                    say(&i.title, &body);
                    daemon.phones.send(&push::Said { title: i.title, body, machine: None, session: None });
                }
            }
            std::thread::sleep(std::time::Duration::from_secs(60));
        });
    }

    /// Let the devices of `peers` in. Where none is paired yet nothing is opened
    /// until a code is asked for.
    pub fn open_to(self: &Arc<Self>, peers: Arc<Peers>) {
        let wanted = peers.wanted();
        let road = Arc::new(road::Road::new(peers.clone()));
        if self.peers.set(peers).is_err() {
            return;
        }
        self.conversations.open_road(road);
        if !wanted {
            return;
        }
        let daemon = self.clone();
        tokio::spawn(async move {
            if let Err(e) = daemon.reach().await {
                eprintln!("warning: other machines cannot connect ({e})");
            }
        });
    }

    fn peers(&self) -> Result<&Arc<Peers>, String> {
        self.peers.get().ok_or_else(|| "this daemon takes no connections from other machines".into())
    }

    /// Bind the peer endpoint if it is not yet, and accept on it from then on.
    async fn reach(self: &Arc<Self>) -> Result<(), String> {
        let peers = self.peers()?.clone();
        let (endpoint, first) = peers.endpoint().await?;
        if !first {
            return Ok(());
        }
        eprintln!("other machines reach this one as {}", peers.id());
        let daemon = self.clone();
        tokio::spawn(async move {
            while let Some(incoming) = endpoint.accept().await {
                let (daemon, peers) = (daemon.clone(), peers.clone());
                tokio::spawn(async move {
                    // Most of what fails here is noise on an open UDP port.
                    let Ok(conn) = incoming.await else { return };
                    if let Some((id, stream)) = peers.meet(conn).await {
                        daemon.attend(stream, Some(id.to_string())).await;
                    }
                });
            }
        });
        Ok(())
    }

    /// Asked by an app of another release: stop, if that costs nothing. From a yes on
    /// no session can be started, so none is lost in between.
    fn make_way(&self) -> bool {
        self.for_app && self.close_if_idle() && {
            self.leaving.notify_one();
            true
        }
    }

    fn close_if_idle(&self) -> bool {
        if !self.conversations.close_if_idle() {
            return false;
        }
        let going = self.ear.sessions.close_if_idle();
        if !going {
            self.conversations.resume();
        }
        going
    }

    /// What it is to go on as, once it has stopped. None if it only stops.
    pub fn next(&self) -> Option<PathBuf> {
        self.next.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take()
    }

    /// Returns once it has agreed to make way.
    pub async fn asked_to_leave(&self) {
        self.leaving.notified().await;
        // So that the yes gets out before the process ends.
        tokio::time::sleep(Duration::from_millis(200)).await;
    }

    /// Serve everybody who connects. Never returns.
    pub async fn serve(self: Arc<Daemon>, listener: UnixListener) {
        loop {
            match listener.accept().await {
                Ok((stream, _)) => {
                    tokio::spawn(self.clone().attend(stream, None));
                }
                Err(e) => {
                    // Out of file descriptors, as a rule, and it passes. Without the
                    // pause the loop would spend the machine on failing.
                    eprintln!("warning: could not accept a client ({e})");
                    tokio::time::sleep(Duration::from_secs(1)).await;
                }
            }
        }
    }

    /// One client, from its greeting until it has gone. `device` is the key of the
    /// machine it is on, where that is not this one.
    async fn attend<S>(self: Arc<Daemon>, stream: S, device: Option<String>)
    where
        S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
    {
        let conn = match server::accept(stream, &Hello::core(crate::version())).await {
            Ok(conn) => conn,
            Err(why) => {
                eprintln!("warning: refused a client. {why}");
                return;
            }
        };
        let release = conn.client.version.clone();
        // The name is ours and never the client's, so that none can speak as another.
        let name = format!("client-{}", self.clients.fetch_add(1, Ordering::Relaxed) + 1);
        // Before its first request is read, so nothing happens between the state it
        // asks for and the changes it hears.
        // Another daemon asks for its sessions' sake and has nobody to tell.
        if conn.client.platform.is_none() {
            self.ear.hub.join(conn.peer());
        }
        conn.serve(Arc::new(methods::Attached { daemon: self.clone(), name: name.clone(), device, release })).await;
        self.present().remove(&name);
        self.ways.leave(&name);
        if !self.core.session_owners.release_window(&name).is_empty() {
            self.ear.hub.sessions_changed();
        }
    }

    /// Close the browsers, so that each keeps who is signed in.
    pub async fn close_browsers(&self) {
        self.browsers.stop_all().await;
    }

    /// End every session and leave what the next start needs. Takes a few seconds
    /// when a process has to be made to stop.
    pub fn stop(&self) {
        self.conversations.stop();
        self.core.pty.kill_all();
    }
}
