//! The core's end of a connection.

use super::frame::{self, Frame, Read};
use super::hello::{self, Hello, Refused};
use super::message::{Code, Message, Request, WireError};
use super::output::{Chunk, OutputLog};
use serde::Serialize;
use serde_json::Value;
use std::collections::VecDeque;
use std::future::Future;
use std::io;
use std::panic::AssertUnwindSafe;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt};
use tokio::sync::{Notify, OwnedSemaphorePermit, Semaphore};

/// How many bytes of events may wait for a client before it is given up on.
///
/// An event is some hundred bytes, so this is tens of thousands of them: not a
/// slow moment, but a client that has stopped reading.
pub const MAX_UNSENT_EVENTS: usize = 4 * 1024 * 1024;

/// How many requests of one client may be running at once.
pub const MAX_IN_FLIGHT: usize = 64;

/// How much output goes out before control is looked at again, and before another
/// session gets its turn. It is what typing waits behind on a slow link.
const CHUNK: usize = 16 * 1024;

pub type Answer = Pin<Box<dyn Future<Output = Result<Value, WireError>> + Send>>;

/// What a connection calls into.
pub trait Service: Send + Sync + 'static {
    /// Start on a request.
    ///
    /// **What this does before it returns happens in the order the requests were
    /// sent; what the returned future does happens beside every other request.** So
    /// anything whose order matters, a keystroke above all, is done here, and
    /// anything that may take a while, in the future. Waiting in here holds up the
    /// whole connection.
    fn call(&self, peer: &Peer, method: &str, params: Value) -> Answer;
}

/// How a connection came to its end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Closed {
    /// The client closed it.
    Ended,
    /// The stream broke.
    Cut,
    /// The client stopped reading and its events piled up.
    TooSlow,
}

/// One attached client, as the core sees it: somewhere to send things.
///
/// Cheap to clone, never blocks, and safe to use after the connection has gone,
/// when all of it does nothing.
#[derive(Clone)]
pub struct Peer(Arc<Shared>);

struct Shared {
    out: Mutex<Outgoing>,
    /// There may be something to send.
    wake: Arc<Notify>,
    /// `Outgoing::closed` was set from outside the connection's own loops.
    closing: Notify,
    /// Room for answers, in bytes.
    room: Arc<Semaphore>,
}

#[derive(Default)]
struct Outgoing {
    control: VecDeque<Queued>,
    unsent_events: usize,
    /// In the order they are next served.
    sessions: VecDeque<Attached>,
    closed: Option<Closed>,
}

struct Queued {
    frame: Arc<Vec<u8>>,
    /// The room an answer takes up, given back once it has been written. An event
    /// has none and is counted in `unsent_events` instead.
    room: Option<OwnedSemaphorePermit>,
}

struct Attached {
    session: String,
    log: Arc<OutputLog>,
    offset: u64,
}

fn encode(m: &Message) -> Vec<u8> {
    Frame::Control(serde_json::to_vec(m).expect("a message is always JSON")).encode()
}

/// An event as it goes on the wire. `None` for a payload that is not JSON, which
/// no payload in `events` can be.
pub(super) fn event(name: &str, data: &impl Serialize) -> Option<Arc<Vec<u8>>> {
    let data = serde_json::to_value(data).ok()?;
    Some(Arc::new(encode(&Message::Event { event: name.to_string(), data })))
}

impl Peer {
    fn new() -> Peer {
        Peer(Arc::new(Shared {
            out: Default::default(),
            wake: Default::default(),
            closing: Notify::new(),
            room: Arc::new(Semaphore::new(frame::MAX)),
        }))
    }

    fn out(&self) -> std::sync::MutexGuard<'_, Outgoing> {
        self.0.out.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub fn is_open(&self) -> bool {
        self.out().closed.is_none()
    }

    /// Tell this client that something happened. `event` is one of `events::names`.
    pub fn event(&self, name: &str, data: &impl Serialize) {
        if let Some(frame) = event(name, data) {
            self.unasked(frame);
        }
    }

    /// Queue something the client did not ask for, and give up on a client that has
    /// let too much of it pile up.
    pub(super) fn unasked(&self, frame: Arc<Vec<u8>>) {
        let mut out = self.out();
        if out.closed.is_some() {
            return;
        }
        out.unsent_events += frame.len();
        if out.unsent_events > MAX_UNSENT_EVENTS {
            out.close(Closed::TooSlow);
            drop(out);
            self.0.closing.notify_one();
            return;
        }
        out.control.push_back(Queued { frame, room: None });
        drop(out);
        self.0.wake.notify_one();
    }

    fn refuse(&self, why: String) {
        self.unasked(Arc::new(encode(&Message::Refused { refused: why })));
    }

    async fn answer(&self, id: u64, result: Result<Value, WireError>) {
        let message = match result {
            Ok(ok) => Message::Ok { id, ok },
            Err(error) => Message::Error { id, error },
        };
        let mut frame = encode(&message);
        if frame.len() > frame::MAX {
            let why = format!("the answer is {} bytes, and the most is {}", frame.len(), frame::MAX);
            frame = encode(&Message::Error { id, error: WireError::new(Code::TooLarge, why) });
        }
        // Closed with the connection, so an answer with nobody to go to ends here.
        let Ok(room) = self.0.room.clone().acquire_many_owned(frame.len() as u32).await else { return };
        let mut out = self.out();
        if out.closed.is_none() {
            out.control.push_back(Queued { frame: Arc::new(frame), room: Some(room) });
            drop(out);
            self.0.wake.notify_one();
        }
    }

    /// Send this session's output from `offset` on, and whatever follows. Takes the
    /// place of an earlier attachment to the same session.
    ///
    /// False when the session's id is too long to be framed.
    pub fn attach(&self, session: &str, log: Arc<OutputLog>, offset: u64) -> bool {
        if session.len() > u8::MAX as usize {
            return false;
        }
        // Before the position is queued, so that nothing written in between is
        // written without a wake.
        log.watch(&self.0.wake);
        let mut out = self.out();
        if out.closed.is_none() {
            out.sessions.retain(|a| a.session != session);
            out.sessions.push_back(Attached { session: session.to_string(), log, offset });
            drop(out);
            self.0.wake.notify_one();
        }
        true
    }

    /// Stop sending this session's output. A chunk already on its way still arrives.
    pub fn detach(&self, session: &str) {
        self.out().sessions.retain(|a| a.session != session);
    }

    fn close(&self, why: Closed) -> Closed {
        self.0.room.close();
        self.out().close(why)
    }

    /// What to write next: control if there is any, and otherwise one chunk from
    /// the session that has waited longest. The permit has to live until the frame
    /// is written, which is what makes an answer take up room until then.
    fn next(&self) -> Option<Queued> {
        let mut out = self.out();
        if let Some(q) = out.control.pop_front() {
            if q.room.is_none() {
                out.unsent_events -= q.frame.len();
            }
            return Some(q);
        }
        for _ in 0..out.sessions.len() {
            let mut a = out.sessions.pop_front()?;
            let frame = match a.log.read(a.offset, CHUNK) {
                Chunk::Wait => {
                    out.sessions.push_back(a);
                    continue;
                }
                Chunk::Bytes(offset, bytes) => {
                    a.offset = offset + bytes.len() as u64;
                    let frame = Frame::Output { session: a.session.clone(), offset, bytes };
                    out.sessions.push_back(a);
                    frame
                }
                Chunk::End(offset) => Frame::OutputEnd { session: a.session, offset },
            };
            return Some(Queued { frame: Arc::new(frame.encode()), room: None });
        }
        None
    }
}

impl Outgoing {
    /// The first reason stands.
    fn close(&mut self, why: Closed) -> Closed {
        self.control.clear();
        self.sessions.clear();
        self.unsent_events = 0;
        *self.closed.get_or_insert(why)
    }
}

/// A client that has greeted us and is of a version we can serve.
pub struct Connection<S> {
    stream: S,
    peer: Peer,
    /// What the client said about itself.
    pub client: Hello,
}

/// Greet whoever is on `stream`. Nothing in the core has been touched when this
/// refuses.
pub async fn accept<S>(mut stream: S, me: &Hello) -> Result<Connection<S>, Refused>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    match hello::exchange(&mut stream, me).await {
        Ok(client) => Ok(Connection { stream, peer: Peer::new(), client }),
        Err(e) => {
            // So that the greeting reaches a client we refuse: it needs our version
            // to say which side to update.
            let _ = stream.shutdown().await;
            Err(e)
        }
    }
}

impl<S> Connection<S>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    /// The client to send to, before or while it is served.
    pub fn peer(&self) -> Peer {
        self.peer.clone()
    }

    /// Answer requests until the connection ends.
    ///
    /// Requests still running then are left to finish, since half a merge is worse
    /// than one whose answer nobody heard. What the client held is the caller's to
    /// let go of.
    pub async fn serve(self, service: Arc<dyn Service>) -> Closed {
        let (from, to) = tokio::io::split(self.stream);
        let peer = self.peer;
        let why = tokio::select! {
            why = read_requests(from, &peer, service) => why,
            _ = write_frames(to, &peer) => Closed::Cut,
            _ = peer.0.closing.notified() => Closed::TooSlow,
        };
        peer.close(why)
    }
}

async fn write_frames<W: AsyncWrite + Unpin>(mut to: W, peer: &Peer) -> io::Result<()> {
    loop {
        match peer.next() {
            Some(q) => to.write_all(&q.frame).await?,
            None => {
                to.flush().await?;
                peer.0.wake.notified().await;
            }
        }
    }
}

async fn read_requests<R: AsyncRead + Unpin>(mut from: R, peer: &Peer, service: Arc<dyn Service>) -> Closed {
    let in_flight = Arc::new(Semaphore::new(MAX_IN_FLIGHT));
    loop {
        let body = match frame::read(&mut from).await {
            Err(_) => return Closed::Cut,
            Ok(Read::End) => return Closed::Ended,
            Ok(Read::Refused(why)) => {
                peer.refuse(why);
                continue;
            }
            Ok(Read::Frame(Frame::Control(body))) => body,
            Ok(Read::Frame(_)) => {
                peer.refuse("only the core sends output".into());
                continue;
            }
        };
        let Ok(json) = serde_json::from_slice::<Value>(&body) else {
            peer.refuse("a control frame that is not JSON".into());
            continue;
        };
        let id = json["id"].as_u64();
        let request: Request = match (serde_json::from_value(json), id) {
            (Ok(r), _) => r,
            (Err(e), None) => {
                peer.refuse(format!("a control frame that is not a request: {e}"));
                continue;
            }
            (Err(e), Some(id)) => {
                peer.answer(id, Err(WireError::new(Code::BadParams, e.to_string()))).await;
                continue;
            }
        };
        let Ok(running) = in_flight.clone().acquire_owned().await else { return Closed::Cut };
        // A fault in one method is that method's. It must not take the connection
        // with it, and the caller must not wait for ever for an answer.
        let begun = std::panic::catch_unwind(AssertUnwindSafe(|| {
            service.call(peer, &request.method, request.params)
        }));
        let peer = peer.clone();
        tokio::spawn(async move {
            let result = match begun {
                Ok(answer) => tokio::spawn(answer).await.ok(),
                Err(_) => None,
            };
            let result = result.unwrap_or_else(|| {
                Err(WireError::new(Code::Failed, format!("`{}` failed inside the core", request.method)))
            });
            peer.answer(request.id, result).await;
            drop(running);
        });
    }
}
