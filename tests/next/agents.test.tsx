// @vitest-environment jsdom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { modelName, flat, runsOf, span, stepOf, treesOf, type Agent, type Subagent } from "../../src/next/agents-model";
import { placed, towards } from "../../src/next/agents-map";
import { fakeHost } from "../../src/next/fake-host";
import { App } from "../../src/next/App";
import { Deck } from "../../src/next/deck";
import type { Session, Task } from "../../src/next/model";

let at: HTMLElement;
let root: Root;
beforeEach(() => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  localStorage.clear();
  at = document.body.appendChild(document.createElement("div"));
  root = createRoot(at);
});
afterEach(() => { act(() => root.unmount()); at.remove(); });

const agent = (session: string, parent: string | null = null, more: Partial<Agent> = {}): Agent => ({
  session, parent, title: session, machine: null, away: false, project: null, task: false, state: "working", runtime: "Codex", model: null, step: null, workedMs: 0, spent: 0, subagents: [], ...more,
});
const sub = (id: number, within: number | null, progress: Subagent["progress"] = "running"): Subagent =>
  ({ id, within, title: `sub ${id}`, agentType: "Explore", progress, now: null, tokens: 0 });
const shape = (roots: ReturnType<typeof treesOf>) => flat(roots).map(({ node, depth }) => `${"  ".repeat(depth)}${node.id}`);

it("whoever started one is above it, and how its task stands is known", () => {
  const task = { id: "t" } as Task;
  const sessions = [{ id: "first", task, status: "inReview" } as unknown as Session];
  const roots = treesOf([
    agent("lead", null, { subagents: [sub(3, null), sub(5, 3)] }), agent("child", "lead"), agent("orphan", "gone"), agent("first", null, { state: "done" }),
  ], sessions);
  expect(shape(roots)).toEqual(["lead", "  lead/3", "    lead/5", "  child", "orphan", "first"]);
  expect(roots[2].status).toBe("inReview");
});

it("a run that needs somebody comes first, and one that is over is among the earlier", () => {
  const roots = treesOf([
    agent("a"), agent("b"), agent("b1", "b", { state: "waitingInput" }), agent("c", null, { state: "done" }), agent("c1", "c", { state: "done" }), agent("d", "gone", { state: "done" }),
  ], []);
  const { now, earlier } = runsOf(roots);
  expect([now.map((n) => n.id), earlier.map((n) => n.id)]).toEqual([["b", "a"], ["c"]]);
});

it("a step is said in a line", () => {
  const of = (more: Partial<Agent>) => stepOf(treesOf([agent("a", null, more)], [])[0]);
  expect(of({ step: { activity: "thinking", tool: "Bash", about: "npm test" } })).toBe("Bash · npm test");
  expect(of({ step: { activity: "thinking", tool: null, about: null } })).toBe("Thinking");
  expect(of({ step: { activity: "sessions", tool: "mcp__cowork__wait_for_sessions", about: null } })).toBe("Waiting for the sessions it started");
  expect(of({ state: "waitingInput", step: { activity: null, tool: "mcp__cowork__start_sessions", about: null } })).toBe("Asks you: Start sessions");
  expect(of({ away: true, machine: { id: "m", name: "Server" } })).toBe("Server cannot be reached now");
  expect(of({ state: "done" })).toBeNull();
  expect([45_000, 720_000, 3_900_000, 7_200_000].map(span)).toEqual(["45 s", "12 min", "1 h 5 min", "2 h"]);
});

const wait = (ms = 30) => act(() => new Promise<void>((r) => setTimeout(r, ms)));
const press = async (find: string) => {
  const it = [...at.querySelectorAll<HTMLElement>("button")].find((b) => (b.getAttribute("aria-label") ?? b.textContent) === find);
  if (!it) throw new Error(`no button ${find}`);
  act(() => it.click());
  await wait();
};
const key = (key: string) => act(() => { document.activeElement!.dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true })); });
const rows = () => [...at.querySelectorAll<HTMLElement>("[role=treeitem]")];
const chosen = () => at.querySelector("[role=treeitem][aria-selected=true] .name")!.textContent;

async function show(ask = "busy") {
  const host = fakeHost(new URLSearchParams(ask));
  const call = vi.spyOn(host, "call");
  const deck = new Deck(host);
  act(() => root.render(<App deck={deck} />));
  await act(async () => { await deck.connect(); });
  await wait();
  return call;
}
const page = async () => {
  act(() => [...at.querySelectorAll<HTMLElement>(".sidebar .row")].find((r) => r.textContent!.startsWith("Agents"))!.click());
  await wait();
};

it("a run of twenty on two machines is one tree, with whoever needs a person chosen", async () => {
  await show();
  expect(at.querySelector(".at-work")!.textContent).toMatch(/\d+ working/);
  await page();
  const names = rows().map((r) => r.querySelector(".name")!.textContent);
  const first = names.indexOf("Take payments in euros everywhere");
  expect(names.slice(first, first + 20)).toContain("Watch the queue while it runs");
  expect(at.querySelector("aside.scroll")!.textContent).toContain("Open and answer");
  // One press after another goes through all that wait.
  const seen = new Set<string>();
  const next = [...at.querySelectorAll("button")].find((b) => / need you$/.test(b.textContent!))!;
  for (let i = 0; i < parseInt(next.textContent!); i++) { await press(next.textContent!); seen.add(chosen()!); }
  expect(seen.size).toBe(parseInt(next.textContent!));
  expect(seen).toContain("Certificates for the euro endpoint");
});

it("the tree is walked, folded and opened by keyboard, and is one stop for Tab", async () => {
  await show();
  await page();
  expect(rows().filter((r) => r.tabIndex === 0)).toHaveLength(1);
  const lead = rows().find((r) => r.textContent!.includes("Take payments in euros"))!;
  act(() => lead.click());
  const all = rows().length;
  key("ArrowDown");
  expect(chosen()).toBe("Store the currency with each amount");
  key("ArrowLeft");
  expect(rows()).toHaveLength(all - 2);
  expect(document.activeElement!.textContent).toContain("2 below, 1 needs you");
  key("ArrowRight");
  key("ArrowRight");
  expect(chosen()).toBe("Every place that adds two amounts");
  key("ArrowLeft");
  key("ArrowLeft");
  key("ArrowLeft");
  expect(chosen()).toBe("Take payments in euros everywhere");
  key("End");
  expect(document.activeElement).toBe(rows()[rows().length - 1]);
  act(() => lead.click());
  key("Enter");
  await wait();
  expect(at.querySelector(".bar h2")!.textContent).toBe("Take payments in euros everywhere");
});

it("one is told something and stopped where it is, and a run is stopped as a whole", async () => {
  const call = await show();
  await page();
  const choose = (name: string) => act(() => rows().find((r) => r.textContent!.includes(name))!.click());
  const tell = async (text: string) => {
    const box = at.querySelector<HTMLTextAreaElement>(".tell-one textarea")!;
    act(() => {
      Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value")!.set!.call(box, text);
      box.dispatchEvent(new Event("input", { bubbles: true }));
    });
    await press("Send");
  };
  choose("Load test with both");
  await tell("Half the load");
  expect(call).toHaveBeenCalledWith("say_far", { session: "t3", text: "Half the load" });
  expect(at.querySelector(".tell-one [role=status]")!.textContent).toContain("Sent.");
  choose("What the bank refuses");
  await tell("Skip v1");
  expect(call).toHaveBeenCalledWith("send_message", { session: "b8", text: "Skip v1", files: [], now: false });
  await press("Stop");
  expect(call).toHaveBeenCalledWith("stop_conversation", { session: "b8", below: false });
  choose("Take payments in euros");
  await press("Stop all");
  expect(at.querySelector(".stop-which")!.textContent).toContain("still at work");
  await press("Stop all of them");
  expect(call).toHaveBeenCalledWith("stop_conversation", { session: "busy", below: true });
});

it("what they wrote is shown for the run, and for one what is its own", async () => {
  await show();
  await page();
  const letters = () => [...at.querySelectorAll(".letters li")].length;
  act(() => rows().find((r) => r.textContent!.includes("Take payments in euros"))!.click());
  expect(letters()).toBe(3);
  act(() => rows().find((r) => r.textContent!.includes("Take euros on the build"))!.click());
  expect(letters()).toBe(1);
});

it("the same tree is beside a session of a run, when asked for, and leads to the others", async () => {
  await show();
  act(() => [...at.querySelectorAll<HTMLElement>(".sidebar .row")].find((r) => r.textContent!.includes("Send euros to the bank"))!.click());
  await wait();
  expect(at.querySelector(".beside")).toBeNull();
  await press("Agents of this run");
  expect(chosen()).toBe("Send euros to the bank");
  expect(rows()).toHaveLength(20);
  act(() => rows().find((r) => r.textContent!.includes("What the bank refuses"))!.click());
  await wait();
  expect(at.querySelector(".bar h2")!.textContent).toBe("What the bank refuses");
  // It stays, for the next session as well.
  expect(at.querySelector(".beside")).not.toBeNull();
});

it("an earlier background service is said to be one", async () => {
  const host = fakeHost(new URLSearchParams("busy"));
  const { call } = host;
  host.call = ((method: string, params?: Record<string, unknown>) =>
    method === "read_agents" ? Promise.reject({ code: "unknown-method", message: "no" }) : call.call(host, method, params)) as typeof host.call;
  const deck = new Deck(host);
  act(() => root.render(<App deck={deck} />));
  await act(async () => { await deck.connect(); });
  await wait();
  await page();
  expect(at.textContent).toContain("of an earlier version");
});

it("names a model as a person does", () => {
  expect(["claude-sonnet-5-6", "claude-haiku-4-5-20251001", "claude-opus-5", "gpt-5.2-codex"].map(modelName)).toEqual(["Sonnet 5.6", "Haiku 4.5", "Opus 5", "gpt-5.2-codex"]);
});

it("on the map whoever started one is to its left, and those that are over make one card", () => {
  const roots = treesOf([
    agent("alone"), agent("lead", null, { subagents: [1, 2, 3, 4].map((id) => sub(id, null, "done")) }), agent("child", "lead"), agent("asks", "lead", { state: "waitingInput" }),
  ], []);
  const { cards, columns, rows } = placed(roots, new Set());
  const at = (id: string) => cards.find((c) => c.id === id)!;
  expect(cards.map((c) => c.id)).toEqual(["alone", "lead", "child", "asks", "lead/over"]);
  expect([columns, at("lead").x, at("child").x, at("lead/over").gathered]).toEqual([2, 0, 1, 4]);
  // Level with the middle of what it started, and no two in one place.
  expect(at("lead").y).toBeCloseTo((at("child").y + at("lead/over").y) / 2);
  expect(new Set(cards.map((c) => `${c.x} ${c.y}`)).size).toBe(cards.length);
  expect(Math.max(...cards.map((c) => c.y))).toBeCloseTo(rows - 1);
  expect([at("lead").carries, at("child").carries, at("lead/over").carries]).toEqual(["needsYou", "working", null]);
  expect(towards(cards, at("lead"), "ArrowRight")!.id).toBe("child");
  expect(towards(cards, at("child"), "ArrowDown")!.id).toBe("asks");
  expect(towards(cards, at("asks"), "ArrowLeft")!.id).toBe("lead");
  expect(towards(cards, at("lead"), "ArrowUp")!.id).toBe("alone");
  expect(placed(roots, new Set(["lead"])).cards).toHaveLength(8);
});

it("the map shows everyone the list does, is walked by keyboard, and is kept", async () => {
  await show();
  await page();
  await press("Map");
  expect(at.querySelector(".agents-page > aside")).toBeNull();
  expect(rows().filter((r) => r.tabIndex === 0)).toHaveLength(1);
  const card = (name: string) => rows().find((r) => r.textContent!.includes(name))!;
  act(() => card("Take payments in euros").click());
  expect(at.querySelector(".agents-page > aside h3")!.textContent).toBe("Take payments in euros everywhere");
  key("ArrowRight");
  expect(chosen()).toBe("Store the currency with each amount");
  key("ArrowLeft");
  await press("Done");
  expect(at.querySelector(".agents-page > aside")).toBeNull();
  // Those who wait are gone through here as well.
  await press([...at.querySelectorAll("button")].find((b) => / need you$/.test(b.textContent!))!.textContent!);
  expect(at.querySelector("[aria-selected=true]")!.className).toContain("is-needsYou");
  act(() => card("Take payments in euros").focus());
  act(() => card("Take payments in euros").click());
  key("Enter");
  await wait();
  expect(at.querySelector(".bar h2")!.textContent).toBe("Take payments in euros everywhere");
  await page();
  expect(at.querySelector(".agents-map")).not.toBeNull();
});
