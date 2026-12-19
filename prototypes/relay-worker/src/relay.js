// PROTOTYPE for #546. An iroh relay (protocol v2 and v3, as in iroh-relay 1.7.0)
// on one Cloudflare Durable Object.
//
// It forwards datagrams between devices by public key. They are encrypted between
// the devices, so it sees who talks to whom, when and how much, and no content.
// A device needs the shared token AND must prove it holds its key. Nothing is
// stored and nothing is logged.

import { DurableObject } from "cloudflare:workers";
import { blake3 } from "@noble/hashes/blake3.js";

const F = { challenge: 0, auth: 1, ok: 2, denied: 3, send: 4, sendBatch: 5, recv: 6, recvBatch: 7, ping: 9, pong: 10, status: 13 };
const MAX_FRAME = 64 * 1024 + 64;
const utf8 = (s) => new TextEncoder().encode(s);
const hex = (b) => Array.from(b, (x) => x.toString(16).padStart(2, "0")).join("");
const frame = (type, ...parts) => {
  const out = new Uint8Array(1 + parts.reduce((n, p) => n + p.length, 0));
  out[0] = type;
  let at = 1;
  for (const p of parts) { out.set(p, at); at += p.length; }
  return out;
};

async function same(a, b) {
  const [x, y] = await Promise.all([a, b].map((s) => crypto.subtle.digest("SHA-256", utf8(s))));
  return crypto.subtle.timingSafeEqual(x, y);
}

export default {
  async fetch(request, env) {
    const url = new URL(request.url);
    // The latency probe of iroh's net report.
    if (url.pathname === "/ping") return new Response(null, { headers: { "access-control-allow-origin": "*" } });
    // Its check that no hotel sign-in page answers in our place.
    if (url.pathname === "/generate_204") {
      const asked = request.headers.get("x-iroh-challenge") ?? "";
      const ok = /^[A-Za-z0-9.\-_]{1,64}$/.test(asked);
      return new Response(null, { status: 204, headers: ok ? { "x-iroh-response": `response ${asked}` } : {} });
    }
    if (url.pathname !== "/relay") return new Response("not found\n", { status: 404 });
    if (request.headers.get("upgrade")?.toLowerCase() !== "websocket") return new Response("websocket only\n", { status: 426 });
    const token = request.headers.get("authorization")?.replace(/^Bearer /, "") ?? "";
    if (!env.RELAY_TOKEN || !(await same(token, env.RELAY_TOKEN))) return new Response("no\n", { status: 401 });
    return env.ROOM.getByName("relay").fetch(request);
  },
};

export class Room extends DurableObject {
  constructor(ctx, env) {
    super(ctx, env);
    // After hibernation the sockets are still open and this map is empty.
    this.devices = new Map();
    for (const ws of ctx.getWebSockets()) {
      const s = ws.deserializeAttachment();
      if (s?.id) this.devices.set(s.id, ws);
    }
  }

  async fetch(request) {
    const offered = (request.headers.get("sec-websocket-protocol") ?? "").split(",").map((s) => s.trim());
    const version = ["iroh-relay-v3", "iroh-relay-v2"].find((v) => offered.includes(v));
    if (!version) return new Response("unsupported protocol\n", { status: 400 });
    const [client, server] = Object.values(new WebSocketPair());
    this.ctx.acceptWebSocket(server);
    const challenge = crypto.getRandomValues(new Uint8Array(16));
    server.serializeAttachment({ challenge, url: version.endsWith("3") ? `https://${new URL(request.url).host}/` : null });
    server.send(frame(F.challenge, challenge));
    return new Response(null, { status: 101, webSocket: client, headers: { "sec-websocket-protocol": version } });
  }

  async webSocketMessage(ws, message) {
    if (typeof message === "string" || message.byteLength > MAX_FRAME || !message.byteLength) return ws.close(1002, "bad frame");
    const m = new Uint8Array(message);
    const id = ws.id ?? ws.deserializeAttachment()?.id;
    if (!id) return this.authenticate(ws, m);
    ws.id = id;
    switch (m[0]) {
      case F.send:
      case F.sendBatch: {
        if (m.length < 34) return ws.close(1002, "bad frame");
        const to = this.devices.get(hex(m.subarray(1, 33)));
        if (!to) return; // like UDP: the sender's own timers handle a peer that is away
        // Same layout both ways: only the type and the key in front change.
        m[0] += 2;
        m.set((ws.key ??= ws.deserializeAttachment().key), 1);
        try { to.send(m); } catch { this.gone(to); }
        return;
      }
      case F.ping:
        m[0] = F.pong;
        return ws.send(m);
      case F.pong:
        return;
      default:
        return ws.close(1002, "unexpected frame");
    }
  }

  async authenticate(ws, m) {
    const { challenge, url } = ws.deserializeAttachment();
    // type, key (32), length byte (64), signature
    if (m[0] !== F.auth || m.length !== 98 || m[33] !== 64) return ws.close(1002, "expected auth");
    const key = m.slice(1, 33);
    const signed = url
      ? blake3(new Uint8Array([...challenge, ...utf8(url)]), { context: utf8("iroh-relay handshake v3 challenge signature") })
      : blake3(challenge, { context: utf8("iroh-relay handshake v1 challenge signature") });
    let good = false;
    try {
      const k = await crypto.subtle.importKey("raw", key, { name: "Ed25519" }, false, ["verify"]);
      good = await crypto.subtle.verify("Ed25519", k, m.slice(34), signed);
    } catch {}
    if (!good) {
      const why = utf8("signature invalid");
      ws.send(frame(F.denied, new Uint8Array([why.length]), why));
      return ws.close(1008, "signature invalid");
    }
    const id = hex(key);
    const before = this.devices.get(id);
    ws.serializeAttachment({ id, key });
    ws.id = id;
    this.devices.set(id, ws);
    ws.send(frame(F.ok));
    if (before && before !== ws) try { before.send(new Uint8Array([F.status, 1])); before.close(1000, "replaced"); } catch {}
  }

  webSocketClose(ws) { this.gone(ws); }
  webSocketError(ws) { this.gone(ws); }
  gone(ws) {
    const id = ws.id ?? ws.deserializeAttachment()?.id;
    if (id && this.devices.get(id) === ws) this.devices.delete(id);
  }
}
