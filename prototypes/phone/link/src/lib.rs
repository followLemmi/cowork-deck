//! PROTOTYPE (#717). A phone's browser as a client of a daemon: iroh in WebAssembly,
//! through the relay, speaking `cowork_core::wire`.

#[path = "../../../../crates/cowork-core/src/wire/frame.rs"]
#[allow(dead_code)]
mod frame;

use frame::{Frame, Read};
use iroh::endpoint::{presets, Connection};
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

#[wasm_bindgen(start)]
pub fn start() {
    console_error_panic_hook::set_once();
}

/// A new device key.
#[wasm_bindgen]
pub fn new_key() -> Vec<u8> {
    SecretKey::generate().to_bytes().to_vec()
}

#[wasm_bindgen]
pub struct Phone {
    ep: Endpoint,
    relay: RelayUrl,
}

#[wasm_bindgen]
impl Phone {
    /// Bind with this device's key, on a relay that asks for `token`.
    pub async fn open(key: Vec<u8>, relay: String, token: String) -> Result<Phone, JsValue> {
        let key: [u8; 32] = key.try_into().map_err(|_| said("not a key"))?;
        let relay: RelayUrl = relay.parse().map_err(said)?;
        let config = RelayConfig::new(relay.clone(), None).with_auth_token(token);
        let ep = Endpoint::builder(presets::Minimal)
            .relay_mode(RelayMode::Custom(RelayMap::from_iter([config])))
            .secret_key(SecretKey::from_bytes(&key))
            .bind().await.map_err(said)?;
        Ok(Phone { ep, relay })
    }

    pub fn id(&self) -> String {
        self.ep.id().to_string()
    }

    fn at(&self, host: &str) -> Result<EndpointAddr, JsValue> {
        Ok(EndpointAddr::new(host.parse::<EndpointId>().map_err(said)?).with_relay_url(self.relay.clone()))
    }

    /// Pair with the machine that showed `code`, and what it calls itself.
    pub async fn pair(&self, host: String, code: String, name: String) -> Result<String, JsValue> {
        let conn = self.ep.connect(self.at(&host)?, b"cowork-deck/pair/1").await.map_err(said)?;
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
    pub async fn attach(&self, host: String, heard: js_sys::Function) -> Result<Line, JsValue> {
        let conn = self.ep.connect(self.at(&host)?, b"cowork-deck/1").await.map_err(said)?;
        let because = |e: String, conn: &Connection| said(conn.close_reason().map_or(e, |r| r.to_string()));
        let (mut send, mut recv) = conn.open_bi().await.map_err(|e| because(e.to_string(), &conn))?;
        let me = json!({ "protocol": 1, "version": "0.0.0-phone" }).to_string();
        let mut greeting = b"cowork-deck\n".to_vec();
        greeting.extend((me.len() as u32).to_be_bytes());
        greeting.extend(me.as_bytes());
        send.write_all(&greeting).await.map_err(|e| because(e.to_string(), &conn))?;
        let mut magic = [0u8; 12];
        AsyncReadExt::read_exact(&mut recv, &mut magic).await.map_err(|e| because(e.to_string(), &conn))?;
        let len = recv.read_u32().await.map_err(said)? as usize;
        if &magic != b"cowork-deck\n" || len > 65536 {
            return Err(said("it is not cowork-deck"));
        }
        let mut core = vec![0; len];
        AsyncReadExt::read_exact(&mut recv, &mut core).await.map_err(said)?;
        let core = String::from_utf8(core).map_err(said)?;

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
                    // A shell is not part of the prototype.
                    Ok(Read::Frame(_) | Read::Refused(_)) => {}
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

    /// The round trip now, in milliseconds.
    pub fn rtt(&self) -> Option<f64> {
        self.conn.paths().iter().find(|p| p.is_selected()).map(|p| p.rtt().as_secs_f64() * 1000.0)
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
