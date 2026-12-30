//! Bringing this machine up to date, asked for from any window that reaches it: the deck
//! itself and the agents (ADR-0040).
//!
//! The release is downloaded and unpacked first, while everything goes on. Then it waits
//! for a moment in which nobody works, unless the person does not want to wait, and the
//! daemon goes on as the new program: in the same process, so that whoever started it,
//! systemd or launchd or nobody, has nothing to do with it.

pub mod agents;
pub mod release;

use agents::Has;
use release::{newer, Home, Release, Source};
use serde::Serialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// How long what was looked up is good for, unless somebody asks to look again.
const GOOD: Duration = Duration::from_secs(60 * 60);

/// How often it is looked whether anybody still works.
const LOOK: Duration = Duration::from_secs(3);

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Stage {
    Downloading,
    /// For those at work to finish.
    Waiting,
    Starting,
}

#[derive(Clone, Debug, Serialize)]
pub struct Going {
    to: String,
    stage: Stage,
    #[serde(skip)]
    now: bool,
    #[serde(skip)]
    stop: bool,
}

#[derive(Debug, Serialize)]
pub struct Deck {
    version: &'static str,
    /// The newest one, if there is a newer one.
    latest: Option<String>,
    going: Option<Going>,
    problem: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct Said {
    deck: Deck,
    agents: Vec<Has>,
}

#[derive(Default)]
struct State {
    release: Option<(Instant, Result<Release, String>)>,
    newest: HashMap<&'static str, (Instant, Option<String>)>,
    going: Option<Going>,
    problem: Option<String>,
    /// The agents that are being updated, and why one was not.
    busy: Vec<&'static str>,
    problems: HashMap<&'static str, String>,
}

/// Who can say whether anybody works, and let the daemon go.
pub trait Quiet: Send + Sync + 'static {
    /// Take on nothing more, if nobody works or if it is to be `now`. False if somebody does.
    fn close(&self, now: bool) -> bool;
    /// It does not go after all.
    fn open(&self);
    /// Stop, and go on as this program.
    fn go_on_as(&self, program: PathBuf);
}

pub struct Updates {
    source: Source,
    home: Option<Home>,
    state: Mutex<State>,
}

impl Updates {
    /// Of the daemon of `dir`. Made at its start: later its own program may have been
    /// replaced, and nobody could say where it was.
    pub fn of(dir: &Path) -> Arc<Updates> {
        Arc::new(Updates { source: Source::default(), home: Home::of(dir), state: Mutex::default() })
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn release(&self, look: bool) -> Result<Release, String> {
        if let Some((at, said)) = &self.state().release {
            if !look && said.is_ok() && at.elapsed() < GOOD {
                return said.clone();
            }
        }
        let said = self.source.newest();
        self.state().release = Some((Instant::now(), said.clone()));
        said
    }

    /// What this machine has and what there is. It asks the network, at most once an hour
    /// or when it is to `look`.
    pub fn read(&self, look: bool) -> Said {
        std::thread::scope(|s| {
            let release = s.spawn(|| self.release(look));
            let agents: Vec<_> = agents::ALL.iter().map(|a| s.spawn(move || self.has(a, look))).collect();
            let agents = agents.into_iter().filter_map(|a| a.join().ok()).collect();
            let release = release.join().unwrap_or_else(|_| Err("The newest release could not be looked up.".into()));
            let state = self.state();
            let version = crate::version();
            Said {
                deck: Deck {
                    version, going: state.going.clone(),
                    // Being offline is said only to somebody who asked to look.
                    problem: state.problem.clone().or_else(|| release.as_ref().err().filter(|_| look).cloned()),
                    latest: release.ok().map(|r| r.version).filter(|v| newer(v, version)),
                },
                agents,
            }
        })
    }

    fn has(&self, a: &agents::Program, look: bool) -> Has {
        let version = a.version();
        let known = self.state().newest.get(a.id).filter(|(at, v)| !look && v.is_some() && at.elapsed() < GOOD).map(|(_, v)| v.clone());
        let newest = known.unwrap_or_else(|| {
            let newest = version.as_ref().and_then(|_| a.newest());
            self.state().newest.insert(a.id, (Instant::now(), newest.clone()));
            newest
        });
        let state = self.state();
        let latest = newest.filter(|n| version.as_ref().is_some_and(|v| newer(n, v)));
        Has { id: a.id, name: a.name, latest, version, busy: state.busy.contains(&a.id), problem: state.problems.get(a.id).cloned() }
    }

    /// Update an agent, on a thread of its own. Nothing if that is going on.
    pub fn agent(self: &Arc<Self>, id: &str) -> Result<(), String> {
        let a = agents::ALL.iter().find(|a| a.id == id).ok_or("There is no such agent.")?;
        let mut state = self.state();
        if state.busy.contains(&a.id) {
            return Ok(());
        }
        state.busy.push(a.id);
        state.problems.remove(a.id);
        drop(state);
        let this = self.clone();
        std::thread::spawn(move || {
            let done = std::panic::catch_unwind(|| a.update()).unwrap_or_else(|_| Err("It could not be updated.".into()));
            let mut state = this.state();
            state.busy.retain(|b| *b != a.id);
            if let Err(why) = done {
                eprintln!("warning: {why}");
                state.problems.insert(a.id, why);
            }
        });
        Ok(())
    }

    /// Update the deck, on a thread of its own. `now`: without waiting for those at work,
    /// which may also be said later.
    pub fn deck(self: &Arc<Self>, now: bool, quiet: Arc<impl Quiet>) -> Result<(), String> {
        if let Some(going) = &mut self.state().going {
            going.now |= now;
            going.stop = false;
            return Ok(());
        }
        let home = self.home.as_ref().ok_or("It is not known where this one is installed.")?;
        let release = self.release(true)?;
        if !newer(&release.version, crate::version()) {
            return Err("There is no newer version.".into());
        }
        let room = home.room()?;
        let mut state = self.state();
        if state.going.is_some() {
            return Ok(());
        }
        state.problem = None;
        state.going = Some(Going { to: release.version.clone(), stage: Stage::Downloading, now, stop: false });
        drop(state);
        let this = self.clone();
        std::thread::spawn(move || {
            let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| this.replace(&release, &room, &*quiet)))
                .unwrap_or_else(|_| Err("It could not be updated.".into()));
            if !matches!(done, Ok(true)) {
                let _ = std::fs::remove_dir_all(&room);
                let mut state = this.state();
                state.going = None;
                state.problem = done.err().inspect(|why| eprintln!("warning: {why}"));
            }
        });
        Ok(())
    }

    /// Not any more, while it still waits.
    pub fn leave(&self) {
        let mut state = self.state();
        state.problem = None;
        if let Some(going) = &mut state.going {
            going.stop = true;
        }
    }

    /// True once the daemon is on its way to being the new one, false if it was left.
    fn replace(&self, release: &Release, room: &Path, quiet: &impl Quiet) -> Result<bool, String> {
        self.source.fetch(release, room)?;
        loop {
            let (now, stop) = match &mut self.state().going {
                Some(g) => {
                    g.stage = Stage::Waiting;
                    (g.now, g.stop)
                }
                None => return Ok(false),
            };
            if stop {
                return Ok(false);
            }
            if quiet.close(now) {
                break;
            }
            std::thread::sleep(LOOK);
        }
        if let Some(g) = &mut self.state().going {
            g.stage = Stage::Starting;
        }
        let home = self.home.as_ref().expect("it was asked before");
        match home.take(room, &release.version) {
            Ok(program) => {
                eprintln!("going on as version {}", release.version);
                quiet.go_on_as(program);
                Ok(true)
            }
            Err(why) => {
                quiet.open();
                Err(why)
            }
        }
    }
}
