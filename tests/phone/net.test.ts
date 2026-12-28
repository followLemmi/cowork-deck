import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { Heard } from "../../src/next/host";
import { Net, type Line, type Link } from "../../phone/net";

/** A relay with machines behind it. What was `dead` neither answers nor says so. */
function relay() {
  const world = { links: 0, closed: 0, dead: new Set<string>(), off: new Set<string>(), deadLinks: new Set<number>() };
  const begin = async (): Promise<Link> => {
    const n = ++world.links;
    return {
      pair: async (host) => host,
      close: async () => void world.closed++,
      attach: async (host): Promise<Line> => {
        if (world.off.has(host) || world.deadLinks.has(n)) return new Promise(() => {});
        return {
          core: () => JSON.stringify({ version: "9.9.9" }),
          call: async (method) => (world.dead.has(host) || world.deadLinks.has(n) ? new Promise(() => {}) : JSON.stringify(method === "bad" ? { error: { code: "no", message: "No." } } : { ok: host })),
          close: () => {},
        };
      },
    };
  };
  return { world, net: new Net(begin, "1.0.0") };
}
const at = (id: string) => ({ id, name: id, relay: "https://relay.example", token: "", pairedMs: 0 });
const kinds = (heard: Heard[]) => heard.map((h) => h.kind);

beforeEach(() => { vi.useFakeTimers(); });
afterEach(() => { vi.useRealTimers(); });

it("reaches two machines over one connection to the relay, and throws what a daemon refused", async () => {
  const { net, world } = relay();
  const [a, b] = [net.to(at("a")), net.to(at("b"))];
  expect(await a.attach(() => {})).toEqual({ version: "9.9.9", outdated: false });
  await b.attach(() => {});
  expect(world.links).toBe(1);
  expect(await a.call("list")).toBe("a");
  await expect(b.call("bad")).rejects.toEqual({ code: "no", message: "No." });
});

it("tries a relay that was silent once more by a new way", async () => {
  const { net, world } = relay();
  world.deadLinks.add(1);
  const done = net.to(at("a")).attach(() => {});
  await vi.advanceTimersByTimeAsync(7000);
  await expect(done).resolves.toMatchObject({ version: "9.9.9" });
  expect([world.links, world.closed]).toEqual([2, 1]);
});

it("says that a machine is out of reach, and leaves the other its connection", async () => {
  const { net, world } = relay();
  world.off.add("b");
  const heard: Heard[] = [];
  await net.to(at("a")).attach((h) => heard.push(h));
  const failed = net.to(at("b")).attach(() => {}).catch((why) => why);
  await vi.advanceTimersByTimeAsync(20_000);
  expect(await failed).toMatchObject({ kind: "unreachable" });
  expect(world.links).toBe(1);
  expect(kinds(heard)).toEqual(["route"]);
});

it("after a sleep keeps a line that answers and makes one that does not anew", async () => {
  const { net, world } = relay();
  const [one, two]: Heard[][] = [[], []];
  await net.to(at("a")).attach((h) => one.push(h));
  await net.to(at("b")).attach((h) => two.push(h));
  world.dead.add("b");
  const woke = net.wake();
  await vi.advanceTimersByTimeAsync(1500);
  await woke;
  expect(kinds(one)).toEqual(["route"]);
  expect(kinds(two)).toEqual(["route", "closed"]);
  expect(world.links).toBe(1);
  // None answers: it is the phone's own way that died.
  world.dead.add("a");
  void net.wake();
  await vi.advanceTimersByTimeAsync(1500);
  expect(kinds(one)).toEqual(["route", "closed"]);
  expect(world.closed).toBe(1);
});
