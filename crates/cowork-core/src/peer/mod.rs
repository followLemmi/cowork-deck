//! Another machine's way in: by its key, through iroh, with no port opened and no
//! VPN (ADR-0023).
//!
//! Each machine holds a key pair, in `device.key` of its config directory. The
//! daemon accepts a connection only from a key on its list of [`devices`], and
//! settles that before the protocol of [`crate::wire`] is spoken; from there on a
//! device is a client like the window, over a QUIC stream instead of a socket.
//! A key gets on the list only by a code a person asked for at this machine, and
//! taking it off closes its connections at once.
//!
//! iroh connects directly where it can and through a relay where it cannot. The
//! relay forwards what it cannot read, and sees that two keys talk, when, and how
//! much. It is ours unless [`relay`] says otherwise; the address lookup is iroh's.
//!
//! A machine with nothing paired is on no network: the endpoint is bound when a
//! code is first asked for, or at start when the list is not empty.

pub mod devices;
pub mod forward;
pub mod hosts;
pub mod relay;
pub mod ssh;

/// For a client of [`Caller`], which names machines and holds connections.
pub use iroh::endpoint::Connection;
pub use iroh::EndpointId;

use devices::{Device, Devices};
use relay::{Relay, Relays};
use iroh::endpoint::{presets, RecvStream, SendStream};
use iroh::{Endpoint, EndpointAddr, RelayMode, SecretKey};
use serde::{Deserialize, Serialize};
use std::io::{self, Write as _};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::io::{AsyncBufReadExt, BufReader};

/// The protocol of [`crate::wire`], for a paired device.
pub const ALPN: &[u8] = b"cowork-deck/1";
/// A code, for a device that is not paired yet. Nothing else is said on it.
pub const PAIR_ALPN: &[u8] = b"cowork-deck/pair/1";
/// A port of the host, opened on the device: see [`forward`].
pub const PORT_ALPN: &[u8] = b"cowork-deck/port/1";

/// Why a connection was closed, as QUIC carries it.
const NOT_PAIRED: u32 = 403;
const REVOKED: u32 = 410;
const LEAVING: u32 = 503;

/// How long either side waits for the other while pairing.
const PAIRING: Duration = Duration::from_secs(30);

/// The stream a client and a daemon speak [`crate::wire`] over.
pub type Stream = tokio::io::Join<RecvStream, SendStream>;

/// Where an endpoint looks for the others.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reach {
    /// From any network, through iroh's relays, and found by its key: where it is
    /// is published to iroh's address lookup.
    Host,
    /// The same, but only looking others up. A client on a machine that is also a
    /// host shares its key, and publishing would hide where the host is.
    Client,
    /// Only on this machine's loopback, with no relay and no lookup: for tests,
    /// which must neither need nor reach the internet.
    Here,
}

/// This machine's key, made the first time it is asked for. Readable by this user
/// alone: whoever holds it can be this machine to every host that paired it.
pub fn key(dir: &Path) -> io::Result<SecretKey> {
    let path = dir.join("device.key");
    match std::fs::read(&path) {
        Ok(bytes) => {
            let bytes: [u8; 32] = bytes.try_into()
                .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, format!("{} is not a key", path.display())))?;
            Ok(SecretKey::from_bytes(&bytes))
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            std::fs::create_dir_all(dir)?;
            let key = SecretKey::generate();
            // `create_new`: of two processes that make one at once, one key wins and
            // the other reads it.
            match std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&path) {
                Ok(mut file) => {
                    file.write_all(&key.to_bytes())?;
                    file.sync_all()?;
                    Ok(key)
                }
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => self::key(dir),
                Err(e) => Err(e),
            }
        }
        Err(e) => Err(e),
    }
}

/// An endpoint that answers `alpns`, or none when it only connects, going
/// through `relays`.
pub async fn endpoint(key: SecretKey, reach: Reach, relays: &Relays, alpns: Vec<Vec<u8>>) -> Result<Endpoint, String> {
    use iroh::address_lookup::{DnsAddressLookup, PkarrPublisher, PkarrResolver};
    let mode = match relays {
        Relays::Public => iroh::endpoint::default_relay_mode(),
        Relays::Ours(relay) => RelayMode::Custom(iroh::RelayMap::from_iter([relay.config()?])),
    };
    let builder = match reach {
        Reach::Host | Reach::Client => {
            let b = Endpoint::builder(presets::Minimal)
                .address_lookup(PkarrResolver::n0_dns())
                .address_lookup(DnsAddressLookup::n0_dns())
                .relay_mode(mode);
            if reach == Reach::Host { b.address_lookup(PkarrPublisher::n0_dns()) } else { b }
        }
        Reach::Here => Endpoint::builder(presets::Minimal)
            .relay_mode(RelayMode::Disabled)
            .clear_ip_transports()
            .bind_addr("127.0.0.1:0")
            .map_err(|e| e.to_string())?,
    };
    let ep = builder.secret_key(key).alpns(alpns).bind().await.map_err(|e| format!("could not open a peer endpoint ({e})"))?;
    if reach != Reach::Here && matches!(relays, Relays::Ours(_)) {
        relay::learn_address(ep.clone());
    }
    Ok(ep)
}

/// What a device needs to pair with a host: which host, the code it showed, and
/// the relay it is on when that asks for a token. Written `<host id>:<code>`, or
/// `<host id>:<code>:<token>@<relay>`, to be pasted or read off a QR code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ticket {
    pub host: EndpointId,
    pub code: String,
    pub relay: Option<Relay>,
}

impl std::fmt::Display for Ticket {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}:{}", self.host, self.code)?;
        match &self.relay {
            Some(relay) => write!(f, ":{}@{}", relay.token, relay.url),
            None => Ok(()),
        }
    }
}

impl FromStr for Ticket {
    type Err = String;
    fn from_str(s: &str) -> Result<Ticket, String> {
        let mut parts = s.trim().splitn(3, ':');
        let (Some(host), Some(code)) = (parts.next(), parts.next()) else {
            return Err("a pairing ticket is the host's id, a colon and the code".into());
        };
        let host = host.parse().map_err(|_| "the first part of the ticket is not a machine's id".to_string())?;
        let relay = match parts.next() {
            Some(rest) => {
                let (token, url) = rest.split_once('@').ok_or("the end of the ticket is not a relay")?;
                Some(Relay::new(url, token)?)
            }
            None => None,
        };
        Ok(Ticket { host, code: code.to_string(), relay })
    }
}

/// What the host showed, for [`Peers::invite`]'s caller.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Invitation {
    pub code: String,
    /// The code with the host's id, which is all another device needs.
    pub ticket: String,
    pub expires_in_s: u64,
}

/// One line each way.
#[derive(Serialize, Deserialize)]
struct Asked {
    code: String,
    name: String,
}

#[derive(Serialize, Deserialize)]
struct Answered {
    /// What the host calls itself, on a yes.
    #[serde(default)]
    host: Option<String>,
    #[serde(default)]
    refused: Option<String>,
}

/// A host's side of it: who may connect, and who is connected.
pub struct Peers {
    key: SecretKey,
    reach: Reach,
    relays: Relays,
    pub devices: Devices,
    /// The machines this one paired with, and the way to them.
    pub hosts: hosts::Hosts,
    caller: Caller,
    endpoint: tokio::sync::OnceCell<Endpoint>,
    /// Every connection of a paired device, until it closes.
    live: Mutex<Vec<Connection>>,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// This machine's name, as another device shows it.
pub fn machine_name() -> String {
    let mut buf = [0u8; 256];
    // SAFETY: the buffer is as long as the length given, and gethostname writes no
    // further.
    let got = unsafe { libc::gethostname(buf.as_mut_ptr().cast(), buf.len()) };
    let end = buf.iter().position(|b| *b == 0).unwrap_or(buf.len());
    let name = if got == 0 { String::from_utf8_lossy(&buf[..end]).into_owned() } else { String::new() };
    let name = name.trim_end_matches(".local").to_string();
    if name.is_empty() { "A machine".into() } else { name }
}

impl Peers {
    /// Those of config directory `dir`.
    pub fn open(dir: &Path, reach: Reach) -> io::Result<Arc<Peers>> {
        let key = key(dir)?;
        let relays = relay::chosen(dir)?;
        let devices = Devices::open(&dir.join("devices.json"))?;
        let hosts = hosts::Hosts::open(&dir.join("hosts.json"))?;
        let caller = Caller::open(dir, reach.calling())?;
        Ok(Arc::new(Peers { key, reach, relays, devices, hosts, caller, endpoint: Default::default(), live: Default::default() }))
    }

    /// Pair this machine with the host of `ticket`, and keep it among the machines
    /// this one may reach.
    pub async fn pair_with(&self, ticket: &Ticket) -> Result<Device, String> {
        self.pair_with_at(ticket, ticket.host.into()).await
    }

    /// The same, with the host at an address known without a lookup, as a test has it.
    pub async fn pair_with_at(&self, ticket: &Ticket, at: EndpointAddr) -> Result<Device, String> {
        let name = self.caller.pair(ticket, at, &machine_name()).await?;
        self.hosts.add(&ticket.host.to_string(), &name, ticket.relay.clone()).map_err(|e| format!("paired, but could not keep it ({e})"))
    }

    /// The relays this machine goes through.
    pub fn relays(&self) -> &Relays {
        &self.relays
    }

    pub fn id(&self) -> EndpointId {
        self.key.public()
    }

    /// Whether the endpoint is to be bound at start.
    pub fn wanted(&self) -> bool {
        !self.devices.list().is_empty()
    }

    /// The endpoint, and whether it was bound by this call. The caller of a first
    /// bind is to accept on it.
    pub async fn endpoint(&self) -> Result<(Endpoint, bool), String> {
        let mut first = false;
        let ep = self.endpoint.get_or_try_init(|| async {
            first = true;
            endpoint(self.key.clone(), self.reach, &self.relays, vec![ALPN.to_vec(), PAIR_ALPN.to_vec(), PORT_ALPN.to_vec()]).await
        }).await?;
        Ok((ep.clone(), first))
    }

    /// Where it can be reached, for a test that connects with no address lookup.
    pub fn addr(&self) -> Option<EndpointAddr> {
        self.endpoint.get().map(Endpoint::addr)
    }

    /// A code for one more device. The endpoint must be bound by then.
    pub fn invite(&self) -> Result<Invitation, String> {
        let code = self.devices.new_code(Instant::now())?;
        let relay = match &self.relays {
            Relays::Ours(relay) => Some(relay.clone()),
            Relays::Public => None,
        };
        let ticket = Ticket { host: self.id(), code: code.clone(), relay }.to_string();
        Ok(Invitation { code, ticket, expires_in_s: devices::CODE_LIFE.as_secs() })
    }

    /// Close every device's connections, saying why, so that each knows at once
    /// rather than when the connection times out. For a daemon that is stopping.
    pub async fn leave(&self) {
        let live: Vec<Connection> = lock(&self.live).drain(..).collect();
        for conn in &live {
            conn.close(LEAVING.into(), b"the machine is stopping");
        }
        if let Some(ep) = self.endpoint.get() {
            // A moment for the closes to leave, through a relay too, before the
            // endpoint takes the relay's connection down with it.
            if !live.is_empty() {
                tokio::time::sleep(Duration::from_millis(300)).await;
            }
            let _ = tokio::time::timeout(Duration::from_secs(2), ep.close()).await;
        }
    }

    /// Take a device off the list and close what it has open. Whether it was on it.
    pub fn revoke(&self, id: &str) -> io::Result<bool> {
        // Off the list first: a connection let in after this is checked against it.
        let was = self.devices.remove(id)?;
        let mut live = lock(&self.live);
        live.retain(|c| {
            let theirs = c.remote_id().to_string() == id;
            if theirs {
                c.close(REVOKED.into(), b"this device is no longer paired");
            }
            !theirs && c.close_reason().is_none()
        });
        Ok(was)
    }

    /// A connection that came in: a stream of the protocol from a paired device, or
    /// `None` once it has been dealt with otherwise.
    pub async fn meet(&self, conn: Connection) -> Option<(EndpointId, Stream)> {
        let id = conn.remote_id();
        if conn.alpn() == PAIR_ALPN {
            if let Err(e) = self.welcome(&conn).await {
                eprintln!("warning: a device could not pair ({e})");
            }
            return None;
        }
        {
            // Checked and kept under one lock, which `revoke` takes after it has
            // taken the key off the list: a connection is either refused or closed.
            let mut live = lock(&self.live);
            if !self.devices.knows(&id.to_string()) {
                conn.close(NOT_PAIRED.into(), b"this device is not paired with the machine");
                return None;
            }
            live.retain(|c| c.close_reason().is_none());
            live.push(conn.clone());
        }
        if conn.alpn() == PORT_ALPN {
            tokio::spawn(forward::serve(conn));
            return None;
        }
        let (send, recv) = conn.accept_bi().await.ok()?;
        Some((id, tokio::io::join(recv, send)))
    }

    /// The host's side of a pairing.
    async fn welcome(&self, conn: &Connection) -> Result<(), String> {
        let (mut send, recv) = tokio::time::timeout(PAIRING, conn.accept_bi()).await
            .map_err(|_| "it said nothing".to_string())?
            .map_err(|e| e.to_string())?;
        let asked: Asked = read_line(recv).await?;
        let answer = match self.devices.redeem(&asked.code, &conn.remote_id().to_string(), &asked.name, Instant::now()) {
            Ok(device) => {
                eprintln!("paired {} ({})", device.name, conn.remote_id().fmt_short());
                Answered { host: Some(machine_name()), refused: None }
            }
            Err(why) => Answered { host: None, refused: Some(why.says().into()) },
        };
        write_line(&mut send, &answer).await?;
        // Until the device has read it and gone.
        let _ = tokio::time::timeout(PAIRING, conn.closed()).await;
        Ok(())
    }

    /// Devices that may connect.
    pub fn list(&self) -> Vec<Device> {
        self.devices.list()
    }
}

async fn read_line<T: serde::de::DeserializeOwned>(recv: RecvStream) -> Result<T, String> {
    // A line of a pairing is short; a longer one is not a pairing.
    let mut line = String::new();
    let mut reader = BufReader::new(tokio::io::AsyncReadExt::take(recv, 4096));
    tokio::time::timeout(PAIRING, reader.read_line(&mut line)).await
        .map_err(|_| "no answer".to_string())?
        .map_err(|e| e.to_string())?;
    serde_json::from_str(&line).map_err(|_| "the other side does not pair as cowork-deck".to_string())
}

async fn write_line(send: &mut SendStream, value: &impl Serialize) -> Result<(), String> {
    let mut line = serde_json::to_vec(value).map_err(|e| e.to_string())?;
    line.push(b'\n');
    send.write_all(&line).await.map_err(|e| e.to_string())?;
    send.finish().map_err(|e| e.to_string())
}

/// Pair this machine with the host of `ticket`, as `name`. On a yes the host is
/// returned by what it calls itself.
pub async fn pair(ep: &Endpoint, host: EndpointAddr, code: &str, name: &str) -> Result<String, String> {
    let conn = ep.connect(host, PAIR_ALPN).await.map_err(|e| format!("could not reach the machine ({e})"))?;
    let (mut send, recv) = conn.open_bi().await.map_err(|e| e.to_string())?;
    write_line(&mut send, &Asked { code: code.to_string(), name: name.to_string() }).await?;
    let answer: Answered = read_line(recv).await?;
    conn.close(0u32.into(), b"done");
    match answer {
        Answered { host: Some(host), .. } => Ok(host),
        Answered { refused, .. } => Err(refused.unwrap_or_else(|| "the machine said no".into())),
    }
}

/// Why a connection to another machine came to nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Unreached {
    /// It answered, and does not let this machine in: never paired, or unpaired.
    NotPaired(String),
    /// It could not be reached, or did not answer as cowork-deck.
    Unreachable(String),
}

impl std::fmt::Display for Unreached {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Unreached::NotPaired(why) | Unreached::Unreachable(why) => f.write_str(why),
        }
    }
}

impl From<Unreached> for String {
    fn from(u: Unreached) -> String {
        u.to_string()
    }
}

/// A host that refuses this machine closes the connection at once, so the refusal
/// can arrive as any step of connecting fails. Each is read in the light of it.
async fn refused_or(conn: &Connection, why: String) -> Unreached {
    let _ = tokio::time::timeout(Duration::from_secs(5), conn.closed()).await;
    if not_paired(conn) {
        Unreached::NotPaired(closed_because(conn).unwrap_or(why))
    } else {
        Unreached::Unreachable(why)
    }
}

/// A host that has paired this machine, greeted as a client of [`crate::wire`].
/// The connection is for asking which way it goes.
pub async fn attach(ep: &Endpoint, host: EndpointAddr, me: &crate::wire::hello::Hello)
    -> Result<(Connection, crate::wire::client::Client, crate::wire::client::Arrivals, crate::wire::hello::Hello), Unreached> {
    let conn = ep.connect(host, ALPN).await.map_err(|e| Unreached::Unreachable(format!("could not reach the machine ({e})")))?;
    let (send, recv) = match conn.open_bi().await {
        Ok(stream) => stream,
        Err(e) => return Err(refused_or(&conn, e.to_string()).await),
    };
    match crate::wire::client::connect(tokio::io::join(recv, send), me).await {
        Ok((client, arrivals, core)) => Ok((conn, client, arrivals, core)),
        Err(e) => Err(refused_or(&conn, e.to_string()).await),
    }
}

impl Reach {
    /// How one that is this reaches out to others.
    pub fn calling(self) -> Reach {
        match self {
            Reach::Host | Reach::Client => Reach::Client,
            Reach::Here => Reach::Here,
        }
    }
}

/// This machine's way out to the machines it paired with: one endpoint for all of
/// them, with this machine's key, bound when it is first needed, going through
/// this machine's relay and each host's own.
pub struct Caller {
    key: SecretKey,
    reach: Reach,
    relays: Relays,
    hosts: PathBuf,
    endpoint: tokio::sync::OnceCell<Endpoint>,
    /// The hosts' relays already given to the endpoint.
    added: Mutex<Vec<String>>,
}

impl Caller {
    /// That of config directory `dir`.
    pub fn open(dir: &Path, reach: Reach) -> io::Result<Caller> {
        Ok(Caller {
            key: key(dir)?,
            reach,
            relays: relay::chosen(dir)?,
            hosts: dir.join("hosts.json"),
            endpoint: Default::default(),
            added: Default::default(),
        })
    }

    /// The endpoint, able to go through `relay` too.
    async fn endpoint(&self, relay: Option<&Relay>) -> Result<&Endpoint, String> {
        let ep = self.endpoint.get_or_try_init(|| endpoint(self.key.clone(), self.reach, &self.relays, vec![])).await?;
        if let Some(relay) = relay {
            let mine = matches!(&self.relays, Relays::Ours(r) if r.url == relay.url);
            let fresh = !mine && !lock(&self.added).contains(&relay.url);
            if fresh && self.reach != Reach::Here {
                ep.insert_relay(relay.url()?, Arc::new(relay.config()?)).await;
                lock(&self.added).push(relay.url.clone());
            }
        }
        Ok(ep)
    }

    /// `host`, which must have paired this machine, greeted as a client.
    pub async fn attach(&self, host: EndpointId, me: &crate::wire::hello::Hello)
        -> Result<(Connection, crate::wire::client::Client, crate::wire::client::Arrivals, crate::wire::hello::Hello), Unreached> {
        let relay = hosts::relay_of(&self.hosts, &host.to_string()).ok().flatten();
        let ep = self.endpoint(relay.as_ref()).await.map_err(Unreached::Unreachable)?;
        attach(ep, host.into(), me).await
    }

    /// `host` at an address known without a lookup, as a test has it.
    pub async fn attach_at(&self, host: EndpointAddr, me: &crate::wire::hello::Hello)
        -> Result<(Connection, crate::wire::client::Client, crate::wire::client::Arrivals, crate::wire::hello::Hello), Unreached> {
        attach(self.endpoint(None).await.map_err(Unreached::Unreachable)?, host, me).await
    }

    /// Open `port` of `host`, which must have paired this machine, on this one.
    pub async fn forward(&self, host: EndpointId, port: u16) -> Result<forward::Forward, String> {
        let relay = hosts::relay_of(&self.hosts, &host.to_string()).ok().flatten();
        let ep = self.endpoint(relay.as_ref()).await?;
        self.forward_at(ep, host.into(), port).await
    }

    /// The same, with the host at an address known without a lookup, as a test has it.
    pub async fn forward_to(&self, host: EndpointAddr, port: u16) -> Result<forward::Forward, String> {
        self.forward_at(self.endpoint(None).await?, host, port).await
    }

    async fn forward_at(&self, ep: &Endpoint, host: EndpointAddr, port: u16) -> Result<forward::Forward, String> {
        let conn = ep.connect(host, PORT_ALPN).await.map_err(|e| format!("could not reach the machine ({e})"))?;
        forward::Forward::open(conn, port).await
    }

    /// Pair with the host of `ticket` as `name`; what the host calls itself, on a yes.
    pub async fn pair(&self, ticket: &Ticket, at: EndpointAddr, name: &str) -> Result<String, String> {
        pair(self.endpoint(ticket.relay.as_ref()).await?, at, &ticket.code, name).await
    }
}

/// Why a host closed a connection, in words, if it said.
pub fn closed_because(conn: &Connection) -> Option<String> {
    match conn.close_reason()? {
        iroh::endpoint::ConnectionError::ApplicationClosed(c) => Some(String::from_utf8_lossy(&c.reason).into_owned()),
        other => Some(other.to_string()),
    }
}

/// Whether the host closed it because this machine is not, or no longer, paired.
pub fn not_paired(conn: &Connection) -> bool {
    matches!(conn.close_reason(), Some(iroh::endpoint::ConnectionError::ApplicationClosed(c))
        if c.error_code == NOT_PAIRED.into() || c.error_code == REVOKED.into())
}

/// Whether a connection goes straight to the other machine or through a relay.
pub fn is_direct(conn: &Connection) -> bool {
    conn.paths().iter().any(|p| p.is_selected() && p.is_ip())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ticket_names_the_hosts_relay_only_when_it_asks_for_a_token() {
        let host = SecretKey::generate().public();
        let plain = Ticket { host, code: "ABCD-EFGH".into(), relay: None };
        assert_eq!(plain.to_string(), format!("{host}:ABCD-EFGH"));
        assert_eq!(plain.to_string().parse::<Ticket>().unwrap(), plain);

        let relay = Relay::new("https://relay.example.com/", "t0k_en").unwrap();
        let ours = Ticket { relay: Some(relay), ..plain };
        let written = ours.to_string();
        assert_eq!(written, format!("{host}:ABCD-EFGH:t0k_en@https://relay.example.com/"));
        assert_eq!(format!("  {written}\n").parse::<Ticket>().unwrap(), ours);

        assert!("nothing".parse::<Ticket>().is_err());
        assert!(format!("{host}:ABCD:no-relay-here").parse::<Ticket>().is_err());
        assert!(format!("{host}:ABCD:tok@relay.example.com").parse::<Ticket>().is_err());
    }
}
