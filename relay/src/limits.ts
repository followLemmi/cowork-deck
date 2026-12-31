// What one device may send through the relay, and what all of them may together.
//
// The relay runs on Cloudflare's free plan, where Durable Objects take 100,000
// requests a day. Past that they stop answering until the next UTC day, for every
// device. Billing counts 20 WebSocket messages that arrive as one request, and the
// free day seems to as well: on 30 December 2026 the relay took 135,000 messages and
// was still served six hours after the 100,000th. Cloudflare does not promise it, so
// the defaults keep to half of the 2,000,000 messages that would make.
//
// The first defaults took a message for a request. A working day with one remote
// machine is some 25,000 messages an hour, so they ended it in the afternoon: both
// machines stayed connected to the relay and nothing passed between them.
//
// So a day is counted in messages as well as bytes, and the relay starts dropping
// before Cloudflare would: a dropped datagram is a QUIC loss the devices recover
// from, or a connection that gives up and tries the direct path, never a relay
// that is gone.
//
// Dropping is the only refusal: like UDP, a device learns nothing it could act on
// sooner by being told.

export interface Limits {
  /** Sustained bytes per second, per device. */
  bytesPerSecond: number;
  /** How far above that a device may go for a moment. */
  burstBytes: number;
  /** Bytes per UTC day, per device. */
  bytesPerDay: number;
  /** Messages per UTC day, per device. */
  messagesPerDay: number;
  /** Messages per UTC day, all devices together. */
  roomMessagesPerDay: number;
  /** Devices connected at once. */
  devices: number;
}

const MiB = 1024 * 1024;

export const LIMITS: Limits = {
  // 32 Mbit/s: a remote browser at full speed, with room for a file.
  bytesPerSecond: 4 * MiB,
  burstBytes: 8 * MiB,
  bytesPerDay: 2048 * MiB,
  // One device may take half of what all of them may.
  messagesPerDay: 500_000,
  roomMessagesPerDay: 1_000_000,
  devices: 16,
};

/** The UTC day of `ms`, as a number that changes at midnight. */
export const dayOf = (ms: number): number => Math.floor(ms / 86_400_000);

/** What has been used on one day. */
export interface Used {
  day: number;
  bytes: number;
  messages: number;
}

export const fresh = (day: number): Used => ({ day, bytes: 0, messages: 0 });

/**
 * One more message for `room` at `now`. A ping counts too: iroh sends one every
 * 15 s on each connection, some 5,800 a day for a machine that does nothing, and
 * Cloudflare counts them all. They are never dropped, since a relay that does not
 * answer them is one iroh leaves.
 */
export function countIn(room: Used, now: number): void {
  const day = dayOf(now);
  if (room.day !== day) Object.assign(room, fresh(day));
  room.messages += 1;
}

/** One device's allowance: a bucket for the rate, and the day's count. */
export class Allowance {
  private tokens: number;
  private at: number;

  constructor(
    private readonly limits: Limits,
    public used: Used,
    now: number,
  ) {
    this.tokens = limits.burstBytes;
    this.at = now;
  }

  /**
   * Whether a message of `bytes` may pass at `now`, counted against this device
   * and `room`. A message that is dropped still counts as a message, since
   * Cloudflare counts it, but not as bytes.
   */
  take(bytes: number, now: number, room: Used): boolean {
    const day = dayOf(now);
    if (this.used.day !== day) this.used = fresh(day);
    countIn(room, now);
    this.used.messages += 1;
    this.tokens = Math.min(this.limits.burstBytes, this.tokens + ((now - this.at) / 1000) * this.limits.bytesPerSecond);
    this.at = now;
    const over =
      this.used.messages > this.limits.messagesPerDay ||
      room.messages > this.limits.roomMessagesPerDay ||
      this.used.bytes + bytes > this.limits.bytesPerDay ||
      this.tokens < bytes;
    if (over) return false;
    this.tokens -= bytes;
    this.used.bytes += bytes;
    return true;
  }
}

/** Limits from the worker's variables, each falling back to its default. */
export function limitsFrom(env: Record<string, unknown>): Limits {
  const out = { ...LIMITS };
  for (const key of Object.keys(LIMITS) as (keyof Limits)[]) {
    const raw = env[`LIMIT_${key.replace(/[A-Z]/g, (c) => `_${c}`).toUpperCase()}`];
    const n = typeof raw === "string" || typeof raw === "number" ? Number(raw) : NaN;
    if (Number.isFinite(n) && n > 0) out[key] = n;
  }
  return out;
}
