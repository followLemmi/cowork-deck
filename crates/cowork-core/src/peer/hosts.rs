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
    /// The SSH host it was set up through, by which it can be taken off again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    ssh: Option<String>,
}

/// A host as the window sees it.
#[derive(Debug, Clone, Serialize)]
pub struct Machine {
    #[serde(flatten)]
    pub device: Device,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ssh: Option<String>,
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

/// The SSH host `id` was set up through, read in the same way.
pub fn ssh_of(path: &Path, id: &str) -> io::Result<Option<String>> {
    Ok(read_list::<Host>(path)?.into_iter().find(|h| h.machine.id == id).and_then(|h| h.ssh))
}

impl Hosts {
    pub fn open(path: &Path) -> io::Result<Hosts> {
        Ok(Hosts { path: path.to_path_buf(), list: Mutex::new(read_list(path)?) })
    }

    /// The machines, without the tokens of their relays.
    pub fn list(&self) -> Vec<Machine> {
        self.lock().iter().map(|h| Machine { device: h.machine.clone(), ssh: h.ssh.clone() }).collect()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Vec<Host>> {
        self.list.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The SSH host `id` was set up through, if it was.
    pub fn ssh_of(&self, id: &str) -> Option<String> {
        self.lock().iter().find(|h| h.machine.id == id).and_then(|h| h.ssh.clone())
    }

    /// Note that `id` was set up through the SSH host `ssh`.
    pub fn set_up_over(&self, id: &str, ssh: &str) -> io::Result<()> {
        let mut list = self.lock();
        let mut next = list.clone();
        for h in next.iter_mut().filter(|h| h.machine.id == id) {
            h.ssh = Some(ssh.into());
        }
        write_list(&self.path, &next)?;
        *list = next;
        Ok(())
    }

    /// Paired again, it keeps its one entry, under the newer name and relay.
    pub fn add(&self, id: &str, name: &str, relay: Option<Relay>) -> io::Result<Device> {
        let mut list = self.lock();
        let machine = Device { id: id.into(), name: name.into(), paired_ms: chrono::Utc::now().timestamp_millis() };
        let mut next = list.clone();
        // Set up over SSH before, it still is.
        let ssh = next.iter().find(|h| h.machine.id == id).and_then(|h| h.ssh.clone());
        next.retain(|h| h.machine.id != id);
        next.push(Host { machine: machine.clone(), relay, ssh });
        write_list(&self.path, &next)?;
        *list = next;
        Ok(machine)
    }

    /// It calls itself `name` now. Whether that is news.
    pub fn rename(&self, id: &str, name: &str) -> io::Result<bool> {
        let name = super::devices::plain_name(name);
        let mut list = self.lock();
        let mut next = list.clone();
        let Some(host) = next.iter_mut().find(|h| h.machine.id == id && !name.is_empty() && h.machine.name != name) else { return Ok(false) };
        host.machine.name = name;
        write_list(&self.path, &next)?;
        *list = next;
        Ok(true)
    }

    /// Whether it was there.
    pub fn remove(&self, id: &str) -> io::Result<bool> {
        let mut list = self.lock();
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
        let names = |h: &Hosts| h.list().iter().map(|m| format!("{}={}", m.device.id, m.device.name)).collect::<Vec<_>>();
        assert_eq!(names(&Hosts::open(&path).unwrap()), ["k2=server", "k1=desktop"]);
        hosts.set_up_over("k1", "desk").unwrap();
        hosts.add("k1", "desktop", None).unwrap();
        assert_eq!(Hosts::open(&path).unwrap().ssh_of("k1").as_deref(), Some("desk"), "pairing again keeps it");
        assert!(serde_json::to_string(&hosts.list()).unwrap().contains(r#""ssh":"desk""#));
        assert_eq!(ssh_of(&path, "k1").unwrap().as_deref(), Some("desk"));
        assert_eq!(hosts.ssh_of("k2"), None);
        assert!(hosts.remove("k2").unwrap() && !hosts.remove("k2").unwrap());
        assert_eq!(names(&Hosts::open(&path).unwrap()), ["k1=desktop"]);
    }
}
