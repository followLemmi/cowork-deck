//! The other end of a connection: calling into a core and hearing from it.

use super::frame::{self, Frame, Read};
use super::hello::{self, Hello, Refused};
use super::message::{Code, Message, Request, WireError};
use serde_json::Value;
use std::collections::HashMap;
use std::io;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt};
use tokio::sync::{mpsc, oneshot};

/// How much may wait to be taken from [`Arrivals`]. Small on purpose: what fills
/// up here stops the reading, the stream fills behind it, and the core, which is
/// the end that knows how to skip, sees a slow client.
const UNREAD: usize = 64;

/// Something that came without being asked for.
#[derive(Debug, Clone, PartialEq)]
pub enum Arrival {
    /// `event` is one of `events::names`.
    Event { event: String, data: Value },
    /// An offset past the end of the last one means that much was missed.
    Output { session: String, offset: u64, bytes: Vec<u8> },
    /// All of this session's output has arrived.
    OutputEnd { session: String, offset: u64 },
    /// The core could not read a frame of ours, which is a defect in one of the two.
    Refused(String),
}

/// Everything the core sends unasked, in order. `None` once the connection is gone.
///
/// **Keep taking from it**, on a task that does not itself wait for a call: an
/// answer arrives on the same stream, behind whatever is not taken here. Dropping
/// it is fine for a client that wants only answers.
pub type Arrivals = mpsc::Receiver<Arrival>;

/// Callers by request id.
type Callers = HashMap<u64, oneshot::Sender<Result<Value, WireError>>>;
type Waiting = Arc<Mutex<Option<Callers>>>;

/// Calls into a core. Clones share the connection, and it closes with the last.
#[derive(Clone)]
pub struct Client {
    /// With no limit of its own. Waiting for room here would let calls go out in
    /// the order their callers were woken and not the order they were made, and every
    /// request in it has a caller waiting for the answer, which is limit enough.
    out: mpsc::UnboundedSender<Vec<u8>>,
    /// Who is waiting for which answer; `None` once no answer can come.
    waiting: Waiting,
    next: Arc<AtomicU64>,
}

fn closed() -> WireError {
    WireError::new(Code::Closed, "The connection closed before an answer came.")
}

fn lock(w: &Waiting) -> std::sync::MutexGuard<'_, Option<Callers>> {
    w.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Greet the core on `stream`, and return it with what it said about itself.
pub async fn connect<S>(mut stream: S, me: &Hello) -> Result<(Client, Arrivals, Hello), Refused>
where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let core = hello::exchange(&mut stream, me).await?;
    let (out, to_write) = mpsc::unbounded_channel();
    let (arrived, arrivals) = mpsc::channel(UNREAD);
    let waiting: Waiting = Arc::new(Mutex::new(Some(HashMap::new())));
    let client = Client { out, waiting: waiting.clone(), next: Default::default() };
    tokio::spawn(async move {
        let (from, to) = tokio::io::split(stream);
        tokio::select! {
            _ = read_frames(from, &waiting, arrived) => {}
            _ = write_requests(to, to_write) => {}
        }
        // Dropping the senders is what wakes every caller.
        lock(&waiting).take();
    });
    Ok((client, arrivals, core))
}

impl Client {
    /// Whether an answer can still come.
    pub fn is_open(&self) -> bool {
        lock(&self.waiting).is_some()
    }

    /// Call a method and wait for what it returned.
    ///
    /// Calls reach the core in the order they were first polled.
    pub async fn call(&self, method: &str, params: Value) -> Result<Value, WireError> {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let request = Request { id, method: method.to_string(), params };
        let frame = Frame::Control(serde_json::to_vec(&request).map_err(|e| {
            WireError::new(Code::BadParams, e.to_string())
        })?)
        .encode();
        // Here rather than at the far end, which could only say that it stepped over
        // something and not what.
        if frame.len() > frame::MAX {
            let why = format!("the request is {} bytes, and the most is {}", frame.len(), frame::MAX);
            return Err(WireError::new(Code::TooLarge, why));
        }
        // Nothing is waited for between the first poll and here, or the order is lost.
        let (tell, answer) = oneshot::channel();
        match lock(&self.waiting).as_mut() {
            Some(waiting) => waiting.insert(id, tell),
            None => return Err(closed()),
        };
        self.out.send(frame).map_err(|_| closed())?;
        answer.await.unwrap_or_else(|_| Err(closed()))
    }
}

async fn write_requests<W: AsyncWrite + Unpin>(mut to: W, mut frames: mpsc::UnboundedReceiver<Vec<u8>>) -> io::Result<()> {
    while let Some(frame) = frames.recv().await {
        to.write_all(&frame).await?;
        to.flush().await?;
    }
    to.shutdown().await
}

async fn read_frames<R: AsyncRead + Unpin>(mut from: R, waiting: &Waiting, arrived: mpsc::Sender<Arrival>) -> io::Result<()> {
    loop {
        let arrival = match frame::read(&mut from).await? {
            Read::End => return Ok(()),
            Read::Refused(why) => Arrival::Refused(why),
            Read::Frame(Frame::Output { session, offset, bytes }) => Arrival::Output { session, offset, bytes },
            Read::Frame(Frame::OutputEnd { session, offset }) => Arrival::OutputEnd { session, offset },
            Read::Frame(Frame::Control(body)) => {
                let (id, result) = match serde_json::from_slice(&body) {
                    Ok(Message::Ok { id, ok }) => (id, Ok(ok)),
                    Ok(Message::Error { id, error }) => (id, Err(error)),
                    Ok(Message::Event { event, data }) => {
                        let _ = arrived.send(Arrival::Event { event, data }).await;
                        continue;
                    }
                    Ok(Message::Refused { refused }) => {
                        let _ = arrived.send(Arrival::Refused(refused)).await;
                        continue;
                    }
                    Err(e) => {
                        let _ = arrived.send(Arrival::Refused(format!("the core sent something unreadable: {e}"))).await;
                        continue;
                    }
                };
                if let Some(tell) = lock(waiting).as_mut().and_then(|w| w.remove(&id)) {
                    let _ = tell.send(result);
                }
                continue;
            }
        };
        let _ = arrived.send(arrival).await;
    }
}
