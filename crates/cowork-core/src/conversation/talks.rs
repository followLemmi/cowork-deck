//! Conversations on the person's other machines (ADR-0033). Each is written by the
//! machine it is held on, and the others have a copy, which `sync::cloud::talks` brings.
//!
//! Here is what a conversation is made of on its way ([`Held`]), how a copy is shown
//! ([`Conversations::read_talk`]) and how it goes on here ([`Conversations::go_on`]): as
//! a new conversation that begins with all that was said. No runtime is asked for its
//! own record of it, so what was begun in one can go on in another.

use super::disk::{Disk, Meta};
use super::log::Log;
use super::model::{Body, Item, Listed, Mode, Words};
use super::*;
use crate::sync::cloud::files::FOLDER;
use crate::sync::cloud::talks::{Own, Talks};
use serde::Deserialize;
use std::path::PathBuf;
use std::time::SystemTime;

/// About how much of a conversation is in one piece. It is sent again whole when
/// something in it changed.
const PIECE: usize = 200 * 1024;
/// As much of what was said as an agent is told that goes on with it, in characters.
const TOLD: usize = 120_000;
/// How long after its last word one is taken to be at work still. The machine may have
/// been put to sleep in the middle.
const FRESH_MS: i64 = 15 * 60 * 1000;
/// How often the files of one that is looked at are looked at.
const LOOK: Duration = Duration::from_secs(2);
/// How many of those that were looked at are kept in memory.
const KEPT: usize = 4;

/// What a conversation went on from.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct From {
    pub session: String,
    /// When that one was last written in, as it was known then.
    pub last_ms: i64,
}

/// What travels of a conversation beside what was said. The rest of [`Meta`] says how it
/// is on its own machine, and stays there.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Talk {
    pub session: String,
    pub title: String,
    pub machine: String,
    pub started_ms: i64,
    pub last_ms: i64,
    pub state: SessionState,
    pub runtime: String,
    /// It works on a task, whose changes are on its machine.
    #[serde(default)]
    pub task: bool,
    /// That task is done.
    #[serde(default)]
    pub done: bool,
    #[serde(default)]
    pub agent: Option<u32>,
    #[serde(default)]
    pub parent: Option<String>,
    #[serde(default)]
    pub review: bool,
    #[serde(default)]
    pub automation: Option<String>,
    #[serde(default)]
    pub spent: u64,
    #[serde(default)]
    pub from: Option<From>,
    /// How many pieces it is in. There may be more here, from when it was longer.
    #[serde(default)]
    pub pieces: usize,
}

/// One as a list shows it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TalkListed {
    #[serde(flatten)]
    listed: Listed,
    machine: String,
    last_ms: i64,
    /// It works on a task there.
    on_task: bool,
    /// And that is done.
    task_done: bool,
}

/// The conversations held on this machine, for the sync.
pub struct Held {
    disk: Disk,
    tasks: Tasks,
    all: OnceLock<Vec<Own>>,
}

impl Held {
    pub fn of(root: &Path) -> Held {
        Held { disk: Disk::open(root.join("conversations")), tasks: Tasks::open(root.join("work")), all: OnceLock::new() }
    }

    fn done(&self, meta: &Meta) -> bool {
        meta.work.as_ref().is_some_and(|w| self.tasks.get(&w.task).is_ok_and(|t| t.done_ms.is_some()))
    }
}

fn last_of(meta: &Meta) -> i64 {
    meta.last_ms.max(meta.started_ms)
}

impl Talks for Held {
    fn all(&self) -> Vec<Own> {
        self.all.get_or_init(|| {
            let mut all: Vec<_> = self.disk.stamps().into_iter().map(|(meta, stamp)| {
                let stamp = if self.done(&meta) { format!("{stamp} done") } else { stamp };
                (last_of(&meta), Own { session: meta.session, project: meta.workspace_id, stamp })
            }).collect();
            all.sort_by_key(|(last, own)| (std::cmp::Reverse(*last), own.session.clone()));
            all.into_iter().map(|(_, own)| own).collect()
        }).clone()
    }

    fn pieces(&self, session: &str) -> Vec<(String, String)> {
        let Some(meta) = self.disk.meta(session) else { return Vec::new() };
        let log = Log::of(self.disk.items(session));
        if log.all().next().is_none() {
            return Vec::new();
        }
        let mut talk = Talk {
            session: meta.session.clone(),
            title: meta.title.clone(),
            machine: crate::peer::machine_name(),
            started_ms: meta.started_ms,
            last_ms: last_of(&meta),
            state: meta.state,
            runtime: meta.runtime.clone(),
            task: meta.work.is_some(),
            done: self.done(&meta),
            agent: meta.work.as_ref().and_then(|w| w.agent),
            parent: meta.origin.as_ref().filter(|o| o.machine.is_none()).map(|o| o.parent.clone()),
            review: meta.review,
            automation: meta.automation.clone(),
            spent: meta.spent,
            from: meta.from.clone(),
            pieces: 0,
        };
        let mut pieces = Vec::new();
        let mut text = String::new();
        for item in log.all() {
            text += &serde_json::to_string(item).expect("it is plain data");
            text.push('\n');
            if text.len() > PIECE {
                pieces.push((format!("{:04}.jsonl", pieces.len()), std::mem::take(&mut text)));
            }
        }
        if !text.is_empty() {
            pieces.push((format!("{:04}.jsonl", pieces.len()), text));
        }
        talk.pieces = pieces.len();
        pieces.push(("talk.json".to_string(), serde_json::to_string(&talk).expect("it is plain data")));
        pieces
    }
}

/// A copy of one, and where it is.
#[derive(Debug, Clone, PartialEq)]
struct Copy {
    talk: Talk,
    project: Option<String>,
    dir: PathBuf,
}

/// The copies, as they were last read, and what was said in those that are looked at.
#[derive(Default)]
pub struct Copies {
    all: Mutex<Option<Vec<Copy>>>,
    /// The last one first.
    open: Mutex<Vec<(String, Seen, Log)>>,
}

/// By which a change of a copy is seen.
type Seen = Vec<(String, u64, Option<SystemTime>)>;

fn copies(root: &Path) -> Vec<Copy> {
    let mut found = Vec::new();
    let dirs = |at: &Path| std::fs::read_dir(at).into_iter().flatten().flatten().filter(|d| d.file_type().is_ok_and(|t| t.is_dir())).map(|d| d.path()).collect::<Vec<_>>();
    let name = |at: &Path| at.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    for top in dirs(root).into_iter().filter(|d| !name(d).starts_with('.')) {
        let (project, within) = if name(&top) == FOLDER { (None, top) } else { (Some(name(&top)), top.join(FOLDER)) };
        for dir in dirs(&within) {
            let read = std::fs::read(dir.join("talk.json")).ok().and_then(|b| serde_json::from_slice::<Talk>(&b).ok());
            if let Some(talk) = read.filter(|t| t.session == name(&dir)) {
                found.push(Copy { talk, project: project.clone(), dir });
            }
        }
    }
    found
}

/// The files of a copy that count.
fn seen(copy: &Copy) -> Seen {
    let dir = &copy.dir;
    let counts = |name: &str| name.strip_suffix(".jsonl").and_then(|n| n.parse::<usize>().ok()).is_some_and(|n| n < copy.talk.pieces);
    let mut all: Seen = std::fs::read_dir(dir).into_iter().flatten().flatten().filter_map(|f| {
        let about = f.metadata().ok()?;
        Some((f.file_name().into_string().ok()?, about.len(), about.modified().ok()))
    }).filter(|(name, ..)| counts(name) || name == "talk.json").collect();
    all.sort();
    all
}

fn said(dir: &Path, files: &Seen) -> Vec<Item> {
    files.iter().filter(|(name, ..)| name.ends_with(".jsonl")).flat_map(|(name, ..)| {
        let bytes = std::fs::read(dir.join(name)).unwrap_or_default();
        bytes.split(|b| *b == b'\n').filter_map(|line| serde_json::from_slice(line).ok()).collect::<Vec<Item>>()
    }).collect()
}

impl Copy {
    /// Its machine may have gone to sleep in the middle of something.
    fn state(&self) -> SessionState {
        let live = matches!(self.talk.state, SessionState::Working | SessionState::WaitingInput);
        if live && chrono::Utc::now().timestamp_millis() - self.talk.last_ms > FRESH_MS { SessionState::Idle } else { self.talk.state }
    }

    fn listed(&self) -> Listed {
        let t = &self.talk;
        Listed {
            session: t.session.clone(),
            title: t.title.clone(),
            workspace_id: self.project.clone(),
            cwd: String::new(),
            started_ms: t.started_ms,
            state: self.state(),
            task: None,
            agent: t.agent,
            parent: t.parent.clone(),
            parent_on: None,
            spent: t.spent,
            review: t.review,
            automation: t.automation.clone(),
            unread: Vec::new(),
            until: None,
            gone_on: None,
        }
    }
}

/// How it is told to an agent that goes on with it: the beginning, which says what it is
/// about, and as much of the end as fits.
fn told(talk: &Talk, items: &[Item]) -> String {
    let mut lines: Vec<String> = Vec::new();
    for item in items.iter().filter(|i| i.parent.is_none()) {
        lines.push(match &item.body {
            Body::Person { text, files, .. } => format!("<person>\n{}\n</person>", super::files::told(text, files)),
            Body::Text { text } => format!("<agent>\n{text}\n</agent>"),
            Body::Tool { tool, input, .. } => {
                let about = ["file_path", "path", "command", "pattern", "query", "url"].iter().find_map(|k| input[*k].as_str()).unwrap_or_default();
                let about: String = about.chars().take(200).collect();
                format!("<tool>{tool} {about}</tool>")
            }
            Body::Subagent { title, .. } => format!("<tool>Agent {title}</tool>"),
            _ => continue,
        });
    }
    let size = |l: &String| l.chars().count() + 1;
    let first = lines.first().map_or(0, size).min(TOLD / 4);
    let (mut left, mut from) = (TOLD - first, lines.len());
    while from > 1 && size(&lines[from - 1]) <= left {
        from -= 1;
        left -= size(&lines[from]);
    }
    let mut kept: Vec<String> = lines.first().map(|l| l.chars().take(TOLD / 4).collect()).into_iter().collect();
    if from > 1 {
        kept.push(format!("[{} more, which do not fit here]", from - 1));
    }
    kept.extend(lines.drain(from.max(1).min(lines.len())..));
    format!(
        "This conversation was held on another computer, {}, and goes on here. What was said in it is below. What the tools \
         gave back is not, so look again at whatever you need. The paths are of that computer: this project's folder here is \
         the one you are in.\n\n<conversation>\n{}\n</conversation>\n\nThis is what the person says now:",
        talk.machine, kept.join("\n"),
    )
}

impl Conversations {
    fn copies(&self) -> Vec<Copy> {
        let mut all = lock(&self.shared.copies.all);
        all.get_or_insert_with(|| copies(&self.shared.core.store().dir.clone())).clone()
    }

    /// Something came from another machine.
    pub fn talks_came(&self) {
        *lock(&self.shared.copies.all) = None;
        (self.shared.listed)();
    }

    fn copy(&self, session: &str) -> Result<Copy, WireError> {
        self.copies().into_iter().find(|c| c.talk.session == session).ok_or_else(gone)
    }

    /// What went on from each: the session, and when it was last written in as that was
    /// known then. Of several the last.
    pub(super) fn gone_on(&self) -> HashMap<String, GoneOn> {
        let mut all: HashMap<String, GoneOn> = HashMap::new();
        let mut add = |from: Option<From>, session: String, machine: Option<String>| {
            let Some(from) = from else { return };
            let new = GoneOn { session, machine, last_ms: from.last_ms };
            let old = all.entry(from.session).or_insert_with(|| new.clone());
            if new.last_ms > old.last_ms {
                *old = new;
            }
        };
        for c in self.each() {
            let meta = lock(&c.state).meta.clone();
            add(meta.from, meta.session, None);
        }
        for c in self.copies() {
            add(c.talk.from, c.talk.session, Some(c.talk.machine));
        }
        all
    }

    /// The conversations on other machines, but for those that went on somewhere.
    pub fn talks(&self) -> Vec<TalkListed> {
        let gone_on = self.gone_on();
        let mut all: Vec<_> = self.copies().into_iter()
            .filter(|c| gone_on.get(&c.talk.session).is_none_or(|g| g.last_ms < c.talk.last_ms) && lock(&self.all).get(&c.talk.session).is_none())
            .map(|c| TalkListed { listed: c.listed(), machine: c.talk.machine.clone(), last_ms: c.talk.last_ms, on_task: c.talk.task, task_done: c.talk.done })
            .collect();
        all.sort_by(|a, b| (a.listed.started_ms, &a.listed.session).cmp(&(b.listed.started_ms, &b.listed.session)));
        all
    }

    /// As [`Conversation::read`], of one on another machine.
    pub async fn read_talk(&self, session: &str, since: u64) -> Result<Update, WireError> {
        let until = Instant::now() + PATIENCE;
        loop {
            if let Some(update) = self.look_at_talk(session, since)? {
                return Ok(update);
            }
            if Instant::now() >= until {
                // Nothing new, and that is an answer.
                return self.look_at_talk(session, u64::MAX)?.ok_or_else(gone);
            }
            tokio::time::sleep(LOOK).await;
        }
    }

    /// What is new after `since`, if anything is. After the greatest number there is, how
    /// it stands.
    fn look_at_talk(&self, session: &str, since: u64) -> Result<Option<Update>, WireError> {
        let copy = self.copy(session)?;
        let now = seen(&copy);
        let mut open = lock(&self.shared.copies.open);
        let at = open.iter().position(|(s, ..)| s == session);
        let (_, was, mut log) = at.map(|at| open.remove(at)).unwrap_or_else(|| (String::new(), Seen::new(), Log::of(Vec::new())));
        if was != now {
            for item in said(&copy.dir, &now) {
                match log.body(item.id) {
                    Some(body) if *body == item.body => {}
                    Some(_) => log.change(item.id, |body| *body = item.body),
                    None => { log.push(item.parent, item.body); }
                }
            }
            log.touch();
        }
        let asked = since == u64::MAX;
        // One it has never been at is from before a restart.
        let since = if asked { log.rev() } else if since > log.rev() { 0 } else { since };
        let update = (asked || since < log.rev()).then(|| {
            let runtime = self.shared.runtime(&copy.talk.runtime).map_or("Another agent", |r| r.name());
            let listed = copy.listed();
            let busy = matches!(listed.state, SessionState::Working);
            let (items, rev) = log.after(since);
            Update {
                head: Head {
                    runtime, busy, listed, activity: None, stopping: false, asks: Vec::new(), queue: Vec::new(), held: false,
                    mode: if copy.talk.task { Mode::Edits } else { Mode::Reads },
                },
                items: items.into_iter().cloned().collect(),
                more: rev < log.rev(),
                rev,
            }
        });
        open.insert(0, (session.into(), now, log));
        open.truncate(KEPT);
        Ok(update)
    }

    /// Go on here with a conversation of another machine, as a chat. That one stays as it
    /// is, and whoever writes there again has two.
    pub fn go_on(&self, session: &str, words: Words) -> Result<Listed, WireError> {
        let copy = self.copy(session)?;
        let words = self.shared.something(words, None)?;
        let items = said(&copy.dir, &seen(&copy));
        let Copy { talk, project, .. } = copy;
        let cwd = match &project {
            None => self.shared.disk.nowhere().to_string_lossy().into_owned(),
            Some(id) => self.folder(id)?,
        };
        self.shared.may_run(project.as_deref())?;
        let told = told(&talk, &items);
        let from = From { session: talk.session.clone(), last_ms: talk.last_ms };
        let started = self.begin(Beginning {
            pool: false,
            title: talk.title, workspace_id: project, cwd, work: None, words, told, origin: None, session: None, runs: None, review: false, automation: None, role: None,
            after: Some((items, from)),
            note: Some(format!("From here on it is on this computer. Before, it was on {}{}", talk.machine, if talk.task {
                ", and the changes it made are there. It goes on as a chat, which reads and changes nothing: make a task of it for that."
            } else { "." })),
        })?;
        Ok(started)
    }
}

/// Where a conversation went on.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GoneOn {
    pub session: String,
    /// If not on this one.
    pub machine: Option<String>,
    #[serde(skip)]
    pub last_ms: i64,
}

#[cfg(test)]
mod tests {
    use super::super::tests::{deck, rest, Deck};
    use super::*;

    /// Bring to `to` what `from` has, as the sync does.
    fn carry(from: &Deck, to: &Deck, project: Option<&str>) {
        let held = Held::of(from.dir.path());
        for own in held.all().into_iter().filter(|o| o.project.as_deref() == project) {
            let at = to.dir.path().join(project.unwrap_or("")).join(FOLDER).join(&own.session);
            std::fs::create_dir_all(&at).unwrap();
            for (name, text) in held.pieces(&own.session) {
                std::fs::write(at.join(name), text).unwrap();
            }
        }
        to.all.talks_came();
    }

    fn heard(deck: &Deck) -> String {
        std::fs::read_to_string(deck.dir.path().join("agent.told")).unwrap_or_default()
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn it_is_read_elsewhere_goes_on_there_and_comes_back() {
        let (a, b) = (deck(), deck());
        let first = a.all.start(None, "What is a relay?".into()).unwrap();
        rest(&a.all.get(&first.session).unwrap()).await;
        carry(&a, &b, None);

        let there = b.all.talks();
        assert_eq!((there.len(), there[0].listed.title.as_str(), there[0].listed.state), (1, "What is a relay?", SessionState::Done));
        assert!(b.all.list().is_empty(), "it is not one of this machine's own");
        let read = b.all.read_talk(&first.session, 0).await.unwrap();
        assert_eq!(read.items.len(), 2);
        assert!(b.all.look_at_talk(&first.session, read.rev).unwrap().is_none(), "nothing is new");

        let second = b.all.go_on(&first.session, "And who runs it?".into()).unwrap();
        let c = b.all.get(&second.session).unwrap();
        let all = rest(&c).await;
        assert_eq!((all[0].as_str(), all[1].as_str(), all[3].as_str(), all.len()), ("> What is a relay?", "hello", "> And who runs it?", 5), "{all:?}");
        let told = heard(&b);
        assert!(told.contains("What is a relay?") && told.contains("And who runs it?") && told.contains("held on another computer"), "{told}");
        assert!(b.all.talks().is_empty(), "the one it came from is not listed beside it");
        c.send("Thanks".into(), false).unwrap();
        rest(&c).await;
        assert_eq!(heard(&b).matches("held on another computer").count(), 1, "that is told once");

        // On the first machine it is known where it went on.
        carry(&b, &a, None);
        let own = a.all.list();
        assert_eq!(own[0].gone_on.as_ref().map(|g| g.session.as_str()), Some(second.session.as_str()));
        assert_eq!(a.all.talks().len(), 1);
        let third = a.all.go_on(&second.session, "Back here".into()).unwrap();
        rest(&a.all.get(&third.session).unwrap()).await;
        assert!(a.all.talks().is_empty());
        assert_eq!(a.all.list().iter().filter(|l| l.gone_on.is_none()).count(), 1);
        // And whoever writes in the first again has both.
        a.all.get(&first.session).unwrap().send("Still here".into(), false).unwrap();
        rest(&a.all.get(&first.session).unwrap()).await;
        assert_eq!(a.all.list().iter().filter(|l| l.gone_on.is_none()).count(), 2);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn what_is_said_there_meanwhile_is_seen() {
        let (a, b) = (deck(), deck());
        let one = a.all.start(None, "one".into()).unwrap();
        let c = a.all.get(&one.session).unwrap();
        rest(&c).await;
        carry(&a, &b, None);
        let read = b.all.read_talk(&one.session, 0).await.unwrap();
        c.send("two".into(), false).unwrap();
        rest(&c).await;
        carry(&a, &b, None);
        let more = b.all.read_talk(&one.session, read.rev).await.unwrap();
        assert_eq!(more.items.iter().map(|i| i.id).collect::<Vec<_>>(), [2, 3]);
        // After a restart the count begins anew.
        assert_eq!(b.all.read_talk(&one.session, more.rev + 100).await.unwrap().items.len(), 4);
    }

    #[test]
    fn a_long_one_is_told_by_its_beginning_and_its_end() {
        let talk = Talk {
            session: "S".into(), title: "t".into(), machine: "laptop".into(), started_ms: 0, last_ms: 0, state: SessionState::Done, runtime: "claude".into(),
            task: false, done: false, agent: None, parent: None, review: false, automation: None, spent: 0, from: None, pieces: 0,
        };
        let items: Vec<Item> = (0..200).map(|id| Item { id, parent: None, body: Body::Text { text: format!("{id}:{}", "я".repeat(2000)) } }).collect();
        let text = told(&talk, &items);
        assert!(text.contains("0:я") && text.contains("199:я") && !text.contains("\n100:я") && text.contains("more, which do not fit"), "{}", text.len());
        assert!(text.chars().count() < TOLD + 1000);
        let short = told(&talk, &items[..2]);
        assert!(short.contains("1:я") && !short.contains("do not fit"));
        assert!(told(&talk, &[]).contains("laptop"));
    }

    #[test]
    fn a_machine_that_went_to_sleep_is_not_at_work() {
        let now = chrono::Utc::now().timestamp_millis();
        let copy = |last_ms| Copy {
            talk: Talk {
                session: "S".into(), title: "t".into(), machine: "laptop".into(), started_ms: 0, last_ms, state: SessionState::Working, runtime: "claude".into(),
                task: true, done: false, agent: None, parent: None, review: false, automation: None, spent: 0, from: None, pieces: 0,
            },
            project: None, dir: PathBuf::new(),
        };
        assert_eq!((copy(now).state(), copy(now - 2 * FRESH_MS).state()), (SessionState::Working, SessionState::Idle));
    }
}
