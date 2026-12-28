//! Conversations, on their way to the person's other machines.
//!
//! They are not merged as files are. One machine alone writes a conversation, the one it
//! is held on, and the others keep a copy of it in `Talks`, within its project's folder.
//! What belongs to this machine is read from [`Talks`], where whoever holds them says
//! what each is made of.
//!
//! A conversation travels in pieces, so that one that goes on does not send again what
//! was said long ago.

use super::files::{self, Choice, FOLDER};
use super::{disk, hash, read_file, Known, Member, Moved, Said, Server};
use super::wire::Refusal;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// A conversation held on this machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Own {
    pub session: String,
    /// Without one it is about nothing in particular, and travels with every project.
    pub project: Option<String>,
    /// Another one says that something in it changed.
    pub stamp: String,
}

/// The conversations held on this machine.
pub trait Talks: Send {
    /// The last one first.
    fn all(&self) -> Vec<Own>;
    /// What it is made of, as names of files and what is in them.
    fn pieces(&self, session: &str) -> Vec<(String, String)>;
}

/// None of them.
pub struct Nothing;

impl Talks for Nothing {
    fn all(&self) -> Vec<Own> {
        Vec::new()
    }

    fn pieces(&self, _: &str) -> Vec<(String, String)> {
        Vec::new()
    }
}

/// How a conversation of this machine was sent last.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Sent {
    /// The folder it is in on the others.
    at: String,
    stamp: String,
}

fn folder(own: &Own) -> String {
    match &own.project {
        Some(p) => format!("{p}/{FOLDER}/{}", own.session),
        None => format!("{FOLDER}/{}", own.session),
    }
}

impl Member {
    /// Have the conversations of this machine travel too.
    pub fn with_talks(mut self, talks: Box<dyn Talks>) -> Member {
        self.talks = talks;
        self
    }

    /// Take in a piece of a conversation.
    pub(super) fn take_talk(&mut self, path: &str, version: u64, said: &Said, moved: &mut Moved) -> Result<(), Refusal> {
        let session = files::talk(path).expect("it is one");
        if self.talks.all().iter().any(|own| own.session == session) {
            // Only this machine writes it, so this is what it wrote, or it is written again.
            self.state.sent.remove(session);
        } else {
            let at = self.root.join(path);
            match said {
                Said::File(text) => self.put(path, text, moved)?,
                Said::Deleted => {
                    match std::fs::remove_file(&at) {
                        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(disk("A conversation that was deleted elsewhere could not be deleted")(e)),
                        _ => {}
                    }
                    // Only when it was the last of it.
                    let _ = std::fs::remove_dir(at.parent().expect("it is in a folder"));
                    moved.received.insert(path.into());
                }
                Said::Withdrawn => {}
            }
        }
        let said = match said { Said::File(text) => Some(hash(text)), _ => None };
        self.state.known.insert(path.into(), Known { version, said });
        Ok(())
    }

    /// Write what is new in the conversations of this machine, each in requests of its own.
    pub(super) fn push_talks(&mut self, server: &dyn Server, choice: &Choice, moved: &mut Moved) -> Result<bool, Refusal> {
        let own = self.talks.all();
        let mut there: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for (path, k) in &self.state.known {
            if let (Some(session), true) = (files::talk(path), k.said.is_some()) {
                there.entry(session.into()).or_default().push(path.clone());
            }
        }
        let mut all = true;
        // One that is gone here goes everywhere, and what does not travel any more is left.
        let mut out = Vec::new();
        for (session, paths) in &there {
            let project = files::project(&paths[0]);
            if self.state.sent.contains_key(session) && !own.iter().any(|o| o.session == *session) {
                out.extend(paths.iter().map(|p| (p.clone(), Said::Deleted)));
            } else if project.is_some_and(|p| !choice.on.contains(p) && !self.state.away.contains_key(p)) {
                out.extend(paths.iter().map(|p| (p.clone(), Said::Withdrawn)));
            }
        }
        if !out.is_empty() {
            all &= self.write(server, &out, moved)?;
        }
        self.state.sent.retain(|s, _| own.iter().any(|o| o.session == *s));

        for own in own {
            let travels = match &own.project {
                Some(p) => choice.on.contains(p) && !self.state.away.contains_key(p),
                None => self.state.every,
            };
            if !travels {
                if self.state.sent.contains_key(&own.session) {
                    // One of a project was seen to above.
                    let out: Vec<_> = there.get(&own.session).filter(|_| own.project.is_none()).into_iter().flatten().map(|p| (p.clone(), Said::Withdrawn)).collect();
                    if self.write(server, &out, moved)? {
                        self.state.sent.remove(&own.session);
                    } else {
                        all = false;
                    }
                }
                continue;
            }
            let sent = Sent { at: folder(&own), stamp: own.stamp.clone() };
            if self.state.sent.get(&own.session) == Some(&sent) {
                continue;
            }
            let pieces: BTreeMap<String, String> = self.talks.pieces(&own.session).into_iter().map(|(name, text)| (format!("{}/{name}", sent.at), text)).collect();
            let known = |p: &String| self.state.known.get(p).and_then(|k| k.said.clone());
            let mut out: Vec<(String, Said)> = Vec::new();
            for path in there.get(&own.session).into_iter().flatten().filter(|p| !pieces.contains_key(*p) && known(p).is_some()) {
                out.push((path.clone(), Said::Deleted));
            }
            for (path, text) in pieces {
                if text.len() <= files::LARGEST && known(&path) != Some(hash(&text)) {
                    out.push((path, Said::File(text)));
                }
            }
            if self.write(server, &out, moved)? {
                self.state.sent.insert(own.session, sent);
            } else {
                all = false;
            }
        }
        self.save()?;
        Ok(all)
    }

    /// Do without the conversations of a project's other machines.
    pub(super) fn drop_talks(&self, project: &str) {
        let _ = std::fs::remove_dir_all(self.root.join(project).join(FOLDER));
    }

    /// Those of the copies of `came` that are as they came, and come again under another
    /// name.
    pub(super) fn copies(&self, came: &str) -> Result<BTreeSet<std::path::PathBuf>, Refusal> {
        let mut copies = BTreeSet::new();
        for (path, k) in self.state.known.iter().filter(|(p, _)| files::project(p) == Some(came)) {
            let at = self.root.join(path);
            if read_file(&at)?.is_some_and(|text| k.said == Some(hash(&text))) {
                copies.insert(at);
            }
        }
        Ok(copies)
    }
}
