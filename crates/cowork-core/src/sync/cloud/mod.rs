//! Sync between one person's machines, through a vault only they can read (ADR-0032).
//!
//! A machine keeps what it knows of the vault in `.sync/` of the config directory: its
//! keys, the version of every record, and each file as it was when this machine and the
//! vault last agreed. That last one is what two changes are merged against, and what
//! tells a file deleted here from one that has not come yet.
//!
//! [`Member::exchange`] is one round of it: read what is new, merge it into the files,
//! and write what is different here. Everything it does to the disk can be done twice,
//! so a round cut short anywhere is finished by the next.

pub mod files;
pub mod http;
pub mod keys;
pub mod merge;
pub mod talks;
pub mod wire;

#[cfg(test)]
pub mod fake;
#[cfg(test)]
mod tests;

use crate::store::Store;
use files::{Choice, Kind};
use keys::{Door, Key, Said, Vault};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::{Path, PathBuf};
use wire::{At, DoorLeft, Refusal, Server, Write};

const DIR: &str = ".sync";
/// How long a code for another machine is good for.
pub const OPEN_FOR: u64 = 10 * 60;
/// How often a round is begun again because another machine wrote in between.
const ROUNDS: usize = 6;

/// A machine in the vault, as the others know it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Machine {
    pub name: String,
    /// What the next key is sealed to for it.
    public: String,
    pub added_ms: i64,
}

/// The door the recovery key opens: what the server calls it, and what is sealed to it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Recovery {
    name: String,
    public: String,
}

/// What lies at a door.
#[derive(Serialize, Deserialize)]
struct Handed {
    vault: Vault,
    admission: Key,
}

/// The last version of a record this machine has seen.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Known {
    version: u64,
    /// A hash of what it said, or nothing when there is no file any more.
    said: Option<String>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct State {
    vault: Vault,
    me: String,
    token: Key,
    box_key: Key,
    machines: BTreeMap<String, Machine>,
    recovery: Option<Recovery>,
    cursor: u64,
    known: BTreeMap<String, Known>,
    /// The projects that travel.
    on: BTreeSet<String>,
    /// Those that do not any more, until every machine can hear so.
    leaving: BTreeSet<String>,
    /// Files came that the rest of the app has not taken in yet.
    pending: bool,
    /// What a project is called in the vault, and here, where that is not the same. Both
    /// machines had it before they met.
    names: BTreeMap<String, String>,
    /// Projects that travel and that this machine does without, with what they are called.
    away: BTreeMap<String, String>,
    /// Every project here is to travel, but for those a person said no to.
    every: bool,
    kept: BTreeSet<String>,
    /// Pairs, as they are called here, that a person said are not one project.
    apart: BTreeSet<(String, String)>,
    /// The conversations of this machine as they were sent last, by session.
    #[serde(default)]
    sent: BTreeMap<String, talks::Sent>,
}

/// What is left of a project's own record, for a machine that does without it.
fn title(text: &str) -> Option<String> {
    let of: serde_json::Value = serde_json::from_str(text).ok()?;
    of.get("name").and_then(|n| n.as_str()).map(str::to_string)
}

/// A record with the id of the project in it changed, where it has one.
fn reword(path: &str, text: &str, name: impl Fn(&str) -> Option<String>) -> String {
    let field = if path.starts_with("scenarios/") { "workspaceId" } else if path.ends_with("/workspace.json") { "id" } else { return text.into() };
    let Ok(mut of) = serde_json::from_str::<serde_json::Value>(text) else { return text.into() };
    match of.get(field).and_then(|v| v.as_str()).and_then(name) {
        Some(other) => of[field] = other.into(),
        None => return text.into(),
    }
    serde_json::to_string_pretty(&of).expect("it is plain data")
}

/// What a round did.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Moved {
    /// The files that came, or went, or were merged.
    pub received: BTreeSet<String>,
    pub sent: usize,
    /// Those that stay here because they are too large or not text.
    pub odd: BTreeSet<String>,
}

/// This machine as a member of a vault.
pub struct Member {
    root: PathBuf,
    state: State,
    talks: Box<dyn talks::Talks>,
}

fn hash(text: &str) -> String {
    blake3::hash(text.as_bytes()).to_hex().to_string()
}

fn disk(what: &str) -> impl Fn(io::Error) -> Refusal + '_ {
    move |e| Refusal::Said(format!("{what}: {e}."))
}

fn device_path(id: &str) -> String {
    format!("{DIR}/machines/{id}")
}

const RECOVERY: &str = ".sync/recovery";

fn text<T: Serialize>(what: &T) -> String {
    serde_json::to_string(what).expect("it is plain data")
}

fn read_file(path: &Path) -> Result<Option<String>, Refusal> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(disk("A file could not be read")(e)),
    }
}

impl Member {
    /// The vault this machine is in, if it is in one.
    pub fn load(root: &Path) -> Result<Option<Member>, String> {
        match std::fs::read(root.join(DIR).join("state.json")) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .map(|state| Some(Member { root: root.into(), state, talks: Box::new(talks::Nothing) }))
                .map_err(|e| format!("What this machine knows of the sync cannot be read: {e}.")),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(format!("What this machine knows of the sync cannot be read: {e}.")),
        }
    }

    fn new(root: &Path, vault: Vault, name: &str) -> Member {
        let (me, box_key) = (keys::hex(&keys::random::<16>()), Key::fresh());
        let machine = Machine { name: name.into(), public: keys::public(&keys::box_of(&box_key)), added_ms: chrono::Utc::now().timestamp_millis() };
        Member {
            root: root.into(),
            state: State {
                vault, token: Key::fresh(), box_key, machines: [(me.clone(), machine)].into(), me, recovery: None,
                cursor: 0, known: BTreeMap::new(), on: BTreeSet::new(), leaving: BTreeSet::new(), pending: false,
                names: BTreeMap::new(), away: BTreeMap::new(), every: false, kept: BTreeSet::new(), apart: BTreeSet::new(), sent: BTreeMap::new(),
            },
            talks: Box::new(talks::Nothing),
        }
    }

    fn save(&self) -> Result<(), Refusal> {
        save(&self.root, &self.state)
    }

    fn token(&self) -> String {
        keys::hex(&self.state.token.0)
    }

    fn with<T>(&self, server: &dyn Server, ask: impl FnOnce(&At) -> Result<T, Refusal>) -> Result<T, Refusal> {
        ask(&At { server, vault: &self.state.vault.id, token: &self.token() })
    }

    /// The keys, sealed for whoever has `door`'s public half.
    fn left(&self, vault: &Vault, name: &str, public: &str, seconds: Option<u64>) -> Result<DoorLeft, Refusal> {
        let admission = Key::fresh();
        let sealed = keys::seal_to(public, &Handed { vault: vault.clone(), admission: admission.clone() }).map_err(Refusal::Said)?;
        Ok(DoorLeft { name: name.into(), sealed, admission: keys::hex(&admission.0), seconds })
    }

    /// Make a vault with this machine in it. The door is the recovery key, and this is
    /// the only time it is known here.
    pub fn create(root: &Path, server: &dyn Server, name: &str) -> Result<(Member, Door), Refusal> {
        let mut member = Member::new(root, Vault::fresh(), name);
        let (door, recovery) = recovery();
        let left = member.left(&member.state.vault, &recovery.name, &recovery.public, None)?;
        member.with(server, |at| at.create(&member.state.me, &left))?;
        member.state.recovery = Some(recovery);
        member.save()?;
        Ok((member, door))
    }

    /// Go in through a door: a code from a machine that is in, or the recovery key.
    pub fn join(root: &Path, server: &dyn Server, door: &Door, name: &str) -> Result<Member, Refusal> {
        let sealed = wire::knock(server, &door.name())?;
        let handed: Handed = keys::unseal(&door.key(), &sealed).ok_or(Refusal::NoDoor)?;
        let member = Member::new(root, handed.vault, name);
        // Before the server lets it in, or a crash in between leaves one nobody is.
        member.save()?;
        let let_in = member.with(server, |at| at.join(&member.state.me, &keys::hex(&handed.admission.0)));
        if let Err(why) = let_in {
            let _ = std::fs::remove_dir_all(root.join(DIR));
            return Err(why);
        }
        Ok(member)
    }

    /// A code that lets one more machine in.
    pub fn code(&self, server: &dyn Server) -> Result<Door, Refusal> {
        let door = Door::fresh();
        let left = self.left(&self.state.vault, &door.name(), &keys::public(&door.key()), Some(OPEN_FOR))?;
        self.with(server, |at| at.leave_door(&left))?;
        Ok(door)
    }

    /// Another recovery key in place of the one there is.
    pub fn new_recovery(&mut self, server: &dyn Server) -> Result<Door, Refusal> {
        let (door, recovery) = recovery();
        let left = self.left(&self.state.vault, &recovery.name, &recovery.public, None)?;
        self.with(server, |at| at.leave_door(&left))?;
        self.state.recovery = Some(recovery);
        self.save()?;
        Ok(door)
    }

    /// Put another machine out. It keeps what it has, and hears nothing new.
    pub fn remove(&mut self, server: &dyn Server, id: &str) -> Result<(), Refusal> {
        if id == self.state.me {
            return Err(Refusal::Said("This machine leaves by turning the sync off here.".into()));
        }
        // Whoever joined since the last round is to have the next key as well.
        self.pull(server, &Choice::default(), &mut Moved::default(), true)?;
        if !self.state.machines.contains_key(id) {
            return Ok(());
        }
        let next = self.state.vault.next_epoch();
        let mut boxes = BTreeMap::new();
        for (other, m) in self.state.machines.iter().filter(|(other, _)| *other != id) {
            boxes.insert(other.clone(), keys::seal_to(&m.public, &next).map_err(Refusal::Said)?);
        }
        let r = self.state.recovery.as_ref().ok_or_else(|| Refusal::Said("The recovery key is not known here yet. Sync once and try again.".into()))?;
        let left = self.left(&next, &r.name, &r.public, None)?;
        self.with(server, |at| at.rotate(next.epoch(), &boxes, &left))?;
        self.state.vault = next;
        self.state.machines.remove(id);
        self.save()
    }

    /// Stop syncing this machine. Its files stay.
    pub fn leave(self, server: &dyn Server) -> Result<(), Refusal> {
        match self.with(server, |at| at.leave()) {
            Ok(()) | Err(Refusal::Out) => self.forget(),
            Err(why) => Err(why),
        }
    }

    /// Delete the vault. Every machine keeps its files and stops.
    pub fn erase(self, server: &dyn Server) -> Result<(), Refusal> {
        match self.with(server, |at| at.erase()) {
            Ok(()) | Err(Refusal::Out) => self.forget(),
            Err(why) => Err(why),
        }
    }

    /// Forget the vault here, without telling it.
    pub fn forget(self) -> Result<(), Refusal> {
        std::fs::remove_dir_all(self.root.join(DIR)).map_err(disk("The sync could not be turned off here"))
    }

    pub fn me(&self) -> &str {
        &self.state.me
    }

    pub fn machines(&self) -> &BTreeMap<String, Machine> {
        &self.state.machines
    }

    pub fn chosen(&self) -> &BTreeSet<String> {
        &self.state.on
    }

    /// Whether `project` travels from now on, on every machine. Where it does not, each
    /// keeps what it has.
    pub fn choose(&mut self, project: &str, travels: bool) -> Result<(), Refusal> {
        if travels {
            self.state.kept.remove(project);
            self.state.leaving.remove(project);
            if self.state.on.insert(project.into()) {
                // It may be in the vault from another machine already.
                self.state.cursor = 0;
            }
        } else {
            self.state.kept.insert(project.into());
            if self.state.on.remove(project) {
                self.state.leaving.insert(project.into());
            }
        }
        self.save()
    }

    /// Whether every project here travels, also those to come, but for [`Member::kept`].
    pub fn every(&self) -> bool {
        self.state.every
    }

    pub fn set_every(&mut self, every: bool) -> Result<(), Refusal> {
        if every && !self.state.every {
            // What is of no project was passed over until now.
            self.state.cursor = 0;
        }
        self.state.every = every;
        self.save()
    }

    /// The projects a person said no to, here or on another machine.
    pub fn kept(&self) -> &BTreeSet<String> {
        &self.state.kept
    }

    /// The projects that travel and are not on this machine, by what they are called.
    pub fn away(&self) -> &BTreeMap<String, String> {
        &self.state.away
    }

    /// Whether the record of a file came or went from here, and there is one no more.
    pub fn gone(&self, path: &str) -> bool {
        self.state.known.get(path).is_some_and(|k| k.said.is_none()) && !self.root.join(path).exists()
    }

    /// The projects that travel, whose record was here and was taken away by whoever
    /// removed the project from this machine.
    pub fn let_go(&self) -> Vec<String> {
        let said = |p: &String| self.state.known.get(&format!("{p}/workspace.json")).is_some_and(|k| k.said.is_some());
        self.state.on.iter().filter(|p| said(p) && !self.root.join(p).join("workspace.json").exists()).cloned().collect()
    }

    /// Do without a project on this machine. The others keep it, and hear nothing of this.
    pub fn part(&mut self, project: &str) -> Result<(), Refusal> {
        let name = read_file(&self.base_at(&format!("{project}/workspace.json")))?.as_deref().and_then(title);
        let there = self.shared(project);
        self.drop_known(project)?;
        self.drop_talks(project);
        self.state.names.remove(&there);
        self.state.on.remove(project);
        self.state.on.insert(there.clone());
        self.state.away.insert(there.clone(), name.unwrap_or(there));
        self.save()
    }

    /// And have it here after all.
    pub fn bring_back(&mut self, project: &str) -> Result<(), Refusal> {
        if self.state.away.remove(project).is_some() {
            self.state.cursor = 0;
        }
        self.save()
    }

    /// Whether somebody said that these are two projects.
    pub fn is_apart(&self, a: &str, b: &str) -> bool {
        self.state.apart.contains(&pair(a, b))
    }

    pub fn keep_apart(&mut self, a: &str, b: &str) -> Result<(), Refusal> {
        self.state.apart.insert(pair(a, b));
        self.save()
    }

    /// `came`, which is of another machine, and `mine` are one project. It stays what it
    /// is called here, with its sessions and its folder, and in the vault there is one.
    pub fn same(&mut self, server: &dyn Server, off: &BTreeSet<String>, came: &str, mine: &str) -> Result<(), Refusal> {
        if came == mine || !self.state.on.contains(came) || self.state.names.values().any(|l| l == came) {
            return Err(Refusal::Said("This was answered already.".into()));
        }
        // Whatever is known here of either is there as well, so nothing below loses any.
        self.exchange(server, off)?;
        let both = self.state.on.contains(mine);
        // Two machines may answer at once, so which one stays is not up to who asks.
        if both && self.shared(mine).as_str() < came {
            self.choose(came, false)?;
            self.exchange(server, off)?;
        } else {
            if both {
                self.choose(mine, false)?;
                self.exchange(server, off)?;
            }
            // It comes again under the other name, so a copy of it is not needed.
            let copies = self.copies(came)?;
            self.drop_known(came)?;
            self.drop_known(mine)?;
            self.state.names.retain(|_, here| here != mine);
            self.state.names.insert(came.into(), mine.into());
            self.state.on.remove(came);
            self.state.on.insert(mine.into());
            self.state.kept.remove(mine);
            self.state.cursor = 0;
            // Only from here on, or a crash would tell the others that they were deleted.
            self.save()?;
            for at in copies {
                let _ = std::fs::remove_file(at);
            }
        }
        let _ = std::fs::remove_file(self.root.join(came).join("workspace.json"));
        crate::sync::identity::apply(&self.root, came, mine);
        self.exchange(server, off).map(|_| ())
    }

    /// Forget what was agreed on of a project, and of the scenarios that are its own.
    fn drop_known(&mut self, project: &str) -> Result<(), Refusal> {
        let mut out = Vec::new();
        for path in self.state.known.keys().filter(|p| !p.starts_with(DIR)) {
            let of = if path.starts_with("scenarios/") {
                read_file(&self.base_at(path))?.and_then(|text| files::owner(path, &text))
            } else {
                files::project(path).map(str::to_string)
            };
            if of.as_deref() == Some(project) {
                out.push(path.clone());
            }
        }
        for path in out {
            let _ = std::fs::remove_file(self.base_at(&path));
            if let Some(session) = files::talk(&path) {
                self.state.sent.remove(session);
            }
            self.state.known.remove(&path);
        }
        Ok(())
    }

    /// What a project is called in the vault.
    fn shared(&self, project: &str) -> String {
        self.state.names.iter().find(|(_, here)| *here == project).map_or_else(|| project.into(), |(there, _)| there.clone())
    }

    fn path_there(&self, path: &str) -> String {
        match (files::project(path), path.split_once('/')) {
            (Some(p), Some((_, rest))) if !path.starts_with(DIR) => format!("{}/{rest}", self.shared(p)),
            _ => path.into(),
        }
    }

    /// Where a record of the vault is here. Nowhere, if a project here has that name and
    /// is another one there.
    fn path_here(&self, path: &str) -> Option<String> {
        let (Some(p), Some((_, rest))) = (files::project(path), path.split_once('/')) else { return Some(path.into()) };
        match self.state.names.get(p) {
            Some(here) => Some(format!("{here}/{rest}")),
            None if self.state.names.values().any(|here| here == p) => None,
            None => Some(path.into()),
        }
    }

    fn sealed(&self, path: &str, said: &Said, version: u64) -> String {
        let there = self.path_there(path);
        let said = match said {
            Said::File(text) => Said::File(reword(path, text, |p| self.state.names.iter().find(|(_, here)| *here == p).map(|(there, _)| there.clone()))),
            other => other.clone(),
        };
        self.state.vault.seal(&there, &said, version)
    }

    fn record(&self, path: &str) -> String {
        self.state.vault.record(&self.path_there(path))
    }

    /// Files came in an earlier round and were not taken in.
    pub fn pending(&self) -> bool {
        self.state.pending
    }

    pub fn taken_in(&mut self) -> Result<(), Refusal> {
        self.state.pending = false;
        self.save()
    }

    /// One round. `off` is what the projects that do not travel are called.
    pub fn exchange(&mut self, server: &dyn Server, off: &BTreeSet<String>) -> Result<Moved, Refusal> {
        let mut moved = Moved::default();
        for _ in 0..ROUNDS {
            let choice = Choice { on: self.state.on.clone(), off: off.clone() };
            self.pull(server, &choice, &mut moved, false)?;
            // It may have learned of a project that travels.
            let choice = Choice { on: self.state.on.clone(), off: off.clone() };
            match self.push(server, &choice, &mut moved) {
                Ok(true) => return Ok(moved),
                Ok(false) | Err(Refusal::Epoch) => {}
                Err(why) => return Err(why),
            }
        }
        Err(Refusal::Said("The other machines kept changing the same files. It goes on by itself in a moment.".into()))
    }

    // --- what is new there ---

    fn renew(&mut self, server: &dyn Server) -> Result<(), Refusal> {
        let sealed = self.with(server, |at| at.keys())?;
        let next: Vault = keys::unseal(&keys::box_of(&self.state.box_key), &sealed)
            .filter(|next| self.state.vault.becomes(next))
            .ok_or_else(|| Refusal::Said("The sync server gave keys that are not from one of your machines. Nothing was sent.".into()))?;
        self.state.vault = next;
        self.save()
    }

    /// Read what was written since last time. `own` is only what is said of the machines
    /// themselves, and leaves the files for the next round.
    fn pull(&mut self, server: &dyn Server, choice: &Choice, moved: &mut Moved, own: bool) -> Result<(), Refusal> {
        let mut cursor = self.state.cursor;
        let mut came = Vec::new();
        loop {
            let page = self.with(server, |at| at.changes(cursor))?;
            if page.epoch > self.state.vault.epoch() {
                self.renew(server)?;
            }
            cursor = page.cursor;
            // One that is not from this vault's machines is as if it were not there.
            came.extend(page.records.into_iter().filter_map(|r| {
                let (path, said) = self.state.vault.open(&r.id, r.version, r.epoch, &r.sealed)?;
                let said = match said {
                    Said::File(text) => Said::File(reword(&path, &text, |p| self.state.names.get(p).cloned())),
                    other => other,
                };
                Some((self.path_here(&path)?, r.version, said))
            }));
            if !page.more {
                break;
            }
        }
        // Whether a project travels is said by its own record, and first.
        came.sort_by_key(|(path, ..)| !path.ends_with("/workspace.json"));
        let mut choice = choice.clone();
        for (path, version, said) in came {
            if let Some(known) = self.state.known.get(&path) {
                if version < known.version {
                    return Err(Refusal::Said("The sync server gave an older version of what is here. Nothing was changed.".into()));
                }
                if version == known.version {
                    continue;
                }
            }
            if path.starts_with(DIR) {
                self.hear_of_a_machine(&path, version, &said);
            } else if !own {
                self.take(&path, version, said, &mut choice, moved)?;
            }
        }
        if !own {
            self.state.cursor = cursor;
        }
        self.state.pending |= !moved.received.is_empty();
        self.save()
    }

    fn hear_of_a_machine(&mut self, path: &str, version: u64, said: &Said) {
        let id = path.rsplit('/').next().unwrap_or_default();
        match said {
            Said::File(what) if path == RECOVERY => {
                let Ok(recovery) = serde_json::from_str(what) else { return };
                self.state.recovery = Some(recovery);
            }
            Said::File(what) => {
                let Ok(machine) = serde_json::from_str(what) else { return };
                self.state.machines.insert(id.into(), machine);
            }
            // Said of itself when it is another's doing is not possible: it is out by then.
            _ if id != self.state.me => { self.state.machines.remove(id); }
            _ => {}
        }
        let said = match said { Said::File(what) => Some(hash(what)), _ => None };
        self.state.known.insert(path.into(), Known { version, said });
    }

    fn base_at(&self, path: &str) -> PathBuf {
        self.root.join(DIR).join("base").join(self.state.vault.record(path))
    }

    /// Remember what a record says, for when both sides change it.
    fn agree(&mut self, path: &str, version: u64, said: Option<&str>) -> Result<(), Refusal> {
        let at = self.base_at(path);
        let done = match said {
            Some(text) => Store::write_atomic(&at, text),
            None => std::fs::remove_file(&at).or_else(|e| if e.kind() == io::ErrorKind::NotFound { Ok(()) } else { Err(e) }),
        };
        done.map_err(disk("What was synced could not be remembered"))?;
        self.state.known.insert(path.into(), Known { version, said: said.map(hash) });
        Ok(())
    }

    fn put(&self, path: &str, text: &str, moved: &mut Moved) -> Result<(), Refusal> {
        let at = self.root.join(path);
        let write = || {
            std::fs::create_dir_all(at.parent().expect("it is under the root"))?;
            Store::write_atomic(&at, text)
        };
        write().map_err(disk("A file that came could not be written"))?;
        moved.received.insert(path.into());
        self.mark()
    }

    /// Say on disk that a file came, before the state it belongs to is saved. After a
    /// crash in between, the record is read again and the rest still hears of the file.
    fn mark(&self) -> Result<(), Refusal> {
        if self.state.pending { return Ok(()); }
        let mut state = self.state.clone();
        state.pending = true;
        save(&self.root, &state)
    }

    /// Whether a file is of no project and this machine shares only those it chose. It
    /// neither sends such a file nor takes one.
    fn passes_over(&self, path: &str, text: Option<&str>) -> Result<bool, Refusal> {
        if self.state.every || path.starts_with(DIR) {
            return Ok(false);
        }
        // Of one that was deleted, what it said last is asked.
        let was = if text.is_none() && path.starts_with("scenarios/") { read_file(&self.base_at(path))? } else { None };
        Ok(files::loose(path, text.or(was.as_deref()).unwrap_or_default()))
    }

    /// Take one record in.
    fn take(&mut self, path: &str, version: u64, said: Said, choice: &mut Choice, moved: &mut Moved) -> Result<(), Refusal> {
        // One a later release has a use for.
        let Some(kind) = files::kind(path) else { return Ok(()) };
        if self.passes_over(path, match &said { Said::File(text) => Some(text), _ => None })? {
            return Ok(());
        }
        let of = match &said { Said::File(text) => files::owner(path, text), _ => files::project(path).map(str::to_string) };
        if let Some(of) = of.filter(|of| self.state.away.contains_key(of)) {
            if path.ends_with("/workspace.json") {
                match &said {
                    Said::File(text) => { self.state.away.insert(of.clone(), title(text).unwrap_or(of)); }
                    _ => { self.state.away.remove(&of); self.state.on.remove(&of); }
                }
            }
            return Ok(());
        }
        if let Some(p) = files::project(path) {
            if self.state.leaving.contains(p) {
                // This machine is about to say that it does not travel.
                let known = Known { version, said: matches!(said, Said::File(_)).then(String::new) };
                self.state.known.insert(path.into(), known);
                return Ok(());
            }
            match said {
                Said::Withdrawn => {
                    self.state.kept.insert(p.into());
                    self.state.on.remove(p);
                    choice.on.remove(p);
                }
                Said::File(_) => {
                    self.state.kept.remove(p);
                    self.state.on.insert(p.into());
                    choice.on.insert(p.into());
                }
                Said::Deleted => {}
            }
        }
        if kind == Kind::Talk {
            return self.take_talk(path, version, &said, moved);
        }
        let at = self.root.join(path);
        let base = read_file(&self.base_at(path))?;
        let mine = read_file(&at)?;
        let sent = mine.as_deref().and_then(|text| choice.sends(path, text));
        let same = |a: &str, b: &str| a == b || kind == Kind::Json && merge::same_json(a, b);
        let unchanged = match (&sent, &base) {
            (Some(a), Some(b)) => same(a, b),
            (None, None) => mine.is_none(),
            _ => false,
        };
        let theirs = match said {
            Said::Withdrawn => return self.agree(path, version, None),
            Said::Deleted => {
                if unchanged {
                    if let Some(mine) = &mine {
                        let hidden: String = mine.lines().filter(|l| choice.hides(path, l)).map(|l| format!("{l}\n")).collect();
                        if hidden.is_empty() {
                            std::fs::remove_file(&at).map_err(disk("A file that was deleted elsewhere could not be deleted"))?;
                            moved.received.insert(path.into());
                            self.mark()?;
                        } else {
                            self.put(path, &hidden, moved)?;
                        }
                    }
                }
                // What was changed here stays, and is written again.
                return self.agree(path, version, None);
            }
            Said::File(theirs) => theirs,
        };
        match &mine {
            // It was deleted here, and nobody changed it since.
            None if base.as_deref() == Some(&theirs) => {}
            None => self.put(path, &theirs, moved)?,
            Some(mine) => {
                let one = match kind {
                    Kind::Lines => merge::lines(base.as_deref().unwrap_or(""), mine, &theirs, |l| choice.hides(path, l)),
                    _ if unchanged || sent.as_deref().is_some_and(|s| same(s, &theirs)) => theirs.clone(),
                    Kind::Json => merge::json(base.as_deref().unwrap_or("null"), mine, &theirs).unwrap_or_else(|| theirs.clone()),
                    Kind::Note | Kind::Talk => {
                        let copy = self.beside(path);
                        self.put(&copy, mine, moved)?;
                        theirs.clone()
                    }
                };
                if one != *mine {
                    self.put(path, &one, moved)?;
                }
            }
        }
        self.agree(path, version, Some(&theirs))
    }

    /// A free name for the other version of a note.
    fn beside(&self, path: &str) -> String {
        let stem = path.strip_suffix(".md").unwrap_or(path);
        (2..).map(|n| format!("{stem} ({n}).md")).find(|p| !self.root.join(p).exists()).expect("some number is free")
    }

    // --- what is different here ---

    /// Write what is different here. False when another machine had written some of it
    /// in the meantime, which is to be read first.
    fn push(&mut self, server: &dyn Server, choice: &Choice, moved: &mut Moved) -> Result<bool, Refusal> {
        let found = files::scan(&self.root).map_err(disk("The files to sync could not be read"))?;
        moved.odd = found.odd.iter().filter(|p| files::project(p).map_or(self.state.every, |p| choice.on.contains(p))).cloned().collect();
        let mut out: Vec<(String, Said)> = Vec::new();

        let mut own: BTreeMap<String, String> = self.state.machines.iter().map(|(id, m)| (device_path(id), text(m))).collect();
        own.extend(self.state.recovery.as_ref().map(|r| (RECOVERY.to_string(), text(r))));
        for (path, what) in &own {
            if self.state.known.get(path).and_then(|k| k.said.as_ref()) != Some(&hash(what)) {
                out.push((path.clone(), Said::File(what.clone())));
            }
        }

        for (path, mine) in &found.texts {
            if self.passes_over(path, Some(mine))? {
                // A scenario that was taken out of its project is not in it anywhere else either.
                if self.state.known.get(path).is_some_and(|k| k.said.is_some()) && !self.passes_over(path, None)? {
                    out.push((path.clone(), Said::Deleted));
                }
                continue;
            }
            if files::owner(path, mine).is_some_and(|p| self.state.away.contains_key(&p)) {
                continue;
            }
            let known = self.state.known.get(path).and_then(|k| k.said.as_deref());
            match choice.sends(path, mine) {
                Some(sent) if known == Some(&hash(&sent)) => {}
                Some(sent) => {
                    let same = known.is_some() && read_file(&self.base_at(path))?.is_some_and(|base| match files::kind(path) {
                        Some(Kind::Json) => merge::same_json(&base, &sent),
                        Some(Kind::Lines) => merge::same_lines(&base, &sent),
                        _ => false,
                    });
                    if !same {
                        out.push((path.clone(), Said::File(sent)));
                    }
                }
                None if known.is_some() => out.push((path.clone(), Said::Withdrawn)),
                None => {}
            }
        }

        let there = |path: &str| found.texts.contains_key(path) || found.odd.contains(path) || own.contains_key(path);
        let of_files: Vec<_> = self.state.known.iter().filter(|(p, k)| k.said.is_some() && !p.starts_with(DIR) && files::talk(p).is_none()).map(|(p, _)| p).collect();
        if of_files.len() > 1 && !of_files.iter().any(|p| there(p)) {
            return Err(Refusal::Said("Every synced file is gone from this machine, so nothing was deleted elsewhere. Put them back, or turn the sync off here and on again to get them.".into()));
        }
        for (path, k) in &self.state.known {
            if k.said.is_some() && files::talk(path).is_none() && !there(path) && !self.passes_over(path, None)? {
                let left = files::project(path).is_some_and(|p| !path.starts_with(DIR) && !choice.on.contains(p));
                out.push((path.clone(), if left { Said::Withdrawn } else { Said::Deleted }));
            }
        }

        let mut all = self.write(server, &out, moved)?;
        // After the rest, which is less and which more depends on.
        all &= self.push_talks(server, choice, moved)?;
        if all && !self.state.leaving.is_empty() {
            self.state.leaving.clear();
            self.save()?;
        }
        Ok(all)
    }

    /// Write these records. False when another machine had written one in the meantime.
    fn write(&mut self, server: &dyn Server, out: &[(String, Said)], moved: &mut Moved) -> Result<bool, Refusal> {
        let mut all = true;
        let mut rest = out;
        while !rest.is_empty() {
            let mut load = 0;
            let mut writes = Vec::new();
            for (path, said) in rest.iter().take(wire::AT_ONCE) {
                let expected = self.state.known.get(path).map_or(0, |k| k.version);
                let sealed = self.sealed(path, said, expected + 1);
                load += sealed.len();
                if load > wire::LOAD && !writes.is_empty() {
                    break;
                }
                writes.push(Write { id: self.record(path), expected, epoch: self.state.vault.epoch(), sealed });
            }
            let written = match self.with(server, |at| at.write(&writes)) {
                Err(Refusal::Epoch) => {
                    self.renew(server)?;
                    return Err(Refusal::Epoch);
                }
                answer => answer?,
            };
            let (now, later) = rest.split_at(writes.len());
            for (((path, said), write), good) in now.iter().zip(&writes).zip(written) {
                if !good {
                    all = false;
                    continue;
                }
                let said = match said { Said::File(text) => Some(text.as_str()), _ => None };
                if path.starts_with(DIR) || files::talk(path).is_some() {
                    self.state.known.insert(path.clone(), Known { version: write.expected + 1, said: said.map(hash) });
                } else {
                    self.agree(path, write.expected + 1, said)?;
                    moved.sent += 1;
                }
            }
            self.save()?;
            rest = later;
        }
        Ok(all)
    }
}

fn save(root: &Path, state: &State) -> Result<(), Refusal> {
    use std::os::unix::fs::DirBuilderExt;
    let dir = root.join(DIR);
    let put = || -> io::Result<()> {
        // The keys are in here.
        std::fs::DirBuilder::new().recursive(true).mode(0o700).create(dir.join("base"))?;
        Store::write_atomic(&dir.join("state.json"), &serde_json::to_string(state)?)
    };
    put().map_err(disk("What this machine knows of the sync could not be saved"))
}

fn pair(a: &str, b: &str) -> (String, String) {
    if a <= b { (a.into(), b.into()) } else { (b.into(), a.into()) }
}

fn recovery() -> (Door, Recovery) {
    let door = Door::fresh();
    let recovery = Recovery { name: door.name(), public: keys::public(&door.key()) };
    (door, recovery)
}
