// @vitest-environment jsdom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { App } from "../../src/next/App";
import { Deck } from "../../src/next/deck";
import { fakeHost } from "../../src/next/fake-host";

let root: Root;
let page: HTMLElement;
let called: [string, unknown][];

beforeEach(async () => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  vi.useFakeTimers();
  localStorage.clear();
  page = document.body.appendChild(document.createElement("div"));
  root = createRoot(page);
  const host = fakeHost(new URLSearchParams());
  called = [];
  const call = host.call.bind(host);
  host.call = ((method: string, params?: Record<string, unknown>) => { called.push([method, params]); return call(method, params); }) as typeof host.call;
  const deck = new Deck(host);
  act(() => root.render(<App deck={deck} />));
  await act(async () => { void deck.connect(); await vi.advanceTimersByTimeAsync(400); });
});
afterEach(() => {
  act(() => root.unmount());
  page.remove();
  vi.useRealTimers();
});

const wait = (ms: number) => act(() => vi.advanceTimersByTimeAsync(ms));
const click = async (text: string) => {
  const all = [...page.querySelectorAll("button")];
  const found = all.find((b) => b.textContent === text || b.ariaLabel === text) ?? all.find((b) => b.textContent?.includes(text));
  if (!found) throw new Error(`no button ${text}`);
  act(() => found.click());
  await wait(50);
};
const memo = () => page.querySelector(".memo")?.textContent ?? null;
const count = (method: string) => called.filter(([m]) => m === method).length;

it("asks once a task is done, says what a note takes, and shows the note", async () => {
  await click("Keep the order of imported notes");
  expect(memo()).toBeNull();
  await click("Mark done");
  expect(memo()).toContain("Keep what came of this in the project's memory?");
  expect(memo()).toContain("on your Claude account");
  expect(count("leave_note")).toBe(0);
  await click("Leave a note");
  expect(memo()).toContain("Writing a note");
  await wait(3000);
  expect(memo()).toContain("The project's memory has a note of this");
  await click("Read it");
  expect(page.querySelector(".memo h1, .memo h2, .memo h3")?.textContent).toBe("Settling a refund once");
  expect(memo()).not.toContain("type: session");
  expect(count("save_ui_state")).toBe(0);
});

it("never asks again after a no", async () => {
  await click("Keep the order of imported notes");
  await click("Mark done");
  await click("Never");
  expect(memo()).toBeNull();
  expect(called).toContainEqual(["save_ui_state", { ui: { captureOnClose: false } }]);
  await click("Read the refund again");
  await click("Mark done");
  expect(memo()).toBeNull();
  expect(count("leave_note")).toBe(0);
});

it("leaves one after every task once it is told to, until it is told to stop", async () => {
  await click("Keep the order of imported notes");
  await click("Mark done");
  await click("After every task");
  await wait(3000);
  expect(called).toContainEqual(["save_ui_state", { ui: { captureOnClose: true } }]);
  expect(count("leave_note")).toBe(1);
  await click("Stop leaving notes");
  expect(called).toContainEqual(["save_ui_state", { ui: { captureOnClose: false } }]);
  expect(memo()).toContain("has a note of this");
});

it("offers a note before a chat is deleted, and deletes it either way", async () => {
  await click("Why do we retry");
  await click("Delete this session");
  await click("Leave a note and delete");
  await wait(100);
  expect(called.filter(([m]) => m === "leave_note" || m === "remove_conversation").map(([m]) => m)).toEqual(["leave_note", "remove_conversation"]);
  expect(page.querySelector("nav, .sidebar")?.textContent).not.toContain("Why do we retry");
});
