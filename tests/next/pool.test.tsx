// @vitest-environment jsdom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { App } from "../../src/next/App";
import { Deck } from "../../src/next/deck";
import { fakeHost } from "../../src/next/fake-host";
import { news } from "../../src/next/notices";
import { sessionsOf, type Session } from "../../src/next/model";
import { openOf, sessionStatus, standOf, sumOf, waitsOf, type Pool, type PoolTask } from "../../src/next/pool-model";
import { blocksOf, lay, passed } from "../../src/next/Team";

const task = (n: number, more: Partial<PoolTask> = {}): PoolTask => ({ n, title: `Task ${n}`, brief: "Do it.", stage: "started", session: `s${n}`, state: "working", ...more });
const pool = (tasks: PoolTask[], questions: Pool["questions"] = []): Pool => ({ session: "root", tasks, questions });

it("has a session at work while its agents are, and wanting the person for what holds one of them", () => {
  expect(sessionStatus(pool([]), "finished")).toBe("finished");
  expect(sessionStatus(pool([task(1)]), "finished")).toBe("working");
  expect(sessionStatus(pool([task(1, { stage: "done", state: "done" })]), "idle")).toBe("finished");
  const asked = { n: 1, from: "s1", text: "Which?", askedMs: 1 };
  expect(sessionStatus(pool([task(1)], [asked]), "finished")).toBe("needsYou");
  // What it chose itself is in the list, and calls nobody.
  expect(sessionStatus(pool([task(1)], [{ ...asked, chose: "This" }]), "finished")).toBe("working");
  expect(sessionStatus(pool([task(1)], [{ ...asked, chose: "This", dear: true }]), "finished")).toBe("needsYou");
  // Nobody is at work and the person is not needed: it is told when the checks are over.
  const checked = (kind: "running" | "passed") => pool([task(1, { state: "done", pull: { number: 7, url: "u", state: "OPEN", checks: { kind, done: 1, total: 2 }, failed: [], conflicts: false } })]);
  expect([sessionStatus(checked("running"), "finished"), waitsOf(checked("running"))]).toEqual(["working", "Waits for the checks of #7"]);
  expect([sessionStatus(checked("passed"), "finished"), waitsOf(checked("passed"))]).toEqual(["finished", null]);
  expect(openOf(pool([], [{ ...asked, chose: "This" }, { ...asked, n: 2, askedMs: 5 }])).map((q) => q.n)).toEqual([2, 1]);
});

it("says why a task has not begun, and what it waits for", () => {
  const all = pool([task(1), task(2, { stage: "done" }), task(3, { stage: "ready", session: undefined, after: [1, 2] }), task(4, { stage: "ready", session: undefined }), task(5, { stage: "aside", trouble: "There is no such branch." })]);
  expect(all.tasks.slice(2).map((t) => standOf(t, all))).toEqual(["Starts after 1", "Starts when there is room", "There is no such branch."]);
  const until = new Date(2030, 0, 1, 14, 30).getTime();
  const spent = pool([task(1, { state: "idle", until }), task(2, { stage: "ready", session: undefined, until })]);
  expect(spent.tasks.map((t) => standOf(t, spent))).toEqual(["Goes on 1 Jan 14:30, when the limits renew", "Starts 1 Jan 14:30, when the limits renew"]);
  expect(sumOf(all)).toEqual({ questions: 0, working: 1, finished: 1, done: 1, all: 5 });
});

it("puts the session in the middle of its tasks where it is wide, and over them where it is not", () => {
  const blocks = blocksOf(pool([task(1), task(2), task(3), task(4, { stage: "dropped" })]), "All of it", "working", null, () => null);
  expect(blocks.map((b) => b.title)).toEqual(["All of it", "Task 1", "Task 2", "Task 3"]);
  const wide = lay(blocks, 900);
  expect(wide.at.get("root")!.y).toBe(wide.at.get("task 2")!.y);
  expect(wide.at.get("task 1")!.x).toBeGreaterThan(wide.at.get("root")!.w);
  // As far from one side of the page as from the other.
  const last = wide.at.get("task 1")!;
  expect(900 - last.x - last.w).toBe(wide.at.get("root")!.x);
  const narrow = lay(blocks, 340);
  expect(narrow.wide).toBe(false);
  expect([...narrow.at.values()].map((l) => l.x)).toEqual([0, 22, 22, 22]);
  expect(narrow.at.get("task 1")!.w).toBe(318);
});

it("sees what has passed between them", () => {
  const was = { pool: pool([task(1), task(2, { stage: "ready", session: undefined, state: undefined })]), letters: new Set(["old"]) };
  const letter = (id: string, from: string, to: string) => ({ id, root: "root", from, fromTitle: "", to, toTitle: "", text: id, atMs: 0 });
  const now = pool([task(1, { state: "done" }), task(2)]);
  expect(passed(was, now, [letter("old", "root", "s1"), letter("new", "s1", "root"), letter("stranger", "x", "y")]).map(({ n, back }) => [n, back]))
    .toEqual([[1, true], [1, true], [2, false]]);
  expect(passed({ pool: now, letters: new Set() }, now, [])).toEqual([]);
});

it("tells the person of a task in a pool only when it asks them something", () => {
  const s = { id: "s1", status: "finished", inPool: { session: "root", n: 1 } } as Session;
  expect(news("working", s, "all")).toBeNull();
  expect(news("working", { ...s, status: "failed" }, "all")).toBeNull();
  expect(news("working", { ...s, status: "needsYou" }, "all")).toBe("Needs your answer");
});

let root: Root | undefined;
let page: HTMLElement;
let deck: Deck;
const wait = (ms = 60) => act(async () => { await vi.advanceTimersByTimeAsync(ms); });
beforeEach(async () => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  vi.useFakeTimers();
  localStorage.clear();
  page = document.body.appendChild(document.createElement("div"));
  root = createRoot(page);
  deck = new Deck(fakeHost(new URLSearchParams("pool")));
  await show();
});
const show = async () => {
  act(() => root!.render(<App deck={deck} />));
  await act(async () => { void deck.connect(); await vi.advanceTimersByTimeAsync(400); });
};
afterEach(() => { act(() => root?.unmount()); page.remove(); vi.useRealTimers(); });

const button = (text: string, within: ParentNode = page) => {
  const found = [...within.querySelectorAll("button")].find((b) => b.textContent?.includes(text) || b.ariaLabel === text);
  if (!found) throw new Error(`no button ${text}`);
  return found;
};
const click = async (text: string, within?: ParentNode) => { act(() => button(text, within).click()); await wait(); };
const part = (name: string) => page.querySelector<HTMLElement>(`.pool-work section[aria-label="${name}"]`);
const type = (into: HTMLInputElement | HTMLTextAreaElement, text: string) => act(() => {
  Object.getOwnPropertyDescriptor(Object.getPrototypeOf(into), "value")!.set!.call(into, text);
  into.dispatchEvent(new Event("input", { bubbles: true }));
});
const kept = () => deck.read().known!.pools!.find((p) => p.session === "pool")!;

it("keeps the agents of a session out of the lists, and has them beside it", async () => {
  const listed = page.querySelector(".sidebar")!;
  expect(listed.textContent).toMatch(/Everything for the shop this week2 questions · \d+ at work2\/6/);
  expect(listed.textContent).not.toContain("Remember the address between orders");
  await click("Everything for the shop this week");
  const team = page.querySelector(".team")!;
  expect(team.textContent).toContain("Find where the address is read");
  expect(team.textContent).toContain("Starts after 2 and 4");
  expect(part("Working copies")!.querySelectorAll("li")).toHaveLength(3);
  await click("Remember the address between orders", team);
  expect(page.querySelector(".bar h2")!.textContent).toBe("Remember the address between orders");
});

it("answers a question where it is seen, by agreeing, by picking and in words", async () => {
  await click("Everything for the shop this week");
  const cards = () => [...part("Questions")!.querySelectorAll<HTMLElement>(".p-question")];
  // What holds a merge comes first, though it was asked later.
  expect(cards().map((c) => c.querySelector("h4")!.textContent)).toEqual(["May a receipt go to another address than the one of the order?", "How long is an address remembered?"]);
  await click("That is right", cards()[0]);
  expect(kept().questions[0].closed).toMatchObject({ person: true, how: "Only to the same one" });
  const own = cards()[0].querySelector("input")!;
  type(own, "Ninety days");
  await click("Answer", cards()[0]);
  expect(kept().questions[1].closed!.how).toBe("Ninety days");
  expect(part("Questions")).toBeNull();
  // The one who asked hears it, and that is seen.
  await wait(2100);
  expect(page.querySelector(".team .heard")!.textContent).toContain("Ninety days");
  await wait(8000);
  expect(page.querySelector(".team .heard")).toBeNull();
});

it("accepts what is finished, or sends it back with what is wrong", async () => {
  await click("Everything for the shop this week");
  await click("Fix", part("Finished")!);
  type(part("Finished")!.querySelector("textarea")!, "It is not translated.");
  await click("Send it back", part("Finished")!);
  expect(part("Finished")).toBeNull();
  expect(page.querySelector(".feed")!.textContent).toContain("Task 1, “Say what is wrong with an empty invoice”, is not right yet: It is not translated.");
});

it("has what every session asks and has finished on the first page, before what is at work", async () => {
  const groups = () => [...page.querySelectorAll(".group > h3")].map((h) => h.textContent);
  expect(groups().slice(0, 4)).toEqual(["Questions2", "Waits for you4", "To look at1", "Needs you1"]);
  const group = (name: string) => page.querySelector<HTMLElement>(`.group[aria-label="${name}"]`)!;
  expect(group("Working").textContent).toContain("Everything for the shop this week");
  await click("Allow once", group("Needs you now"));
  expect(groups()[1]).toBe("Waits for you3");
  await click("That is right", group("Questions"));
  await click("Accept", group("To look at"));
  expect(groups().slice(0, 2)).toEqual(["Questions1", "Waits for you3"]);
  expect(group("To look at")).toBeNull();
  await click("Everything for the shop this week · harbor", group("Questions"));
  expect(page.querySelector(".pool-work")).not.toBeNull();
});

it("says on the first page that the limits are used up, and until when", async () => {
  deck = new Deck(fakeHost(new URLSearchParams("pool&spent")));
  await show();
  expect(page.querySelector(".on-hold")?.textContent).toMatch(/used up\. Everything goes on by itself (today|tomorrow) \d\d:\d\d\./);
});

it("lists what every session runs, and stops one thing, or all of a session", async () => {
  await click("Resources");
  const group = (name: string) => page.querySelector<HTMLElement>(`.resources .group[aria-label="${name}"]`);
  const lines = (name: string) => [...group(name)!.querySelectorAll(".run")].map((r) => r.querySelector(".what")!.textContent);
  const shop = "Everything for the shop this week";
  expect(lines(shop)).toContain("npm run devRemember the address between orders · port 5174");
  expect(lines(shop)).toContain("remember-address-db-1postgres:17 · Remember the address between orders · port 5433");
  expect(group("Not started here")!.querySelector("button")).toBeNull();
  await click("Stop npm run dev");
  expect(lines(shop).join()).not.toContain("npm run dev");
  await click("Stop python3 -m http.server 8000");
  expect(group("Left by sessions that are gone")).toBeNull();
  await click("Stop all", group(shop)!);
  // The copies are no process, and stay.
  expect(lines(shop).every((l) => l!.startsWith("Working copy"))).toBe(true);
});

it("shows beside a session what it runs besides its agents", async () => {
  await click("Everything for the shop this week");
  const runs = page.querySelector('.pool-work [aria-label="Runs on this machine"]')!;
  expect(runs.querySelectorAll(".run")).toHaveLength(3);
  expect(runs.querySelector("h3")!.textContent).toBe("Runs now2.8 GB with its agents");
  expect(page.querySelector(".copies")!.textContent).toContain("1.3 GB");
});

it("begins a session, and asks once how far a project's agents are trusted", async () => {
  await click("New session in relay");
  expect(page.querySelector(".new h2")!.textContent).toBe("What do you want done?");
  expect(page.textContent).toContain("How should agents work in relay?");
  await click("On their own", page.querySelector(".trust")!);
  type(page.querySelector("textarea")!, "Two things at once");
  act(() => { page.querySelector("textarea")!.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true })); });
  await wait(100);
  expect(page.querySelector(".bar h2")!.textContent).toBe("Two things at once");
  expect(sessionsOf(deck.read().known!).find((s) => s.title === "Two things at once")!.pool).toBeTruthy();
  expect((await deck.readRules("relay")).rules.trusted).toBe(true);
  await click("New session in relay");
  expect(page.textContent).not.toContain("How should agents work in relay?");
});

it("lets the person say which model leads the session, before it begins and in the middle", async () => {
  const pick = () => page.querySelector<HTMLSelectElement>('select[aria-label="Model"]');
  const choose = async (model: string) => { act(() => { pick()!.value = model; pick()!.dispatchEvent(new Event("change", { bubbles: true })); }); await wait(200); };
  await click("Everything for the shop this week");
  expect(pick()!.value).toBe("opus");
  expect(pick()!.title).toBe("claude-opus-5-6");
  expect([...pick()!.options].map((o) => o.text)).toEqual(["Opus 5.6", "Fable 5.2", "Sonnet 5.6", "Haiku 5.5", "As Claude Code is set"]);
  await choose("sonnet");
  expect(pick()!.value).toBe("sonnet");

  await click("New session");
  expect(pick()!.closest("label")!.textContent).toContain("led by");
  expect(pick()!.value).toBe("opus");
  await choose("haiku");
  type(page.querySelector<HTMLTextAreaElement>(".composer textarea")!, "Look into the slow page");
  await click("Send");
  expect(page.querySelector(".dock .how")!.textContent).toContain("Claude Code");
  expect(pick()!.value).toBe("haiku");
});
