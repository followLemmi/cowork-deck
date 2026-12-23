//! Chromium's DevTools protocol over a pair of pipes.
//!
//! Pipes and not a port: whoever reaches a debugging port has every tab and cookie
//! behind it, and a port of `localhost` is open to every program of the machine and to
//! a page that guesses it. Chromium also ends by itself when its pipes close, so one
//! whose daemon died does not stay behind.

use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::sync::{mpsc, oneshot, watch};

/// How long an answer may take. A page that hangs answers nothing about itself.
const ANSWER: Duration = Duration::from_secs(20);

/// Something a tab said unasked: its name and what it carries.
pub type Said = (String, Value);
type Asked = oneshot::Sender<Result<Value, String>>;

pub struct Cdp {
    to: mpsc::UnboundedSender<Vec<u8>>,
    waiting: Mutex<HashMap<u64, Asked>>,
    /// Who hears what a session says. The browser's own is `""`.
    heard: Mutex<HashMap<String, mpsc::UnboundedSender<Said>>>,
    next: AtomicU64,
    over: watch::Sender<bool>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Cdp {
    /// Speak with whoever reads `to` and writes `from`, until either ends.
    pub fn over(mut to: impl AsyncWrite + Unpin + Send + 'static, from: impl AsyncRead + Unpin + Send + 'static) -> Arc<Cdp> {
        let (tx, mut out) = mpsc::unbounded_channel::<Vec<u8>>();
        let cdp = Arc::new(Cdp { to: tx, waiting: Mutex::default(), heard: Mutex::default(), next: AtomicU64::new(1), over: watch::Sender::new(false) });
        tokio::spawn(async move {
            while let Some(message) = out.recv().await {
                if to.write_all(&message).await.is_err() || to.flush().await.is_err() {
                    break;
                }
            }
        });
        // Weak, so that letting go of the browser is what closes its pipes.
        let weak = Arc::downgrade(&cdp);
        tokio::spawn(async move {
            let mut from = BufReader::with_capacity(1 << 16, from);
            let mut message = Vec::new();
            while matches!(from.read_until(0, &mut message).await, Ok(n) if n > 0) {
                let Some(cdp) = weak.upgrade() else { return };
                if message.last() == Some(&0) {
                    message.pop();
                }
                if let Ok(value) = serde_json::from_slice::<Value>(&message) {
                    cdp.take(value);
                }
                message.clear();
            }
            if let Some(cdp) = weak.upgrade() {
                cdp.over.send_replace(true);
                lock(&cdp.waiting).clear();
                lock(&cdp.heard).clear();
            }
        });
        cdp
    }

    fn take(&self, mut value: Value) {
        if let Some(id) = value["id"].as_u64() {
            let Some(asked) = lock(&self.waiting).remove(&id) else { return };
            let said = match value["error"]["message"].as_str() {
                Some(why) => Err(why.to_string()),
                None => Ok(value["result"].take()),
            };
            let _ = asked.send(said);
            return;
        }
        let Some(method) = value["method"].as_str().map(str::to_string) else { return };
        let session = value["sessionId"].as_str().unwrap_or_default().to_string();
        let mut heard = lock(&self.heard);
        if heard.get(&session).is_some_and(|to| to.send((method, value["params"].take())).is_err()) {
            heard.remove(&session);
        }
    }

    /// Hear what `session` says from now on, in place of whoever did.
    pub fn hear(&self, session: &str) -> mpsc::UnboundedReceiver<Said> {
        let (tx, rx) = mpsc::unbounded_channel();
        if !*self.over.borrow() {
            lock(&self.heard).insert(session.into(), tx);
        }
        rx
    }

    /// Ask, in the order of the calls, and return what gives the answer.
    pub fn ask(&self, session: &str, method: &str, params: Value) -> impl std::future::Future<Output = Result<Value, String>> + Send + 'static {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = oneshot::channel();
        lock(&self.waiting).insert(id, tx);
        let mut message = json!({ "id": id, "method": method, "params": params });
        if !session.is_empty() {
            message["sessionId"] = json!(session);
        }
        let mut bytes = message.to_string().into_bytes();
        bytes.push(0);
        // Where it is over, nobody is left to answer.
        if self.to.send(bytes).is_err() || *self.over.borrow() {
            lock(&self.waiting).remove(&id);
        }
        let method = method.to_string();
        async move {
            match tokio::time::timeout(ANSWER, rx).await {
                Ok(Ok(said)) => said.map_err(|why| format!("{method}: {why}")),
                Ok(Err(_)) => Err("The browser has ended.".into()),
                Err(_) => Err(format!("{method}: the page does not answer.")),
            }
        }
    }

    /// What an expression comes to in the page.
    pub async fn eval(&self, session: &str, expression: &str) -> Result<Value, String> {
        let params = json!({ "expression": expression, "returnByValue": true, "awaitPromise": true, "userGesture": true });
        let mut said = self.ask(session, "Runtime.evaluate", params).await?;
        if let Some(wrong) = said.get("exceptionDetails") {
            let why = wrong["exception"]["description"].as_str().or(wrong["text"].as_str()).unwrap_or("it failed");
            return Err(why.to_string());
        }
        Ok(said["result"]["value"].take())
    }

    pub fn is_over(&self) -> bool {
        *self.over.borrow()
    }

    pub async fn ended(&self) {
        let _ = self.over.subscribe().wait_for(|over| *over).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::AsyncReadExt;

    #[tokio::test]
    async fn answers_find_who_asked_and_what_is_said_finds_who_hears() {
        let (mine, theirs) = tokio::io::duplex(1 << 16);
        let (from, to) = tokio::io::split(mine);
        let cdp = Cdp::over(to, from);
        let (mut asked, mut say) = tokio::io::split(theirs);
        let mut tab = cdp.hear("tab");
        let (one, two) = (cdp.ask("", "One.do", json!({})), cdp.ask("tab", "Two.do", json!({ "x": 1 })));
        let mut read = Vec::new();
        while read.iter().filter(|b| **b == 0).count() < 2 {
            let mut some = [0; 256];
            let n = asked.read(&mut some).await.unwrap();
            read.extend(&some[..n]);
        }
        let sent: Vec<Value> = read.split(|b| *b == 0).filter(|m| !m.is_empty()).map(|m| serde_json::from_slice(m).unwrap()).collect();
        assert_eq!((&sent[0]["method"], &sent[0]["sessionId"], &sent[1]["sessionId"]), (&json!("One.do"), &Value::Null, &json!("tab")));
        // The second is answered first, and in between the tab says something.
        say.write_all(format!("{}\0{}\0{}\0", json!({ "id": sent[1]["id"], "error": { "message": "No." } }),
            json!({ "method": "Page.load", "params": { "at": 5 }, "sessionId": "tab" }), json!({ "id": sent[0]["id"], "result": { "ok": true } })).as_bytes()).await.unwrap();
        assert_eq!(two.await, Err("Two.do: No.".into()));
        assert_eq!(one.await, Ok(json!({ "ok": true })));
        assert_eq!(tab.recv().await, Some(("Page.load".into(), json!({ "at": 5 }))));

        let left = cdp.ask("", "Three.do", json!({}));
        drop((asked, say));
        assert_eq!(left.await, Err("The browser has ended.".into()));
        cdp.ended().await;
        assert_eq!(tab.recv().await, None);
        assert_eq!(cdp.ask("", "Four.do", json!({})).await, Err("The browser has ended.".into()));
    }
}
