//! The way to other machines for the sessions that started some there: see
//! [`far`](crate::conversation::far).
//!
//! One connection to each, made when something is asked of it and let go of when
//! nothing there is at work, so that a relay carries nothing for sessions that rest. It
//! greets as a core and not as a client, and is told nothing it did not ask for.

use crate::conversation::far::{self, Missed};
use crate::peer::{Link, Peers};
use crate::wire::client::Client;
use crate::wire::hello::Hello;
use crate::wire::message::Code;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;
use tokio::runtime::Handle;

/// How long a machine is tried before it counts as out of reach.
const CONNECT: Duration = Duration::from_secs(30);
/// How long any answer may take. Longer than a question is held over there.
const ANSWER: Duration = Duration::from_secs(90);

/// One at a time makes a connection; those who come meanwhile use the same.
type Kept = Arc<tokio::sync::Mutex<Option<(Client, Arc<Link>)>>>;

pub struct Road {
    peers: Arc<Peers>,
    handle: Handle,
    kept: Mutex<HashMap<String, Kept>>,
}

impl Road {
    /// Within a runtime, whose the connections are.
    pub fn new(peers: Arc<Peers>) -> Road {
        Road { peers, handle: Handle::current(), kept: Mutex::default() }
    }

    fn kept(&self, machine: &str) -> Kept {
        self.kept.lock().unwrap_or_else(PoisonError::into_inner).entry(machine.into()).or_default().clone()
    }

    /// The connection too, which closes with the last that holds it.
    async fn client(&self, machine: &str) -> Result<(Client, Arc<Link>), Missed> {
        if !self.peers.hosts.list().iter().any(|m| m.device.id == machine) {
            return Err(Missed::Unreached("it is not among the machines this one may reach any more".into()));
        }
        let kept = self.kept(machine);
        let mut kept = kept.lock().await;
        if let Some(open) = kept.as_ref().filter(|(client, _)| client.is_open()) {
            return Ok(open.clone());
        }
        *kept = None;
        let id = machine.parse().map_err(|_| Missed::Unreached("its id is not one".into()))?;
        let me = Hello::core(crate::version());
        let reached = tokio::time::timeout(CONNECT, self.peers.attach(id, &me)).await
            .map_err(|_| Missed::Unreached("nothing came back".into()))?
            .map_err(|e| Missed::Unreached(e.to_string()))?;
        let open = (reached.client, Arc::new(reached.link));
        *kept = Some(open.clone());
        Ok(open)
    }
}

impl far::Road for Road {
    fn machines(&self) -> Vec<far::Machine> {
        self.peers.hosts.list().into_iter().map(|m| far::Machine { id: m.device.id, name: m.device.name }).collect()
    }

    fn call(&self, machine: &str, method: &str, params: Value) -> Result<Value, Missed> {
        self.handle.block_on(async {
            let (client, _link) = self.client(machine).await?;
            match tokio::time::timeout(ANSWER, client.call(method, params)).await {
                Ok(Ok(said)) => Ok(said),
                Ok(Err(e)) if e.code == Code::Closed => Err(Missed::Lost(e.message)),
                Ok(Err(e)) => Err(Missed::Said(e)),
                Err(_) => {
                    // Whatever is wrong with it, the next one is to begin anew.
                    *self.kept(machine).lock().await = None;
                    Err(Missed::Lost("no answer came".into()))
                }
            }
        })
    }

    fn rest(&self, machine: &str) {
        // Being connected to at this moment, it is wanted.
        if let Ok(mut kept) = self.kept(machine).try_lock() {
            *kept = None;
        }
    }
}
