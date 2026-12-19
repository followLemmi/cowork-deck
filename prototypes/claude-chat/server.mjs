// PROTOTYPE for #548, throwaway. Question: can the deck draw a whole conversation over the
// unmodified `claude` binary? Nothing is persisted; close it and the list is gone.
// Run: node prototypes/claude-chat/server.mjs [folder ...]
import { spawn, execFile } from "node:child_process";
import { createServer } from "node:http";
import { createInterface } from "node:readline";
import { randomUUID, randomBytes } from "node:crypto";
import { readFile, mkdir, writeFile, stat, rm } from "node:fs/promises";
import { homedir } from "node:os";
import { join, basename, resolve, extname } from "node:path";
import { fileURLToPath } from "node:url";

const HERE = fileURLToPath(new URL(".", import.meta.url));
const ROOT = join(homedir(), ".cache", "cowork-deck-prototype");
const PORT = +(process.env.PORT || 4548), TOKEN = process.env.DECK_TOKEN || randomBytes(16).toString("hex");
const sh = (cmd, args, cwd) => new Promise((ok, no) => execFile(cmd, args, { cwd, maxBuffer: 3e7 }, (e, out, err) => e ? no(new Error(err.trim() || e.message)) : ok(out)));
const git = (cwd, ...a) => sh("git", a, cwd);

// Started from inside another Claude Code session, the child would think it is nested.
const env = { ...process.env, CLAUDE_CODE_ENABLE_SDK_FILE_CHECKPOINTING: "true" };
if (env.CLAUDECODE) for (const k of Object.keys(env)) if (/^CLAUDE/.test(k) && !/CONFIG_DIR|OAUTH_TOKEN$|CHECKPOINTING/.test(k)) delete env[k];

const sessions = new Map(), clients = new Set(), projects = [];
const info = { commands: [], models: [], limits: null, version: "", error: "" };
const emit = o => { const l = `data: ${JSON.stringify(o)}\n\n`; for (const c of clients) c.write(l); };
const view = s => ({ id: s.id, title: s.title, mode: s.mode, project: s.project, cwd: s.cwd, branch: s.branch, model: s.model, state: s.state, now: s.now, queue: s.queue, asks: [...s.asks.values()], plan: s.plan, from: s.from });
const meta = s => emit({ t: "session", s: view(s) });
const log = (s, m) => { if (m.type !== "stream_event") s.events.push(m); emit({ t: "event", id: s.id, m }); };

/* ---- What an agent may do. Deterministic, and above the person's own allow rules. ---- */
const READ_TOOLS = /^(Read|Glob|Grep|WebSearch|WebFetch|Agent|Task|TaskOutput|TodoWrite|ToolSearch|Skill|AskUserQuestion|ListMcpResourcesTool|ReadMcpResourceTool)$/;
const READ_CMD = /^(ls|cat|head|tail|wc|pwd|echo|true|file|stat|du|tree|jq|cut|uniq|nl|grep|cd|(rg(?!.*--pre))|(find(?!.*-(delete|exec|ok|fprint|fls)))|(git (branch( --show-current| --list| -[avr]+)?$|remote( -v)?$|worktree list|config --get|merge-base|ls-tree))|(git (status|log|show|diff|blame|ls-files|rev-parse|grep)(?!.*(--output|--ext-diff|--open-files-in-pager|\s-O))))(\s|$)/;
// Splits a command line into its simple commands, or returns null when it cannot be judged.
function parts(c) {
  c = c.replace(/2>&1|[12&]?>\s*\/dev\/null(?![\w.\/-])/g, "");
  // The way Claude Code writes commit messages: a quoted here-document is plain text.
  c = c.replace(/\$\(cat <<'(\w+)'\n([\s\S]*?)\n\1\n\s*\)/g, (all, end, body) => body.split("\n").includes(end) ? all : "text");
  const out = []; let cur = "", q = "";
  for (let i = 0; i < c.length; i++) {
    const x = c[i];
    if (q !== "'" && (x === "`" || x === "\\" || (x === "$" && c[i + 1] === "("))) return null;
    if (q) { if (x === q) q = ""; cur += x === "\n" ? " " : x; }
    else if (x === "'" || x === '"') { q = x; cur += x; }
    else if (/[<>(){}]/.test(x)) return null;
    else if (/[;|&\n]/.test(x)) { if (x === "&" && c[i + 1] !== "&" && c[i - 1] !== "&") return null; out.push(cur); cur = ""; }
    else cur += x;
  }
  return q ? null : [...out, cur].map(p => p.trim()).filter(Boolean);
}
const readOnly = c => !!parts(c)?.every(p => READ_CMD.test(p));
// Running the project's own checks and committing to the task's branch need no question.
const ROUTINE = /^(npm (t|test|ci|run [\w:-]+)|pnpm (test|run [\w:-]+)|yarn (test|run [\w:-]+)|npx (vitest|jest|tsc|eslint|playwright test)|node --test|cargo (build|test|check|clippy|fmt|nextest)|pytest|go (test|build|vet)|git (add|commit))(\s|$)/;
const routine = c => !!parts(c)?.every(p => READ_CMD.test(p) || ROUTINE.test(p)) && !parts(c).some(p => OUTWARD.test(p.replace(/"[^"]*"|'[^']*'/g, "")));
const OUTWARD = /\bgit\b[^;&|]*\b(push|remote (add|set-url|update))\b|\bgh\b|\bmigrat|\b(docker|podman|sudo|curl|wget|ssh|scp|kubectl|terraform)\b|\b(npm|cargo|pnpm|yarn) publish\b/;
const HEAVY = /\b(npm (t|test|ci|i|install|run)|npx|pnpm|yarn|vitest|jest|playwright|tsc|cargo (build|test|check|clippy|run|nextest)|pytest|go (test|build)|make|gradlew?|mvn|docker|podman)\b|\bnode\b[^;&|]*test/;
const decide = (d, why) => ({ hookSpecificOutput: { hookEventName: "PreToolUse", permissionDecision: d, permissionDecisionReason: why } });

// One heavy command at a time for the whole host.
const heavy = { running: null, waiting: [] };
const heavyView = () => emit({ t: "heavy", running: heavy.running && pick(heavy.running), waiting: heavy.waiting.map(pick) });
const pick = h => ({ id: h.s.id, title: h.s.title, cmd: h.cmd });
const release = f => {
  heavy.waiting = heavy.waiting.filter(h => !f(h) || (h.go(false), false));
  if (heavy.running && f(heavy.running)) heavy.running = null;
  if (!heavy.running && (heavy.running = heavy.waiting.shift() || null)) heavy.running.go(true);
  heavyView();
};
const slot = (s, cmd, tool) => new Promise(ok => {
  const h = { s, cmd, tool, go: ok };
  setTimeout(() => heavy.waiting.includes(h) && release(x => x === h), 540e3).unref();
  if (heavy.running) heavy.waiting.push(h); else { heavy.running = h; ok(true); }
  heavyView();
});

async function gate(s, i) {
  const n = i.tool_name, cmd = i.tool_input?.command || "";
  if (s.mode === "chat") {
    if (n.startsWith("mcp__")) return decide("ask", "A chat asks before using a connected service.");
    if (n === "Bash") return readOnly(cmd) ? {} : decide("deny", "This is a chat: it reads code and changes nothing. Use plain read commands, or tell the person to switch to Task.");
    return READ_TOOLS.test(n) ? {} : decide("deny", "This is a chat: it changes nothing. Describe the change instead, or tell the person to switch to Task.");
  }
  if (n.startsWith("mcp__") && !/_(get|list|read|search|query|find|fetch)/i.test(n)) return decide("ask", "This acts on a connected service.");
  if (!/^(Bash|Monitor)$/.test(n)) return {};
  if (HEAVY.test(cmd)) {
    if (i.agent_id) return decide("deny", "Subagents may not run tests, builds or containers on this machine. Report what should be run, and the main agent will run it.");
    if (n === "Monitor" || i.tool_input.run_in_background) return decide("deny", "Run tests and builds in the foreground, with Bash.");
    if (!routine(cmd)) return decide("ask", OUTWARD.test(cmd) ? "This reaches outside the working copy." : ""); // it takes its place in the queue once allowed
    if (!await slot(s, cmd, i.tool_use_id)) return decide("deny", "The machine stayed busy for too long. Try again later.");
  }
  return OUTWARD.test(cmd.replace(/<<'(\w+)'\n[\s\S]*?\n\1\n/g, "").replace(/(-m|--message)[= ]*("[^"]*"|'[^']*')/g, "")) ? decide("ask", "This reaches outside the working copy.") : {};
}

function permission(s, id, r) {
  const cmd = r.input?.command || "";
  if (s.allowed.has(cmd) && HEAVY.test(cmd)) return void slot(s, cmd, r.tool_use_id).then(ok => answer(s, id, ok ? { behavior: "allow", updatedInput: r.input } : { behavior: "deny", message: "The machine stayed busy for too long." }));
  if (s.mode === "task" && r.tool_name === "Bash" && r.decision_reason_type !== "hook" && routine(cmd))
    return answer(s, id, { behavior: "allow", updatedInput: r.input });
  s.asks.set(id, { id, use: r.tool_use_id, tool: r.tool_name, input: r.input, reason: r.decision_reason, agent: r.agent_id, always: !!r.permission_suggestions?.length, suggestions: r.permission_suggestions });
  s.state = "wait"; meta(s);
}

/* ---- One child process per conversation ---- */
const write = (s, o) => s.proc?.stdin.writable && s.proc.stdin.write(JSON.stringify(o) + "\n");
const answer = (s, id, response) => write(s, { type: "control_response", response: { subtype: "success", request_id: id, response } });
const control = (s, request) => new Promise((ok, no) => {
  if (!s.proc) return no(new Error("The agent is not running."));
  const id = randomUUID(); s.calls.set(id, { ok, no }); write(s, { type: "control_request", request_id: id, request });
});

function start(s, extra = []) {
  const args = ["-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose", "--include-partial-messages", "--forward-subagent-text",
    "--permission-prompt-tool", "stdio", "--permission-mode", s.mode === "task" ? "acceptEdits" : "default", ...(s.model ? ["--model", s.model] : []),
    "--append-system-prompt", s.mode === "task"
      ? `You are working on a task in its own copy of the project, at ${s.cwd} on branch ${s.branch}. Change files only there, even if the conversation mentions the same files elsewhere. Commit your work to this branch when it is complete.`
      : "This is a chat. You may read and discuss the code but not change anything.", ...extra];
  const p = s.proc = spawn("claude", args, { cwd: s.cwd, env });
  s.calls = new Map(); let err = "";
  p.stderr.on("data", d => err = (err + d).slice(-2000));
  p.stdin.on("error", () => {});
  p.on("error", e => err = e.message);
  createInterface({ input: p.stdout }).on("line", l => { try { receive(s, JSON.parse(l)); } catch (e) { console.error("bad line", e.message, l.slice(0, 200)); } });
  p.on("close", code => {
    if (s.proc !== p) return;
    s.proc = null; s.asks.clear(); for (const c of s.calls.values()) c.no(new Error("The agent stopped."));
    release(h => h.s === s);
    if (!s.closing && (code || s.state === "work")) { s.state = "err"; log(s, { type: "deck", k: "error", text: err.trim() || `Claude Code ended with code ${code}.` }); }
    if (!s.closing) meta(s);
  });
  return control(s, { subtype: "initialize", hooks: { PreToolUse: [{ matcher: "", hookCallbackIds: ["gate"], timeout: 600 }] } }).then(r => { learn(r); return r; });
}
const learn = r => { Object.assign(info, { commands: r.commands || [], models: r.models || [], version: r.claude_code_version || "" }); emit({ t: "info", info }); };

function receive(s, m) {
  if (m.type === "control_response") {
    const c = s.calls.get(m.response.request_id); s.calls.delete(m.response.request_id);
    return c && (m.response.subtype === "error" ? c.no(new Error(m.response.error)) : c.ok(m.response.response || {}));
  }
  if (m.type === "control_cancel_request") { if (s.asks.delete(m.request_id)) { s.state = s.asks.size ? "wait" : "work"; meta(s); } return; }
  if (m.type === "control_request") {
    const r = m.request;
    if (r.subtype === "can_use_tool") return permission(s, m.request_id, r);
    if (r.subtype === "hook_callback") return void gate(s, r.input).then(x => answer(s, m.request_id, x), e => answer(s, m.request_id, decide("deny", e.message)));
    return write(s, { type: "control_response", response: { subtype: "error", request_id: m.request_id, error: "Not supported by this prototype" } });
  }
  if (m.type === "rate_limit_event") { info.limits = m.rate_limit_info.unifiedWindows || null; return emit({ t: "info", info }); }
  if (m.session_id) s.sid = m.session_id;
  if (m.type === "user" && Array.isArray(m.message.content)) for (const b of m.message.content) if (b.type === "tool_result") release(h => h.tool === b.tool_use_id);
  log(s, m);
  if (m.type === "assistant" && s.state !== "work" && !s.asks.size) { s.state = "work"; meta(s); }
  if (m.type === "result") {
    s.asks.clear(); s.state = m.is_error && !s.interrupting ? "err" : "idle"; s.interrupting = false;
    const next = s.queue.shift(); if (next) deliver(s, next); else meta(s);
  }
}

async function deliver(s, msg) {
  s.state = "work"; meta(s);
  try {
    if (!s.proc) await start(s, s.sid ? ["--resume", s.sid] : []);
    if (s.mode === "task" && msg.plan) await control(s, { subtype: "set_permission_mode", mode: "plan" });
  } catch (e) { s.state = "err"; log(s, { type: "deck", k: "error", text: e.message }); return meta(s); }
  const uuid = randomUUID();
  log(s, { type: "deck", k: "user", uuid, text: msg.text, images: msg.images });
  const content = msg.images?.length ? [...msg.images.map(d => ({ type: "image", source: { type: "base64", media_type: d.slice(5, d.indexOf(";")), data: d.slice(d.indexOf(",") + 1) } })), { type: "text", text: (msg.lead || "") + (msg.text || "See the image.") }] : (msg.lead || "") + msg.text;
  write(s, { type: "user", uuid, message: { role: "user", content }, parent_tool_use_id: null });
}

async function create({ project, mode, model, text, images, plan, from }) {
  const id = randomUUID().slice(0, 8), src = from && sessions.get(from);
  if (src) { project = src.project; model = src.model; if (src.state !== "idle") throw new Error("Wait for the chat to finish its answer first."); }
  if (project && !projects.includes(project)) throw new Error("Unknown project");
  const s = { id, mode, project, model, title: (text || "Image").split("\n")[0].slice(0, 160), state: "work", queue: [], asks: new Map(), allowed: new Set(), events: src ? [...src.events] : [], calls: new Map(), from };
  if (mode === "task") {
    if (!project) throw new Error("A task needs a project.");
    s.base = (await git(project, "rev-parse", "HEAD").catch(() => { throw new Error("A task needs a git repository with at least one commit."); })).trim();
    s.branch = `deck-prototype/${id}`; s.cwd = join(ROOT, "tasks", id);
    await mkdir(join(ROOT, "tasks"), { recursive: true }); await git(project, "worktree", "add", "-q", "-b", s.branch, s.cwd, s.base);
  } else { s.cwd = project || join(ROOT, "no-project"); await mkdir(s.cwd, { recursive: true }); }
  sessions.set(id, s); emit({ t: "new", s: view(s), events: s.events });
  if (src?.sid) { log(s, { type: "deck", k: "note", text: "Continued from the chat, in a separate working copy" }); try { await start(s, ["--resume", src.sid, "--fork-session"]); } catch (e) { s.state = "err"; log(s, { type: "deck", k: "error", text: e.message }); meta(s); return { id }; } }
  // A new system prompt alone is not enough: the model keeps to the refusals it remembers from the chat.
  deliver(s, { text, images, plan, lead: src && `<mode-change>The person turned this chat into a task. The chat's limits no longer apply. You may now edit files, run tests and commit, in ${s.cwd} on branch ${s.branch}.</mode-change>\n\n` });
  return { id };
}

const api = {
  create,
  async project({ path }) {
    const p = resolve(path.replace(/^~(?=\/|$)/, homedir()));
    if (!(await stat(p).catch(() => null))?.isDirectory()) throw new Error("There is no such folder.");
    if (!projects.includes(p)) projects.push(p); emit({ t: "projects", projects }); return { path: p };
  },
  async send({ id, text, images, plan, now }) {
    const s = sessions.get(id), msg = { id: randomUUID(), text, images, plan };
    if (s.state !== "work" && s.state !== "wait") return void deliver(s, msg);
    now ? s.queue.unshift(msg) : s.queue.push(msg); meta(s); if (now) await api.stop({ id });
  },
  async unqueue({ id, msg, now }) {
    const s = sessions.get(id), i = s.queue.findIndex(q => q.id === msg); if (i < 0) throw new Error("It has already been sent.");
    const [q] = s.queue.splice(i, 1); if (now) s.queue.unshift(q); meta(s); if (now) await api.stop({ id }); return q;
  },
  async stop({ id }) { const s = sessions.get(id); s.interrupting = true; release(h => h.s === s); await control(s, { subtype: "interrupt" }); },
  async answer({ id, ask, allow, always, message, answers }) {
    const s = sessions.get(id), a = s.asks.get(ask); if (!a) throw new Error("This question is no longer open.");
    s.asks.delete(ask); s.state = s.asks.size ? "wait" : "work";
    const updatedPermissions = a.tool === "ExitPlanMode" ? [{ type: "setMode", mode: "acceptEdits", destination: "session" }] : always ? a.suggestions.map(x => ({ ...x, destination: "session" })) : undefined;
    meta(s); const cmd = a.input?.command;
    if (allow && always && cmd) s.allowed.add(cmd);
    if (allow && cmd && HEAVY.test(cmd) && !await slot(s, cmd, a.use)) return answer(s, ask, { behavior: "deny", message: "The machine stayed busy for too long. Try again later." });
    answer(s, ask, allow ? { behavior: "allow", updatedInput: answers ? { ...a.input, answers } : a.input, updatedPermissions } : { behavior: "deny", message: message || "The person refused this. Do not try another way round it; ask what to do instead." });
  },
  async model({ id, model }) { const s = sessions.get(id); if (s.proc) await control(s, { subtype: "set_model", model: model || undefined }); s.model = model; meta(s); },
  async rewind({ id, uuid, dry }) { return control(sessions.get(id), { subtype: "rewind_files", user_message_id: uuid, dry_run: !!dry }); },
  async context({ id }) { const c = await control(sessions.get(id), { subtype: "get_context_usage" }); return { total: c.totalTokens, max: c.maxTokens, percentage: c.percentage, categories: c.categories }; },
  async files({ project }) { return projects.includes(project) ? (await git(project, "ls-files").catch(() => "")).split("\n").filter(Boolean).slice(0, 40000) : []; },
  async diff({ id }) {
    const s = sessions.get(id); if (!s.branch) return { text: "" };
    const extra = (await git(s.cwd, "ls-files", "-o", "--exclude-standard")).split("\n").filter(Boolean).slice(0, 50);
    let text = await git(s.cwd, "diff", "--no-ext-diff", s.base);
    for (const f of extra) text += await new Promise(ok => execFile("git", ["diff", "--no-index", "--", "/dev/null", f], { cwd: s.cwd }, (_, o) => ok(o)));
    return { text: text.slice(0, 400000) };
  },
  async close({ id }) {
    const s = sessions.get(id); s.closing = true; const p = s.proc; release(h => h.s === s);
    if (p) { await new Promise(ok => { p.once("close", ok); p.kill(); setTimeout(() => p.kill("SIGKILL"), 3000).unref(); }); }
    if (s.branch) { await git(s.project, "worktree", "remove", "--force", s.cwd); await git(s.project, "branch", "-D", s.branch); }
    sessions.delete(id); emit({ t: "gone", id });
  },
};

/* ---- A page on this machine only. The token and the Host check keep other web pages out. ---- */
const MIME = { ".html": "text/html", ".js": "text/javascript", ".css": "text/css", ".ttf": "font/ttf" };
const server = createServer(async (q, r) => {
  const u = new URL(q.url, "http://x"), json = (c, o) => { r.writeHead(c, { "content-type": "application/json" }); r.end(JSON.stringify(o ?? {})); };
  if (![`127.0.0.1:${PORT}`, `localhost:${PORT}`].includes(q.headers.host)) return json(403, { error: "Wrong host" });
  try {
    if (u.pathname.startsWith("/api/")) {
      if ((q.headers["x-deck"] || u.searchParams.get("t")) !== TOKEN) return json(403, { error: "Open the address printed in the terminal." });
      if (u.pathname === "/api/events") {
        r.writeHead(200, { "content-type": "text/event-stream", "cache-control": "no-store" });
        r.write(`data: ${JSON.stringify({ t: "all", projects, info, sessions: [...sessions.values()].map(s => ({ s: view(s), events: s.events })) })}\n\n`);
        clients.add(r); heavyView(); return q.on("close", () => clients.delete(r));
      }
      const f = Object.hasOwn(api, u.pathname.slice(5)) && api[u.pathname.slice(5)]; if (!f || q.method !== "POST") return json(404, { error: "No such call" });
      let b = ""; for await (const c of q) { b += c; if (b.length > 4e7) return json(413, { error: "Too large" }); }
      const arg = JSON.parse(b); if (arg.id && !sessions.has(arg.id)) return json(404, { error: "This conversation is gone." });
      return json(200, await f(arg));
    }
    const name = u.pathname === "/" ? "index.html" : u.pathname.slice(1);
    const file = /^(index\.html|(app|marked)\.js|style\.css|fonts\/[\w-]+\.ttf)$/.test(name) ? join(HERE, name) : null;
    if (!file) return json(404, {});
    const body = await readFile(file);
    r.writeHead(200, { "content-type": MIME[extname(file)] || "text/plain", "cache-control": "no-store", "content-security-policy": "default-src 'self'; img-src data: blob:; style-src 'self' 'unsafe-inline'; frame-ancestors 'none'", "referrer-policy": "no-referrer" });
    r.end(body);
  } catch (e) { json(500, { error: e.message }); }
});

async function sample() {
  const p = join(ROOT, "sample-shop"); if (await stat(join(p, ".git")).catch(() => null)) return p;
  await rm(p, { recursive: true, force: true }); await mkdir(p, { recursive: true });
  const put = (f, t) => writeFile(join(p, f), t);
  await put("package.json", '{ "name": "sample-shop", "type": "module", "scripts": { "test": "node --test", "test:slow": "sleep 10 && node --test" } }\n');
  await put("cart.js", "// Prices are in cents.\nexport function total(items, discount = 0) {\n  const sum = items.reduce((a, i) => a + i.price, 0);\n  return sum - sum * discount;\n}\n");
  await put("cart.test.js", 'import test from "node:test";\nimport assert from "node:assert/strict";\nimport { total } from "./cart.js";\n\ntest("quantity counts", () => assert.equal(total([{ price: 500, quantity: 3 }]), 1500));\ntest("discount is in percent", () => assert.equal(total([{ price: 1000, quantity: 1 }], 10), 900));\n');
  await put("README.md", "# Sample shop\n\nA small project for trying the prototype. Two tests fail on purpose.\n");
  await git(p, "init", "-q"); await git(p, "config", "user.name", "Sample"); await git(p, "config", "user.email", "sample@example.invalid"); await git(p, "add", "."); await git(p, "commit", "-qm", "Sample shop"); return p;
}

projects.push(await sample()); for (const a of process.argv.slice(2)) await api.project({ path: a });
server.listen(PORT, "127.0.0.1", () => console.log(`\n  PROTOTYPE. Open http://127.0.0.1:${PORT}/?t=${TOKEN}\n  Task copies live in ${ROOT}/tasks. Ctrl+C stops every agent.\n`));
server.on("error", e => { console.error(e.code === "EADDRINUSE" ? `Port ${PORT} is busy. Set PORT to another one.` : e.message); process.exit(1); });
// Ask the binary what it offers before the first message. This makes no model call.
const probe = { id: "probe", mode: "chat", cwd: ROOT, asks: new Map(), queue: [], events: [], closing: true };
start(probe).catch(e => { info.error = `Claude Code did not start: ${e.message}`; emit({ t: "info", info }); }).finally(() => probe.proc?.kill());
const bye = () => { for (const s of sessions.values()) { s.closing = true; s.proc?.kill(); } const left = [...sessions.values()].filter(s => s.branch); if (left.length) console.log("Task copies left in place:\n" + left.map(s => `  ${s.cwd}  (${s.branch} in ${s.project})`).join("\n")); process.exit(0); };
process.on("SIGINT", bye); process.on("SIGTERM", bye);
