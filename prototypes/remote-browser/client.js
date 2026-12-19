const $ = (id) => document.getElementById(id), q = new URLSearchParams(location.search);
const canvas = $("screen"), ctx = canvas.getContext("2d", { alpha: false }), keys = $("keys"), menu = $("menu");
const hasVideo = typeof VideoDecoder === "function";
if (!hasVideo) q.set("codec", "jpeg");
const ws = new WebSocket(`ws://${location.host}/?${q}`);
ws.binaryType = "arraybuffer";
const send = (o) => ws.readyState === 1 && ws.send(JSON.stringify(o));
const on = {}; // for the bench
const stats = { frames: 0, bytes: 0, codec: "", decode: 0 };

// ---- pictures in
// WebKitGTK keeps the last frames back until more arrive. One byte that says "show
// the previous picture again" pushes them out. How many are needed is found out
// by waiting; an engine that answers at once gets none.
let nudges = 0, shown = 0;
const push = (n, k) => { for (let z = 1; z <= k; z++) decoder.decode(new EncodedVideoChunk({ type: "delta", timestamp: n * 16 + z, data: new Uint8Array([0x88]) })); };
let decoder, configured = "", heads = new Map(), chain = Promise.resolve();
function draw(img, head) {
  const w = img.displayWidth ?? img.width, h = img.displayHeight ?? img.height;
  if (canvas.width !== w || canvas.height !== h) { canvas.width = w; canvas.height = h; }
  ctx.drawImage(img, 0, 0); on.frame?.(img, head); img.close();
  stats.frames++; stats.decode = performance.now() - head.at; shown = head.n;
}
ws.onmessage = ({ data }) => {
  if (typeof data === "string") return told(JSON.parse(data));
  const len = new DataView(data).getUint16(0), head = JSON.parse(new TextDecoder().decode(new Uint8Array(data, 2, len))), body = new Uint8Array(data, 2 + len);
  // On arrival, not once drawn: a decoder may lose a frame, and the sender would wait
  // for it for ever.
  send({ t: "ack", n: head.n });
  head.at = performance.now(); stats.bytes += data.byteLength; stats.codec = head.codec;
  if (head.codec === "jpeg") {
    chain = chain.then(() => createImageBitmap(new Blob([body], { type: "image/jpeg" }))).then((img) => draw(img, head)).catch(console.error);
    return;
  }
  if (!decoder || decoder.state === "closed") decoder = new VideoDecoder({ output: (f) => { const h = heads.get(f.timestamp); if (!h) return f.close(); heads.delete(f.timestamp); draw(f, h); }, error: (e) => { on.error?.(String(e)); $("info").textContent = e; } });
  // A decoder in WebKitGTK keeps its first size, so a new size gets a new decoder.
  if (configured !== head.codec + head.px && head.key) { if (decoder.state === "configured") decoder.reset(); heads.clear(); decoder.configure({ codec: head.codec, optimizeForLatency: true }); configured = head.codec + head.px; }
  heads.set(head.n * 16, head);
  decoder.decode(new EncodedVideoChunk({ type: head.key ? "key" : "delta", timestamp: head.n * 16, data: body }));
  push(head.n, nudges);
  const stuck = (z) => setTimeout(() => { 
    if (!heads.has(head.n * 16) || shown > head.n) return heads.delete(head.n * 16);
    if (z < 8) { push(head.n, 1); nudges = Math.min(3, Math.max(nudges, z + 1)); return stuck(z + 1); }
    heads.delete(head.n * 16); stats.lost = (stats.lost ?? 0) + 1; send({ t: "key-frame" }); }, 40);
  stuck(nudges);
};
function told(m) {
  on[m.t]?.(m);
  if (m.t === "ready") { fit(); keys.focus(); }
  if (m.t === "at") $("url").value = m.url;
  if (m.t === "cursor") canvas.style.cursor = m.c;
  if (m.t === "select") select(m);
  if (m.t === "dialog") ask(m);
  if (m.t === "file") ask({ kind: "prompt", message: "File on the remote machine (full path):", file: true });
}

// ---- input out
const mods = (e) => (e.altKey && 1) | (e.ctrlKey && 2) | (e.metaKey && 4) | (e.shiftKey && 8);
const at = (e) => { const r = canvas.getBoundingClientRect(); return { x: Math.round(e.clientX - r.left), y: Math.round(e.clientY - r.top), modifiers: mods(e) }; };
const button = ["left", "middle", "right"];
let moved;
canvas.onmousemove = (e) => { if (!moved) requestAnimationFrame(() => { send({ t: "mouse", e: moved }); moved = null; }); moved = { type: "mouseMoved", ...at(e), button: e.buttons & 1 ? "left" : "none", buttons: e.buttons }; };
canvas.onmousedown = (e) => { e.preventDefault(); menu.hidden = true; const p = at(e); keys.style.left = p.x + "px"; keys.style.top = p.y + "px"; keys.focus(); send({ t: "mouse", e: { type: "mousePressed", ...p, button: button[e.button], buttons: e.buttons, clickCount: e.detail } }); };
addEventListener("mouseup", (e) => e.target === canvas && send({ t: "mouse", e: { type: "mouseReleased", ...at(e), button: button[e.button], buttons: e.buttons, clickCount: e.detail } }));
canvas.oncontextmenu = (e) => e.preventDefault();
let wheel;
canvas.addEventListener("wheel", (e) => { e.preventDefault(); const k = e.deltaMode ? 40 : 1; if (!wheel) { wheel = { type: "mouseWheel", ...at(e), deltaX: 0, deltaY: 0 }; requestAnimationFrame(() => { send({ t: "mouse", e: wheel }); wheel = null; }); } wheel.deltaX += e.deltaX * k; wheel.deltaY += e.deltaY * k; }, { passive: false });

let composing = false;
const press = (e, type) => {
  const ch = e.key.length === 1 && !e.ctrlKey && !e.metaKey ? e.key : e.key === "Enter" ? "\r" : "";
  send({ t: "key", e: { type: type ?? (ch ? "keyDown" : "rawKeyDown"), key: e.key, code: e.code, windowsVirtualKeyCode: e.keyCode, modifiers: mods(e), autoRepeat: e.repeat, location: e.location, ...(type ? {} : { text: ch, unmodifiedText: ch }) } });
};
keys.onkeydown = (e) => {
  if (composing || e.isComposing || e.key === "Dead" || e.key === "Process" || e.key === "Unidentified") return; // the input method's turn
  const k = e.code, cmd = e.ctrlKey || e.metaKey;
  if (cmd && k === "KeyV") return; // becomes a paste event
  e.preventDefault();
  if (cmd && (k === "KeyC" || k === "KeyX")) copy();
  // The layout must not matter: Ctrl+A is the same key under a Cyrillic layout.
  if (cmd && /^Key[A-Z]$/.test(k)) return shortcut(e, k[3]);
  press(e);
};
const shortcut = (e, letter) => send({ t: "key", e: { type: "rawKeyDown", key: letter.toLowerCase(), code: e.code, windowsVirtualKeyCode: letter.charCodeAt(0), modifiers: mods(e), commands: { A: ["selectAll"], Z: [e.shiftKey ? "redo" : "undo"], X: ["cut"] }[letter] } });
keys.onkeyup = (e) => !composing && press(e, "keyUp");
keys.addEventListener("compositionstart", () => (composing = true));
keys.addEventListener("compositionend", (e) => { composing = false; if (e.data) send({ t: "text", text: e.data }); keys.value = ""; });
keys.addEventListener("input", (e) => { if (!composing && e.inputType !== "insertFromPaste" && keys.value) send({ t: "text", text: keys.value }); if (!composing) keys.value = ""; });
keys.addEventListener("paste", (e) => { e.preventDefault(); send({ t: "text", text: e.clipboardData.getData("text/plain") }); });
let copies = 0;
// The text arrives later than the key press, so the promise goes to the clipboard.
const copy = () => {
  const id = ++copies, text = new Promise((r) => (on.copied = (m) => m.id === id && r(m.text)));
  send({ t: "copy", id });
  return navigator.clipboard.write([new ClipboardItem({ "text/plain": text.then((t) => new Blob([t], { type: "text/plain" })) })]).catch((e) => on.error?.("copy: " + e));
};

// ---- what pictures leave out
function select(m) {
  menu.replaceChildren(...m.items.map(([label, off], i) => { const d = document.createElement("div"); d.textContent = label; d.className = off ? "off" : i === m.at ? "on" : ""; if (!off) d.onclick = () => { send({ t: "pick", i }); menu.hidden = true; keys.focus(); }; return d; }));
  Object.assign(menu.style, { left: m.x + "px", top: m.y + 2 + "px", minWidth: m.w + "px" }); menu.hidden = false;
}
function ask(m) {
  const d = $("ask"), input = d.querySelector("input"); d.querySelector("p").textContent = m.message; input.hidden = m.kind !== "prompt"; input.value = "";
  d.onclose = () => { const yes = d.returnValue === "yes"; m.file ? send({ t: "file", files: yes && input.value ? [input.value] : [] }) : send({ t: "dialog", accept: yes, text: input.value }); keys.focus(); };
  d.showModal();
}
const fit = () => { const r = canvas.getBoundingClientRect(); send({ t: "size", w: Math.round(r.width) & ~1, h: Math.round(r.height) & ~1, dpr: +(q.get("dpr") ?? devicePixelRatio) }); };
let later; addEventListener("resize", () => { clearTimeout(later); later = setTimeout(fit, 120); });
$("url").onkeydown = (e) => { if (e.key === "Enter") { send({ t: "go", url: e.target.value }); keys.focus(); } };
$("back").onclick = () => send({ t: "back" }); $("reload").onclick = () => send({ t: "reload" });
let last = { ...stats }; setInterval(() => { $("info").textContent = `${stats.codec} · ${stats.frames - last.frames} fps · ${(((stats.bytes - last.bytes) * 8) / 1e6).toFixed(1)} Mbit/s`; last = { ...stats }; }, 1000);
window.deck = { heads, get nudges() { return nudges; }, get queue() { return [decoder?.state, decoder?.decodeQueueSize]; }, send, on, stats, q, hasVideo };
