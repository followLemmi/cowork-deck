// @vitest-environment jsdom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { App } from "../../src/next/App";
import { Deck } from "../../src/next/deck";
import { fakeHost } from "../../src/next/fake-host";
import { besideOf, passes, put, timeOf, type JiraCard } from "../../src/next/jira-board";

const card = (key: string, state = "1", more: Partial<JiraCard> = {}): JiraCard =>
  ({ key, title: key, url: "", project: "S", state: { id: state, name: state, done: false }, kind: "Task", labels: [], updated: "", ...more });

describe("where a card is put", () => {
  const list = ["a", "b", "c"].map((k) => card(k));
  it("is told to Jira by what it stands beside, and not at all where nothing changed", () => {
    expect(besideOf(list, "a", "c")).toEqual({ before: "c" });
    expect(besideOf(list, "a", null)).toEqual({ after: "c" });
    expect(besideOf(list, "a", "b")).toBeNull();
    expect(besideOf(list, "c", null)).toBeNull();
    expect(besideOf(list, "new", null)).toEqual({ after: "c" });
    expect(besideOf([], "new", null)).toBeNull();
  });
  it("is shown at once, with its new state", () => {
    const to = { id: "3", name: "Doing", done: false };
    expect(put(list, "a", to, { after: "b" }).map((c) => c.key + c.state.id)).toEqual(["b1", "a3", "c1"]);
    expect(put(list, "c", null, { before: "a" }).map((c) => c.key)).toEqual(["c", "a", "b"]);
    expect(put(list, "a", to, null).map((c) => c.key + c.state.id)).toEqual(["a3", "b1", "c1"]);
  });
  it("is sifted by person, type and label together", () => {
    const all = [card("a", "1", { assignee: { id: "u", name: "U" }, labels: ["web"] }), card("b"), card("c", "1", { kind: "Bug", labels: ["web"] })];
    const keys = (who: string, kind: string, label: string) => all.filter(passes({ who, kind, label })).map((c) => c.key).join("");
    expect([keys("", "", ""), keys("u", "", ""), keys("nobody", "", ""), keys("nobody", "Bug", "web")]).toEqual(["abc", "a", "bc", "c"]);
  });
  it("knows Jira's time zones", () => {
    expect(timeOf("2026-12-01T10:00:00.000+0100")).toBe(Date.UTC(2026, 11, 1, 9));
  });
});

let root: Root;
let page: HTMLElement;
let deck: Deck;
let calls: [string, Record<string, unknown>][];

beforeEach(async () => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  vi.useFakeTimers();
  localStorage.clear();
  page = document.body.appendChild(document.createElement("div"));
  root = createRoot(page);
  calls = [];
  const host = fakeHost(new URLSearchParams("jira"));
  const call = host.call.bind(host);
  host.call = ((method: string, params: Record<string, unknown>) => { calls.push([method, params]); return call(method, params); }) as typeof host.call;
  deck = new Deck(host);
  void deck.connect();
  await wait(400);
  act(() => root.render(<App deck={deck} />));
  await wait(50);
  act(() => [...page.querySelectorAll<HTMLElement>(".sidebar .row")].find((r) => r.textContent === "Jira")!.click());
  await pick("Project", "SHOP");
  await click(button("Board"));
});
afterEach(() => {
  act(() => root.unmount());
  page.remove();
  vi.useRealTimers();
});

const wait = (ms: number) => act(() => vi.advanceTimersByTimeAsync(ms));
const pick = async (label: string, value: string) => {
  await wait(50);
  act(() => {
    const into = page.querySelector<HTMLSelectElement>(`select[aria-label="${label}"]`)!;
    into.value = value;
    into.dispatchEvent(new Event("change", { bubbles: true }));
  });
  await wait(50);
};
const type = async (into: HTMLInputElement | HTMLTextAreaElement, text: string) => {
  act(() => {
    Object.getOwnPropertyDescriptor(Object.getPrototypeOf(into), "value")!.set!.call(into, text);
    into.dispatchEvent(new Event("input", { bubbles: true }));
  });
  await wait(400);
};
const at = (key: string) => page.querySelector<HTMLElement>(`[data-key="SHOP-${key}"]`)!;
const column = (name: string) => [...page.querySelectorAll(`.jira-column[aria-label="${name}"] [data-key]`)].map((c) => (c as HTMLElement).dataset.key!.slice(5));
const key = async (on: HTMLElement, key: string, altKey = false) => {
  act(() => { on.dispatchEvent(new KeyboardEvent("keydown", { key, altKey, bubbles: true, cancelable: true })); });
  await wait(50);
};
const button = (text: string) => [...page.querySelectorAll("button")].find((b) => b.textContent === text || b.ariaLabel === text)!;
const click = async (on: HTMLElement) => { act(() => on.click()); await wait(50); };
const did = (method: string) => calls.filter(([m]) => m === method).map(([, p]) => p);
const said = () => [...page.querySelectorAll(".jira-said")].map((p) => p.textContent).join(" ");

/** Take a card by the mouse and hold it over a column, before another card or at its end. */
function hold(key: string, over: string, before: string | null) {
  const cards = [...page.querySelectorAll<HTMLElement>(`.jira-column[aria-label="${over}"] [data-key]`)];
  cards.forEach((c, n) => { c.getBoundingClientRect = () => ({ top: n * 100, height: 80, left: 0, width: 200 }) as DOMRect; });
  const y = before ? cards.findIndex((c) => c.dataset.key === `SHOP-${before}`) * 100 : 5000;
  document.elementFromPoint = () => page.querySelector(`.jira-column[aria-label="${over}"]`);
  const send = (on: EventTarget, type: string, x: number, y: number) => act(() => { on.dispatchEvent(new MouseEvent(type, { bubbles: true, button: 0, clientX: x, clientY: y })); });
  send(at(key), "pointerdown", 0, 0);
  send(window, "pointermove", 40, y);
  return { drop: async () => { send(window, "pointerup", 40, y); await wait(50); } };
}

it("shows the board of the running sprint by its own columns", () => {
  expect(column("To do")).toEqual(["12", "15", "17"]);
  expect(column("In progress")).toEqual(["11", "9"]);
  expect(page.querySelector<HTMLSelectElement>('[aria-label="Sprint"]')!.selectedOptions[0].textContent).toBe("Sprint 7");
});

it("moves a card where it is dropped, and orders it there", async () => {
  await hold("14", "In progress", "9").drop();
  // Two states are in that column, and Jira would let it into both.
  expect(said()).toContain("In progress has several states");
  await click(button("Blocked"));
  expect(column("In progress")).toEqual(["11", "14", "9"]);
  expect(did("move_jira_issue")).toEqual([{ account: "jira0", key: "SHOP-14", transition: "t4" }]);
  expect(did("rank_jira_issue")).toEqual([{ account: "jira0", key: "SHOP-14", before: "SHOP-9" }]);
  expect(page.querySelector(".jira-issue"), "a drop is no click").toBeNull();
});

it("shows where a held card cannot go, says why it was not taken, and lets it go with Escape", async () => {
  const held = hold("12", "Done", null);
  await wait(50);
  expect([...page.querySelectorAll(".shut")].map((c) => c.getAttribute("aria-label"))).toEqual(["Done"]);
  await held.drop();
  expect(said()).toContain("SHOP-12 cannot go from To Do to Done. Jira lets it go to");
  expect(did("move_jira_issue")).toEqual([]);

  const again = hold("12", "In review", null);
  await key(document.body, "Escape");
  await again.drop();
  expect(page.querySelector(".ghost")).toBeNull();
  expect(did("move_jira_issue")).toEqual([]);
});

it("puts a card back when Jira refuses it", async () => {
  await hold("17", "In review", null).drop();
  expect(said()).toContain("SHOP-17 was not moved. Jira says: resolution");
  expect(column("To do")).toEqual(["12", "15", "17"]);
});

it("can be worked from the keyboard", async () => {
  at("12").focus();
  await key(at("12"), "ArrowDown");
  expect((document.activeElement as HTMLElement).dataset.key).toBe("SHOP-15");
  await key(at("15"), "ArrowUp", true);
  expect(column("To do")).toEqual(["15", "12", "17"]);
  await key(at("14"), "ArrowRight", true);
  expect(column("Done")).toEqual(["14", "8"]);
});

it("narrows the board, and goes to the backlog", async () => {
  await click(button("Only bugs"));
  expect(column("To do")).toEqual(["15"]);
  await click(button("Show all"));
  await pick("Assigned to", "u1");
  expect([column("To do"), column("In progress")]).toEqual([["17"], ["9"]]);
  await click(button("Show all"));
  await pick("Sprint", "backlog");
  expect(column("To do")).toEqual(["21", "22"]);
});

it("finds an issue in the project or in all of them, opens it, moves it and answers in it", async () => {
  await type(page.querySelector<HTMLInputElement>('[aria-label="Search Jira"]')!, "twice");
  await click(button("Everywhere"));
  await wait(400);
  expect(did("find_jira_issues").map((p) => p.project)).toEqual(["SHOP", undefined]);
  await click(page.querySelector<HTMLElement>(".jira-found .jira-row")!);
  const pane = page.querySelector<HTMLElement>(".jira-issue")!;
  expect(pane.textContent).toContain("The pay button can be pressed twice");
  expect(pane.textContent).toContain("twice.mp4 2.4 MB");
  await pick("State", "t5");
  expect(pane.querySelector<HTMLSelectElement>("select")!.selectedOptions[0].textContent).toBe("In Review");
  await type(pane.querySelector("textarea")!, "Fixed.");
  await click(button("Comment"));
  expect(did("comment_jira_issue")).toEqual([{ account: "jira0", key: "SHOP-15", body: "Fixed." }]);
  expect(pane.querySelectorAll("article")).toHaveLength(2);
  expect(pane.querySelector("textarea")!.value).toBe("");
  await key(pane, "Escape");
  expect(page.querySelector(".jira-issue")).toBeNull();
});

it("reads the board again while it is looked at, but not under a held card", async () => {
  const reads = () => did("list_jira_cards").length;
  const was = reads();
  await wait(60_000);
  expect(reads()).toBe(was + 1);
  hold("12", "In review", null);
  await wait(60_000);
  expect(reads()).toBe(was + 1);
});

it("shows of a board that several projects share only the one that is chosen", async () => {
  await pick("Board", "2");
  expect(page.querySelectorAll("[data-key]").length).toBeGreaterThan(0);
  await pick("Project", "OPS");
  expect(page.querySelectorAll("[data-key]")).toHaveLength(0);
  expect(calls.filter(([m]) => m === "list_jira_cards").pop()![1]).toMatchObject({ project: "OPS", board: 2 });
  // Each person's picture is fetched once, however many cards they have.
  expect(calls.filter(([m]) => m === "read_jira_face")).toHaveLength(1);
});

it("gives an issue to somebody, and shows its pictures", async () => {
  await click(at("15"));
  await wait(50);
  await pick("Assignee", "u1");
  expect(did("assign_jira_issue")).toEqual([{ account: "jira0", key: "SHOP-15", person: "u1" }]);
  const face = () => at("15").querySelector<HTMLElement>(".face")!;
  expect(face().getAttribute("aria-label")).toBe("Assigned to Ann Lee");
  expect(face().querySelector("img")!.src).toMatch(/^data:image/);
  await pick("Assignee", "");
  expect(at("15").querySelector(".face")).toBeNull();
  // The video is a link and nothing else.
  expect(did("read_jira_picture").map((p) => p.id)).toEqual(["2"]);
  expect(page.querySelector(".jira-thumbs img")).not.toBeNull();
});

it("makes an issue in the sprint that is looked at, and says when it did not get there", async () => {
  await click(button("New issue"));
  await type(page.querySelector<HTMLInputElement>('.jira-new [aria-label="Title"]')!, "Say thanks");
  await click(button("Create"));
  expect(did("create_jira_issue")).toEqual([{ account: "jira0", project: "SHOP", kind: "Task", title: "Say thanks", body: "", sprint: 7 }]);
  expect(column("To do")).toEqual(["12", "15", "17", "49"]);
  expect(page.querySelector(".jira-issue .title")!.textContent).toBe("Say thanks");

  await pick("Sprint", "8");
  await click(button("New issue"));
  await type(page.querySelector<HTMLInputElement>('.jira-new [aria-label="Title"]')!, "Later");
  await click(button("Create"));
  expect(said()).toContain("could not be put in the sprint");
});

const rows = () => [...page.querySelectorAll<HTMLElement>(".jira-list [data-issue]")].map((r) => r.dataset.issue);
const open = (key: string) => click(page.querySelector<HTMLElement>(`.jira-list [data-issue="${key}"]`)!);

it("lists a project that has no board, with parts from any project under what they are parts of", async () => {
  await pick("Project", "BILL");
  await wait(50);
  expect([...page.querySelectorAll('[aria-label="View"]')]).toEqual([]);
  expect(rows()).toEqual(["BILL-1", "BILL-2"]);
  expect(page.querySelector(".outline .share")!.textContent).toBe("1 of 3");
  expect(page.querySelector('[aria-label="Parts of BILL-2"]')).toBeNull();
  await click(page.querySelector<HTMLElement>('[aria-label="Parts of BILL-1"]')!);
  expect(rows()).toEqual(["BILL-1", "BILL-3", "SHOP-31", "SHOP-32", "BILL-2"]);
  await click(page.querySelector<HTMLElement>('[aria-label="Parts of BILL-3"]')!);
  expect(rows()).toEqual(["BILL-1", "BILL-3", "SHOP-33", "SHOP-31", "SHOP-32", "BILL-2"]);

  // What is chosen is found wherever in the tree it is, and says what it is a part of.
  await pick("Type", "Feature");
  expect(rows()).toEqual(["BILL-3"]);
  expect(page.querySelector(".outline .parent")!.textContent).toBe("Pay in instalments");
  await pick("Assigned to", "nobody");
  expect(rows()).toEqual([]);
  expect(page.querySelector(".jira-list")!.textContent).toContain("Nothing passes these filters.");
});

it("opens an issue as a page, its parts from there, and comes back the way it went", async () => {
  await pick("Project", "BILL");
  await wait(50);
  page.querySelector<HTMLElement>('[data-issue="BILL-1"]')!.focus();
  await open("BILL-1");
  await wait(50);
  const issue = () => page.querySelector<HTMLElement>(".jira-issue");
  expect(issue()!.textContent).toContain("Parts 1 of 3 done");
  await click(issue()!.querySelector<HTMLElement>('[data-issue="SHOP-31"]')!);
  await wait(50);
  expect(issue()!.getAttribute("aria-label")).toBe("SHOP-31");
  await click(button("BILL-1"));
  expect(issue()!.getAttribute("aria-label")).toBe("BILL-1");
  await click(button("Billing"));
  expect(issue()).toBeNull();
  expect((document.activeElement as HTMLElement).dataset.issue).toBe("BILL-1");
  await click(page.querySelector<HTMLElement>('[aria-label="Start work: BILL-2"]')!);
  expect(page.textContent).toContain("Which project has the code of BILL?");
});

it("lets Jira look through a project that is larger than a list", async () => {
  const issues = deck.jiraIssues;
  Object.assign(deck, { jiraIssues: async (...p: Parameters<typeof issues>) => ({ ...await issues(...p), more: true }) });
  await pick("Project", "BILL");
  await wait(50);
  await pick("Type", "Feature");
  await wait(50);
  expect(did("list_jira_issues").pop()).toEqual({ account: "jira0", project: "BILL", done: false, who: "", kind: "Feature", label: "" });
  expect([...page.querySelector<HTMLSelectElement>('[aria-label="Type"]')!.options].map((o) => o.textContent)).toEqual(["Any type", "Capability", "Feature"]);
});

const start = async (key: string) => {
  await click(at(key));
  await wait(50);
  await click(button("Start work"));
};
const jiraRow = () => [...page.querySelectorAll<HTMLElement>(".sidebar .row")].find((r) => r.textContent === "Jira")!;

it("asks once which code an unbound project belongs to, and remembers", async () => {
  await start("15");
  expect(page.textContent).toContain("Which project has the code of SHOP?");
  expect(page.querySelector(".composer"), "nothing can begin before it is known").toBeNull();
  await pick("Project", "relay");
  await click(button("Send"));
  await wait(400);
  expect(did("start_task")).toMatchObject([{ workspaceId: "relay", issue: "SHOP-15", jira: "jira0", text: "Do what the issue asks." }]);

  await click(jiraRow());
  await wait(100);
  await start("17");
  expect(page.textContent).not.toContain("Which project has the code");
  expect(page.querySelector<HTMLSelectElement>('[aria-label="Project"]')!.value).toBe("relay");
  await click(button("Back to Jira"));
  expect(page.querySelector(".jira-issue")!.textContent).toContain("Say why a card was refused");

  // What was begun is gone to, and not begun twice.
  await click(at("15"));
  await wait(50);
  await click(button("Open its task"));
  expect(page.querySelector(".jira-page")).toBeNull();
  expect(did("start_task")).toHaveLength(1);
});

it("does not ask where a project here is bound to it", async () => {
  await act(() => deck.saveTracker("atlas", { type: "jira", account: "jira0", site: "acme.atlassian.net", project: "SHOP" }));
  await start("15");
  expect(page.querySelector<HTMLSelectElement>('[aria-label="Project"]')!.value).toBe("atlas");
});
