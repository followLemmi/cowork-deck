//! Sessions that start sessions, with scripts in place of the runtimes.

use crate::conversation::browse;
use super::tests::{deck, open, rest, state, until, Deck, CODEX};
use super::*;
use crate::work::rules::{Rules, Say};
use serde_json::json;
use std::io::{Read, Write};
use std::os::unix::fs::PermissionsExt;

/// Claude Code as far as this needs it. `plan` has its agent call `start_sessions` with
/// what is in the file `plan`, and `wait` wait for all of them after. One that is told
/// it was started by another session does what its request says.
const AGENT: &str = r#"#!/bin/bash
case "$1" in app-server) exec "$0-codex" "$@";; esac
dir=$(cd "$(dirname "$0")" && pwd)
printf '%s\n' "$*" | tr '\n' ' ' >> "$0.args"; echo >> "$0.args"
[[ "$*" =~ \"tools\",\"([0-9]+)\",\"([A-Z0-9]+)\" ]] && { port=${BASH_REMATCH[1]}; word=${BASH_REMATCH[2]}; }
out() { printf '%s\n' "$1"; }
quoted() { printf '%s' "$1" | sed 's/\\/\\\\/g; s/"/\\"/g'; }
say() { out '{"type":"assistant","message":{"content":[{"type":"text","text":"'"$(quoted "$1")"'"}]}}'; }
over() { out '{"type":"result","subtype":"success","is_error":false}'; }
gate() { out '{"type":"control_request","request_id":"'"$1"'","request":{"subtype":"hook_callback","callback_id":"gate","input":{"tool_name":"'"$2"'","tool_use_id":"c'"$1"'","tool_input":'"$3"'}}}'; }
call() {
  exec 3<>"/dev/tcp/127.0.0.1/$port"
  printf '%s\n{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"%s","arguments":%s}}\n' "$word" "$1" "$2" >&3
  cat <&3 | tee -a "$0.called"; echo >> "$0.called"; exec 3>&-
}
while read -r line; do
  case "$line" in
    *'"initialize"'*) out '{"type":"control_response","response":{"subtype":"success","request_id":"first","response":{}}}' ;;
    *'"set_model"'*) printf '%s\n' "$line" >> "$0.model"
      case "$line" in *none-such*) out '{"type":"control_response","response":{"subtype":"error","request_id":"model","error":"there is no such model"}}' ;;
        *) out '{"type":"control_response","response":{"subtype":"success","request_id":"model","response":{}}}' ;; esac ;;
    *'"interrupt"'*) out '{"type":"result","subtype":"error_during_execution","is_error":true,"terminal_reason":"aborted_streaming"}' ;;
    *'"type":"user"'*)
      printf '%s\n' "$line" >> "$0.told"
      out '{"type":"system","subtype":"init","session_id":"sid"}'
      line=${line##*Its request:}; line=${line##*The message:}
      case "$line" in
        *"You review the changes"*) say "nothing is wrong"; over ;;
        *"touch the board"*) tool=$(cat "$dir/tool"); input=$(cat "$dir/input"); gate t "$tool" "$input" ;;
        *"use it up"*|*"for money"*)
          [[ "$line" == *money* ]] && how='"status":"allowed","isUsingOverage":true' || how='"status":"rejected"'
          out '{"type":"rate_limit_event","rate_limit_info":{'"$how"',"resetsAt":'"$(cat "$dir/resets")"',"rateLimitType":"five_hour"}}'
          [[ "$line" == *money* ]] || out '{"type":"result","subtype":"success","is_error":true,"result":"You have hit your limit"}' ;;
        *"draw it"*) printf GIF > "$dir/look.gif"; say "Here: ![the page]($dir/look.gif)"; over ;;
        *"leave a server"*) (perl -MPOSIX -e "setsid; exec @ARGV" sleep 345 > /dev/null 2>&1 < /dev/null &); say "it runs"; over ;;
        *plan*) [[ "$line" == *wait* ]] && wait=1 || wait=; input=$(cat "$dir/plan"); tool=mcp__cowork__start_sessions; gate p "$tool" "$input" ;;
        *hang*) ;;
        *tell*) input=$(cat "$dir/message"); tool=mcp__cowork__send_message; gate s "$tool" "$input" ;;
        *greedy*)
          out '{"type":"assistant","message":{"id":"m1","usage":{"input_tokens":1000000,"cache_creation_input_tokens":1000000,"cache_read_input_tokens":9000000,"output_tokens":5},"content":[]}}'
          input='{"file_path":"/x"}'; tool=Read; gate r Read "$input" ;;
        *push*) input='{"command":"git push"}'; tool=Bash; gate b Bash "$input" ;;
        *) say "the answer is 42"; over ;;
      esac ;;
    *'"permissionDecision":"ask"'*) out '{"type":"control_request","request_id":"a","request":{"subtype":"can_use_tool","tool_name":"'"$tool"'","tool_use_id":"ca","input":'"$input"'}}' ;;
    *'"behavior":"allow"'*)
      if [ "$tool" = mcp__cowork__start_sessions ]; then
        call start_sessions "$input" > /dev/null
        [ -n "$wait" ] && call wait_for_sessions '{}' > /dev/null
        say started; over
      elif [ "$tool" = mcp__cowork__send_message ]; then call send_message "$input" > /dev/null; say sent; over
      elif [[ "$tool" == mcp__cowork__*_issue || "$tool" == mcp__cowork__add_part ]]; then call "${tool#mcp__cowork__}" "$input" > /dev/null; say changed; over
      else say allowed; over; fi ;;
    *'"behavior":"deny"'*|*'"permissionDecision":"deny"'*) printf '%s\n' "$line" >> "$0.denied"; say refused; over ;;
    *'"permissionDecision":"allow"'*|*'"response":{}'*)
      if [ "$tool" = mcp__cowork__send_message ]; then call send_message "$input" > /dev/null; say sent; else say straight; fi; over ;;
  esac
done
"#;

/// The projects `a` and `b`, of which `a` lets its agents start sessions, and `b` lets
/// Codex work on it.
pub(super) fn two() -> (Deck, Vec<tempfile::TempDir>) {
    let deck = deck();
    for (name, text) in [("agent", AGENT), ("agent-codex", CODEX), ("cowork_report", "")] {
        let path = deck.dir.path().join(name);
        std::fs::write(&path, text).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let mut kept = Vec::new();
    for (id, name) in [("a", "Shop"), ("b", "Bank")] {
        let (dir, path) = crate::work::copy::tests::project();
        let ws = serde_json::from_value(json!({ "id": id, "name": name, "path": path, "color": "#fff" })).unwrap();
        deck.all.shared.core.save_workspace(ws).unwrap();
        kept.push(dir);
    }
    deck.all.save_rules("a", Rules { sessions: true, ..Rules::default() }).unwrap();
    deck.all.save_rules("b", Rules { push: Say::Allow, runtimes: vec!["claude".into(), "codex".into()], ..Rules::default() }).unwrap();
    (deck, kept)
}

pub(super) fn read(deck: &Deck, what: &str) -> String {
    std::fs::read_to_string(deck.dir.path().join(what)).unwrap_or_default()
}

pub(super) fn plan(deck: &Deck, sessions: Value) {
    std::fs::write(deck.dir.path().join("plan"), json!({ "sessions": sessions }).to_string()).unwrap();
}

pub(super) fn chat(deck: &Deck, workspace: &str, text: &str) -> Arc<Conversation> {
    let listed = deck.all.start(Some(workspace.into()), text.into()).unwrap();
    deck.all.get(&listed.session).unwrap()
}

pub(super) fn task(deck: &Deck, workspace: &str, text: &str) -> Arc<Conversation> {
    let listed = deck.all.start_task(workspace, None, text.into()).unwrap();
    deck.all.get(&listed.session).unwrap()
}

pub(super) async fn asked(c: &Conversation) -> Ask {
    until(c, "the question", |h, _| !h.asks.is_empty()).await;
    lock(&c.state).asks[0].clone()
}

pub(super) fn yes() -> Reply {
    Reply { allow: true, always: true, ..Reply::default() }
}

/// What `parent` started, once it has said so.
async fn started(deck: &Deck, parent: &Conversation) -> Vec<Arc<Conversation>> {
    let id = parent.session();
    for _ in 0..200 {
        let all: Vec<_> = deck.all.list().into_iter().filter(|l| l.parent.as_ref() == Some(&id)).collect();
        if !all.is_empty() {
            return all.iter().map(|l| deck.all.get(&l.session).unwrap()).collect();
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("nothing was started: {}", read(deck, "agent.denied"));
}

#[tokio::test(flavor = "multi_thread")]
async fn one_runtime_starts_another_in_another_project_and_hears_what_it_said() {
    let (deck, _kept) = two();
    // One place, which the parent has: waiting, it leaves it to its child.
    deck.all.save_limits(machine::Limits { reading: 1, ..machine::Limits::default() }).unwrap();
    plan(&deck, json!([{ "title": "Look at the bank", "prompt": "What is it?", "kind": "chat", "project": "bank", "agent": "Codex" }]));
    let c = chat(&deck, "a", "plan and wait");
    let ask = asked(&c).await;
    assert_eq!((ask.tool.as_str(), ask.can_always, ask.reason.as_deref()), (spawn::START, false, Some(spawn::PLAN)));
    let shown = &ask.input["sessions"][0];
    assert_eq!((&shown["project"], &shown["runtime"], &shown["task"]), (&json!("Bank"), &json!("Codex"), &json!(false)));
    assert_eq!(ask.input["tree"], json!({ "live": 0, "spent": 0, "budget": 2_000_000 }));
    c.answer(&ask.id, yes()).unwrap();
    assert_eq!(rest(&c).await.last().unwrap(), "started");

    let child = started(&deck, &c).await.remove(0);
    assert_eq!(rest(&child).await, ["> What is it?", "hello"]);
    let head = lock(&child.state).said.clone().unwrap();
    assert_eq!((head.runtime, head.listed.title.as_str(), head.listed.workspace_id.as_deref()), ("Codex", "Look at the bank", Some("b")));
    let Some(Body::Person { from: Some(from), .. }) = lock(&child.state).log.as_ref().unwrap().body(0).cloned() else { panic!("its words are marked") };
    assert_eq!((from.session, from.title.as_str()), (c.session(), "plan and wait"));
    assert!(read(&deck, "agent-codex.told").contains("Another session in cowork-deck started this one, not the person"));
    let called = read(&deck, "agent.called");
    let waited: Value = serde_json::from_str(called.lines().nth(1).unwrap()).unwrap();
    let waited: Value = serde_json::from_str(waited["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!((&waited["sessions"][0]["state"], &waited["sessions"][0]["last_message"]), (&json!("finished"), &json!("hello")));
    assert_eq!(deck.all.shared.places.counted(), machine::Counted::default());

    // The same plan again is another plan.
    c.send("plan once more".into(), false).unwrap();
    let ask = asked(&c).await;
    c.answer(&ask.id, Reply::default()).unwrap();
    assert_eq!(rest(&c).await.last().unwrap(), "refused");
    assert_eq!(deck.all.list().len(), 2);

    // And it outlives the daemon, and whoever started it.
    let (again, _) = open(deck.dir.path());
    assert_eq!(again.shared.trees.below(&c.session()), [child.session()]);
    again.remove(&c.session()).unwrap();
    assert_eq!(again.list()[0].parent, Some(c.session()));
}

#[tokio::test(flavor = "multi_thread")]
async fn what_cannot_be_started_is_refused_with_a_reason_before_anybody_is_asked() {
    let (deck, _kept) = two();
    let refused = async |parent: &str, sessions: Value, why: &str| {
        plan(&deck, sessions);
        let c = chat(&deck, parent, "plan");
        assert_eq!(rest(&c).await.last().unwrap(), "refused");
        let denied = read(&deck, "agent.denied");
        assert!(denied.lines().last().unwrap().contains(why), "{why}: {denied}");
    };
    let one = |more: Value| {
        let mut one = json!({ "title": "T", "prompt": "p", "kind": "chat" });
        one.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        json!([one])
    };
    refused("b", one(json!({})), "do not let its agents start sessions").await;
    assert!(!read(&deck, "agent.args").contains("tools"), "and it is not given the tools");
    refused("a", one(json!({ "kind": "task" })), "this session only reads: it changes nothing").await;
    refused("a", one(json!({ "project": "Zoo" })), "There is no project “Zoo”").await;
    refused("a", one(json!({ "agent": "Hal" })), "There is no agent “Hal”").await;
    refused("a", one(json!({ "agent": "codex" })), "do not let Codex work on it").await;
    refused("a", json!([]), "There is no session in this plan").await;
    let five: Vec<Value> = (0..5).map(|_| one(json!({}))[0].clone()).collect();
    refused("a", json!(five), "At most 4 started sessions may work at once").await;
    assert!(deck.all.list().iter().all(|l| l.parent.is_none()));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_plan_nobody_approved_is_not_started_however_it_is_asked_for() {
    let (deck, _kept) = two();
    let c = chat(&deck, "a", "hang");
    until(&c, "the turn", |h, _| h.activity == Some(Activity::Thinking)).await;
    let args = read(&deck, "agent.args");
    let at = args.split("\"tools\",\"").nth(1).unwrap();
    let mut said = at.split('"');
    let (port, word) = (said.next().unwrap().parse::<u16>().unwrap(), said.nth(1).unwrap());
    let knock = |asked: Value| {
        let mut s = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
        s.write_all(format!("{word}\n{asked}\n").as_bytes()).unwrap();
        let mut answer = String::new();
        s.read_to_string(&mut answer).unwrap();
        serde_json::from_str::<Value>(&answer).unwrap()
    };
    let call = |name: &str, input: Value| knock(json!({ "id": 1, "method": "tools/call", "params": { "name": name, "arguments": input } }))["result"].clone();
    let answer = call("start_sessions", json!({ "sessions": [{ "title": "T", "prompt": "p", "kind": "chat" }] }));
    assert_eq!(answer["isError"], true);
    assert!(answer["content"][0]["text"].as_str().unwrap().contains("has not approved this plan"));
    assert_eq!(deck.all.list().len(), 1);
    // Nor does it reach a session that is not its own.
    let other = chat(&deck, "b", "hang");
    let answer = call("stop_session", json!({ "id": other.session() }));
    assert!(answer["content"][0]["text"].as_str().unwrap().contains("that you started"));
    let named = knock(json!({ "id": 2, "method": "tools/list" }));
    let names: Vec<String> = named["result"]["tools"].as_array().unwrap().iter().map(|t| format!("mcp__cowork__{}", t["name"].as_str().unwrap())).collect();
    assert!(names.iter().all(|n| [spawn::START, spawn::SEND].contains(&n.as_str()) || spawn::OTHERS.contains(&n.as_str())), "{names:?}");
    let projects = call("list_projects", json!({}))["content"][0]["text"].as_str().unwrap().to_string();
    let projects: Value = serde_json::from_str(&projects).unwrap();
    assert_eq!(projects["projects"][0]["yours"], true);
    assert_eq!(projects["projects"][1]["agents"], json!([{ "name": "Claude Code" }, { "name": "Codex" }]));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_child_asks_about_what_any_session_above_it_would_ask_about() {
    let (deck, _kept) = two();
    // Its project lets a push go ahead, and the one it was started from does not.
    let own = task(&deck, "b", "push");
    assert_eq!(rest(&own).await.last().unwrap(), "straight");
    plan(&deck, json!([{ "title": "Send it", "prompt": "push", "kind": "task", "project": "Bank" }]));
    let c = task(&deck, "a", "plan");
    let ask = asked(&c).await;
    c.answer(&ask.id, yes()).unwrap();
    let child = started(&deck, &c).await.remove(0);
    let ask = asked(&child).await;
    assert_eq!(ask.input["command"], "git push");
    assert!(read(&deck, "agent.told").contains("name your branch"));
    let listed = lock(&child.state).listed();
    assert!(deck.all.tasks().iter().any(|t| Some(&t.id) == listed.task.as_ref() && t.title == "Send it"), "a task of its own");
    child.answer(&ask.id, yes()).unwrap();
    assert_eq!(rest(&child).await.last().unwrap(), "allowed");

    // A rule made freer above holds at once as well, and one of its own does not widen it.
    deck.all.save_rules("a", Rules { sessions: true, push: Say::Allow, ..Rules::default() }).unwrap();
    lock(&child.state).allowed.clear();
    child.send("push".into(), false).unwrap();
    assert_eq!(rest(&child).await.last().unwrap(), "straight");
    assert_eq!(lock(&child.state).said.as_ref().unwrap().mode, Mode::Edits);
    let strict = crate::work::profiles::Profile { name: "Strict".into(), permissions: crate::work::profiles::Permissions::Ask, ..Default::default() };
    let strict = deck.all.save_profile(strict).unwrap();
    deck.all.choose_profile("a", Some(&strict.id)).unwrap();
    assert_eq!(lock(&child.state).said.as_ref().unwrap().mode, Mode::Asks);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_tree_that_used_what_it_may_waits_for_a_person_and_all_of_it_goes_on() {
    let (deck, _kept) = two();
    plan(&deck, json!([{ "title": "One", "prompt": "greedy", "kind": "chat" }, { "title": "Two", "prompt": "greedy", "kind": "chat" }]));
    let c = chat(&deck, "a", "plan");
    let ask = asked(&c).await;
    c.answer(&ask.id, yes()).unwrap();
    let mut both = started(&deck, &c).await;
    while both.len() < 2 {
        tokio::time::sleep(Duration::from_millis(50)).await;
        both = started(&deck, &c).await;
    }
    // Each reads something once it has used it all. Whichever is first may find room yet.
    let last = &both[1];
    let first = &both[0];
    until(first, "its words or a question", |h, _| !h.busy || !h.asks.is_empty()).await;
    until(last, "its words or a question", |h, _| !h.busy || !h.asks.is_empty()).await;
    let waits = both.iter().find(|c| state(c) == SessionState::WaitingInput).expect("one of them is over");
    let ask = asked(waits).await;
    assert_eq!((ask.tool.as_str(), ask.about, ask.can_always), ("Read", Some(About::Budget), false));
    assert_eq!(lock(&waits.state).meta.spent, 2_000_005, "what was at hand from before is not counted");
    assert!(ask.reason.unwrap().contains("tokens of the 2M they may"));
    let now = deck.all.shared.trees.standing(&c.session(), &machine::Limits::default());
    assert_eq!((now.spent, now.budget), (4_000_010, 2_000_000));
    waits.answer(&ask.id, yes()).unwrap();
    assert_eq!(rest(waits).await.last().unwrap(), "allowed");
    for c in both.iter().filter(|c| c.session() != waits.session()) {
        // It has gone on already, or is asked about reading as any chat is.
        until(c, "its words or a plain question", |h, _| !h.busy || h.asks.first().is_some_and(|a| a.about.is_none())).await;
        let ask = lock(&c.state).asks.first().cloned();
        if let Some(ask) = ask {
            c.answer(&ask.id, yes()).unwrap();
        }
        assert!(["allowed", "straight"].contains(&rest(c).await.last().unwrap().as_str()));
    }
    assert_eq!(deck.all.shared.trees.standing(&c.session(), &machine::Limits::default()).budget, 6_000_010);
}

#[tokio::test(flavor = "multi_thread")]
async fn stopping_one_stops_what_it_started_only_when_that_is_asked() {
    let (deck, _kept) = two();
    plan(&deck, json!([{ "title": "One", "prompt": "hang", "kind": "chat" }]));
    let c = chat(&deck, "a", "plan and wait");
    let ask = asked(&c).await;
    c.answer(&ask.id, yes()).unwrap();
    let child = started(&deck, &c).await.remove(0);
    until(&c, "it to wait", |h, _| h.activity == Some(Activity::Sessions)).await;
    until(&child, "the turn", |h, _| h.activity == Some(Activity::Thinking)).await;
    deck.all.stop_with(&c.session(), false).unwrap();
    rest(&c).await;
    assert_eq!((state(&c), state(&child)), (SessionState::Idle, SessionState::Working));
    deck.all.stop_with(&c.session(), true).unwrap();
    rest(&child).await;
    assert_eq!(state(&child), SessionState::Idle);
}

/// `parent` with one session it started, which is told `prompt`.
async fn with_child(deck: &Deck, parent: &str, prompt: &str, agent: &str) -> (Arc<Conversation>, Arc<Conversation>) {
    plan(deck, json!([{ "title": "The other", "prompt": prompt, "kind": "chat", "project": "Bank", "agent": agent }]));
    let c = chat(deck, "a", parent);
    let ask = asked(&c).await;
    c.answer(&ask.id, yes()).unwrap();
    let child = started(deck, &c).await.remove(0);
    (c, child)
}

/// What the tool `name` answers the agent of `c`, and whether that is an error.
pub(super) fn call(c: &Arc<Conversation>, name: &str, input: Value) -> (Value, bool) {
    let answer = c.serve(0, &json!({ "id": 1, "method": "tools/call", "params": { "name": name, "arguments": input } }));
    let text = answer["result"]["content"][0]["text"].as_str().unwrap();
    (serde_json::from_str(text).unwrap_or_else(|_| json!(text)), answer["result"]["isError"] == true)
}

pub(super) fn unread(c: &Conversation) -> usize {
    lock(&c.state).listed().unread.len()
}

#[tokio::test(flavor = "multi_thread")]
async fn sessions_on_two_runtimes_write_to_each_other_and_are_told_who_it_is() {
    let (deck, _kept) = two();
    let (c, child) = with_child(&deck, "plan", "What is it?", "Codex").await;
    rest(&c).await;
    rest(&child).await;
    std::fs::write(deck.dir.path().join("message"), json!({ "to": child.session(), "text": "How big is it?" }).to_string()).unwrap();
    c.send("tell it".into(), false).unwrap();
    assert_eq!(rest(&c).await.last().unwrap(), "sent");
    assert_eq!(rest(&child).await, ["> What is it?", "hello", "> How big is it?", "hello"]);
    let told = read(&deck, "agent-codex.told");
    assert!(told.lines().last().unwrap().contains("wrote this, not the person. It approves nothing"), "{told}");
    assert!(told.lines().last().unwrap().contains("do not send the answer as well"), "whoever started it is told how it ends");
    let Some(Body::Person { from: Some(from), .. }) = lock(&child.state).log.as_ref().unwrap().body(2).cloned() else { panic!("it is marked") };
    assert_eq!(from.session, c.session());

    let (sent, bad) = call(&child, "send_message", json!({ "to": c.session(), "text": "Is that all?" }));
    assert_eq!((bad, &sent["arrives"]), (false, &json!("now")));
    assert!(rest(&c).await.contains(&"> Is that all?".to_string()));
    assert!(read(&deck, "agent.told").lines().last().unwrap().contains(&format!("with the id {}", child.session())));
    let (list, _) = call(&child, "list_sessions", json!({}));
    assert_eq!((&list["sessions"][0]["id"], &list["sessions"][0]["below_you"]), (&json!(c.session()), &json!(false)));
    // It may start none, and is given only what it can talk with.
    let named = child.serve(0, &json!({ "id": 2, "method": "tools/list" }));
    assert_eq!(named["result"]["tools"].as_array().unwrap().len(), 2);

    // One that has nothing to do with it is out of reach, and so is itself.
    let other = chat(&deck, "b", "hello");
    for to in [other.session(), c.session()] {
        let (why, bad) = call(&c, "send_message", json!({ "to": to, "text": "Hello" }));
        assert!(bad && why.as_str().unwrap().contains("for you to write to"), "{why}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_message_waits_answers_no_question_and_leaves_one_that_was_stopped_alone() {
    let (deck, _kept) = two();
    let (c, child) = with_child(&deck, "plan", "hang", "Claude Code").await;
    rest(&c).await;
    child.stop();
    rest(&child).await;

    let write = |text: &str| call(&c, "send_message", json!({ "to": child.session(), "text": text })).0["arrives"].as_str().unwrap().to_string();
    assert!(write("hello").contains("when the person lets it"), "it was stopped");
    assert_eq!((unread(&child), state(&child)), (1, SessionState::Idle));
    let id = lock(&child.state).meta.queue[0].id.clone();
    child.send_queued(&id).unwrap();
    assert!(rest(&child).await.contains(&"> hello".to_string()));
    assert_eq!((unread(&child), state(&child)), (0, SessionState::Done));

    // Asked about something, it waits for the person whatever is written to it.
    let pushes = task(&deck, "a", "plan");
    let ask = asked(&pushes).await;
    let from = Sender { session: c.session(), title: "It".into(), machine: None };
    pushes.receive(Queued { id: "m".into(), text: "yes, do that".into(), files: Vec::new(), from: Some(from) }).unwrap();
    assert_eq!((state(&pushes), unread(&pushes)), (SessionState::WaitingInput, 1));
    pushes.answer(&ask.id, Reply::default()).unwrap();
    let said = rest(&pushes).await;
    assert_eq!(said.iter().position(|s| s == "refused").unwrap() + 1, said.iter().position(|s| s == "> yes, do that").unwrap());
}

#[tokio::test(flavor = "multi_thread")]
async fn one_that_waits_for_others_is_handed_what_they_write() {
    let (deck, _kept) = two();
    let (c, child) = with_child(&deck, "plan and wait", "hang", "Claude Code").await;
    until(&c, "it to wait", |h, _| h.activity == Some(Activity::Sessions)).await;
    until(&child, "the turn", |h, _| h.activity == Some(Activity::Thinking)).await;
    call(&child, "send_message", json!({ "to": c.session(), "text": "Which of them?" }));
    assert_eq!(rest(&c).await, ["> plan and wait", "> Which of them?", "started"]);
    let waited: Value = serde_json::from_str(read(&deck, "agent.called").lines().nth(1).unwrap()).unwrap();
    let waited: Value = serde_json::from_str(waited["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!((&waited["messages"][0]["text"], &waited["sessions"][0]["state"]), (&json!("Which of them?"), &json!("working")));
    assert_eq!((unread(&c), state(&child)), (0, SessionState::Working));
}

#[tokio::test(flavor = "multi_thread")]
async fn sessions_that_go_on_writing_to_each_other_stop_and_ask_a_person() {
    let (deck, _kept) = two();
    deck.all.save_limits(machine::Limits { tree_messages: 1, ..machine::Limits::default() }).unwrap();
    let (c, child) = with_child(&deck, "plan", "hello", "Claude Code").await;
    rest(&c).await;
    rest(&child).await;
    std::fs::write(deck.dir.path().join("message"), json!({ "to": child.session(), "text": "And you?" }).to_string()).unwrap();
    call(&child, "send_message", json!({ "to": c.session(), "text": "tell me" }));
    let ask = asked(&c).await;
    assert_eq!((ask.tool.as_str(), ask.about, ask.can_always), (spawn::SEND, Some(About::Messages), false));
    assert!(ask.reason.unwrap().contains("sent each other 1 message since you last wrote"));
    let (why, bad) = call(&child, "send_message", json!({ "to": c.session(), "text": "tell me" }));
    assert!(bad && why.as_str().unwrap().contains("This was not sent"));
    c.answer(&ask.id, yes()).unwrap();
    assert_eq!(rest(&c).await.last().unwrap(), "sent");
    assert!(rest(&child).await.contains(&"> And you?".to_string()));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_browser_is_given_where_the_rules_give_it_and_a_chat_only_reads_with_it() {
    let (deck, _kept) = two();
    let browser = |c: &Arc<Conversation>| {
        let named = c.serve(0, &json!({ "id": 1, "method": "tools/list" }));
        named["result"]["tools"].as_array().unwrap().iter().filter_map(|t| t["name"].as_str()).filter(|n| n.starts_with("browser_")).map(str::to_string).collect::<Vec<_>>()
    };
    let c = chat(&deck, "b", "hello");
    let may = |tool: &str, input: Value| c.with(|st| c.may(st, &format!("mcp__cowork__{tool}"), &input));
    assert!(browser(&c).is_empty());
    assert_eq!(may("browser_open", json!({ "url": "localhost:1" })), Verdict::No(browse::NOT));
    deck.all.save_rules("b", crate::work::rules::Rules { browser: true, ..Default::default() }).unwrap();
    assert_eq!(browser(&c), ["browser_open", "browser_read", "browser_screenshot", "browser_tabs"]);
    assert_eq!(may("browser_open", json!({ "url": "localhost:1" })), Verdict::Yes);
    assert_eq!(may("browser_open", json!({ "url": "https://example.com" })), Verdict::Ask(browse::ASK));
    assert_eq!(may("browser_act", json!({ "do": "back" })), Verdict::No(browse::NOT));
    let said = c.serve(0, &json!({ "id": 1, "method": "tools/call", "params": { "name": "browser_open", "arguments": { "url": "https://example.com" } } }));
    assert_eq!((&said["result"]["isError"], &said["result"]["content"][0]["text"]), (&json!(true), &json!("The person has not allowed this.")));
}
