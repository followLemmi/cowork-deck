import { describe, expect, it } from "vitest";
import { Allowance, countIn, fresh, LIMITS, limitsFrom } from "../relay/src/limits";

const DAY = 86_400_000;
const HOUR = 3_600_000;

describe("the relay's day", () => {
  it("carries a long working day of two machines", () => {
    const room = fresh(0);
    const machines = [new Allowance(LIMITS, fresh(0), 0), new Allowance(LIMITS, fresh(0), 0)];
    // Twice what a busy hour was measured to be, for sixteen hours.
    const each = 25_000;
    for (let hour = 0; hour < 16; hour++) {
      for (let n = 0; n < each; n++) {
        const now = hour * HOUR + n * (HOUR / each);
        for (const machine of machines) if (!machine.take(1200, now, room)) throw new Error(`dropped in hour ${hour}`);
      }
    }
    expect(room.messages).toBe(2 * 16 * each);
  });

  it("stops before Cloudflare would, and begins anew at midnight", () => {
    const room = fresh(0);
    room.messages = LIMITS.roomMessagesPerDay;
    const machine = new Allowance(LIMITS, fresh(0), 0);
    expect(machine.take(100, 1, room)).toBe(false);
    expect(machine.take(100, DAY + 1, room)).toBe(true);
    expect(LIMITS.roomMessagesPerDay).toBeLessThanOrEqual(100_000 * 20 / 2);
  });

  it("counts pings toward the relay's day", () => {
    const room = fresh(0);
    countIn(room, 1);
    expect(room.messages).toBe(1);
  });

  it("takes a limit from the worker's variables", () => {
    expect(limitsFrom({ LIMIT_MESSAGES_PER_DAY: "7" }).messagesPerDay).toBe(7);
    expect(limitsFrom({ LIMIT_MESSAGES_PER_DAY: "none" }).messagesPerDay).toBe(LIMITS.messagesPerDay);
  });
});
