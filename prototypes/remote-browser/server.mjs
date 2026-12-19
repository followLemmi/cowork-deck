// PROTOTYPE for #545 - throwaway. A browser that runs on this machine and is
// seen and driven from a page elsewhere.
//
//   node server.mjs [start address]
//
// Chrome runs headless with a profile of its own, thrown away at the end.
// ?link=lan|direct|relay|slow in the page imitates a connection.

import { spawn } from "node:child_process";
import { createServer } from "node:http";
import { mkdtempSync, readFileSync, rmSync, existsSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, dirname } from "node:path";
import { fileURLToPath } from "node:url";
import { randomBytes } from "node:crypto";
import { WebSocketServer, WebSocket } from "ws";

const here = dirname(fileURLToPath(import.meta.url));
const PORT = +(process.env.PORT ?? 4549), PAGES = PORT + 1;
const token = process.env.TOKEN ?? randomBytes(16).toString("hex");
// one-way delay in ms, bits per second: the routes measured for #546
const LINKS = { none: [0, 1e10], lan: [0.5, 3e8], direct: [12.5, 9e7], relay: [52, 6e7], slow: [52, 1e6] };
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

// ---- Chrome ---------------------------------------------------------------

const profile = mkdtempSync(join(tmpdir(), "deck-browser-"));
// Chrome captures a tab without asking when its title matches. The name cannot be
// guessed, so no other page gets to capture anything.
const CAPTURE = `deck-${randomBytes(12).toString("hex")}`;
const chrome = spawn(process.env.CHROME ?? "google-chrome", [
  "--headless=new", "--remote-debugging-port=0", `--user-data-dir=${profile}`, "--no-first-run", "--no-default-browser-check",
  "--disable-sync", "--disable-background-networking", ...(+process.env.DENSITY ? [`--force-device-scale-factor=${process.env.DENSITY}`] : []),
  `--auto-select-tab-capture-source-by-title=${CAPTURE}`,
  "--disable-background-timer-throttling", "--disable-renderer-backgrounding", "--disable-backgrounding-occluded-windows", "about:blank",
], { stdio: "ignore" });
const bye = () => { chrome.kill(); setTimeout(() => { rmSync(profile, { recursive: true, force: true }); process.exit(); }, 300); };
process.on("unhandledRejection", (e) => console.error(String(e)));
process.on("SIGINT", bye); process.on("SIGTERM", bye);
while (!existsSync(join(profile, "DevToolsActivePort"))) await sleep(50);
await sleep(50);
const [port, path] = readFileSync(join(profile, "DevToolsActivePort"), "utf8").split("\n");
const cdp = new WebSocket(`ws://127.0.0.1:${port}${path}`, { perMessageDeflate: false, maxPayload: 1 << 28 });
await new Promise((r) => cdp.once("open", r));
let seq = 0;
const waiting = new Map(), handlers = new Map();
cdp.on("message", (raw) => {
  const m = JSON.parse(raw);
  if (m.id) { const w = waiting.get(m.id); waiting.delete(m.id); m.error ? w?.[1](new Error(`${w[2]}: ${m.error.message}`)) : w?.[0](m.result); }
  else handlers.get(m.sessionId ?? "")?.(m.method, m.params);
});
const call = (method, params = {}, sessionId) => new Promise((ok, no) => {
  waiting.set(++seq, [ok, no, method]);
  cdp.send(JSON.stringify({ id: seq, method, params, sessionId }));
});

// A page of ours in the same Chrome captures the tab and turns it into video: the
// encoder comes with the browser, so nothing is shipped or built per platform.
async function makeEncoder(onChunk) {
  const { targetId } = await call("Target.createTarget", { url: `http://127.0.0.1:${PAGES}/encoder.html`, newWindow: true });
  const { sessionId } = await call("Target.attachToTarget", { targetId, flatten: true });
  handlers.set(sessionId, (method, p) => method === "Runtime.bindingCalled" && onChunk(JSON.parse(p.payload)));
  await call("Runtime.enable", {}, sessionId);
  await call("Runtime.addBinding", { name: "chunk" }, sessionId);
  const run = (expression, more) => call("Runtime.evaluate", { expression, ...more }, sessionId);
  for (let i = 0; i < 100 && (await run("typeof grant")).result.value !== "function"; i++) await sleep(50);
  return {
    async start(o) { const r = await run(`start(${JSON.stringify(o)})`, { userGesture: true, awaitPromise: true, returnByValue: true }); if (r.exceptionDetails) throw new Error("capture: " + (r.exceptionDetails.exception?.description ?? r.exceptionDetails.text)); },
    grant: (o) => run(`grant(${JSON.stringify(o)})`).catch(() => {}),
    refresh: () => run("wantKey = true; refine = 0; go(true)").catch(() => {}),
    close: () => call("Target.closeTarget", { targetId }).catch(() => {}),
  };
}

// ---- one viewer ------------------------------------------------------------

const INJECT = readFileSync(join(here, "inject.js"), "utf8");

async function view(ws, q) {
  const [delay, rate] = LINKS[q.get("link")] ?? LINKS.none;
  const video = q.get("codec") !== "jpeg";
  // The imitated connection: a queue that drains at a rate, then a delay.
  const line = (deliver) => { let free = 0; return (data, size) => {
    const now = performance.now(); free = Math.max(now, free) + (size * 8e3) / rate;
    setTimeout(deliver, free + delay - now, data); }; };
  const down = line((d) => ws.readyState === 1 && ws.send(d));
  const up = line((d) => onInput(d).catch((e) => console.error(String(e))));
  const tell = (o) => { const s = JSON.stringify(o); down(s, s.length); };
  let shown;
  const spent = [];
  const stats = { bytes: 0, frames: 0, dropped: 0 };
  let session, target, size = { w: 1280, h: 800, dpr: 1 }, next = null, n = 0, closed = false, encoder, chooser, still;

  // Frames are sent only as fast as the link drains them. An old frame nobody has
  // seen yet is replaced, never queued: that is what keeps typing usable.
  const flight = new Map();
  let inFlight = 0, window = 60e3, minRtt = Infinity, busy = 0, level = 0, needKey = true;
  const QUALITY = [80, 60, 40];
  const room = () => flight.size === 0 || inFlight < window;
  const pump = () => {
    if (closed) return;
    if (!video) { if (next && room()) { const f = next; next = null; ship(Buffer.from(f.data, "base64"), f, "jpeg", true); } return; }
    if (!encoder || busy > 1 || !room()) return;
    const bitrate = Math.max(3e5, Math.min(12e6, (window * 8e3) / Math.max(20, minRtt === Infinity ? 100 : minRtt) * 0.8));
    busy++; encoder.grant({ key: needKey, bitrate }); needKey = false;
    pump();
  };
  const onChunk = (c) => {
    busy--;
    if (c.lost) stats.encoderDropped = c.lost;
    if (c.error) { console.error("encoder:", c.error); needKey = true; }
    else { if (process.env.BENCH && `${c.w}x${c.h}` !== shown) console.error(Math.round(performance.now()), "frames now", (shown = `${c.w}x${c.h}`), "wanted", size); spent.push(c.spent); if (spent.length > 60) spent.shift(); ship(Buffer.from(c.data, "base64"), { n: ++n, w: size.w, h: size.h, px: `${c.w}x${c.h}` }, c.codec, c.key); }
    pump();
  };
  const ship = (body, f, codec, key) => {
    const head = Buffer.from(JSON.stringify({ n: f.n, codec, key, w: f.w, h: f.h, px: f.px, still: f.still }));
    const len = Buffer.alloc(2); len.writeUInt16BE(head.length);
    const all = Buffer.concat([len, head, body]);
    flight.set(f.n, [all.length, performance.now()]); inFlight += all.length; stats.bytes += all.length; stats.frames++;
    down(all, all.length);
  };
  const acked = (k) => {
    const f = flight.get(k); if (!f) return;
    const full = inFlight > window / 2;
    flight.delete(k); inFlight -= f[0];
    const rtt = performance.now() - f[1];
    minRtt = Math.min(minRtt, rtt);
    // Grow while frames come back on time, shrink when they begin to queue.
    window = rtt < minRtt + 40 ? (full ? Math.min(window * 1.15, 4e6) : window) : Math.max(window * 0.8, 8e3);
    pump();
  };
  const offer = (data, extra = {}) => { if (next) stats.dropped++; next = { data, n: ++n, w: size.w, h: size.h, ...extra }; pump(); };

  async function attach(id) {
    if (session) await call("Page.stopScreencast", {}, session).catch(() => {});
    target = id;
    ({ sessionId: session } = await call("Target.attachToTarget", { targetId: id, flatten: true }));
    const s = session, on = (m, p) => call(m, p, s);
    await call("Target.activateTarget", { targetId: id });
    handlers.set(s, (method, p) => {
      if (s !== session) return;
      if (method === "Page.screencastFrame") {
        call("Page.screencastFrameAck", { sessionId: p.sessionId }, s).catch(() => {});
        offer(p.data);
        // A crisp picture once things stop moving.
        clearTimeout(still);
        still = setTimeout(() => call("Page.captureScreenshot", { format: "jpeg", quality: 92, optimizeForSpeed: true }, s)
          .then((r) => s === session && !video && offer(r.data, { still: true })).catch(() => {}), 250);
      } else if (method === "Page.frameNavigated" && !p.frame.parentId) tell({ t: "at", url: p.frame.url });
      else if (method === "Page.javascriptDialogOpening") tell({ t: "dialog", kind: p.type, message: p.message });
      else if (method === "Page.fileChooserOpened") { chooser = p.backendNodeId; tell({ t: "file" }); }
      else if (method === "Runtime.bindingCalled") tell(JSON.parse(p.payload));
      else if (method === "Page.loadEventFired") tell({ t: "loaded" });
    });
    await on("Page.enable"); await on("Runtime.enable"); await on("DOM.enable");
    await on("Page.setInterceptFileChooserDialog", { enabled: true });
    await on("Runtime.addBinding", { name: "__deck" });
    await on("Page.addScriptToEvaluateOnNewDocument", { source: INJECT });
    await on("Runtime.evaluate", { expression: INJECT });
    await on("Emulation.setFocusEmulationEnabled", { enabled: true });
    await resize();
  }
  let resizing = Promise.resolve();
  const resize = () => (resizing = resizing.catch(() => {}).then(doResize));
  async function doResize() {
    const on = (m, p) => call(m, p, session), px = { w: Math.round(size.w * size.dpr), h: Math.round(size.h * size.dpr) };
    if (video) {
      // What is captured is the window, so the window itself takes the size.
      const { windowId } = await call("Browser.getWindowForTarget", { targetId: target });
      const ask = async (e) => (await on("Runtime.evaluate", { expression: e, returnByValue: true })).result.value;
      const { bounds } = await call("Browser.getWindowBounds", { windowId });
      const extra = bounds.height - (await ask("innerHeight")), side = bounds.width - (await ask("innerWidth"));
      const height = async (h) => { await call("Browser.setWindowBounds", { windowId, bounds: { width: size.w + side, height: h } }); await sleep(80); };
      await height(size.h + extra);
      const title = await ask(`(() => { const t = document.title; document.title = ${JSON.stringify(CAPTURE)}; return t; })()`);
      await sleep(60);
      if (process.env.BENCH) console.error(Math.round(performance.now()), 'start', px, await ask('document.title.length'));
      try { await encoder.start(px); } finally { await ask(`document.title = ${JSON.stringify(title)}`); }
      needKey = true; pump();
      // Capturing puts a "this tab is being shared" bar in the window, taking height
      // from the page. Give it back. Inner height is in the window's own pixels.
      await sleep(250);
      const lost = size.h - (await ask("innerHeight"));
      if (lost > 0) await height(size.h + extra + lost);
      return;
    }
    await on("Page.stopScreencast");
    await on("Emulation.setDeviceMetricsOverride", { width: size.w, height: size.h, deviceScaleFactor: size.dpr, mobile: false });
    await on("Page.startScreencast", { format: "jpeg", quality: QUALITY[level], maxWidth: px.w, maxHeight: px.h });
  }
  // A link that opens a new tab: follow it, as there is one view here.
  const opened = (method, p) => { if (method === "Target.targetCreated" && p.targetInfo.type === "page" && target && p.targetInfo.openerId === target) { tell({ t: "tab", url: p.targetInfo.url }); attach(p.targetInfo.targetId); } };

  async function onInput(raw) {
    const m = JSON.parse(raw), on = (a, b) => call(a, b, session);
    if (m.t === "ack") return acked(m.n);
    if (m.t === "key-frame") { return encoder?.refresh(); }
    if (m.t === "key") return on("Input.dispatchKeyEvent", m.e);
    if (m.t === "text") return on("Input.insertText", { text: m.text });
    if (m.t === "mouse") return on("Input.dispatchMouseEvent", m.e);
    if (m.t === "go") return on("Page.navigate", { url: /^[a-z]+:/.test(m.url) ? m.url : `http://${m.url}` });
    if (m.t === "back") { const h = await on("Page.getNavigationHistory"); const e = h.entries[h.currentIndex - 1]; return e && on("Page.navigateToHistoryEntry", { entryId: e.id }); }
    if (m.t === "reload") return on("Page.reload");
    if (m.t === "size") { size = { w: m.w, h: m.h, dpr: m.dpr }; return resize(); }
    if (m.t === "dialog") return on("Page.handleJavaScriptDialog", { accept: m.accept, promptText: m.text });
    if (m.t === "file") return on("DOM.setFileInputFiles", { files: m.files, backendNodeId: chooser });
    if (m.t === "pick") return on("Runtime.evaluate", { expression: `__deckPick(${+m.i})` });
    if (m.t === "copy") { const r = await on("Runtime.evaluate", { expression: "__deckCopy()", returnByValue: true }); return tell({ t: "copied", id: m.id, text: r.result.value ?? "" }); }
    if (m.t === "stats") return tell({ t: "stats", ...stats, busy, flight: [...flight].map(([k, f]) => [k, f[0], Math.round(performance.now() - f[1])]), n, window, minRtt, spent: Math.round(spent.reduce((a, x) => a + x, 0) / (spent.length || 1)) });
    if (m.t === "eval" && process.env.BENCH) { const r = await on("Runtime.evaluate", { expression: m.code, returnByValue: true }); return tell({ t: "value", id: m.id, value: r.result.value }); }
  }
  ws.on("message", (raw) => up(raw, raw.length));
  ws.on("close", () => { closed = true; handlers.delete(session); watchers.delete(opened); encoder?.close(); call("Target.closeTarget", { targetId: target }).catch(() => {}); });
  watchers.add(opened);
  if (video) encoder = await makeEncoder(onChunk);
  const { targetId } = await call("Target.createTarget", { url: "about:blank", newWindow: true });
  await attach(targetId);
  tell({ t: "ready" });
  await call("Page.navigate", { url: q.get("url") || process.argv[2] || `http://127.0.0.1:${PAGES}/test.html` }, session);
}
const watchers = new Set();
handlers.set("", (m, p) => watchers.forEach((w) => w(m, p)));
await call("Target.setDiscoverTargets", { discover: true });

// ---- pages -----------------------------------------------------------------

const TYPES = { html: "text/html; charset=utf-8", js: "text/javascript; charset=utf-8", css: "text/css" };
const file = (res, name) => { try { res.writeHead(200, { "content-type": TYPES[name.split(".").pop()] }); res.end(readFileSync(join(here, name))); } catch { res.writeHead(404); res.end(); } };
// What a project's own dev server would be: reachable from this machine only.
createServer((req, res) => file(res, { "/encoder.html": "encoder.html", "/test.html": "test.html" }[req.url.split("?")[0]] ?? "none")).listen(PAGES, "127.0.0.1");

const ok = (req) => { const u = new URL(req.url, "http://x"); return [`127.0.0.1:${PORT}`, `localhost:${PORT}`].includes(req.headers.host) && u.searchParams.get("k") === token && u; };
const http = createServer((req, res) => {
  const p = req.url.split("?")[0];
  if (p === "/client.js") return file(res, "client.js");
  if (p !== "/" || !ok(req)) { res.writeHead(403); return res.end("forbidden\n"); }
  file(res, "client.html");
}).listen(PORT, "127.0.0.1", () => console.log(`http://127.0.0.1:${PORT}/?k=${token}`));
const wss = new WebSocketServer({ noServer: true, perMessageDeflate: false });
http.on("upgrade", (req, sock, head) => { const u = ok(req); if (!u) return sock.destroy(); wss.handleUpgrade(req, sock, head, (ws) => view(ws, u.searchParams).catch((e) => { console.error(e); ws.close(); })); });
