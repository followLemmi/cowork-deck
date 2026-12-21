//! The machines this one has paired with, and may reach: the other side of
//! [`super::devices`]. Being on this list gives nothing; the host's own list
//! decides. It is what the window offers to connect to.

use super::devices::{read_list, write_list, Device};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub struct Hosts {
    path: PathBuf,
    list: Mutex<Vec<Device>>,
}

impl Hosts {
    pub fn open(path: &Path) -> io::Result<Hosts> {
        Ok(Hosts { path: path.to_path_buf(), list: Mutex::new(read_list(path)?) })
    }

    pub fn list(&self) -> Vec<Device> {
        self.list.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }

    /// Paired again, it keeps its one entry, under the newer name.
    pub fn add(&self, id: &str, name: &str) -> io::Result<Device> {
        let mut list = self.list.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let host = Device { id: id.into(), name: name.into(), paired_ms: chrono::Utc::now().timestamp_millis() };
        let mut next = list.clone();
        next.retain(|h| h.id != id);
        next.push(host.clone());
        write_list(&self.path, &next)?;
        *list = next;
        Ok(host)
    }

    /// Whether it was there.
    pub fn remove(&self, id: &str) -> io::Result<bool> {
        let mut list = self.list.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if !list.iter().any(|h| h.id == id) {
            return Ok(false);
        }
        let next: Vec<Device> = list.iter().filter(|h| h.id != id).cloned().collect();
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
        hosts.add("k1", "desk").unwrap();
        hosts.add("k2", "server").unwrap();
        hosts.add("k1", "desktop").unwrap();
        let names = |h: &Hosts| h.list().iter().map(|d| format!("{}={}", d.id, d.name)).collect::<Vec<_>>();
        assert_eq!(names(&Hosts::open(&path).unwrap()), ["k2=server", "k1=desktop"]);
        assert!(hosts.remove("k2").unwrap() && !hosts.remove("k2").unwrap());
        assert_eq!(names(&Hosts::open(&path).unwrap()), ["k1=desktop"]);
    }
}
