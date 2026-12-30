//! Which session started which (ADR-0026), and how much the sessions one of them set
//! off may take: how deep it goes, how many work at once, and how many tokens they
//! use before a person is asked whether they may go on.
//!
//! What is here is a ledger. Every conversation writes its own line in it and reads
//! what it needs of the others', so that none has to hold another's lock.

use super::machine::Limits;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, PoisonError};

const MILLION: u64 = 1_000_000;

/// Where a session came from, when another one started it. Kept with it, because it
/// outlives the one that did.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Origin {
    pub parent: String,
    /// The session a person began, that everything in the tree comes from.
    pub root: String,
    /// 1 for what the root itself started.
    pub depth: u32,
    /// Every session above it, as far as that says what it may do.
    pub above: Vec<Above>,
    /// Where the parent is, when that is another machine. See [`super::far`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine: Option<super::far::Machine>,
}

/// What one session's permissions rest on. They are read when they are needed, so
/// that a rule made stricter holds for what was started before.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Above {
    pub workspace_id: Option<String>,
    pub runtime: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
    /// For those on another machine: what they come to there, together.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub held: Option<Held>,
}

/// What a session holds those below it to, for another machine that cannot read its
/// rules.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Held {
    pub rules: crate::work::rules::Rules,
    /// Every change is asked about.
    pub asks: bool,
}

/// What a tree may use before a person is asked, and again each time they say yes.
pub fn allowance(limits: &Limits) -> u64 {
    u64::from(limits.tree_tokens) * MILLION
}

#[derive(Debug, Clone, Default)]
struct Line {
    root: String,
    parent: String,
    spent: u64,
    live: bool,
}

/// How a tree stands against its limits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Standing {
    /// How many of its sessions are at work, or wait for something.
    pub live: u32,
    /// Tokens its sessions have used, and may use before a person is asked. What the
    /// root uses is not in it: that one has a person beside it.
    pub spent: u64,
    pub budget: u64,
}

/// What one session of a tree wrote to another.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Said {
    pub id: String,
    pub root: String,
    pub from: String,
    /// The titles as they were then: either may be gone by now.
    pub from_title: String,
    pub to: String,
    pub to_title: String,
    pub text: String,
    pub at_ms: i64,
}

/// How many are kept of one tree.
const KEPT: usize = 100;

pub struct Trees {
    path: PathBuf,
    /// Where what they wrote is, beside the budgets.
    letters: PathBuf,
    inner: Mutex<Inner>,
}

struct Inner {
    lines: HashMap<String, Line>,
    /// By root. A tree keeps the budget it began with, and what a person added.
    budgets: BTreeMap<String, u64>,
    /// By root: the messages its sessions wrote to each other since a person last said
    /// anything to one of them. Not kept over a restart, which cuts all of them off.
    messages: HashMap<String, u32>,
    /// What they wrote, the oldest first.
    said: Vec<Said>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Inner {
    fn standing(&self, root: &str, limits: &Limits) -> Standing {
        let of = || self.lines.values().filter(|l| l.root == root);
        Standing {
            live: of().filter(|l| l.live).count() as u32,
            spent: of().map(|l| l.spent).sum(),
            budget: self.budgets.get(root).copied().unwrap_or(allowance(limits)),
        }
    }
}

impl Trees {
    pub fn open(path: PathBuf) -> Trees {
        let budgets = std::fs::read_to_string(&path).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
        let letters = path.with_file_name("letters.json");
        let said = std::fs::read_to_string(&letters).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
        Trees { path, letters, inner: Mutex::new(Inner { lines: HashMap::new(), budgets, messages: HashMap::new(), said }) }
    }

    /// How a session stands now. Said each time it changes.
    pub fn note(&self, session: &str, origin: &Origin, spent: u64, live: bool) {
        let line = Line { root: origin.root.clone(), parent: origin.parent.clone(), spent, live };
        lock(&self.inner).lines.insert(session.into(), line);
    }

    /// It is gone. With the last of a tree goes what was allowed to it.
    pub fn forget(&self, session: &str) {
        let mut inner = lock(&self.inner);
        let Some(line) = inner.lines.remove(session) else { return };
        if inner.lines.values().any(|l| l.root == line.root) {
            return;
        }
        inner.messages.remove(&line.root);
        if inner.said.iter().any(|s| s.root == line.root) {
            inner.said.retain(|s| s.root != line.root);
            self.keep_said(&inner);
        }
        if inner.budgets.remove(&line.root).is_some() {
            self.save(&inner);
        }
    }

    pub fn standing(&self, root: &str, limits: &Limits) -> Standing {
        lock(&self.inner).standing(root, limits)
    }

    /// Why no `more` sessions may be started at `depth` in this tree, for the agent
    /// that asks to read.
    pub fn refuses(&self, root: &str, depth: u32, more: u32, limits: &Limits) -> Option<String> {
        let now = self.standing(root, limits);
        if depth > limits.tree_depth {
            return Some(format!(
                "This session is at depth {} of the {} allowed on this machine, so it cannot start others. Do the work here, \
                or say in your last message what else is to be started.", depth - 1, limits.tree_depth,
            ));
        }
        if now.live + more > limits.tree_agents {
            return Some(format!(
                "At most {} started sessions may work at once here, {} do now, and this asks for {more} more. Wait for some \
                of them, or ask for fewer.", limits.tree_agents, now.live,
            ));
        }
        (now.spent >= now.budget).then(|| format!(
            "The started sessions have used {} tokens, which is all this tree of sessions may. The person can let them go on; \
            tell them what is left to do.", now.spent,
        ))
    }

    /// Fix what the tree may use at what it is now, when its first sessions start.
    pub fn begin(&self, root: &str, limits: &Limits) {
        let mut inner = lock(&self.inner);
        if !inner.budgets.contains_key(root) {
            let budget = inner.standing(root, limits).budget;
            inner.budgets.insert(root.into(), budget);
            self.save(&inner);
        }
    }

    /// A person lets it go on: for as much again as the machine's limit is now, from
    /// where it is.
    pub fn extend(&self, root: &str, limits: &Limits) {
        let mut inner = lock(&self.inner);
        let now = inner.standing(root, limits);
        // Another of its sessions may have been let go on just before.
        if now.spent >= now.budget {
            inner.budgets.insert(root.into(), now.spent + allowance(limits));
            self.save(&inner);
        }
    }

    /// Whether its sessions have written to each other as often as they may unattended.
    pub fn talked_enough(&self, root: &str, limits: &Limits) -> bool {
        lock(&self.inner).messages.get(root).is_some_and(|n| *n >= limits.tree_messages)
    }

    /// One of its sessions writes to another, if it still may.
    pub fn writes(&self, root: &str, limits: &Limits) -> bool {
        let mut inner = lock(&self.inner);
        let so_far = inner.messages.entry(root.into()).or_default();
        let may = *so_far < limits.tree_messages;
        *so_far += u32::from(may);
        may
    }

    /// Keep what one wrote to another, once.
    pub fn tell(&self, said: Said) {
        let mut inner = lock(&self.inner);
        if inner.said.iter().any(|s| s.id == said.id) {
            return;
        }
        let of = inner.said.iter().filter(|s| s.root == said.root).count();
        if of >= KEPT {
            let first = inner.said.iter().position(|s| s.root == said.root);
            first.map(|i| inner.said.remove(i));
        }
        inner.said.push(said);
        self.keep_said(&inner);
    }

    pub fn said(&self) -> Vec<Said> {
        lock(&self.inner).said.clone()
    }

    fn keep_said(&self, inner: &Inner) {
        let saved = serde_json::to_string(&inner.said).map_err(std::io::Error::other)
            .and_then(|body| crate::store::Store::write_atomic(&self.letters, &body));
        if let Err(e) = saved {
            eprintln!("warning: could not write down what sessions wrote to each other ({e})");
        }
    }

    /// A person said something to one of its sessions, so they are not by themselves.
    pub fn attended(&self, root: &str) {
        lock(&self.inner).messages.remove(root);
    }

    /// The sessions here of one tree but its root, by when they began.
    pub fn of(&self, root: &str) -> Vec<String> {
        let mut all: Vec<String> = lock(&self.inner).lines.iter().filter(|(_, l)| l.root == root).map(|(s, _)| s.clone()).collect();
        all.sort();
        all
    }

    /// Everything a session set off, itself and through others, the nearest first.
    pub fn below(&self, session: &str) -> Vec<String> {
        let inner = lock(&self.inner);
        let mut all: Vec<String> = Vec::new();
        let mut at = vec![session.to_string()];
        while !at.is_empty() {
            let mut next: Vec<String> = inner.lines.iter()
                .filter(|(s, l)| at.contains(&l.parent) && !all.contains(s))
                .map(|(s, _)| s.clone()).collect();
            // By when they began, which their names begin with.
            next.sort();
            all.extend(next.clone());
            at = next;
        }
        all
    }

    /// Losing this is no reason to lose the session: the budget is the usual one then.
    fn save(&self, inner: &Inner) {
        let saved = serde_json::to_string_pretty(&inner.budgets).map_err(std::io::Error::other)
            .and_then(|body| crate::store::Store::write_atomic(&self.path, &body));
        if let Err(e) = saved {
            eprintln!("warning: could not write down what a tree of sessions may use ({e})");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn origin(parent: &str, depth: u32) -> Origin {
        Origin { parent: parent.into(), root: "r".into(), depth, above: Vec::new(), machine: None }
    }

    fn limits() -> Limits {
        Limits { tree_depth: 2, tree_agents: 2, tree_tokens: 1, ..Limits::default() }
    }

    #[test]
    fn every_limit_refuses_with_its_reason() {
        let dir = tempfile::tempdir().unwrap();
        let trees = Trees::open(dir.path().join("trees.json"));
        assert_eq!(trees.refuses("r", 1, 2, &limits()), None);
        assert!(trees.refuses("r", 3, 1, &limits()).unwrap().contains("at depth 2 of the 2 allowed"));
        trees.note("a", &origin("r", 1), 0, true);
        assert!(trees.refuses("r", 1, 2, &limits()).unwrap().contains("1 do now, and this asks for 2 more"));
        assert_eq!(trees.refuses("other", 1, 2, &limits()), None, "another tree is another matter");
        trees.note("a", &origin("r", 1), MILLION, false);
        assert!(trees.refuses("r", 1, 1, &limits()).unwrap().contains("used 1000000 tokens"));
    }

    #[test]
    fn sessions_write_to_each_other_so_often_until_a_person_is_there() {
        let dir = tempfile::tempdir().unwrap();
        let trees = Trees::open(dir.path().join("trees.json"));
        let limits = Limits { tree_messages: 2, ..limits() };
        assert!(trees.writes("r", &limits) && !trees.talked_enough("r", &limits) && trees.writes("r", &limits));
        assert!(trees.talked_enough("r", &limits) && !trees.writes("r", &limits));
        assert!(trees.writes("other", &limits));
        trees.attended("r");
        assert!(trees.writes("r", &limits));
    }

    #[test]
    fn a_person_lets_a_tree_go_on_once_for_all_who_ask_and_that_is_kept() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("trees.json");
        let trees = Trees::open(path.clone());
        trees.begin("r", &limits());
        trees.note("a", &origin("r", 1), MILLION + 5, true);
        // The machine's limit was raised since, and the tree has what it began with.
        let more = Limits { tree_tokens: 3, ..limits() };
        assert_eq!(trees.standing("r", &more).budget, MILLION);
        trees.extend("r", &more);
        trees.extend("r", &more);
        assert_eq!(trees.standing("r", &more).budget, 4 * MILLION + 5);
        let again = Trees::open(path.clone());
        again.note("a", &origin("r", 1), MILLION + 5, false);
        assert_eq!(again.standing("r", &limits()).budget, 4 * MILLION + 5);
        again.forget("a");
        assert_eq!(std::fs::read_to_string(path).unwrap(), "{}");
    }

    #[test]
    fn what_is_below_a_session_is_what_it_set_off_and_no_more() {
        let dir = tempfile::tempdir().unwrap();
        let trees = Trees::open(dir.path().join("trees.json"));
        for (session, parent, depth) in [("b", "r", 1), ("a", "r", 1), ("c", "a", 2), ("x", "y", 1)] {
            trees.note(session, &origin(parent, depth), 0, true);
        }
        assert_eq!(trees.below("r"), ["a", "b", "c"]);
        assert_eq!(trees.below("a"), ["c"]);
        assert!(trees.below("c").is_empty());
    }

    #[test]
    fn what_they_wrote_is_kept_once_up_to_a_number_and_goes_with_the_tree() {
        let dir = tempfile::tempdir().unwrap();
        let trees = Trees::open(dir.path().join("trees.json"));
        let origin = Origin { parent: "r".into(), root: "r".into(), depth: 1, above: Vec::new(), machine: None };
        trees.note("a", &origin, 0, true);
        let one = |root: &str, id: usize| Said {
            id: id.to_string(), root: root.into(), from: "r".into(), from_title: "R".into(), to: "a".into(), to_title: "A".into(), text: "t".into(), at_ms: 0,
        };
        trees.tell(one("other", 1000));
        (0..KEPT + 2).chain([5]).for_each(|i| trees.tell(one("r", i)));
        let kept = Trees::open(dir.path().join("trees.json")).said();
        assert_eq!((kept.len(), &*kept[0].root, &*kept[1].id), (KEPT + 1, "other", "2"));
        trees.forget("a");
        assert_eq!(trees.said().len(), 1);
    }
}
