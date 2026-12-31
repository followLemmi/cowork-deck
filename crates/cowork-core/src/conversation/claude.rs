//! Claude Code, spoken to over its stdin and stdout: the one place that knows where
//! it is, how it is started and what its messages look like (ADR-0020).
//!
//! What it sends becomes items in the [`Log`], and whatever calls for more than
//! that comes back as [`Heard`].

use super::chat::Verdict;
use super::log::Log;
use super::runtime::{Capabilities, Heard, Link, Of, Opened, Runtime, Said, Spent, Start};
use super::model::{cut, cut_all, Activity, Ask, Body, Progress, Reply};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader, Write};
use std::process::Stdio;
use std::time::Duration;

/// The name of our hook, which it calls before every tool.
const GATE: &str = "gate";
/// The name of our hook after a command, which says it is over.
const RAN: &str = "ran";

/// How it is started, after the program's name.
fn args(start: &Start) -> Vec<String> {
    let mut args: Vec<String> = [
        "-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose",
        "--include-partial-messages", "--forward-subagent-text", "--permission-prompt-tool", "stdio",
        // What its agent may do unasked is our hook's to say, and it stands above this.
        "--permission-mode", "default",
    ].map(String::from).into();
    if let Some(model) = start.profile.and_then(|p| p.model.as_deref()) {
        args.extend(["--model".into(), model.into()]);
    }
    let mut servers = serde_json::Map::new();
    if let Some(memory) = &start.memory {
        servers.insert(crate::memory::SERVER.into(), json!({ "command": memory.program, "args": memory.args }));
    }
    if let Some((program, given)) = &start.tools {
        // Longer than a call that waits for sessions ever takes.
        servers.insert(super::spawn::SERVER.into(), json!({ "command": program, "args": given, "timeout": 3_600_000 }));
    }
    // Beside the person's own, which `--strict-mcp-config` would switch off. It takes
    // everything up to the next flag.
    if !servers.is_empty() {
        args.extend(["--mcp-config".into(), json!({ "mcpServers": servers }).to_string()]);
    }
    args.extend(["--append-system-prompt".into(), start.instructions.clone()]);
    if let Some(command) = &start.recall {
        let settings = json!({ "hooks": { "UserPromptSubmit": [{ "hooks": [{ "type": "command", "command": command }] }] } });
        args.extend(["--settings".into(), settings.to_string()]);
    }
    if let Some(session) = start.resume {
        args.extend(["--resume".into(), session.into()]);
    }
    args
}

/// The variables an agent must not inherit when we run inside another one, or it
/// takes itself for a part of that.
fn inherited(vars: &mut dyn Iterator<Item = String>) -> Vec<String> {
    let all: Vec<String> = vars.collect();
    if !all.iter().any(|v| v == "CLAUDECODE") {
        return Vec::new();
    }
    let kept = ["CLAUDE_CONFIG_DIR", "CLAUDE_CODE_OAUTH_TOKEN"];
    all.into_iter().filter(|v| v.starts_with("CLAUDE") && !kept.contains(&v.as_str())).collect()
}

/// Whether it ended because it has no such conversation to resume. It deletes old
/// ones by itself after a month.
fn forgotten(complaint: &str) -> bool {
    complaint.contains("No conversation found")
}

/// The first thing to send. Nothing may be asked of it before this was answered,
/// because until then our hook is not in place.
fn initialize(id: &str) -> Value {
    request(id, json!({
        "subtype": "initialize",
        "hooks": {
            "PreToolUse": [{ "matcher": "", "hookCallbackIds": [GATE], "timeout": 600 }],
            "PostToolUse": [{ "matcher": "Bash|mcp__cowork__run_action", "hookCallbackIds": [RAN] }],
        },
    }))
}

fn interrupt(id: &str) -> Value {
    request(id, json!({ "subtype": "interrupt" }))
}

/// It holds from its next step, and for the process alone.
fn set_model(id: &str, model: &str) -> Value {
    let mut asked = json!({ "subtype": "set_model" });
    if !model.is_empty() {
        asked["model"] = model.into();
    }
    request(id, asked)
}

/// What it prints of that names the model in full behind the name it was given.
fn led_by(printed: &str) -> String {
    let full = printed.rsplit_once('(').and_then(|(_, rest)| rest.split_once(')')).map(|(full, _)| full);
    full.map_or_else(|| cut(printed), |full| format!("From here on it is led by {full}."))
}

/// Under a name of ours, which comes back with the end of the turn it began.
fn message(name: &str, text: &str) -> Value {
    json!({ "type": "user", "uuid": name, "message": { "role": "user", "content": text }, "parent_tool_use_id": null })
}

/// A name for a message. It has to look like a UUID.
fn name() -> String {
    let n = u128::from(ulid::Ulid::generate());
    let hex = format!("{:032x}", (n & !(0xf << 76) & !(0x3 << 62)) | (4 << 76) | (2 << 62));
    format!("{}-{}-{}-{}-{}", &hex[..8], &hex[8..12], &hex[12..16], &hex[16..20], &hex[20..])
}

fn request(id: &str, request: Value) -> Value {
    json!({ "type": "control_request", "request_id": id, "request": request })
}

fn respond(id: &str, response: Value) -> Value {
    json!({ "type": "control_response", "response": { "subtype": "success", "request_id": id, "response": response } })
}

fn unsupported(id: &str) -> Value {
    let response = json!({ "subtype": "error", "request_id": id, "error": "cowork-deck does not do this" });
    json!({ "type": "control_response", "response": response })
}

/// What our hook says.
fn verdict(id: &str, verdict: &Verdict) -> Value {
    let (decision, why) = match verdict {
        Verdict::Fine => return respond(id, json!({})),
        Verdict::Yes => ("allow", ""),
        Verdict::Ask(why) => ("ask", *why),
        Verdict::No(why) => ("deny", *why),
    };
    respond(id, json!({ "hookSpecificOutput": {
        "hookEventName": "PreToolUse", "permissionDecision": decision, "permissionDecisionReason": why,
    } }))
}

/// Our hook lets the call run as changed here: at once, or once the person allows it.
fn changed(id: &str, allowed: bool, why: &str, input: &Value) -> Value {
    let decision = if allowed { "allow" } else { "ask" };
    respond(id, json!({ "hookSpecificOutput": {
        "hookEventName": "PreToolUse", "permissionDecision": decision, "permissionDecisionReason": why,
        "updatedInput": input,
    } }))
}

/// Our hook refuses, for a reason that is not always the same.
fn deny(id: &str, why: &str) -> Value {
    respond(id, json!({ "hookSpecificOutput": {
        "hookEventName": "PreToolUse", "permissionDecision": "deny", "permissionDecisionReason": why,
    } }))
}

/// Our hook after a command has nothing to say.
fn heard(id: &str) -> Value {
    respond(id, json!({}))
}

fn refuse(id: &str, why: &str) -> Value {
    respond(id, json!({ "behavior": "deny", "message": why }))
}

/// What a person said to `ask`.
fn reply(ask: &Ask, reply: &Reply) -> Value {
    if !reply.allow {
        let why = reply.message.as_deref().filter(|m| !m.trim().is_empty());
        return refuse(&ask.id, why.unwrap_or(
            "The person refused this. Do not try another way round it; ask what to do instead.",
        ));
    }
    let mut input = ask.whole.clone();
    if let Some(answers) = &reply.answers {
        input["answers"] = answers.clone();
    }
    let mut response = json!({ "behavior": "allow", "updatedInput": input });
    if reply.always && ask.always.as_array().is_some_and(|a| !a.is_empty()) {
        response["updatedPermissions"] = ask.always.clone();
    }
    respond(&ask.id, response)
}

/// The adapter. Claude Code runs as the person's own unmodified binary, with its
/// `stream-json` interface on stdin and stdout.
pub struct ClaudeCode;

impl Runtime for ClaudeCode {
    fn id(&self) -> &'static str {
        "claude"
    }

    fn name(&self) -> &'static str {
        "Claude Code"
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities { resume: true, interrupt: true, gate: true, asks: true, ran: true, subagents: true, memory: true }
    }

    fn locate(&self) -> Option<(String, Vec<(String, String)>)> {
        let found = crate::core::launch::which_claude()?;
        // An npm-installed one is a script for `node`, which is on the PATH it was found by.
        let env = found.path_env.map(|p| vec![("PATH".to_string(), p)]).unwrap_or_default();
        Some((found.program, env))
    }

    fn open(&self, start: &Start) -> Result<Opened, String> {
        Ok(Opened { args: args(start), link: Box::<Reader>::default(), door: None })
    }

    fn endpoint(&self, address: &str) -> Vec<(String, String)> {
        vec![("ANTHROPIC_BASE_URL".into(), address.into())]
    }

    fn key(&self) -> &'static str {
        "ANTHROPIC_API_KEY"
    }

    fn elsewhere(&self) -> &'static [&'static str] {
        &["CLAUDE_CONFIG_DIR", "ANTHROPIC_BASE_URL", "CLAUDE_CODE_USE_BEDROCK", "CLAUDE_CODE_USE_VERTEX", "CLAUDE_CODE_USE_FOUNDRY"]
    }

    fn unset(&self, inherited: &mut dyn Iterator<Item = String>) -> Vec<String> {
        self::inherited(inherited)
    }

    fn name_message(&self) -> String {
        name()
    }

    fn models(&self) -> Option<Vec<super::models::Model>> {
        let (program, env) = self.locate()?;
        let mut command = std::process::Command::new(program);
        // None of the person's settings, so that no hook of theirs runs for this.
        command.args(["-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose", "--setting-sources", ""]);
        command.envs(env).current_dir(std::env::temp_dir());
        for name in self.unset(&mut std::env::vars_os().filter_map(|(k, _)| k.into_string().ok())) {
            command.env_remove(name);
        }
        let mut child = command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
        let mut input = child.stdin.take()?;
        let output = child.stdout.take()?;
        // Nothing is said to a model, so this costs nothing.
        let _ = writeln!(input, "{}", request("models", json!({ "subtype": "initialize" })));
        let (tell, told) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let lines = BufReader::new(output).lines().map_while(Result::ok);
            let _ = tell.send(lines.filter_map(|l| serde_json::from_str(&l).ok()).find_map(|m| super::models::read(&m)));
        });
        let found = told.recv_timeout(Duration::from_secs(20)).ok().flatten();
        let _ = child.kill();
        let _ = child.wait();
        found
    }

    fn stamp(&self) -> Option<String> {
        super::models::stamp(&self.locate()?.0)
    }

    fn forgotten(&self, complaint: &str) -> bool {
        forgotten(complaint)
    }
}

/// What has to be remembered between two messages.
#[derive(Default)]
struct Reader {
    /// Calls to tools and subagents, by its id for them.
    calls: HashMap<String, u64>,
    /// Subagents, by its other id for them.
    tasks: HashMap<String, u64>,
    /// The text that is being written.
    live: Option<u64>,
    /// The next of it belongs to a new block. With `live` set, that one was given up
    /// half way, and the new one takes its place.
    fresh: bool,
    /// The answer whose tokens were counted last. It comes once for each of its blocks.
    counted: String,
    spent: Option<Spent>,
    /// Its commands in the background, by its id for each and as it describes them.
    behind: Vec<(String, String)>,
    /// Those of them that are not to end.
    servers: HashSet<String>,
}

/// Whether a command goes on until it is stopped, as far as it shows. An agent that left
/// one running has not stopped to wait for it.
fn serves(line: &str) -> bool {
    const WORDS: &[&str] = &["dev", "serve", "preview", "start", "storybook", "runserver", "http.server", "nodemon"];
    line.split(|c: char| c.is_whitespace() || ";|&()\"'".contains(c)).any(|w| WORDS.contains(&w))
}

/// The tokens that are new to the provider, from a count with these names for them.
fn new_tokens(usage: &Value, names: [&str; 3]) -> u64 {
    names.iter().filter_map(|n| usage[n].as_u64()).sum()
}

fn text(v: &Value) -> Option<String> {
    v.as_str().map(str::to_string)
}

/// A tool's output, which is a string or a list of parts.
fn output(content: &Value) -> Option<String> {
    let all = match content {
        Value::String(s) => s.clone(),
        Value::Array(parts) => parts.iter().map(|p| match p["type"].as_str() {
            Some("text") => p["text"].as_str().unwrap_or_default().to_string(),
            other => format!("[{}]", other.unwrap_or("?")),
        }).collect::<Vec<_>>().join("\n"),
        _ => return None,
    };
    // How it introduces what our own hook said.
    let all = all.strip_prefix("PreToolUse:").and_then(|a| a.split_once(" hook error: ")).map_or(&*all, |(_, why)| why);
    (!all.is_empty()).then(|| cut(all))
}

impl Link for Reader {
    fn say(&mut self, said: Said) -> Vec<Value> {
        vec![match said {
            Said::Start { id } => initialize(id),
            Said::Message { name, text } => message(name, text),
            Said::Interrupt { id } => interrupt(id),
            Said::Model { id, model } => set_model(id, model),
            Said::Reply { ask, reply: r } => reply(ask, r),
            Said::Gate { id, verdict: v } => verdict(id, v),
            Said::Changed { id, allowed, why, input } => changed(id, allowed, why, input),
            Said::Deny { id, why } => deny(id, why),
            Said::Heard { id } => heard(id),
            Said::Refuse { id, why } => refuse(id, why),
            Said::Unsupported { id } => unsupported(id),
        }]
    }

    fn passing(&self, m: &Value) -> bool {
        m["type"] == "stream_event"
    }

    fn model(&self, m: &Value) -> Option<String> {
        text(&m["model"]).filter(|_| m["type"] == "system" && m["subtype"] == "init")
    }

    fn commands(&self, m: &Value) -> Option<Vec<super::commands::Command>> {
        super::commands::read(m)
    }

    fn models(&self, m: &Value) -> Option<Vec<super::models::Model>> {
        super::models::read(m)
    }

    fn waits_for(&self) -> Option<&str> {
        self.behind.iter().find(|(id, _)| !self.servers.contains(id)).map(|(_, about)| about.as_str())
    }

    fn limits(&self, m: &Value) -> Option<super::budget::Said> {
        super::budget::read(m)
    }

    fn spent(&mut self) -> Option<Spent> {
        self.spent.take()
    }

    fn read(&mut self, m: &Value, log: &mut Log) -> Heard {
        let kind = m["type"].as_str().unwrap_or_default();
        match (kind, m["message"]["id"].as_str(), m["modelUsage"].as_object()) {
            // As it goes. What it writes is known only roughly here, and well at the end.
            ("assistant", Some(id), _) if self.counted != id => {
                self.counted = id.into();
                let names = ["input_tokens", "cache_creation_input_tokens", "output_tokens"];
                self.spent = Some(Spent::More(new_tokens(&m["message"]["usage"], names)));
            }
            // By model, its subagents' too, and from before it was resumed as well.
            ("result", _, Some(models)) if !models.is_empty() => {
                let names = ["inputTokens", "cacheCreationInputTokens", "outputTokens"];
                self.spent = Some(Spent::All(models.values().map(|m| new_tokens(m, names)).sum()));
            }
            _ => {}
        }
        match kind {
            "stream_event" if m["parent_tool_use_id"].is_null() => self.stream(&m["event"], log),
            "stream_event" => Heard::Nothing,
            "assistant" => self.assistant(m, log),
            "user" => {
                self.user(m, log);
                Heard::Nothing
            }
            "system" => self.system(m, log),
            "result" => {
                self.live = None;
                let stopped = m["terminal_reason"].as_str().is_some_and(|r| r.starts_with("aborted"));
                let error = m["is_error"].as_bool().unwrap_or(false).then(|| {
                    text(&m["result"]).filter(|r| !r.is_empty())
                        .or_else(|| text(&m["errors"][0]))
                        .unwrap_or_else(|| "Claude Code could not finish this.".into())
                });
                let of = match m["user_message_uuids"].as_array() {
                    Some(names) => Of::Messages(names.iter().filter_map(text).collect()),
                    None if m["origin"].is_object() => Of::Itself,
                    None => Of::Unsaid,
                };
                Heard::Over { stopped, error, of }
            }
            "control_response" => {
                let r = &m["response"];
                let error = (r["subtype"] == "error").then(|| text(&r["error"]).unwrap_or_default());
                Heard::Answered { id: text(&r["request_id"]).unwrap_or_default(), error }
            }
            "control_cancel_request" => Heard::Withdrawn(text(&m["request_id"]).unwrap_or_default()),
            "control_request" => self.asked(m, log),
            // Its bookkeeping. Of its limits, `limits` is asked.
            "command_lifecycle" | "rate_limit_event" | "keep_alive" | "tool_progress" | "tool_use_summary"
            | "auth_status" | "prompt_suggestion" => Heard::Nothing,
            _ => {
                log.push(None, Body::Other { name: kind.to_string(), data: cut_all(m) });
                Heard::Nothing
            }
        }
    }
}

impl Reader {
    /// What it writes, as it writes it.
    fn stream(&mut self, e: &Value, log: &mut Log) -> Heard {
        match e["type"].as_str() {
            Some("message_start") => Heard::Busy(Activity::Thinking),
            Some("content_block_start") => {
                self.fresh = true;
                Heard::Busy(match e["content_block"]["type"].as_str() {
                    Some("text") => Activity::Writing,
                    Some("tool_use") => Activity::Preparing,
                    _ => Activity::Thinking,
                })
            }
            Some("content_block_delta") => {
                if let Some(more) = e["delta"]["text"].as_str().filter(|t| !t.is_empty()) {
                    let over = std::mem::take(&mut self.fresh);
                    match self.live {
                        Some(id) => log.change(id, |body| {
                            if let Body::Text { text } = body {
                                if over {
                                    text.clear();
                                }
                                text.push_str(more);
                            }
                        }),
                        None => self.live = Some(log.push(None, Body::Text { text: more.to_string() })),
                    }
                }
                Heard::Nothing
            }
            _ => Heard::Nothing,
        }
    }

    /// The subagent a message is from. One whose start was not seen gets an item now,
    /// so that what it says is never taken for the main agent's.
    fn parent(&mut self, m: &Value, log: &mut Log) -> Option<u64> {
        let call = m["parent_tool_use_id"].as_str()?;
        Some(*self.calls.entry(call.to_string()).or_insert_with(|| {
            log.push(None, subagent(text(&m["task_description"]), text(&m["subagent_type"])))
        }))
    }

    /// One finished block, as a rule.
    fn assistant(&mut self, m: &Value, log: &mut Log) -> Heard {
        let parent = self.parent(m, log);
        for block in m["message"]["content"].as_array().into_iter().flatten() {
            match block["type"].as_str().unwrap_or_default() {
                "text" => {
                    let said = block["text"].as_str().unwrap_or_default().to_string();
                    if said.trim().is_empty() {
                        continue;
                    }
                    let body = if m["error"].is_string() {
                        Body::Failure { text: said }
                    } else {
                        Body::Text { text: said }
                    };
                    match self.live.filter(|_| parent.is_none()) {
                        Some(id) => {
                            self.live = None;
                            log.change(id, |b| *b = body);
                        }
                        None => {
                            log.push(parent, body);
                        }
                    }
                }
                "tool_use" => {
                    let (tool, input) = (text(&block["name"]).unwrap_or_default(), &block["input"]);
                    let body = if matches!(tool.as_str(), "Agent" | "Task") {
                        subagent(text(&input["description"]), text(&input["subagent_type"]))
                    } else {
                        Body::Tool { tool, input: cut_all(input), progress: Progress::Running, output: None }
                    };
                    let id = log.push(parent, body);
                    self.calls.insert(text(&block["id"]).unwrap_or_default(), id);
                }
                "thinking" | "redacted_thinking" => {}
                other => {
                    log.push(parent, Body::Other { name: other.to_string(), data: cut_all(block) });
                }
            }
        }
        // A tool runs now, or the next message is on its way: thinking is the nearest.
        if parent.is_none() { Heard::Busy(Activity::Thinking) } else { Heard::Nothing }
    }

    /// What came of the tools, and what a subagent was asked.
    fn user(&mut self, m: &Value, log: &mut Log) {
        let parent = self.parent(m, log);
        let content = &m["message"]["content"];
        let whole = [json!({ "type": "text", "text": content })];
        let blocks = content.as_array().map_or(&whole[..], Vec::as_slice);
        for block in blocks {
            match block["type"].as_str() {
                Some("tool_result") => {
                    let Some(&id) = block["tool_use_id"].as_str().and_then(|c| self.calls.get(c)) else { continue };
                    let came = if block["is_error"] == true { Progress::Failed } else { Progress::Done };
                    let (out, result) = (output(&block["content"]), &m["tool_use_result"]);
                    log.change(id, |body| match body {
                        Body::Tool { input, progress, output, .. } => {
                            (*progress, *output) = (came, out);
                            // What the person chose, beside what they were asked.
                            if let Some(answers) = result.get("answers").filter(|_| input.is_object()) {
                                input["answers"] = answers.clone();
                            }
                        }
                        // In the background, this says only that it was started.
                        Body::Subagent { progress, .. } if result["status"] != "async_launched" => *progress = came,
                        _ => {}
                    });
                }
                Some("text") => {
                    let said = block["text"].as_str().unwrap_or_default();
                    if parent.is_some() {
                        log.push(parent, Body::Person { text: cut(said), files: Vec::new(), from: None });
                    } else if let Some(printed) = said.strip_prefix("<local-command-stdout>") {
                        let printed = printed.trim_end().trim_end_matches("</local-command-stdout>").trim();
                        let printed = match m["local_command_run"]["command"].as_str() {
                            // That it was shortened is noted already.
                            Some("compact") => String::new(),
                            Some("model") => led_by(printed),
                            _ => cut(printed),
                        };
                        if !printed.is_empty() {
                            log.push(None, Body::Note { text: printed });
                        }
                    }
                    // Everything else is said to the agent on the person's behalf, by
                    // Claude Code or by us, and is in the log already or not for it.
                }
                _ => {}
            }
        }
    }

    fn system(&mut self, m: &Value, log: &mut Log) -> Heard {
        let what = m["subtype"].as_str().unwrap_or_default();
        match what {
            "init" => return text(&m["session_id"]).map_or(Heard::Nothing, Heard::Session),
            "compact_boundary" => {
                log.push(None, Body::Note { text: "The conversation was shortened to make room for more.".into() });
            }
            // All there are now. Subagents are in the log.
            "background_tasks_changed" => {
                let all = m["tasks"].as_array().into_iter().flatten().filter(|t| t["task_type"] == "local_bash");
                self.behind = all.filter_map(|t| Some((text(&t["task_id"])?, cut(t["description"].as_str().unwrap_or_default())))).collect();
                self.servers.retain(|id| self.behind.iter().any(|(b, _)| b == id));
            }
            "task_started" | "task_progress" | "task_updated" | "task_notification" => {
                let task = m["task_id"].as_str().unwrap_or_default();
                let call = m["tool_use_id"].as_str().and_then(|c| self.calls.get(c));
                let Some(id) = self.tasks.get(task).or(call).copied() else { return Heard::Nothing };
                // A command in the background is a task as well, and its item is a tool.
                if !matches!(log.body(id), Some(Body::Subagent { .. })) {
                    if let ("task_started", Some(Body::Tool { input, .. })) = (what, log.body(id)) {
                        if input["command"].as_str().is_some_and(serves) {
                            self.servers.insert(task.to_string());
                        }
                    }
                    return Heard::Nothing;
                }
                self.tasks.insert(task.to_string(), id);
                let status = m["status"].as_str().or(m["patch"]["status"].as_str());
                log.change(id, |body| {
                    let Body::Subagent { progress, now, tokens, .. } = body else { return };
                    if let Some(used) = m["usage"]["total_tokens"].as_u64() {
                        *tokens = used;
                    }
                    match (what, status) {
                        ("task_started", _) => *progress = Progress::Running,
                        ("task_progress", _) => *now = text(&m["description"]),
                        (_, Some("completed")) => *progress = Progress::Done,
                        (_, Some("failed" | "stopped" | "killed")) => *progress = Progress::Failed,
                        _ => {}
                    }
                    if *progress != Progress::Running {
                        *now = None;
                    }
                });
            }
            _ => {}
        }
        Heard::Nothing
    }

    fn asked(&self, m: &Value, log: &Log) -> Heard {
        let (id, r) = (text(&m["request_id"]).unwrap_or_default(), &m["request"]);
        let by_call = |c: &Value| c.as_str().and_then(|c| self.calls.get(c)).copied();
        match r["subtype"].as_str() {
            Some("hook_callback") if r["callback_id"] == GATE => Heard::Gate {
                id,
                tool: text(&r["input"]["tool_name"]).unwrap_or_default(),
                input: r["input"]["tool_input"].clone(),
                call: text(&r["input"]["tool_use_id"]).unwrap_or_default(),
                item: by_call(&r["input"]["tool_use_id"]),
                subagent: r["input"]["agent_id"].as_str().is_some_and(|a| !a.is_empty()),
            },
            Some("hook_callback") if r["callback_id"] == RAN => {
                let out = &r["input"]["tool_response"];
                // A call that failed has its error as a string.
                let printed = match out.as_str() {
                    Some(error) => error.to_string(),
                    None => [&out["stdout"], &out["stderr"]].iter().filter_map(|o| o.as_str()).collect::<Vec<_>>().join("\n"),
                };
                Heard::Ran { id, call: text(&r["input"]["tool_use_id"]).unwrap_or_default(), printed }
            }
            Some("can_use_tool") => {
                let by = r["agent_id"].as_str().and_then(|a| self.tasks.get(a)).and_then(|&i| log.body(i));
                let tool = text(&r["tool_name"]).unwrap_or_default();
                let always = r["permission_suggestions"].clone();
                Heard::Ask(Ask {
                    id,
                    call: text(&r["tool_use_id"]).unwrap_or_default(),
                    item: by_call(&r["tool_use_id"]),
                    input: cut_all(&r["input"]),
                    whole: r["input"].clone(),
                    reason: text(&r["decision_reason"]).filter(|r| !r.is_empty()),
                    about: None,
                    by: by.and_then(|b| match b {
                        Body::Subagent { title, .. } => Some(title.clone()),
                        _ => None,
                    }),
                    can_always: always.as_array().is_some_and(|a| !a.is_empty()),
                    always: for_now(always),
                    tool,
                })
            }
            _ => Heard::Unsupported(id),
        }
    }
}

/// Its suggestions may be to write a rule into the person's settings. What is
/// allowed here is allowed for the conversation and nowhere else.
fn for_now(mut suggestions: Value) -> Value {
    for s in suggestions.as_array_mut().into_iter().flatten() {
        s["destination"] = json!("session");
    }
    suggestions
}

fn subagent(title: Option<String>, agent_type: Option<String>) -> Body {
    Body::Subagent {
        title: title.unwrap_or_else(|| "Subagent".into()),
        agent_type: agent_type.unwrap_or_default(),
        progress: Progress::Running,
        now: None,
        tokens: 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::work::profiles::Profile;

    /// Three turns recorded from Claude Code 2.1.353, with ids, paths and figures
    /// taken out: two files read and a question, a subagent and a refused command,
    /// and a story that was interrupted.
    const RECORDED: &str = include_str!("../../tests/fixtures/claude-stream.jsonl");

    fn recorded() -> (Vec<Body>, Vec<Option<u64>>, Vec<Heard>) {
        let (mut reader, mut log) = (Reader::default(), Log::default());
        let heard = RECORDED.lines().map(|l| reader.read(&serde_json::from_str(l).unwrap(), &mut log)).collect();
        let (items, _) = log.after(0);
        let mut items: Vec<_> = items.into_iter().cloned().collect();
        items.sort_by_key(|i| i.id);
        (items.iter().map(|i| i.body.clone()).collect(), items.iter().map(|i| i.parent).collect(), heard)
    }

    #[test]
    fn another_model_is_said_by_its_full_name() {
        assert_eq!(led_by("Set model to `sonnet (claude-sonnet-5-6)`"), "From here on it is led by claude-sonnet-5-6.");
        assert_eq!(led_by("Set model to the default"), "Set model to the default");
        assert_eq!(set_model("m", "haiku")["request"], json!({ "subtype": "set_model", "model": "haiku" }));
        assert_eq!(set_model("m", "")["request"], json!({ "subtype": "set_model" }));
    }

    #[test]
    fn a_recorded_conversation_becomes_items() {
        let (items, parents, _) = recorded();
        let short: Vec<String> = items.iter().map(|i| match i {
            Body::Person { .. } => "person".into(),
            Body::Text { text } => format!("text {}", text.chars().take(15).collect::<String>()),
            Body::Tool { tool, progress, output, .. } => format!("{tool} {progress:?} {}", output.is_some()),
            Body::Subagent { title, agent_type, progress, now, .. } => format!("{agent_type}: {title} {progress:?} {now:?}"),
            other => format!("{other:?}"),
        }).collect();
        assert_eq!(short, [
            "Read Done true", "Read Done true", "text `cart.js` expor", "AskUserQuestion Done true",
            "text You prefer blue",
            "Explore: Count files in directory Done None", "person", "Bash Done true", "text The directory `",
            "Bash Failed true", "text The file count ", "text **The Keeper's ",
        ]);
        assert!(matches!(&items[9], Body::Tool { output: Some(o), .. } if o == "This is a chat: it changes nothing."));
        let subagent = Some(5);
        assert_eq!(parents[5..10], [None, subagent, subagent, subagent, None]);
        let Body::Tool { input, .. } = &items[3] else { panic!() };
        assert_eq!(input["answers"], json!({ "Which colour do you prefer: red or blue?": "Blue" }));
        // What was written up to the interruption, once, and not once more for the
        // message that closes it.
        let Body::Text { text } = &items[11] else { panic!() };
        assert_eq!(text.matches("The Keeper's Last Lamp").count(), 1);
    }

    #[test]
    fn a_recorded_conversation_asks_for_what_it_needs() {
        let (_, _, heard) = recorded();
        let count = |f: fn(&Heard) -> bool| heard.iter().filter(|h| f(h)).count();
        assert_eq!(count(|h| matches!(h, Heard::Gate { .. })), 6);
        assert!(heard.iter().any(|h| matches!(h, Heard::Ask(a) if a.tool == "AskUserQuestion" && a.item == Some(3) && !a.can_always)));
        assert!(heard.contains(&Heard::Answered { id: "stop".into(), error: None }));
        assert_eq!(count(|h| matches!(h, Heard::Over { stopped: false, error: None, .. })), 2);
        assert_eq!(count(|h| matches!(h, Heard::Over { stopped: true, .. })), 1);
        assert_eq!(count(|h| matches!(h, Heard::Session(_))), 3);
        // Nothing in an ordinary conversation is unknown to this.
        assert!(!recorded().0.iter().any(|b| matches!(b, Body::Other { .. })));
    }

    /// Text can be read while it is being written.
    #[test]
    fn text_grows_in_one_item() {
        let (mut reader, mut log) = (Reader::default(), Log::default());
        let mut read = |m: Value| { reader.read(&m, &mut log); log.after(0).0.iter().map(|i| i.body.clone()).collect::<Vec<_>>() };
        let start = json!({ "type": "stream_event", "event": { "type": "content_block_start", "content_block": { "type": "text" } } });
        let delta = |t: &str| json!({ "type": "stream_event", "event": { "type": "content_block_delta", "delta": { "text": t } } });
        let is = |t: &str| vec![Body::Text { text: t.into() }];
        assert!(read(start.clone()).is_empty());
        read(delta("One"));
        assert_eq!(read(delta(" two")), is("One two"));
        // The connection broke and it begins again.
        read(start);
        assert_eq!(read(delta("Uno")), is("Uno"));
        assert_eq!(read(json!({ "type": "assistant", "message": { "content": [{ "type": "text", "text": "Uno due" }] } })), is("Uno due"));
    }

    #[test]
    fn what_it_does_not_know_is_kept() {
        let (mut reader, mut log) = (Reader::default(), Log::default());
        reader.read(&json!({ "type": "hologram", "n": 1 }), &mut log);
        reader.read(&json!({ "type": "assistant", "message": { "content": [{ "type": "smell" }] } }), &mut log);
        let names: Vec<_> = log.after(0).0.iter().map(|i| match &i.body { Body::Other { name, .. } => name.clone(), _ => panic!() }).collect();
        assert_eq!(names, ["hologram", "smell"]);
    }

    #[test]
    fn a_background_subagent_runs_until_it_says_otherwise() {
        let (mut reader, mut log) = (Reader::default(), Log::default());
        for m in [
            json!({ "type": "assistant", "message": { "content": [{ "type": "tool_use", "id": "t", "name": "Agent", "input": { "description": "look" } }] } }),
            json!({ "type": "system", "subtype": "task_started", "task_id": "a", "tool_use_id": "t" }),
            json!({ "type": "user", "tool_use_result": { "status": "async_launched" }, "message": { "content": [{ "type": "tool_result", "tool_use_id": "t", "content": "started" }] } }),
        ] {
            reader.read(&m, &mut log);
        }
        assert!(log.subagent_running());
        reader.read(&json!({ "type": "system", "subtype": "task_notification", "task_id": "a", "status": "completed" }), &mut log);
        assert!(!log.subagent_running());
    }

    #[test]
    fn a_background_command_is_waited_for_unless_it_never_ends() {
        let (mut reader, mut log) = (Reader::default(), Log::default());
        let mut begin = |reader: &mut Reader, id: &str, line: &str| for m in [
            json!({ "type": "assistant", "message": { "content": [{ "type": "tool_use", "id": id, "name": "Bash", "input": { "command": line } }] } }),
            json!({ "type": "system", "subtype": "background_tasks_changed", "tasks": [{ "task_id": id, "task_type": "local_bash", "description": "Watch the checks" }, { "task_id": "a", "task_type": "local_agent", "description": "look" }] }),
            json!({ "type": "system", "subtype": "task_started", "task_id": id, "tool_use_id": id, "task_type": "local_bash" }),
        ] {
            reader.read(&m, &mut log);
        };
        begin(&mut reader, "s", "cd web && npm run dev");
        assert_eq!(reader.waits_for(), None);
        begin(&mut reader, "w", "gh run watch 5 --exit-status");
        assert_eq!(reader.waits_for(), Some("Watch the checks"));
        reader.read(&json!({ "type": "system", "subtype": "background_tasks_changed", "tasks": [] }), &mut Log::default());
        assert_eq!(reader.waits_for(), None);
    }

    fn memory() -> crate::memory::Server {
        crate::memory::Server { program: "/app/cowork_memory".into(), args: vec!["mcp".into()] }
    }

    #[test]
    fn all_it_is_told_is_one_prompt_and_nothing_is_taken_for_a_server() {
        let instructions = super::super::instructions::instructions(None, "", true);
        let args = args(&Start { instructions, memory: Some(memory()), resume: Some("abc"), ..Start::default() });
        assert_eq!(args.iter().filter(|a| *a == "--append-system-prompt").count(), 1);
        assert!(args.windows(2).any(|w| w == ["--permission-mode", "default"]));
        assert!(!args.iter().any(|a| a == "--model"));
        let at = args.iter().position(|a| a == "--append-system-prompt").unwrap();
        assert!(args[at + 1].contains(super::super::instructions::CHAT) && args[at + 1].contains("search_memory"));
        let servers = args.iter().position(|a| a == "--mcp-config").unwrap();
        assert!(args[servers + 2].starts_with("--"));
        assert_eq!(args[args.len() - 2..], ["--resume", "abc"]);
    }

    #[test]
    fn a_profile_chooses_the_model_and_the_endpoint() {
        let profile = Profile { name: "Work".into(), model: Some("claude-sonnet-5-5".into()), ..Profile::default() };
        let args = args(&Start { profile: Some(&profile), ..Start::default() });
        assert!(args.windows(2).any(|w| w == ["--model", "claude-sonnet-5-5"]));
        assert_eq!(ClaudeCode.endpoint("https://llm.example.com"), [("ANTHROPIC_BASE_URL".to_string(), "https://llm.example.com".to_string())]);
    }

    #[test]
    fn allowing_for_good_stays_in_the_conversation() {
        let (reader, log) = (Reader::default(), Log::default());
        let asked = json!({ "type": "control_request", "request_id": "r", "request": {
            "subtype": "can_use_tool", "tool_name": "WebFetch", "input": { "url": "x" },
            "permission_suggestions": [{ "type": "addRules", "destination": "localSettings" }],
        } });
        let Heard::Ask(ask) = reader.asked(&asked, &log) else { panic!() };
        assert!(ask.can_always);
        let said = reply(&ask, &Reply { allow: true, always: true, ..Default::default() });
        assert_eq!(said["response"]["response"]["updatedPermissions"][0]["destination"], "session");
        let said = reply(&ask, &Reply { allow: true, ..Default::default() });
        assert!(said["response"]["response"].get("updatedPermissions").is_none());
    }

    #[test]
    fn a_name_is_a_uuid_and_never_the_same() {
        let (a, b) = (name(), name());
        assert_ne!(a, b);
        let parts: Vec<usize> = a.split('-').map(str::len).collect();
        assert_eq!(parts, [8, 4, 4, 4, 12]);
        assert!(a.as_bytes()[14] == b'4' && b"89ab".contains(&a.as_bytes()[19]), "{a}");
    }

    #[test]
    fn only_a_nested_run_loses_its_variables() {
        let vars = |all: &[&str]| inherited(&mut all.iter().map(|v| v.to_string()));
        assert!(vars(&["CLAUDE_CODE_USE_BEDROCK", "PATH"]).is_empty());
        assert_eq!(vars(&["CLAUDECODE", "CLAUDE_CODE_ENTRYPOINT", "CLAUDE_CONFIG_DIR", "PATH"]), ["CLAUDECODE", "CLAUDE_CODE_ENTRYPOINT"]);
    }

    #[test]
    fn the_deck_s_tools_and_the_memory_s_go_beside_the_person_s_own() {
        let tools = Some(("/app/cowork_report".to_string(), vec!["tools".to_string(), "4100".into(), "word".into()]));
        let with = args(&Start { memory: Some(memory()), tools: tools.clone(), ..Start::default() });
        let at = with.iter().position(|a| a == "--mcp-config").unwrap();
        let servers: Value = serde_json::from_str(&with[at + 1]).unwrap();
        assert_eq!(servers["mcpServers"]["cowork"]["args"], json!(["tools", "4100", "word"]));
        assert_eq!(servers["mcpServers"]["cowork-memory"], json!({ "command": "/app/cowork_memory", "args": ["mcp"] }));
        assert_eq!(with[at + 2], "--append-system-prompt");
        assert!(!with.iter().any(|a| a == "--strict-mcp-config" || a == "--settings"));
        assert!(!args(&Start::default()).contains(&"--mcp-config".to_string()));
        let recalls = args(&Start { recall: Some("ask memory".into()), ..Start::default() });
        assert!(recalls.windows(2).any(|w| w[0] == "--settings" && w[1].contains("UserPromptSubmit") && w[1].contains("ask memory")));
    }

    #[test]
    fn tokens_are_counted_once_an_answer_and_put_right_at_the_end() {
        let (mut reader, mut log) = (Reader::default(), Log::default());
        let answer = json!({ "type": "assistant", "message": { "id": "m1", "content": [], "usage": {
            "input_tokens": 2, "cache_creation_input_tokens": 100, "cache_read_input_tokens": 5000, "output_tokens": 8 } } });
        let mut spent = |m: &Value| { reader.read(m, &mut log); reader.spent() };
        assert_eq!(spent(&answer), Some(Spent::More(110)));
        assert_eq!(spent(&answer), None, "another block of the same");
        let over = json!({ "type": "result", "modelUsage": {
            "big": { "inputTokens": 6, "outputTokens": 209, "cacheReadInputTokens": 62869, "cacheCreationInputTokens": 13871 },
            "small": { "inputTokens": 1, "outputTokens": 1, "cacheCreationInputTokens": 0 } } });
        assert_eq!(spent(&over), Some(Spent::All(14088)));
        assert_eq!(spent(&json!({ "type": "result" })), None);
    }
}
