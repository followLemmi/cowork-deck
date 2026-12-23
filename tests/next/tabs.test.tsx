// @vitest-environment jsdom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { App } from "../../src/next/App";
import { Deck } from "../../src/next/deck";
import { fakeHost } from "../../src/next/fake-host";
import { beside, into, turned, without, type TabsState } from "../../src/next/tabs";

const three = (): TabsState => ({ on: 2, tabs: [{ id: 1, place: { at: "overview" } }, { id: 2, place: { at: "agents" } }, { id: 3, place: { at: "machines" } }] });
const at = (s: TabsState) => s.tabs.map((t) => (t.id === s.on ? `[${t.place.at}]` : t.place.at)).join(" ");

describe("tabs", () => {
  it("open beside the one that is on, and leave a neighbour when they are closed", () => {
    expect(at(beside(three(), { at: "finished" }))).toBe("overview [agents] finished machines");
    expect(at(beside(three(), { at: "finished" }, true))).toBe("overview agents [finished] machines");
    expect(at(without(three(), 2))).toBe("overview [machines]");
    expect(at(without(turned(three(), 3), 3))).toBe("overview [agents]");
    expect(at(without(three(), 1))).toBe("[agents] machines");
    const one = without(without(three(), 1), 3);
    expect(without(one, 2)).toBe(one);
  });
  it("come back to Work as it was left, unless something else is asked of it", () => {
    let s: TabsState = { on: 1, tabs: [{ id: 1, place: { at: "overview" } }] };
    const first = { at: "work", issue: "A-1" } as const;
    s = into(s, first);
    s.tabs[0].seen = { name: "A-1", source: null, issue: "A-1" };
    const work = (s: TabsState) => s.tabs[0].work;
    const gone = into(s, { at: "agents" });
    expect(work(into(gone, { at: "work" }))).toBe(first);
    expect(work(into(gone, { at: "work", issue: "A-1" }))).toBe(first);
    expect(work(into(gone, { at: "work", issue: "A-2" }))).toEqual({ at: "work", issue: "A-2" });
    // From Work to Work is to its list.
    expect(work(into(s, { at: "work" }))).toEqual({ at: "work" });
  });
});

let root: Root;
let page: HTMLElement;

const wait = (ms: number) => act(() => vi.advanceTimersByTimeAsync(ms));
const row = (text: string) => [...page.querySelectorAll<HTMLElement>(".sidebar .row")].find((r) => r.textContent!.startsWith(text))!;
const click = async (on: HTMLElement, more: MouseEventInit = {}) => { act(() => { on.dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true, ...more })); }); await wait(100); };
const key = async (code: string, more: KeyboardEventInit = {}, on: HTMLElement = document.body) => {
  act(() => { on.dispatchEvent(new KeyboardEvent("keydown", { code, key: code, ctrlKey: true, bubbles: true, cancelable: true, ...more })); });
  await wait(100);
};
const tabs = () => [...page.querySelectorAll('[role="tab"]')].map((t) => (t.getAttribute("aria-selected") === "true" ? `[${t.textContent}]` : t.textContent));
const issue = (key: string) => page.querySelector<HTMLElement>(`.kept:not([data-away]) [data-issue="${key}"]`)!;
const goal = () => page.querySelector<HTMLElement>('.sidebar [aria-label="Goal Pay by card"]')!;
let calls: string[];

async function start(flags: string) {
  calls = [];
  const host = fakeHost(new URLSearchParams(flags));
  const call = host.call.bind(host);
  host.call = ((method: string, params: Record<string, unknown>) => { calls.push(method); return call(method, params); }) as typeof host.call;
  const deck = new Deck(host);
  void deck.connect();
  await wait(500);
  root = createRoot(page);
  act(() => root.render(<App deck={deck} />));
  await wait(200);
}

describe("what is open", () => {
  beforeEach(() => {
    (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
    vi.useFakeTimers();
    localStorage.clear();
    page = document.body.appendChild(document.createElement("div"));
  });
  afterEach(() => {
    act(() => root.unmount());
    page.remove();
    vi.useRealTimers();
  });

  it("has no tabs until a second thing is opened, by Ctrl, the middle button or Ctrl+Enter", async () => {
    await start("");
    await click(row("Agents"));
    expect(tabs()).toEqual([]);
    await click(row("Flaky timer in CI"), { ctrlKey: true });
    expect(tabs()).toEqual(["[Agents]", "Flaky timer in CI"]);
    act(() => { row("Overview").dispatchEvent(new MouseEvent("mouseup", { button: 1, bubbles: true, cancelable: true })); });
    await wait(100);
    expect(tabs()).toEqual(["[Agents]", "Overview", "Flaky timer in CI"]);
    await key("Enter", {}, row("Review the retry policy"));
    expect(tabs()).toHaveLength(4);
    // And a plain press goes on in the one that is on.
    await click(row("Overview"));
    expect(tabs()[0]).toBe("[Overview]");
  });

  it("is gone through and closed by the keyboard alone", async () => {
    await start("");
    await key("KeyT");
    await click(row("Agents"));
    expect(tabs()).toEqual(["Overview", "[Agents]"]);
    await key("Tab");
    expect(tabs()).toEqual(["[Overview]", "Agents"]);
    await key("Tab", { shiftKey: true });
    expect(tabs()).toEqual(["Overview", "[Agents]"]);
    await key("Digit1");
    expect(tabs()).toEqual(["[Overview]", "Agents"]);
    act(() => page.querySelector<HTMLElement>('[aria-selected="true"]')!.focus());
    await key("ArrowRight", { ctrlKey: false }, document.activeElement as HTMLElement);
    expect(tabs()).toEqual(["Overview", "[Agents]"]);
    await key("KeyW");
    expect(tabs()).toEqual([]);
    expect(row("Overview").getAttribute("aria-current")).toBe("true");
    await key("KeyW");
    expect(page.querySelector("main")!.textContent).not.toBe("");
  });

  it("is there after a restart, each with what it showed", async () => {
    await start("jira&github");
    await click(row("Work"));
    await click(issue("acme/relay#219"), { ctrlKey: true });
    await click(row("Flaky timer in CI"), { ctrlKey: true });
    await key("Tab");
    await key("Tab");
    await wait(100);
    const was = tabs();
    expect(was).toEqual(["acme/relay", "Flaky timer in CI", "[#219 A broken link in the footer]"]);
    act(() => root.unmount());
    await start("jira&github");
    expect(tabs()).toEqual(was);
    expect(page.querySelector(".kept:not([data-away]) .jira-issue")!.textContent).toContain("A broken link in the footer");
    expect(page.querySelectorAll(".kept"), "one is made when it is first looked at").toHaveLength(1);
  });

  it("starts anew when what was kept cannot be read", async () => {
    localStorage.setItem("cowork.tabs.here", '{"tabs":');
    await start("");
    expect(row("Overview").getAttribute("aria-current")).toBe("true");
  });

  it("comes back to an item where it was left, and reads no board that nobody looks at", async () => {
    await start("jira&github");
    await click(row("Work"));
    await click(issue("acme/relay#219"));
    await click(row("Agents"));
    expect(page.querySelector(".kept[data-away]")).not.toBeNull();
    const n = calls.filter((m) => m === "list_jira_issues").length;
    await wait(11 * 60_000);
    expect(calls.filter((m) => m === "list_jira_issues").length).toBe(n);
    await click(row("Work"));
    expect(page.querySelector(".kept:not([data-away]) .jira-issue")!.textContent).toContain("A broken link in the footer");
    await click(row("Work"));
    expect(page.querySelector(".jira-issue"), "pressed again it is the list").toBeNull();
  });

  it("puts sessions of one goal together, each with its project", async () => {
    await start("jira&goal");
    const rows = [...goal().querySelectorAll(".row")];
    expect(rows.map((r) => [r.querySelector(".cut")!.textContent, r.querySelector(".swatch")!.getAttribute("aria-label")])).toEqual([
      ["Show the total before the card is asked for", "In relay"], ["The pay button can be pressed twice", "In harbor"], ["Refunds from the order page", "In atlas"],
    ]);
    expect(goal().querySelector(".tally")!.textContent, "of its parts in the tracker").toBe("0/3");
    expect(page.querySelector('.sidebar [aria-label="harbor"]')!.textContent).not.toContain("The pay button");
    await click(goal().querySelector<HTMLElement>(".goal-name")!);
    expect(page.querySelector(".kept:not([data-away]) .jira-issue")!.getAttribute("aria-label")).toBe("SHOP-1");
  });

  it("offers to close a goal whose parts are all done, and closes nothing by itself", async () => {
    await start("jira&goal=done");
    expect(goal().querySelector(".tally")!.textContent).toBe("3/3");
    const line = () => [...page.querySelectorAll<HTMLElement>('.page [aria-label="Goals"] .line')].find((l) => l.textContent!.includes("Pay by card"));
    expect(line()!.textContent).toContain("Can be closed");
    await click(line()!);
    const offer = () => page.querySelector<HTMLElement>(".kept:not([data-away]) .jira-through");
    expect(offer()!.textContent).toBe("All 3 parts are done.Move to Done");
    await click(offer()!.querySelector("button")!);
    await wait(500);
    expect(offer()).toBeNull();
    expect(page.querySelector<HTMLOptionElement>('.kept:not([data-away]) [aria-label="State"] option')!.textContent).toBe("Done");
    await click(row("Overview"));
    expect(line()!.textContent, "its sessions are still at work").not.toContain("Can be closed");
  });

  it("makes a goal of an item when a part of it is started", async () => {
    await start("github");
    await click(row("Work"));
    await click(page.querySelector<HTMLElement>('[aria-label="Parts of acme/relay/milestone/4"]')!);
    await click(page.querySelector<HTMLElement>('[aria-label="Start work: acme/relay#204"]')!);
    await click([...page.querySelectorAll("button")].find((b) => b.ariaLabel === "Send" || b.textContent === "Send")!);
    await wait(500);
    const made = page.querySelector<HTMLElement>('.sidebar [aria-label="Goal Release 2.4"]')!;
    expect(made.textContent).toContain("Keep the basket for a month");
    expect(made.querySelector(".tally")!.textContent).toBe("1/3");
  });
});
