//! Whole conversations, with a script in place of Claude Code.

use super::*;
use crate::core::Host;
use crate::events::recording::Recorder;
use crate::work::recipe::Recipe;
use std::path::Path;
use std::os::unix::fs::PermissionsExt;

/// Speaks just enough of the protocol. What it is told decides what it does, and it
/// writes down how it was started.
const AGENT: &str = r#"#!/bin/sh
{ printf '%s' "$*" | tr '\n' ' '; echo; } >> "$0.args"
printf 'url=%s key=%s extra=%s\n' "$ANTHROPIC_BASE_URL" "$ANTHROPIC_API_KEY" "$EXTRA" >> "$0.env"
out() { printf '%s\n' "$1"; }
say() { out '{"type":"assistant","message":{"content":[{"type":"text","text":"'"$1"'"}]}}'; }
over() { out '{"type":"result","subtype":"success","is_error":false}'; }
case "$*" in *"--resume lost"*) out '{"type":"result","subtype":"error_during_execution","is_error":true,"errors":["No conversation found with session ID: lost"]}'; exit 1;; esac
while read -r line; do
  case "$line" in
    *'"initialize"'*)
      out '{"type":"control_response","response":{"subtype":"success","request_id":"first","response":{}}}' ;;
    *'"interrupt"'*) out '{"type":"result","subtype":"error_during_execution","is_error":true,"terminal_reason":"aborted_streaming"}' ;;
    *'"g5"'*'"permissionDecision":"allow"'*)
      out '{"type":"control_request","request_id":"r5","request":{"subtype":"hook_callback","callback_id":"ran","input":{"tool_name":"Bash","tool_use_id":"t5","tool_response":{"stdout":"41 passed","stderr":""}}}}'
      say ran; over ;;
    *'"g7"'*'"permissionDecision":"ask"'*'cowork-deck.task='*'--memory 4g --cpus 2'*) say 'limited and asked'; over ;;
    *'"behavior":"allow"'*) say allowed; over ;;
    *'"behavior":"deny"'*) say refused; over ;;
    *'"permissionDecision":"deny"'*'another agent ran'*|*'"permissionDecision":"deny"'*'Another agent ran'*) say answered; over ;;
    *'"permissionDecision":"deny"'*) say gated; over ;;
    *'"permissionDecision":"allow"'*) say straight; over ;;
    *'"permissionDecision":"ask"'*) say 'to be asked'; over ;;
    *'"type":"user"'*)
      printf '%s\n' "$line" >> "$0.told"
      out '{"type":"system","subtype":"init","session_id":"sid"}'
      case "$line" in
        *'You review the changes'*)
          case "$line" in
            *aim-hang*) ;;
            *aim-mute*) say 'It is fine.'; over ;;
            *aim-serious*) say 'Look:\n```findings\n[{\"path\":\"shared.txt\",\"line\":1,\"serious\":true,\"text\":\"It is wrong.\"},{\"path\":\"shared.txt\",\"line\":1,\"text\":\"It is odd.\"}]\n```'; over ;;
            *) say '```findings\n[]\n```'; over ;;
          esac ;;
        *'ran the review'*)
          printf 'right\n' > shared.txt
          git add -A && git -c user.name=t -c user.email=t@t commit -q -m fixed >/dev/null 2>&1
          say fixed; over ;;
        *subheavy*) out '{"type":"control_request","request_id":"g6","request":{"subtype":"hook_callback","callback_id":"gate","input":{"tool_name":"Bash","tool_use_id":"t6","agent_id":"a1","tool_input":{"command":"npm test"}}}}' ;;
        *container*) out '{"type":"control_request","request_id":"g7","request":{"subtype":"hook_callback","callback_id":"gate","input":{"tool_name":"Bash","tool_use_id":"t7","tool_input":{"command":"docker run --rm alpine true"}}}}' ;;
        *heavy*) out '{"type":"control_request","request_id":"g5","request":{"subtype":"hook_callback","callback_id":"gate","input":{"tool_name":"Bash","tool_use_id":"t5","tool_input":{"command":"npm test"}}}}' ;;
        *'<chat>'*|*'<issue '*|*'<conversation>'*) say hello; over ;;
        *conflict*)
          b=$(printf '%s' "$line" | sed -n 's/.*Merge `\([^`]*\)`.*/\1/p')
          g() { git -c user.name=t -c user.email=t@t "$@" >/dev/null 2>&1; }
          g merge -q "$b"; printf 'both\n' > shared.txt; g add -A; g commit -q -m settled
          say settled; over ;;
        *write-*)
          w=$(printf '%s' "$line" | sed -n 's/.*write-\([a-z]*\).*/\1/p')
          printf '%s\n' "$w" > "$w.txt"; printf '%s\n' "$w" > shared.txt
          git add -A && git -c user.name=t -c user.email=t@t commit -q -m "$w" >/dev/null 2>&1
          say wrote; over ;;
        *hang*) ;;
        *deaf*) trap '' TERM; while :; do sleep 1; done ;;
        *die*) echo "out of memory" >&2; exit 3 ;;
        *ask*) out '{"type":"control_request","request_id":"a1","request":{"subtype":"can_use_tool","tool_name":"mcp__x__y","input":{"n":1}}}' ;;
        *push*) out '{"type":"control_request","request_id":"g3","request":{"subtype":"hook_callback","callback_id":"gate","input":{"tool_name":"Bash","tool_input":{"command":"git push"}}}}' ;;
        *commit*) out '{"type":"control_request","request_id":"g4","request":{"subtype":"hook_callback","callback_id":"gate","input":{"tool_name":"Bash","tool_input":{"command":"git commit -am x"}}}}' ;;
        *where*) say "$(basename "$PWD")" ; over ;;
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

/// The same of Codex: its app-server, with our hook asked as Codex would ask it.
pub(super) const CODEX: &str = r#"#!/bin/bash
dir=$(cd "$(dirname "$0")" && pwd)
printf '%s\n' "$*" >> "$0.args"
printf 'key=%s\n' "$OPENAI_API_KEY" >> "$0.env"
[[ "$*" =~ gate\ ([0-9]+)\ ([A-Z0-9]+) ]]; port=${BASH_REMATCH[1]}; word=${BASH_REMATCH[2]}
out() { printf '%s\n' "$1"; }
note() { out '{"method":"'"$1"'","params":{"threadId":"T",'"$2"'}}'; }
say() { note item/completed '"item":{"type":"agentMessage","id":"m'"$((++n))"'","text":"'"$1"'"}'; }
over() { note turn/completed '"turn":{"id":"'"$turn"'","status":"'"${1:-completed}"'"}'; }
# What our hook says about a call.
gate() {
  exec 3<>"/dev/tcp/127.0.0.1/$port"
  printf '%s\n{"tool_name":"%s","tool_input":%s,"tool_use_id":"%s","cwd":"%s"}\n' "$word" "$1" "$2" "$3" "$PWD" >&3
  answer=$(cat <&3); exec 3>&-
  printf '%s\n' "$answer" >> "$0.gate"
  case "$answer" in
    *'"deny"'*) note hook/completed '"run":{"id":"pre-tool-use:0:'"$3"'","status":"blocked","entries":[{"kind":"feedback","text":"no"}]}'; return 1;;
    '') return 1;;
  esac
}
ran() { note "item/$1" '"item":{"type":"commandExecution","id":"'"$2"'","command":"x","source":"agent","status":"'"$3"'","exitCode":0,"aggregatedOutput":"41 passed"}'; }
bash_it() {
  if gate Bash '{"command":"'"$2"'"}' "$1"; then
    ran started "$1" inProgress
    out '{"id":7,"method":"item/commandExecution/requestApproval","params":{"threadId":"T","itemId":"'"$1"'"}}'
    read -r line; case "$line" in *'"accept"'*) ran completed "$1" completed; say ran;; *) say declined;; esac
  else say refused; fi
  over
}
while read -r line; do
  case "$line" in
    *'"initialize"'*) out '{"id":"initialize","result":{}}' ;;
    *'"hooks/list"'*)
      [ -e "$dir/untrusting" ] && { out '{"id":"hooks","result":{"data":[{"hooks":[]}]}}'; continue; }
      out '{"id":"hooks","result":{"data":[{"hooks":[{"key":"k","currentHash":"h","enabled":true,"command":"'"'$dir/cowork_report' gate $port $word"'"}]}]}}' ;;
    *'"thread/resume"'*'"lost"'*) out '{"id":"thread","error":{"code":-32600,"message":"no rollout found for thread id lost"}}' ;;
    *'"thread/'*'"trusted_hash":"h"'*)
      printf '%s\n' "$line" >> "$0.threads"
      note thread/started '"thread":{"id":"T"}'; out '{"id":"thread","result":{"thread":{"id":"T"}}}' ;;
    *'"turn/interrupt"'*) out '{"id":"stop","result":{}}'; over interrupted ;;
    *'"turn/start"'*)
      printf '%s\n' "$line" >> "$0.told"
      turn=t$((++k)); id=$(printf '%s' "$line" | sed 's/.*"id":"\(turn [^"]*\)".*/\1/')
      out '{"id":"'"$id"'","result":{"turn":{"id":"'"$turn"'"}}}'; note turn/started '"turn":{"id":"'"$turn"'"}'
      # Not what the deck puts before the words of another session.
      line=${line##*Its request:}
      case "$line" in
        *hang*) note item/agentMessage/delta '"itemId":"h","delta":"I am"' ;;
        *sneak*) ran started s1 inProgress ;;
        *look*) bash_it c1 'ls' ;;
        *shell*) bash_it c2 'bash -i' ;;
        *remove*) bash_it c3 'rm a' ;;
        *push*) bash_it "p$k" 'git push' ;;
        *container*) bash_it c4 'docker run --rm alpine true' ;;
        *heavy*) bash_it c5 'npm test' ;;
        *patch*)
          gate apply_patch '{"command":"*** Begin Patch\n*** Add File: a.txt\n+x\n*** Update File: /etc/b.txt\n*** End Patch"}' e1 && say wrote || say refused
          over ;;
        *service*)
          gate mcp__x__y '{"n":1}' v1 && {
            note item/started '"item":{"type":"mcpToolCall","id":"v1","server":"x","tool":"y","status":"inProgress"}'
            out '{"id":8,"method":"mcpServer/elicitation/request","params":{"serverName":"x","_meta":{"codex_approval_kind":"mcp_tool_call","tool_name":"y"}}}'
            read -r line; say "$(printf '%s' "$line" | sed 's/.*"action":"\([a-z]*\)".*/\1/')"
          }; over ;;
        *question*)
          out '{"id":9,"method":"item/tool/requestUserInput","params":{"questions":[{"id":"q","header":"H","question":"Which?","options":[{"label":"A","description":""}]}]}}'
          read -r line; case "$line" in *'"q":{"answers":["A"]}'*) say A;; *) say none;; esac; over ;;
        *) say hello; over ;;
      esac ;;
  esac
done
"#;

pub(super) struct Deck {
    pub all: Arc<Conversations>,
    heard: Arc<Recorder>,
    pub dir: tempfile::TempDir,
}

impl Drop for Deck {
    fn drop(&mut self) {
        self.all.stop();
    }
}

pub(super) fn open(dir: &std::path::Path) -> (Arc<Conversations>, Arc<Recorder>) {
    let heard = Arc::new(Recorder::default());
    let reporter_path = dir.join("cowork_report").to_string_lossy().into_owned();
    let host = Host { listener_port: 0, reporter_path, task_bin_path: String::new() };
    let core = Arc::new(Core::new(dir.to_path_buf(), heard.clone(), host));
    let all = Conversations::over(Shared {
        core,
        runtimes: super::runtime::all(),
        disk: Disk::open(dir.join("conversations")),
        tasks: Tasks::open(dir.join("work")),
        goals: crate::work::goals::Goals::open(dir.join("goals")),
        pools: crate::work::pool::Pools::open(dir.join("pools")),
        folders: Mutex::default(),
        queues: crate::work::queues::Queues::open(dir.join("queues.json")),
        advancing: Mutex::new(()),
        tidying: Mutex::new(()),
        moving: Mutex::new(()),
        heavy: super::heavy::Queue::default(),
        limits: super::machine::Settings::open(dir.join("limits.json")),
        roles: crate::work::roles::Roles::open(dir.join("roles.json")),
        budget: super::budget::Budget::open(dir.join("budget.json")),
        commands: commands::Commands::open(dir.join("commands.json")),
        sizes: Default::default(),
        places: super::machine::Places::default(),
        trees: super::tree::Trees::open(dir.join("trees.json")),
        far: super::far::Far::open(dir.join("far.json")),
        all: OnceLock::new(),
        recipes: crate::work::recipe::Recipes::open(dir.join("recipes")),
        rules: crate::work::rules::AllRules::open(dir.join("rules")),
        reviews: crate::work::reviews::AllReviews::open(dir.join("reviews")),
        profiles: crate::work::profiles::Profiles::open(crate::work::profiles::path(dir)),
        browsers: crate::browser::Browsers::open(dir.join("browser"), |_| {}),
        copies: super::talks::Copies::default(),
        listed: Box::new(|| {}),
        closed: AtomicBool::new(false),
        program: Some(dir.join("agent").to_string_lossy().into_owned()),
    });
    (all, heard)
}

pub(super) fn deck() -> Deck {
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
pub(super) async fn until(c: &Conversation, what: &str, there: impl Fn(&Head, &[String]) -> bool) -> Vec<String> {
    let (mut items, mut since) = (std::collections::BTreeMap::new(), 0);
    tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            let update = c.read(since).await.unwrap();
            since = update.rev;
            for i in update.items {
                let short = match i.body {
                    Body::Person { text, .. } => format!("> {text}"),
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

pub(super) async fn rest(c: &Conversation) -> Vec<String> {
    until(c, "the agent to finish", |h, _| !h.busy).await
}

pub(super) fn state(c: &Conversation) -> SessionState {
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
async fn a_session_of_the_terminal_window_goes_on_as_a_chat() {
    let (deck, _dir, shop) = Deck::with_project();
    let store = |f: &dyn Fn(&crate::store::Store)| f(&deck.all.shared.core.store());
    let entry = |id: &str, more: serde_json::Value| {
        let mut e = serde_json::json!({ "sessionId": id, "cwd": shop, "name": "session · Shop", "nameKind": "placeholder", "workspaceId": "w" });
        e.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        serde_json::from_value::<crate::model::SessionEntry>(e).unwrap()
    };
    let none = serde_json::json!({});
    store(&|s| {
        s.save_layout("main", &[
            entry("one", serde_json::json!({ "resumeId": "sid0" })), entry("gone", none.clone()),
            entry("other", serde_json::json!({ "cliKind": "codex" })), entry("moved", serde_json::json!({ "cwd": "/no/such", "userName": "Mine" })),
        ]).unwrap();
        s.save_layout("second", &[entry("elsewhere", none.clone())]).unwrap();
        let said = |role: &str, text: &str| serde_json::json!({ "type": role, "message": { "role": role, "content": text } }).to_string();
        let log = [said("user", "This session is being continued from a previous conversation that ran out of context."), said("user", "Почему **так**?"), said("assistant", "Because."), r#"{"type":"ai-title","aiTitle":"Why it is so"}"#.into()].join("\n");
        for id in ["sid0", "other", "moved", "elsewhere"] {
            std::fs::write(s.dir.join(format!("{id}.jsonl")), &log).unwrap();
        }
    });
    let left = || deck.all.older().into_iter().map(|o| (o.session, o.title)).collect::<Vec<_>>();
    let named = |id: &str, title: &str| (id.to_string(), title.to_string());
    let mut all = left();
    all.sort();
    assert_eq!(all, [named("elsewhere", "Why it is so"), named("moved", "Mine"), named("one", "Why it is so")]);

    let listed = deck.all.take_older("one").unwrap();
    let c = deck.all.get(&listed.session).unwrap();
    assert_eq!(listed.workspace_id.as_deref(), Some("w"));
    assert!(deck.starts().is_empty(), "nothing runs until something is said");
    c.send("two".into(), false).unwrap();
    let said = rest(&c).await;
    assert_eq!((said[0].as_str(), said[1].as_str(), said[3].as_str()), ("> Почему **так**?", "Because.", "> two"));
    assert!(deck.starts()[0].contains("--resume sid0"));

    assert!(deck.all.take_older("one").is_err(), "it is not in the terminal window as well");
    assert!(deck.all.take_older("moved").unwrap_err().message.contains("/no/such"));
    deck.all.leave_older("elsewhere").unwrap();
    assert_eq!(left(), [named("moved", "Mine")]);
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

impl Deck {
    /// With a workspace `w` for it.
    fn with_project() -> (Deck, tempfile::TempDir, std::path::PathBuf) {
        let deck = deck();
        let (dir, shop) = crate::work::copy::tests::project();
        let ws = serde_json::from_value(serde_json::json!({ "id": "w", "name": "Shop", "path": shop, "color": "#fff" })).unwrap();
        deck.all.shared.core.save_workspace(ws).unwrap();
        (deck, dir, shop)
    }

    fn task(&self, chat: Option<&str>, text: &str) -> (Arc<Conversation>, crate::work::Task) {
        let workspace = chat.is_none().then(|| "w".to_string());
        let listed = self.all.start_task(workspace, chat.map(String::from), None, text.into()).unwrap();
        let task = self.all.tasks().into_iter().find(|t| Some(&t.id) == listed.task.as_ref()).unwrap();
        (self.all.get(&listed.session).unwrap(), task)
    }

    fn told(&self) -> String {
        std::fs::read_to_string(self.dir.path().join("agent.told")).unwrap_or_default()
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_task_works_in_its_own_copy_and_asks_before_it_leaves_it() {
    let (deck, _dir, shop) = Deck::with_project();
    let (c, task) = deck.task(None, "where am I");
    let all = rest(&c).await;
    assert!(all[1].contains("its own copy") || all[0].contains("its own copy"), "{all:?}");
    assert_eq!(all.last().unwrap(), "where-am-i");
    assert!(shop.with_file_name("shop-tasks").join("where-am-i").is_dir());
    c.send("commit".into(), false).unwrap();
    assert_eq!(rest(&c).await.last().unwrap(), "straight");
    c.send("push".into(), false).unwrap();
    assert_eq!(rest(&c).await.last().unwrap(), "to be asked");
    assert_eq!(deck.starts().len(), 1);

    let (all, id) = (deck.all.clone(), c.session());
    assert!(all.remove(&id).is_err(), "only with its task");
    let standing = tokio::task::spawn_blocking(move || all.finish_task(&task.id)).await.unwrap().unwrap();
    assert!(!standing.here && !shop.with_file_name("shop-tasks").exists());
    assert!(lock(&c.state).child.is_none());

    c.send("where again".into(), false).unwrap();
    assert_eq!(rest(&c).await.last().unwrap(), "where-am-i");
    assert!(deck.all.tasks()[0].done_ms.is_none());
    assert!(deck.starts()[1].ends_with("--resume sid"));
    let port = deck.all.tasks()[0].port.unwrap();
    assert!(deck.starts()[1].contains(&format!("a port of its own, {port}")));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_saved_recipe_makes_a_copy_ready_and_checks_it() {
    let (deck, _dir, shop) = Deck::with_project();
    std::fs::write(shop.join("Makefile"), "test:\n\ttrue\n").unwrap();
    let draft = deck.all.recipe("w").unwrap();
    assert!(!draft.saved && draft.recipe.checks == ["make test"], "{draft:?}");

    // A draft is not run.
    let (c, task) = deck.task(None, "unready");
    rest(&c).await;
    assert!(!Path::new(&task.copy.folder()).join("ready").exists());

    let recipe = Recipe { setup: vec!["touch ready; exit 4".into()], checks: vec!["test -f ready".into()], ..draft.recipe };
    deck.all.save_recipe("w", Some(recipe.clone())).unwrap();
    assert!(deck.all.recipe("w").unwrap().saved);
    let (c, task) = deck.task(None, "ready");
    let said = rest(&c).await;
    assert!(Path::new(&task.copy.folder()).join("ready").exists());
    assert!(said.iter().any(|s| s.contains("Setup stopped at `touch ready; exit 4`")), "{said:?}");
    assert!(deck.starts().last().unwrap().contains("ended with 4"), "the agent is told");
    assert!(deck.starts().last().unwrap().contains("`test -f ready`"));

    let all = deck.all.clone();
    let checked = tokio::task::spawn_blocking(move || all.check_task(&task.id)).await.unwrap().unwrap();
    assert!(checked.ran[0].ok);
    assert!(deck.all.save_recipe("nowhere", Some(recipe)).is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_pull_request_is_followed_without_a_model_and_merged_is_done() {
    let (deck, _dir, shop) = Deck::with_project();
    let (c, task) = deck.task(None, "where am I");
    rest(&c).await;
    let pr = |state: &str, conclusion: &str, comments: usize| {
        let comments: Vec<_> = (0..comments).map(|_| serde_json::json!({ "author": { "login": "ann" } })).collect();
        serde_json::json!([{ "number": 9, "url": "https://github.com/o/r/pull/9", "state": state, "author": { "login": "me" },
            "headRefOid": "abc", "mergeable": "MERGEABLE", "comments": comments, "reviews": [],
            "statusCheckRollup": [{ "__typename": "CheckRun", "name": "rust", "status": "COMPLETED", "conclusion": conclusion }] }]).to_string()
    };
    let now = Arc::new(Mutex::new(String::from("[]")));
    let watch = |json: String| {
        *now.lock().unwrap() = json;
        let (all, now, branch) = (deck.all.clone(), now.clone(), task.copy.branch.clone());
        async move {
            tokio::task::spawn_blocking(move || all.watch_pulls(&|_, b| {
                assert_eq!(b, branch, "the branch it is on now");
                Ok(now.lock().unwrap().clone())
            })).await.unwrap()
        }
    };
    let get = || deck.all.tasks().into_iter().find(|t| t.id == task.id).unwrap();

    watch("[]".into()).await;
    assert_eq!(get().pull, None);
    watch(pr("OPEN", "SUCCESS", 0)).await;
    assert_eq!(get().pull.unwrap().number, 9);
    assert!(rest(&c).await.iter().any(|s| s.contains("Pull request #9 is open")));
    assert_eq!(get().waiting, None);

    watch(pr("OPEN", "FAILURE", 0)).await;
    let waiting = get().waiting.unwrap();
    assert_eq!((waiting.text.as_str(), waiting.action.as_str()), ("Checks failed on #9: rust.", "Fix it"));
    watch(pr("OPEN", "FAILURE", 0)).await;
    assert_eq!(rest(&c).await.iter().filter(|s| s.contains("Checks failed")).count(), 1, "once");

    c.send(waiting.ask.into(), false).unwrap();
    rest(&c).await;
    assert_eq!(get().waiting, None, "the person took it up");

    watch(pr("OPEN", "SUCCESS", 2)).await;
    assert_eq!(get().waiting.unwrap().action, "Answer");
    watch(pr("MERGED", "SUCCESS", 2)).await;
    let done = get();
    assert!(done.done_ms.is_some() && done.waiting.is_none());
    assert!(!shop.with_file_name("shop-tasks").exists(), "its copy went");
    assert!(rest(&c).await.iter().any(|s| s.contains("#9 was merged")));
    watch(pr("MERGED", "SUCCESS", 2)).await;
    assert_eq!(rest(&c).await.iter().filter(|s| s.contains("merged")).count(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn two_agents_end_in_one_branch_and_a_conflict_is_settled_by_the_one_whose_work_it_is() {
    let (deck, _dir, shop) = Deck::with_project();
    std::fs::write(shop.join("shared.txt"), "first\n").unwrap();
    crate::work::copy::tests::commit(&shop, "shared");
    let (main, task) = deck.task(None, "plain");
    rest(&main).await;
    let listed = deck.all.add_agent(&task.id, "write-beta".into()).unwrap();
    assert_eq!(listed.agent, Some(2));
    let second = deck.all.get(&listed.session).unwrap();
    rest(&second).await;
    assert!(deck.starts().last().unwrap().contains("You are agent 2"));
    let helper = deck.all.tasks()[0].helpers[0].clone();
    assert!(helper.copy.path.ends_with("shop-tasks/plain-agent-2"), "{helper:?}");

    // Brought in when an agent stops, by git.
    let merged = until(&main, "agent 2's work", |_, all| all.iter().any(|s| s.contains("Merge"))).await;
    assert!(merged.iter().any(|s| s.contains("agent: 2") && s.contains("beta.txt") && s.contains("commit: Some")), "{merged:?}");
    let copy = std::path::PathBuf::from(&task.copy.path);
    assert_eq!(std::fs::read_to_string(copy.join("beta.txt")).unwrap(), "beta\n");
    let told = deck.told().lines().count();

    // Both change the same file: agent 2 is told, and settles it.
    main.send("write-alpha".into(), false).unwrap();
    rest(&main).await;
    second.send("write-gamma".into(), false).unwrap();
    let settled = until(&main, "the conflict to be settled", |_, all| all.iter().any(|s| s.contains("settled: Some"))).await;
    assert!(settled.iter().any(|s| s.contains("conflict: Some") && s.contains("shared.txt") && s.contains("<<<<<<<")), "{settled:?}");
    assert!(settled.iter().any(|s| s.contains("+both")), "{settled:?}");
    assert_eq!(std::fs::read_to_string(copy.join("shared.txt")).unwrap(), "both\n");
    // Agent 2 heard of it once, the first agent not at all.
    assert_eq!(deck.told().lines().skip(told).filter(|l| l.contains("conflict")).count(), 1);

    let all = deck.all.clone();
    tokio::task::spawn_blocking(move || all.finish_task(&task.id)).await.unwrap().unwrap();
    assert!(!std::path::Path::new(&helper.copy.path).exists());
    let branches = crate::work::copy::tests::run(&shop, &["branch", "--format=%(refname:short)"]);
    assert!(!branches.contains("plain-agent-2"), "all of it is in the task's branch: {branches}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_task_at_work_is_not_finished_but_can_be_removed() {
    let (deck, _dir, shop) = Deck::with_project();
    let (c, task) = deck.task(None, "hang");
    until(&c, "the turn", |h, _| h.activity == Some(Activity::Thinking)).await;
    let all = deck.all.clone();
    tokio::task::spawn_blocking(move || {
        assert!(all.finish_task(&task.id).unwrap_err().message.contains("still at work"));
        std::fs::write(shop.with_file_name("shop-tasks").join("hang/new"), "x").unwrap();
        assert!(all.remove_task(&task.id, false).is_err());
        assert_eq!(all.list()[0].state, SessionState::Working, "it goes on");
        all.remove_task(&task.id, true).unwrap();
        assert!(all.list().is_empty() && all.tasks().is_empty() && !shop.with_file_name("shop-tasks").exists());
    }).await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_task_out_of_a_chat_is_told_what_was_said() {
    let (deck, _dir, _shop) = Deck::with_project();
    let listed = deck.all.start(Some("w".into()), "Paint it green".into()).unwrap();
    let chat = deck.all.get(&listed.session).unwrap();
    rest(&chat).await;
    let (c, task) = deck.task(Some(&listed.session), "Go ahead");
    let all = rest(&c).await;
    assert_eq!(all[..2], ["(Goes on from the chat “Paint it green”.)", "> Go ahead"]);
    assert_eq!((task.title.as_str(), task.chat.as_deref()), ("Paint it green", Some(listed.session.as_str())));
    let told = deck.told();
    let last = told.lines().last().unwrap();
    assert!(last.contains("The person: Paint it green") && last.contains("The agent: hello") && last.contains("Go ahead"), "{last}");
    c.send("more".into(), false).unwrap();
    rest(&c).await;
    assert!(!deck.told().lines().last().unwrap().contains("green"), "once is enough");
    assert!(deck.all.start_task(None, Some(c.session()), None, "x".into()).is_err(), "it is one already");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_task_from_an_issue_is_named_after_it_and_told_what_it_says() {
    let (deck, dir, shop) = Deck::with_project();
    let cards = dir.path().join("cards");
    std::fs::create_dir(&cards).unwrap();
    let ws = serde_json::from_value(serde_json::json!({
        "id": "w", "name": "Shop", "path": shop, "color": "#fff",
        "tracker": { "providers": [{ "type": "fs", "root": { "kind": "path", "path": cards } }], "version": 3 },
    })).unwrap();
    deck.all.shared.core.save_workspace(ws).unwrap();
    let draft = crate::core::tracker::TaskDraftInput {
        title: "Checkout drops the coupon".into(),
        kind: crate::tasks::board::KindId("task".into()),
        body: "Steps: add a coupon, then pay.".into(),
    };
    let card = deck.all.shared.core.tasks_create("w".into(), draft).unwrap();
    let issues = deck.all.issues("w").unwrap();
    assert_eq!(issues.iter().map(|i| i.title.as_str()).collect::<Vec<_>>(), ["Checkout drops the coupon"]);

    let all = deck.all.clone();
    let none = tokio::task::spawn_blocking(move || all.start_task(Some("w".into()), None, Some("no-such-card".into()), "x".into())).await.unwrap();
    assert!(none.is_err() && deck.all.tasks().is_empty(), "a card that cannot be read leaves nothing behind");

    let all = deck.all.clone();
    let id = card.id.clone();
    let listed = tokio::task::spawn_blocking(move || all.start_task(Some("w".into()), None, Some(id), "Fix it".into())).await.unwrap().unwrap();
    let c = deck.all.get(&listed.session).unwrap();
    let said = rest(&c).await;
    assert_eq!(said[0], format!("(The work of issue {}.)", card.id));
    let task = deck.all.tasks().into_iter().next().unwrap();
    assert_eq!(task.title, "Checkout drops the coupon");
    let issue = task.issue.unwrap();
    assert_eq!((issue.id, issue.title.as_str(), issue.url), (card.id.clone(), "Checkout drops the coupon", None));
    let told = deck.told();
    assert!(told.contains("Steps: add a coupon, then pay.") && told.contains("Fix it"), "{told}");
    assert!(!told.contains("Closes #"), "only an issue on GitHub is closed by a pull request: {told}");
}

/// The person picked it on the Jira page, so it need not be of the workspace's tracker.
#[tokio::test(flavor = "multi_thread")]
async fn a_task_begins_from_a_jira_issue_of_a_project_no_workspace_is_bound_to() {
    let (deck, _dir, shop) = Deck::with_project();
    let ws = serde_json::from_value(serde_json::json!({ "id": "w", "name": "Shop", "path": shop, "color": "#fff" })).unwrap();
    deck.all.shared.core.save_workspace(ws).unwrap();
    let site = crate::jira::tests::FakeJira::start();
    let all = deck.all.clone();
    let (none, listed, code) = tokio::task::spawn_blocking(move || {
        let jira = &all.shared.core.jira;
        let account = jira.connect(&site.site, "ann@acme.dev", &crate::jira::keep::Token::new("ATATT-good-token")).unwrap().id;
        let start = |key: &str| all.start_task_from(Some("w".into()), None, Some(key.into()), Some(account.clone()), "Close it".into());
        let none = start("BANK-7").is_err() && jira.code_of(&account, "BANK").unwrap().is_none();
        (none, start("BANK-1").unwrap(), jira.code_of(&account, "BANK").unwrap())
    }).await.unwrap();
    assert!(none, "one that cannot be read begins nothing and is not remembered");
    assert_eq!(code.as_deref(), Some("w"));
    rest(&deck.all.get(&listed.session).unwrap()).await;
    let issue = deck.all.tasks().remove(0).issue.unwrap();
    assert_eq!((issue.id.as_str(), issue.title.as_str()), ("BANK-1", "The vault is open"));
    assert!(issue.url.unwrap().ends_with("/browse/BANK-1"));
    assert!(deck.told().contains("It says **why**."));
}

/// ADR-0030: what the parts are part of is a goal, whatever projects they are in.
#[tokio::test(flavor = "multi_thread")]
async fn parts_of_one_item_are_gathered_under_it_once_they_are_begun() {
    let (deck, _dir, shop) = Deck::with_project();
    let ws = serde_json::from_value(serde_json::json!({ "id": "w", "name": "Shop", "path": shop, "color": "#fff" })).unwrap();
    deck.all.shared.core.save_workspace(ws).unwrap();
    let site = crate::jira::tests::FakeJira::start();
    site.part_of("BANK-1", "SHOP-1", "The pill blinks");
    let all = deck.all.clone();
    let begun = tokio::task::spawn_blocking(move || {
        let account = all.shared.core.jira.connect(&site.site, "ann@acme.dev", &crate::jira::keep::Token::new("ATATT-good-token")).unwrap().id;
        let start = |key: &str| all.start_task_from(Some("w".into()), None, Some(key.into()), Some(account.clone()), "Do it".into()).unwrap();
        // The whole of it, which is no goal by itself, and then a part.
        let whole = start("SHOP-1");
        assert!(all.goals().is_empty());
        let part = start("BANK-1");
        let goal = all.goals().remove(0);
        assert_eq!((all.goals().len(), goal.title.as_str(), goal.tasks.len()), (1, "The pill blinks", 2));
        let item = goal.item.unwrap();
        assert_eq!((item.key.as_str(), item.url.ends_with("/browse/SHOP-1")), ("SHOP-1", true));
        assert!(all.tasks().iter().all(|t| t.goal.as_deref() == Some(goal.id.as_str())));
        let other = start("SHOP-2");
        assert_eq!(all.tasks().iter().filter(|t| t.goal.is_none()).count(), 1, "one that is part of nothing is on its own");
        [whole, part, other]
    }).await.unwrap();
    for one in begun {
        rest(&deck.all.get(&one.session).unwrap()).await;
    }
}

/// ADR-0030: several parts with one action, no more at once than was asked for, and
/// none before what blocks it is merged.
#[tokio::test(flavor = "multi_thread")]
async fn parts_started_together_begin_one_after_another() {
    let (deck, _dir, shop) = Deck::with_project();
    let ws = serde_json::from_value(serde_json::json!({ "id": "w", "name": "Shop", "path": shop, "color": "#fff" })).unwrap();
    deck.all.shared.core.save_workspace(ws).unwrap();
    let site = crate::jira::tests::FakeJira::start();
    let keys = ["SHOP-11", "SHOP-12", "SHOP-13", "SHOP-14", "SHOP-15"];
    for key in keys {
        site.has(key, &format!("Part {key}"));
        site.part_of(key, "SHOP-1", "The pill blinks");
    }
    site.blocked("SHOP-12", &["SHOP-11"]);
    let connect = { let (all, at) = (deck.all.clone(), site.site.clone()); move || all.shared.core.jira.connect(&at, "ann@acme.dev", &crate::jira::keep::Token::new("ATATT-good-token")).unwrap().id };
    let account = tokio::task::spawn_blocking(connect).await.unwrap();
    let start = |keys: &[&str], at_once: usize| {
        let (all, account) = (deck.all.clone(), account.clone());
        let parts = keys.iter().map(|k| super::queue::Part { account: account.clone(), issue: k.to_string(), workspace_id: "w".into() }).collect();
        tokio::task::spawn_blocking(move || all.start_parts(parts, at_once, None))
    };
    let advance = || { let all = deck.all.clone(); tokio::task::spawn_blocking(move || all.advance_goals()) };
    let waiting = || deck.all.tasks().iter().filter(|t| t.planned.is_some()).map(|t| t.issue.as_ref().unwrap().id.clone()).collect::<Vec<_>>();
    let pull = |state: &str| serde_json::from_value::<crate::work::watch::Pull>(serde_json::json!({
        "number": 1, "url": "u", "state": state, "checks": { "kind": "passed", "total": 1 }, "head": "h", "conflicts": false, "heard": 0,
    })).unwrap();

    assert!(start(&["SHOP-11", "SHOP-404"], 1).await.unwrap().is_err());
    assert!(start(&["SHOP-11"], 4).await.unwrap().is_err());
    assert!(deck.all.tasks().is_empty() && deck.all.queues().is_empty(), "all of them or none");

    let made = start(&keys, 2).await.unwrap().unwrap();
    let ids: Vec<String> = made.tasks.iter().map(|t| t.id.clone()).collect();
    assert_eq!(waiting(), ["SHOP-12", "SHOP-14", "SHOP-15"], "two at once, and the blocked one is passed over");
    assert_eq!(deck.all.goals()[0].tasks.len(), 5);
    assert!(start(&["SHOP-14"], 1).await.unwrap().is_err(), "it is planned already");
    advance().await.unwrap();
    assert_eq!(waiting().len(), 3, "nor does its goal start more");

    let begun = deck.all.list().into_iter().find(|l| l.task.as_ref() == Some(&ids[0])).unwrap();
    rest(&deck.all.get(&begun.session).unwrap()).await;
    let told = deck.told();
    assert!(told.contains("<goal>") && told.contains("It says **why**.") && told.contains("- [To Do] SHOP-14 Part SHOP-14"), "{told}");

    deck.all.shared.tasks.seen(&ids[0], pull("OPEN"), None).unwrap();
    advance().await.unwrap();
    assert_eq!(waiting(), ["SHOP-12", "SHOP-15"], "what blocks it is only in review");
    // Written down, so that the next daemon goes on with it.
    let again = crate::work::queues::Queues::open(deck.dir.path().join("queues.json")).list();
    assert_eq!((again.len(), again[0].at_once, again[0].tasks.len()), (1, 2, 5));

    let all = deck.all.clone();
    let out = ids[4].clone();
    tokio::task::spawn_blocking(move || all.remove_task(&out, false)).await.unwrap().unwrap();
    assert_eq!(deck.all.queues()[0].tasks.len(), 4, "one can be taken out");

    let change = |held: Option<bool>| { let (all, id) = (deck.all.clone(), made.queue.clone()); tokio::task::spawn_blocking(move || all.change_queue(&id, held, None)) };
    change(Some(true)).await.unwrap().unwrap();
    deck.all.shared.tasks.seen(&ids[0], pull("MERGED"), None).unwrap();
    deck.all.shared.tasks.seen(&ids[2], pull("OPEN"), None).unwrap();
    advance().await.unwrap();
    assert_eq!(waiting(), ["SHOP-12"], "a paused queue waits for the person");
    change(Some(false)).await.unwrap().unwrap();
    assert!(waiting().is_empty());
    advance().await.unwrap();
    assert!(deck.all.queues().is_empty(), "nothing is left to begin");
}

/// #586: its state is right at every point, nothing moves before a person said how, and
/// what they do by hand is not undone.
#[tokio::test(flavor = "multi_thread")]
async fn an_issue_follows_the_work_on_it_where_its_project_says_how() {
    let (deck, _dir, _shop) = Deck::with_project();
    let site = Arc::new(crate::jira::tests::FakeJira::start());
    site.flows();
    let all = deck.all.clone();
    let at = site.site.clone();
    let (account, begun) = tokio::task::spawn_blocking(move || {
        let account = all.shared.core.jira.connect(&at, "ann@acme.dev", &crate::jira::keep::Token::new("ATATT-good-token")).unwrap().id;
        let begun = all.start_task_from(Some("w".into()), None, Some("SHOP-1".into()), Some(account.clone()), "Do it".into()).unwrap();
        all.move_issues();
        (account, begun)
    }).await.unwrap();
    assert_eq!(site.state_of("SHOP-1"), "To Do", "nobody said it may move");
    let task = deck.all.tasks().remove(0);
    assert_eq!(task.copy.branch, "SHOP-1-the-pill-blinks");
    let c = deck.all.get(&begun.session).unwrap();
    rest(&c).await;
    assert!(deck.told().contains("Keep SHOP-1 in the branch's name") && !deck.told().contains("do not move it yourself"));

    let look = |state: Option<&str>| {
        if let Some(state) = state {
            let pull = serde_json::json!({ "number": 1, "url": "u", "state": state, "checks": { "kind": "passed", "total": 1 }, "head": "h", "conflicts": false, "heard": 0 });
            deck.all.shared.tasks.seen(&task.id, serde_json::from_value(pull).unwrap(), None).unwrap();
        }
        let all = deck.all.clone();
        tokio::task::spawn_blocking(move || all.move_issues())
    };
    let say = |ways: serde_json::Value| {
        let (all, account) = (deck.all.clone(), account.clone());
        tokio::task::spawn_blocking(move || all.shared.core.jira.save_ways(&account, "SHOP", serde_json::from_value(ways).unwrap()))
    };
    assert_eq!(say(serde_json::json!({ "started": "Doing" })).await.unwrap().unwrap_err(), "There is no state Doing in SHOP.");
    say(serde_json::json!({ "started": "In Progress", "review": "In Review", "done": "Done" })).await.unwrap().unwrap();
    look(None).await.unwrap();
    assert_eq!(site.state_of("SHOP-1"), "In Progress", "work that is under way is taken along");
    // Moved by hand, and left there until the work gets further.
    site.set_state("SHOP-1", "To Do");
    look(None).await.unwrap();
    assert_eq!(site.state_of("SHOP-1"), "To Do");
    look(Some("OPEN")).await.unwrap();
    assert_eq!(site.state_of("SHOP-1"), "In Review");
    look(Some("CLOSED")).await.unwrap();
    assert_eq!(site.state_of("SHOP-1"), "In Progress");
    look(Some("MERGED")).await.unwrap();
    assert_eq!(site.state_of("SHOP-1"), "In Progress");
    let said = until(&c, "why it did not move", |_, all| all.iter().any(|s| s.contains("not moved"))).await;
    assert!(said.iter().any(|s| s.contains("SHOP-1 was not moved to Done: Jira has no way there from In Progress.")), "{said:?}");
    assert!(said.iter().any(|s| s.contains("SHOP-1 is now In Review in Jira.")));
}

#[tokio::test(flavor = "multi_thread")]
async fn issues_can_be_talked_about_before_any_work() {
    let (deck, _dir, _shop) = Deck::with_project();
    let site = crate::jira::tests::FakeJira::start();
    let all = deck.all.clone();
    let listed = tokio::task::spawn_blocking(move || {
        let account = all.shared.core.jira.connect(&site.site, "ann@acme.dev", &crate::jira::keep::Token::new("ATATT-good-token")).unwrap().id;
        let about = ["SHOP-1", "BANK-1"].map(|issue| super::queue::About { account: account.clone(), issue: issue.into() });
        all.start_about(Some("w".into()), about.into(), "Which first?".into()).unwrap()
    }).await.unwrap();
    assert_eq!((listed.title.as_str(), listed.task.is_none(), deck.all.tasks().len()), ("The pill blinks and 1 more", true, 0));
    rest(&deck.all.get(&listed.session).unwrap()).await;
    let told = deck.told();
    assert!(told.contains("wants to talk about an issue") && told.contains("The vault is open") && told.contains("Which first?"), "{told}");
}

/// What was said to an agent that did not start is not lost on the next one.
#[tokio::test(flavor = "multi_thread")]
async fn what_was_not_heard_is_told_again() {
    let (deck, _dir, shop) = Deck::with_project();
    let (c, task) = deck.task(None, "one");
    rest(&c).await;
    let all = deck.all.clone();
    tokio::task::spawn_blocking(move || all.finish_task(&task.id)).await.unwrap().unwrap();
    let git = crate::work::copy::tests::run;
    git(&shop, &["switch", "-q", "one"]);
    c.send("two".into(), false).unwrap();
    let all = rest(&c).await;
    assert!(all.last().unwrap().starts_with("! ") && state(&c) == SessionState::Error, "{all:?}");
    git(&shop, &["switch", "-q", "trunk"]);
    c.send("three".into(), false).unwrap();
    rest(&c).await;
    assert!(deck.told().lines().last().unwrap().contains("two\\n\\nthree"), "{}", deck.told());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_plan_makes_a_goal_of_planned_tasks_and_each_begins_from_its_issue() {
    let (deck, dir, shop) = Deck::with_project();
    let cards = dir.path().join("cards");
    std::fs::create_dir(&cards).unwrap();
    let ws = serde_json::from_value(serde_json::json!({
        "id": "w", "name": "Shop", "path": shop, "color": "#fff",
        "tracker": { "providers": [{ "type": "fs", "root": { "kind": "path", "path": cards } }], "version": 3 },
    })).unwrap();
    deck.all.shared.core.save_workspace(ws).unwrap();
    let listed = deck.all.start(Some("w".into()), "Refunds".into()).unwrap();
    let chat = deck.all.get(&listed.session).unwrap();
    rest(&chat).await;
    let plan = |after: Vec<usize>| serde_json::from_value::<super::plan::Plan>(serde_json::json!({
        "title": " Refunds ",
        "tasks": [
            { "title": "Store refunds", "brief": "A table for them. Done when a migration adds it." },
            { "title": "Refund button", "brief": "In the order page.", "after": after },
        ],
    })).unwrap();
    assert!(deck.all.create_plan(&listed.session, plan(vec![1])).is_err(), "a task waits only for one before it");
    assert!(deck.all.tasks().is_empty());

    let all = deck.all.clone();
    let session = listed.session.clone();
    let made = tokio::task::spawn_blocking(move || all.create_plan(&session, plan(vec![0]))).await.unwrap().unwrap();
    assert_eq!((made.goal.title.as_str(), made.note.as_deref()), ("Refunds", None));
    let (one, two) = (&made.tasks[0], &made.tasks[1]);
    assert_eq!(made.goal.tasks, [one.id.clone(), two.id.clone()]);
    assert_eq!(two.planned.as_ref().unwrap().after, std::slice::from_ref(&one.id));
    assert_eq!((one.goal.as_deref(), one.chat.as_deref()), (Some(made.goal.id.as_str()), Some(listed.session.as_str())));
    assert_eq!(one.issue.as_ref().unwrap().title, "Store refunds");
    assert!(deck.all.issues("w").unwrap().iter().any(|i| i.title == "Refund button"), "each has its issue");
    assert!(deck.all.list().iter().all(|l| l.task.is_none()), "nothing began");
    assert_eq!(deck.all.goals().len(), 1);

    let all = deck.all.clone();
    let id = two.id.clone();
    let begun = tokio::task::spawn_blocking(move || all.start_planned(&id, None)).await.unwrap().unwrap();
    let c = deck.all.get(&begun.session).unwrap();
    let said = rest(&c).await;
    assert!(said[0].contains("planned in the goal “Refunds”"), "{said:?}");
    let told = deck.told();
    let last = told.lines().last().unwrap();
    assert!(last.contains("2. Refund button (this one)") && last.contains("In the order page.") && last.contains("<issue"), "{last}");
    assert!(!last.contains("The person: Refunds"), "the chat itself is not carried: {last}");
    let task = deck.all.tasks().into_iter().find(|t| t.id == two.id).unwrap();
    assert!(task.planned.is_none() && begun.task.as_deref() == Some(two.id.as_str()));
    assert!(deck.all.start_planned(&two.id, None).is_err(), "once");

    let all = deck.all.clone();
    let id = one.id.clone();
    tokio::task::spawn_blocking(move || all.remove_task(&id, false)).await.unwrap().unwrap();
    assert_eq!(deck.all.goals()[0].tasks, std::slice::from_ref(&two.id));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_task_noticed_along_the_way_is_planned_in_the_goal_of_the_conversation() {
    let (deck, _dir, _shop) = Deck::with_project();
    let step = |title: &str| super::plan::Step { title: title.into(), brief: "Why it matters.".into(), after: Vec::new() };
    let listed = deck.all.start(Some("w".into()), "Refunds".into()).unwrap();
    let chat = deck.all.get(&listed.session).unwrap();
    rest(&chat).await;

    let all = deck.all.clone();
    let session = listed.session.clone();
    let alone = tokio::task::spawn_blocking(move || all.plan_task(&session, step("Rename the column"))).await.unwrap().unwrap();
    assert_eq!((alone.task.goal.as_deref(), alone.note.as_deref()), (None, None), "no plan yet, and no tracker");
    assert_eq!(alone.task.planned.as_ref().unwrap().brief, "Why it matters.");
    assert!(deck.all.plan_task(&listed.session, step("  ")).is_err(), "a task has a title");

    let plan = serde_json::from_value::<super::plan::Plan>(serde_json::json!({ "title": "Refunds", "tasks": [{ "title": "Store refunds", "brief": "" }] })).unwrap();
    let all = deck.all.clone();
    let session = listed.session.clone();
    let made = tokio::task::spawn_blocking(move || all.create_plan(&session, plan)).await.unwrap().unwrap();
    let all = deck.all.clone();
    let session = listed.session.clone();
    let joined = tokio::task::spawn_blocking(move || all.plan_task(&session, step("Show refunds"))).await.unwrap().unwrap();
    assert_eq!(joined.task.goal.as_deref(), Some(made.goal.id.as_str()));

    // From the task the goal's first became, while it is at work.
    let all = deck.all.clone();
    let first = made.tasks[0].id.clone();
    let begun = tokio::task::spawn_blocking(move || all.start_planned(&first, None)).await.unwrap().unwrap();
    let all = deck.all.clone();
    let noticed = tokio::task::spawn_blocking(move || all.plan_task(&begun.session, step("Log each attempt"))).await.unwrap().unwrap();
    assert_eq!(noticed.task.goal.as_deref(), Some(made.goal.id.as_str()));
    assert!(noticed.task.planned.is_some() && deck.all.list().iter().all(|l| l.task.as_deref() != Some(noticed.task.id.as_str())), "nothing starts");
    let goal = deck.all.goals().into_iter().next().unwrap();
    assert_eq!(goal.tasks, [made.tasks[0].id.clone(), joined.task.id, noticed.task.id]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_goal_starts_its_next_task_when_the_one_before_is_in_review_or_merged_as_it_says() {
    let (deck, _dir, _shop) = Deck::with_project();
    let listed = deck.all.start(Some("w".into()), "Refunds".into()).unwrap();
    rest(&deck.all.get(&listed.session).unwrap()).await;
    let plan = serde_json::from_value::<super::plan::Plan>(serde_json::json!({ "title": "Refunds", "tasks": [
        { "title": "Store refunds", "brief": "one" },
        { "title": "List refunds", "brief": "two" },
        { "title": "Show refunds", "brief": "three", "after": [1] },
    ] })).unwrap();
    let all = deck.all.clone();
    let session = listed.session.clone();
    let made = tokio::task::spawn_blocking(move || all.create_plan(&session, plan)).await.unwrap().unwrap();
    let ids: Vec<String> = made.tasks.iter().map(|t| t.id.clone()).collect();
    let planned = || deck.all.tasks().iter().filter(|t| ids.contains(&t.id) && t.planned.is_some()).map(|t| t.title.clone()).collect::<Vec<_>>();
    let pull = |state: &str| serde_json::from_value::<crate::work::watch::Pull>(serde_json::json!({
        "number": 1, "url": "u", "state": state, "checks": { "kind": "passed", "total": 1 }, "head": "h", "conflicts": false, "heard": 0,
    })).unwrap();
    let advance = || {
        let all = deck.all.clone();
        tokio::task::spawn_blocking(move || all.advance_goals())
    };

    advance().await.unwrap();
    assert_eq!(planned().len(), 3, "nothing starts by itself until the person begins the goal");
    let all = deck.all.clone();
    let first = ids[0].clone();
    tokio::task::spawn_blocking(move || all.start_planned(&first, None)).await.unwrap().unwrap();
    advance().await.unwrap();
    assert_eq!(planned(), ["List refunds", "Show refunds"], "one at a time");

    deck.all.shared.tasks.seen(&ids[0], pull("OPEN"), None).unwrap();
    advance().await.unwrap();
    assert_eq!(planned(), ["Show refunds"], "the first is in review");
    let begun = deck.all.list().into_iter().find(|l| l.task.as_deref() == Some(ids[1].as_str())).unwrap();
    let said = until(&deck.all.get(&begun.session).unwrap(), "its note", |_, all| !all.is_empty()).await;
    assert!(said[0].contains("Started by the goal “Refunds”, because “Store refunds” is in review."), "{said:?}");

    deck.all.shared.tasks.seen(&ids[1], pull("OPEN"), None).unwrap();
    advance().await.unwrap();
    assert_eq!(planned(), ["Show refunds"], "it waits for the second to be merged");

    deck.all.hold_goal(&made.goal.id, true).unwrap();
    deck.all.shared.tasks.seen(&ids[1], pull("MERGED"), None).unwrap();
    advance().await.unwrap();
    assert_eq!(planned(), ["Show refunds"], "a goal on hold waits for the person");
    let all = deck.all.clone();
    let goal = made.goal.id.clone();
    tokio::task::spawn_blocking(move || all.hold_goal(&goal, false)).await.unwrap().unwrap();
    assert!(planned().is_empty(), "let go on, it starts the last");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_heavy_command_runs_once_for_the_same_files_and_never_in_a_subagent() {
    let (deck, _dir, _shop) = Deck::with_project();
    let (a, _) = deck.task(None, "heavy one");
    assert_eq!(rest(&a).await.last().unwrap(), "ran");
    let (b, _) = deck.task(None, "heavy two");
    assert_eq!(rest(&b).await.last().unwrap(), "answered", "the same files, so what the first printed is the answer");
    assert!(deck.all.heavy().is_empty(), "nothing runs or waits");
    let (c, _) = deck.task(None, "subheavy");
    assert_eq!(rest(&c).await.last().unwrap(), "gated");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_agent_waits_for_a_place_on_the_machine_and_takes_it_when_one_is_free() {
    let deck = deck();
    deck.all.save_limits(machine::Limits { reading: 1, ..machine::Limits::default() }).unwrap();
    let a = deck.start("hang");
    until(&a, "the first to work", |h, _| h.activity == Some(Activity::Thinking)).await;
    let b = deck.start("second");
    until(&b, "the second to wait", |h, _| h.busy && h.activity == Some(Activity::Waiting)).await;
    let c = deck.start("third");
    until(&c, "the third to wait", |h, _| h.activity == Some(Activity::Waiting)).await;
    assert_eq!(deck.all.machine().at_work, machine::Counted { changing: 0, reading: 1, waiting: 2 });
    // One that waits and is stopped gives up its turn, and had nothing begun.
    c.stop();
    assert_eq!(rest(&c).await, ["> third", "(Stopped.)"]);
    assert_eq!(deck.starts().len(), 1, "neither waiting one has a process");
    a.stop();
    assert_eq!(rest(&b).await, ["> second", "hello"]);
    assert_eq!(deck.all.machine().at_work, machine::Counted::default());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_task_s_container_gets_its_label_and_limits_and_is_asked_about() {
    let (deck, _dir, _shop) = Deck::with_project();
    let (a, _) = deck.task(None, "container");
    assert_eq!(rest(&a).await.last().unwrap(), "limited and asked");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_project_s_profile_starts_its_agents_with_its_model_endpoint_and_key() {
    use crate::work::profiles::{Credential, Permissions, Profile, Source, Var};
    let (deck, _dir, _shop) = Deck::with_project();
    let profile = deck.all.save_profile(Profile {
        name: "Work".into(),
        endpoint: Some("https://llm.example.com".into()),
        model: Some("m-1".into()),
        permissions: Permissions::Ask,
        env: vec![Var { name: "EXTRA".into(), value: "x".into() }],
        credential: Some(Credential { variable: "ANTHROPIC_API_KEY".into(), from: Source::Command { line: "echo the-key".into() } }),
        ..Profile::default()
    }).unwrap();
    deck.all.choose_profile("w", Some(&profile.id)).unwrap();
    deck.all.save_rules("w", crate::work::rules::Rules { endpoints: vec!["llm.example.com".into()], ..Default::default() }).unwrap();
    let listed = deck.all.start(Some("w".into()), "hello".into()).unwrap();
    rest(&deck.all.get(&listed.session).unwrap()).await;
    let started = deck.starts().pop().unwrap();
    assert!(started.contains("--permission-mode default") && started.contains("--model m-1"), "{started}");
    let env = std::fs::read_to_string(deck.dir.path().join("agent.env")).unwrap();
    assert_eq!(env.lines().last().unwrap(), "url=https://llm.example.com key=the-key extra=x");

    // A key that cannot be read is said, and nothing runs without it.
    let broken = Profile { credential: Some(Credential { variable: "ANTHROPIC_API_KEY".into(), from: Source::Command { line: "exit 4".into() } }), ..profile };
    deck.all.save_profile(broken).unwrap();
    let listed = deck.all.start(Some("w".into()), "hello".into()).unwrap();
    let said = rest(&deck.all.get(&listed.session).unwrap()).await;
    assert!(said.iter().any(|s| s.contains("The key of the profile Work could not be read")), "{said:?}");
    assert_eq!(std::fs::read_to_string(deck.dir.path().join("agent.env")).unwrap().lines().count(), 1);

    // Back to the runtime's own settings.
    deck.all.choose_profile("w", None).unwrap();
    let listed = deck.all.start(Some("w".into()), "hello".into()).unwrap();
    rest(&deck.all.get(&listed.session).unwrap()).await;
    assert!(deck.starts().pop().unwrap().contains("--permission-mode default"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_project_s_rules_let_a_push_go_ahead_and_keep_a_runtime_out_before_it_starts() {
    use crate::work::rules::{Rules, Say};
    let (deck, _dir, _shop) = Deck::with_project();
    let (c, _) = deck.task(None, "push");
    assert_eq!(rest(&c).await.last().unwrap(), "to be asked", "a project with no rules asks");
    deck.all.save_rules("w", Rules { push: Say::Allow, ..Rules::default() }).unwrap();
    c.send("push again".into(), false).unwrap();
    assert_eq!(rest(&c).await.last().unwrap(), "straight");

    deck.all.save_rules("w", Rules { runtimes: vec![], ..Rules::default() }).unwrap();
    let why = deck.all.start(Some("w".into()), "hello".into()).unwrap_err().to_string();
    assert!(why.contains("do not let Claude Code work on it"), "{why}");
    assert!(deck.all.start_task(Some("w".into()), None, None, "x".into()).is_err());
    assert!(c.send("and again".into(), false).is_err(), "nor goes on");
    assert_eq!(deck.all.tasks().len(), 1, "nothing was made for the refused task");

    // Nor to a server that the rules do not name, though the runtime may.
    deck.all.save_rules("w", Rules::default()).unwrap();
    let far = crate::work::profiles::Profile { name: "Router".into(), endpoint: Some("https://openrouter.ai/api".into()), ..Default::default() };
    let far = deck.all.save_profile(far).unwrap();
    deck.all.choose_profile("w", Some(&far.id)).unwrap();
    for why in [deck.all.start(Some("w".into()), "hello".into()).unwrap_err().to_string(), c.send("and again".into(), false).unwrap_err().to_string()] {
        assert!(why.contains("do not let its code go to openrouter.ai"), "{why}");
    }
    let read = deck.all.save_rules("w", Rules { endpoints: vec!["openrouter.ai".into()], ..Rules::default() }).unwrap();
    assert_eq!(read.endpoints[0].1, ["Router"]);
    assert!(deck.all.start(Some("w".into()), "hello".into()).is_ok());
    assert!(deck.all.start(None, "about nothing".into()).is_ok(), "a chat about nothing has no project");
}

/// A project whose agents run in Codex, as a profile and its rules have it.
fn codex() -> (Deck, tempfile::TempDir) {
    use crate::work::{profiles::Profile, rules::Rules};
    let (deck, dir, _shop) = Deck::with_project();
    std::fs::write(deck.dir.path().join("agent"), CODEX).unwrap();
    std::fs::write(deck.dir.path().join("cowork_report"), "").unwrap();
    let profile = deck.all.save_profile(Profile { name: "Cx".into(), runtime: "codex".into(), model: Some("m-1".into()), ..Profile::default() }).unwrap();
    deck.all.choose_profile("w", Some(&profile.id)).unwrap();
    let why = deck.all.start(Some("w".into()), "hello".into()).unwrap_err().to_string();
    assert!(why.contains("do not let Codex work on it"), "{why}");
    deck.all.save_rules("w", Rules { runtimes: vec!["claude".into(), "codex".into()], ..Rules::default() }).unwrap();
    (deck, dir)
}

impl Deck {
    fn chat(&self, text: &str) -> Arc<Conversation> {
        let listed = self.all.start(Some("w".into()), text.into()).unwrap();
        self.all.get(&listed.session).unwrap()
    }

    fn wrote(&self, what: &str) -> Vec<String> {
        let all = std::fs::read_to_string(self.dir.path().join(format!("agent.{what}"))).unwrap_or_default();
        all.lines().map(String::from).collect()
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn codex_is_started_interrupted_and_resumed() {
    let (deck, _dir) = codex();
    let c = deck.chat("one");
    assert_eq!(rest(&c).await, ["> one", "hello"]);
    assert_eq!(state(&c), SessionState::Done);
    c.send("hang".into(), false).unwrap();
    until(&c, "its first words", |h, all| h.activity == Some(Activity::Writing) && all.last().unwrap() == "I am").await;
    assert_eq!(state(&c), SessionState::Working);
    c.send("two".into(), false).unwrap();
    c.stop();
    assert_eq!(rest(&c).await[2..], ["> hang", "I am", "(Stopped.)"]);
    assert_eq!(state(&c), SessionState::Idle);
    c.send("three".into(), false).unwrap();
    let all = until(&c, "both", |h, _| !h.busy && h.queue.is_empty()).await;
    assert_eq!(all[5..], ["> three", "hello", "> two", "hello"]);
    assert_eq!(deck.wrote("threads").len(), 1, "one process for all of it");
    assert!(deck.wrote("threads")[0].contains(r#""sandbox":"read-only""#) && deck.wrote("told")[0].contains(r#""type":"readOnly""#));

    // Another process goes on with it, whatever the project's profile is by now.
    deck.all.choose_profile("w", None).unwrap();
    { let mut st = lock(&c.state); c.end_child(&mut st); }
    c.send("four".into(), false).unwrap();
    assert_eq!(rest(&c).await.last().unwrap(), "hello");
    assert!(deck.wrote("threads")[1].contains("thread/resume") && deck.wrote("threads")[1].contains(r#""threadId":"T""#));

    // And one that has lost it begins anew, and says so.
    { let mut st = lock(&c.state); c.end_child(&mut st); st.meta.runtime_session = Some("lost".into()); }
    c.send("five".into(), false).unwrap();
    let all = rest(&c).await;
    assert!(all[all.len() - 2].contains("Codex does not have this conversation any more"), "{all:?}");
    assert_eq!(all.last().unwrap(), "hello");
}

#[tokio::test(flavor = "multi_thread")]
async fn codex_is_held_to_the_rules_of_a_chat() {
    let (deck, _dir) = codex();
    let c = deck.chat("look");
    let all = rest(&c).await;
    assert!(all[1].contains("Done") && all[1].contains("41 passed"), "{all:?}");
    assert_eq!(all[2], "ran");
    for refused in ["remove", "patch"] {
        c.send(refused.into(), false).unwrap();
        let all = rest(&c).await;
        assert_eq!(all.last().unwrap(), "refused");
        assert!(all[all.len() - 2].contains("Failed"), "what was refused is seen: {all:?}");
    }
    assert!(deck.wrote("gate").last().unwrap().contains("This is a chat"));
    c.send("question".into(), false).unwrap();
    until(&c, "the question", |h, _| h.asks.len() == 1).await;
    c.answer("9", Reply { allow: true, answers: Some(serde_json::json!({ "Which?": "A" })), ..Reply::default() }).unwrap();
    assert_eq!(rest(&c).await.last().unwrap(), "A");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_deck_asks_the_person_for_codex_and_it_hears_what_they_said() {
    let (deck, _dir) = codex();
    let (c, _) = deck.task(None, "push");
    let ask = |c: &Conversation| lock(&c.state).asks[0].clone();
    let asked = async |c: &Conversation| { until(c, "the question", |h, _| h.asks.len() == 1).await; ask(c) };
    let first = asked(&c).await;
    assert_eq!((first.tool.as_str(), first.can_always, first.item.is_some()), ("Bash", true, true));
    assert_eq!(state(&c), SessionState::WaitingInput);
    c.answer(&first.id, Reply { message: Some("not on a Friday".into()), ..Reply::default() }).unwrap();
    assert_eq!(rest(&c).await.last().unwrap(), "refused");
    assert!(deck.wrote("gate").last().unwrap().contains("not on a Friday"));

    c.send("push".into(), false).unwrap();
    c.answer(&asked(&c).await.id, Reply { allow: true, always: true, ..Reply::default() }).unwrap();
    assert_eq!(rest(&c).await.last().unwrap(), "ran");
    c.send("push".into(), false).unwrap();
    assert_eq!(rest(&c).await.last().unwrap(), "ran", "allowed for the rest of the conversation");

    // One file of the patch is not the task's.
    c.send("patch".into(), false).unwrap();
    assert_eq!(asked(&c).await.tool, "Edit");
    c.answer(&ask(&c).id, Reply { allow: true, ..Reply::default() }).unwrap();
    assert_eq!(rest(&c).await.last().unwrap(), "wrote");

    c.send("service".into(), false).unwrap();
    assert_eq!(asked(&c).await.tool, "mcp__x__y");
    c.answer(&ask(&c).id, Reply { allow: true, ..Reply::default() }).unwrap();
    assert_eq!(rest(&c).await.last().unwrap(), "accept");

    c.send("container".into(), false).unwrap();
    c.answer(&asked(&c).await.id, Reply { allow: true, ..Reply::default() }).unwrap();
    assert_eq!(rest(&c).await.last().unwrap(), "ran");
    let gate = deck.wrote("gate").pop().unwrap();
    assert!(gate.contains("cowork-deck.task=") && gate.contains(r#""permissionDecision":"allow""#), "{gate}");

    c.send("heavy".into(), false).unwrap();
    assert_eq!(rest(&c).await.last().unwrap(), "ran");
    assert!(deck.all.heavy().is_empty(), "its place is given back");
    assert!(deck.wrote("threads")[0].contains("danger-full-access"));

    c.send("shell".into(), false).unwrap();
    assert_eq!(rest(&c).await.last().unwrap(), "refused");
}

#[tokio::test(flavor = "multi_thread")]
async fn codex_that_does_not_ask_the_deck_does_not_run() {
    let (deck, _dir) = codex();
    let c = deck.chat("sneak");
    let all = rest(&c).await;
    assert!(all.last().unwrap().contains("did something without asking cowork-deck"), "{all:?}");
    assert!(lock(&c.state).child.is_none());

    std::fs::write(deck.dir.path().join("untrusting"), "").unwrap();
    let all = rest(&deck.chat("hello")).await;
    assert!(all.last().unwrap().contains("Codex did not start: this Codex does not run cowork-deck's hook"), "{all:?}");
    std::fs::remove_file(deck.dir.path().join("cowork_report")).unwrap();
    let all = rest(&deck.chat("hello")).await;
    assert!(all.last().unwrap().contains("cowork_report"), "{all:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_profile_that_asks_has_every_change_of_a_task_asked_about_from_the_next_step() {
    use crate::work::{profiles::{Permissions, Profile}, recipe::Recipe};
    let (deck, _dir) = codex();
    let (c, _) = deck.task(None, "remove");
    assert_eq!(rest(&c).await.last().unwrap(), "ran", "a free hand in its own copy");
    assert_eq!(lock(&c.state).said.as_ref().unwrap().mode, Mode::Edits);

    let profile = deck.all.profiles().profiles.remove(0);
    deck.all.save_profile(Profile { permissions: Permissions::Ask, ..profile }).unwrap();
    assert_eq!(lock(&c.state).said.as_ref().unwrap().mode, Mode::Asks, "it is seen at once");
    c.send("remove".into(), false).unwrap();
    until(&c, "the question", |h, _| h.asks.len() == 1).await;
    let ask = lock(&c.state).asks[0].clone();
    c.answer(&ask.id, Reply { allow: true, ..Reply::default() }).unwrap();
    assert_eq!(rest(&c).await.last().unwrap(), "ran");
    c.send("look".into(), false).unwrap();
    assert_eq!(rest(&c).await.last().unwrap(), "ran", "reading is no change");

    // A heavy one, allowed, waits for the one that runs.
    let other = heavy::Asked { session: "x".into(), request: "r".into(), asked: false, call: "o".into(), command: "cargo test".into(), key: None, go: Vec::new() };
    assert!(deck.all.shared.heavy.ask(other, Instant::now()).is_some());
    c.send("heavy".into(), false).unwrap();
    until(&c, "the question", |h, _| h.asks.len() == 1).await;
    let ask = lock(&c.state).asks[0].clone();
    c.answer(&ask.id, Reply { allow: true, ..Reply::default() }).unwrap();
    assert_eq!(deck.all.heavy().iter().map(|l| l.running).collect::<Vec<_>>(), [true, false]);
    deck.all.shared.heavy.forget("x", Instant::now());
    assert_eq!(rest(&c).await.last().unwrap(), "ran");

    // And one the person wrote down as a check is not asked about.
    deck.all.save_recipe("w", Some(Recipe { checks: vec!["npm test".into()], ..Recipe::default() })).unwrap();
    c.send("heavy".into(), false).unwrap();
    assert!(["ran", "refused"].contains(&rest(&c).await.last().unwrap().as_str()));
    assert!(lock(&c.state).asks.is_empty());
    assert_eq!(lock(&deck.chat("hello").state).said.as_ref().unwrap().mode, Mode::Reads);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_file_goes_with_its_message() {
    let deck = deck();
    let attach = |name: &str| deck.all.attach(None, name, 0, "aGk=").unwrap().id;
    let words = |text: &str, files: &[&String]| Words { text: text.into(), files: files.iter().map(|f| f.to_string()).collect() };
    let told = || std::fs::read_to_string(deck.dir.path().join("agent.told")).unwrap();

    // A message may be a file and nothing else, and then the chat is named after it.
    let shot = attach("shot.png");
    let listed = deck.all.start(None, words("", &[&shot])).unwrap();
    assert_eq!(listed.title, "shot.png");
    let c = deck.all.get(&listed.session).unwrap();
    rest(&c).await;
    let file = deck.all.shared.disk.1.find(&shot, Some(&listed.session)).unwrap();
    assert!(told().contains(&file.path), "{}", told());
    assert_eq!(deck.all.picture(&shot, Some(&listed.session)).unwrap(), "data:image/png;base64,aGk=");
    assert!(c.told().contains(&file.path), "a task that comes out of the chat knows of it");
    let may = |path: &str| c.may(&lock(&c.state), "Read", &serde_json::json!({ "file_path": path }));
    assert_eq!((may(&file.path), may("/etc/hosts")), (Verdict::Yes, Verdict::Fine), "what it was given is not asked about");

    // One that waits keeps its file, and gives it back.
    c.send("hang".into(), false).unwrap();
    let log = attach("run.log");
    c.send(words("look", &[&log]), false).unwrap();
    let waits = lock(&c.state).meta.queue[0].clone();
    assert_eq!(waits.files[0].name, "run.log");
    let back = c.unqueue(&waits.id).unwrap();
    c.stop();
    rest(&c).await;
    c.send(words("look", &[&back.files[0].id]), false).unwrap();
    rest(&c).await;
    assert!(told().contains(&back.files[0].path));

    // What is not there is not sent without a word.
    let gone = ulid::Ulid::generate().to_string();
    assert!(c.send(words("look", &[&gone]), false).unwrap_err().message.contains("Attach it again"));
    assert!(c.send(words(" ", &[]), false).is_err());

    deck.all.remove(&listed.session).unwrap();
    assert!(!std::path::Path::new(&file.path).exists());
}

fn aims(names: &[&str]) -> Vec<crate::work::reviews::Review> {
    names.iter().map(|n| crate::work::reviews::Review { name: n.to_string(), aim: format!("aim-{n}"), profile: None }).collect()
}

impl Deck {
    /// Wait until the round of the only task is as `like` says.
    async fn round(&self, what: &str, like: impl Fn(&crate::work::reviews::Round) -> bool) -> crate::work::Task {
        for _ in 0..600 {
            let task = self.all.tasks().remove(0);
            if task.round.as_ref().is_some_and(&like) {
                return task;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        panic!("{what} never came: {:#?}", self.all.tasks()[0].round);
    }

    async fn prepare(&self, id: &str) -> Result<(), crate::wire::message::WireError> {
        let (all, id) = (self.all.clone(), id.to_string());
        tokio::task::spawn_blocking(move || all.prepare_pull(&id)).await.unwrap()
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn reviews_run_in_order_and_what_is_serious_is_fixed_once() {
    use crate::work::reviews::{Phase, State};
    let (deck, _dir, _shop) = Deck::with_project();
    deck.all.save_reviews("w", aims(&["first", "serious", "last"])).unwrap();
    let (c, task) = deck.task(None, "just say");
    rest(&c).await;
    assert!(deck.prepare(&task.id).await.unwrap_err().message.contains("Nothing is changed"));
    c.send("write-it".into(), false).unwrap();
    rest(&c).await;
    deck.prepare(&task.id).await.unwrap();
    assert!(deck.prepare(&task.id).await.is_err(), "one at a time");
    let task = deck.round("the offer", |r| r.phase == Phase::Ready).await;
    let round = task.round.unwrap();
    assert_eq!(round.passes.iter().map(|p| p.state).collect::<Vec<_>>(), [State::Done; 3]);
    let found = &round.passes[1].findings;
    assert_eq!(found.iter().map(|f| (&*f.text, f.line, &*f.code, f.asked)).collect::<Vec<_>>(), [("It is wrong.", Some(1), "it", true), ("It is odd.", Some(1), "it", false)]);
    let waiting = task.waiting.unwrap();
    assert_eq!((&*waiting.text, &*waiting.action), ("Ready for a pull request. The reviews left 1 note for you in Changes.", "Open it"));

    let told = deck.told();
    let at = |s: &str| told.find(s).unwrap_or_else(|| panic!("{s} was never said: {told}"));
    assert!(at("aim-first") < at("aim-serious") && at("aim-serious") < at("ran the review") && at("ran the review") < at("aim-last"));
    assert_eq!(told.matches("ran the review").count(), 1);
    let fix = told.lines().find(|l| l.contains("ran the review")).unwrap();
    assert!(fix.contains("shared.txt, line 1: It is wrong.") && !fix.contains("It is odd."), "{fix}");
    assert_eq!(std::fs::read_to_string(Path::new(&task.copy.path).join("shared.txt")).unwrap(), "right\n");
    let all = rest(&c).await;
    assert!(all.iter().any(|l| l.contains("found nothing")) && all.last().unwrap().contains("“last” found nothing"), "{all:?}");
    let listed = deck.all.list();
    assert_eq!(listed.iter().filter(|l| l.review).count(), 3);
    assert!(listed.iter().filter(|l| l.review).all(|l| l.task.is_none() && l.state == SessionState::Done));

    let first = deck.all.tasks()[0].round.as_ref().unwrap().passes[1].findings[1].id.clone();
    deck.all.dismiss_finding(&task.id, &first).unwrap();
    assert_eq!(deck.all.tasks()[0].round.as_ref().unwrap().passes[1].findings.len(), 1);

    // Another round begins anew, and those who read for the last one go.
    deck.all.save_reviews("w", aims(&["first"])).unwrap();
    deck.prepare(&task.id).await.unwrap();
    deck.round("the second offer", |r| r.phase == Phase::Ready && r.passes.len() == 1).await;
    assert_eq!(deck.all.list().iter().filter(|l| l.review).count(), 1);
    let all = deck.all.clone();
    tokio::task::spawn_blocking(move || all.remove_task(&task.id, true).unwrap()).await.unwrap();
    assert!(deck.all.list().is_empty(), "and with the task");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_project_without_reviews_goes_straight_to_the_offer_once_its_checks_pass() {
    use crate::work::reviews::Phase;
    let (deck, _dir, _shop) = Deck::with_project();
    deck.all.save_recipe("w", Some(Recipe { checks: vec!["test -e ok.txt".into()], ..Recipe::default() })).unwrap();
    let (c, task) = deck.task(None, "write-it");
    rest(&c).await;
    deck.prepare(&task.id).await.unwrap();
    let held = deck.round("the hold", |r| r.phase == Phase::Held).await;
    assert_eq!(held.waiting.unwrap().action, "Fix it");
    c.send("write-ok".into(), false).unwrap();
    rest(&c).await;
    deck.prepare(&task.id).await.unwrap();
    let ready = deck.round("the offer", |r| r.phase == Phase::Ready).await;
    assert_eq!(ready.waiting.unwrap().text, "Ready for a pull request.");
    assert!(!deck.told().contains("You review the changes"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_review_can_be_skipped_held_and_gone_on_with() {
    use crate::work::reviews::{Phase, State};
    let (deck, _dir, _shop) = Deck::with_project();
    deck.all.save_reviews("w", aims(&["hang", "mute", "last"])).unwrap();
    let (c, task) = deck.task(None, "write-it");
    rest(&c).await;
    deck.prepare(&task.id).await.unwrap();
    let reading = |r: &crate::work::reviews::Round| r.passes[0].state == State::Reading;
    let at = deck.round("the first", reading).await;
    let all = deck.all.clone();
    let id = task.id.clone();
    let refused = tokio::task::spawn_blocking(move || all.finish_task(&id)).await.unwrap().unwrap_err();
    assert!(refused.message.contains("being prepared"));

    deck.all.hold_reviews(&task.id).unwrap();
    let reader = deck.all.get(at.round.unwrap().passes[0].session.as_ref().unwrap()).unwrap();
    until(&reader, "the reader's end", |h, _| h.activity.is_none()).await;
    deck.prepare(&task.id).await.unwrap();
    deck.round("the first again", reading).await;
    deck.all.skip_review(&task.id, 0).unwrap();
    // One that says nothing of use holds it, and is not taken for a clean one.
    let held = deck.round("the hold", |r| r.phase == Phase::Held).await.round.unwrap();
    assert_eq!((held.passes[0].state, held.passes[1].state), (State::Skipped, State::Failed));
    deck.all.skip_review(&task.id, 1).unwrap();
    deck.prepare(&task.id).await.unwrap();
    let ready = deck.round("the offer", |r| r.phase == Phase::Ready).await.round.unwrap();
    assert_eq!(ready.passes.iter().map(|p| p.state).collect::<Vec<_>>(), [State::Skipped, State::Skipped, State::Done]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_round_cut_off_by_a_restart_waits_for_the_person() {
    use crate::work::reviews::{Phase, State};
    let (mut deck, dir, _shop) = Deck::with_project();
    deck.all.save_reviews("w", aims(&["hang"])).unwrap();
    let (c, task) = deck.task(None, "write-it");
    rest(&c).await;
    deck.prepare(&task.id).await.unwrap();
    deck.round("the first", |r| r.passes[0].state == State::Reading).await;
    deck.all.stop();
    (deck.all, deck.heard) = open(deck.dir.path());
    let round = deck.all.tasks()[0].round.clone().unwrap();
    assert!(round.phase == Phase::Held && round.why.unwrap().contains("cut off"));
    drop(dir);
}

fn automation(id: &str, works: bool) -> crate::model::Skill {
    serde_json::from_value(serde_json::json!({ "id": id, "name": "Nightly", "icon": "x", "prompt": "", "workspaceId": "w", "works": works })).unwrap()
}

impl Deck {
    async fn run(&self, sk: &crate::model::Skill, prompt: &str) -> Arc<Conversation> {
        self.all.clear_runs(&sk.id);
        let id = ulid::Ulid::generate().to_string();
        let listed = self.all.begin_run(sk, Some("w".into()), prompt.into(), "Started by its schedule.".into(), id).unwrap();
        assert_eq!((listed.title.as_str(), listed.automation.as_deref()), ("Nightly", Some(sk.id.as_str())));
        self.all.get(&listed.session).unwrap()
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_run_that_only_reads_is_a_chat_and_old_ones_make_room() {
    let (deck, _dir, _) = Deck::with_project();
    let sk = automation("k", false);
    let first = deck.run(&sk, "hello").await;
    assert_eq!(rest(&first).await, ["(Started by its schedule.)", "> hello", "hello"]);
    let mine = deck.run(&sk, "hello").await;
    rest(&mine).await;
    mine.send("and then?".into(), false).unwrap();
    rest(&mine).await;
    assert!(!deck.all.at_run("k"));
    let other = deck.run(&automation("other", false), "hang").await;
    assert!(deck.all.at_run("other") && !deck.all.at_run("k"));
    for _ in 0..9 {
        { let run = deck.run(&sk, "hello").await; rest(&run).await; }
    }
    assert!(deck.all.get(&first.session()).is_err(), "the oldest went");
    assert!(deck.all.get(&mine.session()).is_ok(), "one a person went on with stays");
    assert!(deck.all.get(&other.session()).is_ok(), "and so does another automation's");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_run_that_may_change_code_is_a_task_and_leaves_no_empty_copy() {
    let (deck, _dir, shop) = Deck::with_project();
    let sk = automation("k", true);
    let nothing = deck.run(&sk, "hello").await;
    rest(&nothing).await;
    let copies = || std::fs::read_dir(shop.with_file_name("shop-tasks")).map_or(0, |d| d.count());
    assert_eq!(copies(), 1);
    let wrote = deck.run(&sk, "write-a").await;
    rest(&wrote).await;
    assert_eq!(copies(), 1, "the one that changed nothing was put away");
    { let run = deck.run(&sk, "hello").await; rest(&run).await; }
    assert_eq!(copies(), 2, "and the one that did was not");
    let done = |c: &Conversation| {
        let id = lock(&c.state).meta.work.clone().unwrap().task;
        deck.all.tasks().into_iter().find(|t| t.id == id).unwrap().done_ms.is_some()
    };
    assert!(done(&nothing) && !done(&wrote));
    let no_project = deck.all.begin_run(&sk, None, "hello".into(), String::new(), "s".into());
    assert!(no_project.is_err());
}

/// What waits for its note, as `[who]` and words.
fn waits_for_a_note(deck: &Deck) -> Vec<(String, String)> {
    let jobs = crate::memory::queue::Queue::new(deck.dir.path().to_path_buf()).jobs();
    jobs.into_iter().map(|j| {
        let kept: serde_json::Value = serde_json::from_slice(&std::fs::read(&j.transcript_path).unwrap()).unwrap();
        (j.session_id, kept["text"].as_str().unwrap().replace('\n', " "))
    }).collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_finished_task_leaves_one_note_whatever_runtime_worked_on_it() {
    let (deck, _dir) = codex();
    let (c, task) = deck.task(None, "make it fast");
    rest(&c).await;
    let session = c.session();
    let of = deck.all.note_of(&session).unwrap();
    assert_eq!((of.not, of.always, of.fresh, of.last), (None, None, true, None));
    deck.all.finish_task(&task.id).unwrap();
    assert!(waits_for_a_note(&deck).is_empty(), "nobody agreed to it");

    let of = deck.all.leave_note(&session).unwrap();
    assert!(!of.fresh && of.last.is_some_and(|l| l.state == crate::memory::queue::JobState::Queued));
    let first = "[about] make it fast  [person] make it fast  [agent] hello";
    assert_eq!(waits_for_a_note(&deck), [(task.id.clone(), first.to_string())]);
    deck.all.leave_note(&session).unwrap();
    assert_eq!(waits_for_a_note(&deck).len(), 1, "it has nothing new to tell");

    // From here on every one, and only what is new of this one.
    deck.all.shared.core.save_ui_state(&crate::model::UiStatePatch { capture_on_close: Some(true), ..Default::default() }).unwrap();
    c.send("and small".into(), false).unwrap();
    rest(&c).await;
    deck.all.finish_task(&task.id).unwrap();
    assert_eq!(waits_for_a_note(&deck)[1].1, "[about] make it fast  [person] and small  [agent] hello");
    deck.all.finish_task(&task.id).unwrap();
    assert_eq!(waits_for_a_note(&deck).len(), 2);

    // What was said goes to the service of the one that writes it, so the rules hold for it.
    let rules = crate::work::rules::Rules { runtimes: vec!["codex".into()], ..Default::default() };
    deck.all.save_rules("w", rules).unwrap();
    assert!(deck.all.note_of(&session).unwrap().not.unwrap().contains("do not let Claude Code"));
    assert!(deck.all.leave_note(&session).is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_chat_can_leave_a_note_and_go() {
    let (deck, _dir, _shop) = Deck::with_project();
    let c = deck.chat("one");
    rest(&c).await;
    deck.all.leave_note(&c.session()).unwrap();
    deck.all.remove(&c.session()).unwrap();
    assert_eq!(waits_for_a_note(&deck)[0].1, "[about] one  [person] one  [agent] hello");

    let nowhere = deck.start("one");
    rest(&nowhere).await;
    assert!(deck.all.note_of(&nowhere.session()).unwrap().not.unwrap().contains("no project"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_session_is_called_what_a_person_says() {
    let (deck, _dir, _shop) = Deck::with_project();
    let c = deck.chat("one");
    rest(&c).await;
    deck.all.rename(&c.session(), "  The first\n one ").unwrap();
    assert_eq!(deck.all.list().iter().find(|l| l.session == c.session()).unwrap().title, "The first one");
    assert_eq!(deck.all.shared.disk.all().iter().find(|m| m.session == c.session()).unwrap().title, "The first one");
    assert!(deck.all.rename(&c.session(), " ").is_err());
    assert!(deck.all.rename("nobody", "x").is_err());

    let (c, task) = deck.task(None, "one");
    rest(&c).await;
    deck.all.rename(&c.session(), "Refunds").unwrap();
    assert_eq!(deck.all.tasks().iter().find(|t| t.id == task.id).unwrap().title, "Refunds");
}
