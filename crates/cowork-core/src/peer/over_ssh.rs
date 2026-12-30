//! The second way to a machine that was set up over SSH: the same protocol through
//! the pipes of an `ssh`, for a network that lets neither iroh nor its relay out
//! (ADR-0023). What is at the far end is [`crate::daemon::stdio`].
//!
//! ssh is run as [`super::ssh`] runs it, with the person's own config and keys, and
//! never against a host it does not know.

use super::ssh::{complaint, missing, quoted, ssh_as, PLACE};
use super::{EndpointId, Unreached};
use crate::daemon::local::PROGRAM;
use crate::daemon::stdio;
use crate::wire::hello::MAGIC;
use std::ffi::OsStr;
use std::pin::Pin;
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::time::{Duration, Instant};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, ReadBuf};
use tokio::net::TcpStream;
use tokio::process::{Child, ChildStdin, ChildStdout};

/// How long ssh may take until the daemon answers through it.
const PATIENCE: Duration = Duration::from_secs(30);

/// How much a shell profile may print before the daemon is heard.
const WELCOME: usize = 64 * 1024;

/// A link that says nothing for this long, three times, is gone. ssh itself would
/// wait for hours.
const ALIVE: [(&str, &str); 2] = [("ServerAliveInterval", "5"), ("ServerAliveCountMax", "3")];

type FromThere = tokio::io::Chain<&'static [u8], ChildStdout>;

/// The stream of [`crate::wire`] through an ssh, which ends when this is dropped.
pub struct Stream {
    pipes: tokio::io::Join<FromThere, ChildStdin>,
    _ssh: Child,
}

impl AsyncRead for Stream {
    fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.pipes).poll_read(cx, buf)
    }
}

impl AsyncWrite for Stream {
    fn poll_write(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &[u8]) -> Poll<std::io::Result<usize>> {
        Pin::new(&mut self.pipes).poll_write(cx, buf)
    }
    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.pipes).poll_flush(cx)
    }
    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.pipes).poll_shutdown(cx)
    }
}

/// Reach the daemon of `machine` through the SSH host `host`, as `device`.
pub async fn reach(program: &OsStr, host: &str, machine: EndpointId, device: EndpointId) -> Result<Stream, Unreached> {
    let command = format!("exec \"$HOME/{PLACE}/{PROGRAM}\" --stdio {machine} {device}");
    let mut ssh = ssh_as(program, host, &[], &[
        ("StrictHostKeyChecking", "yes"),
        // A connection of its own: a shared one may have died without being told.
        ("ControlPath", "none"),
        // What the person's config may add for sessions of their own.
        ("ClearAllForwardings", "yes"), ("RequestTTY", "no"), ("RemoteCommand", "none"),
        ALIVE[0], ALIVE[1],
    ]);
    ssh.arg(format!("sh -c {}", quoted(&command))).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut ssh = ssh.spawn().map_err(|e| Unreached::Unreachable(missing(e)))?;
    let (Some(to), Some(mut from)) = (ssh.stdin.take(), ssh.stdout.take()) else {
        return Err(Unreached::Unreachable("ssh was started without pipes".into()));
    };
    let said = listen(&mut ssh);
    match tokio::time::timeout(PATIENCE, greeted(&mut from)).await {
        Ok(true) => Ok(Stream { pipes: tokio::io::join((&MAGIC[..]).chain(from), to), _ssh: ssh }),
        Ok(false) => {
            let ended = tokio::time::timeout(Duration::from_secs(2), ssh.wait()).await;
            let code = ended.ok().and_then(Result::ok).and_then(|s| s.code());
            // What it last said may still be on its way.
            tokio::time::sleep(Duration::from_millis(50)).await;
            Err(why(host, code, &heard(&said)))
        }
        Err(_) => Err(Unreached::Unreachable(format!("{host} did not answer over ssh in {} seconds", PATIENCE.as_secs()))),
    }
}

/// Read up to and with the first thing a daemon says. False if it never comes.
async fn greeted(from: &mut (impl AsyncRead + Unpin)) -> bool {
    let mut last = Vec::with_capacity(MAGIC.len());
    for _ in 0..WELCOME {
        let Ok(byte) = from.read_u8().await else { return false };
        if last.len() == MAGIC.len() {
            last.remove(0);
        }
        last.push(byte);
        if last == MAGIC {
            return true;
        }
    }
    false
}

/// Keep the last of what ssh and the daemon's program say for a person.
fn listen(ssh: &mut Child) -> Arc<Mutex<Vec<u8>>> {
    let said = Arc::new(Mutex::new(Vec::new()));
    if let Some(mut err) = ssh.stderr.take() {
        let keep = said.clone();
        // To its end, or ssh would come to wait for somebody to read.
        tokio::spawn(async move {
            let mut some = [0; 1024];
            while let Ok(n @ 1..) = err.read(&mut some).await {
                let mut said = super::lock(&keep);
                said.extend_from_slice(&some[..n]);
                let over = said.len().saturating_sub(8 * 1024);
                said.drain(..over);
            }
        });
    }
    said
}

fn heard(said: &Mutex<Vec<u8>>) -> String {
    String::from_utf8_lossy(&super::lock(said)).into_owned()
}

fn why(host: &str, code: Option<i32>, said: &str) -> Unreached {
    let last = said.lines().rev().map(str::trim).find(|l| !l.is_empty()).unwrap_or("it said nothing");
    let last = last.trim_start_matches("cowork-deckd: ");
    Unreached::Unreachable(match code {
        Some(c) if c == i32::from(stdio::NOT_PAIRED) => return Unreached::NotPaired(last.to_string()),
        Some(255) => complaint(host, said),
        Some(126 | 127) => format!("cowork-deckd is not on {host} any more. Set it up again on the Machines page."),
        _ if said.contains("`--stdio` is not something this knows") => {
            format!("cowork-deckd on {host} is too old for this. Set it up again on the Machines page.")
        }
        _ => format!("{host} was reached over ssh, but {last}"),
    })
}

/// A port of the machine, listened for here by an ssh of its own.
pub struct Tunnel {
    pub local: u16,
    ssh: Mutex<Child>,
}

impl Tunnel {
    /// Fails when `host` is not reached, and gives an error when it is and nothing
    /// listens there.
    pub async fn open(program: &OsStr, host: &str, port: u16) -> Result<Result<Tunnel, String>, String> {
        let free = |port| std::net::TcpListener::bind(("127.0.0.1", port)).and_then(|l| l.local_addr()).map(|a| a.port());
        let local = free(port).or_else(|_| free(0)).map_err(|e| format!("could not listen here ({e})"))?;
        let mut ssh = ssh_as(program, host, &["-N"], &[
            ("StrictHostKeyChecking", "yes"),
            ("RequestTTY", "no"), ("RemoteCommand", "none"),
            // Through a shared connection the port would stay open after this ends.
            ("ControlPath", "none"),
            ALIVE[0], ALIVE[1],
            ("LocalForward", &format!("127.0.0.1:{local} localhost:{port}")),
        ]);
        ssh.stdout(Stdio::null()).stderr(Stdio::piped());
        let mut ssh = ssh.spawn().map_err(missing)?;
        let said = listen(&mut ssh);
        let until = Instant::now() + PATIENCE;
        let mut probe = loop {
            if let Ok(tcp) = TcpStream::connect(("127.0.0.1", local)).await {
                break tcp;
            }
            if !matches!(ssh.try_wait(), Ok(None)) {
                tokio::time::sleep(Duration::from_millis(50)).await;
                return Err(complaint(host, &heard(&said)));
            }
            if Instant::now() > until {
                return Err(format!("{host} did not answer over ssh in {} seconds", PATIENCE.as_secs()));
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        };
        // ssh listens whether or not something answers there, and ends the connection
        // at once if nothing does. A server waits to be spoken to, or speaks.
        if let Ok(Ok(0) | Err(_)) = tokio::time::timeout(Duration::from_secs(1), probe.read(&mut [0; 1])).await {
            return Ok(Err(format!("nothing answers on port {port} there")));
        }
        Ok(Ok(Tunnel { local, ssh: Mutex::new(ssh) }))
    }

    pub fn ended(&self) -> bool {
        !matches!(super::lock(&self.ssh).try_wait(), Ok(None))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn what_a_profile_prints_is_stepped_over() {
        let mut from: &[u8] = b"Welcome to desk!\ncowork-cowork-deck\nrest";
        assert!(greeted(&mut from).await);
        assert_eq!(from, b"rest");
        assert!(!greeted(&mut &b"Welcome to desk!\n"[..]).await);
    }

    #[test]
    fn each_way_to_fail_says_what_to_do() {
        let said = |code, text: &str| why("desk", Some(code), text).to_string();
        assert_eq!(why("desk", Some(3), "cowork-deckd: this device is not paired with the machine\n"),
            Unreached::NotPaired("this device is not paired with the machine".into()));
        assert!(said(255, "Permission denied (publickey).").contains("ssh-copy-id desk"));
        assert!(said(127, "sh: 1: exec: not found").contains("Set it up again"));
        assert!(said(1, "cowork-deckd: `--stdio` is not something this knows\n\nUsage: x").contains("too old"));
        assert!(said(1, "cowork-deckd: cowork-deckd is not running there (gone)\n").ends_with("cowork-deckd is not running there (gone)"));
    }
}
