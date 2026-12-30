//! What this machine shares with the person's others (ADR-0032).
//!
//! `sync::cloud` moves files. This is what stands between them and the store: a round
//! writes the projects and scenarios out as files, exchanges, and takes in what came.
//! Nothing of the store is held while the server is asked.
//!
//! A project that comes and has the repository of one that is here already is not taken
//! in before a person has said whether they are one. Until then the one here is not
//! shared either, or both would be there for good.

use super::{taken, Core};
use crate::model::{Skill, Workspace};
use crate::sync::git::normalise_repo;
use crate::sync::cloud::http::{self, Http};
use crate::sync::cloud::keys::Door;
use crate::sync::cloud::wire::{Refusal, Server};
use crate::sync::cloud::{files, merge, Member};
use crate::sync::identity;
use crate::sync::projection::{merge_skill, merge_workspace, project_skill, project_workspace, WireSkill, WireWorkspace};
use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Mutex;

#[derive(Default)]
pub struct Vault {
    /// Whoever changes what this machine knows of the vault.
    one: Mutex<()>,
    last: Mutex<Last>,
}

/// How the last round went.
#[derive(Default, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
struct Last {
    done_ms: Option<i64>,
    problem: Option<String>,
    /// Files that stay here, being too large or not text.
    odd: BTreeSet<String>,
}

/// What a round changed, for whoever shows it.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Came {
    pub projects: bool,
    pub memory: bool,
    /// Conversations of other machines.
    pub talks: bool,
    /// Anything a person sees on the page about it.
    pub told: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Machine {
    id: String,
    name: String,
    added_ms: i64,
    me: bool,
}

/// Two projects that may be one: `came` is of another machine, and `mine` is here.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Alike {
    pub came: String,
    pub came_name: String,
    pub mine: String,
    pub mine_name: String,
    pub repo: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Shown {
    /// Whether there is a server to sync through.
    server: bool,
    on: bool,
    machines: Vec<Machine>,
    every: bool,
    /// The projects that travel, by id.
    shared: Vec<String>,
    /// Those that do and are not on this machine.
    away: Vec<Away>,
    alike: Vec<Alike>,
    #[serde(flatten)]
    last: Last,
}

#[derive(Serialize)]
struct Away {
    id: String,
    name: String,
}

fn said(why: Refusal) -> String {
    why.to_string()
}

fn disk(e: std::io::Error) -> Refusal {
    Refusal::Said(format!("What is synced could not be saved: {e}."))
}

fn json<T: Serialize>(of: &T) -> Value {
    serde_json::to_value(of).expect("it is plain data")
}

fn pretty<T: Serialize>(of: &T) -> String {
    serde_json::to_string_pretty(of).expect("it is plain data")
}

fn read<T: DeserializeOwned>(at: &Path) -> Option<(String, T)> {
    let text = std::fs::read_to_string(at).ok()?;
    let of = serde_json::from_str(&text).ok()?;
    Some((text, of))
}

/// What `file` says once what was changed from `was` to `is` is changed in it. What this
/// release does not know of stays in it.
fn changed<T: Serialize>(was: &T, is: &T, file: &str) -> String {
    merge::json(&pretty(was), &pretty(is), file).unwrap_or_else(|| pretty(is))
}

fn write(at: &Path, was: Option<&str>, text: &str) -> std::io::Result<()> {
    if was == Some(text) {
        return Ok(());
    }
    std::fs::create_dir_all(at.parent().expect("it is under the root"))?;
    crate::store::Store::write_atomic(&at.to_path_buf(), text)
}

/// Write a project out. The record keeps what this machine cannot say of it, such as the
/// repository of one that has no folder here.
fn write_project(root: &Path, w: &Workspace) -> std::io::Result<()> {
    let at = root.join(&w.id).join("workspace.json");
    let Some((text, there)) = read::<WireWorkspace>(&at) else { return write(&at, None, &pretty(&project_workspace(w))) };
    let taken_in = merge_workspace(&there, Some(w));
    let mut out = if json(&taken_in) == json(w) { text.clone() } else { changed(&project_workspace(&taken_in), &project_workspace(w), &text) };
    // Each machine may know it by another address, so the first one stands.
    if let (None, Some(url)) = (&there.repo, identity::repo_url(w)) {
        if let Ok(mut of) = serde_json::from_str::<Value>(&out) {
            of["repo"] = url.into();
            out = pretty(&of);
        }
    }
    write(&at, Some(&text), &out)
}

fn write_scenario(root: &Path, s: &Skill) -> std::io::Result<()> {
    let at = root.join("scenarios").join(format!("{}.json", s.id));
    let Some((text, there)) = read::<WireSkill>(&at) else { return write(&at, None, &pretty(&project_skill(s))) };
    let taken_in = merge_skill(&there, Some(s));
    if json(&taken_in) == json(s) {
        return Ok(());
    }
    write(&at, Some(&text), &changed(&project_skill(&taken_in), &project_skill(s), &text))
}

struct Stored {
    projects: Vec<Workspace>,
    scenarios: Vec<Skill>,
}

impl Core {
    fn vault_server(&self) -> Result<Http, String> {
        let dir = self.store().dir.clone();
        http::chosen(&dir)?.map(Http::new).ok_or_else(|| "Sync needs a server. Add yours in Settings, under “Your own servers”.".into())
    }

    fn vault_member(&self) -> Result<Member, Refusal> {
        let dir = self.store().dir.clone();
        self.member_at(&dir).map_err(Refusal::Said)?.ok_or_else(|| Refusal::Said("The sync is not on here.".into()))
    }

    fn member_at(&self, dir: &Path) -> Result<Option<Member>, String> {
        Ok(Member::load(dir)?.map(|m| m.with_talks(Box::new(crate::conversation::talks::Held::of(dir)))))
    }

    fn stored(&self) -> Result<Stored, Refusal> {
        let store = self.store();
        let read = || Ok(Stored { projects: store.try_workspaces()?, scenarios: store.try_skills()? });
        read().map_err(disk)
    }

    /// What repository each project is of, where that is not known yet. Git is asked, so
    /// nothing is held meanwhile.
    fn learn_repositories(&self) -> Result<(), Refusal> {
        let mut asked = self.stored()?.projects;
        if !identity::refresh(&mut asked) {
            return Ok(());
        }
        let store = self.store();
        let mut now = store.try_workspaces().map_err(disk)?;
        for w in &mut now {
            if let Some(of) = asked.iter().find(|a| a.id == w.id && a.path == w.path) {
                w.repo = of.repo.clone();
            }
        }
        store.save_workspaces(&now).map_err(disk)
    }

    pub fn read_vault(&self) -> Result<Shown, String> {
        let dir = self.store().dir.clone();
        let last = taken(&self.vault.last).clone();
        let server = http::chosen(&dir)?.is_some();
        let Some(m) = Member::load(&dir)? else {
            return Ok(Shown { server, on: false, machines: vec![], every: false, shared: vec![], away: vec![], alike: vec![], last });
        };
        let mut machines: Vec<Machine> = m.machines().iter()
            .map(|(id, k)| Machine { id: id.clone(), name: k.name.clone(), added_ms: k.added_ms, me: id == m.me() }).collect();
        machines.sort_by_key(|k| (!k.me, k.added_ms));
        let projects = self.stored().map_err(said)?.projects;
        Ok(Shown {
            server,
            on: true,
            machines,
            every: m.every(),
            shared: projects.iter().filter(|w| m.chosen().contains(&w.id)).map(|w| w.id.clone()).collect(),
            away: m.away().iter().map(|(id, name)| Away { id: id.clone(), name: name.clone() }).collect(),
            alike: alike(&dir, &m, &projects),
            last,
        })
    }

    /// Begin a vault with this machine. The answer is the recovery key, which is shown
    /// once and kept nowhere.
    pub fn make_vault(&self, every: bool) -> Result<String, String> {
        self.make_vault_at(&self.vault_server()?, every)
    }

    fn make_vault_at(&self, server: &dyn Server, every: bool) -> Result<String, String> {
        let _one = taken(&self.vault.one);
        let dir = self.store().dir.clone();
        if Member::load(&dir)?.is_some() {
            return Err("The sync is on here already.".into());
        }
        let (mut m, key) = Member::create(&dir, server, &crate::peer::machine_name()).map_err(said)?;
        m.set_every(every).map_err(said)?;
        *taken(&self.vault.last) = Last::default();
        Ok(key.to_string())
    }

    /// Go into the vault of another machine, by its code or by the recovery key.
    pub fn join_vault(&self, code: &str, every: bool) -> Result<(), String> {
        self.join_vault_at(&self.vault_server()?, code, every)
    }

    fn join_vault_at(&self, server: &dyn Server, code: &str, every: bool) -> Result<(), String> {
        let _one = taken(&self.vault.one);
        let dir = self.store().dir.clone();
        if Member::load(&dir)?.is_some() {
            return Err("The sync is on here already. Turn it off first to use another code.".into());
        }
        let mut m = Member::join(&dir, server, &Door::read(code).ok_or("This is not a code of the sync. It is 28 letters and digits.")?, &crate::peer::machine_name()).map_err(said)?;
        m.set_every(every).map_err(said)?;
        *taken(&self.vault.last) = Last::default();
        Ok(())
    }

    fn in_vault<T>(&self, act: impl FnOnce(&mut Member, &dyn Server) -> Result<T, Refusal>) -> Result<T, String> {
        let server = self.vault_server()?;
        let _one = taken(&self.vault.one);
        act(&mut self.vault_member().map_err(said)?, &server).map_err(said)
    }

    /// A code for one more machine.
    pub fn invite_to_vault(&self) -> Result<String, String> {
        self.in_vault(|m, server| m.code(server)).map(|door| door.to_string())
    }

    pub fn renew_vault_key(&self) -> Result<String, String> {
        self.in_vault(|m, server| m.new_recovery(server)).map(|door| door.to_string())
    }

    pub fn remove_from_vault(&self, machine: &str) -> Result<(), String> {
        self.in_vault(|m, server| m.remove(server, machine))
    }

    /// Stop on this machine, or with `everywhere` delete what the server has. The files
    /// of every machine stay.
    pub fn leave_vault(&self, everywhere: bool) -> Result<(), String> {
        let server = self.vault_server()?;
        let _one = taken(&self.vault.one);
        let m = self.vault_member().map_err(said)?;
        if everywhere { m.erase(&server) } else { m.leave(&server) }.map_err(said)?;
        *taken(&self.vault.last) = Last::default();
        Ok(())
    }

    /// Whether `project` travels, or with none of them all, those to come as well.
    pub fn share_project(&self, project: Option<&str>, travels: bool) -> Result<(), String> {
        let _one = taken(&self.vault.one);
        let mut m = self.vault_member().map_err(said)?;
        let Some(project) = project else {
            if travels {
                let all: Vec<String> = m.kept().iter().cloned().collect();
                let here = self.stored().map_err(said)?.projects;
                for p in all.iter().filter(|p| here.iter().any(|w| w.id == **p)) {
                    m.choose(p, true).map_err(said)?;
                }
            }
            return m.set_every(travels).map_err(said);
        };
        if !self.stored().map_err(said)?.projects.iter().any(|w| w.id == project) {
            return Err("There is no such project.".into());
        }
        m.choose(project, travels).map_err(said)
    }

    /// Have a project here that travels and that this machine did without.
    pub fn bring_project(&self, project: &str) -> Result<(), String> {
        let _one = taken(&self.vault.one);
        self.vault_member().and_then(|mut m| m.bring_back(project)).map_err(said)
    }

    /// Whether `came` and `mine` are one project.
    pub fn answer_alike(&self, came: &str, mine: &str, same: bool) -> Result<(), String> {
        self.in_vault(|m, server| self.answer_alike_at(m, server, came, mine, same))
    }

    fn answer_alike_at(&self, m: &mut Member, server: &dyn Server, came: &str, mine: &str, same: bool) -> Result<(), Refusal> {
        if !same {
            return m.keep_apart(came, mine);
        }
        let projects = self.stored()?.projects;
        if projects.iter().any(|w| w.id == came) || !projects.iter().any(|w| w.id == mine) {
            return Err(Refusal::Said("This was answered already.".into()));
        }
        m.same(server, &off(m, &projects), came, mine)
    }

    /// One round, if the sync is on. What is wrong is kept for [`Core::read_vault`].
    pub fn sync_vault(&self) -> Came {
        let server = match self.vault_server() {
            Ok(server) => server,
            Err(_) => return Came::default(),
        };
        self.sync_vault_at(&server)
    }

    fn sync_vault_at(&self, server: &dyn Server) -> Came {
        let _one = taken(&self.vault.one);
        let dir = self.store().dir.clone();
        let mut came = Came::default();
        let before = taken(&self.vault.last).clone();
        let mut last = Last { problem: None, ..before.clone() };
        match self.member_at(&dir) {
            Ok(None) => return came,
            Err(why) => last.problem = Some(why),
            Ok(Some(mut m)) => {
                let was = (m.machines().clone(), m.chosen().clone(), m.away().clone());
                match self.round(&mut m, server, &mut came) {
                    Ok(odd) => {
                        came.told |= was != (m.machines().clone(), m.chosen().clone(), m.away().clone());
                        (last.done_ms, last.odd) = (Some(chrono::Utc::now().timestamp_millis()), odd);
                    }
                    Err(Refusal::Out) => {
                        last = Last { problem: Some("This machine was taken out of the sync, or the sync was deleted from another one. Everything that was here is still here.".into()), ..Last::default() };
                        if let Err(why) = m.forget() {
                            last.problem = Some(said(why));
                        }
                    }
                    Err(why) => last.problem = Some(said(why)),
                }
            }
        }
        came.told |= came.projects || last.problem != before.problem || last.odd != before.odd || before.done_ms.is_none();
        *taken(&self.vault.last) = last;
        came
    }

    fn round(&self, m: &mut Member, server: &dyn Server, came: &mut Came) -> Result<BTreeSet<String>, Refusal> {
        let root = self.store().dir.clone();
        self.learn_repositories()?;
        if m.pending() {
            self.take_in(m, None, came)?;
        }
        let mut odd = BTreeSet::new();
        // The second time is for what is to travel only now that the rest has come.
        for _ in 0..2 {
            let before = self.stored()?;
            for p in m.let_go() {
                if !before.projects.iter().any(|w| w.id == p) {
                    m.part(&p)?;
                }
            }
            before.projects.iter().try_for_each(|w| write_project(&root, w)).map_err(disk)?;
            before.scenarios.iter().try_for_each(|s| write_scenario(&root, s)).map_err(disk)?;
            let moved = m.exchange(server, &off(m, &before.projects))?;
            odd = moved.odd;
            came.memory |= moved.received.iter().any(|p| p.ends_with(".md") || p.starts_with("Diaries/"));
            came.talks |= moved.received.iter().any(|p| files::talk(p).is_some());
            came.told |= moved.received.contains("plans.json");
            self.take_in(m, Some(&before), came)?;

            let here = self.stored()?.projects;
            let held: BTreeSet<String> = alike(&root, m, &here).into_iter().map(|a| a.mine).collect();
            let more: Vec<_> = here.iter().map(|w| &w.id).filter(|p| m.every() && !m.chosen().contains(*p) && !m.kept().contains(*p) && !held.contains(*p)).collect();
            if more.is_empty() {
                break;
            }
            for p in more {
                m.choose(p, true)?;
            }
        }
        Ok(odd)
    }

    /// Make of the files that came what the store has. `before` is the store as it was
    /// written out, and what a person changed in it since is written into the files first.
    fn take_in(&self, m: &mut Member, before: Option<&Stored>, came: &mut Came) -> Result<(), Refusal> {
        let store = self.store();
        let root = store.dir.clone();
        let was = store.try_workspaces().map_err(disk)?;
        let scenarios_were = store.try_skills().map_err(disk)?;
        if let Some(before) = before {
            for w in &was {
                let at = root.join(&w.id).join("workspace.json");
                let old = before.projects.iter().find(|b| b.id == w.id).filter(|b| json(*b) != json(w));
                if let (Some(old), Ok(text)) = (old, std::fs::read_to_string(&at)) {
                    write(&at, Some(&text), &changed(&project_workspace(old), &project_workspace(w), &text)).map_err(disk)?;
                }
            }
            for s in &scenarios_were {
                let at = root.join("scenarios").join(format!("{}.json", s.id));
                let old = before.scenarios.iter().find(|b| b.id == s.id).filter(|b| json(*b) != json(s));
                if let (Some(old), Ok(text)) = (old, std::fs::read_to_string(&at)) {
                    write(&at, Some(&text), &changed(&project_skill(old), &project_skill(s), &text)).map_err(disk)?;
                }
            }
        }

        // A project that was deleted from every other machine stays, as it may have work
        // in it here. Only one that never had a folder goes with it.
        let mut now: Vec<Workspace> = was.iter()
            .filter(|w| !(w.path.is_empty() && m.gone(&format!("{}/workspace.json", w.id))))
            .map(|w| read::<WireWorkspace>(&root.join(&w.id).join("workspace.json")).map_or_else(|| w.clone(), |(_, there)| Workspace { id: w.id.clone(), ..merge_workspace(&there, Some(w)) }))
            .collect();
        let asked: BTreeSet<String> = alike(&root, m, &was).into_iter().map(|a| a.came).collect();
        for p in m.chosen().iter().filter(|p| !asked.contains(*p) && !was.iter().any(|w| w.id == **p)) {
            if let Some((_, there)) = read::<WireWorkspace>(&root.join(p).join("workspace.json")) {
                now.push(Workspace { id: p.clone(), ..merge_workspace(&there, None) });
            }
        }
        if json(&now) != json(&was) {
            store.save_workspaces(&now).map_err(disk)?;
            came.projects = true;
        }

        let mut scenarios: Vec<Skill> = scenarios_were.iter()
            .filter(|s| !m.gone(&format!("scenarios/{}.json", s.id)))
            .map(|s| read::<WireSkill>(&root.join("scenarios").join(format!("{}.json", s.id))).map_or_else(|| s.clone(), |(_, there)| Skill { id: s.id.clone(), ..merge_skill(&there, Some(s)) }))
            .collect();
        if let Ok(files) = std::fs::read_dir(root.join("scenarios")) {
            let mut names: Vec<String> = files.flatten().filter_map(|f| f.file_name().to_str()?.strip_suffix(".json").map(str::to_string)).filter(|n| !n.starts_with('.')).collect();
            names.sort();
            for id in names.into_iter().filter(|id| !scenarios_were.iter().any(|s| s.id == *id)) {
                if let Some((_, there)) = read::<WireSkill>(&root.join("scenarios").join(format!("{id}.json"))) {
                    scenarios.push(Skill { id, ..merge_skill(&there, None) });
                }
            }
        }
        if json(&scenarios) != json(&scenarios_were) {
            store.save_skills(&scenarios).map_err(disk)?;
            came.told = true;
        }
        if m.pending() { m.taken_in() } else { Ok(()) }
    }
}

/// What the projects that do not travel are called.
fn off(m: &Member, projects: &[Workspace]) -> BTreeSet<String> {
    let on = |name: &str| projects.iter().any(|w| w.name == name && m.chosen().contains(&w.id));
    projects.iter().filter(|w| !m.chosen().contains(&w.id) && !on(&w.name)).map(|w| w.name.clone()).collect()
}

/// The projects that came and were not taken in, each with one here of the same repository.
fn alike(root: &Path, m: &Member, here: &[Workspace]) -> Vec<Alike> {
    let of: BTreeMap<String, Vec<&Workspace>> = here.iter().fold(BTreeMap::new(), |mut all, w| {
        if let Some(url) = identity::repo_url(w) {
            all.entry(normalise_repo(url)).or_insert_with(Vec::new).push(w);
        }
        all
    });
    m.chosen().iter()
        .filter(|p| !m.away().contains_key(*p) && !here.iter().any(|w| w.id == **p))
        .filter_map(|p| {
            let (_, came) = read::<WireWorkspace>(&root.join(p).join("workspace.json"))?;
            let repo = came.repo?;
            let mine = of.get(&normalise_repo(&repo))?.iter().find(|w| !m.is_apart(p, &w.id))?;
            Some(Alike { came: p.clone(), came_name: came.name, mine: mine.id.clone(), mine_name: mine.name.clone(), repo })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::tests::bare;
    use crate::model::{Schedule, SchedulePreset};
    use crate::sync::cloud::fake::Fake;
    use std::sync::atomic::Ordering;

    struct Desk {
        core: Core,
        dir: tempfile::TempDir,
    }

    impl Desk {
        fn new() -> Desk {
            let (core, _, dir) = bare();
            Desk { core, dir }
        }

        /// A project with a folder, which is a checkout of `repo` if it is of one.
        fn has(&self, id: &str, name: &str, repo: Option<&str>) -> &Desk {
            let at = self.dir.path().join("code").join(id);
            std::fs::create_dir_all(&at).unwrap();
            if let Some(url) = repo {
                for args in [&["init", "-q"][..], &["remote", "add", "origin", url]] {
                    assert!(std::process::Command::new("git").arg("-C").arg(&at).args(args).status().unwrap().success());
                }
            }
            self.core.save_workspace(Workspace {
                id: id.into(), name: name.into(), path: at.to_str().unwrap().into(), color: "#61afef".into(), github: None, tracker: None, repo: None,
            }).unwrap();
            self
        }

        fn put(&self, path: &str, text: &str) -> &Desk {
            let at = self.dir.path().join(path);
            std::fs::create_dir_all(at.parent().unwrap()).unwrap();
            std::fs::write(at, text).unwrap();
            self
        }

        fn get(&self, path: &str) -> String {
            std::fs::read_to_string(self.dir.path().join(path)).unwrap_or_default()
        }

        fn sync(&self, server: &Fake) -> Came {
            let came = self.core.sync_vault_at(server);
            assert_eq!(self.shown().last.problem, None);
            came
        }

        fn shown(&self) -> Shown {
            self.core.read_vault().unwrap()
        }

        fn projects(&self) -> Vec<(String, String, bool)> {
            self.core.workspaces().unwrap().into_iter().map(|w| (w.id, w.name, !w.path.is_empty())).collect()
        }

        fn answer(&self, server: &Fake, same: bool) {
            let one = self.shown().alike.first().cloned().expect("a question");
            self.core.answer_alike_at(&mut self.core.vault_member().unwrap(), server, &one.came, &one.mine, same).unwrap();
        }
    }

    fn project(id: &str, name: &str, folder: bool) -> (String, String, bool) {
        (id.into(), name.into(), folder)
    }

    /// Both share everything, and each has synced.
    fn meet(server: &Fake, a: &Desk, b: &Desk) {
        a.core.make_vault_at(server, true).unwrap();
        a.sync(server);
        let code = a.core.vault_member().unwrap().code(server).unwrap().to_string();
        b.core.join_vault_at(server, &code, true).unwrap();
        b.sync(server);
        a.sync(server);
    }

    /// Nothing is written over and over by two machines that each say it their way.
    fn quiet(server: &Fake, all: &[&Desk]) {
        all.iter().for_each(|d| { d.sync(server); });
        for d in all {
            let asked = server.asked.load(Ordering::SeqCst);
            assert_eq!(d.sync(server), Came::default());
            assert_eq!(server.asked.load(Ordering::SeqCst), asked + 1);
        }
    }

    const REPO: &str = "https://github.com/acme/shop.git";

    #[test]
    fn a_project_comes_without_its_folder_and_goes_on_in_both() {
        let (server, a, b) = (Fake::default(), Desk::new(), Desk::new());
        a.has("p1", "Shop", Some(REPO)).put("p1/Facts.md", "- one\n");
        a.core.save_skill(Skill {
            id: "s1".into(), name: "Nightly".into(), icon: "moon".into(), prompt: "tidy".into(), workspace_id: Some("p1".into()), works: false, profile: None, pinned_by_migration: false,
            schedule: Some(Schedule { preset: SchedulePreset::Hourly { minute: 5 }, defaults: Default::default(), enabled: true }),
        }).unwrap();
        meet(&server, &a, &b);
        assert_eq!(b.projects(), [project("p1", "Shop", false)]);
        assert_eq!(b.get("p1/Facts.md"), "- one\n");
        assert!(!b.core.skills()[0].schedule.as_ref().unwrap().enabled && a.core.skills()[0].schedule.as_ref().unwrap().enabled);
        assert_eq!(b.shown().machines.len(), 2);
        quiet(&server, &[&a, &b]);
        assert!(b.get("p1/workspace.json").contains(REPO), "the one without a folder does not take the repository out");

        let folder = b.dir.path().join("mine");
        std::fs::create_dir_all(&folder).unwrap();
        b.core.add_project(folder.to_str().unwrap(), Some("p1")).unwrap();
        let mut w = a.core.workspaces().unwrap().remove(0);
        w.name = "Store".into();
        a.core.save_workspace(w).unwrap();
        a.sync(&server);
        assert!(b.sync(&server).projects);
        assert_eq!(b.projects(), [project("p1", "Store", true)]);
        assert!(!b.get("p1/workspace.json").contains("mine"), "no path leaves");
        quiet(&server, &[&a, &b]);

        a.core.remove_skill("s1").unwrap();
        a.sync(&server);
        b.sync(&server);
        assert!(b.core.skills().is_empty());
        quiet(&server, &[&a, &b]);
    }

    #[test]
    fn one_project_that_both_had_is_asked_about_and_becomes_one() {
        let (server, a, b) = (Fake::default(), Desk::new(), Desk::new());
        a.has("zz", "Shop", Some(REPO)).put("zz/Facts.md", "- of a\n- of both\n").put("zz/Sessions/2026-12/01-x.md", "# X\n");
        b.has("aa", "shop", Some("git@github.com:acme/shop.git")).has("own", "Own", None).put("aa/Facts.md", "- of b\n- of both\n");
        meet(&server, &a, &b);
        assert_eq!(b.projects(), [project("aa", "shop", true), project("own", "Own", true)], "it is not here twice");
        assert_eq!(b.shown().shared, ["own"], "and the one here waits for the answer");
        assert_eq!(a.projects().len(), 2);
        quiet(&server, &[&a, &b]);

        b.answer(&server, true);
        quiet(&server, &[&b, &a]);
        assert_eq!(b.projects()[0], project("aa", "shop", true), "with its id, its name and its folder");
        assert!(b.shown().alike.is_empty() && b.shown().shared.contains(&"aa".to_string()));
        assert_eq!(a.projects().len(), 2, "nothing new over there");
        for (d, id) in [(&a, "zz"), (&b, "aa")] {
            let facts = d.get(&format!("{id}/Facts.md"));
            assert!(["- of a", "- of b", "- of both"].iter().all(|l| facts.lines().filter(|x| x == l).count() == 1), "{facts}");
            assert_eq!(d.get(&format!("{id}/Sessions/2026-12/01-x.md")), "# X\n");
        }
        assert!(b.get("aa/workspace.json").contains("\"aa\"") && a.get("zz/workspace.json").contains("\"zz\""));
        assert!(!b.dir.path().join("zz").exists());

        // And both go on under their own names.
        b.core.save_skill(Skill { id: "s".into(), name: "N".into(), icon: "i".into(), prompt: "p".into(), workspace_id: Some("aa".into()), works: false, profile: None, pinned_by_migration: false, schedule: None }).unwrap();
        b.put("aa/Sessions/2026-12/02-y.md", "# Y\n");
        b.sync(&server);
        a.sync(&server);
        assert_eq!(a.core.skills()[0].workspace_id.as_deref(), Some("zz"));
        assert_eq!(a.get("zz/Sessions/2026-12/02-y.md"), "# Y\n");
        quiet(&server, &[&a, &b]);
    }

    #[test]
    fn it_becomes_one_also_where_both_shared_theirs_before() {
        for b_first in [true, false] {
            let (server, a, b) = (Fake::default(), Desk::new(), Desk::new());
            b.has("bb", "Shop", None).put("bb/Facts.md", "- of b\n");
            meet(&server, &a, &b);
            a.core.remove_workspace("bb").unwrap();
            a.has("aa", "Shop", Some(REPO)).put("aa/Facts.md", "- of a\n");
            b.has("bb", "Shop", Some(REPO));
            a.sync(&server);
            b.sync(&server);
            a.core.bring_project("bb").unwrap();
            a.sync(&server);
            let asks = |d: &Desk| !d.shown().alike.is_empty();
            assert!(asks(&a) && asks(&b), "each has its own and the other's");
            let (first, then) = if b_first { (&b, &a) } else { (&a, &b) };
            first.answer(&server, true);
            then.sync(&server);
            if asks(then) { then.answer(&server, true); }
            quiet(&server, &[&a, &b, &a]);
            assert_eq!((a.projects(), b.projects()), (vec![project("aa", "Shop", true)], vec![project("bb", "Shop", true)]), "{b_first}");
            assert!(!asks(&a) && !asks(&b));
            for (d, id) in [(&a, "aa"), (&b, "bb")] {
                let facts = d.get(&format!("{id}/Facts.md"));
                assert!(facts.contains("- of a") && facts.contains("- of b"), "{b_first} {id}: {facts}");
                assert_eq!(d.shown().shared, [id]);
            }
        }
    }

    #[test]
    fn two_that_only_look_alike_stay_two() {
        let (server, a, b) = (Fake::default(), Desk::new(), Desk::new());
        a.has("a1", "Shop", Some(REPO));
        b.has("b1", "Shop", Some(REPO));
        meet(&server, &a, &b);
        b.answer(&server, false);
        b.sync(&server);
        assert_eq!(b.projects(), [project("b1", "Shop", true), project("a1", "Shop", false)]);
        assert_eq!(b.shown().shared.len(), 2);
        a.sync(&server);
        assert_eq!(a.shown().alike.len(), 1, "it is a question there too");
        a.answer(&server, false);
        quiet(&server, &[&a, &b]);
        assert_eq!(a.projects().len(), 2);
    }

    #[test]
    fn a_project_removed_from_one_machine_stays_on_the_other() {
        let (server, a, b) = (Fake::default(), Desk::new(), Desk::new());
        a.has("p1", "Shop", None).has("p2", "Blog", None).put("p1/Facts.md", "- one\n");
        meet(&server, &a, &b);
        b.core.remove_workspace("p1").unwrap();
        b.sync(&server);
        a.put("p1/Facts.md", "- one\n- two\n");
        quiet(&server, &[&a, &b]);
        assert_eq!((a.projects().len(), b.projects().len()), (2, 1));
        assert_eq!(b.shown().away.iter().map(|w| w.name.as_str()).collect::<Vec<_>>(), ["Shop"]);
        assert!(a.shown().shared.contains(&"p1".to_string()));

        b.core.bring_project("p1").unwrap();
        b.sync(&server);
        assert_eq!(b.projects().len(), 2);
        assert_eq!(b.get("p1/Facts.md"), "- one\n- two\n");
        quiet(&server, &[&a, &b]);
    }

    #[test]
    fn a_project_that_is_not_to_travel_any_more_stays_on_both() {
        let (server, a, b) = (Fake::default(), Desk::new(), Desk::new());
        a.has("p1", "Shop", None);
        meet(&server, &a, &b);
        b.core.share_project(Some("p1"), false).unwrap();
        quiet(&server, &[&b, &a]);
        assert_eq!((a.projects().len(), b.projects().len()), (1, 1));
        assert!(a.shown().shared.is_empty(), "nor does the machine that shares everything share it again");
        a.has("p2", "Blog", None);
        a.sync(&server);
        assert_eq!(a.shown().shared, ["p2"], "but what is new it does");
        a.core.share_project(None, true).unwrap();
        quiet(&server, &[&a, &b]);
        assert_eq!(b.shown().shared.len(), 2);
    }

    #[test]
    fn what_a_person_changes_during_a_round_is_not_lost() {
        let (server, a, b) = (Fake::default(), Desk::new(), Desk::new());
        a.has("p1", "Shop", None);
        meet(&server, &a, &b);
        let before = b.core.stored().unwrap();
        let mut w = b.core.workspaces().unwrap().remove(0);
        w.color = "#000000".into();
        b.core.save_workspace(w).unwrap();
        b.put("p1/workspace.json", "{\"id\":\"p1\",\"name\":\"Store\",\"color\":\"#61afef\",\"later\":1}");
        b.core.take_in(&mut b.core.vault_member().unwrap(), Some(&before), &mut Came::default()).unwrap();
        let now = b.core.workspaces().unwrap().remove(0);
        assert_eq!((now.name.as_str(), now.color.as_str()), ("Store", "#000000"));
        quiet(&server, &[&b, &a, &b]);
        assert!(a.get("p1/workspace.json").contains("later"), "and what this release does not know of goes on");
    }

    #[test]
    fn a_machine_that_was_taken_out_says_so_and_keeps_everything() {
        let (server, a, b) = (Fake::default(), Desk::new(), Desk::new());
        a.has("p1", "Shop", None);
        meet(&server, &a, &b);
        let other = a.shown().machines.into_iter().find(|m| !m.me).unwrap().id;
        a.core.vault_member().unwrap().remove(&server, &other).unwrap();
        assert!(b.core.sync_vault_at(&server).told);
        let shown = b.shown();
        assert!(!shown.on && shown.last.problem.unwrap().contains("taken out"));
        assert_eq!(b.projects().len(), 1);
        assert_eq!(b.core.sync_vault_at(&server), Came::default());

        server.down.store(true, Ordering::SeqCst);
        assert!(a.core.sync_vault_at(&server).told);
        assert!(a.shown().last.problem.unwrap().contains("could not be reached"));
        assert!(!a.core.sync_vault_at(&server).told, "it is said once");
    }

    /// A conversation as the daemon keeps it, with these lines said in it.
    fn talk(d: &Desk, session: &str, project: Option<&str>, said: &[&str]) {
        let meta = serde_json::json!({
            "session": session, "title": "About it", "workspaceId": project, "cwd": "/somewhere/secret", "startedMs": 1, "state": "done",
            "runtimeSession": null, "queue": [], "held": false,
        });
        let items: String = said.iter().enumerate().map(|(id, text)| format!("{}\n", serde_json::json!({ "id": id, "kind": "text", "text": text }))).collect();
        d.put(&format!("conversations/{session}.json"), &meta.to_string()).put(&format!("conversations/{session}.jsonl"), &items);
    }

    #[test]
    fn conversations_travel_with_their_project_and_only_from_where_they_are_held() {
        let (server, a, b) = (Fake::default(), Desk::new(), Desk::new());
        a.has("p1", "Shop", None).has("p2", "Secret", None);
        talk(&a, "01A", Some("p1"), &["hello"]);
        talk(&a, "01B", None, &["about nothing"]);
        talk(&a, "01C", Some("p2"), &["not for others"]);
        a.core.make_vault_at(&server, true).unwrap();
        a.core.share_project(Some("p2"), false).unwrap();
        a.sync(&server);
        let code = a.core.vault_member().unwrap().code(&server).unwrap().to_string();
        b.core.join_vault_at(&server, &code, true).unwrap();
        assert!(b.sync(&server).talks);
        assert!(b.get("p1/Talks/01A/0000.jsonl").contains("hello") && b.get("Talks/01B/0000.jsonl").contains("about nothing"));
        assert!(b.get("p1/Talks/01A/talk.json").contains("About it") && !b.get("p1/Talks/01A/talk.json").contains("secret"));
        assert!(!b.dir.path().join("p2").exists());
        quiet(&server, &[&a, &b]);

        // What is said later follows, and what was sent is not sent again.
        let long = "x".repeat(150_000);
        talk(&a, "01A", Some("p1"), &["hello", &long, &long, "more"]);
        a.sync(&server);
        assert!(b.sync(&server).talks);
        assert!(b.get("p1/Talks/01A/0001.jsonl").contains("more"));
        quiet(&server, &[&a, &b]);

        // It goes with the one it is of, and stays where its project is not shared any more.
        std::fs::remove_file(a.dir.path().join("conversations/01B.json")).unwrap();
        a.core.share_project(Some("p1"), false).unwrap();
        a.sync(&server);
        b.sync(&server);
        assert!(!b.dir.path().join("Talks/01B").exists() && b.get("p1/Talks/01A/0000.jsonl").contains("hello"));
        quiet(&server, &[&a, &b]);
        a.core.share_project(Some("p1"), true).unwrap();
        talk(&a, "01A", Some("p1"), &["hello again"]);
        a.sync(&server);
        b.sync(&server);
        assert!(b.get("p1/Talks/01A/0000.jsonl").contains("hello again") && b.get("p1/Talks/01A/talk.json").contains("\"pieces\":1"));
        quiet(&server, &[&a, &b]);
    }

    #[test]
    fn a_machine_that_shares_only_what_it_chose_keeps_the_rest_apart() {
        let (server, home, work) = (Fake::default(), Desk::new(), Desk::new());
        let scenario = |id: &str, of: Option<&str>| Skill {
            id: id.into(), name: id.into(), icon: "i".into(), prompt: "p".into(), workspace_id: of.map(Into::into), works: false, profile: None, pinned_by_migration: false, schedule: None,
        };
        home.has("h1", "Garden", None).put("plans.json", "{\"of\":\"home\"}");
        home.core.save_skill(scenario("sh", None)).unwrap();
        talk(&home, "01H", None, &["at home"]);
        work.has("w1", "Payroll", None).has("w2", "Notes", None).put("plans.json", "{\"of\":\"work\"}").put("w1/Facts.md", "- secret\n");
        work.core.save_skill(scenario("sw", None)).unwrap();
        work.core.save_skill(scenario("s2", Some("w2"))).unwrap();
        talk(&work, "01W", None, &["at work"]);

        home.core.make_vault_at(&server, true).unwrap();
        home.sync(&server);
        let code = home.core.vault_member().unwrap().code(&server).unwrap().to_string();
        work.core.join_vault_at(&server, &code, false).unwrap();
        quiet(&server, &[&work, &home, &work]);
        assert_eq!((home.projects().len(), home.core.skills().len()), (1, 1), "nothing of work is at home");
        assert!(home.get("plans.json").contains("home") && !home.dir.path().join("Talks/01W").exists());
        assert!(work.get("plans.json").contains("work") && !work.dir.path().join("Talks/01H").exists());
        assert!(work.core.skills().iter().all(|s| s.id != "sh"));

        work.core.share_project(Some("w2"), true).unwrap();
        quiet(&server, &[&work, &home]);
        assert_eq!(home.projects().len(), 2);
        assert!(home.core.skills().iter().any(|s| s.id == "s2") && home.core.skills().iter().all(|s| s.id != "sw"));
        assert!(!home.dir.path().join("w1").exists());

        // One that is taken out of its project is only where that was done.
        work.core.save_skill(scenario("s2", None)).unwrap();
        quiet(&server, &[&work, &home]);
        assert!(home.core.skills().iter().all(|s| s.id != "s2") && work.core.skills().iter().any(|s| s.id == "s2" && s.workspace_id.is_none()));

        // What was passed over comes once everything is shared here too.
        work.core.share_project(None, true).unwrap();
        quiet(&server, &[&work, &home, &work]);
        assert!(work.core.skills().iter().any(|s| s.id == "sh") && home.core.skills().iter().any(|s| s.id == "sw"));
        assert!(work.dir.path().join("Talks/01H").exists() && home.dir.path().join("w1").exists());
    }

    #[test]
    fn conversations_of_one_project_that_both_had_are_together_afterwards() {
        for (mine, theirs) in [("aa", "zz"), ("zz", "aa")] {
            let (server, a, b) = (Fake::default(), Desk::new(), Desk::new());
            a.has(theirs, "Shop", Some(REPO));
            b.has(mine, "shop", Some(REPO));
            talk(&a, "01A", Some(theirs), &["of a"]);
            talk(&b, "01B", Some(mine), &["of b"]);
            meet(&server, &a, &b);
            b.answer(&server, true);
            quiet(&server, &[&b, &a]);
            quiet(&server, &[&b, &a]);
            assert!(b.get(&format!("{mine}/Talks/01A/0000.jsonl")).contains("of a"), "{mine}");
            assert!(a.get(&format!("{theirs}/Talks/01B/0000.jsonl")).contains("of b"), "{mine}");
        }
    }

    /// As the daemon does it, where the server of `cloud/` runs: see `sync::cloud::tests`.
    #[test]
    fn through_the_real_server() {
        let of = |name: &str| std::env::var(name).ok();
        let (Some(url), Some(token)) = (of("COWORK_SYNC_TEST_URL"), of("COWORK_SYNC_TEST_TOKEN")) else { return };
        let (a, b) = (Desk::new(), Desk::new());
        for d in [&a, &b] {
            d.put("sync-server.json", &serde_json::json!({ "url": url, "token": token }).to_string());
            assert!(d.shown().server);
        }
        a.has("zz", "Shop", Some(REPO)).put("zz/Facts.md", "- of a\n");
        b.has("aa", "Shop", Some(REPO)).put("aa/Facts.md", "- of b\n");
        let long: String = (0..60_000).map(|n| format!("{} ", n * 7919)).collect();
        talk(&a, "01A", Some("zz"), &["said on a", &long, "and more"]);
        let key = a.core.make_vault(true).unwrap();
        a.core.sync_vault();
        b.core.join_vault(&a.core.invite_to_vault().unwrap(), true).unwrap();
        b.core.sync_vault();
        let q = b.shown().alike.remove(0);
        b.core.answer_alike(&q.came, &q.mine, true).unwrap();
        for d in [&b, &a, &b] {
            d.core.sync_vault();
            assert_eq!(d.shown().last.problem, None);
        }
        for (d, id) in [(&a, "zz"), (&b, "aa")] {
            let facts = d.get(&format!("{id}/Facts.md"));
            assert!(facts.contains("- of a") && facts.contains("- of b"), "{facts}");
            assert_eq!((d.projects().len(), d.shown().machines.len()), (1, 2));
        }
        assert!(b.get("aa/Talks/01A/0000.jsonl").contains("said on a") && b.get("aa/Talks/01A/0001.jsonl").contains("and more"));
        let new = a.core.renew_vault_key().unwrap();
        let c = Desk::new();
        c.put("sync-server.json", &a.get("sync-server.json"));
        assert!(c.core.join_vault(&key, true).unwrap_err().contains("not open"));
        c.core.join_vault(&new, true).unwrap();
        c.core.sync_vault();
        assert_eq!(c.projects(), [project("zz", "Shop", false)]);
        a.core.leave_vault(true).unwrap();
        b.core.sync_vault();
        assert!(!b.shown().on && b.projects().len() == 1);
    }
}
