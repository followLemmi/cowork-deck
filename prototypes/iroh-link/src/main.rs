//! PROTOTYPE for #546 - throwaway. Can two machines behind separate routers
//! share a session through iroh, with no VPN and no open ports?
//!
//!   iroh-link key   <file>                         create a device key, print its id
//!   iroh-link relay                                a relay of our own (self-signed, lab only)
//!   iroh-link host  <key> <allowed> [relay-url]    own a PTY, serve paired devices
//!   iroh-link probe <key> <host-id> [relay-url]    connect, measure, reconnect, report
//!
//! Without a relay url the public n0 relays and lookup service are used, and the
//! peer is found by its key alone. With one, nothing outside the lab is contacted.

use anyhow::{Context, Result, anyhow, bail};
use iroh::{
    Endpoint, EndpointAddr, EndpointId, RelayMap, RelayMode, RelayUrl, SecretKey,
    endpoint::{Connection, PathEvent, RecvStream, SendStream, presets},
};
use std::{
    collections::HashMap,
    io::{Read, Write},
    net::{Ipv4Addr, SocketAddr},
    sync::{Arc, Mutex},
    time::{Duration, Instant, SystemTime},
};
use tokio::{
    sync::{Notify, mpsc},
    time::{sleep, timeout},
};

const ALPN: &[u8] = b"cowork-deck/prototype/0";
const REFUSED: u32 = 403;

fn say(event: &str, text: impl std::fmt::Display) {
    let t = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap().as_millis();
    println!("{t} {event} {text}");
}

fn key(path: &str) -> Result<SecretKey> {
    let raw = hex::decode(std::fs::read_to_string(path)?.trim())?;
    Ok(SecretKey::from_bytes(&raw.try_into().map_err(|_| anyhow!("bad key"))?))
}

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt().with_env_filter(tracing_subscriber::EnvFilter::from_default_env()).with_writer(std::io::stderr).init();
    let a: Vec<String> = std::env::args().collect();
    let at = |i: usize| a.get(i).map(String::as_str);
    match at(1) {
        Some("key") => {
            let path = at(2).context("file")?;
            let k = SecretKey::generate();
            std::fs::write(path, hex::encode(k.to_bytes()))?;
            println!("{}", k.public());
            Ok(())
        }
        Some("relay") => relay().await,
        Some("host") => host(at(2).context("key")?, at(3).context("allowed")?, at(4)).await,
        Some("probe") => probe(at(2).context("key")?, at(3).context("host id")?, at(4)).await,
        _ => bail!("usage: key | relay | host | probe"),
    }
}

async fn endpoint(key_file: &str, relay: Option<&str>) -> Result<Endpoint> {
    let b = match relay {
        Some(list) => {
            // Lab relays sign their own certificates and leave them in /lab.
            let urls = list.split(',').map(|u| u.parse::<RelayUrl>()).collect::<Result<Vec<_>, _>>()?;
            let ask = std::env::var("ASK_ADDRESS").ok().and_then(|u| u.parse().ok());
            let roots: Vec<rustls::pki_types::CertificateDer<'static>> = urls
                .iter()
                .chain(&ask)
                .filter_map(|u| std::fs::read(format!("/lab/{}.der", u.host_str()?)).ok().map(Into::into))
                .collect();
            let token = std::env::var("RELAY_TOKEN").ok();
            let map: RelayMap = urls
                .into_iter()
                .map(|u| match &token {
                    // Our relay on Cloudflare: asks for a token, has no UDP side.
                    Some(t) if u.host_str().is_some_and(|h| h.ends_with(".workers.dev")) => iroh::RelayConfig::new(u, None).with_auth_token(t),
                    _ => iroh::RelayConfig::new(u, Some(Default::default())),
                })
                .collect();
            let b = Endpoint::builder(presets::Minimal).relay_mode(RelayMode::Custom(map));
            if roots.is_empty() { b } else { b.ca_tls_config(iroh_relay::tls::CaTlsConfig::embedded().with_extra_roots(roots)) }
        }
        None => Endpoint::builder(presets::N0),
    };
    let mut b = b.secret_key(key(key_file)?).alpns(vec![ALPN.to_vec()]);
    // How much of one stream may be in flight: the limit that keeps a large
    // transfer from filling a slow relay's queue and freezing the typing.
    if let Some(kib) = std::env::var("WINDOW_KIB").ok().and_then(|w| w.parse::<u32>().ok()) {
        b = b.transport_config(iroh::endpoint::QuicTransportConfig::builder().stream_receive_window((kib * 1024).into()).build());
    }
    if std::env::var("RELAY_ONLY").is_ok() {
        b = b.clear_ip_transports();
    }
    let ep = b.bind().await?;
    // Our Cloudflare relay cannot tell a device its public address, as that needs
    // UDP. Any iroh relay can. iroh would also move its traffic there, so it is
    // in the list only for as long as it takes to ask.
    if let Ok(ask) = std::env::var("ASK_ADDRESS") {
        let url: RelayUrl = ask.parse()?;
        timeout(Duration::from_secs(20), ep.online()).await?;
        let before: Vec<SocketAddr> = ep.addr().ip_addrs().copied().collect();
        let t = Instant::now();
        ep.insert_relay(url.clone(), Arc::new(iroh::RelayConfig::new(url.clone(), Some(Default::default())))).await;
        ep.network_change().await; // asks at once instead of at the next check
        let mut found = vec![];
        while found.is_empty() && t.elapsed() < Duration::from_secs(10) {
            sleep(Duration::from_millis(50)).await;
            found = ep.addr().ip_addrs().copied().filter(|a| !before.contains(a)).collect();
        }
        for a in &found {
            ep.add_external_addr(*a).await;
        }
        ep.remove_relay(&url).await;
        say("public-address", format!("{} found in {} ms", found.len(), t.elapsed().as_millis()));
        sleep(Duration::from_secs(1)).await;
        say("home-relay", format!("{:?}", ep.addr().relay_urls().collect::<Vec<_>>()));
    }
    Ok(ep)
}

// ---- relay ---------------------------------------------------------------

async fn relay() -> Result<()> {
    use iroh_relay::server::{CertConfig, QuicConfig, RelayConfig, Server, ServerConfig, TlsConfig};
    let ip = std::env::var("RELAY_IP").context("RELAY_IP")?;
    let cert = rcgen::generate_simple_self_signed(vec![ip.clone()])?;
    let k = rustls::pki_types::PrivatePkcs8KeyDer::from(cert.signing_key.serialize_der());
    let server_config = rustls::ServerConfig::builder_with_provider(iroh_relay::tls::default_provider())
        .with_safe_default_protocol_versions()?
        .with_no_client_auth()
        .with_single_cert(vec![cert.cert.der().clone()], k.into())?;
    std::fs::write(format!("/lab/{ip}.der"), cert.cert.der())?;
    let any = |p| SocketAddr::from((Ipv4Addr::UNSPECIFIED, p));
    let listener = std::net::TcpListener::bind(any(443))?;
    let mut r = RelayConfig::new(any(80));
    r.tls = Some(TlsConfig::from_https_listener(listener, CertConfig::Manual { server_config })?);
    let mut c = ServerConfig::default();
    c.relay = Some(r);
    c.quic = Some(QuicConfig::new(any(7842)));
    let s = Server::spawn(c).await.map_err(|e| anyhow!("{e:?}"))?;
    say("relay-up", format!("https://{ip}"));
    std::future::pending::<()>().await;
    drop(s);
    Ok(())
}

// ---- host ----------------------------------------------------------------

/// A session outlives every connection to it: output is kept with its offset,
/// and a returning client asks for what it has not seen.
#[derive(Default)]
struct Session {
    out: Mutex<Vec<u8>>,
    more: Notify,
    input: Mutex<Option<Box<dyn Write + Send>>>,
}

fn start_pty(s: Arc<Session>) -> Result<()> {
    let pair = portable_pty::native_pty_system().openpty(Default::default())?;
    let mut cmd = portable_pty::CommandBuilder::new("sh");
    cmd.args(["-c", "i=0; while :; do echo tick $i; i=$((i+1)); sleep 0.05; done"]);
    let child = pair.slave.spawn_command(cmd)?;
    let mut reader = pair.master.try_clone_reader()?;
    *s.input.lock().unwrap() = Some(pair.master.take_writer()?);
    std::thread::spawn(move || {
        let _keep = (pair, child);
        let mut b = [0u8; 4096];
        while let Ok(n @ 1..) = reader.read(&mut b) {
            s.out.lock().unwrap().extend_from_slice(&b[..n]);
            s.more.notify_waiters();
        }
    });
    Ok(())
}

async fn host(key_file: &str, allowed: &str, relay: Option<&str>) -> Result<()> {
    let ep = endpoint(key_file, relay).await?;
    say("host-id", ep.id());
    let t = Instant::now();
    if timeout(Duration::from_secs(20), ep.online()).await.is_ok() {
        say("online", format!("{} ms", t.elapsed().as_millis()));
    }
    let session = Arc::new(Session::default());
    start_pty(session.clone())?;
    let live: Arc<Mutex<HashMap<usize, Connection>>> = Default::default();

    // Revocation: the allow list is read again each second and live connections
    // of a device that left it are closed.
    let paired = {
        let file = allowed.to_string();
        move |id: EndpointId| std::fs::read_to_string(&file).unwrap_or_default().lines().any(|l| l.trim() == id.to_string())
    };
    let (l, p) = (live.clone(), paired.clone());
    tokio::spawn(async move {
        loop {
            sleep(Duration::from_secs(1)).await;
            l.lock().unwrap().retain(|_, c| {
                let keep = c.close_reason().is_none();
                if keep && !p(c.remote_id()) {
                    say("revoked", c.remote_id().fmt_short());
                    c.close(REFUSED.into(), b"revoked");
                    return false;
                }
                keep
            });
        }
    });

    while let Some(incoming) = ep.accept().await {
        let (session, live, paired) = (session.clone(), live.clone(), paired.clone());
        tokio::spawn(async move {
            let Ok(conn) = incoming.await else { return };
            let id = conn.remote_id();
            if !paired(id) {
                say("refused", id.fmt_short());
                conn.close(REFUSED.into(), b"not paired");
                return;
            }
            say("accepted", id.fmt_short());
            live.lock().unwrap().insert(conn.stable_id(), conn.clone());
            while let Ok((tx, rx)) = conn.accept_bi().await {
                tokio::spawn(serve(session.clone(), tx, rx));
            }
            say("gone", format!("{} {:?}", id.fmt_short(), conn.close_reason()));
        });
    }
    Ok(())
}

async fn serve(s: Arc<Session>, mut tx: SendStream, mut rx: RecvStream) -> Result<()> {
    let mut kind = [0u8; 1];
    rx.read_exact(&mut kind).await?;
    match kind[0] {
        // the session: offset in, then keys in and output out
        b's' => {
            let mut at = [0u8; 8];
            rx.read_exact(&mut at).await?;
            let mut at = u64::from_be_bytes(at) as usize;
            let keys = s.clone();
            tokio::spawn(async move {
                let mut b = [0u8; 1024];
                while let Ok(Some(n)) = rx.read(&mut b).await {
                    if let Some(w) = keys.input.lock().unwrap().as_mut() {
                        let _ = w.write_all(&b[..n]);
                    }
                }
            });
            loop {
                let wait = s.more.notified();
                tokio::pin!(wait);
                wait.as_mut().enable();
                let next = s.out.lock().unwrap().get(at..).unwrap_or_default().to_vec();
                if next.is_empty() {
                    wait.await;
                } else {
                    at += next.len();
                    tx.write_all(&next).await?;
                }
            }
        }
        // echo, for the application's own latency
        b'e' => {
            let mut b = [0u8; 8];
            loop {
                rx.read_exact(&mut b).await?;
                tx.write_all(&b).await?;
            }
        }
        // bulk, for throughput
        _ => {
            let block = vec![7u8; 1 << 16];
            for _ in 0..(32 << 20) / block.len() {
                tx.write_all(&block).await?;
            }
            tx.finish()?;
            Ok(())
        }
    }
}

// ---- probe ---------------------------------------------------------------

fn route(c: &Connection) -> String {
    let paths = c.paths();
    let sel = paths.iter().find(|p| p.is_selected()).map(|p| {
        let kind = if p.is_ip() { "direct" } else { "relay" };
        format!("{kind} {:?} rtt={:.1}ms", p.remote_addr(), p.rtt().as_secs_f64() * 1e3)
    });
    format!("{} ({} paths)", sel.unwrap_or("none".into()), paths.iter().count())
}

/// What the person has on screen: every tick must arrive once and in order,
/// whatever happened to the connections underneath.
#[derive(Default)]
struct Screen {
    seen: u64,
    tail: Vec<u8>,
    tick: Option<u64>,
    faults: u64,
    typed: HashMap<String, Instant>,
    last: Option<Instant>,
}

impl Screen {
    fn take(&mut self, data: &[u8]) {
        if let Some(gap) = self.last.map(|l| l.elapsed()).filter(|g| g.as_millis() > 700) {
            say("output-gap", format!("{} ms", gap.as_millis()));
        }
        self.last = Some(Instant::now());
        self.seen += data.len() as u64;
        self.tail.extend_from_slice(data);
        while let Some(i) = self.tail.iter().position(|b| *b == b'\n') {
            let line: Vec<u8> = self.tail.drain(..=i).collect();
            let line = String::from_utf8_lossy(&line).trim().to_string();
            if let Some(n) = line.strip_prefix("tick ").and_then(|n| n.parse::<u64>().ok()) {
                if self.tick.is_some_and(|t| t + 1 != n) {
                    self.faults += 1;
                    say("FAULT", format!("{:?} then {n}", self.tick));
                }
                self.tick = Some(n);
            } else if let Some(t) = self.typed.remove(&line) {
                say("typed-echo", format!("{:.1} ms", t.elapsed().as_secs_f64() * 1e3));
            }
        }
    }
}

async fn probe(key_file: &str, host: &str, relay: Option<&str>) -> Result<()> {
    let ep = endpoint(key_file, relay).await?;
    let mut addr = EndpointAddr::new(host.parse::<EndpointId>()?);
    for u in relay.into_iter().flat_map(|r| r.split(',')) {
        addr = addr.with_relay_url(u.parse()?);
    }
    let seconds: u64 = std::env::var("SECONDS_TOTAL").ok().and_then(|s| s.parse().ok()).unwrap_or(20);
    let quick = std::env::var("QUICK_DETECT").is_ok();
    let end = SystemTime::now() + Duration::from_secs(seconds);
    let screen = Arc::new(Mutex::new(Screen::default()));
    let mut first = true;
    let mut wait = Duration::from_millis(100);
    while SystemTime::now() < end {
        let t = Instant::now();
        let conn = match timeout(Duration::from_secs(5), ep.connect(addr.clone(), ALPN)).await {
            Ok(Ok(c)) => c,
            other => {
                say("connect-failed", format!("after {} ms: {}", t.elapsed().as_millis(), match other { Ok(Err(e)) => format!("{e:#}"), _ => "timeout".into() }));
                sleep(wait).await;
                wait = (wait * 2).min(Duration::from_secs(2));
                continue;
            }
        };
        wait = Duration::from_millis(100);
        say(if first { "connected" } else { "reconnected" }, format!("{} ms via {}", t.elapsed().as_millis(), route(&conn)));
        let why = tokio::select! {
            r = session(&conn, screen.clone(), t, quick, first) => format!("{:#}", r.unwrap_err()),
            e = conn.closed() => format!("{e}"),
            _ = async { loop { sleep(Duration::from_millis(200)).await; if SystemTime::now() >= end { break } } } => "done".into(),
        };
        say("final-route", route(&conn));
        say("ended", &why);
        if why == "done" || why.contains("not paired") || why.contains("revoked") {
            conn.close(0u32.into(), b"bye");
            break;
        }
        conn.close(1u32.into(), b"replaced");
        if quick {
            ep.network_change().await;
        }
        first = false;
    }
    let s = screen.lock().unwrap().tick;
    say("summary", format!("ticks={s:?} faults={}", screen.lock().unwrap().faults));
    let _ = timeout(Duration::from_secs(3), ep.close()).await;
    Ok(())
}

async fn session(conn: &Connection, screen: Arc<Mutex<Screen>>, t0: Instant, quick: bool, first: bool) -> Result<()> {
    use n0_future::StreamExt;
    let c = conn.clone();
    tokio::spawn(async move {
        let mut ev = c.path_events();
        while let Some(e) = ev.next().await {
            let ms = t0.elapsed().as_millis();
            match e {
                PathEvent::Opened { remote_addr, .. } => say("path-open", format!("+{ms} ms {remote_addr:?}")),
                PathEvent::Closed { remote_addr, .. } => say("path-closed", format!("+{ms} ms {remote_addr:?}")),
                PathEvent::Selected { remote_addr, .. } => say("path-used", format!("+{ms} ms {remote_addr:?}")),
                _ => {}
            }
        }
    });

    let (mut tx, mut rx) = conn.open_bi().await?;
    tx.write_all(b"s").await?;
    let seen = screen.lock().unwrap().seen;
    tx.write_all(&seen.to_be_bytes()).await?;
    let out = screen.clone();
    let output = async move {
        let mut b = vec![0u8; 1 << 16];
        let mut said = false;
        loop {
            let n = rx.read(&mut b).await?.context("session stream ended")?;
            if !said {
                say("first-output", format!("+{} ms from byte {seen}", t0.elapsed().as_millis()));
                said = true;
            }
            out.lock().unwrap().take(&b[..n]);
        }
        #[allow(unreachable_code)]
        Ok::<(), anyhow::Error>(())
    };
    let typed = screen.clone();
    let typing = async move {
        for i in 0u64.. {
            sleep(Duration::from_secs(2)).await;
            let word = format!("k{}x{i}", t0.elapsed().as_millis());
            typed.lock().unwrap().typed.insert(word.clone(), Instant::now());
            tx.write_all(format!("{word}\n").as_bytes()).await?;
        }
        Ok::<(), anyhow::Error>(())
    };

    let (mut etx, mut erx) = conn.open_bi().await?;
    etx.write_all(b"e").await?;
    let (seen_tx, mut seen_rx) = mpsc::unbounded_channel::<()>();
    let c = conn.clone();
    let echo = async move {
        let mut times = vec![];
        let mut b = [0u8; 8];
        loop {
            let t = Instant::now();
            etx.write_all(&[1; 8]).await?;
            erx.read_exact(&mut b).await?;
            let _ = seen_tx.send(());
            times.push(t.elapsed().as_secs_f64() * 1e3);
            if times.len() == 40 {
                times.sort_by(f64::total_cmp);
                say("echo", format!("median {:.1} p95 {:.1} max {:.1} ms, {}", times[20], times[37], times[39], route(&c)));
                times.clear();
            }
            sleep(Duration::from_millis(100)).await;
        }
        #[allow(unreachable_code)]
        Ok::<(), anyhow::Error>(())
    };
    // The application's own heartbeat: with it a dead connection is dropped after
    // 3 s of silence instead of waiting for the transport's own timeout.
    let watch = async move {
        loop {
            let limit = if quick { 3 } else { 3600 };
            if timeout(Duration::from_secs(limit), seen_rx.recv()).await.is_err() {
                bail!("no answer for {limit} s");
            }
        }
        #[allow(unreachable_code)]
        Ok::<(), anyhow::Error>(())
    };
    // Sleep stops the monotonic clock and not the wall clock. A jump between the
    // two means we were away, so the old connection is not worth waiting for.
    let woke = async move {
        loop {
            let (m, w) = (Instant::now(), SystemTime::now());
            sleep(Duration::from_millis(500)).await;
            let away = w.elapsed().unwrap_or_default().saturating_sub(m.elapsed());
            if quick && away > Duration::from_secs(5) {
                bail!("slept for {} s", away.as_secs());
            }
        }
        #[allow(unreachable_code)]
        Ok::<(), anyhow::Error>(())
    };
    let c = conn.clone();
    let bulk = async move {
        if first && std::env::var("BULK").is_ok() {
            sleep(Duration::from_secs(8)).await;
            let t = Instant::now();
            let (mut tx, mut rx) = c.open_bi().await?;
            tx.write_all(b"b").await?;
            let mut n = 0;
            let mut told = Instant::now();
            while let Some(chunk) = rx.read_chunk(1 << 20).await? {
                n += chunk.len();
                if told.elapsed().as_secs() >= 5 {
                    told = Instant::now();
                    say("bulk-so-far", format!("{:.1} MB, {:.1} Mbit/s", n as f64 / 1e6, n as f64 * 8.0 / 1e6 / t.elapsed().as_secs_f64()));
                }
            }
            say("bulk", format!("{:.0} Mbit/s, {}", n as f64 * 8.0 / 1e6 / t.elapsed().as_secs_f64(), route(&c)));
        }
        std::future::pending::<Result<()>>().await
    };
    tokio::select! { r = output => r, r = typing => r, r = echo => r, r = watch => r, r = woke => r, r = bulk => r }
}

