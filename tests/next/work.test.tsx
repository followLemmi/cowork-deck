// @vitest-environment jsdom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { App } from "../../src/next/App";
import { Deck } from "../../src/next/deck";
import { fakeHost } from "../../src/next/fake-host";
import { hubNamed, hubSieves, issueIn, longKey, shortKey, toHub } from "../../src/next/github";
import { EVERY_PROJECT, ME, NOTHING, type Cond } from "../../src/next/jira-filter";
import { keptSources, pin, wentTo } from "../../src/next/sources";

const one = (project: string) => ({ account: "a", project, name: project });

describe("what GitHub is asked", () => {
  const [who, label] = hubSieves("acme/relay");
  const cond = (by: Cond["by"], op: Cond["op"], ...values: string[]): Cond => ({ by, op, values: values.map((value) => ({ value, name: value })) });
  it("is the query in GitHub's words", () => {
    expect(toHub("acme/relay", { ...NOTHING, conds: [cond(who, "in", ME.value), cond(label, "in", "a b", "c")] })).toBe('repo:acme/relay is:open assignee:@me (label:"a b" OR label:"c") sort:updated-desc');
    expect(toHub("acme/relay", { ...NOTHING, done: true, conds: [cond(who, "empty"), cond(label, "not", "a", "b"), cond(label, "in")] })).toBe('repo:acme/relay no:assignee -label:"a" -label:"b" sort:updated-desc');
  });
  it("cannot be got out of by a name, and is not all of GitHub", () => {
    expect(toHub("acme/relay", { ...NOTHING, conds: [cond(label, "in", 'a" repo:other/one "')] })).toContain('label:"a repo:other/one "');
    expect(toHub(EVERY_PROJECT, NOTHING)).toBe("involves:@me is:open sort:updated-desc");
  });
  it("knows an issue by its name or its address", () => {
    expect(hubNamed(" acme/relay#12\n")).toEqual({ key: "acme/relay#12", site: "github.com" });
    expect(hubNamed("https://github.com/acme/relay/issues/12#issuecomment-1")).toEqual({ key: "acme/relay#12", site: "github.com" });
    expect(hubNamed("https://github.com/acme/relay/milestone/3")).toEqual({ key: "acme/relay/milestone/3", site: "github.com" });
    for (const no of ["#12", "see acme/relay#12", "https://github.com/acme/relay/pull/12", "https://evil.test/acme/relay/issues/1", "https://github.com/acme/relay/issues/12 and more"]) expect(hubNamed(no)).toBeNull();
    expect(issueIn("SHOP-1")).toEqual({ key: "SHOP-1" });
  });
  it("is shown short where the repository is said already", () => {
    expect([shortKey("acme/relay#12"), shortKey("acme/relay/milestone/3"), shortKey("SHOP-1"), longKey("acme/relay/milestone/3")]).toEqual(["#12", "", "SHOP-1", "Milestone"]);
  });
});

describe("where a person looks", () => {
  beforeEach(() => localStorage.clear());
  it("is remembered, the last first and a few of them, and pinned until it is not", () => {
    let kept = keptSources();
    for (const p of ["1", "2", "3", "4", "5", "6", "7", "5"]) kept = wentTo(kept, one(p));
    expect(keptSources().recent.map((s) => s.project)).toEqual(["5", "7", "6", "4", "3", "2"]);
    pin(pin(kept, one("1")), one("2"));
    expect(keptSources().pinned.map((s) => s.project)).toEqual(["1", "2"]);
    pin(keptSources(), one("1"));
    expect(keptSources().pinned.map((s) => s.project)).toEqual(["2"]);
  });
  it("starts anew when what was kept cannot be read", () => {
    localStorage.setItem("cowork.work.sources", "{");
    expect(keptSources()).toEqual({ pinned: [], recent: [] });
  });
});

let root: Root;
let page: HTMLElement;
let calls: [string, Record<string, unknown>][];

const wait = (ms: number) => act(() => vi.advanceTimersByTimeAsync(ms));
const click = async (on: HTMLElement) => { act(() => on.click()); await wait(100); };
const button = (text: string) => [...page.querySelectorAll("button")].find((b) => b.textContent === text || b.ariaLabel === text)!;
const row = (text: string) => [...page.querySelectorAll<HTMLElement>(".sidebar .row")].find((r) => r.textContent!.startsWith(text))!;
const field = (label: string) => page.querySelector<HTMLInputElement>(`[aria-label="${label}"]`)!;
const shown = () => [...page.querySelectorAll<HTMLElement>(".outline [data-issue] > .cut:first-child")].map((r) => r.textContent);
const did = (method: string) => calls.filter(([m]) => m === method).map(([, p]) => p);
const issue = () => page.querySelector<HTMLElement>(".jira-issue")!;
const groups = () => [...page.querySelectorAll(".source-of section")].map((s) => [s.ariaLabel ?? s.getAttribute("aria-label"), [...s.querySelectorAll("div > button:first-child")].map((b) => b.textContent)]);
const type = async (into: HTMLInputElement, text: string) => {
  act(() => {
    Object.getOwnPropertyDescriptor(Object.getPrototypeOf(into), "value")!.set!.call(into, text);
    into.dispatchEvent(new Event("input", { bubbles: true }));
  });
  await wait(500);
};

async function start(flags: string) {
  calls = [];
  const host = fakeHost(new URLSearchParams(flags));
  const call = host.call.bind(host);
  host.call = ((method: string, params: Record<string, unknown>) => { calls.push([method, params]); return call(method, params); }) as typeof host.call;
  const deck = new Deck(host);
  void deck.connect();
  await wait(400);
  act(() => root.render(<App deck={deck} />));
  await wait(100);
  await click(row("Work"));
}

describe("the Work page", () => {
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

  it("begins with the repository of a project here, its milestones and issues with parts as trees", async () => {
    await start("github");
    expect(field("Source").textContent).toBe("acme/relay");
    expect(did("list_jira_issues").pop()).toEqual({ account: "github:dev@github.com", jql: "repo:acme/relay is:open sort:updated-desc" });
    expect(shown()).toEqual(["Release 2.4", "Release 2.5", "A broken link in the footer", "Say what a refund costs"]);
    expect(page.querySelector(".outline .share")!.textContent).toBe("1 of 3");
    expect(page.querySelector('[aria-label="View"]')).toBeNull();
    await click(button("Parts of acme/relay/milestone/4"));
    expect(shown().slice(1, 4)).toEqual(["Keep the basket for a month", "A faster first page", "A dark theme"]);
    await click(button("Parts of acme/relay#210"));
    expect(shown()).toContain("Dark e-mails");
  });

  it("is narrowed by what GitHub has, without the milestones that no filter is about", async () => {
    await start("github");
    await click(button("Label"));
    await click([...page.querySelectorAll<HTMLElement>(".menu .choices label")].find((l) => l.textContent!.includes("web"))!.querySelector("input")!);
    expect(did("list_jira_issues").pop()!.jql).toBe('repo:acme/relay is:open label:"web" sort:updated-desc');
    expect(shown()).toEqual(["Keep the basket for a month", "A broken link in the footer"]);
    expect(page.querySelector(".outline .parent")!.textContent).toBe("Release 2.4");
  });

  it("opens an issue of GitHub without what GitHub has not", async () => {
    await start("github");
    await type(field("Search the work"), "dark theme");
    await click([...page.querySelectorAll<HTMLElement>(".jira-found .jira-row")].find((b) => b.textContent!.startsWith("#210"))!);
    expect(issue().textContent).toContain("Parts 1 of 3 done");
    expect(issue().textContent).toContain("The system's setting should win.");
    for (const none of ["Attach", "Files", "Time"]) expect([...issue().querySelectorAll("h3, button")].some((h) => h.textContent!.startsWith(none))).toBe(false);
    expect(issue().querySelector(".outline .parent")).toBeNull();
    await click(issue().querySelector<HTMLElement>('[data-issue="acme/relay#212"]')!);
    expect(issue().textContent).toContain("is blocked by");
    expect(issue().querySelector(".back")!.textContent).toBe("#210");
  });

  it("shows a milestone by its name and what it is made of", async () => {
    await start("github");
    await click(page.querySelector<HTMLElement>('[data-issue="acme/relay/milestone/4"]')!);
    expect(issue().querySelector(".title")!.textContent).toBe("Release 2.4");
    expect(shown().filter((t) => t === "A dark theme").length).toBe(1);
    // All here are of it, so none says so.
    expect(issue().querySelector(".outline .parent")).toBeNull();
    for (const none of ["Comments", "Linked", "Watch"]) expect(issue().textContent).not.toContain(none);
  });

  it("begins the work of an issue in the project that is a copy of its repository", async () => {
    await start("github");
    await click(button("To a session: acme/relay#219"));
    expect(page.textContent).toContain("A broken link in the footer");
    expect(page.querySelector<HTMLSelectElement>('.give [aria-label="Project"]')!.value).toBe("relay");
  });

  it("goes from one tracker to another, and keeps what is pinned at the top", async () => {
    await start("jira&github");
    await click(field("Source"));
    await wait(100);
    expect(groups()).toEqual([
      ["Of the projects here", ["acme/relay"]], ["Jira · acme.atlassian.net", ["Every project", "Billing", "Operations", "Shop"]], ["GitHub · dev", ["Everything of yours", "acme/atlas", "dev/dotfiles"]],
    ]);
    await click(button("Pin Shop"));
    expect(groups()[0]).toEqual(["Pinned", ["Shop"]]);
    await type(field("Find a project or a repository"), "oper");
    expect(groups()).toEqual([["Jira · acme.atlassian.net", ["Operations"]]]);
    await click([...page.querySelectorAll<HTMLElement>(".source-of button")].find((b) => b.textContent === "Operations")!);
    expect(field("Source").textContent).toBe("Operations");
    await click(field("Source"));
    expect(groups().slice(0, 3).map(([name]) => name)).toEqual(["Pinned", "Of the projects here", "Recent"]);
  });

  it("opens an issue of the other tracker without leaving where one is", async () => {
    await start("jira&github");
    await type(field("Search the work"), "SHOP-31");
    act(() => { field("Search the work").dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true })); });
    await wait(200);
    expect(issue().getAttribute("aria-label")).toBe("SHOP-31");
    expect(issue().querySelector(".back")!.textContent).toBe("acme/relay");
    await click(issue().querySelector<HTMLElement>(".back")!);
    expect(field("Source").textContent).toBe("acme/relay");
  });

  it("puts an issue of GitHub in the Favourites beside those of Jira", async () => {
    await start("jira&github&lists");
    await click(button("Add to Favourites: acme/relay#220"));
    expect(did("put_in_list").pop()).toMatchObject({ list: "favourites", items: [{ site: "github.com", key: "acme/relay#220" }] });
    await click(row("Favourites"));
    expect(page.textContent).toContain("Say what a refund costs");
    expect(did("read_jira_issues").some((p) => p.account === "github:dev@github.com" && (p.keys as string[]).includes("acme/relay#220"))).toBe(true);
  });

  it("connects a tracker where there is none, and says what GitHub needs", async () => {
    await start("");
    expect(page.querySelector(".trackers")!.textContent).toContain("gh auth login");
    const asked = did("reach_github").length;
    await click(button("Look again"));
    expect(did("reach_github").length).toBe(asked + 1);
    expect(page.querySelector(".trackers form")).not.toBeNull();
  });
});
