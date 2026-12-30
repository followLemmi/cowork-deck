//! Sessions on another machine: two sets of conversations with a line between them that
//! can be cut. `daemon::tests` has the real one.

use super::far::{Machine, Missed, Road};
use super::spawn_tests::{asked, call, chat, plan, read, task, two, unread, yes};
use super::tests::{open, rest, state, until, Deck};
use super::*;
use crate::work::rules::{Rules, Say};
use serde_json::json;

struct Line {
    to: Arc<Conversations>,
    up: AtomicBool,
}

impl Road for Line {
    fn machines(&self) -> Vec<Machine> {
        vec![Machine { id: "server-key".into(), name: "Server".into() }]
    }
    fn call(&self, machine: &str, method: &str, params: Value) -> Result<Value, Missed> {
        assert_eq!(machine, "server-key");
        if !self.up.load(Ordering::SeqCst) {
            return Err(Missed::Unreached("it is off".into()));
        }
        // What a person here says to one there goes the way of any window.
        let one = |params: &Value| self.to.get(params["session"].as_str().unwrap()).unwrap();
        let said = match method {
            "send_message" => one(&params).send(params["text"].as_str().unwrap().into(), false).map(|()| Value::Null),
            "stop_conversation" => self.to.stop_with(params["session"].as_str().unwrap(), params["below"] == true).map(|()| Value::Null),
            _ => self.to.answer_far(Machine { id: "laptop-key".into(), name: "Laptop".into() }, method, params),
        };
        match self.up.load(Ordering::SeqCst) {
            true => said.map_err(Missed::Said),
            false => Err(Missed::Lost("it went off".into())),
        }
    }
    fn rest(&self, _: &str) {}
}

struct Two {
    laptop: Deck,
    server: Deck,
    line: Arc<Line>,
    _kept: [Vec<tempfile::TempDir>; 2],
}

fn joined() -> Two {
    let ((laptop, a), (server, b)) = (two(), two());
    let line = Arc::new(Line { to: server.all.clone(), up: AtomicBool::new(true) });
    laptop.all.open_road(line.clone());
    Two { laptop, server, line, _kept: [a, b] }
}

/// `f` once it is something.
async fn soon<T>(what: &str, f: impl Fn() -> Option<T>) -> T {
    for _ in 0..400 {
        if let Some(t) = f() {
            return t;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("waited too long for {what}")
}

impl Two {
    fn projects(&self, c: &Arc<Conversation>) -> Value {
        call(c, "list_projects", json!({ "machine": "server" })).0
    }

    /// One in the laptop's shop that starts `prompt` in the server's bank, and that one.
    async fn started(&self, parent: &str, prompt: &str, kind: &str) -> (Arc<Conversation>, Arc<Conversation>) {
        self.projects(&chat(&self.laptop, "a", "hang"));
        plan(&self.laptop, json!([{ "title": "The far one", "prompt": prompt, "kind": kind, "project": "Bank", "machine": "Server" }]));
        let c = if kind == "task" { task(&self.laptop, "a", parent) } else { chat(&self.laptop, "a", parent) };
        let ask = asked(&c).await;
        assert_eq!((&ask.input["sessions"][0]["machine"], &ask.input["sessions"][0]["project"]), (&json!("Server"), &json!("Bank")));
        c.answer(&ask.id, yes()).unwrap();
        let far = soon("it to be started", || self.server.all.list().into_iter().find(|l| l.parent == Some(c.session()))).await;
        soon("that to be known", || self.laptop.all.shared.far.child(&far.session)).await;
        (c, self.server.all.get(&far.session).unwrap())
    }

    fn far(&self) -> Value {
        self.laptop.all.list_far()
    }
}

fn waited(deck: &Deck) -> Value {
    let said: Value = serde_json::from_str(read(deck, "agent.called").lines().nth(1).unwrap()).unwrap();
    serde_json::from_str(said["result"]["content"][0]["text"].as_str().unwrap()).unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_session_starts_one_on_another_machine_and_hears_what_it_said() {
    let two = joined();
    let c = chat(&two.laptop, "a", "hang");
    assert_eq!(call(&c, "list_projects", json!({})).0["other_machines"], json!(["Server"]));
    let (why, bad) = call(&c, "list_projects", json!({ "machine": "Zoo" }));
    assert!(bad && why.as_str().unwrap().contains("no machine “Zoo”"));

    // What is there is not known yet, and nothing is waited for to find out.
    let one = |more: Value| {
        let mut one = json!({ "title": "T", "prompt": "p", "kind": "chat", "machine": "Server" });
        one.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        json!({ "sessions": [one] })
    };
    let refused = |input: Value| c.plan_refused(&lock(&c.state), &input).unwrap();
    assert!(refused(one(json!({ "project": "Bank" }))).contains("Call `list_projects` with the machine “Server” first"));
    let there = two.projects(&c);
    assert_eq!(there["projects"][1], json!({ "id": "b", "name": "Bank", "agents": [{ "name": "Claude Code" }, { "name": "Codex" }], "usual_agent": "Claude Code" }));
    assert!(refused(one(json!({}))).contains("names no project there"));
    assert!(refused(one(json!({ "project": "Shop", "agent": "Codex" }))).contains("no agent “codex” for Shop on Server"));

    let (c, far) = two.started("plan and wait", "What is it?", "chat").await;
    assert_eq!(rest(&c).await.last().unwrap(), "started");
    let said = &waited(&two.laptop)["sessions"][0];
    assert_eq!((&said["machine"], &said["state"], &said["last_message"]), (&json!("Server"), &json!("finished"), &json!("the answer is 42")));
    assert!(read(&two.server, "agent.told").contains("“plan and wait” on another machine, Laptop. It is given"));
    let shown = &two.far()["sessions"][0];
    assert_eq!((&shown["session"], &shown["state"], &shown["away"]), (&json!(far.session()), &json!("done"), &json!(false)));
    assert_eq!(two.laptop.all.shared.trees.below(&c.session()), [far.session()]);

    // It is remembered, and gone when it is removed there.
    let (again, _) = open(two.laptop.dir.path());
    assert_eq!(again.shared.far.child(&far.session()).unwrap().title, "The far one");
    two.server.all.remove(&far.session()).unwrap();
    two.laptop.all.shared.far.wake("server-key");
    soon("it to be gone", || two.far()["sessions"].as_array().unwrap().is_empty().then_some(())).await;
    assert!(two.laptop.all.shared.trees.below(&c.session()).is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn one_there_goes_by_the_stricter_rules_of_both_as_they_are_now() {
    let two = joined();
    // The server's bank lets a push go ahead, and the laptop's shop does not.
    let (_, far) = two.started("plan", "push", "task").await;
    let ask = asked(&far).await;
    assert_eq!(ask.input["command"], "git push");
    far.answer(&ask.id, Reply::default()).unwrap();
    rest(&far).await;
    let branch = soon("its branch", || two.laptop.all.shared.far.child(&far.session()).unwrap().now.branch).await;
    assert!(!branch.is_empty());

    two.laptop.all.save_rules("a", Rules { sessions: true, push: Say::Allow, ..Rules::default() }).unwrap();
    two.laptop.all.shared.far.wake("server-key");
    soon("the rule", || (far.rules(&lock(&far.state)).push == Say::Allow).then_some(())).await;
    far.send("push".into(), false).unwrap();
    assert_eq!(rest(&far).await.last().unwrap(), "straight");

    // And there it is one of as many as that machine lets work, and counts here too.
    two.server.all.save_limits(machine::Limits { tree_depth: 1, ..machine::Limits::default() }).unwrap();
    let c = chat(&two.laptop, "a", "hang");
    let start = json!({ "session": ulid::Ulid::generate().to_string(), "wanted": { "title": "T", "prompt": "p", "kind": "chat", "project": "b" },
        "parent": c.session(), "root": c.session(), "depth": 2, "held": { "rules": Rules::default(), "asks": true }, "sender": { "session": c.session(), "title": "T" } });
    let no = two.line.call("server-key", "far_start", start).unwrap_err();
    assert!(no.to_string().contains("at depth 1 of the 1 allowed on this machine"), "{no}");
}

#[tokio::test(flavor = "multi_thread")]
async fn sessions_on_two_machines_write_to_each_other() {
    let two = joined();
    let (c, far) = two.started("plan", "What is it?", "chat").await;
    rest(&c).await;
    rest(&far).await;
    let (sent, bad) = call(&c, "send_message", json!({ "to": far.session(), "text": "How big is it?" }));
    assert_eq!((bad, &sent["arrives"], &sent["machine"]), (false, &json!("now"), &json!("Server")));
    assert!(rest(&far).await.contains(&"> How big is it?".to_string()));

    let (list, _) = call(&far, "list_sessions", json!({}));
    assert_eq!(list["sessions"], json!([{ "id": c.session(), "title": "plan", "machine": "Laptop", "below_you": false }]));
    far.send("hang".into(), false).unwrap();
    two.laptop.all.shared.far.wake("server-key");
    let (sent, bad) = call(&far, "send_message", json!({ "to": c.session(), "text": "Is that all?" }));
    assert!(!bad && sent["arrives"].as_str().unwrap().contains("as soon as Laptop asks"), "{sent}");
    until(&c, "it", |_, all| all.contains(&"> Is that all?".to_string())).await;
    // It is in the conversation before the agent has read it.
    soon("the agent to be told", || read(&two.laptop, "agent.told").lines().last()?.contains("on another machine, Server, wrote this").then_some(())).await;
    soon("the server to know", || two.server.all.shared.far.waiting().is_empty().then_some(())).await;

    // Another of the laptop's cannot, and another device reaches none of it.
    let other = chat(&two.laptop, "a", "hello");
    assert!(call(&other, "send_message", json!({ "to": far.session(), "text": "Hi" })).1);
    let stranger = Machine { id: "phone-key".into(), name: "Phone".into() };
    let letter = json!({ "letter": { "id": "m", "to": far.session(), "from": { "session": c.session(), "title": "T" }, "text": "x" } });
    for (method, params) in [("far_message", letter), ("far_stop", json!({ "session": far.session() }))] {
        assert!(two.server.all.answer_far(stranger.clone(), method, params).is_err());
    }
    assert_eq!(state(&far), SessionState::Working);
}

#[tokio::test(flavor = "multi_thread")]
async fn what_is_written_while_a_machine_is_away_waits_and_is_shown_to() {
    let two = joined();
    let (c, far) = two.started("plan", "hang", "chat").await;
    rest(&c).await;
    until(&far, "the turn", |h, _| h.activity == Some(Activity::Thinking)).await;
    two.line.up.store(false, Ordering::SeqCst);
    let (sent, bad) = call(&c, "send_message", json!({ "to": far.session(), "text": "Still there?" }));
    assert!(!bad && sent["arrives"].as_str().unwrap().contains("when Server is reached again"), "{sent}");
    assert_eq!(two.far()["waiting"], json!([sent["id"]]));
    call(&far, "send_message", json!({ "to": c.session(), "text": "Where are you?" }));
    // It ends what the other machine holds, as a line that is cut does.
    two.server.all.shared.far.nudge();
    soon("it to be missed", || (two.far()["sessions"][0]["away"] == true).then_some(())).await;
    let (list, _) = call(&c, "list_sessions", json!({}));
    assert!(list["sessions"][0]["state"].as_str().unwrap().contains("Server cannot be reached now. It was working"), "{list}");
    assert_eq!((unread(&far), two.server.all.shared.far.waiting().len()), (0, 1));

    two.line.up.store(true, Ordering::SeqCst);
    until(&c, "what was written to it", |_, all| all.contains(&"> Where are you?".to_string())).await;
    soon("the message to be there", || (unread(&far) == 1).then_some(())).await;
    soon("that to be shown", || (two.far()["waiting"] == json!([]) && two.far()["sessions"][0]["unread"] == json!([sent["id"]])).then_some(())).await;

    // Twice is once, and to stop it reaches it as well.
    let letter = json!({ "letter": { "id": sent["id"], "to": far.session(), "from": { "session": c.session(), "title": "plan" }, "text": "Still there?" } });
    assert_eq!(two.line.call("server-key", "far_message", letter).unwrap(), "already");
    assert_eq!(unread(&far), 1);
    call(&c, "stop_session", json!({ "id": far.session() }));
    rest(&far).await;
    assert_eq!(state(&far), SessionState::Idle);
    soon("that to be heard of", || (!two.laptop.all.shared.far.at_work(&far.session())).then_some(())).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn everyone_of_a_tree_is_shown_wherever_they_are() {
    let two = joined();
    // The far one starts another in turn, on its own machine.
    two.server.all.save_rules("b", Rules { sessions: true, ..Rules::default() }).unwrap();
    plan(&two.server, json!([{ "title": "Below it", "prompt": "hang", "kind": "chat" }]));
    let (c, far) = two.started("plan", "plan", "chat").await;
    rest(&c).await;
    far.answer(&asked(&far).await.id, yes()).unwrap();
    let under = soon("the one below", || two.server.all.list().into_iter().find(|l| l.parent == Some(far.session()))).await.session;
    let agent = |id: &str| two.laptop.all.agents()["agents"].as_array().unwrap().iter().find(|a| a["session"] == *id).cloned();
    let shown = soon("it to be shown here", || agent(&under)).await;
    assert_eq!((&shown["parent"], &shown["machine"]["name"], &shown["runtime"]), (&json!(far.session()), &json!("Server"), &json!("Claude Code")));
    assert_eq!(agent(&c.session()).unwrap()["machine"], Value::Null);

    // A person here says something to it, and stops it.
    soon("it to work", || (agent(&under)?["state"] == "working").then_some(())).await;
    two.laptop.all.say_far(&under, "And this?").unwrap();
    let below = two.server.all.get(&under).unwrap();
    assert_eq!(lock(&below.state).meta.queue.len(), 1);
    two.laptop.all.to_far(&under, "stop_conversation", json!({ "session": under, "below": false })).unwrap();
    rest(&below).await;
    assert!(two.laptop.all.say_far("nobody", "Hi").is_err());

    // What they write is kept on both sides.
    rest(&far).await;
    call(&c, "send_message", json!({ "to": far.session(), "text": "How big is it?" }));
    assert_eq!(two.laptop.all.agents()["messages"][0]["fromTitle"], "plan");
    let texts = |deck: &Deck| deck.all.agents()["messages"].as_array().unwrap().iter().map(|m| m["text"].clone()).collect::<Vec<_>>();
    assert_eq!((texts(&two.laptop), texts(&two.server)), (vec![json!("How big is it?")], vec![json!("How big is it?")]));
}
