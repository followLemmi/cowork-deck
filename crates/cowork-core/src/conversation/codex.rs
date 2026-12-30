//! Codex, spoken to over the stdin and stdout of its app-server: the one place that
//! knows where it is, how it is started and what its messages look like (ADR-0020).
//! It runs as the person's own unmodified binary, and signing in stays with it.
//!
//! # Holding it to the deck's rules
//!
//! Its approvals are not enough for that. A person's own rules in `~/.codex/rules`
//! let a command run without one, and outside the sandbox, and the app-server cannot be
//! told to leave them out. Its `PreToolUse` hook is asked before those rules are, so
//! that is what decides, and it comes in by a [`Door`]. The approvals that still
//! follow are answered by what the hook was told.
//!
//! Codex runs no hook it was not told to trust, by its hash, and says nothing of
//! one it leaves out. So it is asked what it sees before anything is asked of it, and
//! ended if it ever runs something our hook had not let through.

use super::chat::Verdict;
use super::door::Door;
use super::log::Log;
use super::model::{cut, cut_all, Activity, Ask, Body, Progress, Reply};
use super::runtime::{Capabilities, Heard, Link, Of, Opened, Runtime, Said, Spent, Start};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::path::Path;

/// As long as a person may take to answer.
const PATIENCE: u64 = 24 * 60 * 60;
/// The provider a profile's endpoint and key make, by our name for it.
const PROVIDER: &str = "cowork";
/// [`crate::memory::SERVER`] as it is called here: this makes `_` of a `-` in some of the
/// names it says.
const MEMORY: &str = "cowork_memory";
/// How long it waits for what memory has on a message, in seconds. The command gives up
/// before that.
const RECALL: u64 = 10;
/// What it uses with a key and no other endpoint.
const OPENAI: &str = "https://api.openai.com/v1";

const REFUSED: &str = "The person refused this. Do not try another way round it; ask what to do instead.";
const SHELL: &str = "Give the whole command at once instead of opening a shell to type into, which cowork-deck \
    cannot look into.";

pub struct Codex;

impl Runtime for Codex {
    fn id(&self) -> &'static str {
        "codex"
    }

    fn name(&self) -> &'static str {
        "Codex"
    }

    fn capabilities(&self) -> Capabilities {
        // Its subagents are turned off, since nothing here shows them yet.
        Capabilities { resume: true, interrupt: true, gate: true, asks: false, ran: true, subagents: false, memory: true }
    }

    fn locate(&self) -> Option<(String, Vec<(String, String)>)> {
        let found = crate::core::launch::which_codex()?;
        // An npm-installed one is a script for `node`, which is on the PATH it was found by.
        let env = found.path_env.map(|p| vec![("PATH".to_string(), p)]).unwrap_or_default();
        Some((found.program, env))
    }

    fn open(&self, start: &Start) -> Result<Opened, String> {
        // It is what keeps the agent to the rules, so without it there is none.
        if !Path::new(start.reporter).is_file() {
            return Err("Codex cannot be held to the rules here: cowork_report, which comes with cowork-deck, is missing.".into());
        }
        let door = Door::open().map_err(|e| format!("Codex cannot be held to the rules here: {e}."))?;
        let command = door.command(start.reporter);
        let args = args(&command, start);
        Ok(Opened { args, link: Box::new(Talk::new(command, start)), door: Some(door) })
    }

    fn endpoint(&self, _address: &str) -> Vec<(String, String)> {
        // It takes one from its configuration, in `args`.
        Vec::new()
    }

    fn key(&self) -> &'static str {
        "OPENAI_API_KEY"
    }

    fn elsewhere(&self) -> &'static [&'static str] {
        &["CODEX_HOME"]
    }

    fn unset(&self, _inherited: &mut dyn Iterator<Item = String>) -> Vec<String> {
        // What it tells its own commands, when we were started by one.
        ["CODEX_SANDBOX", "CODEX_SANDBOX_NETWORK_DISABLED", "CODEX_THREAD_ID", "CODEX_CI", "CODEX_SHELL"].map(String::from).into()
    }

    fn name_message(&self) -> String {
        ulid::Ulid::generate().to_string()
    }

    fn forgotten(&self, complaint: &str) -> bool {
        complaint.contains("no rollout found")
    }
}

/// A text as TOML has it, which for what is written here is as JSON has it.
fn toml(text: &str) -> String {
    Value::from(text).to_string()
}

fn args(command: &str, start: &Start) -> Vec<String> {
    let server = |name: &str, program: &str, given: &[String], more: &str| {
        let given = given.iter().map(|a| toml(a)).collect::<Vec<_>>().join(",");
        format!("mcp_servers.{name}={{command={},args=[{given}]{more}}}", toml(program))
    };
    let mut set = vec![
        format!("hooks.PreToolUse=[{{hooks=[{{type=\"command\",command={},timeout={PATIENCE},onFailure=\"block\"}}]}}]", toml(command)),
        "features.multi_agent=false".to_string(),
    ];
    if let Some(recall) = &start.recall {
        set.push(format!("hooks.UserPromptSubmit=[{{hooks=[{{type=\"command\",command={},timeout={RECALL}}}]}}]", toml(recall)));
    }
    if let Some(memory) = &start.memory {
        set.push(server(MEMORY, &memory.program, &memory.args, ""));
    }
    if let Some((program, given)) = &start.tools {
        // Longer than a call that waits for sessions ever takes.
        set.push(server(super::spawn::SERVER, program, given, ",tool_timeout_sec=3600"));
    }
    if let Some(p) = start.profile.filter(|p| p.endpoint.is_some() || p.credential.is_some()) {
        let key = p.credential.as_ref().map(|c| format!(",env_key={}", toml(&c.variable))).unwrap_or_default();
        set.push(format!("model_provider={}", toml(PROVIDER)));
        set.push(format!(
            "model_providers.{PROVIDER}={{name={},base_url={},wire_api=\"responses\"{key}}}",
            toml(&p.name), toml(p.endpoint.as_deref().unwrap_or(OPENAI)),
        ));
    }
    std::iter::once("app-server".to_string()).chain(set.into_iter().flat_map(|s| ["-c".to_string(), s])).collect()
}

struct Talk {
    /// Our hook, as it is to be found in its list of them.
    command: String,
    /// And the one that is asked what memory has on a message.
    recall: Option<String>,
    cwd: String,
    task: bool,
    resume: Option<String>,
    instructions: String,
    model: Option<String>,
    /// The request that is answered once it is ready.
    first: String,
    /// Its name for the conversation.
    thread: Option<String>,
    /// The turn it is at, by its name for it.
    turn: Option<String>,
    /// It is to stop a turn it has not named yet.
    stop: bool,
    /// The message that began each turn.
    began: HashMap<String, String>,
    /// Items in the log, by its names for calls and messages.
    items: HashMap<String, u64>,
    /// Which call each question of our hook is about.
    asked: HashMap<String, String>,
    /// The calls our hook has let through.
    passed: HashSet<String>,
    /// The calls to connected services that go on, by call.
    services: HashMap<String, String>,
    spent: Option<Spent>,
}

impl Talk {
    fn new(command: String, start: &Start) -> Talk {
        Talk {
            command,
            recall: start.recall.clone(),
            cwd: start.cwd.into(),
            task: start.task,
            resume: start.resume.map(String::from),
            instructions: start.instructions.clone(),
            model: start.profile.and_then(|p| p.model.clone()),
            first: String::new(),
            thread: None,
            turn: None,
            stop: false,
            began: HashMap::new(),
            items: HashMap::new(),
            asked: HashMap::new(),
            passed: HashSet::new(),
            services: HashMap::new(),
            spent: None,
        }
    }

    /// Our hook answers.
    fn answer(&mut self, id: &str, answer: Answer) -> Vec<Value> {
        let call = self.asked.remove(id);
        let mut said = json!({ "hookEventName": "PreToolUse" });
        match answer {
            Answer::Yes(changed) => {
                self.passed.extend(call);
                let Some(changed) = changed else { return vec![json!({ "door": id, "answer": {} })] };
                said["permissionDecision"] = json!("allow");
                // It takes the command and nothing else.
                said["updatedInput"] = json!({ "command": changed["command"] });
            }
            Answer::No(why) => {
                said["permissionDecision"] = json!("deny");
                said["permissionDecisionReason"] = json!(why);
            }
        }
        vec![json!({ "door": id, "answer": { "hookSpecificOutput": said } })]
    }

    fn reply(&mut self, ask: &Ask, reply: &Reply) -> Vec<Value> {
        let why = reply.message.as_deref().filter(|m| !m.trim().is_empty()).unwrap_or(REFUSED);
        if self.asked.contains_key(&ask.id) {
            return self.answer(&ask.id, match reply.allow {
                true => Answer::Yes(Some(&ask.always).filter(|a| !a.is_null())),
                false => Answer::No(why),
            });
        }
        // It asked some questions, and knows them by its own names.
        let mut answers = serde_json::Map::new();
        for q in ask.whole["questions"].as_array().into_iter().flatten().filter(|_| reply.allow) {
            let said = reply.answers.as_ref().and_then(|a| a[q["question"].as_str()?].as_str());
            if let (Some(id), Some(said)) = (q["id"].as_str(), said) {
                answers.insert(id.into(), json!({ "answers": [said] }));
            }
        }
        vec![result(&ask.id, json!({ "answers": answers }))]
    }

    /// The conversation begun or gone on with, now that it is known to have our hook.
    /// Each hook by what it calls it, with its hash. Without the one that
    /// recalls, it only has to look things up itself.
    fn begin(&self, (key, hash): (&str, &str), recalls: Option<(&str, &str)>) -> Value {
        // The hooks once more: their trust alone is taken for none.
        let hook = json!({ "type": "command", "command": self.command, "timeout": PATIENCE, "onFailure": "block" });
        let mut hooks = json!({ "PreToolUse": [{ "hooks": [hook] }], "state": { key: { "trusted_hash": hash } } });
        if let (Some(command), Some((key, hash))) = (&self.recall, recalls) {
            hooks["UserPromptSubmit"] = json!([{ "hooks": [{ "type": "command", "command": command, "timeout": RECALL }] }]);
            hooks["state"][key] = json!({ "trusted_hash": hash });
        }
        let mut params = json!({
            "cwd": self.cwd,
            "approvalPolicy": "untrusted",
            "approvalsReviewer": "user",
            // A task's agent may do what the hook lets it, as with any other runtime.
            "sandbox": if self.task { "danger-full-access" } else { "read-only" },
            "developerInstructions": self.instructions,
            "config": { "hooks": hooks },
        });
        if let Some(model) = &self.model {
            params["model"] = json!(model);
        }
        match &self.resume {
            Some(thread) => {
                params["threadId"] = json!(thread);
                params["excludeTurns"] = json!(true);
                request("thread", "thread/resume", params)
            }
            None => request("thread", "thread/start", params),
        }
    }

    fn interrupt(&mut self) -> Vec<Value> {
        match &self.turn {
            Some(turn) => vec![request("stop", "turn/interrupt", json!({ "threadId": self.thread, "turnId": turn }))],
            None => {
                self.stop = true;
                Vec::new()
            }
        }
    }

    /// It answered a request of ours.
    fn answered(&mut self, m: &Value) -> Heard {
        let id = m["id"].as_str().unwrap_or_default();
        let error = m.get("error").map(|e| text(&e["message"]).unwrap_or_else(|| e.to_string()));
        let failed = |error: String| Heard::Answered { id: self.first.clone(), error: Some(error) };
        match (id, error) {
            ("initialize" | "hooks" | "thread", Some(why)) => failed(why),
            ("initialize", None) => Heard::Tell(vec![
                json!({ "method": "initialized" }),
                request("hooks", "hooks/list", json!({ "cwds": [self.cwd] })),
            ]),
            ("hooks", None) => {
                let known = |command: &str| {
                    let mut all = m["result"]["data"].as_array().into_iter().flatten().flat_map(|d| d["hooks"].as_array().into_iter().flatten());
                    let h = all.find(|h| h["command"] == *command && h["enabled"] != false)?;
                    Some((h["key"].as_str()?, h["currentHash"].as_str()?))
                };
                match known(&self.command) {
                    Some(gate) => Heard::Tell(vec![self.begin(gate, self.recall.as_deref().and_then(known))]),
                    None => failed("this Codex does not run cowork-deck's hook, so it cannot be held to the rules. \
                        Update it, and see that hooks are not turned off in its config.toml.".into()),
                }
            }
            ("thread", None) => {
                self.thread = text(&m["result"]["thread"]["id"]);
                Heard::Answered { id: self.first.clone(), error: None }
            }
            (id, error) => match (id.strip_prefix("turn "), error) {
                (Some(name), Some(error)) => Heard::Over { stopped: false, error: Some(error), of: Of::Messages(vec![name.into()]) },
                (Some(name), None) => {
                    let Some(turn) = text(&m["result"]["turn"]["id"]) else { return Heard::Nothing };
                    self.began.insert(turn.clone(), name.into());
                    self.turn = Some(turn);
                    if std::mem::take(&mut self.stop) { Heard::Tell(self.interrupt()) } else { Heard::Nothing }
                }
                (None, error) => Heard::Answered { id: id.into(), error },
            },
        }
    }

    /// Our hook asks.
    fn gate(&mut self, id: &str, asked: &Value, log: &mut Log) -> Heard {
        let call = text(&asked["tool_use_id"]).unwrap_or_default();
        let cwd = asked["cwd"].as_str().unwrap_or(&self.cwd);
        let (tool, input) = in_our_words(asked["tool_name"].as_str().unwrap_or_default(), &asked["tool_input"], Path::new(cwd));
        self.asked.insert(id.into(), call.clone());
        if tool == "Bash" && input["command"].as_str().is_some_and(only_a_shell) {
            return Heard::Tell(self.answer(id, Answer::No(SHELL)));
        }
        // In the log before it is decided, so that what is refused is seen to be. Only
        // what is heard of again.
        let item = (matches!(tool.as_str(), "Bash" | "Edit") || tool.starts_with("mcp__")).then(|| {
            let body = Body::Tool { tool: tool.clone(), input: cut_all(&input), progress: Progress::Running, output: None };
            log.push(None, body)
        });
        self.items.extend(item.map(|i| (call.clone(), i)));
        let subagent = asked["agent_id"].as_str().is_some_and(|a| !a.is_empty());
        Heard::Gate { id: id.into(), tool, input, call, item, subagent }
    }

    /// It asks something of us.
    fn asks(&mut self, m: &Value) -> Heard {
        let (id, p) = (m["id"].to_string(), &m["params"]);
        let answer = |r: Value| Heard::Tell(vec![result(&id, r)]);
        match m["method"].as_str().unwrap_or_default() {
            "item/commandExecution/requestApproval" | "item/fileChange/requestApproval" => {
                let passed = p["itemId"].as_str().is_some_and(|c| self.passed.contains(c));
                // Once more, without the sandbox that stopped it.
                let beyond = p["approvalId"].as_str().is_some_and(|a| a.starts_with("sandbox-retry"));
                answer(json!({ "decision": if passed && !beyond { "accept" } else { "decline" } }))
            }
            "mcpServer/elicitation/request" => {
                let meta = &p["_meta"];
                let name = service(&p["serverName"], &meta["tool_name"]);
                let passed = meta["codex_approval_kind"] == "mcp_tool_call"
                    && self.services.iter().any(|(call, n)| *n == name && self.passed.contains(call));
                answer(json!({ "action": if passed { "accept" } else { "decline" }, "content": null, "_meta": null }))
            }
            "item/permissions/requestApproval" => answer(json!({ "permissions": {}, "scope": "turn" })),
            "item/tool/requestUserInput" => {
                let questions: Vec<Value> = p["questions"].as_array().into_iter().flatten().map(|q| json!({
                    "id": q["id"], "header": q["header"], "question": q["question"], "multiSelect": false,
                    "options": q["options"].as_array().cloned().unwrap_or_default(),
                })).collect();
                let input = json!({ "questions": questions });
                Heard::Ask(Ask {
                    id, call: String::new(), item: None, tool: "AskUserQuestion".into(), input: cut_all(&input), whole: input,
                    reason: None, about: None, by: None, can_always: false, always: Value::Null,
                })
            }
            _ => Heard::Unsupported(id),
        }
    }

    /// Something in the conversation began or is over.
    fn item(&mut self, i: &Value, over: bool, log: &mut Log) -> Heard {
        let id = text(&i["id"]).unwrap_or_default();
        let kind = i["type"].as_str().unwrap_or_default();
        match kind {
            "agentMessage" => {
                if let (true, Some(said)) = (over, text(&i["text"]).filter(|t| !t.trim().is_empty())) {
                    let body = Body::Text { text: said };
                    match self.items.get(&id) {
                        Some(&at) => log.change(at, |b| *b = body),
                        None => { log.push(None, body); }
                    }
                }
                Heard::Busy(if over { Activity::Thinking } else { Activity::Writing })
            }
            "commandExecution" | "fileChange" | "mcpToolCall" => {
                // A person's own command is not the agent's.
                if kind == "commandExecution" && i["source"] == "userShell" {
                    return Heard::Nothing;
                }
                if !self.passed.contains(&id) {
                    let what = text(&i["command"]).or(text(&i["tool"])).or(text(&i["changes"][0]["path"]));
                    return Heard::Unasked(what.unwrap_or(id).chars().take(200).collect());
                }
                if kind == "mcpToolCall" {
                    if over { self.services.remove(&id) } else { self.services.insert(id.clone(), service(&i["server"], &i["tool"])) };
                }
                if !over {
                    return Heard::Busy(Activity::Thinking);
                }
                let printed = printed(i);
                let well = i["status"] == "completed" && i["exitCode"].as_i64().unwrap_or(0) == 0;
                if let Some(&at) = self.items.get(&id) {
                    log.change(at, |b| if let Body::Tool { progress, output, .. } = b {
                        *progress = if well { Progress::Done } else { Progress::Failed };
                        *output = printed.as_deref().map(cut);
                    });
                }
                match kind {
                    "commandExecution" => Heard::Ran { id: String::new(), call: id, printed: printed.unwrap_or_default() },
                    _ => Heard::Busy(Activity::Thinking),
                }
            }
            "webSearch" | "imageView" => {
                let (tool, input) = match kind {
                    "webSearch" => ("WebSearch", json!({ "query": i["query"] })),
                    _ => ("Read", json!({ "file_path": i["path"] })),
                };
                let progress = if over { Progress::Done } else { Progress::Running };
                let body = Body::Tool { tool: tool.into(), input: cut_all(&input), progress, output: None };
                match self.items.get(&id) {
                    Some(&at) => log.change(at, |b| *b = body),
                    None => { self.items.insert(id, log.push(None, body)); }
                }
                Heard::Busy(Activity::Thinking)
            }
            "contextCompaction" if over => {
                log.push(None, Body::Note { text: "The conversation was shortened to make room for more.".into() });
                Heard::Nothing
            }
            "reasoning" => Heard::Busy(Activity::Thinking),
            "userMessage" | "hookPrompt" | "contextCompaction" | "plan" => Heard::Nothing,
            _ if over => {
                log.push(None, Body::Other { name: kind.into(), data: cut_all(i) });
                Heard::Nothing
            }
            _ => Heard::Nothing,
        }
    }
}

enum Answer<'a> {
    /// It runs, as it was asked or as changed here.
    Yes(Option<&'a Value>),
    No(&'a str),
}

impl Link for Talk {
    fn read(&mut self, m: &Value, log: &mut Log) -> Heard {
        if let Some(id) = m["door"].as_str() {
            return self.gate(id, &m["asked"], log);
        }
        let Some(method) = m["method"].as_str() else { return self.answered(m) };
        if m.get("id").is_some() {
            return self.asks(m);
        }
        let p = &m["params"];
        // Another conversation of its own making, as when it looks its work over.
        if let (Some(ours), Some(this)) = (&self.thread, p["threadId"].as_str()) {
            if ours != this {
                return Heard::Nothing;
            }
        }
        match method {
            // Before the answer to our request or after it, as it happens. The first is
            // ours, and any other is of its own making.
            "thread/started" => match text(&p["thread"]["id"]) {
                Some(id) if self.thread.as_ref().is_none_or(|t| *t == id) => {
                    self.thread = Some(id.clone());
                    Heard::Session(id)
                }
                _ => Heard::Nothing,
            },
            "thread/tokenUsage/updated" => {
                let all = &p["tokenUsage"]["total"];
                let count = |name: &str| all[name].as_u64().unwrap_or(0);
                self.spent = Some(Spent::All((count("inputTokens") + count("outputTokens")).saturating_sub(count("cachedInputTokens"))));
                Heard::Nothing
            }
            "turn/started" => {
                self.turn = text(&p["turn"]["id"]);
                Heard::Busy(Activity::Thinking)
            }
            "turn/completed" => {
                let turn = &p["turn"];
                self.turn = None;
                self.stop = false;
                self.services.clear();
                let of = turn["id"].as_str().and_then(|t| self.began.remove(t)).map_or(Of::Unsaid, |name| Of::Messages(vec![name]));
                let error = (turn["status"] == "failed").then(|| {
                    text(&turn["error"]["message"]).map(plain).unwrap_or_else(|| "Codex could not finish this.".into())
                });
                Heard::Over { stopped: turn["status"] == "interrupted", error, of }
            }
            "item/started" => self.item(&p["item"], false, log),
            "item/completed" => self.item(&p["item"], true, log),
            "item/agentMessage/delta" => {
                let Some(more) = p["delta"].as_str().filter(|d| !d.is_empty()) else { return Heard::Nothing };
                let id = text(&p["itemId"]).unwrap_or_default();
                match self.items.get(&id) {
                    Some(&at) => log.change(at, |b| if let Body::Text { text } = b { text.push_str(more) }),
                    None => { self.items.insert(id, log.push(None, Body::Text { text: more.into() })); }
                }
                Heard::Busy(Activity::Writing)
            }
            "hook/completed" => {
                let run = &p["run"];
                let at = run["id"].as_str().and_then(|id| id.rsplit(':').next()).and_then(|call| self.items.get(call));
                if let (Some(&at), "blocked" | "failed") = (at, run["status"].as_str().unwrap_or_default()) {
                    let why = text(&run["entries"][0]["text"]);
                    log.change(at, |b| if let Body::Tool { progress, output, .. } = b {
                        (*progress, *output) = (Progress::Failed, why);
                    });
                }
                Heard::Nothing
            }
            "serverRequest/resolved" => Heard::Withdrawn(p["requestId"].to_string()),
            // Much of it is for clients that show more than the conversation.
            _ => Heard::Nothing,
        }
    }

    fn model(&self, m: &Value) -> Option<String> {
        text(&m["result"]["model"]).filter(|_| m["id"] == "thread")
    }

    fn spent(&mut self) -> Option<Spent> {
        self.spent.take()
    }

    fn say(&mut self, said: Said) -> Vec<Value> {
        match said {
            Said::Start { id } => {
                self.first = id.into();
                vec![request("initialize", "initialize", json!({
                    "clientInfo": { "name": "cowork-deck", "title": "cowork-deck", "version": env!("CARGO_PKG_VERSION") },
                    "capabilities": { "experimentalApi": false, "requestAttestation": false },
                }))]
            }
            Said::Message { name, text } => {
                let mut params = json!({
                    "threadId": self.thread,
                    "clientUserMessageId": name,
                    "input": [{ "type": "text", "text": text, "text_elements": [] }],
                });
                if !self.task {
                    // It writes nothing, and may look things up.
                    params["sandboxPolicy"] = json!({ "type": "readOnly", "networkAccess": true });
                }
                self.stop = false;
                vec![request(&format!("turn {name}"), "turn/start", params)]
            }
            Said::Interrupt { .. } => self.interrupt(),
            // Not offered: see `roles::choosable`.
            Said::Model { .. } => Vec::new(),
            Said::Reply { ask, reply } => self.reply(ask, reply),
            Said::Gate { id, verdict } => self.answer(id, match verdict {
                Verdict::Fine | Verdict::Yes => Answer::Yes(None),
                Verdict::Ask(why) | Verdict::No(why) => Answer::No(why),
            }),
            Said::Changed { id, allowed: true, input, .. } => self.answer(id, Answer::Yes(Some(input))),
            Said::Changed { id, why, .. } | Said::Deny { id, why } => self.answer(id, Answer::No(why)),
            // Nobody waits: that a command is over is said and not asked.
            Said::Heard { .. } => Vec::new(),
            Said::Refuse { id, why } if self.asked.contains_key(id) => self.answer(id, Answer::No(why)),
            Said::Refuse { id, .. } => vec![result(id, json!({ "answers": {} }))],
            Said::Unsupported { id } => {
                vec![json!({ "id": its(id), "error": { "code": -32601, "message": "cowork-deck does not do this" } })]
            }
        }
    }

    fn passing(&self, m: &Value) -> bool {
        m["method"].as_str().is_some_and(|m| m.ends_with("elta"))
    }
}

fn text(v: &Value) -> Option<String> {
    v.as_str().map(str::to_string)
}

fn request(id: &str, method: &str, params: Value) -> Value {
    json!({ "id": id, "method": method, "params": params })
}

/// Its own name for a request, which may be a number.
fn its(id: &str) -> Value {
    serde_json::from_str(id).unwrap_or_else(|_| Value::from(id))
}

fn result(id: &str, result: Value) -> Value {
    json!({ "id": its(id), "result": result })
}

fn service(server: &Value, tool: &Value) -> String {
    format!("mcp__{}__{}", server.as_str().unwrap_or_default(), tool.as_str().unwrap_or_default())
}

/// What a command printed, or a service answered.
fn printed(item: &Value) -> Option<String> {
    let said = text(&item["aggregatedOutput"]).or_else(|| text(&item["error"]["message"])).or_else(|| {
        let parts = item["result"]["content"].as_array()?;
        Some(parts.iter().map(|p| text(&p["text"]).unwrap_or_else(|| format!("[{}]", p["type"].as_str().unwrap_or("?")))).collect::<Vec<_>>().join("\n"))
    });
    said.filter(|s| !s.is_empty())
}

/// An error of the service's comes as the JSON it was sent as.
fn plain(message: String) -> String {
    let said = serde_json::from_str::<Value>(&message).ok();
    said.and_then(|v| text(&v["error"]["message"]).or_else(|| text(&v["detail"]))).unwrap_or(message)
}

/// A call as the deck's rules know it.
fn in_our_words(tool: &str, input: &Value, cwd: &Path) -> (String, Value) {
    match tool {
        "apply_patch" => {
            let patch = input["command"].as_str().unwrap_or_default();
            let paths: Vec<String> = touched(patch).iter().map(|p| cwd.join(p).to_string_lossy().into_owned()).collect();
            ("Edit".into(), json!({ "file_path": paths.first(), "paths": paths, "patch": patch }))
        }
        "view_image" => ("Read".into(), json!({ "file_path": input["path"] })),
        "update_plan" => ("TodoWrite".into(), input.clone()),
        "tool_search" | "list_agent_models" => ("ToolSearch".into(), input.clone()),
        "list_mcp_resources" | "list_mcp_resource_templates" => ("ListMcpResourcesTool".into(), input.clone()),
        "read_mcp_resource" => ("ReadMcpResourceTool".into(), input.clone()),
        "request_user_input" => ("AskUserQuestion".into(), input.clone()),
        _ if tool.starts_with(&format!("mcp__{MEMORY}__")) => (tool.replacen(MEMORY, crate::memory::SERVER, 1), input.clone()),
        _ => (tool.into(), input.clone()),
    }
}

/// The files a patch writes, moves or removes.
fn touched(patch: &str) -> Vec<&str> {
    let marks = ["*** Add File: ", "*** Update File: ", "*** Delete File: ", "*** Move to: "];
    // Its lines may be indented, and it reads them all the same.
    patch.lines().filter_map(|l| marks.iter().find_map(|m| l.trim().strip_prefix(m.trim_end()))).map(str::trim).filter(|p| !p.is_empty()).collect()
}

/// Whether this only opens a shell, to be typed into. What is typed into a command
/// that runs already does not come to our hook.
fn only_a_shell(line: &str) -> bool {
    let mut words = line.split_whitespace();
    let program = words.next().and_then(|w| w.rsplit('/').next()).unwrap_or_default();
    matches!(program, "bash" | "sh" | "zsh" | "fish" | "dash" | "ksh")
        && words.all(|w| w.starts_with(['-', '+']) && (w.starts_with("--") || !w.contains('c')))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::work::profiles::{Credential, Profile, Source};

    #[test]
    fn a_patch_is_an_edit_of_every_file_it_touches() {
        let patch = "*** Begin Patch\n*** Add File: a.txt\n+*** Add File: not this\n*** Update File: src/b.rs\n*** Move to: /etc/c\n@@\n-x\n  *** Delete File: d e\n*** End Patch";
        let (tool, input) = in_our_words("apply_patch", &json!({ "command": patch }), Path::new("/w"));
        assert_eq!((tool.as_str(), &input["file_path"]), ("Edit", &json!("/w/a.txt")));
        assert_eq!(input["paths"], json!(["/w/a.txt", "/w/src/b.rs", "/etc/c", "/w/d e"]));
        let (_, input) = in_our_words("apply_patch", &json!({ "command": "rubbish" }), Path::new("/w"));
        assert_eq!(super::super::task::may("Edit", &input, Path::new("/w"), false), Verdict::Ask("This file is outside the task's own copy of the project."));
    }

    #[test]
    fn a_shell_to_type_into_is_not_a_command() {
        for shell in ["bash", "/bin/bash -i", "sh -l", "zsh --login"] {
            assert!(only_a_shell(shell), "{shell}");
        }
        for command in ["bash -c 'ls'", "bash -lc ls", "sh build.sh", "ls", ""] {
            assert!(!only_a_shell(command), "{command}");
        }
    }

    #[test]
    fn a_profile_with_an_endpoint_or_a_key_is_a_provider_of_its_own() {
        let args = |tools: Option<(String, Vec<String>)>, profile: Option<&Profile>| args("hook", &Start { tools, profile, ..Start::default() });
        assert!(!args(None, None).iter().any(|a| a.contains("model_provider")));
        let tools = ("/app/cowork_report".to_string(), vec!["tools".to_string(), "4100".into(), "word".into()]);
        assert_eq!(args(Some(tools), None).last().unwrap(),
            r#"mcp_servers.cowork={command="/app/cowork_report",args=["tools","4100","word"],tool_timeout_sec=3600}"#);
        let key = Credential { variable: "KEY".into(), from: Source::Variable { name: "X".into() } };
        let profile = Profile { name: "My \"own\"".into(), endpoint: Some("https://llm.example.com/v1".into()), credential: Some(key.clone()), ..Profile::default() };
        assert_eq!(args(None, Some(&profile)).last().unwrap(),
            r#"model_providers.cowork={name="My \"own\"",base_url="https://llm.example.com/v1",wire_api="responses",env_key="KEY"}"#);
        let profile = Profile { endpoint: None, credential: Some(key), ..profile };
        assert!(args(None, Some(&profile)).last().unwrap().contains(OPENAI));
    }

    #[test]
    fn memory_reaches_it_and_is_known_by_our_names() {
        let memory = crate::memory::Server { program: "/app/cowork_memory".into(), args: vec!["--root".into(), "/a \"b\"".into(), "mcp".into()] };
        let start = Start { reporter: "/app/cowork_report", memory: Some(memory), recall: Some("ask memory".into()), ..Start::default() };
        let args = args("hook", &start);
        assert!(args.contains(&r#"mcp_servers.cowork_memory={command="/app/cowork_memory",args=["--root","/a \"b\"","mcp"]}"#.to_string()), "{args:?}");
        assert!(args.contains(&r#"hooks.UserPromptSubmit=[{hooks=[{type="command",command="ask memory",timeout=10}]}]"#.to_string()), "{args:?}");
        let (tool, input) = in_our_words("mcp__cowork_memory__search_memory", &json!({ "query": "x" }), Path::new("/w"));
        assert_eq!(super::super::chat::may(&tool, &input), Verdict::Yes);

        // It is trusted to run both, or only the one that keeps it to the rules.
        let hooks = |all: Value| {
            let mut talk = Talk::new("hook".into(), &start);
            let heard = talk.answered(&json!({ "id": "hooks", "result": { "data": [{ "hooks": all }] } }));
            let Heard::Tell(said) = heard else { panic!("{heard:?}") };
            said[0]["params"]["config"]["hooks"].clone()
        };
        let gate = json!({ "key": "g", "currentHash": "1", "command": "hook" });
        let both = hooks(json!([gate, { "key": "m", "currentHash": "2", "command": "ask memory" }]));
        assert_eq!(both["state"], json!({ "g": { "trusted_hash": "1" }, "m": { "trusted_hash": "2" } }));
        assert_eq!(both["UserPromptSubmit"][0]["hooks"][0]["command"], "ask memory");
        let one = hooks(json!([gate]));
        assert_eq!((one["state"].as_object().unwrap().len(), one["UserPromptSubmit"].is_null()), (1, true));
    }

    #[test]
    fn an_error_of_the_service_is_read_out_of_its_json() {
        assert_eq!(plain(r#"{"error":{"message":"No such model"}}"#.into()), "No such model");
        assert_eq!(plain("Out of budget".into()), "Out of budget");
    }

    /// A turn recorded from the app-server of Codex 0.179.0 with a scripted model behind
    /// it, with ids, paths and times taken out and what our hook was asked put in: a
    /// command that failed, one that was refused, a patch and a connected service.
    const RECORDED: &str = include_str!("../../tests/fixtures/codex-stream.jsonl");

    #[test]
    fn a_recorded_turn_becomes_items() {
        let fresh = Talk {
            command: String::new(), recall: None, cwd: "/work/shop".into(), task: true, resume: None, instructions: String::new(), model: None,
            first: "first".into(), thread: None, turn: None, stop: false, began: HashMap::new(), items: HashMap::new(),
            asked: HashMap::new(), passed: HashSet::new(), services: HashMap::new(), spent: None,
        };
        let (mut talk, mut log, mut said, mut heard) = (fresh, Log::default(), Vec::new(), Vec::new());
        for line in RECORDED.lines() {
            let h = talk.read(&serde_json::from_str(line).unwrap(), &mut log);
            match &h {
                Heard::Gate { id, input, .. } => {
                    let verdict = if input.to_string().contains("forbidden") { Verdict::No("no") } else { Verdict::Yes };
                    talk.say(Said::Gate { id, verdict: &verdict });
                }
                Heard::Tell(answers) => said.extend(answers.clone()),
                _ => {}
            }
            heard.push(h);
        }
        let short: Vec<String> = log.all().map(|i| match &i.body {
            Body::Tool { tool, progress, output, .. } => format!("{tool} {progress:?} {}", output.as_deref().unwrap_or("-").trim()),
            Body::Text { text } => text.clone(),
            other => format!("{other:?}"),
        }).collect();
        assert_eq!(short, [
            "Bash Failed ls: cannot access 'missing': No such file or directory", "Bash Failed DECK SAYS NO", "Edit Done -",
            "mcp__tt__poke Done poked", "All done",
        ]);
        assert_eq!(said.iter().map(|a| a["result"].get("decision").or(a["result"].get("action")).unwrap()).collect::<Vec<_>>(), ["accept", "accept", "accept"]);
        assert!(heard.iter().any(|h| matches!(h, Heard::Session(_))));
        assert!(heard.contains(&Heard::Answered { id: "first".into(), error: None }));
        assert!(!heard.iter().any(|h| matches!(h, Heard::Unasked(_))));
        assert_eq!(heard.iter().filter(|h| matches!(h, Heard::Over { .. })).collect::<Vec<_>>(),
            [&Heard::Over { stopped: false, error: None, of: Of::Messages(vec!["mine-1".into()]) }]);
    }
}
