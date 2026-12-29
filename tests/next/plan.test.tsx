// @vitest-environment jsdom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { App } from "../../src/next/App";
import { Deck } from "../../src/next/deck";
import { fakeHost } from "../../src/next/fake-host";
import { planIn, planOf } from "../../src/next/Plan";

describe("planIn", () => {
  it("reads the agent's plan, counting from 0, and keeps only what waits for one before it", () => {
    const text = 'Two steps.\n\n```plan\n{"title":"Refunds","tasks":[{"title":"Store","brief":"A table"},{"title":"Show","brief":"A page","after":[1,2,0]}]}\n```\n\nThat is all.';
    const found = planIn(text)!;
    expect(found.before.trim()).toBe("Two steps.");
    expect(found.after.trim()).toBe("That is all.");
    expect(found.plan).toEqual({ title: "Refunds", tasks: [{ title: "Store", brief: "A table", after: [] }, { title: "Show", brief: "A page", after: [0] }] });
  });
  it("says a plan is being written until its fence is closed, and is no plan if it is not JSON", () => {
    expect(planIn('First.\n```plan\n{"title":"Ref')).toMatchObject({ plan: null, writing: true });
    expect(planIn("```plan\nnot json\n```")).toMatchObject({ plan: null, writing: false });
    expect(planIn("```ts\nlet a = 1;\n```")).toBeNull();
  });
  it("reads a single task, which needs a title", () => {
    expect(planIn('Noted.\n```task\n{"title":"Keep emoji","brief":"In headings"}\n```')).toMatchObject({ kind: "task", task: { title: "Keep emoji", brief: "In headings" } });
    expect(planIn('```task\n{"title":" ","brief":"x"}\n```')).toMatchObject({ kind: "task", task: null });
  });
});

it("keeps what a step waits for with it when the steps move", () => {
  const steps = [
    { key: 0, title: "Store", brief: "", after: [] },
    { key: 1, title: "List", brief: "", after: [0] },
    { key: 2, title: "Show", brief: "", after: [1] },
  ];
  expect(planOf(" Refunds ", [steps[0], steps[2], steps[1]]).tasks.map((t) => t.after)).toEqual([[], [], [0]]);
  expect(planOf("Refunds", [steps[2], steps[0], steps[1]]).tasks.map((t) => t.after)).toEqual([[], [], [1]]);
});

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

it("makes a goal of a chat's plan, and starts its tasks one by one from their page", async () => {
  const deck = new Deck(fakeHost(new URLSearchParams()));
  act(() => root.render(<App deck={deck} />));
  await act(async () => {
    void deck.connect();
    await vi.advanceTimersByTimeAsync(400);
  });
  await click("A page for refunds");
  await wait(400);
  const card = () => page.querySelector<HTMLFormElement>('form[aria-label="Plan"]')!;
  expect(card()).not.toBeNull();
  type(card().querySelector<HTMLInputElement>('input[aria-label="Goal"]')!, "Refunds for support");
  await click("Leave task 2 out");
  expect(card().querySelectorAll("li")).toHaveLength(2);
  // The third waited for the second, which is gone: it waits for nothing now.
  expect(card().querySelector<HTMLInputElement>(".after input")!.checked).toBe(false);
  await click("Make the goal and 2 tasks");
  await wait(400);
  expect(page.querySelector('section[aria-label="Plan"]')?.textContent).toContain("Goal “Refunds for support”, with 2 tasks");
  expect(rows()).toEqual(expect.arrayContaining(["Keep each refund's attempts", "Show the refunds page"]));

  await click("Open the first task");
  expect(page.querySelector("main h2")?.textContent).toBe("Keep each refund's attempts");
  expect(page.textContent).toContain("A table of attempts");
  await click("Show the refunds page");
  expect(page.querySelector("main h2")?.textContent).toBe("Show the refunds page");
  await click("Start");
  await wait(100);
  expect(page.querySelector(".feed")?.textContent).toContain("planned in the goal “Refunds for support”");
  expect(page.querySelector(".feed")?.textContent).toContain("A table under Payments");
});

it("shows a goal's progress in the overview and goes to its next task", async () => {
  const deck = new Deck(fakeHost(new URLSearchParams()));
  act(() => root.render(<App deck={deck} />));
  await act(async () => {
    void deck.connect();
    await vi.advanceTimersByTimeAsync(400);
  });
  const goal = page.querySelector('section[aria-label="Goals"]')!;
  expect(goal.textContent).toContain("Search by headings");
  expect(goal.textContent).toContain("0 of 3");
  await click("Search by headings");
  expect(page.querySelector("main h2")?.textContent).toBe("Index notes by their headings");
});

it("makes a task noticed in the middle of a task's work, in its goal, and the work goes on", async () => {
  const deck = new Deck(fakeHost(new URLSearchParams()));
  act(() => root.render(<App deck={deck} />));
  await act(async () => {
    void deck.connect();
    await vi.advanceTimersByTimeAsync(400);
  });
  await click("Index notes by their headings");
  await wait(400);
  const card = () => page.querySelector<HTMLElement>('[aria-label="Task"]')!;
  expect(card().textContent).toContain("Joins the goal “Search by headings”");
  type(card().querySelector<HTMLInputElement>('input[aria-label="Task"]')!, "Keep emoji in headings");
  await click("Make the task");
  await wait(400);
  expect(card().textContent).toContain("“Keep emoji in headings” is planned in “Search by headings”");
  expect(page.querySelector("main h2")?.textContent).toBe("Index notes by their headings");
  expect(rows()).toContain("Keep emoji in headings");
  await click("Open it");
  expect(page.querySelector("main h2")?.textContent).toBe("Keep emoji in headings");
  expect(page.querySelector('main [aria-label="Goal Search by headings"]')?.textContent).toContain("4Keep emoji in headings");
});

it("says when the goal starts a planned task by itself, and pauses it", async () => {
  const deck = new Deck(fakeHost(new URLSearchParams()));
  act(() => root.render(<App deck={deck} />));
  await act(async () => {
    void deck.connect();
    await vi.advanceTimersByTimeAsync(400);
  });
  await click("Show which heading a result is under");
  const said = () => page.querySelector(".start [role=status]")?.textContent;
  expect(said()).toBe("Starts by itself once “Index notes by their headings” is merged. Starting it now does not wait.");
  await click("Pause");
  expect(said()).toContain("The goal is paused: its tasks wait for you.");
  await click("Jump to the heading from a result");
  expect(said()).toContain("The goal is paused");
  await click("Go on");
  expect(said()).toBeUndefined();
});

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
