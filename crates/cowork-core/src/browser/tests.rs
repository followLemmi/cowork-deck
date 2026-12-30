//! The browser over a Chromium that is a script: see `fake-chromium.sh`.

use super::*;
use base64::{prelude::BASE64_STANDARD, Engine};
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
    assert_eq!(state.tabs[0].tab.title, "Shop");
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
    let ids = |s: State| s.tabs.into_iter().map(|t| t.tab.id).collect::<Vec<_>>();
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

#[tokio::test]
async fn an_agent_is_let_in_a_site_and_a_tab_at_a_time_and_put_out_with_one_press() {
    let dir = tempfile::tempdir().unwrap();
    let all = Browsers::with(dir.path().join("browser"), |_| {}, Some("/usr/bin/false".into()));
    let may = |tool: &str, input: Value| all.may("s", "w", true, tool, &input);
    let open = |url: &str| json!({ "url": url });
    assert!(matches!(all.may("s", "w", false, "browser_open", &open("localhost:3000")), May::No(why) if why.contains("are not to use")));
    assert_eq!(may("browser_open", open("localhost:3000")), May::Yes);
    assert!(matches!(may("browser_read", json!({})), May::No(why) if why.contains("no tab yet")));

    let shop = open("https://shop.example.com/cart");
    assert!(matches!(may("browser_open", shop.clone()), May::Ask { why, url } if why.contains("shop.example.com") && url == "https://shop.example.com/cart"));
    all.allow("s", "w", "browser_open", &shop);
    assert_eq!(may("browser_open", open("https://shop.example.com/other")), May::Yes);
    assert!(matches!(may("browser_open", open("https://example.com/")), May::Ask { .. }), "another host is another site");
    assert!(matches!(all.may("other", "w", true, "browser_open", &shop), May::Ask { .. }), "and another conversation");

    // One the person opened, though what it is at is free.
    let theirs = all.add("w", "localhost:4000").unwrap().id;
    let read = json!({ "tab": theirs[theirs.len() - 6..] });
    assert!(matches!(may("browser_read", read.clone()), May::Ask { why, .. } if why.contains("not used this tab")));
    all.allow("s", "w", "browser_read", &read);
    assert_eq!(may("browser_read", read.clone()), May::Yes);
    assert!(matches!(may("browser_read", json!({ "tab": "nothing" })), May::No(_)));

    // It fails, there being no browser, and is at the tab all the same.
    let (a, r) = (all.clone(), read.clone());
    assert!(tokio::task::spawn_blocking(move || a.does("s", "w", true, "browser_read", &r)).await.unwrap().is_err());
    assert_eq!(all.state("w").unwrap().tabs[0].agent.as_deref(), Some("s"));
    all.stop_agent("w", &theirs);
    assert_eq!(all.state("w").unwrap().tabs[0].agent, None);
    assert!(matches!(may("browser_read", json!({})), May::No(why) if why.starts_with("The person stopped you")));
    assert!(matches!(may("browser_open", open("localhost:3000")), May::Ask { why, .. } if why.starts_with("You stopped it")));
    all.allow("s", "w", "browser_open", &open("localhost:3000"));
    assert_eq!(may("browser_open", open("localhost:3000")), May::Yes);
    assert!(matches!(may("browser_open", shop.clone()), May::Ask { .. }), "what it was allowed before went with it");
}

const PAGE: &str = r#"<!doctype html><title>Shop</title><h1>Pay by card</h1><p>Total: <b>12</b> euro</p>
<label>Name <input id=n></label><input type=password placeholder=Secret value=hunter2><select aria-label=Country><option>Latvia<option>Estonia</select>
<button id=b onclick="o.textContent='Thanks, '+n.value+' from '+document.querySelector('select').value">Pay</button> <button onclick="o.textContent=confirm('Sure?')">Ask</button>
<a href="/away">Away</a> <a href="/two" target=_blank>More</a><div style="display:none">hidden words</div><p id=o></p>
<div style="position:relative"><button>Under</button><div id=c style="position:absolute;inset:0">cover</div></div>
<script>console.error('it went wrong', 7); setTimeout(() => { throw new Error('late') }, 50)</script>"#;

/// A site of one page, on a port of its own.
async fn serve(page: &'static str) -> u16 {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = server.local_addr().unwrap().port();
    tokio::spawn(async move {
        while let Ok((mut s, _)) = server.accept().await {
            tokio::spawn(async move {
                let mut b = vec![0; 4096];
                let n = s.read(&mut b).await.unwrap_or(0);
                let asked = String::from_utf8_lossy(&b[..n]).to_string();
                let to = if asked.starts_with("GET /away") { format!("HTTP/1.1 302 x\r\nLocation: http://[::ffff:127.0.0.1]:{port}/\r\nContent-Length: 0\r\n\r\n") }
                    else { format!("HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{page}", page.len()) };
                let _ = s.write_all(to.as_bytes()).await;
            });
        }
    });
    port
}

/// Against a Chrome that is installed: `cargo test -p cowork-core --lib -- --ignored a_real_page`.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a Chrome"]
async fn a_real_page_is_read_and_used_by_an_agent() {
    let port = serve(PAGE).await;
    let dir = tempfile::tempdir().unwrap();
    let all = Browsers::open(dir.path().join("browser"), |_| {});
    let does = |tool: &'static str, input: Value| {
        let all = all.clone();
        async move { tokio::task::spawn_blocking(move || all.does("s", "w", true, tool, &input).map(|d| (d.text, d.picture))).await.unwrap() }
    };
    let act = |input: Value| does("browser_act", input);
    let (page, _) = does("browser_open", json!({ "url": format!("localhost:{port}") })).await.unwrap();
    for has in ["“Shop”", "# Pay by card", "Total: 12 euro", "textbox \"Name\"", "= \"•••\"", "list \"Country\" = \"Latvia\"", "button \"Pay\"", "→ /away", "! it went wrong 7", "! Error: late"] {
        assert!(page.contains(has), "{has}");
    }
    assert!(!page.contains("hunter2") && !page.contains("hidden words"));
    let number = |what: &str| page.split('[').find(|p| p.contains(what)).and_then(|p| p.split(']').next()?.parse::<u64>().ok()).unwrap();
    act(json!({ "do": "type", "element": number("\"Name\""), "text": "Аня" })).await.unwrap();
    act(json!({ "do": "choose", "element": number("\"Country\""), "text": "Estonia" })).await.unwrap();
    let (new, _) = act(json!({ "do": "click", "element": number("\"Pay\"") })).await.unwrap();
    assert!(new.contains("New on the page:\nThanks, Аня from Estonia") || new.contains("\nThanks, Аня from Estonia\n"), "{new}");
    // An error is told once, and again when the page is read.
    assert!(!new.contains("it went wrong"), "{new}");
    assert!(does("browser_read", json!({})).await.unwrap().0.contains("! it went wrong 7"));
    assert!(act(json!({ "do": "click", "element": number("\"Under\"") })).await.unwrap_err().contains("Something is over it: div#c \"cover\""));
    assert!(act(json!({ "do": "click", "element": 999 })).await.unwrap_err().contains("not on the page any more"));

    let (asks, _) = act(json!({ "do": "click", "element": number("\"Ask\"") })).await.unwrap();
    assert!(asks.contains("“Sure?”"), "{asks}");
    let (still, _) = does("browser_read", json!({})).await.unwrap();
    assert!(still.contains("“Sure?”"), "{still}");
    assert!(act(json!({ "do": "answer", "accept": true })).await.unwrap().0.contains("true"));

    let (_, picture) = does("browser_screenshot", json!({})).await.unwrap();
    assert!(picture.unwrap().starts_with("/9j/"));
    let (more, _) = act(json!({ "do": "click", "element": number("\"More\"") })).await.unwrap();
    assert!(more.contains("opened another tab"), "{more}");
    // It goes where it was not let, and nothing of that is told but where.
    let gone = does("browser_open", json!({ "url": format!("localhost:{port}/away") })).await;
    let why = gone.unwrap_err();
    assert!(why.contains("which you were not let see yet") && !why.contains("Pay"), "{why}");
    assert!(matches!(all.may("s", "w", true, "browser_read", &json!({})), May::Ask { .. }));
    all.stop_all().await;
}

const PARTS: &str = r#"<!doctype html><title>Cart</title><style>body{margin:0}main{padding:40px}button{width:120px;height:40px}</style>
<main><form data-testid=pay><button class="btn wide">One</button><button class="btn wide" id=b>Pay   now</button><input type=password value=hunter2></form></main>
<script>const Pay = function PayButton(){}, Cart = function Cart(){};
b.removeAttribute("id"); document.querySelectorAll("button")[1].__reactFiber$x = { type: "button", _debugSource: { fileName: "/src/Pay.tsx", lineNumber: 7 }, return: { type: Pay, return: { type: "form", return: { type: Cart } } } }</script>"#;

/// See the one above.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a Chrome"]
async fn a_real_page_is_pointed_at() {
    let port = serve(PARTS).await;
    let dir = tempfile::tempdir().unwrap();
    let all = Browsers::open(dir.path().join("browser"), |_| {});
    let tab = all.add("w", &format!("localhost:{port}")).unwrap();
    let mut c = Client::looking(&all.look("w", &tab.id, 1.0).await.unwrap()).await;
    while c.told("at").await["title"] != "Cart" {}
    tokio::time::sleep(Duration::from_millis(500)).await;
    c.say(json!({ "t": "point", "x": 220, "y": 60 })).await;
    let on = c.told("pointed").await["is"].clone();
    assert_eq!((&on["name"], &on["w"], &on["h"]), (&json!("button Pay now"), &json!(120), &json!(40)), "{on}");
    c.say(json!({ "t": "point", "take": true, "x": 220, "y": 60, "w": 0, "h": 0 })).await;
    let part = c.told("part").await["is"].clone();
    assert_eq!(part["selector"], r#"form[data-testid="pay"] > button.btn.wide:nth-of-type(2)"#);
    assert_eq!(part["html"], r#"<button class="btn wide">Pay now</button>"#);
    assert_eq!(part["made"], json!({ "names": ["PayButton", "Cart"], "source": "/src/Pay.tsx:7" }));
    let png = BASE64_STANDARD.decode(part["picture"].as_str().unwrap()).unwrap();
    let side = |at: usize| u32::from_be_bytes(png[at..at + 4].try_into().unwrap());
    assert_eq!((side(16), side(20)), (152, 72), "the element and a little around it");
    // An area is of whatever holds all of it, and what is in a password field stays there.
    c.say(json!({ "t": "point", "take": true, "x": 50, "y": 45, "w": 115, "h": 34 })).await;
    let part = c.told("part").await["is"].clone();
    assert_eq!((&part["tag"], &part["area"]), (&json!("form"), &json!(true)));
    assert_eq!(part["inside"][0], r#"form[data-testid="pay"] > button.btn.wide:nth-of-type(1) "One""#);
    assert_eq!(part["inside"].as_array().unwrap().len(), 1, "{}", part["inside"]);
    assert!(!part["html"].as_str().unwrap().contains("hunter2") && !part["html"].as_str().unwrap().contains("fiber"));
    all.stop_all().await;
}
