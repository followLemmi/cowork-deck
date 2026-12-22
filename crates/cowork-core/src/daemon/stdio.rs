//! The daemon through two pipes, for a machine that comes in over ssh (#648).
//!
//! `cowork-deckd --stdio <this machine> <the device>` runs at the far end of an ssh
//! and carries bytes between it and the daemon's socket. It changes nothing about who
//! may do what: whoever can run it is signed in as the daemon's own user, and could
//! open the socket without it. It still asks the daemon whether the device is paired,
//! at first and for as long as it runs, so that unpairing a machine means the same
//! whichever way that machine comes in.

use super::socket;
use crate::wire::client::{self, Client};
use crate::wire::hello::Hello;
use serde_json::Value;
use std::path::Path;
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt};
use tokio::net::UnixStream;

/// What the program ends with when the device is not paired, which ssh passes on.
pub const NOT_PAIRED: u8 = 3;

/// How often the daemon is asked whether the device is still paired.
const LOOK: Duration = Duration::from_secs(1);

/// How long the daemon may take to finish once the other end has nothing more to say.
const REST: Duration = Duration::from_secs(2);

/// Why nothing was carried, or no more is.
#[derive(Debug, PartialEq)]
pub enum No {
    NotPaired,
    /// The daemon is not there, or is another machine's.
    Other(String),
}

impl std::fmt::Display for No {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            No::NotPaired => f.write_str("this device is not paired with the machine"),
            No::Other(why) => f.write_str(why),
        }
    }
}

/// Carry a client between `input` and `output` and the daemon of `dir`, until either
/// end is done. `machine` is whom the client means to reach, since an ssh host's name
/// can come to lead somewhere else; `device` is the machine it is on.
pub async fn carry<R, W>(dir: &Path, machine: &str, device: &str, mut input: R, mut output: W) -> Result<(), No>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let path = socket(dir);
    let open = || async {
        UnixStream::connect(&path).await.map_err(|e| No::Other(format!("cowork-deckd is not running there ({e})")))
    };
    let (asking, _, _) = client::connect(open().await?, &Hello::client(crate::version())).await.map_err(|e| No::Other(e.to_string()))?;
    let me = asking.call("this_device", Value::Null).await.map_err(|e| No::Other(e.message))?;
    if me["id"] != machine {
        return Err(No::Other("this is another machine than the one that was paired".into()));
    }
    if !paired(&asking, device).await? {
        return Err(No::NotPaired);
    }

    let (mut from, mut to) = open().await?.into_split();
    let there = async {
        let _ = tokio::io::copy(&mut input, &mut to).await;
        let _ = to.shutdown().await;
        tokio::time::sleep(REST).await;
    };
    let back = async {
        let _ = tokio::io::copy(&mut from, &mut output).await;
        let _ = output.shutdown().await;
    };
    let unpaired = async {
        loop {
            tokio::time::sleep(LOOK).await;
            if matches!(paired(&asking, device).await, Ok(false)) {
                break;
            }
        }
    };
    tokio::select! {
        _ = there => Ok(()),
        _ = back => Ok(()),
        _ = unpaired => Err(No::NotPaired),
    }
}

async fn paired(asking: &Client, device: &str) -> Result<bool, No> {
    let devices = asking.call("list_devices", Value::Null).await.map_err(|e| No::Other(e.message))?;
    Ok(devices.as_array().is_some_and(|all| all.iter().any(|d| d["id"] == device)))
}
