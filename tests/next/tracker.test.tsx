// @vitest-environment jsdom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { App } from "../../src/next/App";
import { Deck } from "../../src/next/deck";
import { fakeHost } from "../../src/next/fake-host";
import { trackersOf } from "../../src/next/model";
import { New } from "../../src/next/New";
import { TrackerPart } from "../../src/next/Tracker";

let root: Root;
let page: HTMLElement;
let deck: Deck;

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
const of = (id: string) => deck.read().known!.workspaces.find((w) => w.id === id)!;
const show = (id: string) => act(() => root.render(<TrackerPart deck={deck} workspace={of(id)} />));
async function open(id: string) {
  deck = new Deck(fakeHost(new URLSearchParams()));
  void deck.connect();
  await wait(400);
  show(id);
  deck.watch(() => show(id));
}
const button = (text: string) => {
  const found = [...page.querySelectorAll("button")].find((b) => b.textContent === text || b.ariaLabel === text);
  if (!found) throw new Error(`no button ${text}`);
  return found;
};
const click = async (text: string) => {
  act(() => button(text).click());
  await wait(50);
};
const type = (label: string, text: string) => act(() => {
  const into = page.querySelector<HTMLInputElement>(`[aria-label="${label}"]`)!;
  Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(into, text);
  into.dispatchEvent(new Event("input", { bubbles: true }));
});
const save = async () => {
  act(() => page.querySelector("form")!.requestSubmit());
  await wait(50);
};
const pressed = () => [...page.querySelectorAll('[aria-pressed="true"]')].map((b) => b.textContent);
const said = () => page.querySelector(".tracker-part > [role]")?.textContent;

it("sets the issues of another repository, and says what is wrong with a name that is none", async () => {
  await open("atlas");
  expect(pressed()).toEqual(["GitHub issues", "This project's repository"]);
  expect(button("Save").disabled).toBe(true);
  await click("Another repository");
  expect(button("Save").disabled).toBe(true);
  type("Repository", "plans");
  await save();
  expect(said()).toContain("owner/name");
  expect(trackersOf(of("atlas"))).toEqual([{ type: "github" }]);
  type("Repository", "acme/plans");
  await save();
  expect(trackersOf(of("atlas"))).toEqual([{ type: "github-repo", repo: "acme/plans" }]);
  expect(said()).toMatch(/^Saved\. It can be read/);
  expect(pressed()).toEqual(["GitHub issues", "Another repository"]);
});

it("says that a tracker it saved cannot be read", async () => {
  await open("relay");
  vi.spyOn(deck.host, "call").mockImplementation(async (method) => {
    if (method === "list_issues") throw { code: "failed", message: "gh is not signed in" };
    return null as never;
  });
  await click("GitHub issues");
  await save();
  expect(said()).toBe("Saved, but it cannot be read: gh is not signed in");
});

const pick = (id: string, value: string) => act(async () => {
  const select = page.querySelector<HTMLSelectElement>(`#${id}`)!;
  select.value = value;
  select.dispatchEvent(new Event("change", { bubbles: true }));
});
const fill = (n: number, text: string) => act(() => {
  const into = page.querySelectorAll<HTMLInputElement>(".jira-connect input")[n];
  Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(into, text);
  into.dispatchEvent(new Event("input", { bubbles: true }));
});

it("connects a Jira account, says why it cannot, and binds one of its projects", async () => {
  await open("atlas");
  await click("Jira");
  expect(button("Connect").disabled).toBe(true);
  expect(page.querySelectorAll<HTMLInputElement>(".jira-connect input")[2].type).toBe("password");
  fill(0, "acme"); fill(1, "dev@acme.com"); fill(2, "wrong");
  await save();
  expect(page.querySelector("[role=alert]")!.textContent).toContain("does not accept this email address and token");
  fill(2, "good");
  await save();
  expect(page.textContent).toContain("dev@acme.com on acme.atlassian.net");
  expect(page.textContent).toContain("in the system's keychain");
  expect(page.innerHTML).not.toContain("good");
  expect(button("Save").disabled).toBe(true);
  await wait(50);
  await pick("jira-project", "OPS");
  type("Filter in JQL", " component = web ");
  await save();
  expect(trackersOf(of("atlas"))).toEqual([{ type: "jira", account: "jira0", site: "acme.atlassian.net", project: "OPS", filter: "component = web" }]);
  expect(said()).toContain("This account may not create issues or move issues there.");
  expect(button("Save").disabled).toBe(true);
});

it("gives a connected account a new token, and forgets it only when that is meant", async () => {
  await open("atlas");
  await deck.connectJira("acme", "dev@acme.com", "good");
  await click("Jira");
  await click("New token");
  expect(page.querySelectorAll(".jira-connect input")).toHaveLength(1);
  await click("Cancel");
  await click("Disconnect");
  expect(await deck.jiraAccounts()).toHaveLength(1);
  await click("Keep it");
  await click("Disconnect");
  await click("Disconnect");
  expect(await deck.jiraAccounts()).toHaveLength(0);
  expect(page.querySelectorAll(".jira-connect input")).toHaveLength(3);
});

it("uses none of several until one is chosen", async () => {
  await open("harbor");
  expect(page.querySelector("form")).toBeNull();
  expect([...page.querySelectorAll(".several .name")].map((n) => n.textContent))
    .toEqual(["GitHub issues of this project's repository", "Cards in /home/dev/Documents"]);
  await click("Keep Cards in /home/dev/Documents");
  expect(trackersOf(of("harbor"))).toEqual([{ type: "fs", root: { kind: "path", path: "/home/dev/Documents" } }]);
  expect(pressed()).toEqual(["Cards", "Another folder"]);
});

it("keeps one it cannot read, until another is chosen", async () => {
  await open("infrastructure");
  expect(page.textContent).toContain("“jira”, which this version cannot read");
  expect(pressed()).toEqual([]);
  expect(button("Save").disabled).toBe(true);
  await click("None");
  await save();
  expect(trackersOf(of("infrastructure"))).toEqual([]);
});

it("sends a new task's project with several trackers to be settled", async () => {
  await open("harbor");
  const issues = vi.fn(async () => []);
  const settle = vi.fn();
  act(() => root.render(<New workspaces={[of("harbor")]} workspace="harbor" canTask start={async () => {}} issues={issues} settle={settle} />));
  await wait(50);
  await click("Choose one");
  expect(settle).toHaveBeenCalledWith("harbor");
  expect(issues).not.toHaveBeenCalled();
});

it("is on the project's page", async () => {
  deck = new Deck(fakeHost(new URLSearchParams()));
  act(() => root.render(<App deck={deck} />));
  void deck.connect();
  await wait(400);
  act(() => page.querySelector<HTMLButtonElement>('.sidebar section button[aria-label*="settings" i], .sidebar section button[aria-label*="recipe" i]')!.click());
  await wait(50);
  expect(page.querySelector("#tracker")).not.toBeNull();
});
