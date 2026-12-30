//! A way in for a runtime whose hooks are commands and not messages: the hook is
//! `cowork_report gate`, which brings what it was asked here and waits for the answer
//! (ADR-0020). It knocks on a port of this machine with a word only it was given, and
//! an answer may take as long as a person does.
//!
//! The tools the deck gives an agent come in the same way, by `cowork_report tools`.
//!
//! Whoever is not answered is refused. The command says no when it cannot get in,
//! when this is closed, and when the daemon is gone.

use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

/// What a hook may bring. A patch comes whole.
const MOST: u64 = 16 * 1024 * 1024;
/// How long it may take to bring it, which it has at hand.
const BRINGING: Duration = Duration::from_secs(10);

type Waiting = Arc<Mutex<HashMap<String, TcpStream>>>;

pub struct Door {
    port: u16,
    word: String,
    listener: TcpListener,
    waiting: Waiting,
    closed: Arc<AtomicBool>,
}

impl Door {
    pub fn open() -> std::io::Result<Door> {
        let listener = TcpListener::bind(("127.0.0.1", 0))?;
        Ok(Door {
            port: listener.local_addr()?.port(),
            word: format!("{}{}", ulid::Ulid::generate(), ulid::Ulid::generate()),
            listener,
            waiting: Waiting::default(),
            closed: Arc::default(),
        })
    }

    /// The hook, as a line for a shell.
    pub fn command(&self, reporter: &str) -> String {
        format!("'{}' gate {} {}", reporter.replace('\'', r"'\''"), self.port, self.word)
    }

    /// A server of tools that brings what it is asked here, as a program and its
    /// arguments.
    pub fn tools(&self, reporter: &str) -> (String, Vec<String>) {
        (reporter.into(), vec!["tools".into(), self.port.to_string(), self.word.clone()])
    }

    /// Hand on whatever is asked as `{"door": <who asks>, "asked": …}`, until this is
    /// dropped.
    pub fn listen(&self, hear: impl Fn(Value) + Send + Sync + 'static) -> std::io::Result<()> {
        let (listener, hear) = (self.listener.try_clone()?, Arc::new(hear));
        let (word, waiting, closed) = (self.word.clone(), self.waiting.clone(), self.closed.clone());
        std::thread::spawn(move || {
            for (n, stream) in listener.incoming().enumerate() {
                if closed.load(Ordering::SeqCst) {
                    return;
                }
                let Ok(stream) = stream else {
                    std::thread::sleep(Duration::from_millis(50));
                    continue;
                };
                let (hear, word, waiting) = (hear.clone(), word.clone(), waiting.clone());
                // Several may be asked about at once.
                std::thread::spawn(move || {
                    let Some(asked) = brought(&stream, &word) else { return };
                    let id = format!("door {n}");
                    lock(&waiting).insert(id.clone(), stream);
                    hear(json!({ "door": id, "asked": asked }));
                });
            }
        });
        Ok(())
    }

    /// Whether this was `{"door": …, "answer": …}`, and so is for one who waits here
    /// and not for the process.
    pub fn take(&self, message: &Value) -> bool {
        let Some(id) = message["door"].as_str() else { return false };
        if let Some(mut stream) = lock(&self.waiting).remove(id) {
            // It may have been given up on, and then nobody reads this.
            let _ = stream.write_all(message["answer"].to_string().as_bytes());
        }
        true
    }
}

impl Drop for Door {
    fn drop(&mut self) {
        self.closed.store(true, Ordering::SeqCst);
        // Not answered, which is a no.
        lock(&self.waiting).clear();
        // It waits for somebody to come.
        let _ = TcpStream::connect(("127.0.0.1", self.port));
    }
}

fn lock(waiting: &Waiting) -> std::sync::MutexGuard<'_, HashMap<String, TcpStream>> {
    waiting.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The word on a line, and what is asked on the next.
fn brought(stream: &TcpStream, word: &str) -> Option<Value> {
    stream.set_read_timeout(Some(BRINGING)).ok()?;
    stream.set_write_timeout(Some(BRINGING)).ok()?;
    let mut lines = BufReader::new(stream.take(MOST)).lines();
    let (said, asked) = (lines.next()?.ok()?, lines.next()?.ok()?);
    (said == word).then(|| serde_json::from_str(&asked).ok())?
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    fn knock(door: &Door, word: &str, asked: &str) -> TcpStream {
        let mut s = TcpStream::connect(("127.0.0.1", door.port)).unwrap();
        s.write_all(format!("{word}\n{asked}\n").as_bytes()).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        s
    }

    fn said(mut s: TcpStream) -> String {
        let mut all = String::new();
        let _ = s.read_to_string(&mut all);
        all
    }

    #[test]
    fn each_who_knocks_gets_their_own_answer_and_a_stranger_none() {
        let door = Door::open().unwrap();
        let (tx, rx) = mpsc::channel();
        door.listen(move |v| tx.send(v).unwrap()).unwrap();
        assert_eq!(said(knock(&door, "wrong", r#"{"n":0}"#)), "");
        let one = knock(&door, &door.word, r#"{"n":1}"#);
        let first = rx.recv_timeout(Duration::from_secs(5)).unwrap();
        let two = knock(&door, &door.word, r#"{"n":2}"#);
        let second = rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!((&first["asked"]["n"], &second["asked"]["n"]), (&json!(1), &json!(2)));
        assert!(door.take(&json!({ "door": second["door"], "answer": { "two": true } })));
        assert!(door.take(&json!({ "door": first["door"], "answer": {} })));
        assert_eq!((said(one), said(two)), ("{}".into(), r#"{"two":true}"#.into()));
        assert!(!door.take(&json!({ "method": "turn/start" })), "that is for the process");
    }

    #[test]
    fn one_who_waits_when_it_closes_gets_nothing() {
        let door = Door::open().unwrap();
        let (tx, rx) = mpsc::channel();
        door.listen(move |v| tx.send(v).unwrap()).unwrap();
        let waits = knock(&door, &door.word, "{}");
        rx.recv_timeout(Duration::from_secs(5)).unwrap();
        drop(door);
        assert_eq!(said(waits), "");
    }
}
