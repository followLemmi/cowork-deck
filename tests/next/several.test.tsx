// @vitest-environment jsdom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { App } from "../../src/next/App";
import { Deck } from "../../src/next/deck";
import { fakeHost } from "../../src/next/fake-host";

let root: Root;
let page: HTMLElement;
let deck: Deck;
let calls: [string, Record<string, unknown>][];

const wait = (ms: number) => act(() => vi.advanceTimersByTimeAsync(ms));
const click = async (on: Element) => { act(() => { on.dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true })); }); await wait(100); };
const button = (text: string, within: ParentNode = page) => [...within.querySelectorAll("button")].find((b) => b.textContent === text || b.getAttribute("aria-label") === text)!;
const write = async (to: string, at: HTMLTextAreaElement | HTMLSelectElement) => {
  act(() => {
    Object.getOwnPropertyDescriptor(Object.getPrototypeOf(at), "value")!.set!.call(at, to);
    at.dispatchEvent(new Event(at.tagName === "SELECT" ? "change" : "input", { bubbles: true }));
  });
  await wait(50);
};
const rows = () => [...page.querySelectorAll<HTMLElement>(".batch li")];
const codeIn = (row: HTMLElement) => row.querySelector("select")!;
const last = (method: string) => calls.filter(([m]) => m === method).pop()?.[1];

beforeEach(async () => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  vi.useFakeTimers();
  localStorage.clear();
  localStorage.setItem("cowork.jira", JSON.stringify({ account: "jira0", project: "SHOP", name: "Shop", view: "list" }));
  calls = [];
  const host = fakeHost(new URLSearchParams("jira&lists"));
  const call = host.call.bind(host);
  host.call = ((method: string, params: Record<string, unknown>) => { calls.push([method, params]); return call(method, params); }) as typeof host.call;
  deck = new Deck(host);
  void deck.connect();
  await wait(500);
  page = document.body.appendChild(document.createElement("div"));
  root = createRoot(page);
  act(() => root.render(<App deck={deck} />));
  await wait(500);
});
afterEach(() => { act(() => root.unmount()); page.remove(); vi.useRealTimers(); });

/** From the page of an item to the choice among its parts. */
async function choose() {
  await click(button("Work", page.querySelector(".sidebar")!) ?? [...page.querySelectorAll(".sidebar .row")].find((r) => r.textContent!.startsWith("Work"))!);
  await wait(500);
  await click(page.querySelector('[data-issue="SHOP-1"]')!);
  await wait(500);
  await click(button("Start several"));
  await wait(200);
}

it("starts chosen parts of an item, so many at once, each in its own project", async () => {
  await choose();
  expect(page.querySelector(".batch h2")!.textContent).toBe("Start work on Pay by card");
  expect(button("Start", page.querySelector(".batch")!).disabled).toBe(true);
  await click(button("Choose all"));
  // Asked once for a project, and one of it can be elsewhere.
  for (const r of rows()) if (!codeIn(r).value) await write("relay", codeIn(r));
  await write("harbor", codeIn(rows()[1]));
  expect(codeIn(rows()[0]).value).toBe("relay");
  await click(button("2"));
  const n = rows().length;
  await click(button(`Start ${n}`));
  await wait(300);
  const asked = last("start_parts") as { parts: { issue: string; workspaceId: string }[]; atOnce: number };
  expect([asked.atOnce, asked.parts.length, asked.parts[0].workspaceId, asked.parts[1].workspaceId]).toEqual([2, n, "relay", "harbor"]);
  const { tasks, queues } = deck.read().known!;
  expect(tasks!.filter((t) => queues![0].tasks.includes(t.id) && !t.planned)).toHaveLength(2);
  expect(queues![0].tasks).toHaveLength(n);
  expect(page.querySelector(".batch")).toBeNull();
});

it("says what a queued part waits for, pauses the queue and takes a part out", async () => {
  await deck.startParts(["SHOP-12", "SHOP-15", "SHOP-14"].map((issue) => ({ account: "jira0", issue, workspaceId: "relay" })), 1);
  await wait(200);
  const row = (key: string) => { const t = deck.read().known!.tasks!.find((t) => t.issue?.id === key)!; return [...page.querySelectorAll(".sidebar .row")].find((r) => r.textContent!.startsWith(t.title))!; };
  await click(row("SHOP-15"));
  const said = () => page.querySelector('.planned [role="status"]')!.textContent;
  expect(said()).toMatch(/^Starts by itself once “.+” \(SHOP-9\) is merged\./);
  await click(button("Pause"));
  expect(said()).toContain("The queue is paused");
  expect(last("change_queue")).toMatchObject({ held: true });
  await click(page.querySelector('.planned [aria-label^="Take "]')!);
  expect(deck.read().known!.queues![0].tasks).toHaveLength(2);
});

it("talks about several before any work", async () => {
  const before = deck.read().known!.tasks!.length;
  await choose();
  await click(button("Choose all"));
  await click(button("Talk first"));
  expect(rows()[0].querySelector("select")).toBeNull();
  await write("Which of these is first?", page.querySelector(".batch textarea")!);
  await click(button("Start the chat"));
  await wait(300);
  expect((last("start_conversation") as { issues: unknown[] }).issues.length).toBeGreaterThan(1);
  expect(deck.read().known!.tasks).toHaveLength(before);
});

it("moves issues by themselves only once it was said where to", async () => {
  await choose();
  await click(button("Choose all"));
  expect(page.querySelector(".goes-to")!.textContent).toContain("Issues of SHOP stay in the state they are in.");
  expect(last("save_jira_states")).toBeUndefined();
  await click(button("Move them as the work moves"));
  // The usual names are there to begin with.
  const picks = [...page.querySelectorAll<HTMLSelectElement>("div.goes-to select")];
  expect(picks.map((s) => s.value)).toEqual(["In Progress", "In Review", "Done"]);
  await write("", picks[1]);
  await click(button("Save"));
  expect(last("save_jira_states")).toEqual({ account: "jira0", project: "SHOP", ways: { started: "In Progress", review: null, done: "Done" } });
  expect(page.querySelector(".goes-to")!.textContent).toContain("go to In Progress, Done by themselves");
});

it("gives issues to a session as files, a new one or one that is open", async () => {
  act(() => root.unmount());
  root = createRoot(page);
  const host = fakeHost(new URLSearchParams("jira&lists&pool"));
  const call = host.call.bind(host);
  host.call = ((method: string, params: Record<string, unknown>) => { calls.push([method, params]); return call(method, params); }) as typeof host.call;
  deck = new Deck(host);
  void deck.connect();
  await wait(500);
  act(() => root.render(<App deck={deck} />));
  await wait(500);
  await click([...page.querySelectorAll(".sidebar .row")].find((r) => r.textContent!.startsWith("Work"))!);
  await wait(500);
  await click(page.querySelector('[data-issue="SHOP-1"]')!);
  await wait(500);
  await click([...page.querySelectorAll("button")].filter((b) => b.textContent === "To a session").pop()!);
  await wait(200);
  const give = page.querySelector(".give")!;
  expect(give.querySelector("h2")!.textContent).toBe("Give work on Pay by card to a session");
  expect(button("New session", give).disabled).toBe(true);
  await click(give.querySelector("input")!);
  const open = give.querySelector<HTMLButtonElement>(".give-open button")!;
  const name = open.querySelector(".name")!.textContent!;
  await click(open);
  await wait(200);
  expect((last("attach_issues")!.issues as unknown[]).length).toBe(1);
  expect(page.querySelector(".session-name")!.textContent).toContain(name);
  expect(page.querySelectorAll(".composer .chip")).toHaveLength(1);
  expect(page.querySelector<HTMLTextAreaElement>(".composer textarea")!.value).toBe("Do what the attached issue asks.");
});
