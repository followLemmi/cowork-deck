//! Conversations with an agent, run by the daemon and drawn by its clients
//! (ADR-0020).
//!
//! The daemon talks to the agent's process, keeps what was said as [`model::Item`]s,
//! on disk too, and a client is sent those. It never sees what the process printed,
//! so a client that attaches late has the same conversation as one that was there.
//!
//! # A client's side
//!
//! It calls [`Conversation::read`] with how far it has got, and is answered as soon
//! as there is more. Nothing is pushed at it, so one that is slow falls behind by
//! nothing: it gets the last state of what changed and not every change. After
//! connecting anew it starts from 0, since the count is not kept over a restart.
//!
//! # The process
//!
//! There is one while it is needed and for a while after. It can go at any time, by
//! itself or with the daemon, and the next message starts another that resumes.
//! Every process has a number, and what comes from one that is not the current one
//! is not listened to.
//!
//! # Locks
//!
//! Everything about a conversation is behind one lock. Nothing is waited for while
//! it is held, and [`Conversation::with`] sees to it that whatever was changed is
//! saved and said.

pub mod agents;
mod browse;
mod budget;
mod commands;
mod models;
mod chat;
mod claude;
mod codex;
mod containers;
mod disk;
mod door;
pub mod far;
mod files;
pub mod given;
mod acting;
pub mod heavy;
mod instructions;
mod notes;
mod older;
mod log;
pub mod machine;
pub mod model;
mod pool;
mod reviews;
mod runs;
mod process;
mod stages;
pub mod talks;
pub mod running;
mod runtime;
mod spawn;
mod task;
pub(crate) mod tasks;
mod tracker;
mod trust;
pub mod tree;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod spawn_tests;
#[cfg(test)]
mod pool_tests;
#[cfg(test)]
mod far_tests;
#[cfg(test)]
mod tracker_tests;

use crate::core::Core;
use crate::events::StatePayload;
use crate::model::SessionState;
use crate::wire::message::{Code, WireError};
use base64::{prelude::BASE64_STANDARD as BASE64, Engine};
use crate::browser::May;
use chat::Verdict;
use runtime::{Heard, Link, Of, Runtime, Said, Spent};
use crate::work::Tasks;
use disk::{Disk, Meta, Work};
use log::Log;
use model::{About, Activity, Ask, Body, Item, Listed, Mode, Attached, Queued, Reply, Sender, Words};
use process::{Child, Message};
use serde::Serialize;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, Weak};
use std::time::{Duration, Instant};
use tokio::sync::watch;

/// How long a client's question for more waits for an answer.
const PATIENCE: Duration = Duration::from_secs(25);
/// How long changes are gathered before they are sent. Text comes in many small
/// pieces, and twenty answers a second look the same as two hundred.
const GATHER: Duration = Duration::from_millis(50);
/// How long an agent may take to stop before its process is ended.
const STOPPING: Duration = Duration::from_secs(5);
/// How long a process is kept with nothing to do. Each takes a few hundred megabytes,
/// and starting another takes a second or two.
const UNUSED: Duration = Duration::from_secs(10 * 60);

/// And how long with a command of its in the background, which it is to go on after.
const WAITED_FOR: Duration = Duration::from_secs(6 * 60 * 60);

/// How long after its last subagent the agent may take to go on by itself.
const GOING_ON: Duration = Duration::from_secs(5);

const TITLE: usize = 120;


fn failed(why: impl Into<String>) -> WireError {
    WireError::new(Code::Failed, why)
}

fn gone() -> WireError {
    WireError::from(crate::ownership::NO_SESSION.to_string())
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What all conversations share.
struct Shared {
    core: Arc<Core>,
    /// What agents can run in, and first what they do unless a profile says otherwise.
    runtimes: Vec<Arc<dyn Runtime>>,
    disk: Disk,
    tasks: Tasks,
    pools: crate::work::pool::Pools,
    /// Which session with a pool changed a project's folder last.
    folders: Mutex<HashMap<String, String>>,
    budget: budget::Budget,
    /// What can be written after a slash.
    commands: commands::Commands,
    models: Arc<models::Models>,
    /// How large the working copies are, as last measured.
    sizes: running::Sizes,
    /// Which model does what in a session with a pool.
    roles: crate::work::roles::Roles,
    /// Held while it is decided which tasks of the pools begin.
    advancing: Mutex<()>,
    /// The same for deleting the working copies of tasks that are over.
    tidying: Mutex<()>,
    /// Held while issues are moved for their tasks.
    moving: Mutex<()>,
    /// Tests, builds and containers, one at a time on this machine.
    heavy: heavy::Queue,
    /// What the agents may take of this machine, and who is at work.
    limits: machine::Settings,
    places: machine::Places,
    /// The sessions that sessions started.
    trees: tree::Trees,
    /// And those they started on other machines.
    far: far::Far,
    /// Whoever holds all of them, for an agent that starts or looks for others.
    all: OnceLock<Weak<Conversations>>,
    recipes: crate::work::recipe::Recipes,
    actions: Arc<crate::work::actions::Actions>,
    secrets: Arc<crate::work::secrets::Secrets>,
    rules: crate::work::rules::AllRules,
    profiles: crate::work::profiles::Profiles,
    /// Of the projects, for the agents that may use them.
    browsers: Arc<crate::browser::Browsers>,
    /// Conversations of the person's other machines.
    copies: talks::Copies,
    /// Told when one was started or removed.
    listed: Box<dyn Fn() + Send + Sync>,
    /// No new work is taken. Set and read under the lock on `Conversations::all`
    /// or after it, and by whoever is about to start a process.
    closed: AtomicBool,
    /// What to run in place of a runtime.
    #[cfg(test)]
    program: Option<String>,
}

pub struct Conversations {
    shared: Arc<Shared>,
    all: Mutex<HashMap<String, Arc<Conversation>>>,
}

/// A conversation that is to begin.
#[derive(Default)]
struct Beginning {
    /// It is a session with a pool. See [`pool`].
    pool: bool,
    title: String,
    workspace_id: Option<String>,
    cwd: String,
    work: Option<Work>,
    /// Said to the person before everything else.
    note: Option<String>,
    words: Words,
    /// What the agent is told beside `words`, and before it.
    told: String,
    /// The session that starts it, if one does, and as its words are marked.
    origin: Option<(tree::Origin, Sender)>,
    /// What it is to be called, when somebody knows it by that already.
    session: Option<String>,
    /// What it runs in, and with which profile, when that is not its workspace's to say.
    runs: Option<(Arc<dyn Runtime>, Option<String>)>,
    /// It reviews a task's changes. See [`reviews`].
    review: bool,
    /// The automation it is a run of. See [`runs`].
    automation: Option<String>,
    /// What it does for a session with a pool.
    role: Option<crate::work::roles::Role>,
    /// The model a person chose for it. See [`Meta::chosen`].
    chosen: Option<String>,
    /// What was said on another machine, which it goes on from. See [`talks`].
    after: Option<(Vec<Item>, talks::From)>,
}

pub struct Conversation {
    shared: Arc<Shared>,
    /// By [`Meta::runtime`].
    runtime: Arc<dyn Runtime>,
    state: Mutex<State>,
    /// The log's count, for those who wait for it to move.
    rev: watch::Sender<u64>,
}

struct State {
    meta: Meta,
    /// Read from disk when it is first needed.
    log: Option<Log>,
    /// The talk with `child`, once that has been started.
    link: Option<Box<dyn Link>>,
    /// The main agent is working on something. Subagents may be without it.
    turn: bool,
    /// And since when.
    since: Option<Instant>,
    /// The message that is to be answered, by the name it was sent under.
    owed: Option<String>,
    /// When the last subagent was done and the agent not at anything. It is about to
    /// go on by itself, and is not done for that moment.
    going_on: Option<Instant>,
    asks: Vec<Ask>,
    activity: Option<Activity>,
    /// Its model was chosen while its process was starting, which was started with the
    /// one before.
    rechosen: bool,
    /// What had been chosen before that, for when there is no such model.
    chosen_before: Option<String>,
    /// What it is to be told once it has a place on the machine.
    waiting: Option<Message>,
    child: Option<Child>,
    /// How many processes there have been.
    children: u64,
    /// When it was told to stop, if it has not yet.
    stopping: Option<Instant>,
    /// How many calls of its agent wait for sessions it started. Its place on the
    /// machine is theirs meanwhile.
    waits: u32,
    /// Plans of sessions a person approved, that were not started yet.
    approved: Vec<Vec<spawn::Wanted>>,
    /// Its project's issues are on GitHub or in files, where nobody but the project reads them.
    issues_are_its_own: bool,
    /// Changes to the tracker a person allowed, that were not made yet.
    agreed: Vec<tracker::Change>,
    /// The issues its agent has read, by their ids: what each is called.
    issues: HashMap<String, String>,
    /// Since when there has been nothing to do.
    idle: Instant,
    /// What is allowed for the conversation that our own hook would ask about, as
    /// [`permit`] names it.
    allowed: HashSet<String>,
    removed: bool,
    /// It works on a task, or for a session with a pool, and has stopped since anybody looked: another agent's work
    /// may be brought into the task's branch now.
    rested: bool,
    /// What it uses from here on would cost money, or it gets nothing: until then.
    limited: Option<i64>,
    /// As last told to clients and to the disk.
    said: Option<Head>,
    saved: Option<Meta>,
}

/// Everything about a conversation that is not an item.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Head {
    #[serde(flatten)]
    listed: Listed,
    /// What is written now would wait for the agent.
    busy: bool,
    activity: Option<Activity>,
    /// The command in the background it waits for.
    #[serde(skip_serializing_if = "Option::is_none")]
    waits_for: Option<String>,
    stopping: bool,
    asks: Vec<Ask>,
    queue: Vec<Queued>,
    held: bool,
    /// What the agent runs in, for a person to read, and how far it goes unasked.
    runtime: &'static str,
    mode: Mode,
    /// The model it was given, by the name a person chooses it by: an empty one is
    /// whatever its runtime is set to. `None` where there is no choosing.
    led_by: Option<String>,
    /// And as its runtime last named it.
    model: Option<String>,
}

/// The agent profiles, which workspace uses which, and the runtimes to make one for.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Profiles {
    profiles: Vec<crate::work::profiles::Profile>,
    defaults: std::collections::BTreeMap<String, String>,
    runtimes: Vec<Offered>,
}

/// A runtime a profile may name, and the variable it reads its key from.
#[derive(Debug, Serialize)]
pub struct Offered {
    id: &'static str,
    name: &'static str,
    key: &'static str,
    /// Set in a profile, these take it to an account other than its own login's.
    elsewhere: &'static [&'static str],
}

/// What [`Conversation::read`] answers.
#[derive(Debug, Serialize)]
pub struct Update {
    #[serde(flatten)]
    head: Head,
    items: Vec<Item>,
    /// Where to go on from.
    rev: u64,
    /// There is more already.
    more: bool,
}

impl Conversations {
    /// The ones on disk, and none of them running.
    pub fn open(core: Arc<Core>, browsers: Arc<crate::browser::Browsers>, listed: impl Fn() + Send + Sync + 'static) -> Arc<Conversations> {
        let dir = core.store().dir.clone();
        let all = Conversations::over(Shared {
            core,
            runtimes: runtime::all(),
            disk: Disk::open(dir.join("conversations")),
            tasks: Tasks::open(dir.join("work")),
            pools: crate::work::pool::Pools::open(dir.join("pools")),
            folders: Mutex::default(),
            advancing: Mutex::new(()),
            tidying: Mutex::new(()),
            moving: Mutex::new(()),
            heavy: heavy::Queue::default(),
            limits: machine::Settings::open(dir.join("limits.json")),
            roles: crate::work::roles::Roles::open(dir.join("roles.json")),
            budget: budget::Budget::open(dir.join("budget.json")),
            commands: commands::Commands::open(dir.join("commands.json")),
            models: Arc::new(models::Models::open(dir.join("models.json"))),
            sizes: running::Sizes::default(),
            places: machine::Places::default(),
            trees: tree::Trees::open(dir.join("trees.json")),
            far: far::Far::open(dir.join("far.json")),
            all: OnceLock::new(),
            recipes: crate::work::recipe::Recipes::open(dir.join("recipes")),
            actions: Arc::new(crate::work::actions::Actions::open(dir.join("actions"))),
            secrets: Arc::new(crate::work::secrets::Secrets::open(&dir, crate::core::keychain())),
            rules: crate::work::rules::AllRules::open(dir.join("rules")),
            profiles: crate::work::profiles::Profiles::open(crate::work::profiles::path(&dir)),
            browsers,
            copies: talks::Copies::default(),
            listed: Box::new(listed),
            closed: AtomicBool::new(false),
            #[cfg(test)]
            program: None,
        });
        all.watch_in_background();
        let limits = all.shared.limits.get();
        std::thread::spawn(move || {
            if let Err(why) = machine::hold(&limits) {
                eprintln!("warning: the agents' memory is not held to a share of this machine's ({why})");
            }
        });
        all
    }

    /// Look at the tasks' pull requests every minute while the daemon is up.
    fn watch_in_background(self: &Arc<Self>) {
        const EVERY: std::time::Duration = std::time::Duration::from_secs(60);
        let all = Arc::downgrade(self);
        let problems = Mutex::new(std::collections::HashMap::<String, Option<String>>::new());
        let watching = std::thread::Builder::new().name("pull requests".into()).spawn(move || loop {
            std::thread::sleep(EVERY);
            let Some(all) = all.upgrade() else { return };
            if all.shared.closed.load(Ordering::SeqCst) {
                return;
            }
            let core = all.shared.core.clone();
            all.watch_pulls(&|task, branch| {
                let found = core.branch_pulls(&task.workspace_id, branch);
                // Once for each new reason, not every minute.
                let said = lock(&problems).insert(task.id.clone(), found.as_ref().err().cloned());
                if let (Err(why), true) = (&found, said.flatten().as_ref() != found.as_ref().err()) {
                    eprintln!("warning: the pull request of task {} could not be looked at ({why})", task.id);
                }
                found
            });
        });
        if let Err(e) = watching {
            eprintln!("warning: pull requests are not watched ({e})");
        }
    }

    fn over(shared: Shared) -> Arc<Conversations> {
        let shared = Arc::new(shared);
        let all = shared.disk.all().into_iter().filter_map(|meta| {
            let Some(runtime) = shared.runtime(&meta.runtime) else {
                // Left where it is: it may be of a later release.
                eprintln!("warning: nothing here runs {}, which the conversation {} is with", meta.runtime, meta.session);
                return None;
            };
            let c = Conversation::new(&shared, meta, runtime);
            c.with(|st| {
                if matches!(st.meta.state, SessionState::Working | SessionState::WaitingInput) {
                    st.meta.state = SessionState::Idle;
                    st.meta.held = !st.meta.queue.is_empty();
                    c.log(st).push(None, Body::Note { text: "This was cut off when cowork-deck stopped.".into() });
                }
            });
            Some((c.session(), c))
        }).collect();
        let this = Arc::new(Conversations { shared, all: Mutex::new(all) });
        let weak = Arc::downgrade(&this);
        let _ = this.shared.all.set(weak.clone());
        // Each writes its line in the ledger, the ones nobody looks at as well.
        this.look_again();
        for c in this.shared.far.children() {
            this.shared.trees.note(&c.session, &c.origin, c.now.spent, c.now.live);
        }
        std::thread::spawn(move || tend(weak));
        this
    }

    /// The tests, builds and containers that run on this machine, and those that wait.
    pub fn heavy(&self) -> Vec<heavy::Line> {
        self.shared.heavy.list()
    }

    /// What the agents may take of this machine, and what they take now.
    pub fn machine(&self) -> machine::Machine {
        let limits = self.shared.limits.get();
        let memory = machine::memory();
        machine::Machine {
            at_work: self.shared.places.counted(),
            strained: machine::strained(),
            hold: self.shared.budget.hold(chrono::Utc::now().timestamp_millis()),
            ceiling: machine::ceiling(),
            memory_total: memory.map(|m| m.0),
            memory_left: memory.map(|m| m.1),
            limits,
        }
    }

    pub fn roles(&self) -> crate::work::roles::Table {
        self.shared.roles.get()
    }

    /// The model a session begun there would be led by, as [`Head::led_by`] has it.
    pub fn leader(&self, workspace_id: Option<&str>) -> Result<Option<String>, WireError> {
        let runtime = self.shared.runtime_for(workspace_id)?;
        Ok(self.shared.led_by(workspace_id, runtime.id(), None, Some(crate::work::roles::Role::Lead), None))
    }

    /// Say which model does what. It holds for whatever is started from here on.
    pub fn save_roles(&self, table: crate::work::roles::Table) -> Result<crate::work::roles::Table, WireError> {
        self.shared.roles.save(table).map_err(failed)
    }

    /// Change the machine's limits. Those at work keep their places; the memory share
    /// holds from now on.
    pub fn save_limits(&self, limits: machine::Limits) -> Result<machine::Machine, WireError> {
        let limits = self.shared.limits.save(limits).map_err(failed)?;
        machine::hold(&limits).map_err(|why| failed(format!("saved, but the agents' share of memory is not held to it ({why})")))?;
        (self.shared.listed)();
        Ok(self.machine())
    }

    pub fn profiles(&self) -> Profiles {
        let book = self.shared.profiles.book();
        Profiles {
            profiles: book.profiles,
            defaults: book.defaults,
            runtimes: self.shared.runtimes.iter().map(|r| Offered { id: r.id(), name: r.name(), key: r.key(), elsewhere: r.elsewhere() }).collect(),
        }
    }

    pub fn save_profile(&self, profile: crate::work::profiles::Profile) -> Result<crate::work::profiles::Profile, WireError> {
        let ids: Vec<&str> = self.shared.runtimes.iter().map(|r| r.id()).collect();
        let saved = self.shared.profiles.save(profile, &ids).map_err(failed)?;
        self.look_again();
        Ok(saved)
    }

    pub fn remove_profile(&self, id: &str) -> Result<Profiles, WireError> {
        self.shared.profiles.remove(id).map_err(failed)?;
        self.look_again();
        Ok(self.profiles())
    }

    /// `None` for the runtime's own settings.
    pub fn choose_profile(&self, workspace_id: &str, id: Option<&str>) -> Result<Profiles, WireError> {
        self.shared.profiles.set_default(workspace_id, id).map_err(failed)?;
        self.look_again();
        Ok(self.profiles())
    }

    /// How far each agent goes may have changed, and whoever looks at one is to see it.
    fn look_again(&self) {
        self.each().iter().for_each(|c| c.with(|_| ()));
    }

    pub fn list(&self) -> Vec<Listed> {
        let gone_on = self.gone_on();
        let mut list: Vec<Listed> = self.each().iter().map(|c| {
            let st = lock(&c.state);
            let on = gone_on.get(&st.meta.session).filter(|g| g.last_ms >= st.meta.last_ms.max(st.meta.started_ms));
            Listed { gone_on: on.cloned(), ..st.listed() }
        }).collect();
        list.sort_by(|a, b| (a.started_ms, &a.session).cmp(&(b.started_ms, &b.session)));
        list
    }

    fn each(&self) -> Vec<Arc<Conversation>> {
        lock(&self.all).values().cloned().collect()
    }

    pub fn get(&self, session: &str) -> Result<Arc<Conversation>, WireError> {
        lock(&self.all).get(session).cloned().ok_or_else(gone)
    }

    /// Where a workspace is on this machine.
    fn folder(&self, workspace_id: &str) -> Result<String, WireError> {
        let all = self.shared.core.workspaces().map_err(failed)?;
        let ws = all.into_iter().find(|w| w.id == workspace_id).ok_or_else(|| failed("there is no such workspace"))?;
        if ws.path.trim().is_empty() {
            return Err(failed(crate::core::launch::no_local_path(Some(workspace_id))));
        }
        Ok(ws.path)
    }

    fn begin(&self, new: Beginning) -> Result<Listed, WireError> {
        let Beginning { pool, title, workspace_id, cwd, work, note, words, told, origin, session, runs, review, automation, role, after, chosen } = new;
        let (runtime, profile) = match runs {
            Some(runs) => runs,
            None => (self.shared.runtime_for(workspace_id.as_deref())?, None),
        };
        let (origin, sender) = origin.unzip();
        let (before, from) = after.unzip();
        let before = before.unwrap_or_default();
        let session = session.unwrap_or_else(|| ulid::Ulid::generate().to_string());
        self.shared.open_for_work()?;
        let files = self.shared.disk.1.keep(&session, &words.files).map_err(failed)?;
        let meta = Meta {
            session,
            title,
            named: false,
            until: None,
            composed: Vec::new(),
            role,
            workspace_id,
            cwd,
            started_ms: chrono::Utc::now().timestamp_millis(),
            state: SessionState::Idle,
            runtime: runtime.id().into(),
            runtime_session: None,
            queue: Vec::new(),
            held: false,
            unheard: told,
            work,
            origin,
            profile,
            spent: 0,
            worked_ms: 0,
            model: None,
            chosen,
            review,
            pool,
            automation,
            noted: before.len() as u64,
            last_ms: 0,
            from,
        };
        let c = Conversation::new(&self.shared, meta, runtime);
        {
            let mut all = lock(&self.all);
            self.shared.open_for_work()?;
            c.with(|st| {
                let log = c.log(st);
                for item in before {
                    log.push(item.parent, item.body);
                }
                log.cut_off(false);
                if let Some(text) = note {
                    c.log(st).push(None, Body::Note { text });
                }
                let whole = files::told(&words.text, &files);
                c.begin(st, whole, Body::Person { text: words.text, files, from: sender });
            });
            all.insert(c.session(), c.clone());
        }
        (self.shared.listed)();
        let listed = lock(&c.state).listed();
        Ok(listed)
    }

    /// Take a piece of a file that is to go with a message. See [`files`].
    pub fn attach(&self, id: Option<&str>, name: &str, at: u64, data: &str) -> Result<Attached, WireError> {
        let data = BASE64.decode(data).map_err(|e| WireError::new(Code::BadParams, e.to_string()))?;
        self.shared.disk.1.add(id, name, at, &data).map_err(failed)
    }

    /// Take back a file that was carried here for something else than a message.
    pub fn take(&self, id: &str) -> Result<(String, Vec<u8>), WireError> {
        self.shared.disk.1.take(id).map_err(failed)
    }

    /// An attached picture, as the address of an image that has it in it.
    pub fn picture(&self, id: &str, session: Option<&str>) -> Result<String, WireError> {
        // It becomes a part of a path.
        let session = session.map(|s| self.get(s)).transpose()?.map(|c| c.session());
        let (kind, data) = self.shared.disk.1.picture(id, session.as_deref()).map_err(failed)?;
        Ok(format!("data:{kind};base64,{}", BASE64.encode(data)))
    }

    /// The models a person may give a session or a role, where they may at all. May wait
    /// for the runtime.
    pub fn models(&self) -> Vec<models::Model> {
        let runtime = self.shared.runtimes.iter().find(|r| crate::work::roles::choosable(r.id(), None));
        runtime.cloned().map(|r| self.shared.models.get(r.stamp(), move || r.models())).unwrap_or_default()
    }

    /// What can be written after a slash in a session, or in one that is to begin in a
    /// workspace.
    pub fn commands(&self, session: Option<&str>, workspace: Option<&str>) -> Result<Vec<commands::Command>, WireError> {
        let Some(session) = session else {
            return Ok(self.shared.commands.of(self.shared.runtime_for(workspace)?.id(), workspace));
        };
        let c = self.get(session)?;
        let workspace = lock(&c.state).meta.workspace_id.clone();
        Ok(self.shared.commands.of(c.runtime.id(), workspace.as_deref()))
    }

    /// Where a session works, or a project is, if there is such a one.
    pub fn folder_of(&self, session: Option<&str>, workspace: Option<&str>) -> Result<Option<std::path::PathBuf>, WireError> {
        if let Some(session) = session {
            let c = self.get(session)?;
            let cwd = lock(&c.state).meta.cwd.clone();
            return Ok(Some(cwd.into()));
        }
        let workspaces = self.shared.core.workspaces().map_err(failed)?;
        Ok(workspaces.into_iter().find(|w| Some(w.id.as_str()) == workspace).map(|w| w.path.into()))
    }

    /// A piece of what the words `item` of a session show, from `at` on. Only what they
    /// name is given out.
    pub fn shown(&self, session: &str, item: u64, path: &str, at: u64) -> Result<Shown, WireError> {
        let c = self.get(session)?;
        let from = {
            let mut st = lock(&c.state);
            let says = c.log(&mut st).all().find(|i| i.id == item).is_some_and(|i| matches!(&i.body, Body::Text { text } if text.contains(path)));
            if !says {
                return Err(failed("nothing here shows that"));
            }
            Path::new(&st.meta.cwd).join(path)
        };
        let (kind, kept) = self.shared.disk.1.show(session, item, path, &from).map_err(failed)?;
        let (size, data) = files::piece(&kept, at).map_err(|e| failed(e.to_string()))?;
        Ok(Shown { kind, size, data: BASE64.encode(data) })
    }

    /// Call a session something else. A task is called what its first agent is.
    pub fn rename(&self, session: &str, title: &str) -> Result<(), WireError> {
        let title: String = title.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(TITLE).collect();
        if title.is_empty() {
            return Err(failed("a session needs a name"));
        }
        let task = self.get(session)?.with(|st| {
            (st.meta.title, st.meta.named) = (title.clone(), true);
            st.meta.work.as_ref().filter(|_| !st.meta.review).map(|w| w.task.clone())
        });
        if let Some(task) = task {
            self.shared.tasks.rename(&task, &title).map_err(failed)?;
        }
        (self.shared.listed)();
        Ok(())
    }

    /// End a chat and forget it, on disk as well.
    pub fn remove(&self, session: &str) -> Result<(), WireError> {
        if lock(&self.get(session)?.state).meta.work.is_some() {
            return Err(failed("this belongs to a task, and goes with it"));
        }
        self.forget(session)
    }

    fn forget(&self, session: &str) -> Result<(), WireError> {
        let c = self.get(session)?;
        self.shared.browsers.forget_agent(session);
        crate::run_journal::finish(session, crate::runs::RunStatus::Interrupted, None, Some("its session was removed".into()));
        let pids = {
            let mut st = lock(&c.state);
            st.removed = true;
            st.waiting = None;
            st.child.take().and_then(|c| c.pid)
        };
        self.shared.places.leave(session);
        self.shared.trees.forget(session);
        self.shared.pools.forget(session);
        self.shared.far.leave_those_of(session).iter().for_each(|s| self.shared.trees.forget(s));
        // It writes nothing more, whatever it still does.
        self.shared.disk.remove(session).map_err(|e| failed(format!("could not remove it ({e})")))?;
        lock(&self.all).remove(session);
        // For those who wait for more of it.
        c.rev.send_modify(|r| *r += 1);
        (self.shared.listed)();
        process::end(pids.into_iter().collect());
        Ok(())
    }

    /// Take no more work, unless there is some. [`Conversations::resume`] undoes it.
    pub fn close_if_idle(&self) -> bool {
        let all = lock(&self.all);
        // First, so that work begun from here on is refused or is seen below.
        self.shared.closed.store(true, Ordering::SeqCst);
        let idle = !self.shared.actions.busy() && all.values().all(|c| {
            !matches!(lock(&c.state).shown(), SessionState::Working | SessionState::WaitingInput)
        });
        if !idle {
            self.resume();
        }
        idle
    }

    pub fn resume(&self) {
        self.shared.closed.store(false, Ordering::SeqCst);
    }

    /// End every process, and wait for that. What was being worked on stays marked
    /// as such on disk, and the next start says that it was cut off.
    pub fn stop(&self) {
        self.shared.closed.store(true, Ordering::SeqCst);
        let pids = self.each().iter().filter_map(|c| lock(&c.state).child.take()?.pid).collect();
        process::end(pids);
        self.shared.actions.end();
    }
}

/// A piece of what an agent shows. See [`files`].
#[derive(Debug, Serialize)]
pub struct Shown {
    kind: &'static str,
    size: u64,
    data: String,
}

/// How long after the limits were to renew what waited for them goes on, in milliseconds.
const RENEWING: i64 = if cfg!(test) { 0 } else { 20_000 };

/// End what does not stop and what is not used, for as long as there is anybody to
/// do it for.
fn tend(all: Weak<Conversations>) {
    let mut beats = 0u64;
    loop {
        std::thread::sleep(Duration::from_secs(1));
        let Some(all) = all.upgrade() else { return };
        let told = all.shared.heavy.tick(Instant::now());
        for told in &told {
            let (heavy::Told::Go(asked) | heavy::Told::No(asked, _)) = told;
            if let Ok(c) = all.get(&asked.session) {
                c.with(|st| match told {
                    heavy::Told::Go(a) => pass(st, a.go.clone()),
                    heavy::Told::No(a, why) => turn_away(st, a, why),
                });
            }
        }
        if !told.is_empty() {
            (all.shared.listed)();
        }
        let limits = all.shared.limits.get();
        let strained = machine::strained();
        for session in all.shared.places.admit(&limits, strained) {
            match all.get(&session) {
                Ok(c) => c.with(|st| c.admitted(st)),
                Err(_) => all.shared.places.leave(&session),
            }
        }
        for c in all.each() {
            c.tend(Instant::now());
            c.note_run();
            if std::mem::take(&mut lock(&c.state).rested) {
                all.task_stopped(&c);
            }
        }
        // What waited for the machine or for the limits, now and then.
        beats += 1;
        if beats.is_multiple_of(5) && !strained {
            all.advance_pools();
        }
    }
}

impl Shared {
    fn open_for_work(&self) -> Result<(), WireError> {
        if self.closed.load(Ordering::SeqCst) {
            return Err(failed("this cowork-deckd is stopping"));
        }
        Ok(())
    }

    /// What was said, if it is anything, and what came with it is there.
    fn something(&self, words: Words, session: Option<&str>) -> Result<Words, WireError> {
        if words.text.trim().is_empty() && words.files.is_empty() {
            return Err(WireError::new(Code::BadParams, "there is nothing in this message"));
        }
        for id in &words.files {
            self.disk.1.find(id, session).map_err(failed)?;
        }
        Ok(words)
    }

    /// The first line, or the first file where there is none.
    fn title_of(&self, words: &Words) -> String {
        let line = words.text.trim().lines().next().unwrap_or_default().trim().to_string();
        let file = || words.files.first().and_then(|id| self.disk.1.find(id, None).ok()).map(|f| f.name);
        let title = if line.is_empty() { file().unwrap_or_default() } else { line };
        title.chars().take(TITLE).collect()
    }

    fn runtime(&self, id: &str) -> Option<Arc<dyn Runtime>> {
        self.runtimes.iter().find(|r| r.id() == id).cloned()
    }

    /// What a new conversation in a workspace runs in: its profile says, if it has one.
    fn runtime_for(&self, workspace_id: Option<&str>) -> Result<Arc<dyn Runtime>, WireError> {
        match workspace_id.and_then(|w| self.profiles.of(w)) {
            Some(p) => self.runtime(&p.runtime).ok_or_else(|| failed(format!("The profile {} is for {}, which this cowork-deck cannot start.", p.name, p.runtime))),
            None => Ok(self.runtimes[0].clone()),
        }
    }

    /// Where the runtime is, and the environment an agent of a workspace runs in: the
    /// workspace's account, the login shell's PATH and what the runtime needs.
    fn agent(&self, workspace_id: Option<&str>, runtime: &dyn Runtime) -> (Option<String>, Vec<(String, String)>) {
        let mut env = self.core.agent_env(workspace_id);
        let program = runtime.locate().map(|(program, own)| {
            env.extend(own);
            program
        });
        (program, env)
    }

    /// The rules of a workspace, or the strict ones for a chat about nothing.
    fn rules(&self, workspace_id: Option<&str>) -> crate::work::rules::Rules {
        workspace_id.map(|w| self.rules.get(w)).unwrap_or_default()
    }

    /// Whether a task with this profile asks about every change.
    fn asks(&self, workspace_id: Option<&str>, runtime: &str, chosen: Option<&str>) -> bool {
        match self.profile(workspace_id, runtime, chosen) {
            Ok(profile) => profile.map(|p| p.permissions).unwrap_or_default() == crate::work::profiles::Permissions::Ask,
            // It was removed, and nobody can say what it had.
            Err(_) => true,
        }
    }

    /// What one session holds those below it to.
    fn held_by(&self, above: &tree::Above) -> tree::Held {
        above.held.clone().unwrap_or_else(|| tree::Held {
            rules: self.rules(above.workspace_id.as_deref()),
            asks: self.asks(above.workspace_id.as_deref(), &above.runtime, above.profile.as_deref()),
        })
    }

    /// And all of these together. There is one at least above any started session.
    fn held(&self, above: &[tree::Above]) -> tree::Held {
        above.iter().map(|a| self.held_by(a))
            .reduce(|a, b| tree::Held { rules: a.rules.within(&b.rules), asks: a.asks || b.asks })
            .unwrap_or_else(|| tree::Held { rules: Default::default(), asks: true })
    }

    /// Whether the project's rules let its agents work on it, before anything begins.
    fn may_run(&self, workspace_id: Option<&str>) -> Result<(), WireError> {
        self.let_in(workspace_id, &*self.runtime_for(workspace_id)?, None)
    }

    /// `chosen` is the profile it runs with, if that is not its project's.
    fn let_in(&self, workspace_id: Option<&str>, runtime: &dyn Runtime, chosen: Option<&str>) -> Result<(), WireError> {
        // Where there is no project there is no code to send, and one that is gone is
        // said when it is to start.
        let profile = workspace_id.and_then(|_| self.profile(workspace_id, runtime.id(), chosen).ok().flatten());
        self.rules(workspace_id).refuses(runtime.id(), profile.as_ref()).map_or(Ok(()), |why| Err(failed(why)))
    }

    /// What an agent started with a profile has in its environment beside the rest:
    /// its variables, its endpoint and its key, which is read now and kept nowhere.
    fn profiled(&self, profile: &crate::work::profiles::Profile, runtime: &dyn Runtime) -> Result<Vec<(String, String)>, String> {
        let mut env: Vec<(String, String)> = profile.env.iter().map(|v| (v.name.clone(), v.value.clone())).collect();
        if let Some(address) = &profile.endpoint {
            env.extend(runtime.endpoint(address));
        }
        if let Some(credential) = &profile.credential {
            let key = crate::work::profiles::read_key(credential, crate::which::login_path().as_deref())
                .map_err(|why| format!("The key of the profile {} could not be read: {why}.", profile.name))?;
            env.push((credential.variable.clone(), key));
        }
        Ok(env)
    }
}

impl State {
    /// A task's agent changes code, a chat's only reads.
    fn kind(&self) -> machine::Kind {
        if self.meta.work.is_some() { machine::Kind::Changing } else { machine::Kind::Reading }
    }

    /// The session at the top of the tree it is in, which may be itself.
    fn root(&self) -> &str {
        self.meta.origin.as_ref().map_or(&self.meta.session, |o| &o.root)
    }

    /// The command in the background that it goes on after, once its turn is over.
    fn waits_for(&self) -> Option<&str> {
        self.link.as_ref().filter(|_| self.child.is_some() && !self.turn)?.waits_for()
    }

    /// Whether it is to go on by itself, when what it set off is done.
    fn set_off(&self) -> bool {
        self.waits_for().is_some() || self.log.as_ref().is_some_and(Log::subagent_running)
    }

    /// The state to show: somebody is needed, something goes on, or how it ended.
    fn shown(&self) -> SessionState {
        if !self.asks.is_empty() {
            SessionState::WaitingInput
        } else if self.turn || self.going_on.is_some() || self.set_off() {
            SessionState::Working
        } else {
            self.meta.state
        }
    }

    fn listed(&self) -> Listed {
        Listed {
            session: self.meta.session.clone(),
            title: self.meta.title.clone(),
            workspace_id: self.meta.workspace_id.clone(),
            cwd: self.meta.cwd.clone(),
            started_ms: self.meta.started_ms,
            state: self.shown(),
            task: self.meta.work.as_ref().map(|w| w.task.clone()),
            parent: self.meta.origin.as_ref().map(|o| o.parent.clone()),
            parent_on: self.meta.origin.as_ref().and_then(|o| o.machine.clone()),
            runs_in: self.meta.runtime.clone(),
            spent: self.meta.spent,
            review: self.meta.review,
            automation: self.meta.automation.clone(),
            unread: self.meta.queue.iter().filter(|q| q.from.is_some()).map(|q| q.id.clone()).collect(),
            until: self.meta.until,
            gone_on: None,
        }
    }

    /// Whether the agent may do this, as far as that is ours to say.
    /// `rules` are the project's, which let some of what a task asks about go ahead, and
    /// `asks` is for a task whose every change is asked about.
    fn may(&self, tool: &str, input: &Value, rules: &crate::work::rules::Rules, asks: bool) -> Verdict {
        let verdict = match &self.meta.work {
            None if self.meta.pool => match task::may(tool, input, Path::new(&self.meta.cwd), asks) {
                Verdict::Yes if tool == "Bash" && input["command"].as_str().is_some_and(trust::throws_away) => Verdict::Ask(task::LOSES),
                verdict => verdict,
            },
            None => match chat::may(tool, input) {
                // More than any chat may, and nothing it changes.
                Verdict::No(_) if tool == "Bash" && trust::reads(rules, tool, input, Path::new(&self.meta.cwd)) => Verdict::Yes,
                verdict => verdict,
            },
            Some(work) => task::may(tool, input, Path::new(&work.copy), asks),
        };
        match verdict {
            Verdict::Ask(why) if self.allowed.contains(&permit(tool, why)) => Verdict::Yes,
            Verdict::Ask(why) if trust::goes_ahead(rules, tool, input, Path::new(self.meta.work.as_ref().map_or(&self.meta.cwd, |w| &w.copy)), why) => Verdict::Yes,
            Verdict::Ask(tracker::CHANGE) if rules.trusted && self.issues_are_its_own => Verdict::Yes,
            Verdict::Fine if trust::reads(rules, tool, input, Path::new(&self.meta.cwd)) => Verdict::Yes,
            Verdict::Ask(why) if task::approval(why).is_some_and(|a| rules.allows(a)) => Verdict::Yes,
            verdict => verdict,
        }
    }

    fn head(&self, runtime: &'static str, mode: Mode, led_by: Option<String>) -> Head {
        Head {
            led_by,
            model: self.meta.model.clone(),
            runtime,
            mode,
            listed: self.listed(),
            busy: self.turn,
            activity: self.activity,
            waits_for: self.waits_for().map(String::from),
            stopping: self.stopping.is_some(),
            asks: self.asks.clone(),
            queue: self.meta.queue.clone(),
            held: self.meta.held,
        }
    }
}

impl Conversation {
    fn new(shared: &Arc<Shared>, meta: Meta, runtime: Arc<dyn Runtime>) -> Arc<Conversation> {
        Arc::new(Conversation {
            shared: shared.clone(),
            runtime,
            rev: watch::Sender::new(0),
            state: Mutex::new(State {
                // What is on disk has been said; a new one has not.
                saved: Some(meta.clone()).filter(|m| m.runtime_session.is_some()),
                meta,
                log: None,
                link: None,
                turn: false,
                since: None,
                owed: None,
                going_on: None,
                asks: Vec::new(),
                activity: None,
                rechosen: false,
                chosen_before: None,
                waiting: None,
                child: None,
                children: 0,
                stopping: None,
                waits: 0,
                approved: Vec::new(),
                agreed: Vec::new(),
                issues_are_its_own: false,
                issues: HashMap::new(),
                idle: Instant::now(),
                allowed: HashSet::new(),
                removed: false,
                rested: false,
                limited: None,
                said: None,
            }),
        })
    }

    fn head(&self, st: &State) -> Head {
        let (meta, role) = (&st.meta, role_of(&st.meta));
        let led_by = self.shared.led_by(meta.workspace_id.as_deref(), self.runtime.id(), meta.profile.as_deref(), role, meta.chosen.as_deref());
        st.head(self.runtime.name(), self.mode(st), led_by)
    }

    /// Have it go on with another model, from its next step. It is this conversation's
    /// alone: those it hands work to have theirs by what they do.
    pub fn choose_model(&self, model: &str) -> Result<(), WireError> {
        let model = crate::work::roles::named(model).map_err(failed)?;
        self.with(|st| {
            if self.head(st).led_by.is_none() {
                return Err(failed(format!("The model of this session is not chosen here: {} has names of its own for them.", self.runtime.name())));
            }
            st.chosen_before = st.meta.chosen.replace(model.clone());
            match &st.child {
                Some(child) if child.first.is_none() => tell(st, Said::Model { id: process::CHOSEN, model: &model }),
                Some(_) => st.rechosen = true,
                None => {}
            }
            Ok(())
        })
    }

    /// How far its agent goes unasked. As its profile has it now, so that it holds from
    /// the agent's next step.
    fn mode(&self, st: &State) -> Mode {
        if st.meta.work.is_none() && !st.meta.pool {
            return Mode::Reads;
        }
        let above = st.meta.origin.iter().flat_map(|o| &o.above);
        let strict = self.shared.asks(st.meta.workspace_id.as_deref(), self.runtime.id(), st.meta.profile.as_deref())
            || above.into_iter().any(|a| self.shared.held_by(a).asks);
        if strict { Mode::Asks } else { Mode::Edits }
    }

    /// The rules its agent goes by: its project's, and nothing freer than those of the
    /// sessions above it.
    fn rules(&self, st: &State) -> crate::work::rules::Rules {
        let above = st.meta.origin.iter().flat_map(|o| &o.above);
        above.fold(self.shared.rules(st.meta.workspace_id.as_deref()), |rules, a| rules.within(&self.shared.held_by(a).rules))
    }

    /// Whether the sessions it is one of have used what they may.
    fn spent_all(&self, st: &State) -> bool {
        !self.shared.pooled(st) && st.meta.origin.as_ref().is_some_and(|o| {
            let now = self.shared.trees.standing(&o.root, &self.shared.limits.get());
            now.spent >= now.budget
        })
    }

    /// The checks a person wrote down for its project.
    fn checks(&self, st: &State) -> Vec<String> {
        st.meta.workspace_id.as_ref().and_then(|w| self.shared.recipes.get(w)).map(|r| r.checks).unwrap_or_default()
    }

    fn may(&self, st: &State, tool: &str, input: &Value) -> Verdict {
        if let Some(may) = self.may_browse(st, tool, input) {
            return match may {
                May::Yes if self.spent_all(st) => Verdict::Ask(spawn::BUDGET),
                May::Yes => Verdict::Yes,
                May::Ask { .. } => Verdict::Ask(browse::ASK),
                // Why is said by `refused`, which is asked first.
                May::No(_) => Verdict::No(browse::NOT),
            };
        }
        let rules = self.rules(st);
        // A check just as the person wrote it down is no news to them.
        let check = tool == "Bash" && input["command"].as_str().is_some_and(|line| self.checks(st).iter().any(|c| c.trim() == line.trim()));
        match st.may(tool, input, &rules, self.mode(st) == Mode::Asks && !check) {
            Verdict::Yes | Verdict::Fine if self.spent_all(st) && !spawn::OTHERS.contains(&tool) && !tracker::READS.contains(&tool) => Verdict::Ask(spawn::BUDGET),
            Verdict::Yes if tool == spawn::SEND && !self.shared.pooled(st) && self.shared.trees.talked_enough(st.root(), &self.shared.limits.get()) => Verdict::Ask(spawn::MESSAGES),
            // The person gave it these to read, and they are outside of where it works.
            Verdict::Fine if tool == "Read" && input["file_path"].as_str().is_some_and(|p| self.shared.disk.1.sent(&st.meta.session, p)) => Verdict::Yes,
            verdict => verdict,
        }
    }

    fn session(&self) -> String {
        lock(&self.state).meta.session.clone()
    }

    fn log<'a>(&self, st: &'a mut State) -> &'a mut Log {
        let State { log, meta, .. } = st;
        log.get_or_insert_with(|| {
            let mut log = Log::of(self.shared.disk.items(&meta.session));
            // There is no process now, whatever there was.
            log.cut_off(false);
            log
        })
    }

    fn with<T>(&self, f: impl FnOnce(&mut State) -> T) -> T {
        let mut st = lock(&self.state);
        let v = f(&mut st);
        self.settle(&mut st, true);
        v
    }

    /// Save what changed and tell whoever waits for it.
    fn settle(&self, st: &mut State, save: bool) {
        if st.removed {
            return;
        }
        let (head, before) = (self.head(st), st.said.take());
        let state = head.listed.state;
        if before.as_ref() != Some(&head) {
            if let Some(log) = &mut st.log {
                log.touch();
            }
        }
        if before.as_ref().is_some_and(|b| b.listed.unread != head.listed.unread) {
            // The one that wrote it is shown whether it was read.
            (self.shared.listed)();
        }
        if before.is_some_and(|b| b.listed.state != state) {
            let session = st.meta.session.clone();
            self.shared.core.events.session_state(StatePayload { session, state });
        }
        st.said = Some(head);
        if let Some(origin) = &st.meta.origin {
            let live = matches!(state, SessionState::Working | SessionState::WaitingInput);
            self.shared.trees.note(&st.meta.session, origin, st.meta.spent, live);
        }

        if save {
            let items = st.log.as_mut().map(Log::take_unsaved).unwrap_or_default();
            if items.iter().any(|i| !matches!(i.body, Body::Note { .. } | Body::Other { .. })) {
                st.meta.last_ms = chrono::Utc::now().timestamp_millis();
            }
            if !items.is_empty() {
                warn(self.shared.disk.add(&st.meta.session, &items));
            }
            let meta = Meta { state, ..st.meta.clone() };
            if st.saved.as_ref() != Some(&meta) {
                warn(self.shared.disk.save(&meta));
                st.saved = Some(meta);
            }
        }
        if let Some(log) = &st.log {
            self.rev.send_replace(log.rev());
        }
    }

    /// What is new after `since`, as soon as there is something.
    pub async fn read(&self, since: u64) -> Result<Update, WireError> {
        {
            // So that there is a count to compare with.
            let mut st = lock(&self.state);
            self.log(&mut st);
            self.settle(&mut st, true);
        }
        let mut rev = self.rev.subscribe();
        // One it has never been at is from before a restart.
        let since = if since > *rev.borrow() { 0 } else { since };
        if since > 0 {
            let more = tokio::time::timeout(PATIENCE, rev.wait_for(|r| *r > since)).await.is_ok();
            if more {
                tokio::time::sleep(GATHER).await;
            }
        }
        let mut st = lock(&self.state);
        if st.removed {
            return Err(gone());
        }
        let head = self.head(&st);
        let log = self.log(&mut st);
        let (items, rev) = log.after(since);
        Ok(Update { head, items: items.into_iter().cloned().collect(), rev, more: rev < log.rev() })
    }

    /// Say something. It waits while the agent works, or with `now` interrupts it.
    pub fn send(self: &Arc<Self>, words: Words, now: bool) -> Result<(), WireError> {
        self.with(|st| {
            let Words { text, files } = self.shared.something(words, Some(&st.meta.session))?;
            self.may_work(st)?;
            let files = self.shared.disk.1.keep(&st.meta.session, &files).map_err(failed)?;
            st.meta.held = false;
            self.shared.trees.attended(st.root());
            let queued = Queued { id: ulid::Ulid::generate().to_string(), text, files, from: None };
            if !st.turn {
                self.take_up(st, queued);
                return Ok(());
            }
            if now {
                st.meta.queue.insert(0, queued);
                self.interrupt(st);
            } else {
                st.meta.queue.push(queued);
            }
            self.next(st);
            Ok(())
        })
    }

    /// Say something that waits, at once.
    pub fn send_queued(self: &Arc<Self>, id: &str) -> Result<(), WireError> {
        self.with(|st| {
            self.may_work(st)?;
            let queued = take_queued(st, id)?;
            st.meta.held = false;
            self.shared.trees.attended(st.root());
            if st.turn {
                st.meta.queue.insert(0, queued);
                self.interrupt(st);
                self.next(st);
            } else {
                self.take_up(st, queued);
            }
            Ok(())
        })
    }

    pub fn unqueue(&self, id: &str) -> Result<Queued, WireError> {
        self.with(|st| take_queued(st, id))
    }

    /// Stop whatever goes on. What waits goes on waiting.
    pub fn stop(self: &Arc<Self>) {
        self.with(|st| {
            st.meta.held = !st.meta.queue.is_empty();
            if st.meta.until.take().is_some() {
                st.rested = st.meta.work.is_some() || st.meta.role.is_some();
                self.log(st).push(None, Body::Note { text: "Stopped.".into() });
            }
            if st.turn {
                self.interrupt(st);
            } else if st.shown() == SessionState::Working {
                // Subagents alone, and they are not stopped by stopping the main one.
                self.end_child(st);
                self.log(st).cut_off(false);
                self.log(st).push(None, Body::Note { text: "Stopped.".into() });
                st.meta.state = SessionState::Idle;
            }
        })
    }

    /// What is asked here that the rules, as they are now, let go ahead, or do not.
    fn asked(&self, free: bool) -> Vec<String> {
        let st = lock(&self.state);
        st.asks.iter().filter(|a| (self.may(&st, &a.tool, &a.whole) == Verdict::Yes) == free).map(|a| a.id.clone()).collect()
    }

    pub fn answer(&self, ask: &str, reply: Reply) -> Result<(), WireError> {
        self.with(|st| {
            let Some(at) = st.asks.iter().position(|a| a.id == ask) else {
                return Err(failed("this was answered already, or is not asked any more"));
            };
            let ask = st.asks.remove(at);
            match self.may(st, &ask.tool, &ask.whole) {
                _ if !reply.allow => {}
                Verdict::Ask(spawn::PLAN) => self.approve(st, &ask.whole),
                Verdict::Ask(tracker::CHANGE) => self.allow_change(st, &ask.tool, &ask.whole),
                Verdict::Ask(browse::ASK) => self.let_browse(st, &ask.tool, &ask.whole),
                Verdict::Ask(spawn::BUDGET) => {
                    if let Some(origin) = &st.meta.origin {
                        self.shared.trees.extend(&origin.root, &self.shared.limits.get());
                    }
                }
                Verdict::Ask(spawn::MESSAGES) => self.shared.trees.attended(st.root()),
                Verdict::Ask(why) if reply.always && ask.can_always => {
                    st.allowed.insert(permit(&ask.tool, why));
                }
                _ => {}
            }
            let said = say(st, Said::Reply { ask: &ask, reply: &reply });
            // Allowed, it still waits for its turn on the machine.
            match self.heavy(st, &ask.tool, &ask.whole, reply.allow) {
                Some(line) => self.queue(st, line, ask.id, ask.call, true, said),
                None => pass(st, said),
            }
            Ok(())
        })
    }

    fn may_work(&self, st: &State) -> Result<(), WireError> {
        if st.removed {
            return Err(gone());
        }
        self.shared.open_for_work()?;
        self.shared.let_in(st.meta.workspace_id.as_deref(), &*self.runtime, st.meta.profile.as_deref())
    }

    /// Give the agent a message that waited, or need not. It must have nothing to do.
    fn take_up(self: &Arc<Self>, st: &mut State, Queued { text, files, from, .. }: Queued) {
        let whole = match &from {
            Some(sender) => spawn::marked(sender, st.meta.origin.as_ref().is_some_and(|o| o.parent == sender.session), &text),
            None => files::told(&text, &files),
        };
        self.begin(st, whole, Body::Person { text, files, from });
    }

    /// Give the agent something to do, which it is told as `whole`. It must have nothing.
    fn begin(self: &Arc<Self>, st: &mut State, whole: String, said: Body) {
        let person = matches!(said, Body::Person { from: None, .. });
        self.log(st).push(None, said);
        // Whatever its task waited for a person to decide, they have spoken.
        if let Some(work) = st.meta.work.as_ref().filter(|_| person) {
            let waited = self.shared.tasks.get(&work.task).is_ok_and(|t| t.waiting.is_some());
            if waited && self.shared.tasks.heard(&work.task).is_ok() {
                (self.shared.listed)();
            }
        }
        (st.meta.until, st.limited) = (None, None);
        st.turn = true;
        st.since.get_or_insert_with(Instant::now);
        st.going_on = None;
        st.stopping = None;
        let name = self.runtime.name_message();
        let told = [std::mem::take(&mut st.meta.unheard), whole].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>();
        let told = told.join("\n\n");
        let message = Message { name: name.clone(), text: told.clone() };
        st.owed = Some(name);
        st.meta.unheard = told;
        let limits = self.shared.limits.get();
        if !self.shared.places.take(&st.meta.session, st.kind(), &limits, machine::strained()) {
            st.activity = Some(Activity::Waiting);
            st.waiting = Some(message);
            return;
        }
        self.go(st, message);
    }

    /// Tell the agent what it is to do now that it has a place.
    fn go(self: &Arc<Self>, st: &mut State, message: Message) {
        match &st.child {
            Some(_) => {
                st.meta.unheard.clear();
                st.activity = Some(Activity::Thinking);
                tell(st, message.said());
            }
            None => self.launch(st, message),
        }
    }

    /// A place has been given to it, which it may no longer want.
    fn admitted(self: &Arc<Self>, st: &mut State) {
        match st.waiting.take() {
            Some(message) if st.turn => self.go(st, message),
            _ => self.shared.places.leave(&st.meta.session),
        }
    }

    fn launch(self: &Arc<Self>, st: &mut State, first: Message) {
        st.activity = Some(Activity::Starting);
        st.link = None;
        st.children += 1;
        st.waits = 0;
        st.rechosen = false;
        let (child, input) = Child::new(st.children, first);
        let launch = process::Launch {
            number: st.children,
            workspace_id: st.meta.workspace_id.clone(),
            cwd: st.meta.cwd.clone(),
            resume: st.meta.runtime_session.clone(),
            task: st.meta.work.as_ref().map(|w| w.task.clone()),
            profile: st.meta.profile.clone(),
            pool: st.meta.pool,
            role: role_of(&st.meta),
            chosen: st.meta.chosen.clone(),
        };
        st.child = Some(child);
        let this = self.clone();
        std::thread::spawn(move || this.run(launch, input));
    }

    fn interrupt(&self, st: &mut State) {
        if st.stopping.is_some() {
            return;
        }
        // It has had no place yet, so nothing has begun.
        if st.waiting.take().is_some() {
            return self.over(st, true, None);
        }
        // Its answer comes with the end of the turn.
        st.stopping = Some(Instant::now());
        st.asks.clear();
        match &st.child {
            Some(child) if child.first.is_none() && self.runtime.capabilities().interrupt => tell(st, Said::Interrupt { id: "stop" }),
            // It has not begun, so there is nothing to interrupt but the start.
            _ => {
                self.end_child(st);
                self.over(st, true, None);
            }
        }
    }

    /// Why something that a pool's rules let it do is not to be done now.
    fn barred(&self, st: &State, tool: &str, input: &Value) -> Option<String> {
        let line = input["command"].as_str().filter(|_| tool == "Bash");
        if let Some(line) = line.filter(|l| task::merges(l)) {
            return self.shared.bars_merging(st, line);
        }
        let changes = tool == acting::RUN || task::EDITS.contains(&tool) || line.is_some_and(|l| !chat::only_reads(l));
        (st.meta.pool && st.meta.workspace_id.is_some() && changes).then(|| self.shared.folder_taken(st)).flatten()
    }

    /// The command line, if this is a heavy command that would run now.
    fn heavy(&self, st: &State, tool: &str, input: &Value, runs: bool) -> Option<String> {
        let line = match tool {
            "Bash" => input["command"].as_str()?.to_string(),
            acting::RUN => self.shared.action_named(st, input)?.command,
            _ => return None,
        };
        (runs && heavy::is_heavy(&line, &self.checks(st))).then_some(line)
    }

    /// What a command that starts a container becomes: it is run with the task's label
    /// and limits in it, and the person is asked unless the project's recipe has it
    /// among its checks. Whether they need not be, and its input. `None` for any other
    /// call.
    fn contained(&self, st: &State, tool: &str, input: &Value, verdict: &Verdict) -> Option<(bool, Value)> {
        let line = input["command"].as_str().filter(|l| tool == "Bash" && containers::starts(l))?;
        if matches!(verdict, Verdict::No(_)) {
            return None;
        }
        let limits = self.shared.limits.get();
        let task = st.meta.work.as_ref().map_or(st.meta.session.as_str(), |w| w.task.as_str());
        let changed = containers::limited(line, task, limits.container_memory, limits.container_cpus);
        let mut updated = input.clone();
        if let Some(changed) = changed {
            updated["command"] = Value::String(changed);
        }
        let checks = self.checks(st);
        let recipe = checks.iter().any(|c| !c.trim().is_empty() && line.contains(c.trim()));
        let rules = self.rules(st);
        let allowed = *verdict != Verdict::Ask(spawn::BUDGET)
            && (recipe || *verdict == Verdict::Yes || rules.allows(crate::work::rules::Approval::Containers));
        Some((allowed, updated))
    }

    /// Run a heavy command when the machine's queue says so, or say why not.
    /// `go` is what lets it, and `asked` whether that is a person's answer.
    fn queue(&self, st: &mut State, line: String, id: String, call: String, asked: bool, go: Vec<Value>) {
        let key = heavy::key(&line, heavy::files_of(Path::new(&st.meta.cwd)));
        let command: String = line.trim().chars().take(200).collect();
        let asked = heavy::Asked { session: st.meta.session.clone(), go, request: id, asked, call, command, key };
        match self.shared.heavy.ask(asked, Instant::now()) {
            Some(heavy::Told::Go(a)) => pass(st, a.go),
            Some(heavy::Told::No(a, why)) => turn_away(st, &a, &why),
            None => {}
        }
        (self.shared.listed)();
    }

    /// Stop it, and end its process with it. Blocks until it has stopped.
    fn put_down(self: &Arc<Self>) {
        self.stop();
        for _ in 0..80 {
            if !lock(&self.state).turn {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        self.with(|st| self.end_child(st));
    }

    fn end_child(&self, st: &mut State) {
        if let Some(pid) = st.child.take().and_then(|c| c.pid) {
            std::thread::spawn(move || process::end(vec![pid]));
        }
    }

    /// The main agent has finished, one way or another.
    fn over(&self, st: &mut State, stopped: bool, error: Option<String>) {
        self.shared.heavy.forget(&st.meta.session, Instant::now());
        self.shared.places.leave(&st.meta.session);
        self.shared.browsers.rest_agent(&st.meta.session);
        st.waiting = None;
        st.waits = 0;
        // What it did not get to start it asks for anew.
        st.approved.clear();
        st.agreed.clear();
        st.rested = st.meta.work.is_some() || st.meta.role.is_some();
        let stopped = st.stopping.take().is_some() || stopped;
        st.turn = false;
        if let Some(since) = st.since.take() {
            st.meta.worked_ms += since.elapsed().as_millis() as u64;
        }
        st.owed = None;
        st.going_on = None;
        st.activity = None;
        st.asks.clear();
        st.idle = Instant::now();
        self.keep_shown(st);
        let limited = st.limited.take().filter(|_| error.is_some() || stopped);
        if let Some(until) = limited {
            self.log(st).cut_off(!stopped);
            let at = budget::clock(until);
            self.log(st).push(None, Body::Note { text: format!("The limits of {} are used up until {at}. It goes on by itself then.", self.runtime.name()) });
            (st.meta.state, st.meta.until, st.rested) = (SessionState::Idle, Some(until), false);
        } else if stopped {
            // With everything it set off, which is what stopping is asked for.
            if st.set_off() {
                self.end_child(st);
            }
            self.log(st).cut_off(false);
            self.log(st).push(None, Body::Note { text: "Stopped.".into() });
            st.meta.state = SessionState::Idle;
        } else if let Some(text) = error {
            self.log(st).cut_off(true);
            self.fail(st, text);
        } else {
            self.log(st).cut_off(true);
            st.meta.state = SessionState::Done;
        }
    }

    /// Keep what its words of this turn show, before it is deleted or written over.
    fn keep_shown(&self, st: &mut State) {
        let cwd = std::path::PathBuf::from(&st.meta.cwd);
        let shown: Vec<(u64, String)> = self.log(st).all().rev().take_while(|i| !matches!(i.body, Body::Person { .. }))
            .filter_map(|i| if let Body::Text { text } = &i.body { Some((i.id, files::shown_in(text))) } else { None })
            .flat_map(|(id, paths)| paths.into_iter().map(move |p| (id, p))).collect();
        if shown.is_empty() {
            return;
        }
        let (shared, session) = (self.shared.clone(), st.meta.session.clone());
        std::thread::spawn(move || shown.iter().for_each(|(item, path)| {
            // What is not there is said where it was to be seen.
            let _ = shared.disk.1.show(&session, *item, path, &cwd.join(path));
        }));
    }

    fn fail(&self, st: &mut State, text: String) {
        let log = self.log(st);
        // Some runtimes say some errors as the agent's words as well.
        if !matches!(log.last(), Some(Body::Failure { .. })) {
            log.push(None, Body::Failure { text });
        }
        st.meta.state = SessionState::Error;
        // Sending the rest would most likely fail the same way.
        st.meta.held = !st.meta.queue.is_empty();
    }

    fn next(self: &Arc<Self>, st: &mut State) {
        if !st.turn && !st.meta.held && st.meta.until.is_none() && !st.meta.queue.is_empty() && self.shared.open_for_work().is_ok() {
            let next = st.meta.queue.remove(0);
            self.take_up(st, next);
        }
    }

    /// A line from process `number`.
    fn hear(self: &Arc<Self>, number: u64, line: &[u8]) {
        let Ok(m) = serde_json::from_slice::<Value>(line) else {
            return;
        };
        self.heard(number, &m);
    }

    fn heard(self: &Arc<Self>, number: u64, m: &Value) {
        let mut st = lock(&self.state);
        let st = &mut *st;
        if st.child.as_ref().is_none_or(|c| c.number != number) {
            return;
        }
        self.log(st);
        let before = st.set_off();
        let State { log, link: Some(link), .. } = st else { return };
        let log = log.as_mut().expect("it was just read");
        let heard = link.read(m, log);
        let passing = link.passing(m);
        if let Some(model) = link.model(m) {
            st.meta.model = Some(model);
        }
        if let Some(found) = link.commands(m) {
            self.shared.commands.note(self.runtime.id(), st.meta.workspace_id.as_deref(), found);
        }
        let (models, spent, said) = (link.models(m), link.spent(), link.limits(m));
        if before && !st.set_off() && !st.turn {
            st.going_on = Some(Instant::now());
        }
        if let Some(said) = said {
            if self.shared.budget.note(&said, chrono::Utc::now().timestamp_millis()) {
                (self.shared.listed)();
            }
            st.limited = said.until;
            // It would go on for money. Where it gets nothing it says so itself.
            if said.until.is_some() && m["rate_limit_info"]["status"] != "rejected" && st.turn {
                return self.interrupt(st);
            }
        }
        match spent {
            Some(Spent::More(tokens)) => st.meta.spent += tokens,
            // One that has begun anew counts from nothing, and what it used before is used.
            Some(Spent::All(tokens)) => st.meta.spent = st.meta.spent.max(tokens),
            None => {}
        }
        // With a server of its own a profile has other ones.
        if let Some(found) = models.filter(|_| self.head(st).led_by.is_some()) {
            self.shared.models.note(found);
        }
        self.heed(st, heard);
        // Its text while it is written is not worth a write for every word.
        self.settle(st, !passing);
    }

    fn heed(self: &Arc<Self>, st: &mut State, heard: Heard) {
        match heard {
            Heard::Nothing => {}
            Heard::Session(name) => st.meta.runtime_session = Some(name),
            Heard::Answered { id, error } if id == process::FIRST => match error {
                None => {
                    if let Some(model) = st.meta.chosen.clone().filter(|_| std::mem::take(&mut st.rechosen)) {
                        tell(st, Said::Model { id: process::CHOSEN, model: &model });
                    }
                    if let Some(first) = st.child.as_mut().and_then(|c| c.first.take()) {
                        tell(st, first.said());
                        st.meta.unheard.clear();
                    }
                    st.activity = Some(Activity::Thinking);
                }
                Some(why) if self.runtime.forgotten(&why) && self.start_over(st) => {}
                Some(why) => {
                    self.end_child(st);
                    self.over(st, false, Some(format!("{} did not start: {why}", self.runtime.name())));
                }
            },
            Heard::Answered { id, error: Some(why) } if id == process::CHOSEN => {
                st.meta.chosen = st.chosen_before.take();
                self.log(st).push(None, Body::Note { text: format!("It keeps the model it had: {why}.") });
            }
            Heard::Answered { .. } => {}
            Heard::Tell(messages) => pass(st, messages),
            Heard::Unasked(what) => {
                self.end_child(st);
                let why = format!("{} did something without asking cowork-deck, and was ended for it: {what}", self.runtime.name());
                self.over(st, false, Some(why));
            }
            Heard::Gate { id, tool, input, call, item, subagent } => {
                if [tracker::CREATE, tracker::MOVE].contains(&tool.as_str()) {
                    st.issues_are_its_own = st.meta.workspace_id.as_deref().is_some_and(|ws| self.shared.core.tracker_is_own(ws));
                } else if tool == tracker::COMMENT || tool == tracker::PART {
                    st.issues_are_its_own = false;
                }
                let verdict = self.may(st, &tool, &input);
                let line = self.heavy(st, &tool, &input, !matches!(verdict, Verdict::No(_)));
                // Before a person is asked for nothing.
                if line.is_some() && subagent {
                    return tell(st, Said::Deny { id: &id, why: heavy::SUBAGENT });
                }
                if line.is_some() && input["run_in_background"] == true {
                    return tell(st, Said::Deny { id: &id, why: heavy::BACKGROUND });
                }
                let refused = match &verdict {
                    Verdict::Ask(spawn::PLAN) if tool == spawn::START => self.plan_refused(st, &input),
                    Verdict::Ask(tracker::CHANGE) => self.change_refused(st, &tool, &input),
                    // Before a rule that lets it merge, too.
                    Verdict::Yes | Verdict::Ask(_) if self.shared.pooled(st) && self.barred(st, &tool, &input).is_some() => self.barred(st, &tool, &input),
                    Verdict::No(browse::NOT) => self.may_browse(st, &tool, &input).and_then(|may| if let May::No(why) = may { Some(why) } else { None }),
                    _ => None,
                };
                if let Some(why) = refused {
                    return tell(st, Said::Deny { id: &id, why: &why });
                }
                // A trusted project says yes to these for the person.
                if verdict == Verdict::Yes && [tracker::CREATE, tracker::MOVE].contains(&tool.as_str()) {
                    if let Some(why) = self.change_refused(st, &tool, &input) {
                        return tell(st, Said::Deny { id: &id, why: &why });
                    }
                    self.allow_change(st, &tool, &input);
                }
                let changed = self.contained(st, &tool, &input, &verdict);
                if changed.is_some() {
                    st.meta.composed.push(chrono::Utc::now().timestamp_millis());
                    let over = st.meta.composed.len().saturating_sub(20);
                    st.meta.composed.drain(..over);
                }
                let why = match (&changed, &verdict) {
                    (Some((allowed, _)), v) => (!allowed).then_some(if *v == Verdict::Ask(spawn::BUDGET) { spawn::BUDGET } else { containers::ASK }),
                    (None, Verdict::Ask(why)) => Some(*why),
                    _ => None,
                };
                if let (Some(why), false) = (why, self.runtime.capabilities().asks) {
                    // One that is to stop is not asked about, and stops.
                    if st.stopping.is_none() {
                        let (reason, always) = (Some(why.to_string()), changed.map_or(Value::Null, |(_, input)| input));
                        let mut ask = Ask { id, call, item, tool, input: model::cut_all(&input), whole: input, reason, about: None, by: None, can_always: true, always };
                        self.explain(st, &mut ask, why);
                        st.asks.push(ask);
                    }
                    return;
                }
                let go = say(st, match &changed {
                    Some((allowed, input)) => Said::Changed { id: &id, allowed: *allowed, why: why.unwrap_or(containers::ASK), input },
                    None => Said::Gate { id: &id, verdict: &verdict },
                });
                // One a person is asked about waits its turn once they have said yes.
                match line.filter(|_| why.is_none()) {
                    Some(line) => self.queue(st, line, id, call, false, go),
                    None => pass(st, go),
                }
            }
            Heard::Ran { id, call, printed } => {
                tell(st, Said::Heard { id: &id });
                self.shared.heavy.done(&st.meta.session, &call, &printed, Instant::now());
                (self.shared.listed)();
            }
            Heard::Ask(mut ask) => match self.may(st, &ask.tool, &ask.whole) {
                // The hook has refused it, so this is not to come. If it does, no.
                Verdict::No(why) => tell(st, Said::Refuse { id: &ask.id, why }),
                _ if st.stopping.is_some() => {}
                verdict => {
                    // Ours is remembered here, and the rest by the runtime.
                    if let Verdict::Ask(why) = verdict {
                        ask.can_always = true;
                        self.explain(st, &mut ask, why);
                    }
                    st.asks.push(ask);
                }
            },
            Heard::Withdrawn(id) => st.asks.retain(|a| a.id != id),
            Heard::Unsupported(id) => tell(st, Said::Unsupported { id: &id }),
            Heard::Busy(activity) => {
                // Of its own accord as well, when a subagent in the background is done.
                st.turn = true;
                st.going_on = None;
                // While it waits for its sessions, its place is theirs.
                if st.waits == 0 {
                    self.shared.places.claim(&st.meta.session, st.kind());
                    st.activity = Some(activity);
                }
            }
            Heard::Over { stopped, error, of } => {
                let ours = match (&st.owed, of) {
                    (Some(_), Of::Itself) => false,
                    (Some(owed), Of::Messages(names)) => names.contains(owed),
                    _ => true,
                };
                // It was at something of its own when our message came, and that comes
                // next. Unless it is to stop, and then it is not to begin.
                if error.as_deref().is_some_and(|e| self.runtime.forgotten(e)) && self.start_over(st) {
                    return;
                }
                if !ours {
                    if st.stopping.is_none() {
                        return;
                    }
                    self.end_child(st);
                }
                self.over(st, stopped, error);
                self.next(st);
            }
        }
    }

    /// The agent has no such conversation to resume, so it gets the message in a new
    /// one, if there is a message.
    fn start_over(self: &Arc<Self>, st: &mut State) -> bool {
        let first = st.child.as_mut().and_then(|c| c.first.take());
        let (Some(first), true) = (first, st.meta.runtime_session.take().is_some()) else { return false };
        self.end_child(st);
        let text = format!("{} does not have this conversation any more, so the agent goes on without \
            what was said above.", self.runtime.name());
        self.log(st).push(None, Body::Note { text });
        self.launch(st, first);
        true
    }

    /// Process `number` is gone, and `why` if it can be said.
    fn ended(self: &Arc<Self>, number: u64, why: String) {
        self.with(|st| {
            if st.child.as_ref().is_none_or(|c| c.number != number) {
                return;
            }
            let waited = st.waits_for().is_some();
            st.child = None;
            self.shared.heavy.forget(&st.meta.session, Instant::now());
            let busy = st.shown() != st.meta.state;
            // Nothing wakes it any more, and what it works for is to know.
            st.rested |= waited && (st.meta.work.is_some() || st.meta.role.is_some());
            if st.turn {
                self.over(st, false, Some(why));
                self.next(st);
            } else if busy {
                self.fail(st, why);
            }
            self.log(st).cut_off(false);
        })
    }

    /// Let go on what only waited because its tree had used what it may, or its sessions
    /// had written to each other as often as they may, once a person has said in another of its sessions that they go on. What the runtime may have
    /// rules of the person's about is still asked, as the ordinary question it now is.
    fn go_on(&self) {
        let waits = {
            let st = lock(&self.state);
            st.asks.iter().filter(|a| matches!(a.about, Some(About::Budget | About::Messages)))
                .find_map(|a| Some((a.id.clone(), self.may(&st, &a.tool, &a.whole))).filter(|(_, v)| !matches!(v, Verdict::Ask(spawn::BUDGET | spawn::MESSAGES))))
        };
        match waits {
            Some((id, Verdict::Yes)) => drop(self.answer(&id, Reply { allow: true, ..Reply::default() })),
            Some((id, _)) => self.with(|st| st.asks.iter_mut().filter(|a| a.id == id).for_each(|a| (a.reason, a.about) = (None, None))),
            None => {}
        }
    }

    fn tend(self: &Arc<Self>, now: Instant) {
        let late = |since: Instant, limit| now.saturating_duration_since(since) > limit;
        self.go_on();
        let mut st = lock(&self.state);
        let ms = chrono::Utc::now().timestamp_millis();
        // A little later, so that they have.
        if st.meta.until.is_some_and(|until| ms > until + RENEWING) && !st.turn && self.may_work(&st).is_ok() {
            self.begin(&mut st, "The limits have renewed. Go on with what you were at.".into(), Body::Note { text: "The limits have renewed.".into() });
            self.settle(&mut st, true);
        }
        if st.stopping.is_some_and(|since| late(since, STOPPING)) {
            self.end_child(&mut st);
            self.over(&mut st, true, None);
            self.next(&mut st);
            self.settle(&mut st, true);
        } else if st.going_on.is_some_and(|since| late(since, GOING_ON)) {
            st.going_on = None;
            // What it works for was not told while this went on.
            st.rested |= st.meta.work.is_some() || st.meta.role.is_some();
            self.settle(&mut st, true);
        } else if st.waits_for().is_some() && late(st.idle, WAITED_FOR) {
            self.end_child(&mut st);
            st.rested |= st.meta.work.is_some() || st.meta.role.is_some();
            self.settle(&mut st, true);
        } else if st.child.is_some() && st.shown() == st.meta.state && late(st.idle, UNUSED) {
            self.end_child(&mut st);
        }
    }
}

/// What allowing something for the rest of the conversation covers: a tool, or any that
/// writes files, where it asks for the same reason.
fn permit(tool: &str, why: &str) -> String {
    let tool = if task::EDITS.contains(&tool) { "Edit" } else { tool };
    format!("{tool}: {why}")
}

/// The machine's queue does not let it run.
fn turn_away(st: &mut State, asked: &heavy::Asked, why: &str) {
    let id = &asked.request;
    tell(st, if asked.asked { Said::Refuse { id, why } } else { Said::Deny { id, why } });
}

fn say(st: &mut State, said: Said) -> Vec<Value> {
    st.link.as_mut().map(|l| l.say(said)).unwrap_or_default()
}

fn pass(st: &State, messages: Vec<Value>) {
    if let Some(child) = &st.child {
        messages.into_iter().for_each(|m| child.tell(m));
    }
}

fn tell(st: &mut State, said: Said) {
    let messages = say(st, said);
    pass(st, messages);
}

fn role_of(meta: &Meta) -> Option<crate::work::roles::Role> {
    if meta.pool { Some(crate::work::roles::Role::Lead) } else { meta.role }
}

fn take_queued(st: &mut State, id: &str) -> Result<Queued, WireError> {
    let at = st.meta.queue.iter().position(|q| q.id == id).ok_or_else(|| failed("it has been sent already"))?;
    let queued = st.meta.queue.remove(at);
    st.meta.held &= !st.meta.queue.is_empty();
    Ok(queued)
}

/// Losing the record is no reason to lose the conversation.
fn warn(saved: std::io::Result<()>) {
    if let Err(e) = saved {
        eprintln!("warning: could not write a conversation down ({e})");
    }
}
