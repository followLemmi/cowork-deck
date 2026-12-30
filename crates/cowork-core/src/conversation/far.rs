//! Sessions on other machines that a session here started (ADR-0026), and what is
//! said between the two.
//!
//! Only this side can call the other: a machine lets in those that paired with it and
//! may not reach them in turn. So the machine of the one that started a session leads.
//! It has it started there, says what it may do, and asks for as long as it is of
//! interest how it stands and what it wrote. The other answers as soon as something
//! changed, and keeps what is written to this one until it is fetched.
//!
//! # What holds there
//!
//! A session started from here goes by the rules of its project there and by those of
//! everything above it here, whichever is stricter. The latter are sent with every
//! question, so one made stricter holds there within the next. How many are at work and
//! what they use is counted on both machines, on each against its own limits.
//!
//! # What cannot be delivered
//!
//! A message is kept in [`Book`] until the other machine has it, and has an id by which
//! one that arrives twice is known.

use super::agents;
use super::model::{Listed, Queued, Sender};
use super::spawn::Wanted;
use super::tree::{Above, Held, Origin};
use super::{failed, gone, lock, Conversation, Conversations};
use crate::model::SessionState;
use crate::store::Store;
use crate::wire::message::{Code, WireError};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock, Weak};
use std::time::{Duration, Instant};

/// How long the other machine holds a question that has no new answer.
const HOLD: Duration = Duration::from_secs(25);
/// How often it looks meanwhile.
const LOOK: Duration = Duration::from_millis(400);
/// How long it is left alone when nothing of ours is at work there: at first, and once
/// that has been so for [`LONG`]. Somebody there may set it to work again.
const REST: Duration = Duration::from_secs(60);
const LONG_REST: Duration = Duration::from_secs(600);
const LONG: Duration = Duration::from_secs(3600);
/// After it could not be reached, at first and at most.
const RETRY: (Duration, Duration) = (Duration::from_secs(3), Duration::from_secs(120));
/// How long one may be out of reach before whoever waits for it is told so.
const AWAY: Duration = Duration::from_secs(120);
/// How many messages are remembered by their ids.
const REMEMBERED: usize = 500;

/// Another machine, by its key and what it is called here.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Machine {
    pub id: String,
    pub name: String,
}

/// Why a call to another machine came to nothing.
#[derive(Debug, Clone, PartialEq)]
pub enum Missed {
    /// It never got there.
    Unreached(String),
    /// It got there and no answer came back, so it may have been done.
    Lost(String),
    /// It was answered, with a no.
    Said(WireError),
}

impl Missed {
    fn answered(&self) -> bool {
        matches!(self, Missed::Said(_))
    }
}

impl std::fmt::Display for Missed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Missed::Unreached(why) | Missed::Lost(why) => f.write_str(why),
            Missed::Said(e) => f.write_str(&e.message),
        }
    }
}

/// The way to other machines.
pub trait Road: Send + Sync {
    /// Those that may be called.
    fn machines(&self) -> Vec<Machine>;
    /// Call a method there and wait for the answer. Never from a thread that others
    /// wait for.
    fn call(&self, machine: &str, method: &str, params: Value) -> Result<Value, Missed>;
    /// Nothing more is asked of it for a while.
    fn rest(&self, machine: &str);
}

/// A session there that one here started, as it was when last heard of.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Child {
    pub session: String,
    pub machine: Machine,
    pub title: String,
    pub project: Option<String>,
    pub task: bool,
    pub started_ms: i64,
    pub origin: Origin,
    #[serde(flatten)]
    pub now: Now,
    /// It is to be stopped once that machine is reached.
    #[serde(default)]
    pub stop: bool,
}

/// How a session stands, as its machine says it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Now {
    pub state: SessionState,
    /// It or something it started is not done yet.
    pub live: bool,
    /// How many of it and what it started are at work at this moment.
    #[serde(default)]
    pub working: usize,
    /// Tokens, with those of what it started.
    pub spent: u64,
    #[serde(default)]
    pub last: Option<String>,
    #[serde(default)]
    pub branch: Option<String>,
    #[serde(default)]
    pub unread: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Letter {
    pub id: String,
    /// The machine it is for.
    #[serde(default)]
    pub machine: String,
    pub to: String,
    pub from: Sender,
    pub text: String,
}

#[derive(Default, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Book {
    children: Vec<Child>,
    /// Written here and not there yet, for either side.
    letters: Vec<Letter>,
    /// Those that arrived here last.
    got: Vec<String>,
}

/// A project there, and who may work in it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Project {
    pub id: String,
    pub name: String,
    pub agents: Vec<Agent>,
    pub usual_agent: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Agent {
    pub name: String,
    /// The runtime, by its name, when this is a profile.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runs: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
}

/// Whoever looks after one machine, and how to wake it.
#[derive(Default)]
struct Keeper {
    wake: (Mutex<bool>, Condvar),
}

impl Keeper {
    fn wake(&self) {
        *lock(&self.wake.0) = true;
        self.wake.1.notify_all();
    }

    /// Up to `long`, or until it is woken.
    fn rest(&self, long: Duration) {
        let guard = lock(&self.wake.0);
        let (mut woken, _) = self.wake.1.wait_timeout_while(guard, long, |w| !*w).unwrap_or_else(std::sync::PoisonError::into_inner);
        *woken = false;
    }
}

pub struct Far {
    path: PathBuf,
    book: Mutex<Book>,
    road: OnceLock<Arc<dyn Road>>,
    /// What each machine said of its projects, for a plan to be checked against: a plan
    /// is looked at while nothing may be waited for.
    projects: Mutex<HashMap<String, Vec<Project>>>,
    keepers: Mutex<HashMap<String, Arc<Keeper>>>,
    /// Since when a machine has not been reached.
    away: Mutex<HashMap<String, Instant>>,
    /// Counts what was sent to each session there. An answer to a question from before
    /// says nothing of what came of it.
    told: Mutex<HashMap<String, u64>>,
    /// Counts what other machines asked for here, beside how things stand. A question of
    /// theirs that is held is answered then, as it may be about more by now.
    turns: AtomicU64,
    /// Who works there for those here, by machine, as it last said.
    agents: Mutex<HashMap<String, (Machine, Vec<agents::Agent>)>>,
    /// When each was last asked about that because somebody looks.
    pub(super) looked: Mutex<HashMap<String, Instant>>,
}

/// What the other side needs to start one.
#[derive(Serialize, Deserialize)]
pub(super) struct Start {
    /// What it is to be called, so that the one that asks knows it even if the answer is
    /// lost.
    pub(super) session: String,
    pub(super) wanted: Wanted,
    pub(super) parent: String,
    pub(super) root: String,
    pub(super) depth: u32,
    pub(super) held: Held,
    pub(super) sender: Sender,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Question {
    /// Each with what those above it may do now.
    sessions: Vec<(String, Held)>,
    /// What the last answer was called.
    seen: String,
    /// The messages of the last answer, which have arrived.
    taken: Vec<String>,
}

#[derive(Default, Serialize, Deserialize)]
struct Answer {
    called: String,
    /// `None` for one that is gone.
    sessions: Vec<(String, Option<Now>)>,
    letters: Vec<Letter>,
    /// The sessions asked about and all below them, as they are at this moment.
    #[serde(default)]
    agents: Vec<agents::Agent>,
}

fn read<T: serde::de::DeserializeOwned>(value: Value) -> Result<T, WireError> {
    serde_json::from_value(value).map_err(|e| WireError::new(Code::BadParams, e.to_string()))
}

impl Far {
    pub fn open(path: PathBuf) -> Far {
        let book = std::fs::read_to_string(&path).ok().and_then(|s| serde_json::from_str(&s)
            .inspect_err(|e| eprintln!("warning: could not read {} ({e})", path.display())).ok()).unwrap_or_default();
        Far {
            path,
            book: Mutex::new(book),
            road: OnceLock::new(),
            projects: Mutex::default(),
            keepers: Mutex::default(),
            away: Mutex::default(),
            told: Mutex::default(),
            turns: AtomicU64::new(0),
            agents: Mutex::default(),
            looked: Mutex::default(),
        }
    }

    fn change<T>(&self, f: impl FnOnce(&mut Book) -> T) -> T {
        let mut book = lock(&self.book);
        let before = book.clone();
        let done = f(&mut book);
        if *book != before {
            let saved = serde_json::to_string_pretty(&*book).map_err(std::io::Error::other).and_then(|s| Store::write_atomic(&self.path, &s));
            if let Err(e) = saved {
                eprintln!("warning: could not write down the sessions on other machines ({e})");
            }
        }
        done
    }

    pub fn machines(&self) -> Vec<Machine> {
        self.road.get().map(|r| r.machines()).unwrap_or_default()
    }

    /// Whoever started these is gone from here, and with it whoever would hear of them.
    pub(super) fn leave_those_of(&self, parent: &str) -> Vec<String> {
        self.change(|b| {
            let (gone, rest): (Vec<Child>, Vec<Child>) = std::mem::take(&mut b.children).into_iter().partition(|c| c.origin.parent == parent);
            b.children = rest;
            gone.into_iter().map(|c| c.session).collect()
        })
    }

    /// By its name, or its id.
    pub fn machine(&self, name: &str) -> Result<Machine, String> {
        let all = self.machines();
        let named = |m: &&Machine| m.id == name || m.name.trim().to_lowercase() == name.trim().to_lowercase();
        let mut found = all.iter().filter(named);
        match (found.next(), found.next()) {
            (Some(m), None) => Ok(m.clone()),
            (Some(_), Some(_)) => Err(format!("More than one machine is called “{name}”.")),
            _ => Err(format!("There is no machine “{name}” that this one can reach. `list_projects` names them.")),
        }
    }

    /// Call it, and have what goes wrong name the machine.
    pub fn call(&self, machine: &Machine, method: &str, params: Value) -> Result<Value, Missed> {
        let road = self.road.get().ok_or_else(|| Missed::Unreached("This machine reaches no others.".into()))?;
        let name = &machine.name;
        road.call(&machine.id, method, params).map_err(|e| match e {
            Missed::Unreached(why) => Missed::Unreached(format!("{name} does not answer: {why}")),
            Missed::Lost(why) => Missed::Lost(format!("The connection to {name} was lost: {why}")),
            Missed::Said(e) if e.code == Code::UnknownMethod => {
                Missed::Said(failed(format!("cowork-deck on {name} is of an earlier release that cannot do this. Update it there.")))
            }
            Missed::Said(e) => Missed::Said(WireError::new(e.code, format!("{name}: {}", e.message))),
        })
    }

    fn rest(&self, machine: &Machine) {
        if let Some(road) = self.road.get() {
            road.rest(&machine.id);
        }
    }

    /// The projects of a machine, asked for now and kept for a plan.
    pub fn ask_projects(&self, machine: &Machine) -> Result<Vec<Project>, String> {
        let said = self.call(machine, "far_projects", json!({})).map_err(|e| e.to_string())?;
        let all: Vec<Project> = serde_json::from_value(said).map_err(|e| e.to_string())?;
        lock(&self.projects).insert(machine.id.clone(), all.clone());
        if !lock(&self.keepers).contains_key(&machine.id) {
            self.rest(machine);
        }
        Ok(all)
    }

    pub fn projects(&self, machine: &Machine) -> Option<Vec<Project>> {
        lock(&self.projects).get(&machine.id).cloned()
    }

    pub fn children(&self) -> Vec<Child> {
        lock(&self.book).children.clone()
    }

    pub fn child(&self, session: &str) -> Option<Child> {
        lock(&self.book).children.iter().find(|c| c.session == session).cloned()
    }

    /// The messages that wait for another machine, by their ids.
    pub fn waiting(&self) -> Vec<String> {
        lock(&self.book).letters.iter().map(|l| l.id.clone()).collect()
    }

    pub fn is_away(&self, machine: &str) -> bool {
        lock(&self.away).contains_key(machine)
    }

    pub(super) fn heard_agents(&self) -> Vec<(Machine, Vec<agents::Agent>)> {
        lock(&self.agents).values().cloned().collect()
    }

    /// The machine of a session there, be it one started here or one below that.
    pub(super) fn machine_of(&self, session: &str) -> Option<Machine> {
        let below = || self.heard_agents().into_iter().find(|(_, all)| all.iter().any(|a| a.session == session)).map(|(m, _)| m);
        self.child(session).map(|c| c.machine).or_else(below)
    }

    /// Whether there is more to come of it, that is worth waiting for.
    pub fn at_work(&self, session: &str) -> bool {
        let book = lock(&self.book);
        let Some(c) = book.children.iter().find(|c| c.session == session) else { return false };
        let lost = lock(&self.away).get(&c.machine.id).is_some_and(|since| since.elapsed() > AWAY);
        !lost && (c.now.live || book.letters.iter().any(|l| l.to == session))
    }

    /// Remember that a message arrived. False if it had before.
    fn arrives(&self, id: &str) -> bool {
        self.change(|b| {
            if b.got.iter().any(|g| g == id) {
                return false;
            }
            b.got.push(id.into());
            let over = b.got.len().saturating_sub(REMEMBERED);
            b.got.drain(..over);
            true
        })
    }

    /// Keep one for another machine until that has it.
    pub(super) fn post(&self, letter: Letter) {
        self.change(|b| b.letters.push(letter));
    }

    fn drop_letter(&self, id: &str) {
        self.change(|b| b.letters.retain(|l| l.id != id));
    }

    /// Have whatever another machine waits for answered as it stands.
    pub(super) fn nudge(&self) {
        self.turns.fetch_add(1, Ordering::SeqCst);
    }

    fn told(&self, session: &str) -> u64 {
        lock(&self.told).get(session).copied().unwrap_or(0)
    }

    pub(super) fn wake(&self, machine: &str) {
        if let Some(k) = lock(&self.keepers).get(machine) {
            k.wake();
        }
    }

    /// Hand a message over. `Ok` with when it arrives, once the machine has it.
    fn hand_over(&self, machine: &Machine, letter: &Letter) -> Result<String, Missed> {
        let said = self.call(machine, "far_message", json!({ "letter": letter }))?;
        // It works on it from now on, whatever was heard of it before.
        *lock(&self.told).entry(letter.to.clone()).or_default() += 1;
        self.change(|b| b.children.iter_mut().filter(|c| c.session == letter.to).for_each(|c| (c.now.live, c.now.last) = (true, None)));
        Ok(said.as_str().unwrap_or("now").to_string())
    }
}

impl Conversations {
    /// The machines sessions here may reach, and the way to them.
    pub fn far(&self) -> &Far {
        &self.shared.far
    }

    /// Let sessions here reach those of other machines, and go on with the ones there
    /// are.
    pub fn open_road(self: &Arc<Self>, road: Arc<dyn Road>) {
        let far = &self.shared.far;
        if far.road.set(road).is_err() {
            return;
        }
        let mut machines: Vec<Machine> = Vec::new();
        for c in far.children() {
            if !machines.iter().any(|m| m.id == c.machine.id) {
                machines.push(c.machine);
            }
        }
        machines.into_iter().for_each(|m| self.keep(m));
    }

    pub fn far_child(&self, session: &str) -> Option<Child> {
        self.shared.far.child(session)
    }

    /// The sessions on other machines that were started here, for a window.
    pub fn list_far(&self) -> Value {
        let far = &self.shared.far;
        let all: Vec<Value> = far.children().into_iter().map(|c| {
            let away = far.is_away(&c.machine.id);
            json!({
                "session": c.session, "machine": c.machine, "title": c.title, "project": c.project, "task": c.task, "startedMs": c.started_ms,
                "state": c.now.state, "parent": c.origin.parent, "spent": c.now.spent, "unread": c.now.unread, "working": c.now.working, "away": away,
            })
        }).collect();
        json!({ "sessions": all, "waiting": far.waiting() })
    }

    /// One was started there.
    pub(super) fn has_child(self: &Arc<Self>, child: Child) {
        let machine = child.machine.clone();
        self.shared.trees.note(&child.session, &child.origin, 0, true);
        self.shared.far.change(|b| b.children.push(child));
        (self.shared.listed)();
        self.keep(machine.clone());
        // Whoever looks after that machine may be waiting for news of the others.
        self.look_at(&machine);
    }

    /// Write to a session on another machine: at once if that can be, or else as soon as
    /// it is. When it arrives, for the one that wrote it.
    pub(super) fn write_far(self: &Arc<Self>, machine: &Machine, letter: Letter) -> Result<String, String> {
        let far = &self.shared.far;
        match far.hand_over(machine, &letter) {
            Ok(arrives) => {
                far.wake(&machine.id);
                (self.shared.listed)();
                Ok(arrives)
            }
            // It has answered, and will not have it later either.
            Err(e) if e.answered() => Err(e.to_string()),
            Err(_) => {
                far.post(letter);
                (self.shared.listed)();
                self.keep(machine.clone());
                Ok(format!("when {} is reached again: it does not answer now", machine.name))
            }
        }
    }

    /// Have one stopped there. Never waits for it.
    pub(super) fn stop_far(self: &Arc<Self>, session: &str) -> bool {
        let machine = self.shared.far.change(|b| b.children.iter_mut().find(|c| c.session == session).map(|c| {
            c.stop = true;
            c.machine.clone()
        }));
        let Some(machine) = machine else { return false };
        self.keep(machine.clone());
        let (all, session) = (self.clone(), session.to_string());
        std::thread::spawn(move || {
            if all.stop_there(&machine, &session).is_err() {
                all.shared.far.wake(&machine.id);
            }
        });
        true
    }

    fn stop_there(&self, machine: &Machine, session: &str) -> Result<(), Missed> {
        let far = &self.shared.far;
        match far.call(machine, "far_stop", json!({ "session": session })) {
            Err(e) if !e.answered() => return Err(e),
            // It is gone, or cannot be stopped a second time either.
            Err(e) => eprintln!("warning: a session on {} was not stopped ({e})", machine.name),
            Ok(_) => {}
        }
        far.change(|b| b.children.iter_mut().filter(|c| c.session == session).for_each(|c| c.stop = false));
        Ok(())
    }

    /// Have what a machine says of its sessions asked for now.
    pub(super) fn look_at(self: &Arc<Self>, machine: &Machine) {
        let (all, machine) = (self.clone(), machine.clone());
        std::thread::spawn(move || {
            let _ = all.shared.far.call(&machine, "far_ask", json!({ "now": true }));
            all.shared.far.wake(&machine.id);
        });
    }

    /// Look after what was started on a machine for as long as there is any of it.
    fn keep(self: &Arc<Self>, machine: Machine) {
        let far = &self.shared.far;
        if far.road.get().is_none() {
            return;
        }
        let keeper = {
            let mut keepers = lock(&far.keepers);
            if keepers.contains_key(&machine.id) {
                return;
            }
            keepers.entry(machine.id.clone()).or_default().clone()
        };
        let (all, id) = (Arc::downgrade(self), machine.id.clone());
        let kept = std::thread::Builder::new().name("another machine".into()).spawn(move || look_after(all, machine, &keeper));
        if let Err(e) = kept {
            eprintln!("warning: the sessions on another machine are not looked after ({e})");
            lock(&far.keepers).remove(&id);
        }
    }

    /// One round with a machine: what waits is sent, and how things stand there is asked.
    /// Whether anything of ours is at work there.
    fn round(self: &Arc<Self>, machine: &Machine, last: &mut Question) -> Result<bool, Missed> {
        let far = &self.shared.far;
        let (children, letters) = {
            let book = lock(&far.book);
            let of = |id: &str| id == machine.id;
            (book.children.iter().filter(|c| of(&c.machine.id)).cloned().collect::<Vec<_>>(), book.letters.iter().filter(|l| of(&l.machine)).cloned().collect::<Vec<_>>())
        };
        // Those for a session that is no longer looked after are fetched from here.
        for letter in letters.iter().filter(|l| children.iter().any(|c| c.session == l.to)) {
            // One it will not have is no reason to keep the others back.
            match far.hand_over(machine, letter) {
                Err(e) if !e.answered() => return Err(e),
                Err(e) => eprintln!("warning: a message to {} on {} was not taken ({e})", letter.to, machine.name),
                Ok(_) => {}
            }
            far.drop_letter(&letter.id);
        }
        for c in children.iter().filter(|c| c.stop) {
            self.stop_there(machine, &c.session)?;
        }
        let told: HashMap<String, u64> = children.iter().map(|c| (c.session.clone(), far.told(&c.session))).collect();
        last.sessions = children.iter().map(|c| (c.session.clone(), self.shared.held(&c.origin.above))).collect();
        let said: Answer = serde_json::from_value(far.call(machine, "far_ask", json!(last))?).map_err(|e| Missed::Said(failed(e.to_string())))?;
        lock(&far.agents).insert(machine.id.clone(), (machine.clone(), said.agents));
        let mut whole = true;
        for (session, now) in said.sessions {
            if told.get(&session).copied() != Some(far.told(&session)) {
                whole = false;
                continue;
            }
            self.hear_of(&session, now);
        }
        last.seen = if whole { said.called } else { String::new() };
        last.taken = said.letters.iter().map(|l| l.id.clone()).collect();
        for letter in said.letters {
            // It may only write to what started it, or to what is around that.
            if children.iter().any(|c| c.session == letter.from.session) {
                let from = Sender { machine: Some(machine.clone()), ..letter.from };
                if let Err(e) = self.take_in(Letter { from, ..letter }) {
                    eprintln!("warning: a message from {} was not taken ({})", machine.name, e.message);
                }
            }
        }
        Ok(far.children().iter().any(|c| c.machine.id == machine.id && c.now.live) || !last.taken.is_empty())
    }

    fn hear_of(&self, session: &str, now: Option<Now>) {
        let far = &self.shared.far;
        let Some(before) = far.child(session) else { return };
        let Some(now) = now else {
            far.change(|b| b.children.retain(|c| c.session != session));
            self.shared.trees.forget(session);
            return (self.shared.listed)();
        };
        self.shared.trees.note(session, &before.origin, now.spent, now.live);
        if before.now == now {
            return;
        }
        let state = now.state;
        far.change(|b| b.children.iter_mut().filter(|c| c.session == session).for_each(|c| c.now = now.clone()));
        if before.now.state != state {
            self.shared.core.events.session_state(crate::events::StatePayload { session: session.into(), state });
        }
        (self.shared.listed)();
    }

    /// A message from another machine, for a session here.
    fn take_in(&self, letter: Letter) -> Result<&'static str, WireError> {
        let to = self.get(&letter.to)?;
        if !self.shared.far.arrives(&letter.id) {
            return Ok("already");
        }
        let (root, title) = {
            let st = lock(&to.state);
            (st.root().to_string(), st.meta.title.clone())
        };
        self.shared.trees.tell(agents::said(&root, &letter.id, (&letter.from.session, &letter.from.title), (&letter.to, &title), &letter.text));
        Ok(to.receive(Queued { id: letter.id, text: letter.text, files: Vec::new(), from: Some(letter.from) })?.1)
    }

    /// What another machine asks here, `from` which this is reached.
    pub fn answer_far(self: &Arc<Self>, from: Machine, method: &str, params: Value) -> Result<Value, WireError> {
        // Whatever it asks for is only given of the sessions it started.
        let its = |session: &str| {
            let c = self.get(session)?;
            let its = lock(&c.state).meta.origin.as_ref().is_some_and(|o| o.machine.as_ref().is_some_and(|m| m.id == from.id));
            if its { Ok(c) } else { Err(gone()) }
        };
        match method {
            "far_projects" => self.shared.offered().map(|all| json!(all)).map_err(failed),
            "far_start" => {
                let Start { session, wanted, parent, root, depth, held, mut sender } = read(params)?;
                if ulid::Ulid::from_string(&session).is_err() {
                    return Err(WireError::new(Code::BadParams, "this is no name for a session"));
                }
                sender.machine = Some(from.clone());
                let above = Above { held: Some(held), ..Above::default() };
                let origin = Origin { parent, root, depth, above: vec![above], machine: Some(from) };
                self.start_from_far(session, wanted, origin, sender).map(|session| json!(session))
            }
            "far_message" => {
                let letter: Letter = read(params["letter"].clone())?;
                its(&letter.to)?;
                let from = Sender { machine: Some(from), ..letter.from };
                let arrives = self.take_in(Letter { from, ..letter })?;
                self.shared.far.nudge();
                Ok(json!(arrives))
            }
            "far_stop" => {
                let session = params["session"].as_str().unwrap_or_default();
                its(session)?;
                self.stop_with(session, true).map(|()| Value::Null)
            }
            "far_ask" if params["now"] == true => {
                self.shared.far.nudge();
                Ok(Value::Null)
            }
            "far_ask" => {
                let asked: Question = read(params)?;
                self.shared.far.change(|b| b.letters.retain(|l| !(l.machine == from.id && asked.taken.contains(&l.id))));
                if !asked.taken.is_empty() {
                    (self.shared.listed)();
                }
                for (session, held) in &asked.sessions {
                    if its(session).is_ok() {
                        let below = self.shared.trees.below(session);
                        std::iter::once(session).chain(&below).filter_map(|s| self.get(s).ok()).for_each(|c| c.hold_to(held));
                    }
                }
                let (since, turns) = (Instant::now(), self.shared.far.turns.load(Ordering::SeqCst));
                let look = || asked.sessions.iter().map(|(s, _)| its(s).ok().map(|c| self.stands(&c))).collect::<Vec<_>>();
                let ends = |now: &[Option<Now>]| asked.sessions.iter().zip(now).map(|((s, _), now)| {
                    (s.clone(), now.clone().map(|now| self.with_its_end(s, now)))
                }).collect::<Vec<_>>();
                // Those below them count by how they stand. What each is at is told as it is
                // when there is something else to tell.
                let kin = || {
                    let below = asked.sessions.iter().filter(|(s, _)| its(s).is_ok()).flat_map(|(s, _)| std::iter::once(s.clone()).chain(self.shared.trees.below(s)));
                    below.collect::<Vec<_>>()
                };
                let stand = || kin().iter().filter_map(|s| self.get(s).ok()).map(|c| (c.session(), lock(&c.state).shown())).collect::<Vec<_>>();
                let mut seen = look();
                let mut sessions = ends(&seen);
                loop {
                    let letters: Vec<_> = lock(&self.shared.far.book).letters.iter().filter(|l| l.machine == from.id).cloned().collect();
                    let called = name_of(&json!([sessions, stand()]).to_string());
                    let live = seen.iter().flatten().any(|n| n.live);
                    let turned = self.shared.far.turns.load(Ordering::SeqCst) != turns;
                    let stopping = self.shared.open_for_work().is_err();
                    if called != asked.seen || !letters.is_empty() || !live || turned || stopping || since.elapsed() > HOLD {
                        return Ok(json!(Answer { called, sessions, letters, agents: self.agents_of(&kin()) }));
                    }
                    std::thread::sleep(LOOK);
                    let now = look();
                    if now != seen {
                        (seen, sessions) = (now.clone(), ends(&now));
                    }
                }
            }
            _ => Err(WireError::new(Code::UnknownMethod, format!("there is no method `{method}`"))),
        }
    }

    /// How one stands, with what it started.
    fn stands(&self, c: &Conversation) -> Now {
        let below: Vec<_> = self.shared.trees.below(&c.session()).iter().filter_map(|s| self.get(s).ok()).collect();
        let Listed { state, spent, unread, .. } = lock(&c.state).listed();
        Now {
            state,
            working: usize::from(state == SessionState::Working) + below.iter().filter(|b| lock(&b.state).shown() == SessionState::Working).count(),
            live: c.at_work() || below.iter().any(|b| b.at_work()),
            spent: spent + below.iter().map(|b| lock(&b.state).meta.spent).sum::<u64>(),
            last: None,
            branch: None,
            unread,
        }
    }

    /// And, once it is done, what came of it. That takes a while to find.
    fn with_its_end(&self, session: &str, now: Now) -> Now {
        match self.get(session) {
            Ok(c) if !now.live => {
                let said = c.outcome();
                let word = |key: &str| said[key].as_str().map(str::to_string);
                Now { last: word("last_message"), branch: word("branch"), ..now }
            }
            _ => now,
        }
    }
}

/// A short name for what an answer says.
fn name_of(text: &str) -> String {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut h = DefaultHasher::new();
    text.hash(&mut h);
    format!("{:x}", h.finish())
}

fn look_after(all: Weak<Conversations>, machine: Machine, keeper: &Keeper) {
    let (mut last, mut retry, mut quiet) = (Question::default(), RETRY.0, Instant::now());
    loop {
        let rest = {
            let Some(all) = all.upgrade() else { return };
            let far = &all.shared.far;
            {
                // Under the lock that `keep` takes, so that one added now is seen here or
                // starts another.
                let mut keepers = lock(&far.keepers);
                let book = lock(&far.book);
                let any = book.children.iter().any(|c| c.machine.id == machine.id);
                if !any {
                    far.rest(&machine);
                    lock(&far.agents).remove(&machine.id);
                    keepers.remove(&machine.id);
                    return;
                }
            }
            match all.round(&machine, &mut last) {
                Ok(live) => {
                    retry = RETRY.0;
                    if lock(&far.away).remove(&machine.id).is_some() {
                        (all.shared.listed)();
                    }
                    if live {
                        quiet = Instant::now();
                    }
                    match (live, quiet.elapsed() < LONG) {
                        (true, _) => Duration::ZERO,
                        (_, true) => REST,
                        _ => LONG_REST,
                    }
                }
                Err(why) => {
                    if !far.is_away(&machine.id) {
                        eprintln!("warning: the sessions started on {} cannot be looked at ({why})", machine.name);
                        lock(&far.away).insert(machine.id.clone(), Instant::now());
                        (all.shared.listed)();
                    }
                    // What it had of ours may have changed without being told.
                    last = Question { taken: std::mem::take(&mut last.taken), ..Question::default() };
                    let now = retry;
                    retry = (retry * 2).min(if quiet.elapsed() < LONG { RETRY.1 } else { LONG_REST });
                    now
                }
            }
        };
        if !rest.is_zero() {
            if let Some(all) = all.upgrade() {
                all.shared.far.rest(&machine);
            }
            keeper.rest(rest);
        }
    }
}
