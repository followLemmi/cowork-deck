// @vitest-environment jsdom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { App } from "../../src/next/App";
import { Deck } from "../../src/next/deck";
import { fakeHost } from "../../src/next/fake-host";
import { ago, plainRepo } from "../../src/next/sync";

let root: Root;
let page: HTMLElement;
let called: [string, Record<string, unknown> | undefined][];
let old: boolean;

const wait = (ms: number) => act(() => vi.advanceTimersByTimeAsync(ms));
async function open(flags = "") {
  root = createRoot(page);
  const host = fakeHost(new URLSearchParams(flags));
  const call = host.call.bind(host);
  host.call = (async (method: string, params?: Record<string, unknown>) => {
    called.push([method, params]);
    if (old && method === "read_vault") throw { code: "unknown-method", message: "there is no method `read_vault`" };
    return call(method, params);
  }) as typeof host.call;
  const deck = new Deck(host);
  act(() => root.render(<App deck={deck} />));
  await act(async () => { void deck.connect(); await vi.advanceTimersByTimeAsync(600); });
}
beforeEach(() => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  vi.useFakeTimers();
  localStorage.clear();
  called = [];
  old = false;
  page = document.body.appendChild(document.createElement("div"));
});
afterEach(() => {
  act(() => root.unmount());
  page.remove();
  vi.useRealTimers();
});
const buttons = (text: string, within: Element = page) => [...within.querySelectorAll("button")].filter((b) => b.textContent === text || b.ariaLabel === text);
const click = async (text: string, within: Element = page) => {
  const [found] = buttons(text, within);
  if (!found) throw new Error(`no button ${text}`);
  act(() => found.click());
  await wait(50);
};
const group = (name: string) => page.querySelector(`.sync [aria-label="${name}"]`)!;
const last = (method: string) => called.filter(([m]) => m === method).pop()?.[1];
const row = (text: string) => [...page.querySelectorAll(".sync .settings-row")].find((r) => r.textContent!.includes(text))!;
const toSync = async () => {
  await click("Settings");
  await click("Look at it", page.querySelector('.settings [aria-label="Copies on other computers"]')!);
};

it("is turned on, shows the recovery key once, and lets another computer in", async () => {
  await open();
  await toSync();
  await click("Turn on");
  expect(last("make_vault")).toEqual({ every: false });
  expect(group("Recovery key").textContent).toContain("KQ4R-");
  await click("I have kept it");
  expect(page.textContent).not.toContain("KQ4R-");
  await click("Add a computer");
  expect(group("Computers").textContent).toContain("M7TD-");
  const box = row("handbook").querySelector("input")!;
  expect(box.checked).toBe(false);
  act(() => box.click());
  await wait(50);
  expect(last("share_project")).toEqual({ workspaceId: called.find(([m]) => m === "share_project")![1]!.workspaceId, travels: true });
  expect(row("handbook").querySelector("input")!.checked).toBe(true);
  expect(row("Only these").textContent).toContain("Plans");
  await click("All, and new ones");
  expect(last("share_project")).toEqual({ workspaceId: null, travels: true });
  expect(row("Also plans")).toBeTruthy();
});

it("is joined with a code from another one, and says when the code is no good", async () => {
  await open();
  await toSync();
  const type = (text: string) => act(() => {
    const input = page.querySelector<HTMLInputElement>('.sync input[aria-label="Code"]')!;
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(input, text);
    input.dispatchEvent(new Event("input", { bubbles: true }));
  });
  type("wrong");
  await click("Join");
  expect(page.querySelector('.sync [role="alert"]')?.textContent).toContain("not open any more");
  type("m7td qx4k 2rnb ve6j hw3p a5gc ylf7");
  await click("Join");
  expect(last("join_vault")!.every).toBe(false);
  expect(page.querySelector('.sync [role="alert"]')).toBeNull();
  expect(group("Computers").textContent).toContain("travel-laptop");
});

it("asks about a project that is on both, and the sidebar says so", async () => {
  await open("sync");
  await click("Sync has a question");
  expect(group("Questions").textContent).toContain("github.com/acme/relay");
  expect(row("Waits for your answer").querySelector("input")!.disabled).toBe(true);
  await click("One project");
  expect(last("answer_alike")).toEqual({ came: "r2", mine: "relay", same: true });
  expect(group("Questions")).toBeNull();
  expect(buttons("Sync has a question")).toEqual([]);
  await click("Have it here");
  expect(last("bring_project")).toEqual({ workspaceId: "recipes" });
  expect(page.querySelector(".sidebar")!.textContent).toContain("recipes");
});

it("asks again before a computer is taken out or the sync is ended", async () => {
  await open("sync");
  await click("Sync has a question");
  await click("Remove");
  expect(last("remove_from_vault")).toBeUndefined();
  await click("Remove travel-laptop");
  expect(group("Computers").textContent).not.toContain("travel-laptop");
  await click("Delete");
  await click("Keep it");
  await click("Turn off");
  expect(called.some(([m]) => m === "leave_vault" || m === "erase_vault")).toBe(false);
  await click("Turn it off");
  expect(buttons("Turn on")).toHaveLength(1);
});

it("is not spoken of where the core has none", async () => {
  old = true;
  await open();
  await click("Settings");
  expect(page.querySelector('.settings [aria-label="This installation"]')!.textContent).not.toContain("Sync");
});

it("says an address and a time as a person does", () => {
  expect(["git@github.com:acme/shop.git", "https://github.com/acme/shop", "ssh://git@host/shop.git"].map(plainRepo)).toEqual(["github.com/acme/shop", "github.com/acme/shop", "host/shop"]);
  const now = Date.UTC(2026, 11, 28, 12);
  expect([0, 5, 180].map((m) => ago(now - m * 60_000, now))).toEqual(["just now", "5 min ago", "3 h ago"]);
});
