//! One client looking at one tab: pictures out, what the person does in.
//!
//! It speaks over a WebSocket of its own, beside the daemon's connection and not in
//! it, so that video holds up nothing else (see `wire`). Text is JSON with its kind in
//! `t`; what is binary is a picture from here, headed by two bytes of length and that
//! much JSON, and a piece of a file from there.

use super::cdp::Said;
use super::flow::Flow;
use super::point::{self, Spot};
use super::{address, Aside, Looked, Run};
use base64::{prelude::BASE64_STANDARD, Engine};
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::AsyncWriteExt;
use tokio::net::TcpStream;
use tokio::sync::{mpsc, watch};
use tokio_websockets::{Message, WebSocketStream};

const ENCODER: &str = include_str!("encoder.html");
const INJECT: &str = include_str!("inject.js");
/// The address of the encoder's page, which is answered here and never looked for. It
/// has to be one that a page may capture from.
const PAGE: &str = "https://cowork-deck.invalid/";
/// The world the script on a page runs in, which the page cannot see.
const WORLD: &str = "deck";
/// A page sees the title its tab is captured by while that begins, and could capture the
/// next tab that has it. Permissions do not keep it from that, so it is left without the
/// means. There is no screen here to share anyway.
const BLIND: &str = "globalThis.MediaDevices && delete MediaDevices.prototype.getDisplayMedia";
/// As much as may be sent into a page's file field at once.
const FILES: u64 = 512 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq)]
struct Size { w: u32, h: u32 }

/// What the view is told by the work it has others do.
enum Inner {
    /// The tab is captured at its new size.
    Captured,
    Failed(String),
    Tell(Value),
}

struct Upload {
    dir: PathBuf,
    files: Vec<(PathBuf, u64)>,
    at: usize,
    open: Option<(tokio::fs::File, u64)>,
}

struct View {
    run: Arc<Run>,
    tab: String,
    target: String,
    /// What the tab and the encoder's page are spoken to by.
    page: String,
    encoder: Option<String>,
    out: mpsc::UnboundedSender<Message>,
    inner: mpsc::UnboundedSender<Inner>,
    flow: Flow,
    key: bool,
    size: watch::Sender<Size>,
    /// Where the mouse was pressed last, which is where a list opens.
    pressed: (f64, f64),
    /// Who opened a list, and what asked for a file: a session and what it calls it.
    list: Option<(String, i64)>,
    chooser: Option<(String, i64)>,
    upload: Option<Upload>,
}

/// Serve `looked` on `socket` until either has gone, or somebody else looks at it.
pub async fn serve(socket: WebSocketStream<TcpStream>, looked: Looked) {
    let Looked { run, tab, target, mut left, uploads } = looked;
    let (mut write, mut read) = socket.split();
    let (out, mut to_write) = mpsc::unbounded_channel::<Message>();
    let writing = tokio::spawn(async move {
        while let Some(message) = to_write.recv().await {
            if write.send(message).await.is_err() {
                break;
            }
        }
        let _ = write.close().await;
    });
    let tell = |v: Value| { let _ = out.send(Message::text(v.to_string())); };
    // What it can show and how large is said first.
    let hello = match tokio::time::timeout(Duration::from_secs(10), read.next()).await {
        Ok(Some(Ok(m))) => m.as_text().and_then(|t| serde_json::from_str::<Value>(t).ok()).filter(|v| v["t"] == "hello"),
        _ => None,
    };
    let Some(hello) = hello else { return };
    let (inner, mut done) = mpsc::unbounded_channel();
    let (size, _) = watch::channel(size_of(&hello));
    let mut aside = run.aside.subscribe();
    let mut frames = HashMap::new();
    let opened = View::open(&run, tab, target, hello["video"] == true, out.clone(), inner, size).await;
    let (mut view, mut said, mut made) = match opened {
        Ok(opened) => opened,
        Err(why) => {
            tell(json!({ "t": "over", "why": why }));
            drop(out);
            let _ = writing.await;
            return;
        }
    };
    let why = loop {
        tokio::select! {
            message = read.next() => match message {
                Some(Ok(m)) if m.is_text() => {
                    if let Some(v) = m.as_text().and_then(|t| serde_json::from_str::<Value>(t).ok()) {
                        view.person(v, &uploads).await;
                    }
                }
                Some(Ok(m)) if m.is_binary() => view.piece(m.as_payload()).await,
                Some(Ok(m)) if !m.is_close() => {}
                _ => break None,
            },
            Some((method, params)) = said.recv() => view.page_said(&view.page.clone(), &method, params, &mut frames),
            Some((session, (method, params))) = view_frames(&mut frames) => view.page_said(&session, &method, params, &mut frames),
            Some((method, params)) = made.recv() => view.encoded(&method, params),
            Some(what) = done.recv() => match what {
                Inner::Captured => { view.flow.restarted(); view.key = true; view.pump(); }
                Inner::Failed(why) => tell(json!({ "t": "trouble", "why": why })),
                Inner::Tell(v) => tell(v),
            },
            Ok(what) = aside.recv() => match what {
                Aside::Opened { by, tab } if by == view.tab => tell(json!({ "t": "tab", "id": tab })),
                Aside::Opened { .. } | Aside::Titled { .. } => {}
                Aside::Download(v) => tell(v),
            },
            _ = &mut left => break Some(json!({ "t": "taken" })),
            // One that was closed ends right after it has let go of who looks, and both may
            // be there at once.
            _ = run.cdp.ended() => break Some(match left.try_recv() {
                Err(tokio::sync::oneshot::error::TryRecvError::Empty) => json!({ "t": "over", "why": "The browser has ended." }),
                _ => json!({ "t": "taken" }),
            }),
        }
    };
    if let Some(why) = why {
        tell(why);
    }
    view.close();
    drop((view, out));
    let _ = tokio::time::timeout(Duration::from_secs(2), writing).await;
}

/// The next thing any frame of another site says.
async fn view_frames(frames: &mut HashMap<String, mpsc::UnboundedReceiver<Said>>) -> Option<(String, Said)> {
    if frames.is_empty() {
        return std::future::pending().await;
    }
    std::future::poll_fn(|cx| {
        let mut gone = None;
        for (session, said) in frames.iter_mut() {
            match said.poll_recv(cx) {
                std::task::Poll::Ready(Some(what)) => return std::task::Poll::Ready(Some((session.clone(), what))),
                std::task::Poll::Ready(None) => gone = Some(session.clone()),
                std::task::Poll::Pending => {}
            }
        }
        if let Some(gone) = gone {
            frames.remove(&gone);
            cx.waker().wake_by_ref();
        }
        std::task::Poll::Pending
    }).await
}

/// Even, since the encoder takes no other, and no larger than a screen is.
fn size_of(v: &Value) -> Size {
    let side = |k: &str, least: u32| (v[k].as_f64().unwrap_or(0.0) as u32).clamp(least, 3840) & !1;
    Size { w: side("w", 320), h: side("h", 200) }
}

impl View {
    #[allow(clippy::type_complexity)]
    async fn open(run: &Arc<Run>, tab: String, target: String, video: bool, out: mpsc::UnboundedSender<Message>, inner: mpsc::UnboundedSender<Inner>, size: watch::Sender<Size>)
        -> Result<(View, mpsc::UnboundedReceiver<Said>, mpsc::UnboundedReceiver<Said>), String> {
        let cdp = &run.cdp;
        let page = session(&cdp.ask("", "Target.attachToTarget", json!({ "targetId": target, "flatten": true })).await?)?;
        let said = cdp.hear(&page);
        cdp.ask("", "Target.activateTarget", json!({ "targetId": target })).await?;
        prepare(cdp, &page).await?;
        cdp.ask(&page, "Emulation.setFocusEmulationEnabled", json!({ "enabled": true })).await?;
        let (encoder, made) = if video { let (e, m) = encoder(run).await?; (Some(e), m) } else { (None, mpsc::unbounded_channel().1) };
        let view = View {
            run: run.clone(), tab, target, page, encoder, out, inner, flow: Flow::default(), key: true, size,
            pressed: (0.0, 0.0), list: None, chooser: None, upload: None,
        };
        view.follow_size();
        view.where_it_is();
        Ok((view, said, made))
    }

    fn tell(&self, v: Value) {
        let _ = self.out.send(Message::text(v.to_string()));
    }

    /// Asked in order, and whatever comes of it is seen in the picture.
    fn does(&self, method: &str, params: Value) {
        drop(self.run.cdp.ask(&self.page, method, params));
    }

    /// Capture the tab at the size the client has, now and whenever that changes.
    fn follow_size(&self) {
        let mut size = self.size.subscribe();
        let (run, page, target, encoder, inner) = (self.run.clone(), self.page.clone(), self.target.clone(), self.encoder.clone(), self.inner.clone());
        tokio::spawn(async move {
            loop {
                let to = *size.borrow_and_update();
                let came = match &encoder {
                    Some(encoder) => capture(&run, &page, &target, encoder, to).await,
                    None => shots(&run, &page, to).await,
                };
                let _ = inner.send(match came { Ok(()) => Inner::Captured, Err(why) => Inner::Failed(why) });
                // Over with the view, which holds the other end.
                if size.changed().await.is_err() {
                    return;
                }
            }
        });
    }

    fn pump(&mut self) {
        let Some(encoder) = &self.encoder else { return };
        while let Some(bits) = self.flow.grant() {
            drop(self.run.cdp.ask(encoder, "Runtime.evaluate", json!({ "expression": format!("grant({bits},{})", self.key) })));
            self.key = false;
        }
    }

    fn encoded(&mut self, method: &str, params: Value) {
        if method != "Runtime.bindingCalled" {
            return;
        }
        let Some(v) = params["payload"].as_str().and_then(|p| serde_json::from_str::<Value>(p).ok()) else { return };
        self.flow.made();
        match v["data"].as_str().and_then(|d| BASE64_STANDARD.decode(d).ok()) {
            Some(picture) => self.ship(json!({ "key": v["key"], "w": v["w"], "h": v["h"] }), &picture),
            None => self.key = true,
        }
        self.pump();
    }

    fn ship(&mut self, mut head: Value, picture: &[u8]) {
        let n = self.flow.next();
        head["n"] = json!(n);
        let head = head.to_string();
        let mut all = Vec::with_capacity(2 + head.len() + picture.len());
        all.extend_from_slice(&(head.len() as u16).to_be_bytes());
        all.extend_from_slice(head.as_bytes());
        all.extend_from_slice(picture);
        self.flow.sent(n, all.len(), Instant::now());
        let _ = self.out.send(Message::binary(all));
    }

    /// Something the tab said, or a frame in it that is of another site and so apart.
    fn page_said(&mut self, session: &str, method: &str, p: Value, frames: &mut HashMap<String, mpsc::UnboundedReceiver<Said>>) {
        let top = session == self.page;
        match method {
            "Page.screencastFrame" => {
                // One at a time: the next is made once this one is seen.
                if let Some(picture) = p["data"].as_str().and_then(|d| BASE64_STANDARD.decode(d).ok()) {
                    self.ship(json!({ "key": true, "jpeg": true, "ack": p["sessionId"] }), &picture);
                }
            }
            "Page.frameNavigated" if top && p["frame"]["parentId"].is_null() => self.where_it_is(),
            "Page.navigatedWithinDocument" | "Page.frameStoppedLoading" if top => self.where_it_is(),
            "Page.frameStartedLoading" if top && p["frameId"] == self.target.as_str() => self.tell(json!({ "t": "loading" })),
            "Page.javascriptDialogOpening" => self.tell(json!({ "t": "dialog", "kind": p["type"], "message": p["message"], "text": p["defaultPrompt"] })),
            "Page.javascriptDialogClosed" => self.tell(json!({ "t": "dialogOver" })),
            "Page.fileChooserOpened" => {
                self.chooser = p["backendNodeId"].as_i64().map(|n| (session.to_string(), n));
                self.tell(json!({ "t": "file", "several": p["mode"] == "selectMultiple" }));
            }
            "Inspector.targetCrashed" if top => self.tell(json!({ "t": "crashed" })),
            "Target.attachedToTarget" => {
                let Some(frame) = p["sessionId"].as_str().map(str::to_string) else { return };
                frames.insert(frame.clone(), self.run.cdp.hear(&frame));
                let run = self.run.clone();
                tokio::spawn(async move { let _ = prepare(&run.cdp, &frame).await; });
            }
            "Target.detachedFromTarget" => { frames.remove(p["sessionId"].as_str().unwrap_or_default()); }
            "Runtime.bindingCalled" if p["name"] == "deckPage" => {
                let Some(mut v) = p["payload"].as_str().and_then(|p| serde_json::from_str::<Value>(p).ok()) else { return };
                if v["t"] == "title" {
                    if let (true, Some(title)) = (top, v["is"].as_str()) {
                        let _ = self.run.aside.send(Aside::Titled { tab: self.tab.clone(), title: title.into() });
                    }
                    return;
                }
                if v["t"] == "select" {
                    self.list = p["executionContextId"].as_i64().map(|c| (session.to_string(), c));
                    v["x"] = json!(self.pressed.0 + v["dx"].as_f64().unwrap_or(0.0));
                    v["y"] = json!(self.pressed.1 + v["dy"].as_f64().unwrap_or(0.0));
                }
                self.tell(v);
            }
            _ => {}
        }
    }

    /// Say where the tab is, and whether there is a way back and on.
    fn where_it_is(&self) {
        let (asked, inner) = (self.run.cdp.ask(&self.page, "Page.getNavigationHistory", json!({})), self.inner.clone());
        let (run, tab) = (self.run.clone(), self.tab.clone());
        tokio::spawn(async move {
            let Ok(h) = asked.await else { return };
            let (at, all) = (h["currentIndex"].as_u64().unwrap_or(0) as usize, h["entries"].as_array().cloned().unwrap_or_default());
            let Some(here) = all.get(at) else { return };
            if let Some(title) = here["title"].as_str().filter(|t| !t.is_empty()) {
                let _ = run.aside.send(Aside::Titled { tab, title: title.into() });
            }
            let _ = inner.send(Inner::Tell(json!({ "t": "at", "url": here["url"], "title": here["title"], "back": at > 0, "on": at + 1 < all.len() })));
        });
    }

    /// What the person did.
    async fn person(&mut self, m: Value, uploads: &std::path::Path) {
        match m["t"].as_str().unwrap_or_default() {
            "ack" => {
                self.flow.arrived(m["n"].as_u64().unwrap_or(0), Instant::now());
                if let Some(ack) = m["ack"].as_i64() {
                    self.does("Page.screencastFrameAck", json!({ "sessionId": ack }));
                }
                self.pump();
            }
            "lost" => if let Some(encoder) = &self.encoder {
                drop(self.run.cdp.ask(encoder, "Runtime.evaluate", json!({ "expression": "refresh()" })));
            },
            "key" => self.does("Input.dispatchKeyEvent", m["e"].clone()),
            "text" => self.does("Input.insertText", json!({ "text": m["text"] })),
            "mouse" => {
                if m["e"]["type"] == "mousePressed" {
                    self.pressed = (m["e"]["x"].as_f64().unwrap_or(0.0), m["e"]["y"].as_f64().unwrap_or(0.0));
                }
                self.does("Input.dispatchMouseEvent", m["e"].clone());
            }
            "go" => match address::read(m["url"].as_str().unwrap_or_default()) {
                Ok(url) => self.does("Page.navigate", json!({ "url": url })),
                Err(why) => self.tell(json!({ "t": "trouble", "why": why })),
            },
            "back" => self.step(-1),
            "on" => self.step(1),
            "reload" => self.does("Page.reload", json!({ "ignoreCache": m["hard"] == true })),
            "stop" => self.does("Page.stopLoading", json!({})),
            "point" => {
                let (run, page, target, inner) = (self.run.clone(), self.page.clone(), self.target.clone(), self.inner.clone());
                let (spot, take) = (Spot::of(&m), m["take"] == true);
                // A page that stopped for a question answers once that is over.
                tokio::spawn(async move {
                    let said = if take { point::take(&run, &page, &target, spot).await } else { point::at(&run, &page, &target, spot).await };
                    let _ = match said {
                        Ok(said) => inner.send(Inner::Tell(said)),
                        Err(why) if take => inner.send(Inner::Tell(json!({ "t": "trouble", "why": why }))),
                        Err(_) => Ok(()),
                    };
                });
            }
            "size" => { self.size.send_if_modified(|was| std::mem::replace(was, size_of(&m)) != *was); }
            "dialog" => self.does("Page.handleJavaScriptDialog", json!({ "accept": m["accept"] == true, "promptText": m["text"].as_str().unwrap_or_default() })),
            "pick" => if let Some((session, context)) = self.list.take() {
                let i = m["i"].as_i64().unwrap_or(-1);
                drop(self.run.cdp.ask(&session, "Runtime.evaluate", json!({ "expression": format!("deckPick({i})"), "contextId": context, "userGesture": true })));
            },
            "files" => {
                let files = m["files"].as_array().into_iter().flatten().filter_map(|f| Some((name_of(f["name"].as_str()?), f["size"].as_u64()?)));
                let dir = uploads.join(ulid::Ulid::generate().to_string());
                let files: Vec<_> = files.enumerate().map(|(i, (name, size))| (dir.join(i.to_string()).join(name), size)).collect();
                self.upload = None;
                if files.is_empty() {
                    self.chooser = None;
                } else if files.iter().map(|f| f.1).sum::<u64>() > FILES {
                    self.tell(json!({ "t": "trouble", "why": "That is more than 512 MB at once." }));
                } else {
                    self.upload = Some(Upload { dir, files, at: 0, open: None });
                    self.piece(&[]).await;
                }
            }
            _ => {}
        }
    }

    fn step(&self, by: i64) {
        let (run, page) = (self.run.clone(), self.page.clone());
        let asked = run.cdp.ask(&page, "Page.getNavigationHistory", json!({}));
        tokio::spawn(async move {
            let Ok(h) = asked.await else { return };
            let to = usize::try_from(h["currentIndex"].as_i64().unwrap_or(0) + by).ok().and_then(|i| h["entries"].get(i)).map(|e| e["id"].clone());
            if let Some(id) = to {
                let _ = run.cdp.ask(&page, "Page.navigateToHistoryEntry", json!({ "entryId": id })).await;
            }
        });
    }

    /// The next bytes of the files that are being sent into the page.
    async fn piece(&mut self, bytes: &[u8]) {
        let Some(upload) = self.upload.as_mut() else { return };
        match upload.take(bytes).await {
            Ok(false) => {}
            Ok(true) => {
                let files: Vec<_> = self.upload.take().map(|u| u.files.iter().map(|f| f.0.clone()).collect()).unwrap_or_default();
                if let Some((session, node)) = self.chooser.take() {
                    drop(self.run.cdp.ask(&session, "DOM.setFileInputFiles", json!({ "files": files, "backendNodeId": node })));
                }
            }
            Err(why) => {
                self.upload = None;
                self.tell(json!({ "t": "trouble", "why": format!("The file could not be kept ({why}).") }));
            }
        }
    }

    fn close(&self) {
        if let Some(page) = &self.encoder {
            drop(self.run.cdp.ask(page, "Page.close", json!({})));
        } else {
            self.does("Page.stopScreencast", json!({}));
        }
        drop(self.run.cdp.ask("", "Target.detachFromTarget", json!({ "sessionId": self.page })));
    }
}

/// The last part of a name, as a page may be shown it.
pub(super) fn name_of(name: &str) -> String {
    let last = name.rsplit(['/', '\\']).next().unwrap_or_default().replace('\0', "");
    if last.is_empty() || last == "." || last == ".." { "file".into() } else { last }
}

impl Upload {
    /// Whether that was the last of them.
    async fn take(&mut self, mut bytes: &[u8]) -> std::io::Result<bool> {
        loop {
            if self.open.is_none() {
                let Some((path, size)) = self.files.get(self.at) else { return Ok(true) };
                if let Some(dir) = path.parent() {
                    tokio::fs::DirBuilder::new().recursive(true).mode(0o700).create(dir).await?;
                }
                self.open = Some((tokio::fs::File::create(path).await?, *size));
            }
            let (file, left) = self.open.as_mut().expect("it was just opened");
            let n = (*left).min(bytes.len() as u64) as usize;
            file.write_all(&bytes[..n]).await?;
            *left -= n as u64;
            bytes = &bytes[n..];
            if *left > 0 {
                return Ok(false);
            }
            file.flush().await?;
            self.open = None;
            self.at += 1;
        }
    }
}

impl Drop for Upload {
    fn drop(&mut self) {
        // Those that came whole are the page's by now, and go with the browser.
        if self.at < self.files.len() {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }
}

fn session(said: &Value) -> Result<String, String> {
    said["sessionId"].as_str().map(str::to_string).ok_or_else(|| "The browser did not let the tab be looked at.".into())
}

/// Have a tab, or a frame of another site in one, say what its picture does not.
async fn prepare(cdp: &super::cdp::Cdp, session: &str) -> Result<(), String> {
    let all = [
        ("Page.enable", json!({})), ("Runtime.enable", json!({})), ("DOM.enable", json!({})), ("Inspector.enable", json!({})),
        ("Page.setInterceptFileChooserDialog", json!({ "enabled": true })),
        ("Runtime.addBinding", json!({ "name": "deckPage", "executionContextName": WORLD })),
        ("Page.addScriptToEvaluateOnNewDocument", json!({ "source": BLIND, "runImmediately": true })),
        ("Page.addScriptToEvaluateOnNewDocument", json!({ "source": INJECT, "worldName": WORLD, "runImmediately": true })),
        ("Target.setAutoAttach", json!({ "autoAttach": true, "waitForDebuggerOnStart": false, "flatten": true, "filter": [{ "type": "iframe" }, { "exclude": true }] })),
    ].map(|(method, params)| cdp.ask(session, method, params));
    for asked in all {
        asked.await?;
    }
    Ok(())
}

/// A page of the deck's own that turns the tab into video.
async fn encoder(run: &Run) -> Result<(String, mpsc::UnboundedReceiver<Said>), String> {
    let cdp = &run.cdp;
    let made = cdp.ask("", "Target.createTarget", json!({ "url": "about:blank", "newWindow": true })).await?;
    let page = session(&cdp.ask("", "Target.attachToTarget", json!({ "targetId": made["targetId"], "flatten": true })).await?)?;
    let mut said = cdp.hear(&page);
    cdp.ask(&page, "Page.enable", json!({})).await?;
    cdp.ask(&page, "Runtime.enable", json!({})).await?;
    cdp.ask(&page, "Runtime.addBinding", json!({ "name": "deckEncoder" })).await?;
    cdp.ask(&page, "Fetch.enable", json!({ "patterns": [{ "urlPattern": "*" }] })).await?;
    let going = cdp.ask(&page, "Page.navigate", json!({ "url": PAGE }));
    let answered = async {
        while let Some((method, p)) = said.recv().await {
            match method.as_str() {
                "Fetch.requestPaused" if p["request"]["url"] == PAGE => drop(cdp.ask(&page, "Fetch.fulfillRequest", json!({
                    "requestId": p["requestId"], "responseCode": 200, "body": BASE64_STANDARD.encode(ENCODER),
                    "responseHeaders": [{ "name": "content-type", "value": "text/html; charset=utf-8" }],
                }))),
                // Its icon, which it has none of.
                "Fetch.requestPaused" => drop(cdp.ask(&page, "Fetch.failRequest", json!({ "requestId": p["requestId"], "errorReason": "Aborted" }))),
                "Page.loadEventFired" => return Ok(()),
                _ => {}
            }
        }
        Err("The browser has ended.".to_string())
    };
    tokio::time::timeout(Duration::from_secs(20), answered).await.map_err(|_| "The page that makes the picture did not open.".to_string())??;
    going.await?;
    Ok((page, said))
}

/// Give the tab's window the size and capture it.
///
/// What is captured is the window, so that takes the size. The tab is told apart from
/// the others by its title, which Chromium was started with and is there only until the
/// capture has begun.
async fn capture(run: &Run, page: &str, target: &str, encoder: &str, to: Size) -> Result<(), String> {
    let cdp = &run.cdp;
    // Two under one title at once would be taken for each other.
    let _alone = run.capturing.lock().await;
    let window = cdp.ask("", "Browser.getWindowForTarget", json!({ "targetId": target })).await?;
    let (id, bounds) = (window["windowId"].clone(), &window["bounds"]);
    let inside = |v: Value| (v[0].as_i64().unwrap_or(0), v[1].as_i64().unwrap_or(0));
    let (iw, ih) = inside(cdp.eval(page, "[innerWidth, innerHeight]").await?);
    let (side, over) = (bounds["width"].as_i64().unwrap_or(iw) - iw, bounds["height"].as_i64().unwrap_or(ih) - ih);
    let give = |height: i64| cdp.ask("", "Browser.setWindowBounds", json!({ "windowId": id, "bounds": { "width": i64::from(to.w) + side, "height": height } }));
    let height = i64::from(to.h) + over;
    give(height).await?;
    tokio::time::sleep(Duration::from_millis(80)).await;
    let name = json!(run.capture);
    let began = async {
        let title = cdp.eval(page, &format!("(() => {{ const t = document.title; document.title = {name}; return t; }})()")).await?;
        tokio::time::sleep(Duration::from_millis(60)).await;
        let (w, h) = ((f64::from(to.w) * run.density).round(), (f64::from(to.h) * run.density).round());
        let began = cdp.eval(encoder, &format!("start({w}, {h})")).await;
        cdp.eval(page, &format!("document.title === {name} && (document.title = {title})")).await?;
        began
    };
    if let Err(why) = began.await {
        return Err(format!("The tab cannot be shown: {}", why.lines().next().unwrap_or_default()));
    }
    // Being captured puts a bar in the window that says so, which takes from the page.
    tokio::time::sleep(Duration::from_millis(250)).await;
    let (_, ih) = inside(cdp.eval(page, "[innerWidth, innerHeight]").await?);
    let lost = i64::from(to.h) - ih;
    if lost > 0 {
        give(height + lost).await?;
    }
    Ok(())
}

/// Pictures one by one, for a client whose engine decodes no video.
async fn shots(run: &Run, page: &str, to: Size) -> Result<(), String> {
    let cdp = &run.cdp;
    let _ = cdp.ask(page, "Page.stopScreencast", json!({})).await;
    cdp.ask(page, "Emulation.setDeviceMetricsOverride", json!({ "width": to.w, "height": to.h, "deviceScaleFactor": run.density, "mobile": false })).await?;
    let px = |n: u32| (f64::from(n) * run.density).round();
    cdp.ask(page, "Page.startScreencast", json!({ "format": "jpeg", "quality": 70, "maxWidth": px(to.w), "maxHeight": px(to.h) })).await.map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_size_is_one_the_encoder_takes() {
        assert_eq!(size_of(&json!({ "w": 1281.5, "h": 801 })), Size { w: 1280, h: 800 });
        assert_eq!(size_of(&json!({ "w": 3, "h": 99999 })), Size { w: 320, h: 3840 });
        assert_eq!(size_of(&json!({})), Size { w: 320, h: 200 });
    }

    #[tokio::test]
    async fn files_come_in_pieces_and_a_name_cannot_leave_its_place() {
        assert_eq!([name_of("../../a.txt"), name_of("C:\\x\\b.png"), name_of(".."), name_of("отчёт.pdf")], ["a.txt", "b.png", "file", "отчёт.pdf"]);
        let dir = tempfile::tempdir().unwrap();
        let at = dir.path().join("one");
        let files = vec![(at.join("0/a"), 3), (at.join("1/empty"), 0), (at.join("2/b"), 4)];
        let mut up = Upload { dir: at.clone(), files: files.clone(), at: 0, open: None };
        assert!(!up.take(b"").await.unwrap());
        assert!(!up.take(b"abc1").await.unwrap());
        assert!(up.take(b"234").await.unwrap());
        drop(up);
        let read = |i: usize| std::fs::read_to_string(&files[i].0).unwrap();
        assert_eq!([read(0), read(1), read(2)], ["abc", "", "1234"]);
        // One that stopped half-way leaves nothing.
        let two = dir.path().join("two");
        let mut up = Upload { dir: two.clone(), files: vec![(two.join("0/a"), 9)], at: 0, open: None };
        up.take(b"abc").await.unwrap();
        drop(up);
        assert!(!two.exists());
    }
}
