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
//! Where neither gets through, a machine that was set up over SSH is reached
//! [`over_ssh`], with the same protocol inside.
//!
//! A machine with nothing paired is on no network: the endpoint is bound when a
//! code is first asked for, or at start when the list is not empty.

pub mod devices;
pub mod forward;
pub mod hosts;
pub mod over_ssh;
pub mod relay;
pub mod ssh;

/// For a client of [`Caller`], which names machines and holds connections.
pub use iroh::endpoint::Connection;
pub use iroh::EndpointId;

use crate::wire::client::{self, Arrivals, Client};
use crate::wire::hello::Hello;
use devices::{Device, Devices};
use relay::{Relay, Relays};
use iroh::endpoint::{presets, RecvStream, SendStream};
use iroh::{Endpoint, EndpointAddr, RelayMode, SecretKey};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::future::Future;
use std::io::{self, Write as _};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, BufReader};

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
    /// The same, but only looking others up, for a program that has no daemon to go
    /// through. It shares the machine's key, and publishing would hide where the host is.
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

/// What a host that let a device in without a code says of itself.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LetIn {
    pub host: String,
    pub name: String,
    pub relay: Option<Relay>,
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
    relays: Relays,
    pub devices: Devices,
    /// The machines this one paired with, and the way to them.
    pub hosts: hosts::Hosts,
    caller: Caller,
    /// The one of `caller` as well: a relay keeps one connection for a key, so a second
    /// endpoint with this machine's would push the first one off, and be pushed off by it.
    endpoint: Arc<tokio::sync::OnceCell<Endpoint>>,
    accepting: AtomicBool,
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
        let caller = Caller { answers: vec![ALPN.to_vec(), PAIR_ALPN.to_vec(), PORT_ALPN.to_vec()], ..Caller::open(dir, reach)? };
        let endpoint = caller.endpoint.clone();
        Ok(Arc::new(Peers { key, relays, devices, hosts, caller, endpoint, accepting: Default::default(), live: Default::default() }))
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

    /// A machine this one paired with, greeted as `me`.
    pub async fn attach(&self, host: EndpointId, me: &Hello) -> Result<Reached, Unreached> {
        self.caller.attach(host, me).await
    }

    /// The way to one, for somebody else on this machine to greet it over.
    pub async fn passage(&self, host: EndpointId) -> Result<Passage, Unreached> {
        self.caller.passage(host).await
    }

    /// Open `port` of one on this machine.
    pub async fn forward(&self, host: EndpointId, port: u16) -> Result<forward::Forward, String> {
        self.caller.forward(host, port).await
    }

    pub fn id(&self) -> EndpointId {
        self.key.public()
    }

    /// Where it can be reached, for a test that connects with no address lookup.
    #[cfg(test)]
    pub fn addr(&self) -> Option<EndpointAddr> {
        self.endpoint.get().map(Endpoint::addr)
    }

    /// Whether the endpoint is to be bound at start.
    pub fn wanted(&self) -> bool {
        !self.devices.list().is_empty()
    }

    /// The endpoint, and whether this is the first to ask for it, who is to accept on
    /// it. It may have been bound before, to reach another machine.
    pub async fn endpoint(&self) -> Result<(Endpoint, bool), String> {
        let ep = self.caller.own().await?;
        Ok((ep, !self.accepting.swap(true, Ordering::Relaxed)))
    }

    /// The relay a device needs the token of to reach this machine.
    fn relay(&self) -> Option<Relay> {
        match &self.relays {
            Relays::Ours(relay) => Some(relay.clone()),
            Relays::Public => None,
        }
    }

    /// Pair the device of key `id` with no code, for someone who is at this machine,
    /// and what that device is to keep of this one.
    pub fn let_in(&self, id: &str, name: &str) -> Result<LetIn, String> {
        let id: EndpointId = id.parse().map_err(|_| format!("`{id}` is not a machine's id"))?;
        self.devices.add(&id.to_string(), name).map_err(|e| format!("could not keep the paired devices ({e})"))?;
        Ok(LetIn { host: self.id().to_string(), name: machine_name(), relay: self.relay() })
    }

    /// A code for one more device. The endpoint must be bound by then.
    pub fn invite(&self) -> Result<Invitation, String> {
        let code = self.devices.new_code(Instant::now())?;
        let ticket = Ticket { host: self.id(), code: code.clone(), relay: self.relay() }.to_string();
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

impl Unreached {
    /// This, when ssh did not get there either.
    fn nor(self, ssh: &str) -> Unreached {
        match self {
            Unreached::Unreachable(why) => Unreached::Unreachable(format!("{why}. Nor over SSH: {ssh}")),
            refused => refused,
        }
    }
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

/// Which way the bytes go to another machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Way {
    Direct,
    Relayed,
    /// Through an ssh, as nothing else got there.
    Ssh,
}

/// What carries the protocol to another machine.
pub enum Link {
    Peer(Connection),
    Ssh,
}

impl Link {
    /// The way it goes now: a peer connection may begin relayed and become direct.
    pub fn way(&self) -> Way {
        match self {
            Link::Peer(conn) if is_direct(conn) => Way::Direct,
            Link::Peer(_) => Way::Relayed,
            Link::Ssh => Way::Ssh,
        }
    }

    /// Why the machine does not let this one in, if that is how it ended.
    pub async fn refused(&self) -> Option<String> {
        let Link::Peer(conn) = self else { return None };
        match refused_or(conn, String::new()).await {
            Unreached::NotPaired(why) => Some(why),
            Unreached::Unreachable(_) => None,
        }
    }

    /// Nothing more goes over it. Where the machine ended it, why is waited for first.
    pub async fn done(&self) {
        if let Link::Peer(conn) = self {
            let _ = tokio::time::timeout(Duration::from_secs(1), conn.closed()).await;
            // Closing takes the place of what the machine said.
            if conn.close_reason().is_none() {
                conn.close(0u32.into(), b"done");
            }
        }
    }
}

/// Another machine's daemon, greeted.
pub struct Reached {
    pub link: Link,
    pub client: Client,
    pub arrivals: Arrivals,
    pub core: Hello,
}

/// A host that has paired this machine, greeted as a client of [`crate::wire`].
pub async fn attach(ep: &Endpoint, host: EndpointAddr, me: &Hello) -> Result<Reached, Unreached> {
    let conn = ep.connect(host, ALPN).await.map_err(|e| Unreached::Unreachable(format!("could not reach the machine ({e})")))?;
    let (send, recv) = match conn.open_bi().await {
        Ok(stream) => stream,
        Err(e) => return Err(refused_or(&conn, e.to_string()).await),
    };
    match client::connect(tokio::io::join(recv, send), me).await {
        Ok((client, arrivals, core)) => Ok(Reached { link: Link::Peer(conn), client, arrivals, core }),
        Err(e) => Err(refused_or(&conn, e.to_string()).await),
    }
}

/// Both ways of a stream, whichever it is.
pub trait Carries: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Carries for T {}

/// The way to another machine, on which nothing was said yet. One that refuses this
/// machine may say so only later: see [`Link::refused`].
pub struct Passage {
    pub link: Link,
    pub stream: Box<dyn Carries>,
}

/// How long the peer transport is waited for before ssh is tried beside it. A
/// connection through a relay takes a second or two.
const HEAD_START: Duration = Duration::from_secs(4);
/// The same for a machine that was last reached over ssh.
const SHORT_START: Duration = Duration::from_millis(1500);

/// This machine's way out to the machines it paired with: one endpoint for all of
/// them, with this machine's key, bound when it is first needed, going through
/// this machine's relay and each host's own. A machine that was set up over SSH is
/// reached that way when the endpoint does not get there.
pub struct Caller {
    key: SecretKey,
    reach: Reach,
    relays: Relays,
    hosts: PathBuf,
    /// What its endpoint answers, where it is a host's as well.
    answers: Vec<Vec<u8>>,
    endpoint: Arc<tokio::sync::OnceCell<Endpoint>>,
    /// One for each relay of a host that is not this machine's, by its address. On the
    /// same endpoint this machine could come to be found through a relay which its own
    /// devices have no token of.
    abroad: tokio::sync::Mutex<HashMap<String, Endpoint>>,
    /// The machines last reached over ssh.
    by_ssh: Mutex<HashSet<EndpointId>>,
    /// Where a test's hosts are, as it has no lookup to find them by.
    here: Mutex<Vec<EndpointAddr>>,
    /// The ssh that is run, which is a test's own in one.
    pub ssh: OsString,
}

impl Caller {
    /// That of config directory `dir`.
    pub fn open(dir: &Path, reach: Reach) -> io::Result<Caller> {
        Ok(Caller {
            key: key(dir)?,
            reach,
            relays: relay::chosen(dir)?,
            hosts: dir.join("hosts.json"),
            answers: vec![],
            endpoint: Default::default(),
            abroad: Default::default(),
            by_ssh: Default::default(),
            here: Default::default(),
            ssh: "ssh".into(),
        })
    }

    /// The endpoint on this machine's own relay.
    async fn own(&self) -> Result<Endpoint, String> {
        self.endpoint.get_or_try_init(|| endpoint(self.key.clone(), self.reach, &self.relays, self.answers.clone())).await.cloned()
    }

    /// The endpoint for a host on `relay`.
    async fn endpoint(&self, relay: Option<&Relay>) -> Result<Endpoint, String> {
        let mine = |relay: &Relay| matches!(&self.relays, Relays::Ours(r) if r.url == relay.url);
        let Some(relay) = relay.filter(|r| self.reach != Reach::Here && !mine(r)) else { return self.own().await };
        let mut abroad = self.abroad.lock().await;
        if let Some(ep) = abroad.get(&relay.url) {
            return Ok(ep.clone());
        }
        let ep = endpoint(self.key.clone(), Reach::Client, &Relays::Ours(relay.clone()), vec![]).await?;
        abroad.insert(relay.url.clone(), ep.clone());
        Ok(ep)
    }

    /// What gets to `host` first: the peer transport, or ssh, which sets off after
    /// it. A no from the machine is an answer, whichever way it came.
    async fn either<T>(&self, host: EndpointId, peer: impl Future<Output = Result<T, Unreached>>, ssh: impl Future<Output = Result<T, Unreached>>)
        -> Result<T, Unreached> {
        let peer = async {
            let done = peer.await;
            if done.is_ok() {
                lock(&self.by_ssh).remove(&host);
            }
            done
        };
        let ssh = async {
            let done = ssh.await;
            if done.is_ok() {
                lock(&self.by_ssh).insert(host);
            }
            done
        };
        tokio::pin!(peer, ssh);
        let start = if lock(&self.by_ssh).contains(&host) { SHORT_START } else { HEAD_START };
        let by_peer = tokio::select! {
            done = &mut peer => done,
            () = tokio::time::sleep(start) => tokio::select! {
                done = &mut peer => done,
                done = &mut ssh => match done {
                    Err(Unreached::Unreachable(no_ssh)) => return peer.await.map_err(|why| why.nor(&no_ssh)),
                    done => return done,
                },
            },
        };
        match by_peer {
            Err(no_peer @ Unreached::Unreachable(_)) => ssh.await.map_err(|why| match why {
                Unreached::Unreachable(no_ssh) => no_peer.nor(&no_ssh),
                refused => refused,
            }),
            done => done,
        }
    }

    /// `host`, which must have paired this machine, greeted as a client.
    pub async fn attach(&self, host: EndpointId, me: &Hello) -> Result<Reached, Unreached> {
        let peer = async {
            let ep = self.endpoint_for(host).await.map_err(Unreached::Unreachable)?;
            let here = lock(&self.here).iter().find(|a| a.id == host).cloned();
            attach(&ep, here.unwrap_or_else(|| host.into()), me).await
        };
        let Some(name) = self.ssh_of(host) else { return peer.await };
        let ssh = async {
            let stream = over_ssh::reach(&self.ssh, &name, host, self.key.public()).await?;
            let (client, arrivals, core) = client::connect(stream, me).await.map_err(|e| Unreached::Unreachable(e.to_string()))?;
            Ok(Reached { link: Link::Ssh, client, arrivals, core })
        };
        self.either(host, peer, ssh).await
    }

    /// The way to `host`, which must have paired this machine.
    pub async fn passage(&self, host: EndpointId) -> Result<Passage, Unreached> {
        let peer = async {
            let ep = self.endpoint_for(host).await.map_err(Unreached::Unreachable)?;
            let at = lock(&self.here).iter().find(|a| a.id == host).cloned().unwrap_or_else(|| host.into());
            let conn = ep.connect(at, ALPN).await.map_err(|e| Unreached::Unreachable(format!("could not reach the machine ({e})")))?;
            match conn.open_bi().await {
                Ok((send, recv)) => Ok(Passage { link: Link::Peer(conn), stream: Box::new(tokio::io::join(recv, send)) }),
                Err(e) => Err(refused_or(&conn, e.to_string()).await),
            }
        };
        let Some(name) = self.ssh_of(host) else { return peer.await };
        let ssh = async {
            let stream = over_ssh::reach(&self.ssh, &name, host, self.key.public()).await?;
            Ok(Passage { link: Link::Ssh, stream: Box::new(stream) })
        };
        self.either(host, peer, ssh).await
    }

    /// The endpoint that gets through the relay `host` was paired through.
    async fn endpoint_for(&self, host: EndpointId) -> Result<Endpoint, String> {
        let relay = hosts::relay_of(&self.hosts, &host.to_string()).ok().flatten();
        self.endpoint(relay.as_ref()).await
    }

    /// The SSH host `host` was set up through, if it was.
    fn ssh_of(&self, host: EndpointId) -> Option<String> {
        hosts::ssh_of(&self.hosts, &host.to_string()).ok().flatten()
    }

    /// Open `port` of `host`, which must have paired this machine, on this one.
    pub async fn forward(&self, host: EndpointId, port: u16) -> Result<forward::Forward, String> {
        // Inside, what the machine said of the port once it was reached: ssh would
        // hear the same.
        let peer = async {
            let ep = self.endpoint_for(host).await.map_err(Unreached::Unreachable)?;
            let at = lock(&self.here).iter().find(|a| a.id == host).cloned().unwrap_or_else(|| host.into());
            let conn = port_of(&ep, at).await.map_err(Unreached::Unreachable)?;
            Ok(forward::Forward::open(conn, port).await)
        };
        let Some(name) = self.ssh_of(host) else { return peer.await? };
        let ssh = async {
            let tunnel = over_ssh::Tunnel::open(&self.ssh, &name, port).await.map_err(Unreached::Unreachable)?;
            Ok(tunnel.map(forward::Forward::from))
        };
        self.either(host, peer, ssh).await?
    }

    /// [`Caller::forward`], with the host at an address known without a lookup.
    #[cfg(test)]
    pub async fn forward_to(&self, host: EndpointAddr, port: u16) -> Result<forward::Forward, String> {
        forward::Forward::open(port_of(&self.endpoint(None).await?, host).await?, port).await
    }

    /// Pair with the host of `ticket` as `name`; what the host calls itself, on a yes.
    pub async fn pair(&self, ticket: &Ticket, at: EndpointAddr, name: &str) -> Result<String, String> {
        if self.reach == Reach::Here {
            lock(&self.here).push(at.clone());
        }
        pair(&self.endpoint(ticket.relay.as_ref()).await?, at, &ticket.code, name).await
    }
}

/// A connection to `host` for its ports.
async fn port_of(ep: &Endpoint, host: EndpointAddr) -> Result<Connection, String> {
    ep.connect(host, PORT_ALPN).await.map_err(|e| format!("could not reach the machine ({e})"))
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

    /// What comes of the two ways when each takes so many seconds and ends so, and
    /// after how many.
    async fn raced(caller: &Caller, host: EndpointId, peer: (u64, Result<&'static str, Unreached>), ssh: (u64, Result<&'static str, Unreached>))
        -> (Result<&'static str, Unreached>, f32) {
        let since = tokio::time::Instant::now();
        let after = |(secs, done)| async move {
            tokio::time::sleep(Duration::from_secs(secs)).await;
            done
        };
        let done = caller.either(host, after(peer), after(ssh)).await;
        (done, since.elapsed().as_secs_f32().round())
    }

    #[tokio::test(start_paused = true)]
    async fn ssh_sets_off_when_the_peer_transport_is_late_and_the_first_there_wins() {
        let dir = tempfile::tempdir().unwrap();
        let caller = Caller::open(dir.path(), Reach::Here).unwrap();
        let host = SecretKey::generate().public();
        let gone = |why: &str| Err(Unreached::Unreachable(why.into()));
        let refused = || Err(Unreached::NotPaired("no".into()));

        assert_eq!(raced(&caller, host, (3, Ok("peer")), (0, Ok("ssh"))).await, (Ok("peer"), 3.0), "ssh is not run at all");
        assert_eq!(raced(&caller, host, (5, Ok("peer")), (3, Ok("ssh"))).await, (Ok("peer"), 5.0));
        assert_eq!(raced(&caller, host, (30, gone("late")), (2, Ok("ssh"))).await, (Ok("ssh"), 6.0));
        // Known by now to be reached over ssh, until the other way works again.
        assert_eq!(raced(&caller, host, (30, gone("late")), (1, Ok("ssh"))).await, (Ok("ssh"), 3.0), "1.5 s and 1 s");
        assert_eq!(raced(&caller, host, (1, Ok("peer")), (0, Ok("ssh"))).await, (Ok("peer"), 1.0));
        assert_eq!(raced(&caller, host, (1, gone("no route")), (1, Ok("ssh"))).await, (Ok("ssh"), 2.0));

        // A no is final whichever way it comes, and one way failing waits for the other.
        assert_eq!(raced(&caller, host, (1, refused()), (0, Ok("ssh"))).await, (refused(), 1.0));
        assert_eq!(raced(&caller, host, (30, gone("late")), (1, refused())).await.0, refused());
        assert_eq!(raced(&caller, host, (9, Ok("peer")), (1, gone("no key"))).await, (Ok("peer"), 9.0));
        let both = || gone("no route. Nor over SSH: no key");
        assert_eq!(raced(&caller, host, (1, gone("no route")), (1, gone("no key"))).await, (both(), 2.0));
        assert_eq!(raced(&caller, host, (9, gone("no route")), (1, gone("no key"))).await, (both(), 9.0));
    }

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

    /// The page of a phone cannot depend on this crate, which is not for a browser.
    #[test]
    fn a_phone_speaks_as_this_does() {
        let phone = include_str!("../../../cowork-phone/src/lib.rs");
        let says = |line: String| assert!(phone.contains(&line), "cowork-phone does not say {line}");
        for (name, is) in [("ALPN", ALPN), ("PAIR_ALPN", PAIR_ALPN)] {
            says(format!("const {name}: &[u8] = b{:?};", std::str::from_utf8(is).unwrap()));
        }
        says(format!("const PROTOCOL: u32 = {};", crate::wire::hello::PROTOCOL));
        says(format!("const SHUT_OUT: [u32; 2] = [{NOT_PAIRED}, {REVOKED}];"));
    }
}
