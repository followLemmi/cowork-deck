// What one device may send through the relay, and what all of them may together.
//
// The relay runs on Cloudflare's free plan, where Durable Objects take 100,000
// requests a day. Past that they stop answering until the next UTC day, for every
// device. Billing counts 20 WebSocket messages that arrive as one request; whether
// the free day does too, Cloudflare does not say, so the defaults assume it does
// not and keep the whole day under 100,000 messages. On the paid plan, or once the
// free day is known to count 20:1, raise them with the worker's variables.
//
// So a day is counted in messages as well as bytes, and the relay starts dropping
// before Cloudflare would: a dropped datagram is a QUIC loss the devices recover
// from, or a connection that gives up and tries the direct path, never a relay
// that is gone. Measured, a message averages about 3.6 KB under a bulk transfer,
// so 90,000 are some 300 MB: plenty for conversations and commands, which is what
// the relay is for; a large file wants the direct path.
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
  bytesPerDay: 512 * MiB,
  // 100,000 requests are the whole free day; one device may take under half.
  messagesPerDay: 40_000,
  roomMessagesPerDay: 90_000,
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
