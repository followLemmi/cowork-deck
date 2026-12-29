//! What every session runs on this machine (ADR-0035): its agent, the commands it
//! started and what is left of them, its containers and its working copy, with what
//! each takes. What nobody here started is told apart, and only told.
//!
//! A process is a session's when it comes of the session's agent, or carries its name
//! in [`crate::procs::SESSION`], as whatever outlives its parent does. A container is
//! its task's by our label, or by the folder Compose ran in. In the project's own
//! folder a person runs Compose as well, so there only what was made right after the
//! session did is taken for its own.

use super::containers::{self, Container};
use super::{failed, lock, Conversations, WireError};
use crate::ports;
use crate::procs::{self, Proc};
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// How long after Compose was started a container may come of it. An image may have to
/// be fetched first.
const COMPOSING: i64 = 30 * 60_000;
/// How long the size of a copy holds.
const MEASURED: Duration = Duration::from_secs(5 * 60);
/// What others run is told of from this much memory, in bytes, and this many at most.
const LARGE: u64 = 200 << 20;
const OTHERS: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum What {
    Agent,
    Command,
    Container,
}

/// One thing a session runs, with whatever came of it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Item {
    /// The number of the process, or the container's id.
    pub id: String,
    pub what: What,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
    pub memory: u64,
    /// Of one processor, in percent.
    pub cpu: f64,
    pub ports: Vec<u16>,
    pub since_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Folder {
    pub path: String,
    /// `None` until it is measured.
    pub bytes: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Of {
    /// One that is gone may have left something.
    pub session: String,
    pub items: Vec<Item>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub folder: Option<Folder>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Other {
    pub name: String,
    pub container: bool,
    pub count: usize,
    pub memory: u64,
    pub cpu: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Disk {
    pub path: String,
    pub total: u64,
    pub left: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Running {
    pub sessions: Vec<Of>,
    pub others: Vec<Other>,
    /// Of all processors together, in percent.
    pub cpu: f64,
    pub cores: usize,
    pub disks: Vec<Disk>,
}

/// When each was measured last, and how large it was.
type Measured = HashMap<String, (Instant, Option<u64>)>;

/// The sizes of folders, measured behind what asks for them.
#[derive(Default, Clone)]
pub struct Sizes(Arc<Mutex<Measured>>);

impl Sizes {
    fn of(&self, path: &str) -> Option<u64> {
        let mut all = lock(&self.0);
        let last = all.get(path).map(|(at, bytes)| (at.elapsed() < MEASURED, *bytes));
        let known = last.and_then(|l| l.1);
        if !last.is_some_and(|l| l.0) {
            all.insert(path.into(), (Instant::now(), known));
            let (sizes, path) = (self.clone(), path.to_string());
            std::thread::spawn(move || {
                let bytes = measure(&path);
                lock(&sizes.0).insert(path, (Instant::now(), bytes));
            });
        }
        known
    }
}

fn measure(path: &str) -> Option<u64> {
    // It says a number even where it could not read all of it.
    let out = std::process::Command::new("du").args(["-skx", path]).stderr(std::process::Stdio::null()).output().ok()?;
    String::from_utf8_lossy(&out.stdout).split_whitespace().next()?.parse::<u64>().ok().map(|k| k * 1024)
}

/// Whom something is attributed to: a conversation, as far as that needs to know it.
struct Who {
    session: String,
    pid: Option<u32>,
    task: Option<String>,
    /// Its task's copy, or what it works in.
    folder: String,
    composed: Vec<i64>,
    /// The first of its task's agents, which the copy is told of with.
    first: bool,
}

/// The processes of each session, each under the one it is stopped with.
fn processes(all: &HashMap<u32, Proc>, who: &[Who]) -> HashMap<String, HashMap<u32, Vec<u32>>> {
    let agents: HashMap<u32, &str> = who.iter().filter_map(|w| Some((w.pid?, w.session.as_str()))).collect();
    let own = std::process::id();
    let mut found: HashMap<String, HashMap<u32, Vec<u32>>> = HashMap::new();
    for (&pid, p) in all {
        // Up to its agent, or as far up as the mark goes.
        let (mut at, mut under, mut top) = (pid, None, pid);
        let mut of = agents.get(&pid).map(|s| s.to_string());
        for _ in 0..64 {
            if of.is_some() || at == own {
                break;
            }
            let Some(parent) = all.get(&at).map(|p| p.parent).filter(|p| *p > 1) else { break };
            if let Some(session) = agents.get(&parent) {
                of = Some(session.to_string());
                // Only what a shell runs was asked for. The rest is how the agent works.
                under = if is_shell(&all[&at].program) { Some(at) } else { Some(parent) };
            } else if p.session.is_some() && all.get(&parent).is_some_and(|q| q.session == p.session) {
                top = parent;
            }
            at = parent;
        }
        if pid == own || at == own && of.is_none() {
            continue;
        }
        let Some(session) = of.or_else(|| p.session.clone()) else { continue };
        found.entry(session).or_default().entry(under.unwrap_or(top)).or_default().push(pid);
    }
    found
}

fn is_shell(program: &str) -> bool {
    matches!(program, "sh" | "bash" | "zsh" | "dash" | "fish")
}

/// What a command is to be called: what the agent asked for, without what its runtime
/// puts around it.
fn name_of(top: u32, all: &HashMap<u32, Proc>) -> String {
    let line = &all[&top].line;
    let asked = line.split_once("eval '").map(|(_, rest)| {
        let rest = rest.replace("'\"'\"'", "\u{0}").replace("'\\''", "\u{0}");
        rest.split('\'').next().unwrap_or_default().replace('\u{0}', "'")
    });
    let name = asked.unwrap_or_else(|| {
        // A shell is named by what it runs, if it runs anything still.
        let inner = procs::tree(top, all).into_iter().find(|p| !is_shell(&all[p].program));
        inner.map_or(line.clone(), |p| all[&p].line.clone())
    });
    name.trim().chars().take(200).collect()
}

fn disks(paths: impl IntoIterator<Item = String>) -> Vec<Disk> {
    let mut seen = HashSet::new();
    paths.into_iter().filter_map(|path| {
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            seen.insert(std::fs::metadata(&path).ok()?.dev()).then_some(())?;
        }
        let c = std::ffi::CString::new(path.clone()).ok()?;
        // Safety: it fills the struct it is given, and says whether it did.
        let said = unsafe {
            let mut said: libc::statvfs = std::mem::zeroed();
            (libc::statvfs(c.as_ptr(), &mut said) == 0).then_some(said)?
        };
        #[allow(clippy::unnecessary_cast)] // They are narrower elsewhere.
        let (unit, total, left) = (said.f_frsize as u64, said.f_blocks as u64, said.f_bavail as u64);
        Some(Disk { path, total: total * unit, left: left * unit })
    }).collect()
}

impl Conversations {
    fn who(&self) -> Vec<Who> {
        self.each().iter().map(|c| {
            let st = lock(&c.state);
            let m = &st.meta;
            let task = m.work.as_ref().map(|w| w.task.clone());
            let copy = task.as_ref().and_then(|t| self.shared.tasks.get(t).ok()).map(|t| t.copy.path);
            Who {
                session: m.session.clone(), pid: st.child.as_ref().and_then(|c| c.pid).map(|p| p as u32), first: m.work.as_ref().is_some_and(|w| w.agent.is_none()),
                task, folder: copy.unwrap_or_else(|| m.cwd.clone()), composed: m.composed.clone(),
            }
        }).collect()
    }

    /// What everybody here runs, and what the machine has left. Takes a few seconds.
    pub fn running(&self) -> Result<Running, WireError> {
        let who = self.who();
        let (all, containers, taken) = std::thread::scope(|s| {
            let (containers, taken) = (s.spawn(containers::list), s.spawn(containers::taken));
            (procs::table(), containers.join().unwrap_or_default(), taken.join().unwrap_or_default())
        });
        let found = processes(&all, &who);
        let mine: HashSet<u32> = found.values().flat_map(|t| t.values().flatten().copied()).collect();
        let mut listens: HashMap<u32, Vec<u16>> = HashMap::new();
        for (pid, l) in ports::sockets(&mine) {
            listens.entry(pid).or_default().push(l.port);
        }
        let mut sessions: HashMap<String, Vec<Item>> = HashMap::new();
        for (session, tops) in &found {
            let agent = who.iter().find(|w| w.session == *session).and_then(|w| w.pid);
            for (&top, pids) in tops {
                let mut ports: Vec<u16> = pids.iter().flat_map(|p| listens.get(p).into_iter().flatten().copied()).collect();
                ports.sort_unstable();
                ports.dedup();
                let is_agent = agent == Some(top);
                sessions.entry(session.clone()).or_default().push(Item {
                    id: top.to_string(), what: if is_agent { What::Agent } else { What::Command },
                    name: if is_agent { all[&top].program.clone() } else { name_of(top, &all) }, image: None,
                    memory: pids.iter().map(|p| all[p].memory).sum(), cpu: pids.iter().map(|p| all[p].cpu).sum(),
                    ports, since_ms: all[&top].since_ms,
                });
            }
        }
        let mut others: Vec<Other> = Vec::new();
        for c in containers.iter().filter(|c| c.running) {
            let (memory, cpu) = taken.get(&c.id).copied().unwrap_or_default();
            match owner(c, &who) {
                Some(session) => sessions.entry(session).or_default().push(Item {
                    id: c.id.clone(), what: What::Container, name: c.name.clone(), image: Some(c.image.clone()), memory, cpu, ports: c.ports.clone(), since_ms: c.since_ms,
                }),
                None => others.push(Other { name: c.name.clone(), container: true, count: 1, memory, cpu }),
            }
        }
        let mut programs: HashMap<&str, Other> = HashMap::new();
        for (_, p) in all.iter().filter(|(pid, p)| !mine.contains(pid) && !p.contained) {
            let of = programs.entry(&p.program).or_insert_with(|| Other { name: p.program.clone(), container: false, count: 0, memory: 0, cpu: 0.0 });
            (of.count, of.memory, of.cpu) = (of.count + 1, of.memory + p.memory, of.cpu + p.cpu);
        }
        others.extend(programs.into_values().filter(|o| o.memory >= LARGE));
        others.sort_by_key(|o| std::cmp::Reverse(o.memory));
        others.truncate(OTHERS);

        let mut copies: HashMap<String, Folder> = who.iter().filter(|w| w.first && Path::new(&w.folder).is_dir())
            .map(|w| (w.session.clone(), Folder { path: w.folder.clone(), bytes: self.shared.sizes.of(&w.folder) })).collect();
        let names: HashSet<String> = sessions.keys().chain(copies.keys()).cloned().collect();
        let mut sessions: Vec<Of> = names.into_iter().map(|session| {
            let mut items = sessions.remove(&session).unwrap_or_default();
            items.sort_by_key(|i| (i.what as u8, i.since_ms));
            Of { folder: copies.remove(&session), items, session }
        }).collect();
        sessions.sort_by(|a, b| a.session.cmp(&b.session));
        let cores = std::thread::available_parallelism().map_or(1, usize::from);
        let places = who.iter().map(|w| w.folder.clone()).chain(std::env::var("HOME"));
        Ok(Running { sessions, others, cpu: all.values().map(|p| p.cpu).sum::<f64>() / cores as f64, cores, disks: disks(places) })
    }

    /// Stop one thing a session runs, or all of it. What is not the session's is left.
    pub fn stop_running(&self, session: &str, item: Option<&str>) -> Result<(), WireError> {
        let who = self.who();
        let containers: Vec<String> = containers::list().into_iter()
            .filter(|c| c.running && item.is_none_or(|i| i == c.id) && owner(c, &who).as_deref() == Some(session)).map(|c| c.id).collect();
        let all = procs::table();
        let tops = processes(&all, &who).remove(session).unwrap_or_default();
        let agent = who.iter().find(|w| w.session == session).and_then(|w| w.pid);
        let chosen: Vec<u32> = tops.keys().copied().filter(|t| item.is_none_or(|i| i == t.to_string())).collect();
        if chosen.is_empty() && containers.is_empty() {
            return if item.is_some() { Err(failed("That does not run any more.")) } else { Ok(()) };
        }
        let commands: Vec<u32> = chosen.iter().filter(|t| Some(**t) != agent).flat_map(|t| tops[t].iter().copied()).collect();
        // The agent first, or it starts anew what it sees end.
        if chosen.iter().any(|t| Some(*t) == agent) {
            self.get(session)?.put_down();
        }
        procs::end(&commands);
        if !containers::stop(&containers) {
            return Err(failed("Docker could not stop it."));
        }
        (self.shared.listed)();
        Ok(())
    }

    /// What tasks that are over left running: their containers are stopped, and the
    /// commands that outlived their agents end. Those whose agents are at work are not
    /// among them.
    pub(super) fn quiet_down(&self, tasks: &HashSet<String>) {
        let who: Vec<Who> = self.who();
        let over: Vec<&Who> = who.iter().filter(|w| w.task.as_ref().is_some_and(|t| tasks.contains(t))).collect();
        if over.is_empty() {
            return;
        }
        let of = |session: &str| over.iter().any(|w| w.session == session);
        let ids: Vec<String> = containers::list().into_iter().filter(|c| c.running && owner(c, &who).is_some_and(|s| of(&s))).map(|c| c.id).collect();
        if !containers::stop(&ids) {
            eprintln!("warning: containers of tasks that are over could not be stopped");
        }
        let mut found = processes(&procs::table(), &who);
        let left: Vec<u32> = over.iter().flat_map(|w| {
            let tops = found.remove(&w.session).unwrap_or_default();
            tops.into_iter().filter(|(top, _)| w.pid != Some(*top)).flat_map(|(_, pids)| pids).collect::<Vec<_>>()
        }).collect();
        if !left.is_empty() {
            procs::end(&left);
        }
    }
}

/// Whose a container is.
fn owner(c: &Container, who: &[Who]) -> Option<String> {
    let first = |w: &&Who| w.task.is_none() || w.first;
    if !c.task.is_empty() {
        return Some(who.iter().filter(first).find(|w| w.task.as_deref().unwrap_or(&w.session) == c.task).map_or_else(|| c.task.clone(), |w| w.session.clone()));
    }
    if let Some(w) = who.iter().filter(|w| w.task.is_some() && w.first).find(|w| c.of("-", std::slice::from_ref(&w.folder))) {
        return Some(w.session.clone());
    }
    let began = |w: &Who| w.composed.iter().copied().filter(|at| (0..COMPOSING).contains(&(c.since_ms + 999 - at))).max();
    who.iter().filter(|w| w.task.is_none() && c.of("-", std::slice::from_ref(&w.folder)))
        .filter_map(|w| Some((began(w)?, w))).max_by_key(|(at, _)| *at).map(|(_, w)| w.session.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn who(session: &str, pid: Option<u32>, task: Option<&str>, folder: &str) -> Who {
        Who { session: session.into(), pid, task: task.map(str::to_string), folder: folder.into(), composed: Vec::new(), first: task.is_some() }
    }

    fn proc(parent: u32, program: &str, session: Option<&str>) -> Proc {
        Proc { parent, program: program.into(), line: format!("{program} it"), session: session.map(str::to_string), ..Proc::default() }
    }

    #[test]
    fn a_command_is_told_from_how_the_agent_works_and_from_what_is_nobodys() {
        let all = HashMap::from([
            (10, proc(1, "claude", Some("A"))), (11, proc(10, "node", Some("A"))),
            (12, proc(10, "bash", Some("A"))), (13, proc(12, "npm", Some("A"))), (14, proc(13, "node", Some("A"))),
            // Left by a command that is over.
            (20, proc(1, "sh", Some("A"))), (21, proc(20, "vite", Some("A"))),
            // Of a session that is gone, and of nobody.
            (30, proc(1, "node", Some("Gone"))), (40, proc(1, "firefox", None)),
        ]);
        let mut found = processes(&all, &[who("A", Some(10), None, "/w")]);
        let mut a = found.remove("A").unwrap();
        a.values_mut().for_each(|v| v.sort_unstable());
        assert_eq!(a, HashMap::from([(10, vec![10, 11]), (12, vec![12, 13, 14]), (20, vec![20, 21])]));
        assert_eq!(found, HashMap::from([("Gone".to_string(), HashMap::from([(30, vec![30])]))]));
        assert_eq!((name_of(12, &all), name_of(20, &all)), ("npm it".into(), "vite it".into()));
        let wrapped = Proc { line: r#"/bin/bash -c source /s.sh && eval 'echo '"'"'a'"'"' && npm run dev' < /dev/null && pwd"#.into(), ..proc(1, "bash", None) };
        assert_eq!(name_of(1, &HashMap::from([(1, wrapped)])), "echo 'a' && npm run dev");
    }

    #[test]
    fn a_container_is_its_tasks_and_in_the_projects_folder_only_what_was_just_made() {
        let mut lead = who("L", None, None, "/w/shop");
        lead.composed = vec![1_000_000];
        let all = [who("T", None, Some("t1"), "/w/shop-tasks/one"), lead];
        let c = |task: &str, dir: &str, since_ms| Container { task: task.into(), dir: dir.into(), since_ms, ..Container::default() };
        assert_eq!(owner(&c("t1", "", 0), &all).as_deref(), Some("T"));
        assert_eq!(owner(&c("L", "", 0), &all).as_deref(), Some("L"));
        assert_eq!(owner(&c("", "/w/shop-tasks/one/app", 0), &all).as_deref(), Some("T"));
        assert_eq!(owner(&c("", "/w/shop", 1_005_000), &all).as_deref(), Some("L"));
        // The person's own, from before and from long after.
        assert_eq!((owner(&c("", "/w/shop", 5_000), &all), owner(&c("", "/w/shop", 9_000_000), &all)), (None, None));
        assert_eq!(owner(&c("", "/elsewhere", 1_005_000), &all), None);
    }
}
