//! The daemon over a real socket, with real processes and no window.

use super::*;
use crate::core::Host;
use crate::wire::client::{self, Arrival, Arrivals, Client};
use crate::wire::message::Code;
use serde_json::{json, Value};
use std::future::Future;
use tokio::net::UnixStream;

/// How the clients of a test come in.
#[derive(Clone, Copy, PartialEq)]
enum In {
    Socket,
    /// Through [`stdio`], which is what ssh runs at the far end.
    Pipes,
    /// As a paired device, over iroh.
    Peer,
}

/// What a client may do is the same whichever way it came, so each of these runs
/// once for every way.
macro_rules! whichever_way {
    ($($test:ident)*) => { $(mod $test {
        use super::{deck, In};
        #[tokio::test(flavor = "multi_thread")]
        async fn over_the_socket() {
            super::$test(deck(In::Socket).await).await;
        }
        #[tokio::test(flavor = "multi_thread")]
        async fn over_two_pipes() {
            super::$test(deck(In::Pipes).await).await;
        }
        #[tokio::test(flavor = "multi_thread")]
        async fn from_a_paired_machine() {
            super::$test(deck(In::Peer).await).await;
        }
    })* };
}

whichever_way! {
    a_session_outlives_the_client_that_started_it
    all_may_watch_a_session_and_the_last_to_ask_may_type
    a_shell_goes_with_the_session_it_is_beside_or_with_its_folder
    a_process_that_does_not_read_holds_up_nothing_but_itself
    input_arrives_in_the_order_it_was_typed
    a_session_that_has_ended_can_still_be_read
    a_start_that_fails_changes_nothing
    a_client_that_leaves_while_starting_holds_nothing
    the_others_hear_that_the_list_changed
    a_project_is_added_and_taken_off_without_a_file_dialog
    it_makes_way_only_when_nothing_runs
}

struct Deck {
    daemon: Arc<Daemon>,
    dir: tempfile::TempDir,
    way: In,
    /// The machine the clients are on, when they are on another.
    device: Option<(tempfile::TempDir, iroh::Endpoint, Arc<Peers>)>,
}

impl Drop for Deck {
    fn drop(&mut self) {
        self.daemon.core.pty.kill_all();
    }
}

async fn deck(way: In) -> Deck {
    let dir = tempfile::tempdir().unwrap();
    let (ear, _due) = Ear::new();
    let host = Host { listener_port: 0, reporter_path: String::new() };
    let core = Arc::new(Core::new(dir.path().to_path_buf(), ear.clone(), host));
    let daemon = Daemon::new(core, ear, true);
    tokio::spawn(daemon.clone().serve(listen(dir.path()).unwrap()));
    let mut deck = Deck { daemon, dir, way, device: None };
    if way != In::Socket {
        let peers = Peers::open(deck.dir.path(), crate::peer::Reach::Here).unwrap();
        deck.daemon.open_to(peers.clone());
        let ticket = deck.over_socket().await.0.call("pair_device", Value::Null).await.unwrap();
        let (dir, ep) = device().await;
        crate::peer::pair(&ep, peers.addr().unwrap(), ticket["code"].as_str().unwrap(), "Laptop").await.unwrap();
        deck.device = Some((dir, ep, peers));
    }
    deck
}

impl Deck {
    async fn client(&self) -> (Client, Arrivals) {
        match (&self.device, self.way) {
            (Some((_, ep, peers)), In::Peer) => from_device(ep, peers.addr().unwrap()).await.unwrap(),
            (Some((_, ep, peers)), _) => {
                let (dir, me, device) = (self.dir.path().to_path_buf(), peers.id().to_string(), ep.id().to_string());
                let (here, there) = tokio::io::duplex(8 * 1024);
                tokio::spawn(async move {
                    let (from, to) = tokio::io::split(there);
                    let _ = stdio::carry(&dir, &me, &device, from, to).await;
                });
                let (client, arrivals, _) = client::connect(here, &Hello::client("1")).await.unwrap();
                (client, arrivals)
            }
            (None, _) => self.over_socket().await,
        }
    }
    async fn over_socket(&self) -> (Client, Arrivals) {
        let stream = UnixStream::connect(socket(self.dir.path())).await.unwrap();
        let (client, arrivals, _) = client::connect(stream, &Hello::client("1")).await.unwrap();
        (client, arrivals)
    }
}

async fn run(client: &Client, session: &str, command: &str) {
    let params = json!({ "session": session, "cwd": "/tmp", "command": command, "cols": 80, "rows": 24 });
    client.call("start_command_session", params).await.unwrap();
}

async fn code(client: &Client, method: &str, params: Value) -> Code {
    client.call(method, params).await.unwrap_err().code
}

/// What is said of `session` in the list, or null.
async fn listed(client: &Client, session: &str) -> Value {
    let all = client.call("list_sessions", Value::Null).await.unwrap();
    all["sessions"].as_array().unwrap().iter().find(|s| s["session"] == session).cloned().unwrap_or_default()
}

async fn soon<T>(what: &str, f: impl std::future::Future<Output = T>) -> T {
    tokio::time::timeout(Duration::from_secs(20), f).await.unwrap_or_else(|_| panic!("waited too long for {what}"))
}

/// Read until the output contains `text`, and say where it had got to.
async fn until(arrivals: &mut Arrivals, text: &str) -> u64 {
    let mut seen = Vec::new();
    soon(text, async {
        loop {
            if let Arrival::Output { offset, bytes, .. } = arrivals.recv().await.expect("the connection is open") {
                seen.extend_from_slice(&bytes);
                if String::from_utf8_lossy(&seen).contains(text) {
                    return offset + bytes.len() as u64;
                }
            }
        }
    })
    .await
}

/// Everything a session printed.
async fn to_the_end(arrivals: &mut Arrivals) -> String {
    let mut all = Vec::new();
    loop {
        match arrivals.recv().await.unwrap() {
            Arrival::Output { bytes, .. } => all.extend(bytes),
            Arrival::OutputEnd { .. } => return String::from_utf8(all).unwrap(),
            _ => {}
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn every_name_listed_is_one_the_daemon_knows() {
    let deck = deck(In::Socket).await;
    let (c, _a) = deck.client().await;
    // Parameters of the wrong shape, so that nothing is run.
    for name in methods::TABLE.iter().chain(methods::HERE) {
        if let Err(e) = c.call(name, json!(7)).await {
            assert_eq!(e.code, Code::BadParams, "{name}: {e}");
        }
    }
    assert_eq!(code(&c, "no_such_thing", Value::Null).await, Code::UnknownMethod);
}

/// What the daemon is for.
async fn a_session_outlives_the_client_that_started_it(deck: Deck) {
    let (first, mut heard) = deck.client().await;
    run(&first, "s", "echo one; read x; echo got-$x; read y").await;
    let seen = until(&mut heard, "one").await;
    drop((first, heard));

    let (c, mut heard) = deck.client().await;
    soon("the first client to be let go of", async {
        while !listed(&c, "s").await["owner"].is_null() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await;
    assert_eq!(listed(&c, "s").await["exit"], Value::Null);
    // Watching is not holding.
    c.call("attach_session", json!({ "session": "s", "offset": seen })).await.unwrap();
    assert_eq!(code(&c, "write_session", json!({ "session": "s", "data": "x\n" })).await, Code::NoSession);

    c.call("claim_session", json!({ "session": "s" })).await.unwrap();
    c.call("write_session", json!({ "session": "s", "data": "two\n" })).await.unwrap();
    until(&mut heard, "got-two").await;
}

async fn all_may_watch_a_session_and_the_last_to_ask_may_type(deck: Deck) {
    let ((a, mut a_heard), (b, mut b_heard)) = (deck.client().await, deck.client().await);
    run(&a, "s", "while read x; do echo got-$x; done").await;
    b.call("attach_session", json!({ "session": "s" })).await.unwrap();
    a.call("write_session", json!({ "session": "s", "data": "one\n" })).await.unwrap();
    until(&mut b_heard, "got-one").await;
    assert_eq!(code(&b, "resize_session", json!({ "session": "s", "cols": 90, "rows": 30 })).await, Code::NotOwner);

    b.call("claim_session", json!({ "session": "s" })).await.unwrap();
    assert_eq!(code(&a, "write_session", json!({ "session": "s", "data": "no\n" })).await, Code::NotOwner);
    b.call("write_session", json!({ "session": "s", "data": "two\n" })).await.unwrap();
    // The one who lost it goes on seeing it, and has been told whose it is.
    let you = b.call("list_sessions", Value::Null).await.unwrap()["you"].clone();
    soon("the owner to be announced", async {
        loop {
            match a_heard.recv().await.unwrap() {
                Arrival::Event { event, data } if event == "session://owner" => {
                    assert_eq!(data, json!({ "session": "s", "owner": you }));
                    break;
                }
                _ => {}
            }
        }
    })
    .await;
    until(&mut a_heard, "got-two").await;
}

async fn a_shell_goes_with_the_session_it_is_beside_or_with_its_folder(deck: Deck) {
    let (c, mut heard) = deck.client().await;
    let copy = tempfile::tempdir().unwrap();
    for s in ["a", "b", "c"] {
        run(&c, s, "read x").await;
        let cwd = if s == "b" { copy.path().to_path_buf() } else { std::env::temp_dir() };
        let shell = json!({ "session": format!("shell:{s}"), "cwd": cwd, "workspaceId": null, "cols": 80, "rows": 24 });
        c.call("start_shell_session", shell).await.unwrap();
    }
    c.call("write_session", json!({ "session": "shell:c", "data": "echo it-$((1+1))\n" })).await.unwrap();
    until(&mut heard, "it-2").await;

    copy.close().unwrap();
    c.call("close_session", json!({ "session": "a" })).await.unwrap();
    soon("the two shells to end", async {
        while !listed(&c, "shell:a").await.is_null() || !listed(&c, "shell:b").await.is_null() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await;
    assert_eq!(listed(&c, "shell:c").await["exit"], Value::Null);
    // And a shell that ends leaves its session.
    c.call("close_session", json!({ "session": "shell:c" })).await.unwrap();
    assert_eq!(listed(&c, "c").await["exit"], Value::Null);
}

/// A key typed at an agent that has hung must not take the connection with it.
async fn a_process_that_does_not_read_holds_up_nothing_but_itself(deck: Deck) {
    let (c, mut heard) = deck.client().await;
    run(&c, "deaf", "stty raw -echo; echo ready; exec sleep 600").await;
    until(&mut heard, "ready").await;
    let key = json!({ "session": "deaf", "data": "x".repeat(64 * 1024) });
    let refused = soon("the heap to be refused", async {
        loop {
            if let Err(e) = c.call("write_session", key.clone()).await {
                break e;
            }
        }
    })
    .await;
    assert!(refused.to_string().contains("not reading"), "{refused}");

    run(&c, "other", "read x; echo got-$x").await;
    c.call("write_session", json!({ "session": "other", "data": "one\n" })).await.unwrap();
    until(&mut heard, "got-one").await;
    soon("a close", c.call("close_session", json!({ "session": "deaf" }))).await.unwrap();
    assert_eq!(listed(&c, "deaf").await, Value::Null);
}

async fn input_arrives_in_the_order_it_was_typed(deck: Deck) {
    let (c, mut heard) = deck.client().await;
    run(&c, "s", "stty -echo; echo ready; read x; echo got-$x-end").await;
    until(&mut heard, "ready").await;
    // Many at once, and still under the 1024 bytes macOS takes in a line.
    let typed: String = (0..200).map(|i| format!("{i}.")).collect();
    let keys: Vec<String> = typed.chars().map(String::from).chain(["\n".to_string()]).collect();
    // All of them at once, which is what fast typing over a slow link is.
    let calls: Vec<_> = keys.iter().map(|k| c.call("write_session", json!({ "session": "s", "data": k }))).collect();
    let mut calls: Vec<_> = calls.into_iter().map(Box::pin).collect();
    soon("every key", std::future::poll_fn(|cx| {
        calls.retain_mut(|f| f.as_mut().poll(cx).is_pending());
        if calls.is_empty() { std::task::Poll::Ready(()) } else { std::task::Poll::Pending }
    }))
    .await;
    until(&mut heard, &format!("got-{typed}-end")).await;
}

/// An exit overtakes output on the wire, so the list says one thing and the end of
/// the output another, and neither may be missing.
async fn a_session_that_has_ended_can_still_be_read(deck: Deck) {
    let (c, mut heard) = deck.client().await;
    run(&c, "s", "seq 1 20000; exit 3").await;
    let first = soon("the end", to_the_end(&mut heard)).await;
    // Darwin's tty may end a line with one more `\r`.
    assert!(first.lines().map(|l| l.trim_end_matches('\r')).rev().take(2).eq(["20000", "19999"]), "{:?}", &first[first.len() - 40..]);

    let (late, mut late_heard) = deck.client().await;
    soon("the exit", async {
        while listed(&late, "s").await["exit"]["code"] != 3 {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await;
    late.call("attach_session", json!({ "session": "s" })).await.unwrap();
    assert_eq!(soon("the end again", to_the_end(&mut late_heard)).await, first);
    assert_eq!(code(&c, "write_session", json!({ "session": "s", "data": "x" })).await, Code::NoSession);
}

async fn a_start_that_fails_changes_nothing(deck: Deck) {
    let (c, mut heard) = deck.client().await;
    run(&c, "s", "echo one; read x; echo got-$x").await;
    let again = json!({ "session": "s", "cwd": "/tmp", "command": "echo two", "cols": 80, "rows": 24 });
    assert_eq!(code(&c, "start_command_session", again).await, Code::Failed);
    c.call("write_session", json!({ "session": "s", "data": "on\n" })).await.unwrap();
    until(&mut heard, "got-on").await;

    // One whose process could not be started is not left in the list.
    let sh = ["-c".to_string(), "read x".to_string()];
    deck.daemon.core.pty.spawn("fresh", "sh", &sh, "/tmp", 80, 24, &[], |_| {}, |_| {}).unwrap();
    let fresh = json!({ "session": "fresh", "cwd": "/tmp", "command": "echo", "cols": 80, "rows": 24 });
    assert!(c.call("start_command_session", fresh).await.is_err());
    assert_eq!(listed(&c, "fresh").await, Value::Null);
}

/// Nobody is left holding what a client started on its way out.
async fn a_client_that_leaves_while_starting_holds_nothing(deck: Deck) {
    for i in 0..20 {
        let (c, heard) = deck.client().await;
        let session = format!("s{i}");
        let params = json!({ "session": session, "cwd": "/tmp", "command": "read x", "cols": 80, "rows": 24 });
        let _ = tokio::time::timeout(Duration::from_millis(i % 5), c.call("start_command_session", params)).await;
        drop((c, heard));
    }
    let (c, _heard) = deck.client().await;
    soon("every session to be let go of", async {
        loop {
            let all = c.call("list_sessions", Value::Null).await.unwrap();
            if all["sessions"].as_array().unwrap().iter().all(|s| s["owner"].is_null()) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await;
}

/// Two windows and a phone may be open. What one does, the others have to draw.
async fn the_others_hear_that_the_list_changed(deck: Deck) {
    let ((a, _a), (_b, mut heard)) = (deck.client().await, deck.client().await);
    run(&a, "s", "read x").await;
    let changed = |e: &Arrival| matches!(e, Arrival::Event { event, .. } if event == "sessions://changed");
    soon("the start", async { while !changed(&heard.recv().await.unwrap()) {} }).await;
    a.call("close_session", json!({ "session": "s" })).await.unwrap();
    soon("the close", async { while !changed(&heard.recv().await.unwrap()) {} }).await;
}

/// A project can be begun from a window on another machine, and the rest hear of it.
async fn a_project_is_added_and_taken_off_without_a_file_dialog(deck: Deck) {
    let ((a, _a), (_b, mut heard)) = (deck.client().await, deck.client().await);
    let (_code, shop) = crate::work::copy::tests::project();
    let changed = |e: &Arrival| matches!(e, Arrival::Event { event, .. } if event == "workspaces://changed");
    let made = a.call("add_project", json!({ "path": shop })).await.unwrap();
    soon("the project", async { while !changed(&heard.recv().await.unwrap()) {} }).await;
    let seen = a.call("look_in_folder", json!({ "path": shop })).await.unwrap();
    assert_eq!((&seen["project"], &made["name"]), (&json!("shop"), &json!("shop")));

    let fix = json!({ "id": "fix", "name": "Fix", "icon": "bolt", "prompt": "Fix the cart", "workspaceId": made["id"], "works": true });
    a.call("save_skill", json!({ "sk": fix })).await.unwrap();
    let task = a.call("run_automation", json!({ "id": "fix" })).await.unwrap();
    let refused = a.call("remove_project", json!({ "workspaceId": made["id"] })).await.unwrap_err();
    assert!(refused.message.contains("1 of its tasks is not done"), "{refused:?}");
    a.call("remove_task", json!({ "task": task["task"], "meant": true })).await.unwrap();
    a.call("remove_project", json!({ "workspaceId": made["id"] })).await.unwrap();
    soon("its going", async { while !changed(&heard.recv().await.unwrap()) {} }).await;
    assert_eq!(a.call("list_workspaces", Value::Null).await.unwrap(), json!([]));
    assert!(shop.join(".git").exists(), "nothing on disk is touched");
}

/// An update must not cost anybody a session, nor start one in what is stopping.
async fn it_makes_way_only_when_nothing_runs(deck: Deck) {
    let (c, _heard) = deck.client().await;
    run(&c, "s", "read x").await;
    assert_eq!(c.call("make_way", Value::Null).await.unwrap(), false);
    c.call("write_session", json!({ "session": "s", "data": "\n" })).await.unwrap();
    soon("the exit", async {
        while listed(&c, "s").await["exit"].is_null() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await;
    assert_eq!(c.call("make_way", Value::Null).await.unwrap(), true);
    soon("it to leave", deck.daemon.asked_to_leave()).await;
    let late = json!({ "session": "t", "cwd": "/tmp", "command": "read x", "cols": 80, "rows": 24 });
    assert_eq!(code(&c, "start_command_session", late).await, Code::Failed);
}

#[tokio::test]
async fn the_socket_is_closed_to_others_and_a_dead_one_is_replaced() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("run")).unwrap();
    drop(listen(dir.path()).unwrap());
    assert!(socket(dir.path()).exists(), "what a daemon that was killed leaves");
    let _second = listen(dir.path()).unwrap();
    UnixStream::connect(socket(dir.path())).await.unwrap();
    let mode = std::fs::metadata(dir.path().join("run")).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o700);
}

/// Another machine, with a key of its own, on this one's loopback.
async fn device() -> (tempfile::TempDir, iroh::Endpoint) {
    let dir = tempfile::tempdir().unwrap();
    let key = crate::peer::key(dir.path()).unwrap();
    let ep = crate::peer::endpoint(key, crate::peer::Reach::Here, &crate::peer::relay::Relays::Public, vec![]).await.unwrap();
    (dir, ep)
}

/// A device's connection, as far as it gets: the protocol, or why it was refused.
async fn from_device(ep: &iroh::Endpoint, host: iroh::EndpointAddr) -> Result<(Client, Arrivals), crate::peer::Unreached> {
    let reached = soon("the connection", crate::peer::attach(ep, host, &Hello::client("1"))).await?;
    Ok((reached.client, reached.arrivals))
}

fn not_paired(attached: Result<(Client, Arrivals), crate::peer::Unreached>) -> String {
    match attached {
        Err(crate::peer::Unreached::NotPaired(why)) => why,
        Err(other) => panic!("refused, but not as unpaired: {other:?}"),
        Ok(_) => panic!("let in"),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn another_machine_pairs_once_by_a_code_and_is_then_a_client_until_it_is_revoked() {
    let deck = deck(In::Socket).await;
    let peers = crate::peer::Peers::open(deck.dir.path(), crate::peer::Reach::Here).unwrap();
    deck.daemon.open_to(peers.clone());
    assert!(peers.addr().is_none(), "nothing paired, so on no network");
    let (here, _) = deck.client().await;
    assert_eq!(here.call("list_devices", Value::Null).await.unwrap(), json!([]));

    let invitation = here.call("pair_device", Value::Null).await.unwrap();
    let ticket: crate::peer::Ticket = invitation["ticket"].as_str().unwrap().parse().unwrap();
    assert_eq!((ticket.host, ticket.code.as_str()), (peers.id(), invitation["code"].as_str().unwrap()));
    let host = peers.addr().expect("bound for the code");

    let (_laptop_dir, laptop) = device().await;
    let refused = not_paired(from_device(&laptop, host.clone()).await);
    assert!(refused.contains("not paired"), "{refused}");
    let wrong = crate::peer::pair(&laptop, host.clone(), "AAAA-AAAA", "Laptop").await.unwrap_err();
    assert!(wrong.contains("not the code"), "{wrong}");
    crate::peer::pair(&laptop, host.clone(), &ticket.code, "Laptop").await.unwrap();
    let (_phone_dir, phone) = device().await;
    let again = crate::peer::pair(&phone, host.clone(), &ticket.code, "Phone").await.unwrap_err();
    assert!(again.contains("not waiting"), "a code pairs once: {again}");

    let (there, mut arrivals) = from_device(&laptop, host.clone()).await.unwrap();
    run(&there, "far", "echo over-the-peer").await;
    there.call("attach_session", json!({ "session": "far" })).await.unwrap();
    until(&mut arrivals, "over-the-peer").await;
    let said = there.call("let_device_in", json!({ "id": phone.id().to_string(), "name": "Phone" })).await.unwrap_err();
    assert!(said.message.contains("at the machine itself"), "{said:?}");
    let itself: crate::peer::LetIn = serde_json::from_value(
        here.call("let_device_in", json!({ "id": phone.id().to_string(), "name": "Phone" })).await.unwrap()).unwrap();
    assert_eq!((itself.host, itself.relay), (peers.id().to_string(), None));
    from_device(&phone, host.clone()).await.unwrap_or_else(|e| panic!("let in without a code: {e}"));
    assert!(here.call("revoke_device", json!({ "id": phone.id().to_string() })).await.unwrap() == json!(true));
    assert!(here.call("let_device_in", json!({ "id": "nobody", "name": "x" })).await.is_err());
    for method in ["list_devices", "pair_device"] {
        let said = there.call(method, Value::Null).await.unwrap_err();
        assert!(said.message.contains("at the machine itself"), "{method}: {said:?}");
    }
    for method in ["read_dictation", "start_dictation", "end_dictation"] {
        let said = there.call(method, Value::Null).await.unwrap_err();
        assert!(said.message.contains("for who sits at it"), "{method}: {said:?}");
        assert!(!here.call(method, Value::Null).await.is_err_and(|e| e.message.contains("for who sits at it")));
    }
    let listed = here.call("list_devices", Value::Null).await.unwrap();
    let id = laptop.id().to_string();
    assert_eq!((listed[0]["id"].as_str(), listed[0]["name"].as_str()), (Some(id.as_str()), Some("Laptop")));

    // The other way: this machine pairs with another, which is then a host of it.
    let attic = tempfile::tempdir().unwrap();
    let attic_peers = crate::peer::Peers::open(attic.path(), crate::peer::Reach::Here).unwrap();
    let (attic_ep, _) = attic_peers.endpoint().await.unwrap();
    // That one's daemon, as far as pairing needs one.
    let welcoming = attic_peers.clone();
    tokio::spawn(async move {
        while let Some(incoming) = attic_ep.accept().await {
            if let Ok(conn) = incoming.await {
                welcoming.meet(conn).await;
            }
        }
    });
    let ticket: crate::peer::Ticket = attic_peers.invite().unwrap().ticket.parse().unwrap();
    let paired = peers.pair_with_at(&ticket, attic_peers.addr().unwrap()).await.unwrap();
    assert_eq!(paired.id, attic_peers.id().to_string());
    let hosts = here.call("list_hosts", Value::Null).await.unwrap();
    assert_eq!(hosts[0]["id"], json!(paired.id));
    assert_eq!(here.call("forget_host", json!({ "id": paired.id })).await.unwrap(), json!(true));
    assert_eq!(here.call("list_hosts", Value::Null).await.unwrap(), json!([]));
    let said = there.call("list_hosts", Value::Null).await.unwrap_err();
    assert!(said.message.contains("at the machine itself"), "{said:?}");

    assert_eq!(here.call("revoke_device", json!({ "id": id })).await.unwrap(), json!(true));
    soon("the revoked connection to close", async { while arrivals.recv().await.is_some() {} }).await;
    let refused = not_paired(from_device(&laptop, host).await);
    assert!(refused.contains("not paired"), "{refused}");
}

/// Whoever comes in over ssh is asked for the same as over iroh, and let go of when
/// it stops being so.
#[tokio::test(flavor = "multi_thread")]
async fn pipes_carry_a_paired_device_to_the_machine_it_means_and_no_other() {
    let deck = deck(In::Pipes).await;
    let (_, ep, peers) = deck.device.as_ref().unwrap();
    let (me, laptop) = (peers.id().to_string(), ep.id().to_string());
    let carry = |machine: String, device: String| {
        let dir = deck.dir.path().to_path_buf();
        async move { soon("an answer", stdio::carry(&dir, &machine, &device, tokio::io::empty(), tokio::io::sink())).await }
    };
    assert_eq!(carry(me.clone(), me.clone()).await, Err(stdio::No::NotPaired));
    let elsewhere = carry(laptop.clone(), laptop.clone()).await.unwrap_err().to_string();
    assert!(elsewhere.contains("another machine"), "{elsewhere}");

    let (_client, mut arrivals) = deck.client().await;
    let (here, _) = deck.over_socket().await;
    here.call("revoke_device", json!({ "id": laptop })).await.unwrap();
    soon("the connection to close", async { while arrivals.recv().await.is_some() {} }).await;

    let empty = tempfile::tempdir().unwrap();
    let nobody = stdio::carry(empty.path(), &me, &laptop, tokio::io::empty(), tokio::io::sink()).await.unwrap_err().to_string();
    assert!(nobody.contains("not running"), "{nobody}");
}

/// A relay keeps one connection for a key, so whatever is open to other machines here is
/// open from the one endpoint of the daemon.
#[tokio::test(flavor = "multi_thread")]
async fn a_window_reaches_another_machine_through_the_daemon_of_its_own() {
    let (laptop, server) = (deck(In::Socket).await, deck(In::Socket).await);
    let open = |d: &Deck| {
        let peers = Peers::open(d.dir.path(), crate::peer::Reach::Here).unwrap();
        d.daemon.open_to(peers.clone());
        peers
    };
    let (ours, theirs) = (open(&laptop), open(&server));
    let ((here, _), (at_server, _)) = (laptop.client().await, server.client().await);
    let ticket = at_server.call("pair_device", Value::Null).await.unwrap();
    let ticket = ticket["ticket"].as_str().unwrap().parse().unwrap();
    let machine = ours.pair_with_at(&ticket, theirs.addr().unwrap()).await.unwrap().id;
    let opened = || here.call("open_way", json!({ "machine": machine }));
    let greeted = |opened: Value| async move {
        let stream = tokio::net::UnixStream::connect(opened["socket"].as_str().unwrap()).await.unwrap();
        crate::wire::client::connect(stream, &Hello::client("test")).await
    };

    let way = opened().await.unwrap();
    let (there, mut arrivals, _) = greeted(way.clone()).await.unwrap();
    run(&there, "far", "echo by-the-daemon").await;
    there.call("attach_session", json!({ "session": "far" })).await.unwrap();
    until(&mut arrivals, "by-the-daemon").await;
    assert_eq!(listed(&at_server, "far").await["session"], "far");
    let looked = here.call("look_at_way", json!({ "way": way["way"] })).await.unwrap();
    assert_eq!(looked, json!({ "way": "direct", "refused": null }));
    assert!(tokio::net::UnixStream::connect(way["socket"].as_str().unwrap()).await.is_err(), "a way is for one client");
    // It was bound to reach the server, and is what others come in by as well.
    here.call("pair_device", Value::Null).await.unwrap();
    assert_eq!(ours.addr().unwrap().addrs, ours.endpoint().await.unwrap().0.addr().addrs);

    // What each calls itself now is kept by the other.
    assert_eq!(there.call("call_me", json!({ "name": " Study\n" })).await.unwrap(), json!(true));
    assert_eq!(at_server.call("list_devices", Value::Null).await.unwrap()[0]["name"], "Study");
    assert_eq!(there.call("call_me", json!({ "name": "Study" })).await.unwrap(), json!(false));
    assert_eq!(here.call("rename_host", json!({ "id": machine, "name": "Attic" })).await.unwrap(), json!(true));
    assert_eq!(here.call("list_hosts", Value::Null).await.unwrap()[0]["name"], "Attic");
    for method in ["open_way", "rename_host", "open_port"] {
        let said = there.call(method, json!({ "id": machine, "name": "x", "machine": machine, "port": 1 })).await.unwrap_err();
        assert!(said.message.contains("at the machine itself"), "{method}: {said:?}");
    }
    assert!(here.call("call_me", json!({ "name": "x" })).await.is_err());

    // A port of the server's, for as long as whoever asked is here.
    let web = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = web.local_addr().unwrap().port();
    let asked = json!({ "machine": machine, "port": port });
    let (other, others) = laptop.client().await;
    let local = other.call("open_port", asked.clone()).await.unwrap();
    assert_eq!(other.call("open_port", asked.clone()).await.unwrap(), local, "open already");
    let reached = || tokio::net::TcpStream::connect(("127.0.0.1", local.as_u64().unwrap() as u16));
    reached().await.unwrap();
    drop((other, others));
    soon("the port to close", async { while reached().await.is_ok() { tokio::time::sleep(Duration::from_millis(20)).await } }).await;

    // Unpaired there, the way ends, and the next says why.
    at_server.call("revoke_device", json!({ "id": ours.id().to_string() })).await.unwrap();
    soon("the way to end", async { while arrivals.recv().await.is_some() {} }).await;
    let why = match opened().await.unwrap() {
        said if said["refused"].is_string() => said,
        way => {
            assert!(greeted(way.clone()).await.is_err());
            here.call("look_at_way", json!({ "way": way["way"], "ended": true })).await.unwrap()
        }
    };
    assert!(why["refused"].as_str().is_some_and(|said| said.contains("not paired")), "{why}");
}

/// Over the real transport, up to where an agent would be needed: `conversation::far_tests`
/// has what follows.
#[tokio::test(flavor = "multi_thread")]
async fn a_daemon_asks_another_for_the_sake_of_its_sessions_and_is_no_client_of_it() {
    use crate::conversation::far::{Missed, Road as _};
    let (laptop, server) = (deck(In::Socket).await, deck(In::Socket).await);
    let open = |d: &Deck| {
        let peers = Peers::open(d.dir.path(), crate::peer::Reach::Here).unwrap();
        d.daemon.open_to(peers.clone());
        peers
    };
    let (ours, theirs) = (open(&laptop), open(&server));
    let (here, _) = server.client().await;
    let ticket = here.call("pair_device", Value::Null).await.unwrap();
    let ticket = ticket["ticket"].as_str().unwrap().parse().unwrap();
    let machine = ours.pair_with_at(&ticket, theirs.addr().unwrap()).await.unwrap();
    let folder = server.dir.path().to_string_lossy().into_owned();
    let bank = json!({ "id": "b", "name": "Bank", "path": folder, "color": "#fff" });
    server.daemon.core.save_workspace(serde_json::from_value(bank).unwrap()).unwrap();
    drop(here);
    soon("the last client to go", async { while !server.daemon.ear.hub.nobody() { tokio::time::sleep(Duration::from_millis(20)).await } }).await;

    let road = Arc::new(road::Road::new(ours.clone()));
    assert_eq!(road.machines()[0].name, machine.name);
    let ask = |method: &'static str, params: Value| {
        let (road, id) = (road.clone(), machine.id.clone());
        async move { soon("an answer", tokio::task::spawn_blocking(move || road.call(&id, method, params))).await.unwrap() }
    };
    let projects = ask("far_projects", json!({})).await.unwrap();
    assert_eq!((&projects[0]["name"], projects.as_array().unwrap().len()), (&json!("Bank"), 1));
    assert!(server.daemon.ear.hub.nobody(), "so a person is still told of what waits for them there");
    let gone = ask("far_ask", json!({ "sessions": [["x", { "rules": {}, "asks": true }]] })).await.unwrap();
    assert_eq!(gone["sessions"], json!([["x", null]]));
    assert!(matches!(ask("far_stop", json!({ "session": "x" })).await, Err(Missed::Said(_))));
    road.rest(&machine.id);
    assert!(ask("far_projects", json!({})).await.is_ok(), "let go of, it is made again");

    // It is for machines to ask, and one that was put off the list hears nothing.
    let (here, _) = server.client().await;
    assert_eq!(code(&here, "far_projects", json!({})).await, Code::Failed);
    here.call("revoke_device", json!({ "id": ours.id().to_string() })).await.unwrap();
    assert!(matches!(ask("far_projects", json!({})).await, Err(Missed::Unreached(_) | Missed::Lost(_))));
    ours.hosts.remove(&machine.id).unwrap();
    assert!(ask("far_projects", json!({})).await.unwrap_err().to_string().contains("any more"));
}

/// A phone says where it is told, and is not told any more once it is taken off.
#[tokio::test(flavor = "multi_thread")]
async fn a_phone_that_is_taken_off_is_not_told_any_more() {
    let deck = deck(In::Peer).await;
    let phone = json!({
        "endpoint": "https://push.example.com/a",
        "p256dh": "BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4", "auth": "BTBZMqHH6r4Tts7J_aSIgg",
        "public": "BP4z9KsN6nGRTbVYI_c7VJSPQTBtkgcy27mlmlMoZIIgDll6e3vCYLocInmYWAmS6TlzAC8wEqKK6PBru3jl7A8", "private": "yfWPiYE-n46HLnH0KqZOF1fJJU3MYrct3AELtAQ-oRw",
    });
    let (here, _arrivals) = deck.over_socket().await;
    assert_eq!(here.call("save_push", phone.clone()).await.unwrap_err().message, "this is for a paired device to ask");
    let (there, _more) = deck.client().await;
    there.call("save_push", phone).await.unwrap();
    assert!(!deck.daemon.phones.none());

    there.call("i_am_here", json!({ "here": true })).await.unwrap();
    assert_eq!(deck.daemon.present().len(), 1);
    let devices = here.call("list_devices", Value::Null).await.unwrap();
    here.call("revoke_device", json!({ "id": devices[0]["id"] })).await.unwrap();
    assert!(deck.daemon.phones.none());
    for _ in 0..200 {
        if deck.daemon.present().is_empty() { return }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("it is still thought to be looked at");
}
