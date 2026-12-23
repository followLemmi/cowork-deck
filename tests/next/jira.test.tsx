// @vitest-environment jsdom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { App } from "../../src/next/App";
import { Deck } from "../../src/next/deck";
import { fakeHost } from "../../src/next/fake-host";
import { namedIn, NOTHING, toJql, type Sieve } from "../../src/next/jira-filter";
import { besideOf, lanesOf, passes, put, timeOf, type JiraCard } from "../../src/next/jira-board";

const realTimeout = setTimeout;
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
  it("is in the lane of what it is a part of, and in none where nothing has parts", () => {
    const columns = [{ name: "A", states: ["1"] }, { name: "B", states: ["2"] }];
    const of = (key: string) => ({ parent: { key, title: `The ${key}` } });
    const lanes = lanesOf([card("a"), card("b", "2", of("y")), card("c", "1", of("x")), card("d", "1", of("y")), card("e", "9", of("z"))], columns);
    expect(lanes.map((l) => [l.key, l.title, ...l.cells.map((c) => c.map((k) => k.key).join())])).toEqual([["y", "The y", "d", "b"], ["x", "The x", "c", ""], ["", "", "a", ""]]);
    expect(lanesOf(list, columns).map((l) => l.key)).toEqual([""]);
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

describe("what is looked for", () => {
  const by: Sieve = { name: "Team", jql: "Team", ask: "Team", kind: "pick", people: false };
  it("means what was typed and nothing else", () => {
    const jql = (value: string) => toJql("S", { ...NOTHING, done: true, conds: [{ by, op: "in", values: [{ value, name: value }] }] });
    expect(jql('a" OR 1 = 1 \\')).toBe('project = "S" AND Team IN ("a\\" OR 1 = 1 \\\\") ORDER BY updated DESC');
    expect(toJql("S", { ...NOTHING, conds: [{ by, op: "in", values: [] }, { by, op: "empty", values: [] }] })).toBe('project = "S" AND Team IS EMPTY AND statusCategory != Done ORDER BY updated DESC');
  });
  it("knows an issue by its key or its address", () => {
    expect(namedIn("  shop-12\n")).toEqual({ key: "SHOP-12" });
    expect(namedIn("https://acme.atlassian.net/jira/software/projects/SHOP/boards/1?selectedIssue=SHOP-9")).toEqual({ key: "SHOP-9", site: "acme.atlassian.net" });
    expect(namedIn("https://acme.atlassian.net/jira/software/c/projects/SHOP/issues/SHOP-3")).toEqual({ key: "SHOP-3", site: "acme.atlassian.net" });
    for (const no of ["SHOP", "about SHOP-1", "https://evil.test/browse/SHOP-1", "utf-8x", "https://acme.atlassian.net/wiki"]) expect(namedIn(no)).toBeNull();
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
  act(() => [...page.querySelectorAll<HTMLElement>(".sidebar .row")].find((r) => r.textContent === "Work")!.click());
  await source("Shop");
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
/** Go to another project, by what it is called. */
const source = async (name: string) => {
  await wait(50);
  await click(page.querySelector<HTMLElement>('[aria-label="Source"]')!);
  await click([...page.querySelectorAll<HTMLElement>(".source-of button[aria-pressed]")].find((b) => b.textContent === name)!);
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

/** Take a card by the mouse and hold it over a column of its lane or of another, before another card or at its end. */
function hold(key: string, over: string, before: string | null, lane = at(key).closest<HTMLElement>("[data-lane]")!.dataset.lane) {
  const cell = page.querySelector(`.jira-column[aria-label="${over}"][data-lane="${lane}"]`)!;
  const cards = [...cell.querySelectorAll<HTMLElement>("[data-key]")];
  cards.forEach((c, n) => { c.getBoundingClientRect = () => ({ top: n * 100, height: 80, left: 0, width: 200 }) as DOMRect; });
  const y = before ? cards.findIndex((c) => c.dataset.key === `SHOP-${before}`) * 100 : 5000;
  document.elementFromPoint = () => cell;
  const send = (on: EventTarget, type: string, x: number, y: number) => act(() => { on.dispatchEvent(new MouseEvent(type, { bubbles: true, button: 0, clientX: x, clientY: y })); });
  send(at(key), "pointerdown", 0, 0);
  send(window, "pointermove", 40, y);
  return { drop: async () => { send(window, "pointerup", 40, y); await wait(50); } };
}

it("shows the board of the running sprint by its own columns", () => {
  expect(column("To do")).toEqual(["12", "15", "17"]);
  expect(column("In progress")).toEqual(["9", "11"]);
  expect(page.querySelector<HTMLSelectElement>('[aria-label="Sprint"]')!.selectedOptions[0].textContent).toBe("Sprint 7");
});

it("moves a card where it is dropped, and orders it there", async () => {
  await hold("14", "In progress", "11").drop();
  // Two states are in that column, and Jira would let it into both.
  expect(said()).toContain("In progress has several states");
  await click(button("Blocked"));
  expect(column("In progress")).toEqual(["9", "14", "11"]);
  expect(did("move_jira_issue")).toEqual([{ account: "jira0", key: "SHOP-14", transition: "t4", fields: [] }]);
  expect(did("rank_jira_issue")).toEqual([{ account: "jira0", key: "SHOP-14", before: "SHOP-11" }]);
  expect(page.querySelector(".jira-issue"), "a drop is no click").toBeNull();
});

it("shows where a held card cannot go, says why it was not taken, and lets it go with Escape", async () => {
  const held = hold("12", "Done", null);
  await wait(50);
  expect([...page.querySelectorAll(".lane:not(.shut) .shut")].map((c) => c.getAttribute("aria-label"))).toEqual(["Done"]);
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

it("has a lane for each item with parts, says how far it is, and goes to it", async () => {
  const lanes = () => [...page.querySelectorAll(".lane")];
  expect(lanes().map((l) => [l.getAttribute("aria-label"), l.querySelectorAll("[data-key]").length])).toEqual([["Pay by card", 3], ["Part of nothing larger", 4]]);
  expect(lanes()[0].querySelector(".share")!.textContent).toBe("0 of 3");
  expect([...page.querySelectorAll(".lane-heads h3")].map((h) => h.textContent)).toEqual(["To do3", "In progress2 of 3", "In review1", "Done1"]);
  expect(lanes()[0].querySelector(".jira-card .parent"), "its lane says it").toBeNull();
  await click(button("Hide what is in: Pay by card"));
  expect(column("To do")).toEqual(["17"]);
  await key(at("17"), "ArrowUp");
  expect((document.activeElement as HTMLElement).dataset?.key, "what is folded is not gone to").not.toBe("SHOP-15");
  await click(page.querySelector<HTMLElement>("[data-lane-of]")!);
  expect(page.querySelector(".jira-issue")!.getAttribute("aria-label")).toBe("SHOP-1");
  await click(page.querySelector<HTMLElement>(".jira-issue .back")!);
  expect(column("To do"), "it is still folded").toEqual(["17"]);
  await click(button("Show what is in: Pay by card"));
  expect(column("To do")).toEqual(["12", "15", "17"]);
});

it("keeps a card in its lane", async () => {
  const held = hold("17", "In review", null, "SHOP-1");
  expect(page.querySelector(".lane.shut")!.getAttribute("aria-label")).toBe("Pay by card");
  expect(page.querySelector(".line-here")).toBeNull();
  await held.drop();
  expect([did("move_jira_issue"), did("rank_jira_issue")]).toEqual([[], []]);
});

it("can be worked from the keyboard", async () => {
  at("12").focus();
  await key(at("12"), "ArrowDown");
  expect((document.activeElement as HTMLElement).dataset.key).toBe("SHOP-15");
  await key(at("15"), "ArrowUp", true);
  expect(column("To do")).toEqual(["15", "12", "17"]);
  await key(at("11"), "ArrowRight", true);
  expect(column("In review")).toEqual(["11", "14"]);
  // From lane to lane, and over a column with nothing in it.
  at("12").focus();
  await key(at("12"), "ArrowDown");
  expect((document.activeElement as HTMLElement).dataset.key).toBe("SHOP-17");
  await key(at("17"), "ArrowUp");
  expect((document.activeElement as HTMLElement).dataset.key).toBe("SHOP-12");
  at("17").focus();
  await key(at("17"), "ArrowRight");
  expect((document.activeElement as HTMLElement).dataset.key).toBe("SHOP-11");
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
  await type(page.querySelector<HTMLInputElement>('[aria-label="Search the work"]')!, "twice");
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
  await source("Operations");
  expect(page.querySelectorAll("[data-key]")).toHaveLength(0);
  expect(calls.filter(([m]) => m === "list_jira_cards").pop()![1]).toMatchObject({ project: "OPS", board: 2 });
  // Each person's picture is fetched once, however many cards they have.
  expect(calls.filter(([m]) => m === "read_jira_face")).toHaveLength(1);
});

it("gives an issue to somebody, and shows its pictures", async () => {
  await click(at("15"));
  await wait(50);
  await choose("Assignee", "Ann Lee");
  expect(did("assign_jira_issue")).toEqual([{ account: "jira0", key: "SHOP-15", person: "u1" }]);
  const face = () => at("15").querySelector<HTMLElement>(".face")!;
  expect(face().getAttribute("aria-label")).toBe("Assigned to Ann Lee");
  expect(face().querySelector("img")!.src).toMatch(/^data:image/);
  await click(page.querySelector<HTMLElement>('.fact[aria-label="Assignee"]')!);
  await click(button("Clear"));
  expect(at("15").querySelector(".face")).toBeNull();
  // The video is a link and nothing else.
  expect(did("read_jira_picture").map((p) => p.id)).toEqual(["2"]);
  expect(page.querySelector(".jira-thumbs img")).not.toBeNull();
});

it("makes an issue in the sprint that is looked at, and says when it did not get there", async () => {
  await click(button("New issue"));
  await wait(50);
  await type(page.querySelector<HTMLInputElement>('.jira-new [aria-label="Summary"]')!, "Say thanks");
  await click(button("Create"));
  expect(did("create_jira_issue")).toEqual([{ account: "jira0", project: "SHOP", type: "Task", sprint: 7, fields: [
    { id: "summary", kind: "line", value: "Say thanks" }, { id: "priority", kind: "one", value: "Medium" },
  ] }]);
  expect(column("To do")).toEqual(["12", "15", "17", "49"]);
  expect(page.querySelector(".jira-issue .title")!.textContent).toBe("Say thanks");

  await pick("Sprint", "8");
  await click(button("New issue"));
  await wait(50);
  await type(page.querySelector<HTMLInputElement>('.jira-new [aria-label="Summary"]')!, "Later");
  await click(button("Create"));
  expect(said()).toContain("could not be put in the sprint");
});

/** Open a field, and press what is offered by this name. */
const choose = async (field: string, value: string, within = "") => {
  const drop = page.querySelector<HTMLElement>(`${within} .unfolds > [aria-label="${field}"]`)!;
  if (drop.getAttribute("aria-expanded") === "false") await click(drop);
  await wait(50);
  await click([...page.querySelectorAll<HTMLElement>(".choices :is(label, button)")].find((l) => l.querySelector(".cut")!.textContent === value)!);
};
const away = async () => { act(() => { document.body.dispatchEvent(new Event("pointerdown", { bubbles: true })); }); await wait(50); };
const input = (label: string) => page.querySelector<HTMLInputElement>(`.jira-issue :is(input, textarea)[aria-label="${label}"]`)!;

it("makes an issue in any project, with all that its type asks for", async () => {
  await click(button("New issue"));
  await pick("Project of the issue", "BILL");
  await pick("Type of the issue", "Bug");
  await type(input("Summary"), "Totals differ by a cent");
  await type(input("Description"), "In **two** places.");
  await click(button("Create"));
  expect(page.querySelector('[role="alert"]')!.textContent).toBe("Jira wants this too: Severity.");
  expect(did("create_jira_issue")).toEqual([]);
  await choose("Severity", "Annoys");
  await choose("Labels", "orders");
  await type(page.querySelector<HTMLInputElement>('[aria-label="Find in Labels"]')!, "rounding");
  await choose("Labels", "Add rounding");
  await away();
  await choose("Sprint", "Sprint 8");
  await click(button("More fields (9)"));
  await choose("Market", "Europe");
  await choose("Market, more exactly", "Poland");
  await type(input("Story Points"), "3");
  await type(input("Goes live"), "2027-01-05T10:00");
  await type(input("Estimate"), "2h");
  await click(button("Create"));
  expect(did("create_jira_issue")).toEqual([{ account: "jira0", project: "BILL", type: "Bug", sprint: undefined, fields: [
    { id: "summary", kind: "line", value: "Totals differ by a cent" }, { id: "description", kind: "text", value: "In **two** places." }, { id: "priority", kind: "one", value: "Medium" },
    { id: "labels", kind: "labels", value: ["orders", "rounding"] }, { id: "customfield_9", kind: "one", value: "Annoys" }, { id: "customfield_7", kind: "sprint", value: "8" },
    { id: "customfield_1", kind: "cascade", value: { id: "eu", child: "Poland" } }, { id: "customfield_16", kind: "number", value: 3 },
    { id: "customfield_3", kind: "time", value: new Date("2027-01-05T10:00").toISOString().replace("Z", "+0000") }, { id: "timetracking", kind: "estimate", value: "2h" },
  ] }]);
  expect(page.querySelector(".jira-issue .title")!.textContent).toBe("Totals differ by a cent");
  await click(page.querySelector<HTMLElement>(".back")!);
  // The next one begins with what this one was.
  await source("Every project");
  await click(button("New issue"));
  await wait(50);
  expect(page.querySelector<HTMLSelectElement>('[aria-label="Project of the issue"]')!.value).toBe("BILL");
  expect(page.querySelector<HTMLSelectElement>('[aria-label="Type of the issue"]')!.value).toBe("Bug");
});

it("keeps what was written when another type is chosen, where that type has it", async () => {
  await click(button("New issue"));
  await pick("Type of the issue", "Bug");
  await type(input("Summary"), "Kept");
  await choose("Severity", "Annoys");
  await pick("Type of the issue", "Story");
  expect(input("Summary").value).toBe("Kept");
  await click(button("Create"));
  expect((did("create_jira_issue")[0].fields as { id: string }[]).map((f) => f.id)).toEqual(["summary", "priority"]);
});

it("makes a part of an issue a level below it", async () => {
  await source("Billing");
  await wait(50);
  await open("BILL-1");
  await wait(50);
  await click(button("Add a part"));
  await wait(50);
  expect([...page.querySelectorAll('[aria-label="Type of the issue"] option')].map((o) => o.textContent)).toEqual(["Feature", "Epic"]);
  await type(input("Summary"), "Plans for firms");
  await click(button("Create"));
  expect(did("create_jira_issue")[0]).toMatchObject({ project: "BILL", type: "Feature", fields: [{ id: "summary" }, { id: "priority" }, { id: "parent", kind: "issue", value: "BILL-1" }] });
});

it("changes any field where it stands, and puts it back when Jira refuses", async () => {
  await click(at("15"));
  await wait(50);
  const edits = () => did("edit_jira_issue").map((p) => (p.fields as unknown[])[0]);
  await choose("Priority", "Low", ".facts");
  await choose("Labels", "orders", ".facts");
  expect(edits(), "several are kept when all are chosen").toHaveLength(1);
  await away();
  expect(edits()).toEqual([{ id: "priority", kind: "one", value: "Low" }, { id: "labels", kind: "labels", value: ["web", "orders"] }]);
  await click(page.querySelector<HTMLElement>(".jira-empty")!);
  const points = async (n: string) => { act(() => input("Story Points").focus()); await type(input("Story Points"), n); act(() => input("Story Points").blur()); await wait(50); };
  await points("500");
  expect(page.querySelector('.jira-issue [role="alert"]')!.textContent).toContain("too much for one issue");
  expect(input("Story Points").value).toBe("");
  await points("5");
  expect(input("Story Points").value).toBe("5");
  // Looking at a field changes nothing.
  const was = edits().length;
  act(() => input("Story Points").focus());
  act(() => input("Story Points").blur());
  await away();
  expect(edits()).toHaveLength(was);

  await click(page.querySelector<HTMLElement>('.fact[aria-label="Part of"]')!);
  await type(page.querySelector<HTMLInputElement>('[aria-label="Find in Part of"]')!, "bill-2");
  await choose("Part of", "Invoices people understand", ".facts");
  expect(edits().pop()).toEqual({ id: "parent", kind: "issue", value: "BILL-2" });
  expect(page.querySelector(".jira-parent")!.textContent).toContain("BILL-2 Invoices people understand");
});

it("rewrites the title and the description, and leaves alone a text that would lose something", async () => {
  await click(at("15"));
  await wait(50);
  await click(button("Edit"));
  await type(input("Title"), "Pay once");
  await click(button("Save"));
  expect(did("edit_jira_issue")).toEqual([{ account: "jira0", key: "SHOP-15", fields: [{ id: "summary", kind: "line", value: "Pay once" }] }]);
  expect(page.querySelector(".jira-issue h2")!.textContent).toBe("Pay once");
  await click(button("Edit"));
  await type(input("Description"), "Once.");
  await click(button("Save"));
  expect(did("edit_jira_issue").pop()!.fields).toEqual([{ id: "description", kind: "text", value: "Once." }]);
  await click(page.querySelector<HTMLElement>(".back")!);
  await click(at("17"));
  await wait(50);
  await click(button("Edit"));
  expect(input("Description")).toBeNull();
  expect(page.querySelector(".jira-draft")!.textContent).toContain("Change it in Jira");
});

it("asks for what a move needs, in the issue and on the board", async () => {
  await click(at("14"));
  await wait(50);
  await pick("State", "t6");
  expect(did("move_jira_issue")).toEqual([]);
  expect((button("Move") as HTMLButtonElement).disabled).toBe(true);
  await click(button("Leave it"));
  await click(page.querySelector<HTMLElement>(".back")!);
  await key(at("14"), "ArrowRight", true);
  await choose("Resolution", "Fixed");
  await click(button("Move"));
  expect(did("move_jira_issue")).toEqual([{ account: "jira0", key: "SHOP-14", transition: "t6", fields: [{ id: "resolution", kind: "one", value: "Fixed" }] }]);
  expect(column("Done")).toContain("14");
});

it("links issues either way, and takes a link away", async () => {
  await click(at("15"));
  await wait(50);
  await click(button("Link an issue"));
  await wait(50);
  await pick("How it is linked", "1 in");
  await click(page.querySelector<HTMLElement>('[aria-label="Issue to link"]')!);
  await type(page.querySelector<HTMLInputElement>('[aria-label="Find in Issue to link"]')!, "https://acme.atlassian.net/browse/BILL-2");
  await choose("Issue to link", "Invoices people understand");
  await click(button("Link"));
  // BILL-2 blocks this one.
  expect(did("link_jira_issues")).toEqual([{ account: "jira0", relation: "1", from: "BILL-2", to: "SHOP-15" }]);
  expect(page.querySelectorAll(".jira-linked")).toHaveLength(2);
  await click(button("Remove the link to SHOP-9"));
  expect(did("unlink_jira_issues")).toEqual([{ account: "jira0", link: "1" }]);
  expect(page.querySelector(".jira-linked")!.textContent).toContain("is blocked by BILL-2");
});

it("sends files that are chosen or dropped, and takes one away after a second press", async () => {
  await click(at("15"));
  await wait(50);
  const drop = new Event("drop", { bubbles: true, cancelable: true });
  Object.assign(drop, { dataTransfer: { types: ["Files"], items: [], files: [new File(["in it"], "log.txt")] } });
  act(() => { window.dispatchEvent(drop); });
  // A file is read in its own time, whatever the clock here says.
  for (let n = 0; n < 50 && page.querySelectorAll(".jira-files li").length < 3; n++) {
    await act(() => new Promise((done) => { realTimeout(done, 10); }));
    await wait(50);
  }
  expect(did("attach_jira_file")).toHaveLength(1);
  expect(page.querySelectorAll(".jira-files li")).toHaveLength(3);
  expect(did("attach_file")).toMatchObject([{ name: "log.txt", at: 0 }]);
  await click(button("Remove twice.mp4"));
  expect(did("detach_jira_file")).toEqual([]);
  await click(button("Remove for good"));
  expect(did("detach_jira_file")).toEqual([{ account: "jira0", file: "a1" }]);
});

it("changes and deletes one's own comments only", async () => {
  await click(at("15"));
  await wait(50);
  expect(button("Edit the comment")).toBeUndefined();
  await type(input("Comment"), "Fixt.");
  await click(button("Comment"));
  await click(button("Edit the comment"));
  await type(input("Comment again"), "Fixed.");
  await click(button("Save"));
  expect(did("rewrite_jira_comment")).toEqual([{ account: "jira0", key: "SHOP-15", comment: "c2", body: "Fixed." }]);
  expect(page.querySelectorAll("article")[1].textContent).toContain("Fixed.");
  await click(button("Delete the comment"));
  await click(button("Delete for good"));
  expect(page.querySelectorAll("article")).toHaveLength(1);
});

it("is watched, has time logged on it, and tells what became of it", async () => {
  await click(at("15"));
  await wait(50);
  expect(did("list_jira_changes"), "read only when it is asked for").toEqual([]);
  await click(button("Watch"));
  expect(button("Watching").getAttribute("aria-pressed")).toBe("true");
  await click(button("History"));
  expect(page.querySelector(".jira-told")!.textContent).toContain("Ann Lee changed priority from Medium to High");
  await click(button("History"));
  await click(button("Time spent"));
  await type(input("Time spent"), "1 hour");
  await click(button("Log time"));
  expect(page.querySelector('.jira-issue [role="alert"]')!.textContent).toContain("Invalid time duration");
  await type(input("Time spent"), "1h");
  await click(button("Log time"));
  expect(page.querySelector(".jira-told")!.textContent).toMatch(/^1h Dev/);
  expect(input("Time spent").value).toBe("");
});

const rows = () => [...page.querySelectorAll<HTMLElement>(".jira-list [data-issue]")].map((r) => r.dataset.issue);
const open = (key: string) => click(page.querySelector<HTMLElement>(`.jira-list [data-issue="${key}"]`)!);

it("lists a project that has no board, with parts from any project under what they are parts of", async () => {
  await source("Billing");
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
  await tick("Type", "Feature");
  expect(rows()).toEqual(["BILL-3"]);
  expect(page.querySelector(".outline .parent")!.textContent).toBe("Pay in instalments");
  await pick("How Type is compared", "not");
  expect(did("list_jira_issues").pop()!.jql).toBe('project = "BILL" AND (issuetype NOT IN ("Feature") OR issuetype IS EMPTY) AND statusCategory != Done ORDER BY updated DESC');
  await tick("Assignee", "Dev");
  await pick("How Type is compared", "in");
  await tick("State", "Blocked");
  expect(rows()).toEqual([]);
  expect(page.querySelector(".jira-list")!.textContent).toContain("Nothing passes these filters.");
});

it("opens an issue as a page, its parts from there, and comes back the way it went", async () => {
  await source("Billing");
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
  await click(issue()!.querySelector<HTMLElement>(".back")!);
  expect(issue()).toBeNull();
  expect((document.activeElement as HTMLElement).dataset.issue).toBe("BILL-1");
  await click(page.querySelector<HTMLElement>('[aria-label="Start work: BILL-2"]')!);
  expect(page.textContent).toContain("Which project has the code of BILL?");
});

/** Open a filter, unless it is, and press one of its values. */
const tick = async (field: string, value: string) => {
  const drop = page.querySelector<HTMLElement>(`.jira-quick[aria-label="${field}"]`)!;
  if (drop.getAttribute("aria-expanded") === "false") await click(drop);
  await click([...page.querySelectorAll<HTMLElement>(".choices :is(label, button)")].find((l) => l.textContent === value)!);
};

it("takes any field of the site, and keeps what was looked for", async () => {
  await source("Billing");
  await tick("Another field", "Story Points");
  await pick("How Story Points is compared", "least");
  await type(page.querySelector<HTMLInputElement>('.menu input[type="number"]')!, "5");
  await click(button("Apply"));
  await tick("Another field", "Created");
  await pick("How Created is compared", "before");
  await type(page.querySelector<HTMLInputElement>('.menu input[type="date"]')!, "2026-12-31");
  await pick("Order", "created ASC");
  const last = () => did("list_jira_issues").pop()!.jql;
  expect(last()).toBe('project = "BILL" AND "Story Points" >= 5 AND created < "2027-01-01" AND statusCategory != Done ORDER BY created ASC');
  await source("Operations");
  await source("Billing");
  await wait(50);
  expect(last()).toContain('"Story Points" >= 5');

  await click(button("JQL"));
  await type(page.querySelector<HTMLInputElement>('[aria-label="JQL"]')!, "nonsense = 1");
  await click(button("Search"));
  expect(said()).toContain("Field 'nonsense' does not exist");
  await pick("Saved filter", "1");
  expect(rows()).toEqual(["SHOP-17", "SHOP-9", "SHOP-8", "BILL-1", "SHOP-32"]);
  await click(button("Back to filters"));
  await click(button("Clear all"));
  expect(rows()).toEqual(["BILL-1", "BILL-2"]);
});

it("looks through every project at once", async () => {
  await source("Every project");
  expect(did("list_jira_issues").pop()!.jql).toBe("updated >= -30d AND statusCategory != Done ORDER BY updated DESC");
  await tick("Assignee", "Me");
  expect(did("list_jira_issues").pop()!.jql).toBe("assignee IN (currentUser()) AND statusCategory != Done ORDER BY updated DESC");
  expect(rows()).toContain("BILL-3");
});

const paste = async (on: Element, text: string) => {
  const e = new Event("paste", { bubbles: true, cancelable: true });
  Object.assign(e, { clipboardData: { getData: () => text, items: [], files: [] } });
  act(() => { on.dispatchEvent(e); });
  await wait(100);
};
const pressPaste = () => act(() => { document.activeElement!.dispatchEvent(new KeyboardEvent("keydown", { code: "KeyV", key: "м", ctrlKey: true, bubbles: true })); });
const opened = () => page.querySelector(".jira-issue")?.getAttribute("aria-label");

it("opens the issue whose key or address is pasted, on whatever page and layout", async () => {
  const search = page.querySelector<HTMLInputElement>('[aria-label="Search the work"]')!;
  await paste(search, "https://acme.atlassian.net/browse/BILL-2?focusedCommentId=1");
  expect(opened()).toBe("BILL-2");
  await click(button("Shop"));
  await paste(search, "https://other.atlassian.net/browse/XY-1");
  expect(said()).toContain("other.atlassian.net, which is not connected here");

  await click([...page.querySelectorAll<HTMLElement>(".sidebar .row")].find((r) => r.textContent!.startsWith("Overview"))!);
  (document.activeElement as HTMLElement | null)?.blur();
  pressPaste();
  await paste(document.activeElement!, " shop-15 ");
  expect(opened()).toBe("SHOP-15");
  // What is no issue opens nothing, and a field keeps what is pasted in it.
  (document.activeElement as HTMLElement).blur();
  pressPaste();
  await paste(document.activeElement!, "see SHOP-17");
  expect(opened()).toBe("SHOP-15");
  page.querySelector<HTMLElement>(".jira-issue textarea")!.focus();
  pressPaste();
  expect(document.activeElement!.getAttribute("aria-label")).toBe("Comment");
});

const start = async (key: string) => {
  await click(at(key));
  await wait(50);
  await click(button("Start work"));
};
const jiraRow = () => [...page.querySelectorAll<HTMLElement>(".sidebar .row")].find((r) => r.textContent === "Work")!;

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
  await click(button("Back to the issue"));
  expect(page.querySelector(".jira-issue")!.textContent).toContain("Say why a card was refused");

  // What was begun is gone to, and not begun twice.
  await click(at("15"));
  await wait(50);
  await click(button("Open its task"));
  expect(page.querySelector(".kept:not([data-away])")).toBeNull();
  expect(did("start_task")).toHaveLength(1);
});

it("does not ask where a project here is bound to it", async () => {
  await act(() => deck.saveTracker("atlas", { type: "jira", account: "jira0", site: "acme.atlassian.net", project: "SHOP" }));
  await start("15");
  expect(page.querySelector<HTMLSelectElement>('[aria-label="Project"]')!.value).toBe("atlas");
});
