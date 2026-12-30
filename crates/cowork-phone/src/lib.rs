//! A phone's browser as a client of the daemon (ADR-0034): iroh in WebAssembly, which
//! has only the relay there, speaking `cowork_core::wire`. The other half is
//! `phone/phone-host.ts`.
#![cfg(target_family = "wasm")]

// The frames are the daemon's own. The rest of `wire` is for threads and sockets.
#[path = "../../cowork-core/src/wire/frame.rs"]
#[allow(dead_code)]
mod frame;

/// These are `cowork_core`'s, and a test there holds them to it.
const ALPN: &[u8] = b"cowork-deck/1";
const PAIR_ALPN: &[u8] = b"cowork-deck/pair/1";
const MAGIC: &[u8; 12] = b"cowork-deck\n";
const PROTOCOL: u32 = 1;

/// In place of a relay's address, for iroh's public relays.
const PUBLIC: &str = "public";

/// How a host closes on a device it does not let in, or no longer.
const SHUT_OUT: [u32; 2] = [403, 410];

use base64::{prelude::BASE64_STANDARD, Engine};
use frame::{Frame, Read};
use iroh::address_lookup::PkarrResolver;
use iroh::endpoint::{presets, Connection, ConnectionError};
use iroh::{Endpoint, EndpointAddr, EndpointId, RelayConfig, RelayMap, RelayMode, RelayUrl, SecretKey};
use serde_json::{json, Value};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use tokio::io::AsyncReadExt;
use tokio::sync::{mpsc, oneshot};
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::spawn_local;

fn said(e: impl std::fmt::Display) -> JsValue {
    JsValue::from_str(&e.to_string())
}

/// Why there is no connection: a `NotAttached` of the page, as JSON.
fn not(kind: &str, message: impl std::fmt::Display) -> JsValue {
    JsValue::from_str(&json!({ "kind": kind, "message": message.to_string() }).to_string())
}

/// The same for one that ended before it was of use, by what the host said of it.
fn ended(conn: &Connection, e: impl std::fmt::Display) -> JsValue {
    match conn.close_reason() {
        Some(ConnectionError::ApplicationClosed(c)) => {
            let shut = SHUT_OUT.iter().any(|code| c.error_code == (*code).into());
            not(if shut { "notPaired" } else { "unreachable" }, String::from_utf8_lossy(&c.reason))
        }
        Some(why) => not("unreachable", why),
        None => not("unreachable", e),
    }
}

#[wasm_bindgen(start)]
pub fn start() {
    console_error_panic_hook::set_once();
}

/// A new device key.
#[wasm_bindgen]
pub fn new_key() -> Vec<u8> {
    SecretKey::generate().to_bytes().to_vec()
}

/// This phone on one relay, or on iroh's public ones. There can be only one of it there:
/// a relay passes what is for a key to whoever came last with it.
#[wasm_bindgen]
pub struct Phone {
    ep: Endpoint,
    /// None on the public ones: a machine may move from one to another, so where it is
    /// now is looked up each time.
    relay: Option<RelayUrl>,
}

#[wasm_bindgen]
impl Phone {
    /// Bind with this device's key, on a relay that asks for `token`, or on `public`.
    pub async fn open(key: Vec<u8>, relay: String, token: String) -> Result<Phone, JsValue> {
        let key: [u8; 32] = key.try_into().map_err(|_| said("not a key"))?;
        let relay: Option<RelayUrl> = if relay == PUBLIC { None } else { Some(relay.parse().map_err(said)?) };
        let builder = Endpoint::builder(presets::Minimal).secret_key(SecretKey::from_bytes(&key));
        let builder = match &relay {
            Some(url) => builder.relay_mode(RelayMode::Custom(RelayMap::from_iter([RelayConfig::new(url.clone(), None).with_auth_token(token)]))),
            None => builder.relay_mode(RelayMode::Default).address_lookup(PkarrResolver::n0_dns()),
        };
        let ep = builder.bind().await.map_err(said)?;
        Ok(Phone { ep, relay })
    }

    pub fn id(&self) -> String {
        self.ep.id().to_string()
    }

    fn at(&self, host: &str) -> Result<EndpointAddr, JsValue> {
        let at = EndpointAddr::new(host.parse::<EndpointId>().map_err(said)?);
        Ok(match &self.relay {
            Some(relay) => at.with_relay_url(relay.clone()),
            None => at,
        })
    }

    /// Pair with the machine that showed `code`, and what it calls itself.
    pub async fn pair(&self, host: String, code: String, name: String) -> Result<String, JsValue> {
        let conn = self.ep.connect(self.at(&host)?, PAIR_ALPN).await.map_err(said)?;
        let (mut send, mut recv) = conn.open_bi().await.map_err(said)?;
        send.write_all(format!("{}\n", json!({ "code": code, "name": name })).as_bytes()).await.map_err(said)?;
        send.finish().map_err(said)?;
        let line = recv.read_to_end(4096).await.map_err(said)?;
        conn.close(0u32.into(), b"done");
        let answer: Value = serde_json::from_slice(&line).map_err(said)?;
        match answer["host"].as_str() {
            Some(host) => Ok(host.into()),
            None => Err(said(answer["refused"].as_str().unwrap_or("the machine said no"))),
        }
    }

    /// Greet the daemon of `host`. `heard` is called with each thing it says unasked,
    /// as JSON, and with `closed` in the end.
    pub async fn attach(&self, host: String, version: String, heard: js_sys::Function) -> Result<Line, JsValue> {
        let conn = self.ep.connect(self.at(&host)?, ALPN).await.map_err(|e| not("unreachable", e))?;
        let (mut send, mut recv) = conn.open_bi().await.map_err(|e| ended(&conn, e))?;
        let me = json!({ "protocol": PROTOCOL, "version": version }).to_string();
        let greeting = [&MAGIC[..], &(me.len() as u32).to_be_bytes(), me.as_bytes()].concat();
        send.write_all(&greeting).await.map_err(|e| ended(&conn, e))?;
        let mut magic = [0u8; 12];
        AsyncReadExt::read_exact(&mut recv, &mut magic).await.map_err(|e| ended(&conn, e))?;
        let len = recv.read_u32().await.map_err(|e| ended(&conn, e))? as usize;
        if &magic != MAGIC || len > 65536 {
            return Err(not("refused", "It did not answer as cowork-deck."));
        }
        let mut core = vec![0; len];
        AsyncReadExt::read_exact(&mut recv, &mut core).await.map_err(|e| ended(&conn, e))?;
        let hello: Value = serde_json::from_slice(&core).map_err(|e| not("refused", e))?;
        if hello["protocol"].as_u64() != Some(PROTOCOL.into()) {
            return Err(not("version", format!("This page speaks protocol {PROTOCOL}, and version {} there protocol {}.", hello["version"], hello["protocol"])));
        }
        let core = hello.to_string();

        let waiting: Waiting = Default::default();
        *waiting.borrow_mut() = Some(HashMap::new());
        let (out, mut to_write) = mpsc::unbounded_channel::<Vec<u8>>();
        spawn_local(async move {
            while let Some(f) = to_write.recv().await {
                if send.write_all(&f).await.is_err() { break }
            }
        });
        let answers = waiting.clone();
        spawn_local(async move {
            let tell = |v: Value| { let _ = heard.call1(&JsValue::NULL, &v.to_string().into()); };
            loop {
                match frame::read(&mut recv).await {
                    Ok(Read::Frame(Frame::Control(body))) => {
                        let Ok(v) = serde_json::from_slice::<Value>(&body) else { continue };
                        match v["id"].as_u64() {
                            Some(id) => {
                                let to = answers.borrow_mut().as_mut().and_then(|w| w.remove(&id));
                                if let Some(to) = to { let _ = to.send(String::from_utf8_lossy(&body).into_owned()); }
                            }
                            None if v["event"].is_string() => tell(json!({ "kind": "event", "event": v["event"], "data": v["data"] })),
                            None => {}
                        }
                    }
                    Ok(Read::Frame(Frame::Output { session, offset, bytes })) => {
                        tell(json!({ "kind": "output", "session": session, "offset": offset, "data": BASE64_STANDARD.encode(bytes) }));
                    }
                    Ok(Read::Frame(Frame::OutputEnd { session, .. })) => tell(json!({ "kind": "ended", "session": session })),
                    Ok(Read::Refused(_)) => {}
                    Ok(Read::End) | Err(_) => break,
                }
            }
            answers.borrow_mut().take();
            tell(json!({ "kind": "closed" }));
        });
        Ok(Line { conn, core, out, waiting, next: Default::default() })
    }

    pub async fn close(&self) {
        self.ep.close().await;
    }
}

type Waiting = Rc<RefCell<Option<HashMap<u64, oneshot::Sender<String>>>>>;

/// A connection to one daemon.
#[wasm_bindgen]
pub struct Line {
    conn: Connection,
    core: String,
    out: mpsc::UnboundedSender<Vec<u8>>,
    waiting: Waiting,
    next: std::cell::Cell<u64>,
}

#[wasm_bindgen]
impl Line {
    /// What the daemon said of itself, as JSON.
    pub fn core(&self) -> String {
        self.core.clone()
    }

    /// The whole answer as JSON: `{id, ok}` or `{id, error}`.
    pub fn call(&self, method: String, params: String) -> js_sys::Promise {
        let id = self.next.replace(self.next.get() + 1);
        let (tell, answer) = oneshot::channel();
        let sent = match (self.waiting.borrow_mut().as_mut(), serde_json::from_str::<Value>(&params)) {
            (Some(w), Ok(params)) => {
                w.insert(id, tell);
                self.out.send(Frame::Control(json!({ "id": id, "method": method, "params": params }).to_string().into_bytes()).encode()).is_ok()
            }
            _ => false,
        };
        wasm_bindgen_futures::future_to_promise(async move {
            if sent {
                if let Ok(said) = answer.await { return Ok(said.into()) }
            }
            Ok(json!({ "error": { "code": "closed", "message": "The connection closed before an answer came." } }).to_string().into())
        })
    }

    pub fn close(&self) {
        self.conn.close(0u32.into(), b"done");
    }
}
