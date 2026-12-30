//! A port of another machine, opened on this one (#574): a dev server an agent
//! started there, in this machine's browser.
//!
//! One connection per forwarded port, with [`super::PORT_ALPN`], from a device the
//! host has paired, and one stream on it per TCP connection. Each stream begins
//! with a line naming the port, and the host answers with a line before the bytes
//! flow. Both ends are loopback only: the host connects to its own `localhost`, and
//! this machine listens on its own, so nothing is opened to a network on either.
//!
//! The forward ends with its connection: when the host goes, or when the
//! [`Forward`] is dropped.
//!
//! To a machine that only SSH reaches, it is ssh's own forwarding instead
//! ([`super::over_ssh::Tunnel`]).

use super::over_ssh::Tunnel;
use iroh::endpoint::{Connection, RecvStream, SendStream};
use serde::{Deserialize, Serialize};
use tokio::net::{TcpListener, TcpStream};

#[derive(Serialize, Deserialize)]
struct Asked {
    port: u16,
}

#[derive(Serialize, Deserialize)]
struct Answered {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    refused: Option<String>,
}

/// The host's side: each stream of `conn` to the port it names, until it closes.
pub async fn serve(conn: Connection) {
    while let Ok((send, recv)) = conn.accept_bi().await {
        tokio::spawn(async move {
            // Ending is how a forwarded connection is done with, so there is
            // nothing to say about how it ended.
            let _ = carry(send, recv).await;
        });
    }
}

async fn carry(mut send: SendStream, mut recv: RecvStream) -> Result<(), String> {
    let asked: Asked = serde_json::from_str(&line(&mut recv).await?).map_err(|_| "not a forward".to_string())?;
    let tcp = match local(asked.port).await {
        Ok(tcp) => tcp,
        Err(e) => {
            let refused = Some(format!("nothing answers on port {} there ({e})", asked.port));
            write(&mut send, &Answered { refused }).await?;
            let _ = send.finish();
            return Ok(());
        }
    };
    write(&mut send, &Answered { refused: None }).await?;
    pipe(tcp, send, recv).await
}

/// To a port of this machine, as a program listening on `localhost` may be on
/// either of its addresses.
async fn local(port: u16) -> std::io::Result<TcpStream> {
    match TcpStream::connect(("127.0.0.1", port)).await {
        Ok(tcp) => Ok(tcp),
        Err(e) => TcpStream::connect(("::1", port)).await.map_err(|_| e),
    }
}

async fn pipe(mut tcp: TcpStream, mut send: SendStream, recv: RecvStream) -> Result<(), String> {
    let mut stream = tokio::io::join(recv, &mut send);
    let done = tokio::io::copy_bidirectional(&mut tcp, &mut stream).await;
    let _ = send.finish();
    done.map(drop).map_err(|e| e.to_string())
}

/// A line, read a byte at a time so that nothing after it is taken.
async fn line(recv: &mut RecvStream) -> Result<String, String> {
    let mut bytes = Vec::new();
    let mut byte = [0u8; 1];
    while bytes.len() < 256 {
        match recv.read(&mut byte).await.map_err(|e| e.to_string())? {
            Some(0) | None => return Err("it ended before saying anything".into()),
            Some(_) if byte[0] == b'\n' => return String::from_utf8(bytes).map_err(|e| e.to_string()),
            Some(_) => bytes.push(byte[0]),
        }
    }
    Err("the line is too long".into())
}

async fn write(send: &mut SendStream, value: &impl Serialize) -> Result<(), String> {
    let mut line = serde_json::to_vec(value).map_err(|e| e.to_string())?;
    line.push(b'\n');
    send.write_all(&line).await.map_err(|e| e.to_string())
}

/// A port of another machine, listened for on this one's `localhost`.
pub struct Forward {
    /// The port here: the same as there when it was free.
    pub local: u16,
    by: By,
}

enum By {
    Peer { conn: Connection, listening: tokio::task::JoinHandle<()> },
    Ssh(Tunnel),
}

impl From<Tunnel> for Forward {
    fn from(tunnel: Tunnel) -> Forward {
        Forward { local: tunnel.local, by: By::Ssh(tunnel) }
    }
}

impl Forward {
    /// Listen here for `port` of the host at the other end of `conn`, after
    /// checking that something answers there.
    pub async fn open(conn: Connection, port: u16) -> Result<Forward, String> {
        // Once first, so that a port nothing listens on is said now rather than
        // in the browser.
        let (send, recv) = conn.open_bi().await.map_err(|e| e.to_string())?;
        let (send, recv) = ask(send, recv, port).await?;
        drop((send, recv));
        let listener = match TcpListener::bind(("127.0.0.1", port)).await {
            Ok(listener) => listener,
            Err(_) => TcpListener::bind(("127.0.0.1", 0)).await.map_err(|e| format!("could not listen here ({e})"))?,
        };
        let local = listener.local_addr().map_err(|e| e.to_string())?.port();
        let conn2 = conn.clone();
        let listening = tokio::spawn(async move {
            loop {
                tokio::select! {
                    accepted = listener.accept() => {
                        let Ok((tcp, _)) = accepted else { continue };
                        let conn = conn2.clone();
                        tokio::spawn(async move {
                            let Ok((send, recv)) = conn.open_bi().await else { return };
                            if let Ok((send, recv)) = ask(send, recv, port).await {
                                let _ = pipe(tcp, send, recv).await;
                            }
                        });
                    }
                    _ = conn2.closed() => break,
                }
            }
        });
        Ok(Forward { local, by: By::Peer { conn, listening } })
    }

    /// Whether the host has gone, and with it the forward.
    pub fn ended(&self) -> bool {
        match &self.by {
            By::Peer { conn, listening } => conn.close_reason().is_some() || listening.is_finished(),
            By::Ssh(tunnel) => tunnel.ended(),
        }
    }
}

impl Drop for Forward {
    fn drop(&mut self) {
        // An ssh ends by being dropped.
        if let By::Peer { conn, listening } = &self.by {
            listening.abort();
            conn.close(0u32.into(), b"no longer forwarded");
        }
    }
}

async fn ask(mut send: SendStream, mut recv: RecvStream, port: u16) -> Result<(SendStream, RecvStream), String> {
    write(&mut send, &Asked { port }).await?;
    let answered: Answered = serde_json::from_str(&line(&mut recv).await?).map_err(|_| "the machine does not forward ports".to_string())?;
    match answered.refused {
        Some(why) => Err(why),
        None => Ok((send, recv)),
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Caller, Peers, Reach};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    /// A machine with a server on a port, a device paired with it, and the server
    /// reached through a forward.
    #[tokio::test]
    async fn a_port_of_the_host_answers_here_until_the_forward_is_dropped() {
        let (host_dir, device_dir) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let host = Peers::open(host_dir.path(), Reach::Here).unwrap();
        let ticket: super::super::Ticket = host.invite().unwrap().ticket.parse().unwrap();
        let (ep, _) = host.endpoint().await.unwrap();
        let meeting = host.clone();
        tokio::spawn(async move {
            while let Some(incoming) = ep.accept().await {
                let meeting = meeting.clone();
                tokio::spawn(async move {
                    if let Ok(conn) = incoming.await {
                        meeting.meet(conn).await;
                    }
                });
            }
        });
        let at = host.addr().unwrap();

        // Asked for before pairing, it is refused.
        let device = Caller::open(device_dir.path(), Reach::Here).unwrap();
        assert!(device.forward_to(at.clone(), 1).await.is_err(), "not paired yet");
        device.pair(&ticket, at.clone(), "Laptop").await.unwrap();

        let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = server.local_addr().unwrap().port();
        tokio::spawn(async move {
            while let Ok((mut tcp, _)) = server.accept().await {
                tokio::spawn(async move {
                    let (mut r, mut w) = tcp.split();
                    let _ = tokio::io::copy(&mut r, &mut w).await;
                });
            }
        });

        let forward = device.forward_to(at.clone(), port).await.unwrap();
        // The port is taken here, by the server itself, so another is chosen.
        assert_ne!(forward.local, port);
        for word in ["first", "second"] {
            let mut tcp = tokio::net::TcpStream::connect(("127.0.0.1", forward.local)).await.unwrap();
            tcp.write_all(word.as_bytes()).await.unwrap();
            let mut back = vec![0u8; word.len()];
            tcp.read_exact(&mut back).await.unwrap();
            assert_eq!(back, word.as_bytes());
        }
        assert!(!forward.ended());

        let closed = { let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap(); l.local_addr().unwrap().port() };
        let said = device.forward_to(at.clone(), closed).await.err().unwrap();
        assert!(said.contains("nothing answers on port"), "{said}");

        let again = device.forward_to(at.clone(), port).await.unwrap();
        host.leave().await;
        let since = std::time::Instant::now();
        while !again.ended() && since.elapsed() < std::time::Duration::from_secs(5) {
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        assert!(again.ended(), "the host stopping ends the forward at once");
        eprintln!("ended after {:?}", since.elapsed());

        let local = forward.local;
        drop(forward);
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        assert!(tokio::net::TcpStream::connect(("127.0.0.1", local)).await.is_err(), "no longer listened for");
    }
}
