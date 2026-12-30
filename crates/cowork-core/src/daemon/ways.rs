//! The ways to other machines that a window here is given.
//!
//! A relay keeps one connection for a machine's key. A window that reached the others
//! by itself, with the key of the machine it is on, therefore pushed this daemon off the
//! relay, was pushed off by it in turn a second later, and lost what was under way each
//! time. So the daemon alone is on the network, and hands a window each way as a socket.

use super::Daemon;
use crate::peer::forward::Forward;
use crate::peer::{EndpointId, Link, Unreached, Way};
use serde::Serialize;
use std::collections::HashMap;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;
use tokio::net::UnixListener;

/// How long the window may take to come for a way that was opened for it.
const TAKEN: Duration = Duration::from_secs(10);
/// How long it may ask how a way ended.
const KEPT: Duration = Duration::from_secs(30);

#[derive(Default)]
pub struct Ways {
    next: AtomicU64,
    open: Mutex<HashMap<u64, Arc<Link>>>,
    /// The ports of other machines opened here, by the client that asked, which they end
    /// with.
    ports: Mutex<HashMap<(String, String, u16), Forward>>,
}

/// What a window is told of a way it asked for.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase", untagged)]
pub enum Opened {
    Way { way: u64, socket: PathBuf },
    /// The machine answered, and does not let this one in.
    Refused { refused: String },
}

#[derive(Debug, Serialize)]
pub struct Looked {
    way: Option<Way>,
    refused: Option<String>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

fn id(machine: &str) -> Result<EndpointId, String> {
    machine.parse().map_err(|_| format!("`{machine}` is not a machine's id"))
}

impl Ways {
    /// `client` is gone, and what was opened for it goes.
    pub fn leave(&self, client: &str) {
        lock(&self.ports).retain(|(whose, _, _), _| whose != client);
    }

    pub fn close_port(&self, client: &str, machine: &str, port: u16) {
        lock(&self.ports).remove(&(client.into(), machine.into(), port));
    }

    /// How a way goes now, or once it `ended`, whether that was a refusal.
    pub async fn look(&self, way: u64, ended: bool) -> Looked {
        let link = lock(&self.open).get(&way).cloned();
        match link {
            Some(link) if ended => Looked { way: None, refused: link.refused().await },
            link => Looked { way: link.map(|l| l.way()), refused: None },
        }
    }
}

impl Daemon {
    /// Reach `machine`, and open a socket on which it is then greeted. The socket is for
    /// one client, once.
    pub(super) async fn open_way(self: &Arc<Self>, machine: &str) -> Result<Opened, String> {
        let passage = match self.peers()?.passage(id(machine)?).await {
            Ok(passage) => passage,
            Err(Unreached::NotPaired(refused)) => return Ok(Opened::Refused { refused }),
            Err(Unreached::Unreachable(why)) => return Err(why),
        };
        let way = self.ways.next.fetch_add(1, Ordering::Relaxed);
        // No longer than the daemon's own, which fits. The directory keeps others out.
        let socket = super::socket(&self.core.store().dir).with_file_name(format!("w{way}"));
        let _ = std::fs::remove_file(&socket);
        let could = |e: std::io::Error| format!("could not open a way to the machine ({e})");
        let listener = UnixListener::bind(&socket).map_err(could)?;
        std::fs::set_permissions(&socket, std::fs::Permissions::from_mode(0o600)).map_err(could)?;
        let link = Arc::new(passage.link);
        lock(&self.ways.open).insert(way, link.clone());
        let (daemon, path, mut there) = (self.clone(), socket.clone(), passage.stream);
        tokio::spawn(async move {
            let came = tokio::time::timeout(TAKEN, listener.accept()).await;
            let _ = std::fs::remove_file(path);
            if let Ok(Ok((mut here, _))) = came {
                let _ = tokio::io::copy_bidirectional(&mut here, &mut there).await;
            }
            drop(there);
            link.done().await;
            tokio::time::sleep(KEPT).await;
            lock(&daemon.ways.open).remove(&way);
        });
        Ok(Opened::Way { way, socket })
    }

    /// Open `port` of `machine` here for `client`, and the port it has here.
    pub(super) async fn open_port(&self, client: &str, machine: &str, port: u16) -> Result<u16, String> {
        let key = (client.to_string(), machine.to_string(), port);
        {
            let mut ports = lock(&self.ways.ports);
            ports.retain(|_, forward| !forward.ended());
            if let Some(open) = ports.get(&key) {
                return Ok(open.local);
            }
        }
        let forward = self.peers()?.forward(id(machine)?, port).await?;
        let local = forward.local;
        lock(&self.ways.ports).insert(key, forward);
        Ok(local)
    }
}
