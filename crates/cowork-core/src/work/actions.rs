//! A project's actions: commands a person starts by name in the project's folder and in
//! every working copy of it, with a record of each place.
//!
//! An action is not an automation with a command for a prompt, and is a type of its own
//! (#416). An automation is an agent's work and may run on a schedule. An action is one
//! command, always belongs to a project, and is only ever started by a person: a command
//! that is to run unattended belongs to the machine's own scheduler. Like a recipe, only
//! what a person saved is run, and it never comes from the repository.
//!
//! # How many at once
//!
//! As many as the machine takes tasks, and at most [`MOST`]. What is heavy, by the rule the
//! queue of heavy commands goes by, runs one at a time: the point of an action is ten
//! copies, and ten builds at once are what makes a machine unusable. It does not wait in
//! that queue, since a person started it and is looking.

use super::recipe::{self, Ran};
use super::{secrets, Task};
use crate::conversation::{heavy, machine};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

const MOST: usize = 4;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Action {
    pub id: String,
    pub name: String,
    pub command: String,
}

/// A folder of the project: its own, or a working copy.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Place {
    pub folder: String,
    /// The task or the branch it is of. `None` for the project's own folder.
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Went {
    Waiting,
    Running,
    Ok,
    Failed,
    Stopped,
}

/// How it went in one place. One that failed is that place's alone.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Record {
    #[serde(flatten)]
    pub place: Place,
    pub went: Went,
    pub ms: u64,
    /// The end of what it printed.
    pub tail: String,
}

/// The last time an action was started.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Round {
    /// As it was then.
    pub command: String,
    pub started_ms: i64,
    pub ended_ms: Option<i64>,
    pub records: Vec<Record>,
}

/// What is kept of one project.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Book {
    #[serde(default)]
    pub actions: Vec<Action>,
    /// By the action's id.
    #[serde(default)]
    pub rounds: BTreeMap<String, Round>,
}

/// A project's, as the page is given them.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Of {
    pub workspace_id: String,
    #[serde(flatten)]
    pub book: Book,
}

struct Live {
    round: Round,
    stop: Arc<AtomicBool>,
}

/// What a command is given.
pub struct Given {
    pub env: Vec<(String, String)>,
    /// Asked for each place. One that cannot be read keeps the command from running there.
    pub secrets: Box<secrets::Read<'static>>,
}

/// A project and one of its actions.
type Key = (String, String);

pub struct Actions {
    dir: PathBuf,
    live: Mutex<HashMap<Key, Live>>,
    /// Held while a file is read and written again.
    file: Mutex<()>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Actions {
    pub fn open(dir: PathBuf) -> Actions {
        Actions { dir, live: Default::default(), file: Default::default() }
    }

    fn path(&self, workspace: &str) -> PathBuf {
        self.dir.join(format!("{workspace}.json"))
    }

    fn load(&self, workspace: &str) -> Result<Book, String> {
        match std::fs::read_to_string(self.path(workspace)) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Book::default()),
            read => read.map_err(|e| e.to_string()).and_then(|t| serde_json::from_str(&t).map_err(|e| e.to_string()))
                .map_err(|e| format!("the project's actions could not be read ({e})")),
        }
    }

    /// Change what is kept. A file that cannot be read is left as it is.
    fn change<T>(&self, workspace: &str, with: impl FnOnce(&mut Book) -> T) -> Result<T, String> {
        let _held = lock(&self.file);
        let mut book = self.load(workspace)?;
        let said = with(&mut book);
        std::fs::create_dir_all(&self.dir)
            .and_then(|()| crate::store::Store::write_atomic(&self.path(workspace), &serde_json::to_string_pretty(&book)?))
            .map_err(|e| format!("could not write the actions down ({e})"))?;
        Ok(said)
    }

    /// A project's actions, each with the last time it ran.
    pub fn of(&self, workspace: &str) -> Result<Book, String> {
        let mut book = self.load(workspace)?;
        for round in book.rounds.values_mut().filter(|r| r.ended_ms.is_none()) {
            // Written down when it began, and nobody is running it now.
            for r in round.records.iter_mut().filter(|r| matches!(r.went, Went::Waiting | Went::Running)) {
                r.went = Went::Stopped;
            }
            round.ended_ms = Some(round.started_ms);
        }
        let live = lock(&self.live);
        for ((_, action), l) in live.iter().filter(|((of, _), _)| of == workspace) {
            book.rounds.insert(action.clone(), l.round.clone());
        }
        Ok(book)
    }

    /// Have these for a project's actions. What ran of one that is not among them is forgotten.
    pub fn save(&self, workspace: &str, actions: Vec<Action>) -> Result<Vec<Action>, String> {
        let actions: Vec<Action> = actions.into_iter()
            .map(|a| Action { id: a.id, name: a.name.trim().into(), command: a.command.trim().into() }).collect();
        for (n, a) in actions.iter().enumerate() {
            if a.id.is_empty() || a.name.is_empty() || a.command.is_empty() {
                return Err("an action has a name and a command".into());
            }
            if actions[..n].iter().any(|b| b.id == a.id) {
                return Err("two actions are the same one".into());
            }
        }
        if let Some((_, gone)) = lock(&self.live).keys().find(|(of, id)| of == workspace && !actions.iter().any(|a| a.id == *id)) {
            let name = self.load(workspace)?.actions.into_iter().find(|a| a.id == *gone).map(|a| a.name).unwrap_or_default();
            return Err(format!("{name} is running. Stop it first"));
        }
        self.change(workspace, |book| {
            book.rounds.retain(|id, _| actions.iter().any(|a| a.id == *id));
            book.actions.clone_from(&actions);
        })?;
        Ok(actions)
    }

    /// Forget a project's.
    pub fn forget(&self, workspace: &str) {
        // No longer live, so that it is not written down once it has stopped.
        lock(&self.live).retain(|(of, _), l| {
            let other = of != workspace;
            l.stop.fetch_or(!other, Ordering::SeqCst);
            other
        });
        let _ = std::fs::remove_file(self.path(workspace));
    }

    /// Run one in `places`, on threads of its own. `given` is asked for on one of them, since it
    /// takes seconds. `tell` is called when anything is not what it was.
    pub fn start(
        self: &Arc<Self>, workspace: &str, id: &str, places: Vec<Place>, now_ms: i64,
        given: impl FnOnce() -> Given + Send + 'static, tell: impl Fn() + Send + Sync + 'static,
    ) -> Result<(), String> {
        let action = self.load(workspace)?.actions.into_iter().find(|a| a.id == id).ok_or("there is no such action")?;
        if places.is_empty() {
            return Err("there is nowhere to run it".into());
        }
        let key: Key = (workspace.into(), id.into());
        let stop = Arc::new(AtomicBool::new(false));
        let records = places.into_iter().map(|place| Record { place, went: Went::Waiting, ms: 0, tail: String::new() }).collect();
        let round = Round { command: action.command.clone(), started_ms: now_ms, ended_ms: None, records };
        {
            let mut live = lock(&self.live);
            if live.contains_key(&key) {
                return Err(format!("{} is running already", action.name));
            }
            live.insert(key.clone(), Live { round: round.clone(), stop: stop.clone() });
        }
        let count = round.records.len();
        if let Err(why) = self.change(workspace, |book| book.rounds.insert(id.into(), round)) {
            lock(&self.live).remove(&key);
            return Err(why);
        }
        tell();
        let at_once = if heavy::is_heavy(&action.command, &[]) { 1 } else { (machine::takes() as usize).min(MOST) };
        let this = self.clone();
        std::thread::spawn(move || {
            let given = given();
            let next = AtomicUsize::new(0);
            std::thread::scope(|scope| {
                for _ in 0..at_once.min(count) {
                    scope.spawn(|| loop {
                        let n = next.fetch_add(1, Ordering::SeqCst);
                        if n >= count {
                            break;
                        }
                        this.run_one(&key, n, &action.command, &given, &stop);
                        tell();
                    });
                }
            });
            this.finish(&key);
            tell();
        });
        Ok(())
    }

    fn run_one(&self, key: &Key, n: usize, command: &str, given: &Given, stop: &AtomicBool) {
        let set = |went: Went, ran: Option<Ran>| {
            let mut live = lock(&self.live);
            let record = &mut live.get_mut(key)?.round.records[n];
            record.went = went;
            if let Some(ran) = ran {
                (record.ms, record.tail) = (ran.ms, ran.tail);
            }
            Some(record.place.clone())
        };
        if stop.load(Ordering::SeqCst) {
            set(Went::Stopped, None);
            return;
        }
        let Some(place) = set(Went::Running, None) else { return };
        let env = super::with_port(&given.env, place.port.unwrap_or(0));
        let folder = Path::new(&place.folder);
        let ran = (given.secrets)(folder).map_or_else(
            |why| Ran { command: command.into(), ok: false, ms: 0, tail: format!("It did not run. {why}") },
            |values| recipe::run_until(command, folder, &env, &values, stop),
        );
        let went = if ran.ok { Went::Ok } else if stop.load(Ordering::SeqCst) { Went::Stopped } else { Went::Failed };
        set(went, Some(ran));
    }

    fn finish(&self, key: &Key) {
        let Some(mut round) = lock(&self.live).get(key).map(|l| l.round.clone()) else { return };
        round.ended_ms = Some(chrono::Utc::now().timestamp_millis());
        // Down before it is no longer live, so that nobody reads it as cut short.
        if let Err(e) = self.change(&key.0, |book| book.rounds.insert(key.1.clone(), round)) {
            eprintln!("warning: how an action went was not kept: {e}");
        }
        lock(&self.live).remove(key);
    }

    pub fn stop(&self, workspace: &str, id: &str) {
        if let Some(l) = lock(&self.live).get(&(workspace.to_string(), id.to_string())) {
            l.stop.store(true, Ordering::SeqCst);
        }
    }

    /// Whether any is at work.
    pub fn busy(&self) -> bool {
        !lock(&self.live).is_empty()
    }

    /// Stop them all, and give each a moment to be written down.
    pub fn end(&self) {
        lock(&self.live).values().for_each(|l| l.stop.store(true, Ordering::SeqCst));
        let since = Instant::now();
        while self.busy() && since.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

/// The project's folder and every working copy of it: those of tasks, and those a person
/// made. One on no branch counts too, since an action is about a folder and not about what
/// is checked out in it. A folder that is in no repository is one place.
pub fn places(folder: &Path, tasks: &[Task]) -> Vec<Place> {
    let own = Place { folder: folder.to_string_lossy().into_owned(), name: None, port: None };
    let mut all = vec![own];
    let Ok(inside) = super::copy::git(folder, &["rev-parse", "--show-prefix"]) else { return all };
    let Ok(listed) = super::copy::git(folder, &["worktree", "list", "--porcelain"]) else { return all };
    let real = |p: &Path| p.canonicalize().ok();
    let here = real(folder);
    for block in listed.split("\n\n") {
        let field = |name: &str| block.lines().find_map(|l| l.strip_prefix(name).map(str::trim));
        let Some(path) = field("worktree ").map(PathBuf::from) else { continue };
        if block.lines().any(|l| l == "bare" || l.starts_with("prunable")) {
            continue;
        }
        let at = if inside.is_empty() { path.clone() } else { path.join(inside.trim_end_matches('/')) };
        if !at.is_dir() || real(&at) == here {
            continue;
        }
        let task = tasks.iter().find(|t| real(Path::new(&t.copy.path)) == real(&path));
        let name = task.map(|t| t.title.clone())
            .or_else(|| field("branch ").map(|b| b.trim_start_matches("refs/heads/").to_string()))
            .unwrap_or_else(|| path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
        all.push(Place { folder: at.to_string_lossy().into_owned(), name: Some(name), port: task.and_then(|t| t.port) });
    }
    all
}

#[cfg(test)]
mod tests {
    use super::super::copy::tests::{project, run};
    use super::*;

    impl Default for Given {
        fn default() -> Given {
            Given { env: Vec::new(), secrets: Box::new(|_| Ok(Vec::new())) }
        }
    }

    fn act(id: &str, command: &str) -> Action {
        Action { id: id.into(), name: id.into(), command: command.into() }
    }

    fn book(actions: Vec<Action>) -> (tempfile::TempDir, Arc<Actions>) {
        let dir = tempfile::tempdir().unwrap();
        let all = Arc::new(Actions::open(dir.path().join("actions")));
        all.save("w", actions).unwrap();
        (dir, all)
    }

    fn at(folder: &Path, name: &str) -> Place {
        std::fs::create_dir_all(folder).unwrap();
        Place { folder: folder.to_string_lossy().into_owned(), name: Some(name.into()), port: None }
    }

    fn ended(all: &Actions, id: &str) -> Round {
        let since = Instant::now();
        loop {
            let round = all.of("w").unwrap().rounds.remove(id).unwrap();
            if round.ended_ms.is_some() {
                return round;
            }
            assert!(since.elapsed() < Duration::from_secs(20), "it did not end: {round:?}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn went(round: &Round) -> Vec<Went> {
        round.records.iter().map(|r| r.went).collect()
    }

    #[test]
    fn one_that_fails_somewhere_is_done_everywhere_else() {
        let (dir, all) = book(vec![act("a", "test ! -e bad && echo $COWORK_PORT")]);
        let places: Vec<Place> = ["one", "bad", "two"].iter().map(|n| at(&dir.path().join(n), n)).collect();
        std::fs::write(dir.path().join("bad/bad"), "").unwrap();
        let mut places = places;
        places[2].port = Some(5174);
        all.start("w", "a", places, 7, Given::default, || {}).unwrap();
        let round = ended(&all, "a");
        assert_eq!(went(&round), [Went::Ok, Went::Failed, Went::Ok]);
        assert_eq!(round.records[2].tail.trim(), "5174");
        // And it is kept.
        assert_eq!(Actions::open(dir.path().join("actions")).of("w").unwrap().rounds["a"], round);
    }

    #[test]
    fn it_does_not_run_twice_at_once_and_stops_when_told() {
        let (dir, all) = book(vec![act("a", "sleep 60")]);
        let places: Vec<Place> = (0..6).map(|n| at(&dir.path().join(n.to_string()), "x")).collect();
        all.start("w", "a", places.clone(), 0, Given::default, || {}).unwrap();
        assert!(all.start("w", "a", places, 0, Given::default, || {}).unwrap_err().contains("already"));
        assert!(all.save("w", vec![]).unwrap_err().contains("Stop it first"));
        all.stop("w", "a");
        assert_eq!(went(&ended(&all, "a")), [Went::Stopped; 6]);
        all.save("w", vec![]).unwrap();
        assert_eq!(all.of("w").unwrap(), Book::default());
    }

    #[test]
    fn one_of_a_project_that_was_removed_stops_and_leaves_nothing() {
        let (dir, all) = book(vec![act("a", "echo $$ > ../pid; exec sleep 60")]);
        all.start("w", "a", vec![at(&dir.path().join("x"), "x")], 0, Given::default, || {}).unwrap();
        let since = Instant::now();
        let pid = loop {
            if let Some(pid) = std::fs::read_to_string(dir.path().join("pid")).ok().and_then(|p| p.trim().parse::<i32>().ok()) {
                break pid;
            }
            assert!(since.elapsed() < Duration::from_secs(20));
            std::thread::sleep(Duration::from_millis(20));
        };
        all.forget("w");
        while unsafe { libc::kill(pid, 0) } == 0 {
            assert!(since.elapsed() < Duration::from_secs(20), "it still runs");
            std::thread::sleep(Duration::from_millis(20));
        }
        std::thread::sleep(Duration::from_millis(100));
        assert!(!all.path("w").exists() && !all.busy());
    }

    #[test]
    fn what_was_running_when_the_deck_ended_was_stopped() {
        let (dir, all) = book(vec![act("a", "true")]);
        let round = Round {
            command: "true".into(), started_ms: 5, ended_ms: None,
            records: vec![Record { place: at(dir.path(), "x"), went: Went::Running, ms: 0, tail: String::new() }],
        };
        all.change("w", |b| b.rounds.insert("a".into(), round)).unwrap();
        let round = all.of("w").unwrap().rounds.remove("a").unwrap();
        assert_eq!((went(&round), round.ended_ms), (vec![Went::Stopped], Some(5)));
    }

    #[test]
    fn heavy_ones_go_one_at_a_time() {
        let (dir, all) = book(vec![act("a", "make -v >/dev/null 2>&1; mkdir ../held || exit 1; sleep 0.1; rmdir ../held")]);
        let places: Vec<Place> = (0..3).map(|n| at(&dir.path().join(n.to_string()), "x")).collect();
        all.start("w", "a", places, 0, Given::default, || {}).unwrap();
        assert_eq!(went(&ended(&all, "a")), [Went::Ok; 3]);
    }

    #[test]
    fn a_file_that_cannot_be_read_is_not_written_over() {
        let (_dir, all) = book(vec![act("a", "true")]);
        std::fs::write(all.path("w"), "{ not json").unwrap();
        assert!(all.of("w").is_err());
        assert!(all.save("w", vec![act("b", "true")]).is_err());
        assert_eq!(std::fs::read_to_string(all.path("w")).unwrap(), "{ not json");
        assert!(all.save("w", vec![act("b", " ")]).unwrap_err().contains("a name and a command"));
    }

    #[test]
    fn it_runs_in_every_copy_and_in_the_same_folder_of_it() {
        let (dir, repo) = project();
        std::fs::create_dir_all(repo.join("app")).unwrap();
        std::fs::write(repo.join("app/a"), "").unwrap();
        run(&repo, &["add", "."]);
        super::super::copy::tests::commit(&repo, "app");
        let by_hand = dir.path().join("by-hand");
        run(&repo, &["worktree", "add", "-q", "-b", "fix/x", by_hand.to_str().unwrap()]);
        let detached = dir.path().join("loose");
        run(&repo, &["worktree", "add", "-q", "--detach", detached.to_str().unwrap()]);
        let gone = dir.path().join("gone");
        run(&repo, &["worktree", "add", "-q", "-b", "gone", gone.to_str().unwrap()]);
        std::fs::remove_dir_all(&gone).unwrap();

        let of = |all: Vec<Place>| all.into_iter().map(|p| p.name.unwrap_or_default()).collect::<Vec<_>>();
        assert_eq!(of(places(&repo, &[])), ["", "fix/x", "loose"]);
        let inside = places(&repo.join("app"), &[]);
        assert!(inside[1].folder.ends_with("by-hand/app"), "{inside:?}");
        assert_eq!(of(places(dir.path(), &[])), [""], "a folder in no repository is one place");
    }

    #[test]
    fn a_secret_is_given_and_not_kept_and_without_it_nothing_runs() {
        let dir = tempfile::tempdir().unwrap();
        let all = Arc::new(Actions::open(dir.path().join("kept")));
        all.save("w", vec![act("a", "echo has $KEY")]).unwrap();
        let bad = dir.path().join("bad");
        std::fs::create_dir(&bad).unwrap();
        let locked = bad.clone();
        let given = move || Given { env: Vec::new(), secrets: Box::new(move |f| if f == locked { Err("KEY: it is locked.".into()) } else { Ok(vec![("KEY".into(), "sesame".into())]) }) };
        all.start("w", "a", vec![at(dir.path(), "x"), at(&bad, "y")], 0, given, || {}).unwrap();
        while all.busy() {
            std::thread::sleep(Duration::from_millis(10));
        }
        let round = &all.of("w").unwrap().rounds["a"];
        assert_eq!(round.records.iter().map(|r| (r.went, r.tail.as_str())).collect::<Vec<_>>(), [(Went::Ok, "has •••"), (Went::Failed, "It did not run. KEY: it is locked.")]);
        assert!(!std::fs::read_to_string(dir.path().join("kept/w.json")).unwrap().contains("sesame"));
    }
}
