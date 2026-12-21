//! The machines this one has paired with, and may reach: the other side of
//! [`super::devices`]. Being on this list gives nothing; the host's own list
//! decides. It is what the window offers to connect to.
//!
//! A host on a relay of its own says which in its ticket, with the token; it is
//! kept here, so this machine can go through it to reach that host.

use super::devices::{read_list, write_list, Device};
use super::relay::Relay;
use serde::{Deserialize, Serialize};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

#[derive(Clone, Serialize, Deserialize)]
struct Host {
    #[serde(flatten)]
    machine: Device,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    relay: Option<Relay>,
}

pub struct Hosts {
    path: PathBuf,
    list: Mutex<Vec<Host>>,
}

/// The relay `id` was paired through, as `path` has it now: a window reads what
/// the daemon wrote.
pub fn relay_of(path: &Path, id: &str) -> io::Result<Option<Relay>> {
    Ok(read_list::<Host>(path)?.into_iter().find(|h| h.machine.id == id).and_then(|h| h.relay))
}

impl Hosts {
    pub fn open(path: &Path) -> io::Result<Hosts> {
        Ok(Hosts { path: path.to_path_buf(), list: Mutex::new(read_list(path)?) })
    }

    /// The machines, without the tokens of their relays.
    pub fn list(&self) -> Vec<Device> {
        self.list.lock().unwrap_or_else(std::sync::PoisonError::into_inner).iter().map(|h| h.machine.clone()).collect()
    }

    /// Paired again, it keeps its one entry, under the newer name and relay.
    pub fn add(&self, id: &str, name: &str, relay: Option<Relay>) -> io::Result<Device> {
        let mut list = self.list.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let machine = Device { id: id.into(), name: name.into(), paired_ms: chrono::Utc::now().timestamp_millis() };
        let mut next = list.clone();
        next.retain(|h| h.machine.id != id);
        next.push(Host { machine: machine.clone(), relay });
        write_list(&self.path, &next)?;
        *list = next;
        Ok(machine)
    }

    /// Whether it was there.
    pub fn remove(&self, id: &str) -> io::Result<bool> {
        let mut list = self.list.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if !list.iter().any(|h| h.machine.id == id) {
            return Ok(false);
        }
        let next: Vec<Host> = list.iter().filter(|h| h.machine.id != id).cloned().collect();
        write_list(&self.path, &next)?;
        *list = next;
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_host_is_kept_once_under_its_last_name_and_can_be_forgotten() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("hosts.json");
        let hosts = Hosts::open(&path).unwrap();
        let relay = Relay::new("https://relay.example.com", "t0ken").unwrap();
        hosts.add("k1", "desk", None).unwrap();
        hosts.add("k2", "server", None).unwrap();
        hosts.add("k1", "desktop", Some(relay.clone())).unwrap();
        assert_eq!(relay_of(&path, "k1").unwrap(), Some(relay));
        assert_eq!(relay_of(&path, "k2").unwrap(), None);
        assert!(!serde_json::to_string(&hosts.list()).unwrap().contains("t0ken"), "the window is not given the token");
        let names = |h: &Hosts| h.list().iter().map(|d| format!("{}={}", d.id, d.name)).collect::<Vec<_>>();
        assert_eq!(names(&Hosts::open(&path).unwrap()), ["k2=server", "k1=desktop"]);
        assert!(hosts.remove("k2").unwrap() && !hosts.remove("k2").unwrap());
        assert_eq!(names(&Hosts::open(&path).unwrap()), ["k1=desktop"]);
    }
}
