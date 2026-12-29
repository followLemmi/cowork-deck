// @vitest-environment jsdom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { App } from "../../src/next/App";
import { Deck } from "../../src/next/deck";
import { fakeHost } from "../../src/next/fake-host";

let root: Root;
let page: HTMLElement;

beforeEach(() => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  vi.useFakeTimers();
  localStorage.clear();
  page = document.body.appendChild(document.createElement("div"));
  root = createRoot(page);
});
afterEach(() => {
  act(() => root.unmount());
  page.remove();
  vi.useRealTimers();
});

const wait = (ms: number) => act(() => vi.advanceTimersByTimeAsync(ms));
const button = (text: string) => {
  const found = [...page.querySelectorAll("button")].find((b) => b.textContent?.includes(text) || b.ariaLabel === text);
  if (!found) throw new Error(`no button ${text}`);
  return found;
};
const click = async (text: string) => {
  act(() => button(text).click());
  await wait(100);
};
const type = (into: HTMLInputElement | HTMLTextAreaElement, text: string) => act(() => {
  const proto = into instanceof HTMLInputElement ? HTMLInputElement.prototype : HTMLTextAreaElement.prototype;
  Object.getOwnPropertyDescriptor(proto, "value")!.set!.call(into, text);
  into.dispatchEvent(new Event("input", { bubbles: true }));
});
const rows = () => [...page.querySelectorAll("aside .row")].map((r) => r.textContent);

it("shows what the machine runs for the agents, and who waits for it", async () => {
  const deck = new Deck(fakeHost(new URLSearchParams()));
  act(() => root.render(<App deck={deck} />));
  await act(async () => {
    void deck.connect();
    await vi.advanceTimersByTimeAsync(400);
  });
  await click("Resources");
  const lines = [...page.querySelectorAll('[aria-label="Tests and builds"] .line')].map((l) => [l.querySelector(".name")?.textContent, l.querySelector(".place")?.textContent]);
  expect(lines).toEqual([["npm test", "Index notes by their headings"], ["npx vitest run tests/import", "Keep the order of imported notes"]]);
  await click("npm test");
  expect(page.querySelector("main h2")?.textContent).toBe("Index notes by their headings");
});

it("says how many agents are at work on the machine, and changes what they may take of it", async () => {
  const deck = new Deck(fakeHost(new URLSearchParams()));
  act(() => root.render(<App deck={deck} />));
  await act(async () => {
    void deck.connect();
    await vi.advanceTimersByTimeAsync(400);
  });
  await click("Resources");
  const section = () => page.querySelector('[aria-label="How much agents may take"]')!;
  expect(section().querySelector("h3")?.textContent).toBe("How much agents may takeTasks 3 of 3 · Chats 1 of 4 · 1 waiting for room");
  expect(section().textContent).toContain("at most 75% of memory");
  await click("Change the limits");
  // How many tasks is the machine's to say, until the person does.
  expect(section().textContent).not.toContain("Tasks at work at once");
  await act(async () => section().querySelector<HTMLInputElement>('input[type="checkbox"]')!.click());
  const tasks = section().querySelector<HTMLInputElement>('input[type="number"]')!;
  type(tasks, "5");
  await click("Save");
  expect(section().querySelector("form")).toBeNull();
  expect(section().querySelector("h3")?.textContent).toContain("Tasks 3 of 5");
});
