// Run in the client page by bench.py: drives the remote page and times pictures.
async function bench(what) {
  const { send, on, stats, q } = deck, sleep = (ms) => new Promise((r) => setTimeout(r, ms));
  const probe = new OffscreenCanvas(160, 20).getContext("2d", { willReadFrequently: true });
  let seen = -1, hit; const times = []; const log = [];
  on.frame = (img, head) => {
    const k = (img.displayWidth ?? img.width) / head.w;
    probe.drawImage(document.getElementById("screen"), 0, 0, 160 * k, 20 * k, 0, 0, 160, 20);
    const d = probe.getImageData(0, 10, 160, 1).data; let v = 0;
    for (let i = 0; i < 8; i++) if (d[(i * 20 + 10) * 4] > 128) v |= 1 << i;
    if (v !== seen) { seen = v; hit?.(v); }
    times.push(performance.now()); log.push([head.n, v, Math.round(performance.now() - head.at)]);
  };
  let ids = 0; const evals = new Map(); on.value = (m) => { evals.get(m.id)?.(m.value); };
  const run = (code) => new Promise((r) => { evals.set(++ids, r); send({ t: "eval", id: ids, code }); });
  const remote = () => new Promise((r) => { on.stats = r; send({ t: "stats" }); });
  const reach = (v, ms = 3000) => new Promise((r) => { if (seen === v) return r(true); const t = setTimeout(() => { hit = null; r(false); }, ms); hit = (x) => { if (x === v) { clearTimeout(t); hit = null; r(true); } }; });
  const sum = (a) => { a = [...a].sort((x, y) => x - y); const p = (f) => Math.round(a[Math.min(a.length - 1, Math.floor(a.length * f))] * 10) / 10; return { median: p(0.5), p95: p(0.95), max: p(1), n: a.length }; };
  const key = (ch) => { send({ t: "key", e: { type: "keyDown", key: ch, text: ch, unmodifiedText: ch } }); send({ t: "key", e: { type: "keyUp", key: ch } }); };
  for (let i = 0; i < 100 && (await run("document.readyState+!!window.show")) !== "completetrue"; i++) await sleep(50);
  await run("text.focus()"); await sleep(800);
  const out = { codec: stats.codec };
  if (what === "typing") {
    for (let warm = 0; warm < 2; warm++) { // the second pass is measured, with the link known
      const lat = []; const s0 = { ...stats };
      for (let i = 0; i < 40; i++) {
        const want = (seen + 1) & 255, t = performance.now(), r = reach(want);
        key("abcdefgh "[i % 9]); if (await r) lat.push(performance.now() - t); else out.missed = (out.missed ?? 0) + 1;
        await sleep(60 + Math.random() * 60);
      }
      Object.assign(out, sum(lat), { kbPerKey: Math.round((stats.bytes - s0.bytes) / 400) / 100 });
    }
    // fast typing: 15 keys a second without waiting
    const base = seen, sent = []; const lat = []; let last = base;
    hit = (v) => { const upto = (v - base) & 255; for (let i = (last - base) & 255; i < upto; i++) lat.push(performance.now() - sent[i]); last = v; };
    for (let i = 0; i < 60; i++) { sent.push(performance.now()); key("qwerty "[i % 7]); await sleep(66); }
    await sleep(1500); hit = null; out.fast = sum(lat);
  }
  if (what === "scroll" || what === "video") {
    await run(what === "scroll" ? "watch=true" : "play(true)"); await sleep(300);
    const s0 = { ...stats }, r0 = await remote(), t0 = performance.now(); times.length = 0;
    const sentAt = new Map(); const lat = [];
    if (what === "scroll") { while (performance.now() - t0 < 5000) { send({ t: "mouse", e: { type: "mouseWheel", x: 500, y: 400, deltaX: 0, deltaY: 60 } }); await sleep(16); } }
    else for (let i = 0; i < 12; i++) { const want = (seen + 1) & 255, t = performance.now(), r = reach(want); key("v"); if (await r) lat.push(performance.now() - t); await sleep(350); }
    const s = (performance.now() - t0) / 1e3, gaps = times.slice(1).map((t, i) => t - times[i]);
    Object.assign(out, { fps: Math.round((stats.frames - s0.frames) / s), mbit: Math.round(((stats.bytes - s0.bytes) * 8) / s / 1e4) / 100, frameGap: sum(gaps) });
    if (lat.length) out.typingMeanwhile = sum(lat);
    out.client = [deck.heads.size, deck.nudges, deck.queue, stats.frames, stats.lost];
    out.remote = await remote(); out.page = await run('JSON.stringify([scrollY, count, document.visibilityState, document.hasFocus()])');
  }
  if (out.missed) out.log = log.slice(-12);
  return out;
}
