import { expect, it, vi } from "vitest";
import { PhoneEar, RATE, Slower, type Microphone } from "../../phone/ear";
import type { Host } from "../../src/next/host";

const tone = (hz: number, rate: number, seconds: number) => Float32Array.from({ length: rate * seconds }, (_, i) => 0.5 * Math.sin((2 * Math.PI * hz * i) / rate));
/** How strong `hz` is in it, from 0 to 1. */
function strength(samples: Int16Array, hz: number): number {
  let re = 0, im = 0;
  samples.forEach((s, i) => { re += s * Math.cos((2 * Math.PI * hz * i) / RATE); im += s * Math.sin((2 * Math.PI * hz * i) / RATE); });
  return (2 * Math.hypot(re, im)) / samples.length / 32767;
}

it("brings a microphone's rate down, keeps a voice and leaves out what would come back as noise", () => {
  for (const rate of [48_000, 44_100]) {
    const run = (hz: number) => {
      const slower = new Slower(rate);
      const sound = tone(hz, rate, 1);
      const out: number[] = [];
      for (let at = 0; at < sound.length; at += 4096) out.push(...slower.take(sound.subarray(at, at + 4096)));
      return Int16Array.from(out);
    };
    const voice = run(1000);
    expect(Math.abs(voice.length - RATE)).toBeLessThan(40);
    expect(strength(voice, 1000)).toBeCloseTo(0.5, 1);
    // 11 kHz would be heard as 5.
    expect(strength(run(11_000), 5000)).toBeLessThan(0.005);
  }
});

/** A machine that hears, over a connection that is lost now and then. */
function machine(lose: (call: number) => "before" | "after" | null = () => null) {
  let calls = 0;
  const got: number[] = [];
  const said: [string, unknown][] = [];
  const does: Record<string, (p: Record<string, unknown>) => unknown> = {
    read_hearing: () => ({ unable: null, model: { state: "present", have: 1, total: 1 }, fetching: null, problem: null, recording: null }),
    begin_sound: () => "r1",
    add_sound: ({ n, data }) => { if (n === got.length) got.push(atob(String(data)).length / 2); return null; },
    end_sound: ({ pieces, words }) => { if (pieces !== got.length) throw { code: "failed", message: "part" }; return `heard ${got.length}, ${String(words)}`; },
    drop_sound: () => null,
  };
  const host = { async call(method: string, p: Record<string, unknown> = {}) {
    said.push([method, p]);
    const lost = /add_|end_/.test(method) ? lose(calls++) : null;
    if (lost === "before") throw { code: "closed", message: "There is no connection." };
    const answer = does[method](p);
    if (lost === "after") throw { code: "closed", message: "There is no connection." };
    return answer;
  } } as unknown as Host;
  return { host, got, said };
}
function mic() {
  let give: (s: Float32Array, rate: number) => void = () => {};
  let broke = () => {};
  const it = { closed: false, open: async (take, over) => { give = take; broke = over; }, close: () => { it.closed = true; } } as Microphone & { closed: boolean };
  return { it, say: (s: Float32Array) => give(s, 48_000), ring: () => broke() };
}

it("sends what is said as it is said, and each piece until it has arrived", async () => {
  vi.useFakeTimers();
  try {
    const { host, got } = machine((n) => (n === 1 ? "before" : n === 3 ? "after" : n === 6 ? "after" : null));
    const m = mic();
    const ear = new PhoneEar(host, m.it);
    expect((await ear.read()).model!.state).toBe("present");
    expect(m.it.closed).toBe(false);
    await ear.start();
    for (let i = 0; i < 8; i++) m.say(tone(300, 48_000, 0.5));
    await vi.advanceTimersByTimeAsync(3000);
    expect(got.length).toBe(3);
    const now = (await ear.read()).recording!;
    expect([now.seconds, now.ended, now.level > 0.8]).toEqual([4, false, true]);
    const words = ear.end(["dev"]);
    await vi.advanceTimersByTimeAsync(5000);
    expect(await words).toBe("heard 4, dev");
    expect(got.reduce((a, b) => a + b)).toBeGreaterThan(3.4 * RATE);
    expect(m.it.closed).toBe(true);
  } finally { vi.useRealTimers(); }
});

it("is over when the phone takes the microphone, and is thrown away when asked", async () => {
  const { host, said } = machine();
  const m = mic();
  const ear = new PhoneEar(host, m.it);
  await ear.start();
  m.ring();
  expect((await ear.read()).recording!.ended).toBe(true);
  ear.drop();
  expect(m.it.closed).toBe(true);
  expect(said.map(([method]) => method)).toEqual(["begin_sound", "drop_sound"]);
});
