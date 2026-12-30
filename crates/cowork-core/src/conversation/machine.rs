//! What the agents may take of this machine (ADR-0028): how many are at work at once,
//! how much memory and processor they share, and what a container of theirs gets.
//! Every number is a setting of the machine, kept in its own store.
//!
//! # Places
//!
//! An agent at work holds a place, from the message it was given to the end of its
//! answer. One that changes code is counted apart from one that only reads, since a
//! task builds and tests where a chat reads. A message that finds no place waits for
//! one in the order it came, and so does every message while memory is short, unless
//! no agent at all is at work: waiting would then free nothing.
//!
//! # The ceiling
//!
//! On Linux every agent process starts in a systemd user scope inside one slice, which
//! holds them all to a share of the memory and gives the processor to the person
//! first. That needs no administrator. Elsewhere there is no such thing, and the
//! places, the queue of heavy commands and a lower priority are all there is.

use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};

/// The slice every agent process runs in.
pub const SLICE: &str = "cowork-agents.slice";
/// The weight of the agents' slice on the processor, where the person's own has 100.
const CPU_WEIGHT: u32 = 20;
/// How much lower the agents' processes stand in line for the processor.
pub const NICE: i32 = 10;
/// Below this share of memory left, in percent, memory is short.
const SHORT: u64 = 10;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Limits {
    /// As many tasks at once as the machine can take, whatever `changing` says.
    pub by_machine: bool,
    /// Agents at work that change code: those of tasks.
    pub changing: u32,
    /// Agents at work that only read: chats.
    pub reading: u32,
    /// The share of the machine's memory all agents together may take, in percent.
    pub memory: u32,
    /// What one container may take, in gigabytes and in processors.
    pub container_memory: u32,
    pub container_cpus: u32,
    /// What the sessions that one session starts may come to, itself and through
    /// others ([`super::tree`]): how deep, how many at work at once, and how many
    /// million tokens and messages to each other before a person is asked.
    pub tree_depth: u32,
    pub tree_agents: u32,
    pub tree_tokens: u32,
    pub tree_messages: u32,
}

impl Default for Limits {
    fn default() -> Limits {
        Limits { by_machine: true, changing: 3, reading: 4, memory: 75, container_memory: 4, container_cpus: 2, tree_depth: 2, tree_agents: 4, tree_tokens: 2, tree_messages: 20 }
    }
}

impl Limits {
    /// The same, each number within what makes sense.
    pub fn sane(self) -> Limits {
        Limits {
            by_machine: self.by_machine,
            changing: self.changing.clamp(1, 16),
            reading: self.reading.clamp(1, 16),
            memory: self.memory.clamp(25, 95),
            container_memory: self.container_memory.clamp(1, 256),
            container_cpus: self.container_cpus.clamp(1, 128),
            tree_depth: self.tree_depth.clamp(1, 5),
            tree_agents: self.tree_agents.clamp(1, 16),
            tree_tokens: self.tree_tokens.clamp(1, 1000),
            tree_messages: self.tree_messages.clamp(1, 1000),
        }
    }
}

/// The machine's limits, read once and written when they change.
pub struct Settings {
    path: PathBuf,
    limits: Mutex<Limits>,
}

impl Settings {
    pub fn open(path: PathBuf) -> Settings {
        let read = std::fs::read_to_string(&path).ok().and_then(|s| serde_json::from_str::<Limits>(&s).ok());
        Settings { path, limits: Mutex::new(read.unwrap_or_default().sane()) }
    }

    /// With the number the machine can take, where that is left to it.
    pub fn get(&self) -> Limits {
        let limits = lock(&self.limits).clone();
        // A test says how many there are to be.
        if limits.by_machine && !cfg!(test) { Limits { changing: takes(), ..limits } } else { limits }
    }

    pub fn save(&self, limits: Limits) -> Result<Limits, String> {
        let limits = limits.sane();
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        let body = serde_json::to_string_pretty(&limits).map_err(|e| e.to_string())?;
        crate::store::Store::write_atomic(&self.path, &body).map_err(|e| e.to_string())?;
        *lock(&self.limits) = limits.clone();
        Ok(limits)
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Changing,
    Reading,
}

/// Who is at work, and who waits for a place.
#[derive(Default)]
pub struct Places {
    inner: Mutex<Inner>,
}

#[derive(Default)]
struct Inner {
    at_work: HashMap<String, Kind>,
    waiting: VecDeque<(String, Kind)>,
}

impl Inner {
    fn count(&self, kind: Kind) -> u32 {
        self.at_work.values().filter(|k| **k == kind).count() as u32
    }

    fn room(&self, kind: Kind, limits: &Limits, short: bool) -> bool {
        let limit = match kind {
            Kind::Changing => limits.changing,
            Kind::Reading => limits.reading,
        };
        self.count(kind) < limit && (!short || self.at_work.is_empty())
    }
}

/// How many are at work and how many wait.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Counted {
    pub changing: u32,
    pub reading: u32,
    pub waiting: u32,
}

impl Places {
    /// A place for `session`, or `false` and it waits in line for one.
    pub fn take(&self, session: &str, kind: Kind, limits: &Limits, short: bool) -> bool {
        let mut inner = lock(&self.inner);
        if inner.at_work.contains_key(session) {
            return true;
        }
        let first = !inner.waiting.iter().any(|(s, k)| *k == kind && s != session);
        if first && inner.room(kind, limits, short) {
            inner.waiting.retain(|(s, _)| s != session);
            inner.at_work.insert(session.to_string(), kind);
            return true;
        }
        if !inner.waiting.iter().any(|(s, _)| s == session) {
            inner.waiting.push_back((session.to_string(), kind));
        }
        false
    }

    /// It is at work already, by itself, and is counted whether there is room or not.
    pub fn claim(&self, session: &str, kind: Kind) {
        let mut inner = lock(&self.inner);
        inner.waiting.retain(|(s, _)| s != session);
        inner.at_work.insert(session.to_string(), kind);
    }

    /// It is done, or gone: its place, or its turn in line, is given up.
    pub fn leave(&self, session: &str) {
        let mut inner = lock(&self.inner);
        inner.at_work.remove(session);
        inner.waiting.retain(|(s, _)| s != session);
    }

    /// Those that waited and have a place now, in the order they came.
    pub fn admit(&self, limits: &Limits, short: bool) -> Vec<String> {
        let mut inner = lock(&self.inner);
        let mut admitted = Vec::new();
        let mut at = 0;
        while at < inner.waiting.len() {
            let kind = inner.waiting[at].1;
            // One of the same kind ahead of it is still waiting.
            let ahead = inner.waiting.iter().take(at).any(|(_, k)| *k == kind);
            if !ahead && inner.room(kind, limits, short) {
                let (session, kind) = inner.waiting.remove(at).expect("it is there");
                inner.at_work.insert(session.clone(), kind);
                admitted.push(session);
            } else {
                at += 1;
            }
        }
        admitted
    }

    pub fn counted(&self) -> Counted {
        let inner = lock(&self.inner);
        Counted {
            changing: inner.count(Kind::Changing),
            reading: inner.count(Kind::Reading),
            waiting: inner.waiting.len() as u32,
        }
    }
}

/// What a client is told of the machine.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Machine {
    pub limits: Limits,
    pub at_work: Counted,
    /// Agents run in a slice that holds them to their share.
    pub ceiling: bool,
    /// It has so much to do that nothing new begins.
    pub strained: bool,
    /// Little or nothing is left of the model's limits, so nothing new begins.
    pub hold: Option<super::budget::Hold>,
    pub memory_total: Option<u64>,
    pub memory_left: Option<u64>,
}

/// The machine's memory and what is left of it, in bytes. Linux only.
pub fn memory() -> Option<(u64, u64)> {
    let info = std::fs::read_to_string("/proc/meminfo").ok()?;
    let field = |name: &str| -> Option<u64> {
        let line = info.lines().find(|l| l.starts_with(name))?;
        line.split_whitespace().nth(1)?.parse::<u64>().ok().map(|kb| kb * 1024)
    };
    Some((field("MemTotal:")?, field("MemAvailable:")?))
}

/// Whether so little memory is left that new work should wait.
pub fn short() -> bool {
    memory().is_some_and(|(total, left)| left * 100 < total * SHORT)
}

/// How many tasks at once this machine can take: a task builds and tests, which wants two
/// processors and four gigabytes to itself.
pub fn takes() -> u32 {
    static TAKES: OnceLock<u32> = OnceLock::new();
    *TAKES.get_or_init(|| {
        let gigabytes = memory().map_or(16, |(total, _)| total >> 30);
        fits(cores(), gigabytes as usize)
    })
}

fn fits(cores: usize, gigabytes: usize) -> u32 {
    (cores / 2).min(gigabytes / 4).clamp(1, 12) as u32
}

fn cores() -> usize {
    std::thread::available_parallelism().map_or(4, usize::from)
}

/// Whether the machine has so much to do that nothing new should begin: memory is short,
/// or there is more waiting for the processors than they can take.
pub fn strained() -> bool {
    short() || (cfg!(not(test)) && load().is_some_and(|l| l > cores() as f64 * 1.25))
}

/// How many processes wanted a processor in the last minute.
fn load() -> Option<f64> {
    let mut load = [0f64; 1];
    // SAFETY: it writes as many numbers as it is told there is room for.
    (unsafe { libc::getloadavg(load.as_mut_ptr(), 1) } == 1).then_some(load[0])
}

/// Whether agent processes can be started in [`SLICE`]: a user's systemd is there
/// and answers. Asked once.
pub fn ceiling() -> bool {
    static THERE: OnceLock<bool> = OnceLock::new();
    *THERE.get_or_init(|| {
        cfg!(target_os = "linux")
            && Command::new("systemd-run")
                .args(["--user", "--scope", "--quiet", "--collect", &format!("--slice={SLICE}"), "true"])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .is_ok_and(|s| s.success())
    })
}

/// What the slice is to be held to, as systemd's properties.
pub fn properties(limits: &Limits, total: u64) -> Vec<String> {
    let max = total / 100 * u64::from(limits.memory);
    // Past this the kernel takes memory back from the agents before it has to end one.
    let high = max / 10 * 9;
    vec![format!("MemoryHigh={high}"), format!("MemoryMax={max}"), format!("CPUWeight={CPU_WEIGHT}")]
}

/// Hold the slice to the limits, until the person's session ends. Says why not.
pub fn hold(limits: &Limits) -> Result<(), String> {
    if !ceiling() {
        return Ok(());
    }
    let (total, _) = memory().ok_or("the memory of this machine could not be read")?;
    let out = Command::new("systemctl")
        .args(["--user", "set-property", "--runtime", SLICE])
        .args(properties(limits, total))
        .stdin(Stdio::null())
        .output()
        .map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

/// The command that starts `program` in the slice, or `program` itself where there is
/// no slice.
pub fn command(program: &str, sliced: bool) -> Command {
    if !sliced {
        return Command::new(program);
    }
    let mut command = Command::new("systemd-run");
    command.args(["--user", "--scope", "--quiet", "--collect", &format!("--slice={SLICE}"), program]);
    command
}

#[cfg(test)]
mod tests {
    use super::*;

    fn limits() -> Limits {
        Limits { changing: 2, reading: 1, ..Limits::default() }
    }

    #[test]
    fn a_machine_takes_as_many_tasks_as_its_processors_and_memory_allow() {
        assert_eq!([fits(8, 32), fits(16, 16), fits(2, 64), fits(1, 2), fits(64, 512)], [4, 4, 1, 1, 12]);
        assert!(load().is_some_and(|l| l >= 0.0));
    }

    #[test]
    fn a_place_is_taken_up_to_the_limit_and_the_rest_wait_in_the_order_they_came() {
        let p = Places::default();
        let l = limits();
        assert!(p.take("a", Kind::Changing, &l, false));
        assert!(p.take("b", Kind::Changing, &l, false));
        assert!(!p.take("c", Kind::Changing, &l, false));
        assert!(!p.take("d", Kind::Changing, &l, false));
        // Asking again keeps its turn and takes nobody's.
        assert!(!p.take("d", Kind::Changing, &l, false));
        // A chat is counted apart.
        assert!(p.take("x", Kind::Reading, &l, false));
        assert_eq!(p.counted(), Counted { changing: 2, reading: 1, waiting: 2 });

        assert!(p.admit(&l, false).is_empty());
        p.leave("a");
        // Not "d", which came after "c", even if it asks first.
        assert!(!p.take("d", Kind::Changing, &l, false));
        assert_eq!(p.admit(&l, false), vec!["c"]);
        p.leave("b");
        assert_eq!(p.admit(&l, false), vec!["d"]);
        assert_eq!(p.counted(), Counted { changing: 2, reading: 1, waiting: 0 });
    }

    #[test]
    fn while_memory_is_short_nothing_new_begins_unless_nothing_is_at_work() {
        let p = Places::default();
        let l = limits();
        assert!(p.take("a", Kind::Changing, &l, true));
        assert!(!p.take("x", Kind::Reading, &l, true));
        assert!(p.admit(&l, true).is_empty());
        assert_eq!(p.admit(&l, false), vec!["x"]);
        p.leave("a");
        p.leave("x");
        assert!(p.take("b", Kind::Changing, &l, true));
    }

    #[test]
    fn one_that_goes_on_by_itself_is_counted_and_leaves_its_turn() {
        let p = Places::default();
        let l = limits();
        assert!(p.take("x", Kind::Reading, &l, false));
        assert!(!p.take("y", Kind::Reading, &l, false));
        p.claim("y", Kind::Reading);
        assert_eq!(p.counted(), Counted { changing: 0, reading: 2, waiting: 0 });
        p.leave("x");
        assert!(p.admit(&l, false).is_empty());
    }

    #[test]
    fn the_limits_stay_within_reason_and_survive_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("limits.json");
        let s = Settings::open(path.clone());
        assert_eq!(s.get(), Limits::default());
        let saved = s.save(Limits { by_machine: false, changing: 0, reading: 99, memory: 100, container_memory: 8, container_cpus: 0, tree_depth: 9, tree_agents: 0, tree_tokens: 5, tree_messages: 0 }).unwrap();
        assert_eq!(saved, Limits { by_machine: false, changing: 1, reading: 16, memory: 95, container_memory: 8, container_cpus: 1, tree_depth: 5, tree_agents: 1, tree_tokens: 5, tree_messages: 1 });
        assert_eq!(Settings::open(path).get(), saved);
    }

    #[test]
    fn the_slice_gets_its_share_of_memory_and_gives_way_on_the_processor() {
        let gb = 1 << 30;
        let p = properties(&Limits::default(), 16 * gb);
        let max = 16 * gb / 100 * 75;
        assert_eq!(p, vec![format!("MemoryHigh={}", max / 10 * 9), format!("MemoryMax={max}"), "CPUWeight=20".to_string()]);
        let c = command("/usr/bin/claude", true);
        assert_eq!(c.get_program(), "systemd-run");
        assert_eq!(c.get_args().last().unwrap(), "/usr/bin/claude");
        assert_eq!(command("claude", false).get_program(), "claude");
    }
}
