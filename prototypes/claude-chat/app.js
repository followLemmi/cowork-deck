// PROTOTYPE for #548, throwaway. Draws one Claude Code conversation from its raw stream.
import { marked } from "./marked.js";
const $ = (s, r = document) => r.querySelector(s), esc = s => String(s ?? "").replace(/[&<>"]/g, c => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" }[c]));
const TOKEN = new URLSearchParams(location.search).get("t") || "", root = document.documentElement;
const I = { plus: '<path d="M8 3v10M3 8h10"/>', chev: '<path d="m6 4 4 4-4 4"/>', up: '<path d="M8 13V3M4 7l4-4 4 4"/>', stop: '<rect x="4.500" y="4.500" width="7" height="7" rx="1"/>', clip: '<path d="m13 7.500-5.200 5.200a3 3 0 0 1-4.300-4.300L9 3a2 2 0 0 1 2.900 2.900L6.600 11.100a1 1 0 0 1-1.400-1.400L9.800 5"/>', panel: '<rect x="2" y="3" width="12" height="10" rx="2"/><path d="M10 3v10"/>', fork: '<circle cx="4" cy="3.500" r="1.500"/><circle cx="12" cy="12.500" r="1.500"/><circle cx="12" cy="3.500" r="1.500"/><path d="M4 5v5a2.500 2.500 0 0 0 2.500 2.500h4M4 8h5.500A2.500 2.500 0 0 0 12 5.500V5"/>', sun: '<circle cx="8" cy="8" r="2.500"/><path d="M8 1.500v1.500M8 13v1.500M1.500 8H3M13 8h1.500M3.400 3.400l1 1M11.600 11.600l1 1M3.400 12.600l1-1M11.600 4.400l1-1"/>' };
const ic = (n, c = "") => `<svg class="i ${c}" viewBox="0 0 16 16" aria-hidden="true">${I[n]}</svg>`;
const G = { work: '<path d="M7 1.500a5.500 5.500 0 1 1-5.500 5.500"/>', wait: '<circle cx="7" cy="7" r="5.500"/><path d="M7 4v3.500M7 9.900v.1"/>', err: '<circle cx="7" cy="7" r="5.500"/><path d="m5 5 4 4M9 5 5 9"/>', done: '<path d="m2.500 7.500 3 3 6-7"/>', idle: '<circle cx="7" cy="7" r="2"/>' };
const WORD = { work: "Working", wait: "Needs you", err: "Stopped", done: "Finished", idle: "Ready" };
const stt = s => `<span class="st ${s}"><svg viewBox="0 0 14 14" role="img" aria-label="${WORD[s]}">${G[s]}</svg></span>`;
marked.use({ renderer: { html: t => esc(t.text), image: t => esc(t.text || t.href), link(t) { const x = this.parser.parseInline(t.tokens); return /^https?:/i.test(t.href) ? `<a href="${esc(t.href)}" target="_blank" rel="noreferrer">${x}</a>` : `<code>${x}</code>`; } } });
const md = t => `<div class="md">${marked.parse(t)}</div>`;
const base = p => p ? p.split("/").pop() : "No project", k = n => n >= 1000 ? `${Math.round(n / 1000)}k` : `${n || 0}`;

const ui = { sel: null, tab: "Agents", panel: true, mode: "chat", project: "", model: "", plan: false, images: [], agent: null, drafts: {}, diff: "", ctx: null };
const S = new Map(); let projects = [], info = { commands: [], models: [] }, heavy = { waiting: [] }, files = {}, menu = [], at = 0, online = false;
const cur = () => S.get(ui.sel);
async function call(name, arg) {
  const r = await fetch(`/api/${name}`, { method: "POST", headers: { "x-deck": TOKEN }, body: JSON.stringify(arg) }).catch(() => { throw new Error("The prototype's server is not running."); });
  const o = await r.json(); if (!r.ok) throw new Error(o.error); return o;
}
const toast = t => { const e = $("#toast"); e.textContent = t; e.hidden = false; clearTimeout(toast.t); toast.t = setTimeout(() => e.hidden = true, 5000); };
const tryCall = (n, a) => call(n, a).catch(e => { toast(e.message); return null; });

/* ---- From the stream to things on screen ---- */
const fresh = s => ({ s, items: [], tools: new Map(), agents: new Map(), raw: [], live: null, cost: 0, dirty: new Set() });
function list(c, parent) { if (!parent) return c.items; let a = c.agents.get(parent); if (!a) c.agents.set(parent, a = { id: parent, items: [], status: "work", desc: "Subagent" }); return a.items; }
function push(c, l, it) { l.push(it); if (l === c.items) c.dirty.add(it); return it; }
function add(c, m) {
  c.raw.push(m); if (c.raw.length > 400) c.raw.shift();
  const par = m.parent_tool_use_id, l = list(c, par);
  if (m.type === "deck") { if (m.k === "user") c.live = null; return push(c, l, { ...m }); }
  if (m.type === "stream_event") {
    c.raw.pop(); if (par) return; const e = m.event;
    if (e.type === "content_block_start") c.live = { k: e.content_block.type, text: "", tool: e.content_block.name };
    else if (e.type === "content_block_delta" && c.live) c.live.text += e.delta.text || "";
    return;
  }
  if (m.type === "assistant") for (const b of m.message.content) {
    if (!par) c.live = null;
    if (b.type === "text" && b.text.trim()) push(c, l, { k: "text", text: b.text });
    if (b.type !== "tool_use") continue;
    const t = { tool: b.name, input: b.input, id: b.id }; c.tools.set(b.id, t);
    if (b.name === "Agent" || b.name === "Task") { list(c, b.id); const a = c.agents.get(b.id); Object.assign(a, { desc: b.input.description || "Subagent", type: b.input.subagent_type || "general-purpose", parent: par }); t.box = push(c, l, { k: "agent", a }); }
    else if (/\/\.claude\/plans\//.test(b.input.file_path)) { /* the plan is shown on its own card */ }
    else if (/^(Edit|Write|MultiEdit)$/.test(b.name) && !par) t.box = push(c, l, { k: "edit", t });
    else if (!/^(AskUserQuestion|ExitPlanMode|ToolSearch|TodoWrite)$/.test(b.name)) { let g = l.at(-1); if (g?.k !== "acts") g = push(c, l, { k: "acts", l: [] }); g.l.push(t); t.box = g; if (!par) c.dirty.add(g); }
  }
  if (m.type === "user") {
    const x = m.message.content;
    if (par && !Array.isArray(x)) return; 
    if (Array.isArray(x)) for (const b of x) {
      if (b.type === "text" && /^\[Request interrupted/.test(b.text)) push(c, l, { k: "note", text: "Interrupted" });
      else if (b.type === "text" && par) push(c, l, { k: "user", text: b.text });
      const t = b.type === "tool_result" && c.tools.get(b.tool_use_id); if (!t) continue;
      t.done = true; t.err = b.is_error; t.out = typeof b.content === "string" ? b.content : (b.content || []).map(y => y.text || `[${y.type}]`).join("\n");
      if (t.tool === "AskUserQuestion" && !b.is_error) push(c, l, { k: "user", text: Object.values(m.tool_use_result?.answers || {}).join("\n") || t.out });
      if (t.box && c.items.includes(t.box)) c.dirty.add(t.box);
      const a = c.agents.get(b.tool_use_id); if (a && !a.bg) a.status = t.err ? "err" : "done";
    }
  }
  if (m.type === "system") {
    const a = c.agents.get(m.tool_use_id);
    if (a) { a.task = m.task_id; if (m.is_backgrounded) a.bg = true; if (m.subtype === "task_progress") { a.now = m.description; a.use = m.usage; } if (m.subtype === "task_notification") { a.status = m.status === "completed" ? "done" : "err"; a.bg = false; } c.items.forEach(i => i.a === a && c.dirty.add(i)); }
    if (m.subtype === "compact_boundary") push(c, l, { k: "note", text: `Conversation shortened from ${k(m.compact_metadata.pre_tokens)} to ${k(m.compact_metadata.post_tokens)} tokens` });
  }
  if (m.type === "result") {
    c.live = null; c.cost = m.total_cost_usd; c.last = m; for (const a of c.agents.values()) if (a.status === "work" && !a.bg) a.status = "err";
    if (m.is_error && m.terminal_reason !== "aborted_tools" && m.terminal_reason !== "aborted_streaming") push(c, c.items, { k: "error", text: (m.errors || []).join("\n") || m.result || "The turn ended with an error." });
  }
}

/* ---- Drawing ---- */
const lines = (t, c, p) => String(t ?? "").replace(/\n$/, "").split("\n").map(x => `<div class="${c}">${p}${esc(x)}</div>`).join("");
const short = (s, p) => String(p || "").replace(s.cwd + "/", "").replace((s.project || "\0") + "/", "");
const VERB = { Read: "read", Grep: "searched", Glob: "searched", Bash: "ran", WebFetch: "opened", WebSearch: "searched the web", Skill: "used a skill" };
const what = (s, t) => short(s, t.input?.description || t.input?.file_path || t.input?.pattern || t.input?.command || t.input?.query || t.input?.url || t.input?.skill || t.tool.replace(/^mcp__/, "").replaceAll("_", " "));
function acts(s, l) {
  const n = {}; l.forEach(t => { const v = VERB[t.tool] || "used a tool"; n[v] = (n[v] || 0) + 1; });
  const say = Object.entries(n).map(([v, c]) => v === "read" ? `read ${c} file${c > 1 ? "s" : ""}` : v === "ran" ? `ran ${c} command${c > 1 ? "s" : ""}` : v === "opened" ? `opened ${c} page${c > 1 ? "s" : ""}` : c > 1 ? `${v} ${c} times` : v).join(", ");
  const bad = l.filter(t => t.err).length;
  return `<summary>${ic("chev", "chev")}<span>${say[0].toUpperCase() + say.slice(1)}${bad ? `, <span class="failed">${bad} failed or refused</span>` : ""}</span></summary><ul>${l.map(t => `<li><span class="${t.err ? "failed" : ""}">${esc(t.tool.replace(/^mcp__.*__/, ""))}</span><span class="mono trunc">${esc(what(s, t))}</span>${t.input?.command || t.out ? `<details><summary>${t.done ? "Output" : "Running"}</summary><pre>${t.input?.command ? `$ ${esc(t.input.command)}\n` : ""}${esc((t.out || "").slice(0, 20000))}</pre></details>` : ""}</li>`).join("")}</ul>`;
}
function editBox(s, t) {
  const i = t.input, es = i.edits || [i], a = es.reduce((n, e) => n + String(e.new_string ?? e.content ?? "").replace(/\n$/, "").split("\n").length, 0);
  return `<div class="h"><span class="mono trunc">${esc(short(s, i.file_path))}</span><span class="r sm ${t.err ? "failed" : "mid"}">${t.err ? "Not changed" : !t.done ? "Editing" : t.tool === "Write" ? `${a} lines written` : "Edited"}</span></div><div class="diff">${es.map(e => (e.old_string ? lines(e.old_string, "d", "- ") : "") + lines(e.new_string ?? e.content, "a", "+ ")).join("")}</div>${t.err ? `<div class="why failed" style="padding:8px 13px">${esc(t.out)}</div>` : ""}`;
}
const agentRow = a => `<button class="agent" data-agent="${a.id}">${stt(a.status)}<span class="n trunc">${esc(a.desc)}</span><span class="word ${a.status} sm">${WORD[a.status]}</span><span class="b trunc">${esc(a.status === "work" ? a.now || "Starting" : `${a.type}${a.use ? `, ${k(a.use.total_tokens)} tokens` : ""}`)}</span></button>`;
function html(c, it) {
  if (it.k === "user") return `<div class="mewrap"><div class="me">${(it.images || []).map(d => `<img src="${esc(d)}" alt="Attached image">`).join("")}${esc(it.text)}</div>${it.uuid && c.s.mode === "task" ? `<button class="undo" data-undo="${it.uuid}">Put files back to here</button>` : ""}</div>`;
  if (it.k === "text") return md(it.text);
  if (it.k === "acts") return `<details class="acts" ${it.open ? "open" : ""}>${acts(c.s, it.l)}</details>`;
  if (it.k === "edit") return `<div class="box">${editBox(c.s, it.t)}</div>`;
  if (it.k === "agent") return `<div class="box"><div class="h">${ic("fork")}Subagent</div>${agentRow(it.a)}</div>`;
  if (it.k === "note") return `<div class="note">${esc(it.text)}</div>`;
  return `<div class="bad" role="alert"><b class="failed">Stopped.</b> ${esc(it.text)}</div>`;
}
function askCard(c, a) {
  const by = a.agent && [...c.agents.values()].find(x => x.task === a.agent), who = by ? `<div class="why">Asked by the subagent “${esc(by.desc)}”.</div>` : "";
  if (a.tool === "AskUserQuestion") return `<form class="box ask" data-ask="${a.id}" data-kind="q"><div class="h">${stt("wait")}${a.input.questions.length > 1 ? "A few questions" : "A question"}</div>${a.input.questions.map((q, i) => `<div class="q"><p>${esc(q.question)}</p><div class="opts">${q.options.map(o => `<label><input type="${q.multiSelect ? "checkbox" : "radio"}" name="q${i}" value="${esc(o.label)}"><span><b>${esc(o.label)}</b><span class="mid sm">${esc(o.description)}</span></span></label>`).join("")}</div><input type="text" name="o${i}" aria-label="Another answer" placeholder="Or write another answer"></div>`).join("")}<div class="go"><button class="btn fill">Answer</button><button type="button" class="btn" data-no>Skip</button></div></form>`;
  if (a.tool === "ExitPlanMode") return `<form class="box ask" data-ask="${a.id}"><div class="h">${stt("wait")}Go ahead with this plan?</div>${md(a.input.plan || "")}<div class="q"><input type="text" name="why" aria-label="What to change" placeholder="What to change, if anything"></div><div class="go"><button class="btn fill">Approve the plan</button><button type="button" class="btn line" data-no>Change it</button></div></form>`;
  const edit = /^(Edit|Write)$/.test(a.tool), cmd = a.input?.command;
  return `<form class="box ask" data-ask="${a.id}"><div class="h">${stt("wait")}${cmd ? "Run this command?" : edit ? `Change ${esc(short(c.s, a.input.file_path))}?` : `Use ${esc(a.tool.replace(/^mcp__/, "").replaceAll("_", " "))}?`}</div>${who}${a.reason ? `<div class="why">${esc(a.reason)}</div>` : ""}<pre>${esc(cmd || (edit ? a.input.new_string ?? a.input.content : JSON.stringify(a.input, null, 2)))}</pre><div class="q"><input type="text" name="why" aria-label="Reason" placeholder="If not, why? The agent will read this"></div><div class="go"><button class="btn fill">Allow once</button>${a.always ? `<button type="button" class="btn line" data-always>Allow until this conversation ends</button>` : ""}<button type="button" class="btn" data-no>Don't allow</button></div></form>`;
}
const col = $("#feed .col"), feed = $("#feed"); let drawn = null, tail = {};
function tailEl(name, h) { let e = tail[name]; if (!h) { e?.remove(); delete tail[name]; return; } if (!e || !e.isConnected) { e = tail[name] = document.createElement("div"); e.style.display = "contents"; } if (e._h !== h) { e.innerHTML = h; e._h = h; } col.append(e); }
function drawFeed() {
  const c = cur(); $("#blank").hidden = !!c; feed.hidden = !c; if (!c) { drawn = null; return; }
  const stick = drawn !== c || feed.scrollHeight - feed.scrollTop - feed.clientHeight < 90;
  if (drawn !== c) { col.replaceChildren(); tail = {}; drawn = c; c.items.forEach(i => { i.el = null; c.dirty.add(i); }); }
  for (const i of c.items) if (c.dirty.has(i)) { const e = document.createElement("div"); e.style.display = "contents"; const d = i.el?.querySelector("details.acts"); if (d) i.open = d.open; e.innerHTML = html(c, i); if (i.el) i.el.replaceWith(e); else col.append(e); i.el = e; }
  c.dirty.clear();
  tailEl("live", c.live?.k === "text" && c.live.text ? md(c.live.text) : "");
  const wait = heavy.waiting.some(h => h.id === c.s.id);
  tailEl("busy", c.s.state === "work" && !(c.live?.k === "text") ? `<div class="live">${stt("work")}${wait ? "Waiting for another heavy command to finish" : c.live?.k === "thinking" ? "Thinking" : c.live?.k === "tool_use" ? "Preparing the next step" : "Working"}</div>` : "");
  const ids = c.s.asks.map(a => a.id).join(); if (tail.asks?._ids !== ids || !tail.asks?.isConnected) { tailEl("asks", ""); tailEl("asks", c.s.asks.map(a => askCard(c, a)).join("")); if (tail.asks) tail.asks._ids = ids; } else col.append(tail.asks);
  if (stick) feed.scrollTop = 1e9;
}
const row = c => `<button class="row" data-sel="${c.s.id}" aria-current="${ui.sel === c.s.id}">${stt(c.s.state)}<span class="trunc">${esc(c.s.title)}</span>${c.agents.size ? `<span class="dim sm" title="${c.agents.size} subagents">${c.agents.size}</span>` : ""}</button>`;
function drawSide() {
  const all = [...S.values()].reverse(), need = all.filter(c => /wait|err/.test(c.s.state)), L = info.limits, pct = w => Math.round((w?.utilization || 0) * 100);
  const groups = [...new Set(all.map(c => c.s.project || ""))];
  $("#side").innerHTML = `<div class="brand"><h1>Cowork <span class="dim" style="font-weight:400">prototype</span></h1><button class="btn icon" data-flip="theme" title="Light or dark" aria-label="Light or dark">${ic("sun")}</button></div><button class="row" data-new aria-current="${!ui.sel}">${ic("plus")}<span>New</span></button>
  <div id="tree" class="scroll">${need.length ? `<h2>Needs you</h2>${need.map(row).join("")}` : ""}${groups.map(g => { const l = all.filter(c => (c.s.project || "") === g && !need.includes(c)), t = l.filter(c => c.s.mode === "task"), h = l.filter(c => c.s.mode === "chat"); return !l.length ? "" : `<h2>${esc(base(g))}</h2>${t.map(row).join("")}${h.length && t.length ? `<div class="kids">${h.map(row).join("")}</div>` : h.map(row).join("")}`; }).join("")}</div>
  <div class="foot">${heavy.running ? `<div class="row" title="${esc(heavy.running.cmd)}">${stt("work")}<span class="trunc">${esc(heavy.running.cmd)}</span>${heavy.waiting.length ? `<span>${heavy.waiting.length} waiting</span>` : ""}</div>` : ""}${L ? `<div class="row"><span class="trunc">Claude limits</span><span>${pct(L.five_hour)}% of 5 h, ${pct(L.seven_day)}% of week</span></div>` : ""}<div class="row"><span class="trunc">${info.error ? `<span class="failed">${esc(info.error)}</span>` : `Claude Code ${esc(info.version)}`}</span><span>${online ? "Connected" : `<span class="failed">Disconnected</span>`}</span></div></div>`;
}
function drawTop() {
  const c = cur(); $("#top").hidden = !c; $("#sess").classList.toggle("wide", !c || !ui.panel); if (!c) return;
  $("#top").innerHTML = `<div class="ttl"><h2 class="trunc">${esc(c.s.title)}</h2><div class="sm mid trunc">${c.s.mode === "task" ? `Task in ${esc(base(c.s.project))}, on <span class="mono">${esc(c.s.branch)}</span>` : `Chat${c.s.project ? ` about ${esc(base(c.s.project))}` : ""}, changes nothing`}</div></div><span class="word ${c.s.state}">${WORD[c.s.state]}</span><button class="btn icon" data-panel aria-label="Side panel" aria-pressed="${ui.panel}">${ic("panel")}</button>`;
}
function drawDock() {
  const c = cur(), busy = c && /work|wait/.test(c.s.state), mode = c?.s.mode === "task" ? "task" : ui.mode;
  $("#queue").innerHTML = (c?.s.queue || []).map(q => `<div><span class="trunc">${esc(q.text || "Image")}</span><button type="button" class="btn" data-unq="${q.id}">Edit</button><button type="button" class="btn" data-unq="${q.id}" data-now>Interrupt and send</button></div>`).join("");
  $(".thumbs").hidden = !ui.images.length; $(".thumbs").innerHTML = ui.images.map((d, i) => `<img src="${d}" data-img="${i}" alt="Remove image ${i + 1}" title="Click to remove">`).join("");
  $("#say").placeholder = !c ? (mode === "task" ? "What should be done?" : "What do you want to talk about?") : c.s.mode === "chat" && mode === "task" ? "Say what to do. A task starts with everything agreed here" : busy ? "Write the next message. It waits for this one to finish" : "Reply, / for skills, @ for files";
  const models = info.models.map(m => `<option value="${esc(m.value === "default" ? "" : m.value)}" ${(c ? c.s.model || "" : ui.model) === (m.value === "default" ? "" : m.value) ? "selected" : ""}>${esc(m.value === "default" ? "Default model" : m.displayName)}</option>`).join("");
  $("#dock .bar").innerHTML = `${c?.s.mode === "task" ? "" : `<div class="seg"><button type="button" data-mode="chat" aria-pressed="${mode === "chat"}">Chat</button><button type="button" data-mode="task" aria-pressed="${mode === "task"}">Task</button></div>`}${c ? "" : `<select id="proj" aria-label="Project">${projects.map(p => `<option value="${esc(p)}" ${p === ui.project ? "selected" : ""} title="${esc(p)}">${esc(base(p))}</option>`).join("")}<option value="" ${ui.project ? "" : "selected"}>No project</option></select>`}<select id="model" aria-label="Model">${models}</select>${mode === "task" ? `<button type="button" class="btn" data-plan aria-pressed="${ui.plan}">Plan first</button>` : ""}<button type="button" class="btn icon" data-clip aria-label="Attach an image">${ic("clip")}</button><span class="send">${busy ? `<button type="button" class="btn line icon" data-stop aria-label="Stop">${ic("stop")}</button>` : ""}${c?.s.mode === "chat" && mode === "task" ? `<button class="btn fill wide">Make task</button>` : `<button class="btn fill" aria-label="Send">${ic("up")}</button>`}</span>`;
}
function drawBlank() {
  if (!$("#blank").innerHTML) $("#blank").innerHTML = `<h2>What are you working on?</h2><p id="hint"></p><form id="open"><input aria-label="Folder" placeholder="Add a project, such as ~/code/shop"><button class="btn line">Add</button></form>`;
  $("#hint").textContent = ui.mode === "task" ? "The agent works in its own copy of the project and commits to its own branch. It asks before pushing." : "The agent reads the code and changes nothing. You can turn the chat into a task at any time.";
}
const TABS = ["Agents", "Changes", "Stream", "Details"];
function drawPanel() {
  const c = cur(), p = $("#panel .in"); if (!c || !ui.panel) return;
  $("#panel .tabs").innerHTML = `<div class="seg" role="tablist">${TABS.map(t => `<button role="tab" data-tab="${t}" aria-selected="${t === ui.tab}">${t}</button>`).join("")}</div>`;
  if (ui.tab === "Agents") {
    const node = a => `<button class="node" data-agent="${a.id}" aria-current="${ui.agent === a.id}">${stt(a.status)}<span class="n trunc">${esc(a.desc)}</span><span class="dim sm">${a.use ? `${Math.round(a.use.duration_ms / 1000)}s` : ""}</span><span class="b trunc">${esc(a.status === "work" ? a.now || "Starting" : a.type || "")}</span></button>`;
    const tree = par => { const l = [...c.agents.values()].filter(a => (a.parent || null) === par); return l.length ? `<div class="kids">${l.map(a => node(a) + tree(a.id)).join("")}</div>` : ""; }, a = c.agents.get(ui.agent);
    p.innerHTML = `<div class="tr"><button class="node" data-agent="" aria-current="${!a}">${stt(c.s.state)}<span class="n trunc">Main agent</span><span></span><span class="b trunc">${esc(c.s.model || "Default model")}</span></button>${tree(null)}</div>${a ? `<div class="sub">${a.items.map(i => i.k === "user" ? `<div class="me">${esc(i.text)}</div>` : html(c, i)).join("") || `<p class="mid">Nothing yet.</p>`}</div>` : c.agents.size ? "" : `<p class="mid">Subagents appear here with everything they do.</p>`}`;
  } else if (ui.tab === "Changes") {
    if (c.s.mode === "chat") p.innerHTML = `<p class="mid">A chat changes nothing.</p>`;
    else p.innerHTML = ui.diff ? ui.diff.split(/^(?=diff --git )/m).filter(Boolean).map(f => { const b = f.split("\n"), at = b.findIndex(x => x.startsWith("@@")), n = /^\+\+\+ b\/(.*)/m.exec(f)?.[1] || /^--- a\/(.*)/m.exec(f)?.[1] || b[0].slice(11), body = at < 0 ? [] : b.slice(at); return `<div class="box"><div class="h"><span class="mono trunc">${esc(n)}</span><span class="r sm mid">+${body.filter(x => x[0] === "+").length} −${body.filter(x => x[0] === "-").length}</span></div><div class="diff">${body.map(x => `<div class="${x[0] === "+" ? "a" : x[0] === "-" ? "d" : x[0] === "@" ? "h" : ""}">${esc(x) || " "}</div>`).join("")}</div></div>`; }).join("") : `<p class="mid">No changes yet.</p>`;
  } else if (ui.tab === "Stream") {
    if (p.querySelector("#raw details[open]")) return;
    p.innerHTML = `<p class="mid sm">What Claude Code sends, newest first.</p><div id="raw">${c.raw.slice(-80).reverse().map(m => `<details><summary>${esc(m.type)}${m.subtype ? ` ${esc(m.subtype)}` : m.k ? ` ${esc(m.k)}` : ""}${m.parent_tool_use_id ? " (subagent)" : ""}</summary><pre>${esc(JSON.stringify(m, null, 1).slice(0, 4000))}</pre></details>`).join("")}</div>`;
  } else {
    const x = ui.ctx, d = c.last;
    p.innerHTML = `<dl class="kv"><dt>Folder</dt><dd class="mono" style="overflow-wrap:anywhere">${esc(c.s.cwd)}</dd><dt>Estimated API price</dt><dd>$${(c.cost || 0).toFixed(3)}</dd>${d ? `<dt>Last turn</dt><dd>${(d.duration_ms / 1000).toFixed(1)} s</dd>` : ""}${x ? `<dt>Context</dt><dd>${k(x.total)} of ${k(x.max)} tokens</dd>` : ""}</dl>${x ? `<div class="meter"><i style="width:${Math.min(100, x.percentage)}%"></i></div>` : ""}<div><button class="btn line" data-close>${c.s.mode === "task" ? "Discard this task" : "Close this chat"}</button></div>`;
  }
}
async function side() { const c = cur(); if (!c) return; const id = ui.sel; if (ui.tab === "Changes") { const r = await call("diff", { id }).catch(() => null); if (r && id === ui.sel) ui.diff = r.text; } if (ui.tab === "Details") { const r = await call("context", { id }).catch(() => null); if (id === ui.sel) ui.ctx = r; } drawPanel(); }
let frame = 0; const need = new Set();
const redraw = (...w) => { w.forEach(x => need.add(x)); frame ||= requestAnimationFrame(() => { frame = 0; const n = new Set(need); need.clear(); if (n.has("side")) drawSide(); if (n.has("top")) drawTop(); if (n.has("dock")) drawDock(); drawBlank(); drawFeed(); if (n.has("panel")) drawPanel(); }); };
const all = () => redraw("side", "top", "dock", "panel");
function select(id) { ui.drafts[ui.sel] = $("#say").value; ui.sel = id; ui.agent = null; ui.diff = ""; ui.ctx = null; ui.images = []; if (id) ui.mode = cur().s.mode; $("#say").value = ui.drafts[id] || ""; grow(); closeMenu(); all(); side(); $("#say").focus(); }

/* ---- Live connection ---- */
const es = new EventSource(`/api/events?t=${TOKEN}`);
es.onopen = () => { online = true; redraw("side"); };
es.onerror = () => { online = false; redraw("side"); };
es.onmessage = e => {
  const o = JSON.parse(e.data);
  if (o.t === "all") { projects = o.projects; info = o.info; ui.project ||= projects.at(-1) || ""; S.clear(); for (const { s, events } of o.sessions) { const c = fresh(s); events.forEach(m => add(c, m)); S.set(s.id, c); } if (ui.sel && !S.has(ui.sel)) ui.sel = null; drawn = null; all(); }
  else if (o.t === "info") { info = o.info; redraw("side", "dock"); }
  else if (o.t === "projects") { projects = o.projects; redraw("dock"); }
  else if (o.t === "heavy") { heavy = o; redraw("side"); }
  else if (o.t === "new") { const c = fresh(o.s); o.events.forEach(m => add(c, m)); S.set(o.s.id, c); redraw("side"); }
  else if (o.t === "gone") { S.delete(o.id); if (ui.sel === o.id) select(null); else redraw("side"); }
  else if (o.t === "session") { const c = S.get(o.s.id); if (!c) return; const was = c.s.state; c.s = o.s; redraw("side", "top", "dock", "panel"); if (o.s.id === ui.sel && was !== o.s.state) side(); }
  else if (o.t === "event") { const c = S.get(o.id); if (!c) return; add(c, o.m); if (o.id === ui.sel) redraw(...(o.m.type === "stream_event" ? [] : ["panel"])); if (o.id === ui.sel && o.m.type === "user" && ui.tab === "Changes") side(); }
};

/* ---- Composer ---- */
const say = $("#say"); const grow = () => { say.style.height = "44px"; say.style.height = Math.min(220, say.scrollHeight) + "px"; };
const closeMenu = () => { menu = []; $("#menu").hidden = true; };
async function complete() {
  const b = say.value.slice(0, say.selectionStart), sl = /^\/([\w:-]*)$/.exec(b), f = /(?:^|\s)@([^\s]*)$/.exec(b), p = cur() ? cur().s.project : ui.project; at = 0;
  if (sl) menu = info.commands.filter(c => !c.name.startsWith("__") && c.name.toLowerCase().includes(sl[1].toLowerCase())).sort((x, y) => y.name.startsWith(sl[1]) - x.name.startsWith(sl[1])).slice(0, 30).map(c => ({ n: "/" + c.name, d: c.description, put: "/" + c.name + " ", from: 0 }));
  else if (f && p) { const l = files[p] ||= await call("files", { project: p }).catch(() => []), q = f[1].toLowerCase(); menu = l.filter(x => x.toLowerCase().includes(q)).sort((x, y) => base(y).toLowerCase().startsWith(q) - base(x).toLowerCase().startsWith(q) || x.length - y.length).slice(0, 30).map(x => ({ n: base(x), d: x, put: "@" + x + " ", from: b.length - f[1].length - 1 })); }
  else menu = [];
  drawMenu();
}
const drawMenu = () => { $("#menu").hidden = !menu.length; $("#menu").innerHTML = menu.map((m, i) => `<button type="button" role="option" data-menu="${i}" aria-selected="${i === at}"><span class="n">${esc(m.n)}</span><span class="dim trunc">${esc(m.d)}</span></button>`).join(""); $("#menu [aria-selected=true]")?.scrollIntoView({ block: "nearest" }); };
const choose = i => { const m = menu[i], e = say.selectionStart; say.value = say.value.slice(0, m.from) + m.put + say.value.slice(e); say.selectionStart = say.selectionEnd = m.from + m.put.length; closeMenu(); say.focus(); grow(); };
let sending = false;
async function send(now) {
  const text = say.value.trim(), c = cur(); if (sending || (!text && !ui.images.length)) return;
  sending = true; const body = { text, images: ui.images, plan: ui.plan };
  const r = !c || (c.s.mode === "chat" && ui.mode === "task") ? await tryCall("create", { ...body, mode: ui.mode, project: ui.project, model: ui.model, from: c?.s.id }) : await tryCall("send", { ...body, id: c.s.id, now });
  sending = false; if (!r) return;
  say.value = ""; ui.images = []; ui.plan = false; grow(); closeMenu(); if (r.id) select(r.id); else redraw("dock"); feed.scrollTop = 1e9;
}
say.addEventListener("input", () => { grow(); complete(); });
say.addEventListener("keydown", e => {
  if (menu.length && !e.isComposing) {
    if (e.key === "ArrowDown" || e.key === "ArrowUp") { e.preventDefault(); at = (at + (e.key === "ArrowDown" ? 1 : menu.length - 1)) % menu.length; return drawMenu(); }
    if (e.key === "Enter" || e.key === "Tab") { e.preventDefault(); return choose(at); }
    if (e.key === "Escape") { e.preventDefault(); return closeMenu(); }
  }
  if (e.key === "Enter" && !e.shiftKey && !e.isComposing) { e.preventDefault(); send(e.ctrlKey || e.metaKey); }
});
const image = async l => { for (const f of l) { if (!/^image\/(png|jpeg|webp|gif)$/.test(f.type)) { toast("Only images can be attached here. Use @ for files in the project."); continue; } ui.images.push(await new Promise(ok => { const r = new FileReader(); r.onload = () => ok(r.result); r.readAsDataURL(f); })); } redraw("dock"); };
say.addEventListener("paste", e => { const l = [...e.clipboardData.files]; if (l.length) { e.preventDefault(); image(l); } });
$("#dock").addEventListener("dragover", e => e.preventDefault()); $("#dock").addEventListener("drop", e => { e.preventDefault(); image([...e.dataTransfer.files]); });
$("#file").addEventListener("change", e => { image([...e.target.files]).then(() => e.target.value = ""); });

async function answerAsk(f, kind) {
  const c = cur(), a = c.s.asks.find(x => x.id === f.dataset.ask), d = new FormData(f), o = { id: c.s.id, ask: a.id, allow: kind !== "no", always: kind === "always" };
  if (kind === "no") o.message = d.get("why")?.trim() || (f.dataset.kind ? "The person skipped the question. Use your judgement." : "");
  else if (f.dataset.kind === "q") { o.answers = {}; a.input.questions.forEach((q, i) => { const v = [...d.getAll("q" + i), d.get("o" + i)?.trim()].filter(Boolean); if (v.length) o.answers[q.question] = v.join(", "); }); if (Object.keys(o.answers).length < a.input.questions.length) return toast("Choose or write an answer first."); }
  await tryCall("answer", o);
}
document.addEventListener("submit", async e => {
  e.preventDefault(); const f = e.target;
  if (f.id === "dock") return send();
  if (f.dataset.ask) return answerAsk(f, "yes");
  if (f.id === "open") { const i = $("input", f), r = i.value.trim() && await tryCall("project", { path: i.value.trim() }); if (r) { i.value = ""; ui.project = r.path; redraw("dock"); say.focus(); } }
});
document.addEventListener("change", e => {
  if (e.target.id === "proj") ui.project = e.target.value;
  if (e.target.id === "model") cur() ? tryCall("model", { id: ui.sel, model: e.target.value }) : ui.model = e.target.value;
});
document.addEventListener("click", async e => {
  const im = e.target.closest("[data-img]"); if (im) { ui.images.splice(+im.dataset.img, 1); return redraw("dock"); }
  const b = e.target.closest("button"); if (!b) return; const d = b.dataset, f = b.closest("[data-ask]");
  if (f && "no" in d) answerAsk(f, "no"); else if (f && "always" in d) answerAsk(f, "always");
  else if (d.flip) root.dataset.theme = root.dataset.theme === "dark" ? "light" : "dark";
  else if ("new" in d) { select(null); } else if (d.sel) select(d.sel);
  else if ("panel" in d) { ui.panel = !ui.panel; redraw("top", "panel"); side(); }
  else if (d.tab) { ui.tab = d.tab; drawPanel(); side(); }
  else if ("agent" in d) { ui.agent = d.agent || null; ui.tab = "Agents"; ui.panel = true; redraw("top", "panel"); }
  else if (d.mode) { ui.mode = d.mode; redraw("dock"); say.focus(); }
  else if ("plan" in d) { ui.plan = !ui.plan; redraw("dock"); }
  else if ("clip" in d) $("#file").click(); else if ("stop" in d) tryCall("stop", { id: ui.sel });
  else if (d.menu) choose(+d.menu);
  else if (d.unq) { const q = await tryCall("unqueue", { id: ui.sel, msg: d.unq, now: "now" in d }); if (q && !("now" in d)) { say.value = [q.text, say.value].filter(Boolean).join("\n"); ui.images.push(...(q.images || [])); grow(); say.focus(); redraw("dock"); } }
  else if (d.undo) {
    if (!d.sure) { const r = await tryCall("rewind", { id: ui.sel, uuid: d.undo, dry: true }); if (!r) return; if (!r.canRewind || !r.filesChanged?.length) return toast(r.error || "No files changed since this message."); d.sure = 1; b.textContent = `Put back ${r.filesChanged.length} file${r.filesChanged.length > 1 ? "s" : ""}? Click again`; }
    else { const r = await tryCall("rewind", { id: ui.sel, uuid: d.undo }); b.textContent = "Put files back to here"; delete d.sure; if (r) { toast("Files are back. Changes made by commands are not undone."); side(); } }
  }
  else if ("close" in d) { if (cur().s.mode === "task" && !d.sure) { d.sure = 1; b.textContent = "Delete its copy and branch? Click again"; } else tryCall("close", { id: ui.sel }); }
});
say.focus();
