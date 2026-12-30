// @vitest-environment jsdom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { Root as Window } from "../../src/next/Root";
import { found, type Found } from "../../src/next/Finder";
import { nextWanting, type Session } from "../../src/next/model";
import { fakeHost } from "../../src/next/fake-host";

let page: HTMLElement;
let root: Root;
let called: [string, Record<string, unknown> | undefined][];
let refuse: string | null;
let badges: number[];
const wait = (ms: number) => act(async () => { await vi.advanceTimersByTimeAsync(ms); });
const calls = (method: string) => called.filter(([m]) => m === method).map(([, p]) => p);

beforeEach(async () => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  vi.useFakeTimers();
  localStorage.clear();
  called = [];
  refuse = null;
  badges = [];
  page = document.body.appendChild(document.createElement("div"));
  root = createRoot(page);
  const host = fakeHost(new URLSearchParams("github&jira"));
  const call = host.call.bind(host);
  host.call = (async (method: string, params?: Record<string, unknown>) => {
    called.push([method, params]);
    if (method === refuse) throw { code: "failed", message: "the disk is full" };
    return call(method, params);
  }) as typeof host.call;
  host.badge = (n) => { badges.push(n); };
  act(() => root.render(<Window hostFor={(machine) => (machine ? fakeHost(new URLSearchParams(), machine) : host)} />));
  await wait(600);
});
afterEach(() => {
  act(() => root.unmount());
  page.remove();
  vi.useRealTimers();
});

const click = async (el: Element | null | undefined) => { act(() => (el as HTMLElement).click()); await wait(50); };
const button = (text: string) => [...page.querySelectorAll("button")].find((b) => b.textContent === text || b.ariaLabel === text);
const type = (el: Element, text: string) => act(() => {
  const proto = el instanceof HTMLSelectElement ? HTMLSelectElement.prototype : HTMLInputElement.prototype;
  Object.getOwnPropertyDescriptor(proto, "value")!.set!.call(el, text);
  el.dispatchEvent(new Event(el instanceof HTMLSelectElement ? "change" : "input", { bubbles: true }));
});
const press = (el: EventTarget, code: string, more: KeyboardEventInit = {}) => {
  const e = new KeyboardEvent("keydown", { code, key: code, bubbles: true, cancelable: true, ...more });
  act(() => { el.dispatchEvent(e); });
  return e.defaultPrevented;
};
const finder = () => page.querySelector(".finder");
const input = () => finder()!.querySelector("input")!;
const names = () => [...finder()!.querySelectorAll('[role="option"] > .cut:not(.about-it)')].map((e) => e.textContent);
const heading = () => page.querySelector(".session .bar h2")?.textContent;
const as = (name: string, more: Partial<Found> = {}): Found => ({ id: name, name, sign: null, go: () => {}, ...more });

it("finds by every word, the nearest first, whatever the case or accents", () => {
  const all = [as("Unpaid invoices", { about: "Shop" }), as("Shop"), as("A shop for tea"), as("Счета за март"), as("Café"), as("Workshop")];
  const by = (w: string) => found(all, w).map((f) => f.name);
  expect(by("shop")).toEqual(["Shop", "A shop for tea", "Workshop", "Unpaid invoices"]);
  expect(by("inv SHOP")).toEqual(["Unpaid invoices"]);
  expect(by("март")).toEqual(["Счета за март"]);
  expect(by("cafe")).toEqual(["Café"]);
  expect(by("nothing like it")).toEqual([]);
  expect(found([as("a", { first: true }), as("b")], " ").map((f) => f.name)).toEqual(["a"]);
});

it("goes round the sessions that need somebody", () => {
  const s = (id: string, status: Session["status"], more: Partial<Session> = {}) => ({ id, status, ...more }) as Session;
  const all = [s("a", "needsYou"), s("b", "working"), s("c", "failed"), s("r", "failed", { review: true })];
  expect([null, "a", "b", "c"].map((on) => nextWanting(all, on)?.id)).toEqual(["a", "c", "a", "a"]);
  expect(nextWanting([all[1]], "b")).toBeNull();
});

it("opens by its key, whichever layout is on, goes to what is chosen, and leaves on Escape", async () => {
  expect(press(document.body, "KeyK", { ctrlKey: true, key: "л" })).toBe(true);
  expect(document.activeElement).toBe(input());
  expect(names().length).toBeGreaterThan(5);
  press(input(), "Escape");
  expect(finder()).toBeNull();

  await click(button("Go to"));
  type(input(), "code of relay");
  expect(names()).toEqual(["Code of relay"]);
  type(input(), "why retry");
  press(input(), "Enter");
  await wait(50);
  expect(finder()).toBeNull();
  expect(heading()).toMatch(/retry refunds/i);
  expect(page.querySelector(".tab-one")).toBeNull();

  press(document.body, "KeyK", { ctrlKey: true });
  type(input(), "memory");
  press(input(), "Enter", { ctrlKey: true });
  await wait(50);
  expect(page.querySelectorAll(".tab-one").length).toBe(2);
  expect(heading()).toMatch(/retry refunds/i);

  press(document.body, "KeyK", { ctrlKey: true });
  type(input(), "SHOP-14");
  expect(names()[0]).toBe("Open SHOP-14");
});

it("leaves a shell its own Ctrl K, and takes it with Shift", () => {
  const shell = page.appendChild(document.createElement("div"));
  shell.className = "xterm";
  expect(press(shell, "KeyK", { ctrlKey: true })).toBe(false);
  expect(finder()).toBeNull();
  press(shell, "KeyK", { ctrlKey: true, shiftKey: true });
  expect(finder()).not.toBeNull();
});

it("goes to the next session that needs somebody, and says how many do outside the window", async () => {
  expect(badges).toEqual([0, Number(page.querySelector(".sidebar .count")!.textContent)]);
  press(document.body, "BracketRight", { ctrlKey: true, shiftKey: true });
  await wait(50);
  const one = heading();
  expect(one).toBeTruthy();
  press(document.body, "BracketRight", { ctrlKey: true, shiftKey: true });
  await wait(50);
  expect(heading()).not.toBe(one);
});

it("keeps no list of runs when told not to", async () => {
  await click(button("Settings of workstation"));
  await click([...page.querySelectorAll('[aria-label="Keep a list of runs"] button')].find((b) => b.textContent === "Do not"));
  expect(calls("save_ui_state")).toEqual([{ ui: { recordScenarioRuns: false } }]);
});
