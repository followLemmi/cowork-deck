import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { Chat } from "../../src/next/chat";
import type { Host } from "../../src/next/host";

type Answer = { resolve(update: object): void; reject(why: unknown): void; since: number };

let asked: Answer[];
let chat: Chat;
const told = vi.fn();

beforeEach(() => {
  vi.useFakeTimers();
  told.mockClear();
  asked = [];
  const call = (_: string, params: { since: number }) =>
    new Promise((resolve, reject) => asked.push({ resolve: resolve as Answer["resolve"], reject, since: params.since }));
  chat = new Chat({ call } as unknown as Host, "c1");
});
afterEach(() => { vi.useRealTimers(); });

const settle = () => vi.advanceTimersByTimeAsync(0);
const text = (id: number, t: string) => ({ id, kind: "text", text: t });
const update = (rev: number, items: object[], more = false) => ({ title: "A", rev, more, items });
const texts = () => chat.read().items.map((i) => (i as { text: string }).text);

it("asks for what is new, and puts each item in its place", async () => {
  chat.watch(told);
  expect(asked[0].since).toBe(0);
  asked[0].resolve(update(3, [text(0, "a"), text(1, "b")]));
  await settle();
  expect(asked[1].since).toBe(3);
  const [first] = chat.read().items;
  asked[1].resolve(update(5, [text(1, "bb"), text(2, "c")]));
  await settle();
  expect(texts()).toEqual(["a", "bb", "c"]);
  expect(chat.read().items[0]).toBe(first);
});

it("tells of a long one when all of it is there", async () => {
  chat.watch(told);
  asked[0].resolve(update(2, [text(1, "b")], true));
  await settle();
  expect(told).not.toHaveBeenCalled();
  asked[1].resolve(update(4, [text(0, "a")]));
  await settle();
  expect(told).toHaveBeenCalledTimes(1);
  expect(texts()).toEqual(["a", "b"]);
});

it("stops asking when nobody looks, and goes on from there later", async () => {
  const leave = chat.watch(told);
  leave();
  asked[0].resolve(update(3, [text(0, "a")]));
  await settle();
  expect(asked).toHaveLength(1);
  chat.watch(told);
  expect(asked[1].since).toBe(3);
});

it("asks once, however many look", () => {
  chat.watch(told);
  chat.watch(() => {});
  expect(asked).toHaveLength(1);
});

it("begins anew on a new connection, and does not listen to the old one", async () => {
  chat.watch(told);
  asked[0].resolve(update(9, [text(0, "a"), text(1, "b")]));
  await settle();
  chat.restart();
  expect(asked[2].since).toBe(0);
  asked[1].resolve(update(10, [text(1, "late")]));
  asked[2].resolve(update(2, [text(0, "new")]));
  await settle();
  expect(texts()).toEqual(["new"]);
});

it("says why it cannot be read, and tries again", async () => {
  chat.watch(told);
  asked[0].reject({ code: "failed", message: "the disk is full" });
  await settle();
  expect(chat.read().problem).toBe("the disk is full");
  await vi.advanceTimersByTimeAsync(2000);
  asked[1].resolve(update(1, []));
  await settle();
  expect(chat.read().problem).toBeNull();
});

it("ends with the conversation, and leaves a lost connection to whoever makes it", async () => {
  chat.watch(told);
  asked[0].reject({ code: "closed", message: "closed" });
  await vi.advanceTimersByTimeAsync(5000);
  expect(asked).toHaveLength(1);
  expect(chat.read().problem).toBeNull();
  chat.restart();
  asked[1].reject({ code: "no-session", message: "no-session" });
  await vi.advanceTimersByTimeAsync(5000);
  expect(chat.read().gone).toBe(true);
  expect(asked).toHaveLength(2);
});
