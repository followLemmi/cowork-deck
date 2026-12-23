//! The browser over a Chromium that is a script: see `fake-chromium.sh`.

use super::*;
use futures_util::{SinkExt, StreamExt};
use std::os::unix::fs::PermissionsExt;
use tokio_websockets::{ClientBuilder, MaybeTlsStream, Message, WebSocketStream};

struct Here {
    all: Arc<Browsers>,
    dir: tempfile::TempDir,
}

fn here() -> Here {
    let dir = tempfile::tempdir().unwrap();
    Here { all: again(&dir, SCRIPT), dir }
}

/// Run from where it is: one that was just written may still be open for writing in a
/// child of another test.
const SCRIPT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/src/browser/fake-chromium.sh");

fn again(dir: &tempfile::TempDir, program: &str) -> Arc<Browsers> {
    Browsers::with(dir.path().join("browser"), |_| {}, Some(program.into()))
}

impl Here {
    fn log(&self) -> String {
        std::fs::read_to_string(self.dir.path().join("asked.log")).unwrap_or_default()
    }
    async fn logged(&self, what: &str) {
        for _ in 0..200 {
            if self.log().contains(what) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("never asked for {what}:\n{}", self.log());
    }
}

struct Client(WebSocketStream<MaybeTlsStream<tokio::net::TcpStream>>);

impl Client {
    async fn come(door: &Door) -> Client {
        let uri = format!("ws://127.0.0.1:{}/?key={}", door.port, door.key).parse().unwrap();
        Client(ClientBuilder::from_uri(uri).connect().await.unwrap().0)
    }
    async fn looking(door: &Door) -> Client {
        let mut c = Client::come(door).await;
        c.say(json!({ "t": "hello", "w": 1280, "h": 800, "video": true })).await;
        c
    }
    async fn say(&mut self, v: Value) {
        self.0.send(Message::text(v.to_string())).await.unwrap();
    }
    async fn next(&mut self) -> Option<Message> {
        match tokio::time::timeout(Duration::from_secs(20), self.0.next()).await.expect("something comes") {
            Some(Ok(m)) if !m.is_close() => Some(m),
            _ => None,
        }
    }
    /// The next of this kind, with every picture on the way acknowledged.
    async fn told(&mut self, kind: &str) -> Value {
        while let Some(m) = self.next().await {
            if let Some(text) = m.as_text() {
                let v: Value = serde_json::from_str(text).unwrap();
                if v["t"] == kind {
                    return v;
                }
            } else {
                let (head, _) = picture(&m);
                self.say(json!({ "t": "ack", "n": head["n"] })).await;
            }
        }
        panic!("it ended without saying {kind}");
    }
}

fn picture(m: &Message) -> (Value, Vec<u8>) {
    let all = m.as_payload();
    let head = 2 + usize::from(u16::from_be_bytes([all[0], all[1]]));
    (serde_json::from_slice(&all[2..head]).unwrap(), all[head..].to_vec())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_tab_is_seen_and_what_is_typed_reaches_it() {
    let here = here();
    let tab = here.all.add("shop", "localhost:3000").unwrap();
    assert_eq!(tab.url, "http://localhost:3000");
    assert!(!here.all.state("shop").unwrap().running, "nothing runs until somebody looks");
    let door = here.all.look("shop", &tab.id, 1.0).await.unwrap();
    let mut c = Client::looking(&door).await;
    let at = c.told("at").await;
    assert_eq!((&at["url"], &at["back"], &at["on"]), (&json!("http://localhost:3000/"), &json!(true), &json!(false)));
    let seen = loop {
        let m = c.next().await.unwrap();
        if m.is_binary() { break picture(&m) }
    };
    assert_eq!((&seen.0["key"], &seen.0["w"], seen.1.as_slice()), (&json!(true), &json!(1280), b"picture".as_slice()));
    c.say(json!({ "t": "key", "e": { "type": "keyDown", "key": "ы", "code": "KeyS", "text": "ы" } })).await;
    here.logged("\"text\":\"ы\"").await;
    c.say(json!({ "t": "go", "url": "chrome://settings" })).await;
    assert!(c.told("trouble").await["why"].as_str().unwrap().contains("chrome"));

    let state = here.all.state("shop").unwrap();
    assert!(state.running && state.program == Program::Ready);
    assert_eq!(state.tabs[0].title, "Shop");
    here.all.stop_all().await;
    assert_eq!(c.told("taken").await["t"], "taken");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_key_lets_one_in_once_and_the_last_to_look_is_the_one_who_sees() {
    let here = here();
    let tab = here.all.add("shop", "localhost:3000").unwrap();
    let door = here.all.look("shop", &tab.id, 1.0).await.unwrap();
    let mut stranger = Client::come(&Door { port: door.port, key: "guess".into() }).await;
    assert!(stranger.next().await.is_none());
    let mut first = Client::looking(&door).await;
    first.told("at").await;
    let mut twice = Client::come(&door).await;
    assert!(twice.next().await.is_none(), "a key is for once");
    let other = here.all.look("shop", &tab.id, 1.0).await.unwrap();
    let mut second = Client::looking(&other).await;
    first.told("taken").await;
    second.told("at").await;
    here.all.stop_all().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn tabs_outlive_the_client_and_the_browser_and_who_is_signed_in_stays_so() {
    let here = here();
    let (a, b) = (here.all.add("shop", "localhost:3000").unwrap(), here.all.add("shop", "acme.dev").unwrap());
    let door = here.all.look("shop", &a.id, 1.0).await.unwrap();
    let mut c = Client::looking(&door).await;
    c.told("at").await;
    // A page opens one, which stands beside it and is told of.
    c.say(json!({ "t": "go", "url": "http://localhost:3000/popup" })).await;
    let new = c.told("tab").await["id"].as_str().unwrap().to_string();
    let ids = |s: State| s.tabs.into_iter().map(|t| t.id).collect::<Vec<_>>();
    assert_eq!(ids(here.all.state("shop").unwrap()), [a.id.clone(), new.clone(), b.id.clone()]);
    drop(c);
    assert!(here.all.state("shop").unwrap().running, "it goes on when nobody looks");
    here.all.close("shop", &new).unwrap();
    here.logged("Target.closeTarget").await;

    here.all.stop("shop").await.unwrap();
    assert!(here.log().contains("Browser.close"));
    let left = here.all.state("shop").unwrap();
    assert!(!left.running);
    assert_eq!(ids(left), [a.id.clone(), b.id.clone()]);
    here.all.look("shop", &a.id, 1.0).await.unwrap();
    here.logged("Storage.setCookies").await;
    let log = here.log();
    let given = log.lines().find(|l| l.contains("Storage.setCookies")).unwrap();
    assert!(given.contains("signed") && !given.contains("kept") && !given.contains("expires"), "{given}");
    here.all.stop_all().await;

    let later = again(&here.dir, SCRIPT);
    assert_eq!(ids(later.state("shop").unwrap()), [a.id.clone(), b.id.clone()]);
    assert!(later.state("other").unwrap().tabs.is_empty());
    let profile = here.dir.path().join("browser/shop/profile");
    assert!(here.log().contains(&format!("profile {}", profile.display())));
    assert_eq!(std::fs::metadata(&profile).unwrap().permissions().mode() & 0o777, 0o700);
    later.forget("shop").await;
    assert!(!here.dir.path().join("browser/shop").exists());
}

#[tokio::test(flavor = "multi_thread")]
async fn one_that_cannot_start_says_why_and_a_project_is_no_path() {
    let dir = tempfile::tempdir().unwrap();
    let all = again(&dir, "/usr/bin/false");
    let tab = all.add("shop", "localhost:3000").unwrap();
    assert!(all.look("shop", &tab.id, 1.0).await.err().unwrap().contains("did not start"));
    assert!(all.look("shop", "gone", 1.0).await.err().unwrap().contains("closed"));
    for bad in ["", "..", "a/b", "../../x"] {
        assert!(all.state(bad).is_err(), "{bad}");
    }
}

#[test]
fn downloads_go_where_the_person_keeps_them() {
    let home = Path::new("/home/ann");
    let named = |l: &str| named_downloads(&format!("# x\nXDG_DESKTOP_DIR=\"$HOME/D\"\n{l}\n"), home);
    assert_eq!(named("XDG_DOWNLOAD_DIR=\"$HOME/Загрузки\""), Some(home.join("Загрузки")));
    assert_eq!(named("XDG_DOWNLOAD_DIR=\"/data/in\""), Some("/data/in".into()));
    assert_eq!([named("XDG_DOWNLOAD_DIR=\"$HOME/\""), named("")], [None, None]);
    let mut names = HashMap::new();
    let begun = download("Browser.downloadWillBegin", &json!({ "guid": "g", "suggestedFilename": "a.pdf" }), &mut names).unwrap();
    assert_eq!((&begun["name"], &begun["state"]), (&json!("a.pdf"), &json!("inProgress")));
    let done = download("Browser.downloadProgress", &json!({ "guid": "g", "receivedBytes": 5, "totalBytes": 5, "state": "completed" }), &mut names).unwrap();
    assert_eq!(done["state"], "completed");
    assert!(download("Browser.downloadProgress", &json!({ "guid": "g", "state": "completed" }), &mut names).is_none());
}

#[test]
fn a_download_never_writes_over_what_is_there() {
    let dir = tempfile::tempdir().unwrap();
    let (coming, kept) = (dir.path().join("coming"), dir.path().join("kept"));
    for d in [&coming, &kept] {
        std::fs::create_dir(d).unwrap();
    }
    std::fs::write(kept.join("a.tar.gz"), "mine").unwrap();
    let come = |name: &str| {
        std::fs::write(coming.join("g"), "new").unwrap();
        settled(json!({ "id": "g", "name": name, "state": "completed" }), &coming, &kept)
    };
    assert_eq!(come("a.tar.gz")["path"], json!(kept.join("a.tar (1).gz")));
    assert_eq!(come("a.tar.gz")["path"], json!(kept.join("a.tar (2).gz")));
    assert_eq!(come("../../.profile")["path"], json!(kept.join(".profile")));
    assert_eq!(std::fs::read_to_string(kept.join("a.tar.gz")).unwrap(), "mine");
    assert_eq!(std::fs::read_to_string(kept.join("a.tar (2).gz")).unwrap(), "new");
    // One that is not there leaves nothing in its name.
    let gone = settled(json!({ "id": "x", "name": "b", "state": "completed" }), &coming, &kept);
    assert_eq!((&gone["state"], gone["why"].is_string()), (&json!("failed"), true));
    assert!(!kept.join("b").exists());
}
