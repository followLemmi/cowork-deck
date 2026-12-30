// @vitest-environment jsdom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { App } from "../../src/next/App";
import { Deck } from "../../src/next/deck";
import { fakeHost } from "../../src/next/fake-host";
import { daysTo, issueAt, lies, Lists, sayDay, sayNews, type Item, type List } from "../../src/next/lists";
import type { Session } from "../../src/next/model";

let root: Root;
let page: HTMLElement;
let deck: Deck;
let calls: [string, Record<string, unknown>][];
let break_: Record<string, string>;
const NOW = new Date("2026-12-23T12:00:00").getTime();

const wait = (ms: number) => act(() => vi.advanceTimersByTimeAsync(ms));
const start = async (ask = "jira&lists") => {
  const host = fakeHost(new URLSearchParams(ask));
  const call = host.call.bind(host);
  host.call = ((method: string, params: Record<string, unknown>) => {
    calls.push([method, params]);
    return break_[method] ? Promise.reject({ code: "failed", message: break_[method] }) : call(method, params);
  }) as typeof host.call;
  deck = new Deck(host);
  void deck.connect();
  await wait(400);
  act(() => root.render(<App deck={deck} />));
  await wait(100);
};
beforeEach(() => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  vi.useFakeTimers({ now: NOW });
  localStorage.clear();
  page = document.body.appendChild(document.createElement("div"));
  root = createRoot(page);
  calls = [];
  break_ = {};
});
afterEach(() => {
  act(() => root.unmount());
  page.remove();
  vi.useRealTimers();
});

const row = (name: string) => [...page.querySelectorAll<HTMLElement>(".sidebar .row")].find((r) => r.textContent!.includes(name))!;
const button = (text: string) => [...page.querySelectorAll("button")].find((b) => b.textContent === text || b.ariaLabel === text)!;
const click = async (on: HTMLElement) => { act(() => on.click()); await wait(50); };
const type = async (into: HTMLInputElement, text: string) => {
  act(() => {
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(into, text);
    into.dispatchEvent(new Event("input", { bubbles: true }));
  });
  await wait(400);
};
const press = async (on: HTMLElement, key: string) => { act(() => { on.dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true })); }); await wait(50); };
const keys = (label: string) => [...page.querySelectorAll(`ul[aria-label="${label}"] > li`)].map((l) => l.querySelector(".key")!.textContent);
const box = (label: string) => page.querySelector<HTMLInputElement>(`[aria-label="${label}"]`)!;
const did = (method: string) => calls.filter(([m]) => m === method).map(([, p]) => p);
const stored = () => deck.host.call<List[]>("read_lists");
const inPlan = async () => (await stored())[1].items.map((i) => i.key);

it("says a day, a wait and what is new in words", () => {
  expect(["2026-12-23", "2026-12-24", "2026-12-28", "2027-01-09", "2026-12-20"].map((d) => sayDay(d, NOW))).toEqual(["Today", "Tomorrow", "Monday", "Jan 9, 2027", "Dec 20"]);
  expect(daysTo("2027-01-09", NOW)).toBe(17);
  const item = (days: number) => ({ addedMs: NOW - days * 86_400_000 }) as Item;
  expect([lies(item(6), NOW), lies(item(9), NOW)]).toEqual([null, "Here for 9 days"]);
  expect([sayNews({ comments: 2, changes: 3 }), sayNews({ comments: 1, changes: 1, state: "In Review" }), sayNews({ comments: 0, changes: 1 }), sayNews({ comments: 0, changes: 0 })])
    .toEqual(["2 new comments", "Now In Review", "Changed", null]);
  expect([issueAt("https://acme.atlassian.net/browse/SHOP-1"), issueAt("https://github.com/a/b/issues/1"), issueAt("https://github.com/a/b/pull/1"), issueAt(null)])
    .toEqual([{ site: "acme.atlassian.net", key: "SHOP-1" }, { site: "github.com", key: "a/b#1" }, null, null]);
});

it("shows a plan in its own order with how far it has got and what is new", async () => {
  await start();
  expect(row("My MVP").textContent).toContain("2/6");
  expect(row("My MVP").querySelector('[aria-label="Something is new"]')).toBeTruthy();
  await click(row("My MVP"));
  expect(keys("In My MVP")).toEqual(["BILL-1", "BILL-2", "SHOP-15"]);
  expect(keys("Done")).toEqual(["SHOP-8"]);
  const said = page.querySelector(".listed")!.textContent!;
  for (const words of ["2 of 6 done", "17 days left", "2 new parts", "New comment"]) expect(said).toContain(words);
  await click(button("Parts of BILL-1"));
  expect(page.querySelector('ul[aria-label="In My MVP"]')!.textContent).toContain("Refund a part of a plan");
});

it("forgets what was new once the issue is opened, and comes back to the plan", async () => {
  await start();
  await click(row("My MVP"));
  await click(page.querySelector<HTMLElement>('[data-issue="BILL-1"]')!);
  await wait(100);
  expect(did("saw_issues").pop()!.issues).toMatchObject([{ key: "BILL-1", parts: 3 }]);
  await click([...page.querySelectorAll<HTMLElement>(".back")].find((b) => b.textContent === "My MVP")!);
  expect(page.querySelector(".listed")!.textContent).not.toContain("2 new parts");
  expect(page.querySelector(".listed")!.textContent).toContain("New comment");
});

it("says nothing of what the person did themselves, and asks of a change once", async () => {
  await start();
  const news = did("read_jira_news").length;
  expect(news).toBe(1);
  await wait(5 * 60_000 + 100);
  expect(did("read_jira_issues").length).toBeGreaterThan(1);
  expect(did("read_jira_news").length).toBe(news);
});

it("takes an issue in by its words and the arrows, out by a button, and back by undo", async () => {
  await start();
  await click(row("My MVP"));
  const add = box("Add an issue");
  await type(add, "pay");
  expect([...page.querySelectorAll("#listed-found [aria-disabled]")].map((l) => l.querySelector(".mono")!.textContent)).toEqual(["SHOP-15", "BILL-1"]);
  await press(add, "ArrowDown");
  await press(add, "Enter");
  expect(await inPlan()).toEqual(["BILL-1", "BILL-2", "SHOP-15", "SHOP-8", "SHOP-33"]);
  expect(add.value).toBe("");
  await click(button("Take BILL-2 out of My MVP"));
  expect(await inPlan()).toEqual(["BILL-1", "SHOP-15", "SHOP-8", "SHOP-33"]);
  await click(button("Undo"));
  expect(await inPlan()).toEqual(["BILL-1", "BILL-2", "SHOP-15", "SHOP-8", "SHOP-33"]);
  await type(add, "https://other.atlassian.net/browse/OTHER-1");
  expect(page.querySelector("#listed-found")!.textContent).toContain("other.atlassian.net is not connected");
});

it("moves an issue by its grip, with the pointer and with the arrows", async () => {
  await start();
  await click(row("My MVP"));
  await press(button("Move BILL-1, with the arrows up and down"), "ArrowDown");
  expect(await inPlan()).toEqual(["BILL-2", "BILL-1", "SHOP-15", "SHOP-8"]);
  const rows = [...page.querySelectorAll<HTMLElement>("li[data-item]")];
  rows.forEach((r, n) => { r.getBoundingClientRect = () => ({ top: n * 50, height: 50 }) as DOMRect; });
  const send = (on: EventTarget, kind: string, y: number) => act(() => { on.dispatchEvent(new MouseEvent(kind, { bubbles: true, cancelable: true, button: 0, clientY: y })); });
  const grip = button("Move SHOP-15, with the arrows up and down");
  send(grip, "pointerdown", 125);
  send(window, "pointermove", 5);
  expect(rows[0].hasAttribute("data-before")).toBe(true);
  send(window, "pointerup", 5);
  await wait(50);
  expect(keys("In My MVP")).toEqual(["SHOP-15", "BILL-2", "BILL-1"]);
  send(button("Move SHOP-15, with the arrows up and down"), "pointerdown", 25);
  send(window, "pointermove", 500);
  await press(document.body, "Escape");
  send(window, "pointerup", 500);
  expect(keys("In My MVP")).toEqual(["SHOP-15", "BILL-2", "BILL-1"]);
});

it("keeps Favourites with what is due first, a note and a reminder", async () => {
  await start();
  await click(row("Favourites"));
  expect(keys("In Favourites")).toEqual(["SHOP-17", "SHOP-22"]);
  // A class here once took the look of a review comment, and the rows were gone.
  expect([...page.querySelector(".listed")!.classList]).toEqual(["page", "scroll", "listed"]);
  expect(page.querySelector(".listed")!.textContent).toContain("Here for 9 days");
  await click(button("Note and reminder of SHOP-22"));
  await type(box("Note"), "Ask Ann");
  await click(button("Tomorrow"));
  await click(button("Save"));
  expect(did("note_in_list")).toMatchObject([{ note: "Ask Ann", remind: "2026-12-24", item: { key: "SHOP-22" } }]);
  expect(page.querySelector('[aria-label="In Favourites"]')!.textContent).toContain("Ask Ann");
  await click(button("Take them out"));
  expect((await stored())[0].items.map((i) => i.key)).toEqual(["SHOP-22", "SHOP-17"]);
  // Its note is not lost with a slip of the hand.
  await click(button("Take out of Favourites: SHOP-22"));
  await click(button("Undo"));
  expect((await stored())[0].items[0]).toMatchObject({ key: "SHOP-22", note: "Ask Ann" });
});

it("makes a plan of what is ticked on the Work page", async () => {
  await start("jira");
  await click(row("Work"));
  await click(page.querySelector<HTMLElement>('[aria-label="Source"]')!);
  await click([...page.querySelectorAll<HTMLElement>(".source-of button")].find((b) => b.textContent === "Billing")!);
  await wait(100);
  await click(box("Choose BILL-1"));
  await click(box("Choose BILL-2"));
  expect(page.querySelector(".listed-bar")!.textContent).toContain("2 chosen");
  await click(page.querySelector<HTMLElement>('.listed-bar [aria-label="Plans it is in"]')!);
  await type(box("A new plan"), "January");
  await click(button("Make"));
  expect(page.querySelector(".listed-bar")).toBeNull();
  expect(row("January").textContent).toContain("1/4");
  expect((await stored()).map((l) => [l.name, l.items.length])).toEqual([["Favourites", 0], ["January", 2]]);
  await click(button("Add to Favourites: BILL-2"));
  expect(row("Favourites").textContent).toContain("1");
});

it("names, finishes and takes up a plan", async () => {
  await start("jira");
  await click(row("New plan"));
  await type(box("Name of the plan"), "Tech debt");
  await press(box("Name of the plan"), "Enter");
  expect(row("Tech debt")).toBeTruthy();
  expect(button("Finish the plan")).toBeUndefined();
  await type(box("Add an issue"), "SHOP-21");
  await press(box("Add an issue"), "Enter");
  await click(button("Finish the plan"));
  expect(row("Tech debt")).toBeUndefined();
  await click(row("Finished plans"));
  await click([...page.querySelectorAll<HTMLElement>(".listed-was .line")][0]);
  await click(button("Take it up again"));
  expect(row("Tech debt")).toBeTruthy();
});

it("shows what cannot be read by what it was called, and says what failed", async () => {
  await start();
  const read = deck.host.call.bind(deck.host);
  await read("put_in_list", { list: "p1", items: [{ site: "acme.atlassian.net", key: "SHOP-22", title: "x" }], before: null });
  break_.take_from_list = "The disk is full.";
  await click(row("My MVP"));
  await click(button("Take BILL-1 out of My MVP"));
  expect(page.querySelector('.listed [role="alert"]')!.textContent).toContain("The disk is full.");
  expect(keys("In My MVP")).toContain("BILL-1");
});

it("leaves the page as it was where the core has no lists", async () => {
  break_.read_lists = "There is no such method.";
  await start();
  expect(page.querySelector('.sidebar [aria-label="Plans"]')).toBeNull();
  expect(page.textContent).not.toContain("There is no such method.");
  await click(row("Work"));
  expect(page.querySelector(".starred, .pick-one")).toBeNull();
});

it("finds the sessions on the parts of an issue, however deep", async () => {
  await start();
  const lists = new Lists(deck);
  const stop = lists.begin([{ id: "a1", site: "acme.atlassian.net" } as never]);
  const on = (id: string, key: string, status = "working") => ({ id, status, task: { issue: { url: `https://acme.atlassian.net/browse/${key}` } } }) as unknown as Session;
  const all = [on("deep", "SHOP-33"), on("over", "SHOP-31", "done"), on("other", "SHOP-12")];
  await act(() => lists.begun(all));
  expect(lists.runs({ site: "acme.atlassian.net", key: "BILL-1" }, all).map((s) => s.id)).toEqual(["deep"]);
  stop();
});
