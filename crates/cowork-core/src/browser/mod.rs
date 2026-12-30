//! A browser on the machine the sessions run on (ADR-0022).
//!
//! It opens what that machine reaches: a dev server on its `localhost`, an internal
//! site. Each project has a Chromium of its own, with a profile of its own, so a
//! sign-in in one is none in another, and what is in it never leaves the machine.
//!
//! The tabs are the project's and not the client's: they are kept in `tabs.json`, and
//! one that is not looked at costs nothing once the browser has gone to rest. A
//! project nobody looks at for [`REST`] has no Chromium process. What a page had in
//! its fields is lost with that; who is signed in is not.
//!
//! | file | what is in it |
//! |---|---|
//! | [`program`] | which Chromium runs, getting one, starting it |
//! | [`cdp`] | speaking with it |
//! | [`view`] | one client looking at one tab, over a connection of its own |
//! | [`flow`] | how many pictures that connection takes |
//! | [`hands`] | an agent at a tab, and what it may do there |
//! | [`address`] | what a person types for an address |

pub mod address;
mod cdp;
mod flow;
mod hands;
mod point;
pub mod program;
mod view;

use cdp::Cdp;
pub use hands::{tools as agent_tools, Did, May, TOLD as TOLD_AGENT};
use program::Program;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};
use tokio::sync::{broadcast, oneshot};

/// How long a browser is kept that nobody looks at.
const REST: Duration = Duration::from_secs(30 * 60);
/// How long one has to come for the tab it asked to look at.
const COME: Duration = Duration::from_secs(60);
/// As many tabs as a project keeps.
const TABS: usize = 50;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Tab {
    pub id: String,
    pub url: String,
    #[serde(default)]
    pub title: String,
}

/// What a client is told of a project's browser.
#[derive(Debug, Serialize)]
pub struct State {
    pub program: Program,
    pub tabs: Vec<Shown>,
    pub running: bool,
}

#[derive(Debug, Serialize)]
pub struct Shown {
    #[serde(flatten)]
    pub tab: Tab,
    /// The session whose agent is at it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
}

/// Where to look at a tab: a port of this machine's `localhost`, and what is said there
/// to be let in, once.
#[derive(Debug, Serialize)]
pub struct Door {
    pub port: u16,
    pub key: String,
}

/// Something that concerns whoever looks at a tab and is not of that tab.
#[derive(Debug, Clone)]
enum Aside {
    /// A tab was opened by a page in another.
    Opened { by: String, tab: String },
    Titled { tab: String, title: String },
    Download(Value),
}

type Expected = (Instant, Arc<Own>, String);

/// A Chromium that runs.
struct Run {
    cdp: Arc<Cdp>,
    /// The title a tab is captured by. It cannot be guessed, so no page captures one.
    capture: String,
    density: f64,
    /// Chromium's name for each tab that is open in it. The rest are only remembered.
    targets: Mutex<HashMap<String, String>>,
    capturing: tokio::sync::Mutex<()>,
    /// The tabs an agent has had hold of.
    pages: Mutex<HashMap<String, Arc<hands::Page>>>,
    aside: broadcast::Sender<Aside>,
    /// Who looks at each tab. Letting go of one is what ends it.
    lookers: Mutex<HashMap<String, (u64, oneshot::Sender<()>)>>,
    child: Mutex<Option<tokio::process::Child>>,
}

/// What one that comes for a tab is given.
struct Looked {
    run: Arc<Run>,
    tab: String,
    target: String,
    /// Said when somebody else looks at the tab, or it is closed.
    left: oneshot::Receiver<()>,
    uploads: PathBuf,
}

/// A project's browser.
struct Own {
    workspace: String,
    dir: PathBuf,
    now: Mutex<Now>,
    starting: tokio::sync::Mutex<()>,
}

struct Now {
    tabs: Vec<Tab>,
    run: Option<Arc<Run>>,
    /// Those that end with the browser, for as long as this process lives: one that
    /// went to rest by itself is not to sign anybody out.
    cookies: Vec<Value>,
    used: Instant,
}

pub struct Browsers {
    dir: PathBuf,
    changed: Box<dyn Fn(&str) + Send + Sync>,
    all: Mutex<HashMap<String, Arc<Own>>>,
    /// The download of a Chromium, while it goes on or after it has failed.
    getting: Mutex<Option<Program>>,
    port: tokio::sync::OnceCell<u16>,
    /// Who is let in by which key: when it was given, and to what tab.
    expected: Mutex<HashMap<String, Expected>>,
    /// What each conversation's agent may do, and where it is.
    hands: Mutex<HashMap<String, hands::Hand>>,
    /// How dense the screen is that was last looked at a tab on.
    density: Mutex<f64>,
    /// For an agent, who comes on a thread of its own.
    runtime: Option<tokio::runtime::Handle>,
    /// Another program to run, for the tests.
    program: Option<PathBuf>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

fn secret() -> String {
    let mut bytes = [0u8; 24];
    getrandom::fill(&mut bytes).expect("the system gives random bytes");
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

impl Browsers {
    /// Under `dir`, which is this machine's own. `changed` is told of a project whose
    /// tabs are not what they were, or `""` for what concerns them all.
    pub fn open(dir: PathBuf, changed: impl Fn(&str) + Send + Sync + 'static) -> Arc<Browsers> {
        Browsers::with(dir, changed, None)
    }

    fn with(dir: PathBuf, changed: impl Fn(&str) + Send + Sync + 'static, program: Option<PathBuf>) -> Arc<Browsers> {
        Arc::new(Browsers {
            dir, changed: Box::new(changed), all: Mutex::default(), getting: Mutex::default(), port: Default::default(), expected: Mutex::default(), program,
            hands: Mutex::default(), density: Mutex::new(1.0), runtime: tokio::runtime::Handle::try_current().ok(),
        })
    }

    fn of(&self, workspace: &str) -> Result<Arc<Own>, String> {
        // It is the name of a directory.
        if workspace.is_empty() || !workspace.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
            return Err("There is no such project.".into());
        }
        let mut all = lock(&self.all);
        Ok(all.entry(workspace.into()).or_insert_with(|| {
            let dir = self.dir.join(workspace);
            let tabs = std::fs::read(dir.join("tabs.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
            Arc::new(Own { workspace: workspace.into(), dir, now: Mutex::new(Now { tabs, run: None, cookies: Vec::new(), used: Instant::now() }), starting: Default::default() })
        }).clone())
    }

    fn found(&self) -> Option<PathBuf> {
        self.program.clone().or_else(|| program::find(&self.dir))
    }

    pub fn state(&self, workspace: &str) -> Result<State, String> {
        let own = self.of(workspace)?;
        let getting = lock(&self.getting).clone();
        let program = match getting {
            Some(going @ Program::Downloading { .. }) => going,
            _ if self.found().is_some() => Program::Ready,
            Some(failed) => failed,
            None => Program::Missing,
        };
        let users = self.users(workspace);
        let now = lock(&own.now);
        let tabs = now.tabs.iter().map(|t| Shown { tab: t.clone(), agent: users.iter().find(|(at, _)| *at == t.id).map(|(_, s)| s.clone()) }).collect();
        Ok(State { program, tabs, running: now.run.is_some() })
    }

    /// Download a Chromium, because a person said so. Goes on by itself.
    pub fn get_program(self: &Arc<Self>) -> Result<(), String> {
        {
            let mut getting = lock(&self.getting);
            if matches!(*getting, Some(Program::Downloading { .. })) {
                return Ok(());
            }
            *getting = Some(Program::Downloading { done: 0, total: 0 });
        }
        (self.changed)("");
        let me = self.clone();
        std::thread::spawn(move || {
            let mut told = 0;
            let told = Mutex::new(&mut told);
            let came = program::download(&me.dir, |done, total| {
                *lock(&me.getting) = Some(Program::Downloading { done, total });
                // Every hundredth is as often as anyone sees.
                let part = (done * 100).checked_div(total).unwrap_or(done >> 22);
                let mut told = lock(&told);
                if part != **told {
                    **told = part;
                    (me.changed)("");
                }
            });
            *lock(&me.getting) = came.err().map(|why| Program::Failed { why });
            (me.changed)("");
        });
        Ok(())
    }

    /// One more tab, after the others. It is opened once somebody looks at it.
    pub fn add(&self, workspace: &str, typed: &str) -> Result<Tab, String> {
        let own = self.of(workspace)?;
        let url = if typed.trim().is_empty() { "about:blank".into() } else { address::read(typed)? };
        let tab = Tab { id: ulid::Ulid::generate().to_string(), url, title: String::new() };
        {
            let mut now = lock(&own.now);
            if now.tabs.len() >= TABS {
                return Err(format!("A project keeps {TABS} tabs. Close one first."));
            }
            now.tabs.push(tab.clone());
            own.save(&now);
        }
        (self.changed)(workspace);
        Ok(tab)
    }

    pub fn close(&self, workspace: &str, tab: &str) -> Result<(), String> {
        let own = self.of(workspace)?;
        if let Some((run, target)) = own.forget(tab) {
            drop(run.cdp.ask("", "Target.closeTarget", json!({ "targetId": target })));
        }
        (self.changed)(workspace);
        Ok(())
    }

    /// Have a tab ready to be looked at, starting the browser if it rests. `density` is
    /// how many pixels the client's screen has to each of a page's; it is the browser's
    /// for as long as that runs.
    pub async fn look(self: &Arc<Self>, workspace: &str, tab: &str, density: f64) -> Result<Door, String> {
        let own = self.of(workspace)?;
        if !lock(&own.now).tabs.iter().any(|t| t.id == tab) {
            return Err("That tab is closed.".into());
        }
        *lock(&self.density) = density;
        let run = self.run(&own, density).await?;
        own.target(&run, tab).await?;
        let port = *self.port.get_or_try_init(|| self.clone().listen()).await?;
        let key = secret();
        let mut expected = lock(&self.expected);
        expected.retain(|_, (since, ..)| since.elapsed() < COME);
        expected.insert(key.clone(), (Instant::now(), own, tab.into()));
        Ok(Door { port, key })
    }

    async fn run(self: &Arc<Self>, own: &Arc<Own>, density: f64) -> Result<Arc<Run>, String> {
        let _alone = own.starting.lock().await;
        {
            let mut now = lock(&own.now);
            now.used = Instant::now();
            if let Some(run) = now.run.as_ref().filter(|r| !r.cdp.is_over()) {
                return Ok(run.clone());
            }
        }
        let program = self.found().ok_or("There is no Chrome or Chromium on this machine.")?;
        let density = if density.is_finite() { density.clamp(1.0, 3.0) } else { 1.0 };
        let capture = format!("deck-{}", secret());
        let started = program::start(&program, &own.dir.join("profile"), density, &capture).await?;
        let cdp = started.cdp;
        let said = cdp.hear("");
        let cookies = lock(&own.now).cookies.clone();
        if !cookies.is_empty() {
            // One that is refused is a sign-in asked for again, and no more.
            let _ = cdp.ask("", "Storage.setCookies", json!({ "cookies": cookies })).await;
        }
        cdp.ask("", "Target.setDiscoverTargets", json!({ "discover": true })).await?;
        // Left to itself it would write over a file of the same name, so it writes here
        // under names of its own, and each is put among the person's once it is whole.
        let coming = own.dir.join("downloads");
        let _ = cdp.ask("", "Browser.setDownloadBehavior", json!({ "behavior": "allowAndName", "downloadPath": coming, "eventsEnabled": true })).await;
        let run = Arc::new(Run {
            cdp, capture, density, targets: Mutex::default(), capturing: Default::default(), pages: Mutex::default(), aside: broadcast::channel(64).0,
            lookers: Mutex::default(), child: Mutex::new(Some(started.child)),
        });
        lock(&own.now).run = Some(run.clone());
        tokio::spawn(self.clone().keep(own.clone(), run.clone(), said, coming));
        (self.changed)(&own.workspace);
        Ok(run)
    }

    /// Follow what a browser says of its tabs until it ends or has rested long enough.
    async fn keep(self: Arc<Self>, own: Arc<Own>, run: Arc<Run>, mut said: tokio::sync::mpsc::UnboundedReceiver<cdp::Said>, coming: PathBuf) {
        let mut names = HashMap::new();
        let (mut look, mut aside) = (tokio::time::interval(Duration::from_secs(30)), run.aside.subscribe());
        loop {
            tokio::select! {
                heard = said.recv() => {
                    let Some((method, p)) = heard else { break };
                    if method.starts_with("Browser.download") {
                        match download(&method, &p, &mut names) {
                            Some(v) if v["state"] == "completed" => {
                                let (run, coming) = (run.clone(), coming.clone());
                                tokio::task::spawn_blocking(move || { let _ = run.aside.send(Aside::Download(settled(v, &coming, &downloads()))); });
                            }
                            Some(v) => { let _ = run.aside.send(Aside::Download(v)); }
                            None => {}
                        }
                    } else if own.heard(&run, &method, &p) {
                        (self.changed)(&own.workspace);
                    }
                }
                Ok(what) = aside.recv() => if let Aside::Titled { tab, title } = what {
                    if own.titled(&run, &tab, &title) {
                        (self.changed)(&own.workspace);
                    }
                },
                _ = look.tick() => {
                    let rested = {
                        let mut now = lock(&own.now);
                        if !lock(&run.lookers).is_empty() || !names.is_empty() {
                            now.used = Instant::now();
                        }
                        now.used.elapsed() > REST
                    };
                    if rested {
                        own.stop().await;
                        break;
                    }
                }
            }
        }
        let mut now = lock(&own.now);
        if now.run.as_ref().is_some_and(|r| Arc::ptr_eq(r, &run)) {
            now.run = None;
        }
        drop(now);
        (self.changed)(&own.workspace);
    }

    /// Where those who look at tabs come, each with the key it was given.
    async fn listen(self: Arc<Self>) -> Result<u16, String> {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.map_err(|e| format!("Could not listen on this machine ({e})."))?;
        let port = listener.local_addr().map_err(|e| e.to_string())?.port();
        // Weak, or it would hold itself for ever.
        let me = Arc::downgrade(&self);
        tokio::spawn(async move {
            loop {
                let Ok((tcp, _)) = listener.accept().await else {
                    tokio::time::sleep(Duration::from_secs(1)).await;
                    continue;
                };
                let Some(me) = me.upgrade() else { return };
                tokio::spawn(async move {
                    let _ = tcp.set_nodelay(true);
                    let server = tokio_websockets::ServerBuilder::new();
                    let come = server.accept(tcp);
                    let Ok(Ok((request, socket))) = tokio::time::timeout(Duration::from_secs(10), come).await else { return };
                    let key = request.uri().query().and_then(|q| q.strip_prefix("key=")).unwrap_or_default();
                    // Whoever has no key learns nothing, not even that.
                    let Some((since, own, tab)) = lock(&me.expected).remove(key) else { return };
                    if since.elapsed() < COME {
                        own.show(socket, tab).await;
                    }
                });
            }
        });
        Ok(port)
    }

    /// Close a project's browser and leave its tabs.
    pub async fn stop(&self, workspace: &str) -> Result<(), String> {
        self.of(workspace)?.stop().await;
        (self.changed)(workspace);
        Ok(())
    }

    /// Close them all, before the process ends.
    pub async fn stop_all(&self) {
        let all: Vec<_> = lock(&self.all).values().cloned().collect();
        futures_util::future::join_all(all.iter().map(|own| own.stop())).await;
    }

    /// A project is gone, and its tabs, profile and sign-ins go with it.
    pub async fn forget(&self, workspace: &str) {
        let Ok(own) = self.of(workspace) else { return };
        own.stop().await;
        lock(&self.all).remove(workspace);
        let _ = std::fs::remove_dir_all(&own.dir);
    }
}

impl Own {
    fn save(&self, now: &Now) {
        // Without it the tabs are only there until the daemon ends.
        let kept = std::fs::create_dir_all(&self.dir).and_then(|()| std::fs::write(self.dir.join("tabs.json"), serde_json::to_vec(&now.tabs).unwrap_or_default()));
        if let Err(e) = kept {
            eprintln!("warning: could not keep the tabs of {} ({e})", self.workspace);
        }
    }

    /// Take a tab off the list, and where it is in the browser.
    fn forget(&self, tab: &str) -> Option<(Arc<Run>, String)> {
        let mut now = lock(&self.now);
        now.tabs.retain(|t| t.id != tab);
        self.save(&now);
        let run = now.run.clone()?;
        lock(&run.lookers).remove(tab);
        lock(&run.pages).remove(tab);
        let target = lock(&run.targets).remove(tab)?;
        Some((run, target))
    }

    /// Open a tab in the browser, if it is not open there.
    async fn target(&self, run: &Run, tab: &str) -> Result<String, String> {
        if let Some(target) = lock(&run.targets).get(tab) {
            return Ok(target.clone());
        }
        let _alone = self.starting.lock().await;
        if let Some(target) = lock(&run.targets).get(tab) {
            return Ok(target.clone());
        }
        let url = lock(&self.now).tabs.iter().find(|t| t.id == tab).map(|t| t.url.clone()).ok_or("That tab is closed.")?;
        // In a window of its own, or it would not be drawn while another is in front.
        let made = run.cdp.ask("", "Target.createTarget", json!({ "url": url, "newWindow": true })).await?;
        let target = made["targetId"].as_str().ok_or("The browser did not open the tab.")?.to_string();
        lock(&run.targets).insert(tab.into(), target.clone());
        // What it said of itself before it was known as this tab went past.
        if let Ok(said) = run.cdp.ask("", "Target.getTargetInfo", json!({ "targetId": target })).await {
            self.heard(run, "Target.targetInfoChanged", &said);
        }
        Ok(target)
    }

    fn titled(&self, run: &Run, tab: &str, title: &str) -> bool {
        let mut now = lock(&self.now);
        let Some(tab) = now.tabs.iter_mut().find(|t| t.id == tab) else { return false };
        let title: String = title.chars().take(300).collect();
        // While it begins to be captured it goes by another.
        if title == run.capture || tab.title == title {
            return false;
        }
        tab.title = title;
        self.save(&now);
        true
    }

    /// What the browser says of its tabs. Whether that changed the list.
    fn heard(&self, run: &Run, method: &str, p: &Value) -> bool {
        let info = &p["targetInfo"];
        let known = |target: &Value| target.as_str().and_then(|t| lock(&run.targets).iter().find(|(_, is)| *is == t).map(|(tab, _)| tab.clone()));
        match method {
            // Only those a page opened. The deck's own are known before they are asked for.
            "Target.targetCreated" if info["type"] == "page" => {
                let (Some(by), Some(target)) = (known(&info["openerId"]), info["targetId"].as_str()) else { return false };
                let tab = Tab { id: ulid::Ulid::generate().to_string(), url: info["url"].as_str().filter(|u| !u.is_empty()).unwrap_or("about:blank").into(), title: String::new() };
                lock(&run.targets).insert(tab.id.clone(), target.into());
                let mut now = lock(&self.now);
                if now.tabs.len() >= TABS {
                    drop(now);
                    lock(&run.targets).remove(&tab.id);
                    drop(run.cdp.ask("", "Target.closeTarget", json!({ "targetId": target })));
                    return false;
                }
                let at = now.tabs.iter().position(|t| t.id == by).map_or(now.tabs.len(), |i| i + 1);
                let id = tab.id.clone();
                now.tabs.insert(at, tab);
                self.save(&now);
                let _ = run.aside.send(Aside::Opened { by, tab: id });
                true
            }
            "Target.targetInfoChanged" => {
                let Some(id) = known(&info["targetId"]) else { return false };
                let (url, title) = (info["url"].as_str().unwrap_or_default(), info["title"].as_str().unwrap_or_default());
                let titled = self.titled(run, &id, title);
                let mut now = lock(&self.now);
                let Some(tab) = now.tabs.iter_mut().find(|t| t.id == id).filter(|t| !url.is_empty() && t.url != url) else { return titled };
                tab.url = url.into();
                self.save(&now);
                true
            }
            "Target.targetDestroyed" => {
                let Some(id) = known(&p["targetId"]) else { return false };
                lock(&run.targets).remove(&id);
                // The browser closes them all when it is closed, and they stay the project's.
                if run.is_ending() {
                    return false;
                }
                self.forget(&id);
                true
            }
            _ => false,
        }
    }

    /// Show a tab to who came for it, in place of whoever looked at it before.
    async fn show(self: Arc<Self>, socket: tokio_websockets::WebSocketStream<tokio::net::TcpStream>, tab: String) {
        let Some(run) = lock(&self.now).run.clone() else { return };
        let Ok(target) = self.target(&run, &tab).await else { return };
        static LAST: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let me = LAST.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let (end, left) = oneshot::channel();
        lock(&run.lookers).insert(tab.clone(), (me, end));
        view::serve(socket, Looked { run: run.clone(), tab: tab.clone(), target, left, uploads: self.dir.join("uploads") }).await;
        let mut lookers = lock(&run.lookers);
        if lookers.get(&tab).is_some_and(|(is, _)| *is == me) {
            lookers.remove(&tab);
        }
        drop(lookers);
        lock(&self.now).used = Instant::now();
    }

    /// Close the browser so that it keeps what it should, and the tabs stay.
    async fn stop(&self) {
        let _alone = self.starting.lock().await;
        let Some(run) = lock(&self.now).run.take() else { return };
        let child = lock(&run.child).take();
        if let Ok(Ok(said)) = tokio::time::timeout(Duration::from_secs(3), run.cdp.ask("", "Storage.getCookies", json!({}))).await {
            lock(&self.now).cookies = passing(&said["cookies"]);
        }
        lock(&run.targets).clear();
        lock(&run.lookers).clear();
        drop(run.cdp.ask("", "Browser.close", json!({})));
        if let Some(mut child) = child {
            if tokio::time::timeout(Duration::from_secs(5), child.wait()).await.is_err() {
                let _ = child.kill().await;
            }
        }
        for passing in ["uploads", "downloads"] {
            let _ = std::fs::remove_dir_all(self.dir.join(passing));
        }
    }
}

impl Run {
    /// Its process was taken to be waited for.
    fn is_ending(&self) -> bool {
        lock(&self.child).is_none()
    }
}

/// The cookies that end with the browser, as they are given back to it.
fn passing(all: &Value) -> Vec<Value> {
    all.as_array().into_iter().flatten().filter(|c| c["session"] == true).map(|c| {
        let mut c = c.clone();
        if let Some(c) = c.as_object_mut() {
            for told in ["session", "size", "expires"] {
                c.remove(told);
            }
        }
        c
    }).collect()
}

/// Where the person of this machine keeps what they download.
fn downloads() -> PathBuf {
    let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
    let config = std::env::var_os("XDG_CONFIG_HOME").map_or_else(|| home.join(".config"), PathBuf::from);
    let named = std::fs::read_to_string(config.join("user-dirs.dirs")).ok().and_then(|all| named_downloads(&all, &home));
    let dir = named.unwrap_or_else(|| home.join("Downloads"));
    let _ = std::fs::create_dir_all(&dir);
    dir
}

fn named_downloads(all: &str, home: &Path) -> Option<PathBuf> {
    let value = all.lines().find_map(|l| l.trim().strip_prefix("XDG_DOWNLOAD_DIR="))?.trim().trim_matches('"');
    match value.strip_prefix("$HOME") {
        // Set to the home itself, it means there is none.
        Some(rest) => Some(rest.trim_matches('/')).filter(|r| !r.is_empty()).map(|r| home.join(r)),
        None => Some(PathBuf::from(value)).filter(|p| p.is_absolute()),
    }
}

/// What is said of a download, for whoever looks. `None` for what nobody needs to hear.
fn download(method: &str, p: &Value, names: &mut HashMap<String, (String, Value)>) -> Option<Value> {
    let id = p["guid"].as_str()?;
    if method == "Browser.downloadWillBegin" {
        let name = p["suggestedFilename"].as_str().unwrap_or("download").to_string();
        names.insert(id.into(), (name.clone(), Value::Null));
        return Some(json!({ "t": "download", "id": id, "name": name, "done": 0, "total": 0, "state": "inProgress" }));
    }
    let (name, had) = names.get_mut(id)?;
    let (name, state) = (name.clone(), p["state"].as_str()?);
    // It says the same several times over.
    if state == "inProgress" && std::mem::replace(had, p["receivedBytes"].clone()) == p["receivedBytes"] {
        return None;
    }
    if state != "inProgress" {
        names.remove(id);
    }
    Some(json!({ "t": "download", "id": id, "name": name, "done": p["receivedBytes"], "total": p["totalBytes"], "state": state }))
}

/// `said` of a download that is whole, once it is where the person looks for it.
fn settled(mut said: Value, coming: &Path, dir: &Path) -> Value {
    let from = coming.join(view::name_of(said["id"].as_str().unwrap_or_default()));
    match put(&from, dir, &view::name_of(said["name"].as_str().unwrap_or_default())) {
        Ok(path) => said["path"] = json!(path),
        Err(why) => {
            said["state"] = json!("failed");
            said["why"] = json!(format!("It could not be put in {} ({why}).", dir.display()));
        }
    }
    said
}

/// Move a file into `dir`, under another name if there is one of this name already.
fn put(from: &Path, dir: &Path, name: &str) -> std::io::Result<PathBuf> {
    let (stem, end) = match name.rfind('.') {
        Some(at) if at > 0 => name.split_at(at),
        _ => (name, ""),
    };
    for n in 0..10_000 {
        let to = dir.join(if n == 0 { name.to_string() } else { format!("{stem} ({n}){end}") });
        // Taken before anything is moved, since a move writes over what is there.
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&to) {
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
        // It may be on another disk.
        let moved = std::fs::rename(from, &to).or_else(|_| std::fs::copy(from, &to).map(|_| { let _ = std::fs::remove_file(from); }));
        return match moved {
            Ok(()) => Ok(to),
            Err(e) => {
                let _ = std::fs::remove_file(&to);
                Err(e)
            }
        };
    }
    Err(std::io::ErrorKind::AlreadyExists.into())
}

#[cfg(test)]
mod tests;
