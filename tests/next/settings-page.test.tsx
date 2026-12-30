// @vitest-environment jsdom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { App } from "../../src/next/App";
import { sizeBy } from "../../src/next/appearance";
import { Deck } from "../../src/next/deck";
import { fakeHost } from "../../src/next/fake-host";

let root: Root;
let page: HTMLElement;
let called: [string, Record<string, unknown> | undefined][];
let zoomed: number[];
let refuse: string | null;

const wait = (ms: number) => act(() => vi.advanceTimersByTimeAsync(ms));
async function open(flags = "github") {
  root = createRoot(page);
  const host = fakeHost(new URLSearchParams(flags));
  const call = host.call.bind(host);
  host.zoom = (by) => { zoomed.push(by); };
  host.call = (async (method: string, params?: Record<string, unknown>) => {
    called.push([method, params]);
    if (method === refuse) throw { code: "failed", message: "the disk is full" };
    return call(method, params);
  }) as typeof host.call;
  const deck = new Deck(host);
  act(() => root.render(<App deck={deck} />));
  await act(async () => { void deck.connect(); await vi.advanceTimersByTimeAsync(600); });
}
beforeEach(() => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  vi.useFakeTimers();
  localStorage.clear();
  called = [];
  zoomed = [];
  refuse = null;
  page = document.body.appendChild(document.createElement("div"));
});
afterEach(() => {
  act(() => root.unmount());
  page.remove();
  vi.useRealTimers();
});
const click = async (text: string, within: Element = page) => {
  const found = [...within.querySelectorAll("button")].find((b) => b.textContent === text || b.ariaLabel === text);
  if (!found) throw new Error(`no button ${text}`);
  act(() => found.click());
  await wait(50);
};
const group = (name: string) => page.querySelector(`.settings [aria-label="${name}"]`)!;
const chosen = (name: string) => group(name).querySelector('[aria-pressed="true"]')?.textContent;
const press = (code: string, more: KeyboardEventInit = {}) => {
  const e = new KeyboardEvent("keydown", { code, ctrlKey: true, cancelable: true, bubbles: true, ...more });
  act(() => { document.body.dispatchEvent(e); });
  return e.defaultPrevented;
};

it("draws the window larger and smaller, by hand and by key, and remembers it", async () => {
  await open();
  await click("Settings");
  await click("125%");
  expect(zoomed).toEqual([1, 1.25]);
  expect(press("Equal")).toBe(true);
  expect(press("Equal")).toBe(true);
  expect(press("Minus")).toBe(true);
  expect(chosen("Size")).toBe("125%");
  expect(JSON.parse(localStorage.getItem("cowork.appearance")!).size).toBe(1.25);
  press("Digit0");
  expect(zoomed).toEqual([1, 1.25, 1.5, 1.25, 1]);
  // Others' keys are left alone.
  expect(press("Minus", { shiftKey: true })).toBe(false);
  expect(press("Equal", { ctrlKey: false })).toBe(false);
  expect([sizeBy(0.9, -1), sizeBy(1.5, 1)]).toEqual([0.9, 1.5]);
});

it("says whether a note is left after every task, and can be asked again", async () => {
  await open();
  await click("Settings");
  expect(chosen("A note after every task")).toBe("Ask me");
  await click("Always");
  expect(called).toContainEqual(["save_ui_state", { ui: { captureOnClose: true } }]);
  await click("Ask me");
  expect(called.map(([m]) => m)).toContain("memory_forget_capture_answer");
  refuse = "save_ui_state";
  await click("Never");
  expect(chosen("A note after every task")).toBe("Ask me");
  expect(page.querySelector(".settings [role=alert]")?.textContent).toBe("the disk is full");
});

it("leads to a project's settings, and says where everything is kept", async () => {
  await open();
  await click("Settings");
  expect(group("This installation").textContent).toContain("/home/dev/.config/cowork-deck");
  await click("Show");
  expect(called).toContainEqual(["reveal_path", { path: "/home/dev/.config/cowork-deck/workspaces.json" }]);
  await click("relay", group("Projects"));
  expect(page.querySelector(".recipe")).not.toBeNull();
});

it("shows who is signed in with the trackers", async () => {
  await open("github&jira");
  await click("Settings");
  expect(group("GitHub").textContent).toContain("Signed in with gh");
  expect(group("Jira").querySelectorAll("li").length).toBeGreaterThan(0);
});

it("says which model does what in a session, and puts it back if that cannot be kept", async () => {
  await open();
  await act(async () => { page.querySelector<HTMLButtonElement>('[aria-label="Settings"]')!.click(); });
  await wait(100);
  const code = () => page.querySelector<HTMLSelectElement>('select[aria-label="Writes code"]')!;
  const choose = async (to: string) => {
    act(() => { code().value = to; code().dispatchEvent(new Event("change", { bubbles: true })); });
    await wait(50);
  };
  expect(code().value).toBe("sonnet");
  await choose("opus");
  expect(called.find(([m]) => m === "save_roles")?.[1]).toEqual({ roles: { lead: "opus", review: "opus", hard: "opus", code: "opus", gather: "haiku" } });
  refuse = "save_roles";
  await choose("haiku");
  expect(code().value).toBe("opus");
  expect(page.querySelector('[aria-label="Models"] [role="alert"]')?.textContent).toBe("the disk is full");
});

it("takes the line of a person's own servers, never shows it, and gives them up again", async () => {
  await open();
  await click("Settings");
  await wait(100);
  const part = () => group("Your own servers");
  expect(part().textContent).toContain("Public ones");
  await click("Add", part());
  const give = async (line: string) => {
    const field = part().querySelector<HTMLInputElement>("input")!;
    expect(field.type).toBe("password");
    act(() => {
      Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(field, line);
      field.dispatchEvent(new Event("input", { bubbles: true }));
    });
    await click("Use them", part());
  };
  await give("https://relay.example");
  expect(part().querySelector('[role="alert"]')!.textContent).toContain("begins with cowork-servers:");
  await give("cowork-servers:e30");
  expect(called.find(([m, p]) => m === "save_servers" && String(p?.line).startsWith("cowork-servers"))).toBeTruthy();
  expect(part().textContent).toContain("relay.example");
  expect(part().querySelector("input")).toBeNull();
  await click("Stop using them", part());
  expect(part().textContent).toContain("nothing is synced");
});
