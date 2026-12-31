// @vitest-environment jsdom
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { Deck } from "../../src/next/deck";
import { Hearth } from "../../src/next/hearth";

beforeEach(() => { localStorage.clear(); vi.useFakeTimers(); });
afterEach(() => { vi.useRealTimers(); });

/** A machine that has a tracker or not, and answers when it is told to. */
function machine(jira: number, favourites = 0) {
  const told = new Set<() => void>();
  let state = { known: null as object | null, link: { at: "connecting" } };
  const set = (known: object | null, at: string) => { state = { known, link: { at } }; for (const tell of told) tell(); };
  const deck = {
    read: () => state, watch: (tell: () => void) => { told.add(tell); return () => told.delete(tell); },
    jiraAccounts: async () => Array(jira).fill({}), host: { call: async () => [{ items: Array(favourites).fill({}) }] },
  } as unknown as Deck;
  return { deck, on: () => set({}, "open"), off: () => set(null, "failed") };
}
type M = ReturnType<typeof machine>;
function phone(first: M, second: M) {
  const at: (string | null)[] = [];
  const hearth = new Hearth((m) => m ?? "work", (m) => at.push(m));
  const stop = hearth.follow(new Map([[null, first.deck], ["home", second.deck]]));
  return { at, hearth, stop };
}
const settle = () => vi.advanceTimersByTimeAsync(0);

it("shows the machine with the person's things, though another was paired and answered first", async () => {
  const [work, home] = [machine(0), machine(1)];
  const { at, stop } = phone(work, home);
  work.on();
  await settle();
  expect(at).toEqual([]);
  home.on();
  await settle();
  expect(at).toEqual(["home"]);
  stop();
  // From then on it is that one, without asking.
  const again = phone(work, home);
  expect(again.at).toEqual(["home"]);
});

it("goes by favourites too", async () => {
  const [work, home] = [machine(0), machine(0, 2)];
  const { at } = phone(work, home);
  work.on(); home.on();
  await settle();
  expect(at).toEqual(["home"]);
});

it("has another stand in while the usual one is off, and goes back to it", async () => {
  localStorage.setItem("cowork.hearth", "home");
  const [work, home] = [machine(1), machine(1)];
  const { at } = phone(work, home);
  work.on();
  await vi.advanceTimersByTimeAsync(3000);
  expect(at).toEqual([]);
  home.on();
  await settle();
  expect(at).toEqual(["home"]);
  home.off();
  await settle();
  expect(at).toEqual(["home", null]);
  expect(localStorage.getItem("cowork.hearth")).toBe("home");
  home.on();
  expect(at).toEqual(["home", null, "home"]);
});

it("keeps to what the person chose", async () => {
  const [work, home] = [machine(0), machine(1)];
  const { at, hearth, stop } = phone(work, home);
  work.on(); home.on();
  await settle();
  hearth.choose(null, true);
  home.off(); home.on();
  await settle();
  expect(at).toEqual(["home", null]);
  stop();
  const again = phone(work, home);
  await settle();
  expect(again.at).toEqual([]);
});

it("looks anew when the one it was is forgotten", async () => {
  localStorage.setItem("cowork.hearth", "sold");
  const [work, home] = [machine(0), machine(1)];
  const { at } = phone(work, home);
  work.on(); home.on();
  await vi.advanceTimersByTimeAsync(3000);
  expect(at).toEqual(["home"]);
});
