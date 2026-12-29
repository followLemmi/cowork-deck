//! Heavy commands: tests, builds and containers, which several agents at once can
//! make a machine unusable with (ADR-0028). Our hook holds each one until the
//! machine's queue lets it run, one at a time, and one already run on the same
//! files by another conversation is answered with what it printed then.
//!
//! The queue only keeps account. It never calls into a conversation: what it lets
//! go or turns away is said by the loop that tends conversations every second.

use serde::Serialize;
use std::collections::{HashMap, VecDeque};
use std::path::Path;
use std::process::Command;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// How many run at once.
pub const SLOTS: usize = 1;
/// How long one waits before it is turned away. Our hook may take ten minutes.
pub const PATIENCE: Duration = Duration::from_secs(9 * 60);
/// How long one may run before its place is given up as lost.
const STALE: Duration = Duration::from_secs(30 * 60);
/// How long what one printed answers the same command on the same files.
const REMEMBERED: Duration = Duration::from_secs(30 * 60);
/// How much of what it printed is kept.
const TAIL: usize = 3000;

pub const SUBAGENT: &str = "A subagent does not run tests, builds or containers: several of them at once \
    freeze the machine. Say what is to be run, and the main agent runs it.";
pub const BACKGROUND: &str = "Run this in the foreground. cowork-deck runs tests, builds and containers one at \
    a time on this machine, and needs to see each end.";

/// Whether a command line runs tests, a build or a container, by how such commands
/// are usually written, or because the project's recipe has it among its checks.
pub fn is_heavy(line: &str, checks: &[String]) -> bool {
    let line = line.trim();
    if checks.iter().any(|c| !c.trim().is_empty() && line.contains(c.trim())) {
        return true;
    }
    line.split(['\n', ';', '|', '&', '(', ')']).any(|part| {
        let words: Vec<&str> = part.split_whitespace().skip_while(|w| w.contains('=') && !w.starts_with('-')).collect();
        heavy_words(&words)
    })
}

fn heavy_words(words: &[&str]) -> bool {
    let Some((first, rest)) = words.split_first() else { return false };
    let program = first.rsplit('/').next().unwrap_or(first);
    let arg = |n: usize| rest.iter().filter(|w| !w.starts_with('-')).nth(n).copied().unwrap_or("");
    let script = |s: &str| ["test", "build", "e2e", "bench"].iter().any(|h| s == *h || s.starts_with(&format!("{h}:")));
    match program {
        "npm" | "pnpm" | "yarn" | "bun" => match arg(0) {
            "test" | "t" | "build" => true,
            "run" | "run-script" => script(arg(1)),
            "exec" | "x" | "dlx" => heavy_words(&rest[rest.iter().position(|w| !w.starts_with('-')).map_or(0, |p| p + 1)..]),
            other => program != "npm" && script(other),
        },
        "npx" | "bunx" => heavy_words(&rest.iter().copied().skip_while(|w| w.starts_with('-')).collect::<Vec<_>>()),
        "vitest" | "jest" | "playwright" | "cypress" | "pytest" | "tox" | "nox" | "mocha" | "karma" => true,
        "cargo" => matches!(arg(0), "test" | "build" | "nextest" | "clippy" | "bench" | "t" | "b"),
        "go" | "dotnet" | "swift" => matches!(arg(0), "test" | "build"),
        "mvn" | "mvnw" | "gradle" | "gradlew" | "make" | "bazel" | "ctest" => true,
        "python" | "python3" => rest.windows(2).any(|w| w == ["-m", "pytest"] || w == ["-m", "unittest"]),
        "docker" | "podman" | "nerdctl" => match arg(0) {
            "build" | "run" | "buildx" => true,
            "compose" => matches!(arg(1), "up" | "run" | "build"),
            _ => false,
        },
        "docker-compose" => matches!(arg(0), "up" | "run" | "build"),
        _ => false,
    }
}

/// What the files a command runs on are, as far as git can say: the tree of what is
/// committed and changed, and the names of what is new. `None` outside a repository.
pub fn files_of(cwd: &Path) -> Option<String> {
    let git = |args: &[&str]| {
        let out = Command::new("git").current_dir(cwd).args(args).output().ok()?;
        out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
    };
    let changed = git(&["stash", "create"])?;
    let tree = git(&["rev-parse", &format!("{}^{{tree}}", if changed.is_empty() { "HEAD" } else { &changed })])?;
    let new = git(&["ls-files", "--others", "--exclude-standard"])?;
    Some(format!("{tree} {:x}", fnv(&new)))
}

pub fn fnv(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3))
}

/// The same command on the same files.
pub type Key = (String, String);

pub fn key(line: &str, files: Option<String>) -> Option<Key> {
    Some((line.split_whitespace().collect::<Vec<_>>().join(" "), files?))
}

/// One that asked to run, with the answer that lets it.
#[derive(Debug, Clone)]
pub struct Asked {
    pub session: String,
    /// The hook's request, which is answered.
    pub request: String,
    /// A person has allowed it already, so it is that question which is answered.
    pub asked: bool,
    /// The tool call, which says when it is over.
    pub call: String,
    pub command: String,
    pub key: Option<Key>,
    /// What lets it run, as the hook would have said without the queue.
    pub go: Vec<serde_json::Value>,
}

struct Waiting {
    asked: Asked,
    at: Instant,
    since_ms: i64,
}

struct Running {
    asked: Asked,
    at: Instant,
    since_ms: i64,
}

struct Ran {
    session: String,
    tail: String,
    at: Instant,
}

/// What the queue decided, to be told.
pub enum Told {
    Go(Asked),
    /// Turned away, and why.
    No(Asked, String),
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Line {
    pub session: String,
    pub command: String,
    pub since_ms: i64,
    pub running: bool,
}

#[derive(Default)]
struct Inner {
    running: Vec<Running>,
    waiting: VecDeque<Waiting>,
    ran: HashMap<Key, Ran>,
    /// Decided while nobody was there to tell it.
    told: Vec<Told>,
}

#[derive(Default)]
pub struct Queue {
    inner: Mutex<Inner>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

impl Queue {
    /// Whether it may run now. If it may not, the answer comes with a later [`Queue::tick`].
    pub fn ask(&self, asked: Asked, now: Instant) -> Option<Told> {
        let mut q = lock(&self.inner);
        if let Some(why) = q.answered(&asked, now) {
            return Some(Told::No(asked, why));
        }
        if q.waiting.is_empty() && q.running.len() < SLOTS {
            q.running.push(Running { asked: asked.clone(), at: now, since_ms: now_ms() });
            return Some(Told::Go(asked));
        }
        q.waiting.push_back(Waiting { asked, at: now, since_ms: now_ms() });
        None
    }

    /// A call is over, with what it printed.
    pub fn done(&self, session: &str, call: &str, printed: &str, now: Instant) {
        let mut q = lock(&self.inner);
        let Some(at) = q.running.iter().position(|r| r.asked.session == session && r.asked.call == call) else { return };
        let running = q.running.remove(at);
        if let Some(key) = running.asked.key {
            let cut = printed.char_indices().rev().nth(TAIL).map_or(0, |(i, _)| i);
            q.ran.insert(key, Ran { session: session.to_string(), tail: printed[cut..].trim().to_string(), at: now });
        }
        q.go_on(now);
    }

    /// A conversation stopped or went: its places are given up, and nothing of it waits.
    pub fn forget(&self, session: &str, now: Instant) {
        let mut q = lock(&self.inner);
        q.running.retain(|r| r.asked.session != session);
        q.waiting.retain(|w| w.asked.session != session);
        q.go_on(now);
    }

    /// What is to be told now: those whose turn it is, and those who waited too long.
    pub fn tick(&self, now: Instant) -> Vec<Told> {
        let mut q = lock(&self.inner);
        q.running.retain(|r| now.saturating_duration_since(r.at) < STALE);
        q.ran.retain(|_, r| now.saturating_duration_since(r.at) < REMEMBERED);
        while q.waiting.front().is_some_and(|w| now.saturating_duration_since(w.at) >= PATIENCE) {
            let late = q.waiting.pop_front().expect("there is one");
            let busy = q.running.first().map_or_else(String::new, |r| format!(" with `{}`", r.asked.command));
            let why = format!("This machine was busy{busy} for {} minutes, and this did not get its turn. Tell \
                the person, or try again later.", PATIENCE.as_secs() / 60);
            q.told.push(Told::No(late.asked, why));
        }
        q.go_on(now);
        std::mem::take(&mut q.told)
    }

    /// What runs and what waits, in turn.
    pub fn list(&self) -> Vec<Line> {
        let q = lock(&self.inner);
        let line = |a: &Asked, since_ms, running| Line { session: a.session.clone(), command: a.command.clone(), since_ms, running };
        q.running.iter().map(|r| line(&r.asked, r.since_ms, true)).chain(q.waiting.iter().map(|w| line(&w.asked, w.since_ms, false))).collect()
    }
}

impl Inner {
    /// What another conversation got from the same command on the same files.
    fn answered(&self, asked: &Asked, now: Instant) -> Option<String> {
        let ran = self.ran.get(asked.key.as_ref()?)?;
        if ran.session == asked.session || now.saturating_duration_since(ran.at) >= REMEMBERED {
            return None;
        }
        let ago = now.saturating_duration_since(ran.at).as_secs() / 60;
        let when = if ago == 0 { "less than a minute ago".to_string() } else { format!("{ago} min ago") };
        Some(format!("Another agent ran this on these same files {when}, so it is not run again. What it printed \
            ended with:\n\n{}", if ran.tail.is_empty() { "(nothing)" } else { &ran.tail }))
    }

    /// Let those wait no longer whose turn it is, or whose answer is there already.
    fn go_on(&mut self, now: Instant) {
        let mut left = VecDeque::new();
        while let Some(w) = self.waiting.pop_front() {
            if let Some(why) = self.answered(&w.asked, now) {
                self.told.push(Told::No(w.asked, why));
            } else if self.running.len() < SLOTS && left.is_empty() {
                self.running.push(Running { asked: w.asked.clone(), at: now, since_ms: now_ms() });
                self.told.push(Told::Go(w.asked));
            } else {
                left.push_back(w);
            }
        }
        self.waiting = left;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tests_builds_and_containers_are_heavy_and_reading_is_not() {
        let heavy = |l: &str| is_heavy(l, &["just verify".to_string()]);
        for l in ["npm test", "cd web && npm run test:unit", "pnpm build", "yarn e2e", "npx vitest run", "npx -y jest",
            "cargo test -q --workspace", "CI=1 cargo clippy --all-targets", "go test ./...", "./gradlew check", "make",
            "python -m pytest tests", "docker compose up -d", "docker build .", "pytest -x", "just verify", "pnpm exec vitest"] {
            assert!(heavy(l), "{l}");
        }
        for l in ["npm install", "npm run lint", "cargo fmt", "git status", "ls tests", "docker ps", "rg test src",
            "cat Makefile", "go vet ./...", "echo npm test"] {
            assert!(!heavy(l), "{l}");
        }
    }

    fn asked(session: &str, call: &str, key: Option<&str>) -> Asked {
        Asked {
            session: session.into(), asked: false, request: format!("r-{call}"), call: call.into(), command: "npm test".into(),
            key: key.map(|k| ("npm test".to_string(), k.to_string())), go: Vec::new(),
        }
    }

    fn names(told: &[Told]) -> Vec<String> {
        told.iter().map(|t| match t { Told::Go(a) => format!("go {}", a.call), Told::No(a, _) => format!("no {}", a.call) }).collect()
    }

    #[test]
    fn one_runs_at_a_time_and_the_rest_wait_their_turn() {
        let (q, t) = (Queue::default(), Instant::now());
        assert!(matches!(q.ask(asked("a", "1", Some("x")), t), Some(Told::Go(_))));
        assert!(q.ask(asked("b", "2", Some("y")), t).is_none());
        assert!(q.ask(asked("c", "3", Some("z")), t).is_none());
        assert_eq!(q.list().iter().map(|l| l.running).collect::<Vec<_>>(), [true, false, false]);
        q.done("a", "1", "41 passed", t);
        assert_eq!(names(&q.tick(t)), ["go 2"]);
        q.forget("b", t);
        assert_eq!(names(&q.tick(t)), ["go 3"]);
    }

    #[test]
    fn the_same_command_on_the_same_files_runs_once() {
        let (q, t) = (Queue::default(), Instant::now());
        assert!(matches!(q.ask(asked("a", "1", Some("x")), t), Some(Told::Go(_))));
        assert!(q.ask(asked("b", "2", Some("x")), t).is_none(), "it waits for the one that runs");
        q.done("a", "1", "lots\n41 passed", t);
        let told = q.tick(t);
        assert_eq!(names(&told), ["no 2"]);
        let Told::No(_, why) = &told[0] else { unreachable!() };
        assert!(why.contains("41 passed"), "{why}");
        assert!(matches!(q.ask(asked("a", "4", Some("x")), t), Some(Told::Go(_))), "its own conversation may run it again");
        q.done("a", "4", "", t);
        assert!(matches!(q.ask(asked("c", "5", Some("x")), t + REMEMBERED), Some(Told::Go(_))), "not for ever");
    }

    #[test]
    fn one_that_waits_too_long_is_turned_away_and_a_lost_one_gives_up_its_place() {
        let (q, t) = (Queue::default(), Instant::now());
        q.ask(asked("a", "1", None), t);
        q.ask(asked("b", "2", None), t);
        let told = q.tick(t + PATIENCE);
        assert_eq!(names(&told), ["no 2"]);
        q.ask(asked("c", "3", None), t + STALE - Duration::from_secs(60));
        assert_eq!(names(&q.tick(t + STALE)), ["go 3"]);
    }
}
