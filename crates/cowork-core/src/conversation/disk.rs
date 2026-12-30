//! Conversations on disk: `<id>.json`, which is written whole, and `<id>.jsonl`,
//! to which every item is added again when it has changed.

use super::files::Files;
use super::model::{Item, Queued};
use super::tree::Origin;
use crate::model::SessionState;
use crate::store::Store;
use serde::{Deserialize, Serialize};
use std::io::{self, Read, Seek, Write};
use std::path::PathBuf;

/// What is known of a conversation beside what was said in it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Meta {
    pub session: String,
    pub title: String,
    pub workspace_id: Option<String>,
    pub cwd: String,
    pub started_ms: i64,
    pub state: SessionState,
    /// What the agent runs in, by its id. It keeps it, whatever the project's profile
    /// becomes: only that runtime has what was said.
    #[serde(default = "before_there_were_two")]
    pub runtime: String,
    /// What the runtime calls it.
    pub runtime_session: Option<String>,
    pub queue: Vec<Queued>,
    /// The queue waits for the person and not for the agent.
    pub held: bool,
    /// What the person said that never got to the agent, because it did not start. It
    /// is told with the next message.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub unheard: String,
    /// The task it works on. Without one it is a chat.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub work: Option<Work>,
    /// The session that started it, when that was not a person.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<Origin>,
    /// The agent profile it was started with. Without one, its workspace's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
    /// Tokens it has used: read for the first time, or written. What the provider had
    /// at hand from before is not counted.
    #[serde(default)]
    pub spent: u64,
    /// How long it has worked, in all its turns that are over.
    #[serde(default)]
    pub worked_ms: u64,
    /// As the runtime last named it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// The model the person chose for it alone, by the name its command line takes. An
    /// empty one is whatever the runtime is set to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chosen: Option<String>,
    /// It reviews the changes of the task its parent works on.
    #[serde(default)]
    pub review: bool,
    /// When it last had Compose start containers, which cannot be marked as its own.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub composed: Vec<i64>,
    /// The model's limits cut it off, and it goes on by itself when they renew, at this
    /// time in milliseconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<i64>,
    /// What it does in a session with a pool, which its model goes by.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<crate::work::roles::Role>,
    /// The person has named it, so its agent does not.
    #[serde(default)]
    pub named: bool,
    /// It is a session with a pool of tasks (ADR-0035). See [`super::pool`].
    #[serde(default)]
    pub pool: bool,
    /// The automation it is a run of, by its id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub automation: Option<String>,
    /// The first item no note in the project's memory has told of. See [`super::notes`].
    #[serde(default)]
    pub noted: u64,
    /// When something was last said in it, by anybody. 0 for one from before this was kept.
    #[serde(default)]
    pub last_ms: i64,
    /// The conversation of another machine it went on from. See [`super::talks`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<super::talks::From>,
}

fn before_there_were_two() -> String {
    "claude".into()
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Work {
    pub task: String,
    /// The root of the task's copy, which is where it may write.
    pub copy: String,
}

pub struct Disk(PathBuf, pub Files);

impl Disk {
    /// In a directory that only this user can look into.
    pub fn open(dir: PathBuf) -> Disk {
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            let made = std::fs::DirBuilder::new().recursive(true).mode(0o700).create(&dir);
            if let Err(e) = made {
                eprintln!("warning: could not make {} ({e})", dir.display());
            }
        }
        let files = Files::within(&dir);
        Disk(dir, files)
    }

    fn path(&self, session: &str, kind: &str) -> PathBuf {
        self.0.join(format!("{session}.{kind}"))
    }

    pub fn all(&self) -> Vec<Meta> {
        let files = std::fs::read_dir(&self.0).into_iter().flatten().flatten().map(|f| f.path());
        files.filter(|p| p.extension().is_some_and(|e| e == "json")).filter_map(|p| {
            let read = std::fs::read_to_string(&p).map_err(|e| e.to_string())
                .and_then(|s| serde_json::from_str::<Meta>(&s).map_err(|e| e.to_string()));
            // Left where it is: it may be of a later release.
            read.inspect_err(|e| eprintln!("warning: could not read {} ({e})", p.display())).ok()
                .filter(|m| p.file_stem().is_some_and(|s| s == m.session.as_str()))
        }).collect()
    }

    pub fn meta(&self, session: &str) -> Option<Meta> {
        serde_json::from_slice(&std::fs::read(self.path(session, "json")).ok()?).ok()
    }

    /// Every one, and what is another each time something of it is written.
    pub fn stamps(&self) -> Vec<(Meta, String)> {
        self.all().into_iter().map(|meta| {
            let of = |kind| std::fs::metadata(self.path(&meta.session, kind)).map(|m| (m.len(), m.modified().ok()));
            let stamp = format!("{:?} {:?}", of("json").ok(), of("jsonl").ok());
            (meta, stamp)
        }).collect()
    }

    pub fn save(&self, meta: &Meta) -> io::Result<()> {
        Store::write_atomic(&self.path(&meta.session, "json"), &serde_json::to_string_pretty(meta)?)
    }

    /// Every item as often as it was written. A line that cannot be read, as the last
    /// one after a power cut, costs that line.
    pub fn items(&self, session: &str) -> Vec<Item> {
        let bytes = std::fs::read(self.path(session, "jsonl")).unwrap_or_default();
        bytes.split(|b| *b == b'\n').filter_map(|line| serde_json::from_slice(line).ok()).collect()
    }

    pub fn add(&self, session: &str, items: &[&Item]) -> io::Result<()> {
        let mut file = std::fs::OpenOptions::new().create(true).read(true).append(true).open(self.path(session, "jsonl"))?;
        let mut lines = Vec::new();
        // A line that was cut short must not take the next one with it.
        if file.seek(io::SeekFrom::End(-1)).is_ok() {
            let mut last = [0];
            file.read_exact(&mut last)?;
            if last != *b"\n" {
                lines.push(b'\n');
            }
        }
        for item in items {
            serde_json::to_writer(&mut lines, item)?;
            lines.push(b'\n');
        }
        file.write_all(&lines)
    }

    pub fn remove(&self, session: &str) -> io::Result<()> {
        self.1.remove(session)?;
        // The second is what makes it a conversation, so it goes last.
        for kind in ["jsonl", "json"] {
            match std::fs::remove_file(self.path(session, kind)) {
                Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
                _ => {}
            }
        }
        Ok(())
    }

    /// Where a chat about no project runs.
    pub fn nowhere(&self) -> PathBuf {
        let dir = self.0.join("nowhere");
        let _ = std::fs::create_dir_all(&dir);
        dir
    }

    pub fn dir(&self) -> &std::path::Path {
        &self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::conversation::model::Body;

    #[test]
    fn a_line_cut_short_costs_only_itself() {
        let dir = tempfile::tempdir().unwrap();
        let disk = Disk::open(dir.path().join("c"));
        let item = |id, text: &str| Item { id, parent: None, body: Body::Note { text: text.into() } };
        disk.add("s", &[&item(0, "a"), &item(1, "b")]).unwrap();
        let path = disk.dir().join("s.jsonl");
        let whole = std::fs::read(&path).unwrap();
        std::fs::write(&path, &whole[..whole.len() - 5]).unwrap();
        disk.add("s", &[&item(2, "c")]).unwrap();
        assert_eq!(disk.items("s"), [item(0, "a"), item(2, "c")]);
    }
}
