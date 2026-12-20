//! Whole conversations, with a script in place of Claude Code.

use super::*;
use crate::core::Host;
use crate::events::recording::Recorder;
use std::os::unix::fs::PermissionsExt;

/// Speaks just enough of the protocol. What it is told decides what it does, and it
/// writes down how it was started.
const AGENT: &str = r#"#!/bin/sh
echo "$@" >> "$0.args"
out() { printf '%s\n' "$1"; }
say() { out '{"type":"assistant","message":{"content":[{"type":"text","text":"'"$1"'"}]}}'; }
over() { out '{"type":"result","subtype":"success","is_error":false}'; }
case "$*" in *"--resume lost"*) out '{"type":"result","subtype":"error_during_execution","is_error":true,"errors":["No conversation found with session ID: lost"]}'; exit 1;; esac
while read -r line; do
  case "$line" in
    *'"initialize"'*)
      out '{"type":"control_response","response":{"subtype":"success","request_id":"first","response":{}}}' ;;
    *'"interrupt"'*) out '{"type":"result","subtype":"error_during_execution","is_error":true,"terminal_reason":"aborted_streaming"}' ;;
    *'"behavior":"allow"'*) say allowed; over ;;
    *'"behavior":"deny"'*) say refused; over ;;
    *'"permissionDecision":"deny"'*) say gated; over ;;
    *'"permissionDecision":"allow"'*) say straight; over ;;
    *'"type":"user"'*)
      out '{"type":"system","subtype":"init","session_id":"sid"}'
      case "$line" in
        *hang*) ;;
        *deaf*) trap '' TERM; while :; do sleep 1; done ;;
        *die*) echo "out of memory" >&2; exit 3 ;;
        *ask*) out '{"type":"control_request","request_id":"a1","request":{"subtype":"can_use_tool","tool_name":"mcp__x__y","input":{"n":1}}}' ;;
        *gate*) out '{"type":"control_request","request_id":"g1","request":{"subtype":"hook_callback","callback_id":"gate","input":{"tool_name":"Bash","tool_input":{"command":"rm a"}}}}' ;;
        *again*) out '{"type":"control_request","request_id":"g2","request":{"subtype":"hook_callback","callback_id":"gate","input":{"tool_name":"mcp__x__y","tool_input":{}}}}' ;;
        *background*)
          out '{"type":"assistant","message":{"content":[{"type":"tool_use","id":"t","name":"Agent","input":{"description":"look"}}]}}'
          out '{"type":"system","subtype":"task_started","task_id":"k","tool_use_id":"t"}'
          over ;;
        *finish*)
          out '{"type":"system","subtype":"task_notification","task_id":"k","status":"completed"}'
          say counted
          out '{"type":"result","subtype":"success","is_error":false,"origin":{"kind":"task-notification"}}'
          say finished; over ;;
        *limit*) out '{"type":"result","subtype":"success","is_error":true,"result":"Out of budget"}' ;;
        *) say hello; over ;;
      esac ;;
  esac
done
"#;

struct Deck {
    all: Arc<Conversations>,
    heard: Arc<Recorder>,
    dir: tempfile::TempDir,
}

impl Drop for Deck {
    fn drop(&mut self) {
        self.all.stop();
    }
}

fn open(dir: &std::path::Path) -> (Arc<Conversations>, Arc<Recorder>) {
    let heard = Arc::new(Recorder::default());
    let host = Host { listener_port: 0, reporter_path: String::new(), task_bin_path: String::new() };
    let core = Arc::new(Core::new(dir.to_path_buf(), heard.clone(), host));
    let all = Conversations::over(Shared {
        core,
        disk: Disk::open(dir.join("conversations")),
        listed: Box::new(|| {}),
        closed: AtomicBool::new(false),
        program: Some(dir.join("agent").to_string_lossy().into_owned()),
    });
    (all, heard)
}

fn deck() -> Deck {
    let dir = tempfile::tempdir().unwrap();
    let agent = dir.path().join("agent");
    std::fs::write(&agent, AGENT).unwrap();
    std::fs::set_permissions(&agent, std::fs::Permissions::from_mode(0o755)).unwrap();
    let (all, heard) = open(dir.path());
    Deck { all, heard, dir }
}

impl Deck {
    fn start(&self, text: &str) -> Arc<Conversation> {
        let listed = self.all.start(None, text.into()).unwrap();
        self.all.get(&listed.session).unwrap()
    }

    fn starts(&self) -> Vec<String> {
        let args = std::fs::read_to_string(self.dir.path().join("agent.args")).unwrap_or_default();
        args.lines().filter(|l| l.contains("--input-format")).map(String::from).collect()
    }
}

/// Follow it as a client does until `there`, and say what was in it by then.
async fn until(c: &Conversation, what: &str, there: impl Fn(&Head, &[String]) -> bool) -> Vec<String> {
    let (mut items, mut since) = (std::collections::BTreeMap::new(), 0);
    tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            let update = c.read(since).await.unwrap();
            since = update.rev;
            for i in update.items {
                let short = match i.body {
                    Body::Person { text } => format!("> {text}"),
                    Body::Text { text } => text,
                    Body::Note { text } => format!("({text})"),
                    Body::Failure { text } => format!("! {text}"),
                    other => format!("{other:?}"),
                };
                items.insert(i.id, short);
            }
            let all: Vec<String> = items.values().cloned().collect();
            if there(&update.head, &all) {
                return all;
            }
        }
    })
    .await
    .unwrap_or_else(|_| panic!("waited too long for {what}"))
}

async fn rest(c: &Conversation) -> Vec<String> {
    until(c, "the agent to finish", |h, _| !h.busy).await
}

fn state(c: &Conversation) -> SessionState {
    lock(&c.state).shown()
}

#[tokio::test(flavor = "multi_thread")]
async fn one_process_serves_a_whole_conversation() {
    let deck = deck();
    let c = deck.start("Привет\nand more");
    assert_eq!(deck.all.list()[0].title, "Привет");
    assert_eq!(rest(&c).await, ["> Привет\nand more", "hello"]);
    c.send("two".into(), false).unwrap();
    assert_eq!(rest(&c).await.len(), 4);
    assert_eq!(state(&c), SessionState::Done);
    assert_eq!(deck.starts().len(), 1);
    assert!(deck.heard.heard().iter().any(|e| format!("{e:?}").contains("Done")));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_message_waits_its_turn_or_takes_it() {
    let deck = deck();
    let c = deck.start("hang");
    until(&c, "the turn", |h, _| h.activity == Some(Activity::Thinking)).await;
    for text in ["second", "third", "fourth"] {
        c.send(text.into(), false).unwrap();
    }
    let fourth = lock(&c.state).meta.queue[2].id.clone();
    assert_eq!(c.unqueue(&fourth).unwrap().text, "fourth");
    assert!(c.unqueue(&fourth).is_err());
    let third = lock(&c.state).meta.queue[1].id.clone();
    c.send_queued(&third).unwrap();
    let all = until(&c, "the queue to empty", |h, _| !h.busy && h.queue.is_empty()).await;
    assert_eq!(all, ["> hang", "(Stopped.)", "> third", "hello", "> second", "hello"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn stopping_holds_what_waits() {
    let deck = deck();
    let c = deck.start("hang");
    until(&c, "the turn", |h, _| h.activity == Some(Activity::Thinking)).await;
    c.send("later".into(), false).unwrap();
    c.stop();
    assert_eq!(rest(&c).await, ["> hang", "(Stopped.)"]);
    assert_eq!(state(&c), SessionState::Idle);
    assert!(lock(&c.state).meta.held);
    c.send("now".into(), false).unwrap();
    let all = until(&c, "both", |h, _| !h.busy && h.queue.is_empty()).await;
    assert_eq!(all[2..], ["> now", "hello", "> later", "hello"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn stopping_before_it_has_started_is_stopping() {
    let deck = deck();
    let c = deck.start("one");
    c.send("two".into(), true).unwrap();
    let all = until(&c, "the second", |h, _| !h.busy).await;
    assert_eq!(all.last().unwrap(), "hello");
    assert!(all.contains(&"> two".to_string()), "{all:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_agent_that_does_not_stop_is_ended() {
    let deck = deck();
    let c = deck.start("deaf");
    until(&c, "its name", |_, _| lock(&c.state).meta.runtime_session.is_some()).await;
    let pid = lock(&c.state).child.as_ref().unwrap().pid.unwrap();
    c.stop();
    c.tend(Instant::now());
    assert!(lock(&c.state).turn, "it is given a while");
    c.tend(Instant::now() + STOPPING * 2);
    assert_eq!(rest(&c).await, ["> deaf", "(Stopped.)"]);
    for _ in 0..100 {
        if unsafe { libc::kill(pid, 0) } != 0 {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("it still runs");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_question_waits_for_a_person() {
    let deck = deck();
    let c = deck.start("ask");
    until(&c, "the question", |h, _| !h.asks.is_empty()).await;
    assert_eq!(state(&c), SessionState::WaitingInput);
    assert!(!deck.all.close_if_idle(), "somebody is needed");
    c.answer("a1", Reply { allow: true, always: true, ..Default::default() }).unwrap();
    assert!(c.answer("a1", Reply::default()).is_err());
    assert_eq!(rest(&c).await, ["> ask", "allowed"]);
    // And is not asked again.
    c.send("again".into(), false).unwrap();
    assert_eq!(rest(&c).await.last().unwrap(), "straight");
}

/// The end of what it did by itself is not the end of what it was asked.
#[tokio::test(flavor = "multi_thread")]
async fn a_message_is_answered_by_its_own_turn() {
    let deck = deck();
    let c = deck.start("background");
    rest(&c).await;
    assert_eq!(state(&c), SessionState::Working, "a subagent still is");
    c.send("finish".into(), false).unwrap();
    let all = rest(&c).await;
    assert_eq!(all[all.len() - 2..], ["counted", "finished"]);
    assert_eq!(state(&c), SessionState::Done);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_chat_changes_nothing() {
    let deck = deck();
    assert_eq!(rest(&deck.start("gate")).await, ["> gate", "gated"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_unused_process_goes_and_the_next_message_resumes() {
    let deck = deck();
    let c = deck.start("one");
    rest(&c).await;
    c.tend(Instant::now());
    assert!(lock(&c.state).child.is_some());
    c.tend(Instant::now() + UNUSED * 2);
    assert!(lock(&c.state).child.is_none());
    c.send("two".into(), false).unwrap();
    assert_eq!(rest(&c).await, ["> one", "hello", "> two", "hello"]);
    let starts = deck.starts();
    assert!(!starts[0].contains("--resume") && starts[1].ends_with("--resume sid"), "{starts:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_conversation_outlives_the_daemon() {
    let deck = deck();
    let (done, cut) = (deck.start("one"), deck.start("hang"));
    rest(&done).await;
    cut.send("later".into(), false).unwrap();
    until(&cut, "its name", |_, _| lock(&cut.state).meta.runtime_session.is_some()).await;
    cut.send("latest".into(), false).unwrap();
    deck.all.stop();

    let (all, _) = open(deck.dir.path());
    let again = all.get(&done.session()).unwrap();
    assert_eq!(rest(&again).await, ["> one", "hello"]);
    assert_eq!(state(&again), SessionState::Done);
    again.send("two".into(), false).unwrap();
    assert_eq!(rest(&again).await.len(), 4);

    let again = all.get(&cut.session()).unwrap();
    assert_eq!(rest(&again).await, ["> hang", "(This was cut off when cowork-deck stopped.)"]);
    let st = lock(&again.state);
    assert_eq!((st.shown(), st.meta.held, st.meta.queue.len()), (SessionState::Idle, true, 2));
    drop(st);
    all.stop();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_conversation_the_agent_has_lost_goes_on() {
    let deck = deck();
    let c = deck.start("one");
    rest(&c).await;
    c.tend(Instant::now() + UNUSED * 2);
    lock(&c.state).meta.runtime_session = Some("lost".into());
    c.send("two".into(), false).unwrap();
    let all = rest(&c).await;
    assert!(all[3].contains("does not have this conversation"), "{all:?}");
    assert_eq!(all[4], "hello");
}

#[tokio::test(flavor = "multi_thread")]
async fn what_went_wrong_is_said_and_the_queue_is_kept() {
    let deck = deck();
    let c = deck.start("die");
    assert_eq!(rest(&c).await, ["> die", "! out of memory"]);
    assert_eq!(state(&c), SessionState::Error);
    c.send("limit".into(), false).unwrap();
    c.send("next".into(), false).unwrap();
    assert_eq!(rest(&c).await.last().unwrap(), "! Out of budget");
    assert!(lock(&c.state).meta.held);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_removed_conversation_leaves_nothing() {
    let deck = deck();
    let c = deck.start("hang");
    until(&c, "the turn", |h, _| h.activity == Some(Activity::Thinking)).await;
    let waiting = { let c = c.clone(); tokio::spawn(async move { loop { if let Err(e) = c.read(u64::MAX - 1).await { return e.code; } } }) };
    let (all, id) = (deck.all.clone(), c.session());
    tokio::task::spawn_blocking(move || all.remove(&id)).await.unwrap().unwrap();
    assert_eq!(waiting.await.unwrap(), Code::NoSession);
    assert!(c.send("more".into(), false).is_err());
    c.with(|st| st.meta.title = "back".into());
    assert!(deck.all.list().is_empty());
    let left = std::fs::read_dir(lock(&deck.all.all).get("x").map_or(deck.dir.path().join("conversations"), |_| unreachable!())).unwrap();
    assert_eq!(left.flatten().filter(|f| f.path().is_file()).count(), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_daemon_that_makes_way_takes_no_more_work() {
    let deck = deck();
    let c = deck.start("one");
    rest(&c).await;
    assert!(deck.all.close_if_idle());
    assert!(c.send("two".into(), false).is_err());
    assert!(deck.all.start(None, "x".into()).is_err());
    deck.all.resume();
    c.send("two".into(), false).unwrap();
}
