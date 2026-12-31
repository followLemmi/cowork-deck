import { describe, expect, it } from "vitest";
import { Allowance, LIMITS, countIn, dayOf, fresh, limitsFrom, type Limits } from "../../relay/src/limits";

const small: Limits = {
  bytesPerSecond: 1000,
  burstBytes: 2000,
  bytesPerDay: 10_000,
  messagesPerDay: 50,
  roomMessagesPerDay: 80,
  devices: 2,
};

const day = 20_000 * 86_400_000;

describe("a device's allowance", () => {
  it("lets a burst through, then only the rate", () => {
    const room = fresh(dayOf(day));
    const a = new Allowance(small, fresh(dayOf(day)), day);
    expect(a.take(1500, day, room)).toBe(true);
    expect(a.take(1000, day, room)).toBe(false);
    // Half a second later, 500 more have come in.
    expect(a.take(1000, day + 500, room)).toBe(true);
    expect(a.take(100, day + 500, room)).toBe(false);
  });

  it("stops at the day's bytes and starts again the next day", () => {
    const room = fresh(dayOf(day));
    const a = new Allowance(small, { day: dayOf(day), bytes: 9_500, messages: 0 }, day);
    expect(a.take(1000, day, room)).toBe(false);
    expect(a.take(500, day, room)).toBe(true);
    expect(a.take(1, day + 60_000, room)).toBe(false);
    const tomorrow = day + 86_400_000;
    expect(a.take(1000, tomorrow, room)).toBe(true);
    expect(a.used).toEqual({ day: dayOf(tomorrow), bytes: 1000, messages: 1 });
  });

  it("counts a dropped message as a message, since Cloudflare does", () => {
    const room = fresh(dayOf(day));
    const a = new Allowance(small, fresh(dayOf(day)), day);
    for (let i = 0; i < 60; i++) a.take(10_000, day, room);
    expect(a.used.messages).toBe(60);
    expect(a.used.bytes).toBe(0);
    expect(a.take(1, day + 10_000, room)).toBe(false);
  });

  it("is stopped by the room's day too, so no device can spend the others'", () => {
    const room = { day: dayOf(day), bytes: 0, messages: 79 };
    const a = new Allowance(small, fresh(dayOf(day)), day);
    expect(a.take(10, day, room)).toBe(true);
    expect(a.take(10, day + 1000, room)).toBe(false);
    expect(room.messages).toBe(81);
  });
});

describe("the room's day", () => {
  it("counts pings, which leave less for the devices' messages", () => {
    const room = fresh(dayOf(day));
    for (let i = 0; i < 79; i++) countIn(room, day);
    const a = new Allowance(small, fresh(dayOf(day)), day);
    expect(a.take(10, day, room)).toBe(true);
    expect(a.take(10, day + 1000, room)).toBe(false);
  });

  it("starts again at midnight UTC", () => {
    const room = { day: dayOf(day), bytes: 0, messages: 500 };
    countIn(room, day + 86_400_000);
    expect(room).toEqual({ day: dayOf(day) + 1, bytes: 0, messages: 1 });
  });
});

describe("limits set on the worker", () => {
  it("override the defaults one by one, and nonsense is ignored", () => {
    const limits = limitsFrom({ LIMIT_BYTES_PER_SECOND: "100", LIMIT_DEVICES: 3, LIMIT_BYTES_PER_DAY: "lots", LIMIT_MESSAGES_PER_DAY: "-1" });
    expect(limits).toEqual({ ...LIMITS, bytesPerSecond: 100, devices: 3 });
  });

  it("keep to half of Cloudflare's free day, 100,000 requests of 20 messages", () => {
    expect(LIMITS.roomMessagesPerDay).toBeLessThanOrEqual((100_000 * 20) / 2);
    expect(LIMITS.messagesPerDay).toBeLessThanOrEqual(LIMITS.roomMessagesPerDay);
  });

  it("carry a long working day of two machines", () => {
    const room = fresh(dayOf(day));
    const machines = [day, day].map((at) => new Allowance(LIMITS, fresh(dayOf(at)), at));
    // Twice what a busy hour was measured to be, for sixteen hours.
    const each = 25_000;
    let dropped = 0;
    for (let n = 0; n < 16 * each; n++) {
      const now = day + n * (3_600_000 / each);
      for (const machine of machines) if (!machine.take(1200, now, room)) dropped++;
    }
    expect(dropped).toBe(0);
    expect(room.messages).toBe(2 * 16 * each);
  });
});
