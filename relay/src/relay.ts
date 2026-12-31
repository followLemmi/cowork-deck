// Our iroh relay (#575, ADR-0023): iroh's relay protocol, v2 and v3 as iroh-relay
// 1.7 speaks them, on one Cloudflare Durable Object, so iroh uses it unchanged.
//
// It forwards datagrams between devices by public key. They are encrypted between
// the devices, so it sees who talks to whom, when and how much, and no content.
// A device needs the shared token AND must prove it holds its key. Nothing is
// logged; what is stored is how much each key sent today, for the limits of
// ./limits.ts.
//
// It has no UDP side, so it cannot tell a device its public address; the app asks
// one of iroh's public relays for that (crates/cowork-core/src/peer/relay.rs).

import { DurableObject } from "cloudflare:workers";
import { blake3 } from "@noble/hashes/blake3.js";
import { Allowance, countIn, dayOf, fresh, limitsFrom, type Limits, type Used } from "./limits";

interface Env {
  RELAY_TOKEN?: string;
  ROOM: { getByName(name: string): { fetch(request: Request): Promise<Response> } };
  [limit: string]: unknown;
}

/** What a socket keeps across hibernation, when the object's memory is let go. */
interface Kept {
  challenge?: Uint8Array;
  url?: string | null;
  id?: string;
  key?: Uint8Array;
}

const F = { challenge: 0, auth: 1, ok: 2, denied: 3, send: 4, sendBatch: 5, recv: 6, recvBatch: 7, ping: 9, pong: 10, status: 13 };
const MAX_FRAME = 64 * 1024 + 64;
/** How many messages a device sends between two writes of what it used. That many are
 *  forgotten when the object is let go of in between; the free day has 100,000 writes. */
const SAVE_EVERY = 500;

const utf8 = (s: string) => new TextEncoder().encode(s);
const hex = (b: Uint8Array) => Array.from(b, (x) => x.toString(16).padStart(2, "0")).join("");
const frame = (type: number, ...parts: Uint8Array[]) => {
  const out = new Uint8Array(1 + parts.reduce((n, p) => n + p.length, 0));
  out[0] = type;
  let at = 1;
  for (const p of parts) {
    out.set(p, at);
    at += p.length;
  }
  return out;
};
const denied = (why: string) => {
  const said = utf8(why);
  return frame(F.denied, new Uint8Array([said.length]), said);
};

async function same(a: string, b: string): Promise<boolean> {
  const [x, y] = await Promise.all([a, b].map((s) => crypto.subtle.digest("SHA-256", utf8(s))));
  // Cloudflare's own addition to SubtleCrypto.
  return crypto.subtle.timingSafeEqual(x, y);
}

export default {
  async fetch(request: Request, env: Env): Promise<Response> {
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
    const token = request.headers.get("authorization")?.replace(/^Bearer /, "") ?? url.searchParams.get("token") ?? "";
    if (!env.RELAY_TOKEN || !(await same(token, env.RELAY_TOKEN))) return new Response("no\n", { status: 401 });
    return env.ROOM.getByName("relay").fetch(request);
  },
};

export class Room extends DurableObject<Env> {
  private readonly limits: Limits;
  private readonly devices = new Map<string, WebSocket>();
  private readonly allowances = new Map<string, Allowance>();
  /** What the room used today, all devices together. */
  private room: Used = fresh(dayOf(Date.now()));
  private unsaved = new Map<string, number>();

  constructor(ctx: DurableObjectState, env: Env) {
    super(ctx, env);
    this.limits = limitsFrom(env);
    // After hibernation the sockets are still open and these maps are empty.
    for (const ws of ctx.getWebSockets()) {
      const kept = ws.deserializeAttachment() as Kept | null;
      if (kept?.id) this.devices.set(kept.id, ws);
    }
    ctx.blockConcurrencyWhile(async () => {
      const room = await ctx.storage.get<Used>("room");
      if (room && room.day === dayOf(Date.now())) this.room = room;
    });
  }

  async fetch(request: Request): Promise<Response> {
    const offered = (request.headers.get("sec-websocket-protocol") ?? "").split(",").map((s) => s.trim());
    const version = ["iroh-relay-v3", "iroh-relay-v2"].find((v) => offered.includes(v));
    if (!version) return new Response("unsupported protocol\n", { status: 400 });
    const [client, server] = Object.values(new WebSocketPair());
    this.ctx.acceptWebSocket(server);
    const challenge = crypto.getRandomValues(new Uint8Array(16));
    const kept: Kept = { challenge, url: version.endsWith("3") ? `https://${new URL(request.url).host}/` : null };
    server.serializeAttachment(kept);
    server.send(frame(F.challenge, challenge));
    return new Response(null, { status: 101, webSocket: client, headers: { "sec-websocket-protocol": version } });
  }

  async webSocketMessage(ws: WebSocket, message: ArrayBuffer | string): Promise<void> {
    if (typeof message === "string" || message.byteLength > MAX_FRAME || !message.byteLength) return ws.close(1002, "bad frame");
    const m = new Uint8Array(message);
    const kept = ws.deserializeAttachment() as Kept;
    if (!kept.id || !kept.key) return this.authenticate(ws, m, kept);
    switch (m[0]) {
      case F.send:
      case F.sendBatch: {
        if (m.length < 34) return ws.close(1002, "bad frame");
        const allowance = await this.allowance(kept.id);
        const passes = allowance.take(m.length, Date.now(), this.room);
        await this.count(kept.id, allowance);
        if (!passes) return; // dropped, as a full link would
        const to = this.devices.get(hex(m.subarray(1, 33)));
        if (!to) return; // like UDP: the sender's own timers handle a peer that is away
        // Same layout both ways: only the type and the key in front change.
        m[0] += 2;
        m.set(kept.key, 1);
        try {
          to.send(m);
        } catch {
          void this.gone(to);
        }
        return;
      }
      case F.ping:
        countIn(this.room, Date.now());
        m[0] = F.pong;
        return ws.send(m);
      case F.pong:
        return;
      default:
        return ws.close(1002, "unexpected frame");
    }
  }

  private async authenticate(ws: WebSocket, m: Uint8Array, kept: Kept): Promise<void> {
    const { challenge, url } = kept;
    // type, key (32), length byte (64), signature
    if (!challenge || m[0] !== F.auth || m.length !== 98 || m[33] !== 64) return ws.close(1002, "expected auth");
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
      ws.send(denied("signature invalid"));
      return ws.close(1008, "signature invalid");
    }
    const id = hex(key);
    const before = this.devices.get(id);
    if (!before && this.devices.size >= this.limits.devices) {
      ws.send(denied("the relay is full"));
      return ws.close(1008, "the relay is full");
    }
    ws.serializeAttachment({ id, key } satisfies Kept);
    this.devices.set(id, ws);
    ws.send(frame(F.ok));
    if (before && before !== ws) {
      try {
        before.send(new Uint8Array([F.status, 1]));
        before.close(1000, "replaced");
      } catch {}
    }
  }

  /** The device's allowance, with what it used today read back after hibernation. */
  private async allowance(id: string): Promise<Allowance> {
    let allowance = this.allowances.get(id);
    if (!allowance) {
      const today = dayOf(Date.now());
      const used = await this.ctx.storage.get<Used>(`used:${id}`);
      allowance = new Allowance(this.limits, used?.day === today ? used : fresh(today), Date.now());
      this.allowances.set(id, allowance);
    }
    return allowance;
  }

  /** Write what was used now and then, so a day's count outlives hibernation. */
  private async count(id: string, allowance: Allowance, now = false): Promise<void> {
    const since = (this.unsaved.get(id) ?? 0) + (now ? 0 : 1);
    if (!now && since < SAVE_EVERY) {
      this.unsaved.set(id, since);
      return;
    }
    this.unsaved.set(id, 0);
    await this.ctx.storage.put({ [`used:${id}`]: allowance.used, room: this.room });
  }

  async webSocketClose(ws: WebSocket): Promise<void> {
    await this.gone(ws);
  }

  async webSocketError(ws: WebSocket): Promise<void> {
    await this.gone(ws);
  }

  private async gone(ws: WebSocket): Promise<void> {
    const id = (ws.deserializeAttachment() as Kept | null)?.id;
    if (!id || this.devices.get(id) !== ws) return;
    this.devices.delete(id);
    const allowance = this.allowances.get(id);
    if (allowance && this.unsaved.get(id)) await this.count(id, allowance, true);
  }
}
