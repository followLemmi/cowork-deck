//! Claude Code, spoken to over its stdin and stdout: the one place that knows what
//! its messages look like (ADR-0020).
//!
//! What it sends becomes items in the [`Log`], and whatever calls for more than
//! that comes back as [`Heard`].

use super::chat::Verdict;
use super::log::Log;
use super::model::{cut, cut_all, Activity, Ask, Body, Progress, Reply};
use serde_json::{json, Value};
use std::collections::HashMap;

/// The name of our hook, which it calls before every tool.
const GATE: &str = "gate";
/// The name of our hook after a command, which says it is over.
const RAN: &str = "ran";

const CHAT: &str = "This is a chat. You may read and discuss the code but not change anything. Its issues, \
    pull requests and their checks are yours to read too, in this repository, with `gh` commands that only read: \
    `gh issue list`, `gh pr view`, `gh pr checks`, `gh run view --log-failed`, and `gh api` on a quoted \
    'repos/{owner}/{repo}/...' path.\n\nWhen the person asks for a plan, or for the work to be broken into tasks, \
    end your reply with it in a fenced code block whose language is `plan`, holding JSON: {\"title\": the goal, \
    \"tasks\": [{\"title\": ..., \"brief\": what to build and how to tell it is done, \"after\": [the numbers, \
    counting from 1, of the tasks whose pull requests are to be merged before it starts]}]}. Make each task the size \
    of one pull request, in the order they are to be done. The person edits the plan and makes the tasks of it; \
    you cannot make them yourself.";

const TASK: &str = "You work on a task, in a copy of the project that is yours alone, on a branch of its own. \
    The person works elsewhere and sees only what you commit and what you write here. Commit as you get things \
    done, the way this project does. The branch has a provisional name: before your first commit, rename it to \
    say what the task is, the way this project names branches. Do not switch to another one, and do not make \
    further worktrees. You may do anything inside the copy. What reaches beyond it, such as pushing, pull \
    requests, containers, databases and connected services, is put to the person when you try it, so try it \
    only when it is wanted.";

/// What every agent is told of the tasks it notices along the way (ADR-0029).
const FILE_TASK: &str = "When the person asks you to make a task of something, as an aside to what you are \
    doing, end your reply with it in a fenced code block whose language is `task`, holding JSON: {\"title\": ..., \
    \"brief\": what to build and how to tell it is done}. The person sees a card and makes the task with one \
    click; nothing starts, and you go on with what you were doing. You cannot make it yourself.";

/// What an agent at work on a task is told: [`TASK`], and what the project's recipe
/// says of its checks and port, and of a setup that failed.
pub fn task_prompt(recipe: Option<&crate::work::recipe::Recipe>, port: u16, setup: Option<String>, agent: Option<u32>) -> String {
    let mut prompt = match agent {
        None => TASK.to_string(),
        Some(n) => HELPER.replace("{n}", &n.to_string()),
    };
    if let Some(checks) = recipe.map(|r| &r.checks).filter(|c| !c.is_empty()) {
        let list = checks.iter().map(|c| format!("`{c}`")).collect::<Vec<_>>().join(", ");
        prompt.push_str(&format!("\n\nThe project decides whether work is right with these commands, run in this \
            folder: {list}. Run them before you say the work is done."));
    }
    if port != 0 {
        prompt.push_str(&format!("\n\nThis copy has a port of its own, {port}, in ${}. Start a server on it rather \
            than on the project's usual one, which another copy may be using.", crate::work::recipe::PORT));
    }
    if let Some(setup) = setup {
        prompt.push_str("\n\n");
        prompt.push_str(&setup);
    }
    prompt
}

/// What another agent on a task is told in place of [`TASK`].
const HELPER: &str = "You are agent {n} on a task that other agents work on too. You work in a copy of the project \
    that is yours alone, on a branch of your own. Commit as you get things done, the way this project does. Keep \
    the branch's name, do not push it, and open no pull request: when you stop, cowork-deck brings your commits \
    into the task's branch, and the task's first agent sees to the pull request. If your work conflicts with \
    theirs you are told, and asked to settle it in your branch. Do not switch to another branch, and do not make \
    further worktrees. You may do anything inside the copy. What reaches beyond it is put to the person when you \
    try it.";

/// How it is started, after the program's name. `task` is what one at work on a task
/// is told, and a chat is `None`.
pub fn args(task: Option<String>, memory: Vec<String>, settings: Option<String>, resume: Option<&str>) -> Vec<String> {
    let mut args: Vec<String> = [
        "-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose",
        "--include-partial-messages", "--forward-subagent-text", "--permission-prompt-tool", "stdio",
        "--permission-mode", "default",
    ].map(String::from).into();
    // Only the last of two such prompts is taken, so they go in one.
    let mut prompt = task.unwrap_or_else(|| CHAT.to_string());
    prompt.push_str("\n\n");
    prompt.push_str(FILE_TASK);
    let mut memory = memory.into_iter();
    while let Some(arg) = memory.next() {
        if arg == "--append-system-prompt" {
            prompt.push_str("\n\n");
            prompt.push_str(&memory.next().unwrap_or_default());
        } else {
            args.push(arg);
        }
    }
    // After the memory's `--mcp-config`, which takes everything up to the next flag.
    args.extend(["--append-system-prompt".into(), prompt]);
    if let Some(settings) = settings {
        args.extend(["--settings".into(), settings]);
    }
    if let Some(session) = resume {
        args.extend(["--resume".into(), session.into()]);
    }
    args
}

/// The variables an agent must not inherit when we run inside another one, or it
/// takes itself for a part of that.
pub fn inherited(vars: impl Iterator<Item = String>) -> Vec<String> {
    let all: Vec<String> = vars.collect();
    if !all.iter().any(|v| v == "CLAUDECODE") {
        return Vec::new();
    }
    let kept = ["CLAUDE_CONFIG_DIR", "CLAUDE_CODE_OAUTH_TOKEN"];
    all.into_iter().filter(|v| v.starts_with("CLAUDE") && !kept.contains(&v.as_str())).collect()
}

/// Whether it ended because it has no such conversation to resume. It deletes old
/// ones by itself after a month.
pub fn forgotten(complaint: &str) -> bool {
    complaint.contains("No conversation found")
}

/// The first thing to send. Nothing may be asked of it before this was answered,
/// because until then our hook is not in place.
pub fn initialize(id: &str) -> Value {
    request(id, json!({
        "subtype": "initialize",
        "hooks": {
            "PreToolUse": [{ "matcher": "", "hookCallbackIds": [GATE], "timeout": 600 }],
            "PostToolUse": [{ "matcher": "Bash", "hookCallbackIds": [RAN] }],
        },
    }))
}

pub fn interrupt(id: &str) -> Value {
    request(id, json!({ "subtype": "interrupt" }))
}

/// Under a name of ours, which comes back with the end of the turn it began.
pub fn message(name: &str, text: &str) -> Value {
    json!({ "type": "user", "uuid": name, "message": { "role": "user", "content": text }, "parent_tool_use_id": null })
}

/// A name for a message. It has to look like a UUID.
pub fn name() -> String {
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

pub fn unsupported(id: &str) -> Value {
    let response = json!({ "subtype": "error", "request_id": id, "error": "cowork-deck does not do this" });
    json!({ "type": "control_response", "response": response })
}

/// What our hook says.
pub fn verdict(id: &str, verdict: &Verdict) -> Value {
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
pub fn changed(id: &str, allowed: bool, why: &str, input: &Value) -> Value {
    let decision = if allowed { "allow" } else { "ask" };
    respond(id, json!({ "hookSpecificOutput": {
        "hookEventName": "PreToolUse", "permissionDecision": decision, "permissionDecisionReason": why,
        "updatedInput": input,
    } }))
}

/// Our hook refuses, for a reason that is not always the same.
pub fn deny(id: &str, why: &str) -> Value {
    respond(id, json!({ "hookSpecificOutput": {
        "hookEventName": "PreToolUse", "permissionDecision": "deny", "permissionDecisionReason": why,
    } }))
}

/// Our hook after a command has nothing to say.
pub fn heard(id: &str) -> Value {
    respond(id, json!({}))
}

pub fn refuse(id: &str, why: &str) -> Value {
    respond(id, json!({ "behavior": "deny", "message": why }))
}

/// What a person said to `ask`.
pub fn reply(ask: &Ask, reply: &Reply) -> Value {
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

/// What a message asks of whoever runs the conversation.
#[derive(Debug, PartialEq)]
pub enum Heard {
    /// It is in the log, or is of no interest.
    Nothing,
    /// The name it has for this conversation, to resume it by.
    Session(String),
    /// It answered a request of ours.
    Answered { id: String, error: Option<String> },
    /// Our hook is asked about a tool. `call` names the call, and `subagent` says a
    /// subagent makes it.
    Gate { id: String, tool: String, input: Value, call: String, subagent: bool },
    /// A command is over, and printed this.
    Ran { id: String, call: String, printed: String },
    Ask(Ask),
    /// What it asked needs no answer any more.
    Withdrawn(String),
    /// It asks for something we do not do.
    Unsupported(String),
    /// The main agent is at something, whoever set it off.
    Busy(Activity),
    /// The turn is over: the one these messages began, or one it began by itself when
    /// a subagent in the background was done.
    Over { stopped: bool, error: Option<String>, of: Of },
}

#[derive(Debug, PartialEq)]
pub enum Of {
    Messages(Vec<String>),
    Itself,
    /// It does not say, as older ones do not.
    Unsaid,
}

/// What has to be remembered between two messages.
#[derive(Default)]
pub struct Reader {
    /// Calls to tools and subagents, by its id for them.
    calls: HashMap<String, u64>,
    /// Subagents, by its other id for them.
    tasks: HashMap<String, u64>,
    /// The text that is being written.
    live: Option<u64>,
    /// The next of it belongs to a new block. With `live` set, that one was given up
    /// half way, and the new one takes its place.
    fresh: bool,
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

impl Reader {
    pub fn read(&mut self, m: &Value, log: &mut Log) -> Heard {
        let kind = m["type"].as_str().unwrap_or_default();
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
            // Its bookkeeping.
            "command_lifecycle" | "rate_limit_event" | "keep_alive" | "tool_progress" | "tool_use_summary"
            | "auth_status" | "prompt_suggestion" => Heard::Nothing,
            _ => {
                log.push(None, Body::Other { name: kind.to_string(), data: cut_all(m) });
                Heard::Nothing
            }
        }
    }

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
                        log.push(parent, Body::Person { text: cut(said) });
                    } else if let Some(printed) = said.strip_prefix("<local-command-stdout>") {
                        let printed = printed.trim_end().trim_end_matches("</local-command-stdout>").trim();
                        if !printed.is_empty() {
                            log.push(None, Body::Note { text: cut(printed) });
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
            "task_started" | "task_progress" | "task_updated" | "task_notification" => {
                let task = m["task_id"].as_str().unwrap_or_default();
                let call = m["tool_use_id"].as_str().and_then(|c| self.calls.get(c));
                let Some(id) = self.tasks.get(task).or(call).copied() else { return Heard::Nothing };
                // A command in the background is a task as well, and its item is a tool.
                if !matches!(log.body(id), Some(Body::Subagent { .. })) {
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
                    item: by_call(&r["tool_use_id"]),
                    input: cut_all(&r["input"]),
                    whole: r["input"].clone(),
                    reason: text(&r["decision_reason"]).filter(|r| !r.is_empty()),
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
    fn the_two_prompts_are_one_and_nothing_is_taken_for_a_server() {
        let memory = ["--mcp-config", "{}", "--append-system-prompt", "Remember."].map(String::from).to_vec();
        let args = args(None, memory, None, Some("abc"));
        assert_eq!(args.iter().filter(|a| *a == "--append-system-prompt").count(), 1);
        let at = args.iter().position(|a| a == "--append-system-prompt").unwrap();
        assert!(args[at + 1].contains(CHAT) && args[at + 1].contains("Remember."));
        let servers = args.iter().position(|a| a == "--mcp-config").unwrap();
        assert!(args[servers + 2].starts_with("--"));
        assert_eq!(args[args.len() - 2..], ["--resume", "abc"]);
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
        let vars = |all: &[&str]| inherited(all.iter().map(|v| v.to_string()).collect::<Vec<_>>().into_iter());
        assert!(vars(&["CLAUDE_CODE_USE_BEDROCK", "PATH"]).is_empty());
        assert_eq!(vars(&["CLAUDECODE", "CLAUDE_CODE_ENTRYPOINT", "CLAUDE_CONFIG_DIR", "PATH"]), ["CLAUDECODE", "CLAUDE_CODE_ENTRYPOINT"]);
    }
}
