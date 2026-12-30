// @vitest-environment jsdom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { App } from "../../src/next/App";
import { Deck } from "../../src/next/deck";
import { fakeHost } from "../../src/next/fake-host";
import { factsIn, lessonsIn } from "../../src/next/memory";

let root: Root;
let page: HTMLElement;
let called: [string, Record<string, unknown> | undefined][];

const wait = (ms: number) => act(() => vi.advanceTimersByTimeAsync(ms));
async function open(flags = "") {
  root = createRoot(page);
  const host = fakeHost(new URLSearchParams(flags));
  const call = host.call.bind(host);
  host.call = ((method: string, params?: Record<string, unknown>) => { called.push([method, params]); return call(method, params); }) as typeof host.call;
  const deck = new Deck(host);
  act(() => root.render(<App deck={deck} />));
  await act(async () => { void deck.connect(); await vi.advanceTimersByTimeAsync(400); });
  await click("Memory");
}
beforeEach(() => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  vi.useFakeTimers();
  localStorage.clear();
  called = [];
  page = document.body.appendChild(document.createElement("div"));
});
afterEach(() => {
  act(() => root.unmount());
  page.remove();
  vi.useRealTimers();
});

const click = async (text: string) => {
  const all = [...page.querySelectorAll("button")];
  const found = all.find((b) => b.textContent === text || b.ariaLabel === text) ?? all.find((b) => b.textContent?.includes(text));
  if (!found) throw new Error(`no button ${text}`);
  act(() => found.click());
  await wait(50);
};
const type = async (label: string, text: string) => {
  const field = page.querySelector<HTMLInputElement | HTMLTextAreaElement>(`[aria-label="${label}"]`)
    ?? [...page.querySelectorAll("label")].find((l) => l.querySelector(".name")?.textContent === label)?.querySelector<HTMLInputElement>("input, textarea");
  if (!field) throw new Error(`no field ${label}`);
  const proto = field instanceof HTMLTextAreaElement ? HTMLTextAreaElement.prototype : HTMLInputElement.prototype;
  act(() => {
    Object.getOwnPropertyDescriptor(proto, "value")!.set!.call(field, text);
    field.dispatchEvent(new Event("input", { bubbles: true }));
  });
  await wait(20);
};
const main = () => page.querySelector("main")!.textContent!;
const groups = () => [...page.querySelectorAll(".memory .group")].map((g) => g.ariaLabel);
const last = (method: string) => [...called].reverse().find(([m]) => m === method)?.[1];

it("shows the notes by project, the last written in first, and the lessons after them", async () => {
  await open();
  expect(groups()).toEqual(["Not written yet", "billing-api", "relay", "Lessons, for every project"]);
  expect(page.querySelectorAll('[aria-label="relay"].group li')).toHaveLength(7);
  await click("Show all 8");
  expect(page.querySelectorAll('[aria-label="relay"].group li')).toHaveLength(8);
});

it("sifts titles at once and asks the model only when told to", async () => {
  await open();
  await type("Search the memory", "queue");
  expect(groups()).toEqual(["Not written yet", "relay"]);
  expect(called.some(([m]) => m === "memory_search")).toBe(false);
  await click("Search inside");
  await wait(1500);
  expect(last("memory_search")).toMatchObject({ query: "queue" });
  expect(page.querySelector('[aria-label="Found inside"]')!.querySelectorAll("li").length).toBeGreaterThan(1);
  await type("Search the memory", "");
  expect(page.querySelector('[aria-label="Found inside"]')).toBeNull();
});

it("says what the search model takes, and fetches it only when told to", async () => {
  await open("memory=none");
  expect(main()).toContain("479 MB");
  expect(called.some(([m]) => m === "memory_download_model")).toBe(false);
  await click("Download it");
  await wait(1000);
  expect(main()).toMatch(/Downloading, \d+ MB of 479 MB/);
  await wait(6000);
  expect(main()).not.toContain("479 MB");
  expect(page.querySelector('[type="submit"]')?.textContent).toBe("Search inside");
});

it("edits a note, keeps its front matter, and refuses one without its summary", async () => {
  await open();
  await click("Settling a refund once");
  expect(main()).not.toContain("workspace: billing-api");
  await click("Edit");
  await type("The note", "# x\n\nnothing");
  await click("Save");
  expect(page.querySelector('[role="alert"]')?.textContent).toContain("TL;DR");
  expect(called.some(([m]) => m === "memory_save_note")).toBe(false);
  await type("The note", "# x\n\n## TL;DR\nSettled once.");
  await click("Save");
  expect(last("memory_save_note")!.markdown).toMatch(/^---\ndate: [\s\S]*\n---\n\n# x\n\n## TL;DR\nSettled once\.\n$/);
  expect(main()).toContain("Settled once.");
});

it("replaces a fact and keeps what it was", async () => {
  await open();
  await click("What is known");
  await click("Replace: The socket is thought dead after 20 s");
  await type("What is true now", "The socket is thought dead after 10 s");
  await click("Replace");
  await wait(100);
  expect(last("memory_supersede_fact")).toEqual({ workspaceId: "relay", old: "The socket is thought dead after 20 s", replacement: "The socket is thought dead after 10 s" });
  expect(page.querySelector('[aria-label="No longer true"]')!.textContent).toContain("after 20 s");
  expect(page.querySelector(".memory-facts")!.textContent).toContain("after 10 s");
});

it("writes a note by hand and shows it", async () => {
  await open("empty");
  expect(main()).toContain("Nothing is written down yet");
  act(() => root.unmount());
  await open();
  await click("Write it down");
  await type("Title", "A choice");
  await type("In short", "We chose the second.");
  await click("Save");
  await wait(100);
  expect(page.querySelector("h2.title")?.textContent).toBe("A choice");
  expect(main()).toContain("We chose the second.");
});

it("leaves nothing out of a file that somebody else wrote in", () => {
  const { facts, rest } = factsIn("# Facts\n- 2026-01-02 [active] a — b\n- 2026-01-01 [superseded 2026-01-02] a — c\nBy hand");
  expect(facts).toEqual([{ date: "2026-01-02", text: "a — b", until: null }, { date: "2026-01-01", text: "a — c", until: "2026-01-02" }]);
  expect(rest).toBe("By hand");
  expect(lessonsIn("# 2026-01 — x\n\n- 2026-01-02 | p | low | c | w | a\n- odd | line").rest).toBe("- odd | line");
});
