// @vitest-environment jsdom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { App } from "../../src/next/App";
import { Deck } from "../../src/next/deck";
import { fakeHost } from "../../src/next/fake-host";
import type { Host } from "../../src/next/host";

let root: Root;
let page: HTMLElement;
let host: Host;

beforeEach(async () => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  (globalThis as { CSS?: unknown }).CSS ??= { escape: (s: string) => s };
  vi.useFakeTimers({ now: new Date(2026, 6, 24, 12, 0) });
  localStorage.clear();
  page = document.body.appendChild(document.createElement("div"));
  root = createRoot(page);
  host = fakeHost(new URLSearchParams());
  const deck = new Deck(host);
  act(() => root.render(<App deck={deck} />));
  await act(async () => { void deck.connect(); await vi.advanceTimersByTimeAsync(400); });
  await click("Automations");
});
afterEach(() => {
  act(() => root.unmount());
  page.remove();
  vi.useRealTimers();
});

const wait = (ms: number) => act(() => vi.advanceTimersByTimeAsync(ms));
const button = (text: string) => {
  const all = [...page.querySelectorAll("button")];
  const found = all.find((b) => b.textContent === text || b.ariaLabel === text) ?? all.find((b) => b.textContent?.includes(text));
  if (!found) throw new Error(`no button ${text}`);
  return found;
};
const click = async (text: string) => { act(() => button(text).click()); await wait(50); };
const type = (of: string, value: string) => act(() => {
  const el = page.querySelector<HTMLInputElement>(`[data-field="${of}"]`)!;
  const proto = el.tagName === "TEXTAREA" ? HTMLTextAreaElement : el.tagName === "SELECT" ? HTMLSelectElement : HTMLInputElement;
  Object.getOwnPropertyDescriptor(proto.prototype, "value")!.set!.call(el, value);
  el.dispatchEvent(new Event(el.tagName === "SELECT" ? "change" : "input", { bubbles: true }));
});
const main = () => page.querySelector("main")!.textContent!;
const calls = () => vi.spyOn(host, "call");

it("has every automation with when it runs next, and what came of the runs", async () => {
  expect(main()).toContain("Every day at 09:00 · relay");
  expect(main()).toContain("Next tomorrow 09:00");
  expect(main()).toContain("paused");
  expect(main()).toContain("3 h late");
  expect(main()).toContain("Skipped, due Wednesday 09:00");
  await click("Two jobs failed");
  expect(main()).toContain("Ran 3 h late, due yesterday 09:00.");
  expect(main()).toContain("Its session is gone");
});

it("runs one at once, or asks for what it needs first", async () => {
  const call = calls();
  await click("Run Tidy up the dependencies");
  expect(call).toHaveBeenCalledWith("run_automation", { id: "deps", workspaceId: null, values: {} });
  expect(main()).toContain("Running");
  await click("Run Release notes");
  const [version] = page.querySelectorAll<HTMLInputElement>(".automations-start input");
  // As it was last time.
  expect(version.value).toBe("0.7.0");
  await click("Run it now");
  expect(call).toHaveBeenCalledWith("run_automation", { id: "notes", workspaceId: "relay", values: { version: "0.7.0", since: "0.6.0" } });
  expect(main()).toContain("Write the notes for version 0.7.0");
});

it("runs one every few minutes, between two hours", async () => {
  const call = calls();
  await click("Look at last night's build");
  await click("Every few minutes");
  const put = (label: string, value: string) => act(() => {
    const el = [...page.querySelectorAll<HTMLLabelElement>("label.automations-at")].find((l) => l.textContent === label)!.querySelector("input")!;
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(el, value);
    el.dispatchEvent(new Event("input", { bubbles: true }));
  });
  put("Minutes apart", "0");
  put("Minutes apart", "20");
  put("Not before", "9:30");
  put("Not after", "18:00");
  expect(main()).toContain("Every 20 minutes, from 09:30 to 18:00");
  put("Not after", "");
  await click("Save");
  const saved = call.mock.calls.find(([m]) => m === "save_skill")![1] as { sk: { schedule: { preset: unknown } } };
  expect(saved.sk.schedule.preset).toEqual({ kind: "often", minutes: 20, from: { hour: 9, minute: 30 } });
});

it("makes one and says what it lacks", async () => {
  const call = calls();
  await click("New automation");
  await click("Every week");
  await click("Save");
  expect(main()).toContain("Give it a name.");
  type("name", "Проверка");
  type("prompt", "look at {{what}}");
  await click("Save");
  expect(main()).toContain("Choose which.");
  type("project", "relay");
  await click("Save");
  expect(document.activeElement?.getAttribute("data-field")).toBe("what");
  type("what", "logs");
  expect(call.mock.calls.some(([m]) => m === "save_skill")).toBe(false);
  await click("Save");
  expect(call).toHaveBeenCalledWith("save_skill", { sk: expect.objectContaining({
    name: "Проверка", workspaceId: "relay", works: false, schedule: { preset: { kind: "weekly", weekday: 1, hour: 9, minute: 0 }, defaults: { what: "logs" }, enabled: true },
  }) });
  expect(page.querySelector(".title")!.textContent).toBe("Проверка");
  await click("Pause");
  expect(main()).toContain("but it is paused");
});

it("removes one after asking, and keeps its record", async () => {
  await click("Release notes");
  await click("Remove this automation");
  await click("Remove Release notes");
  expect(page.querySelectorAll(".automations-list > li")).toHaveLength(3);
  expect([...page.querySelectorAll(".automations-of")].map((e) => e.textContent)).toContain("Release notes");
});

it("is given to an agent, which is told of it where agents are kept", async () => {
  await host.call("save_profile", { profile: { id: "", name: "Night shift", runtime: "claude", endpoint: null, model: "haiku", permissions: "edits", env: [], credential: null } });
  await click("Overview");
  await click("Automations");
  await click("Tidy up the dependencies");
  await wait(200);
  type("agent", [...page.querySelectorAll<HTMLOptionElement>('[data-field="agent"] option')].find((o) => o.textContent === "Night shift")!.value);
  await click("Save");
  await wait(200);
  await click("All automations");
  await wait(200);
  expect(main()).toContain("harbor · Night shift");
  await click("Settings of harbor");
  await wait(400);
  expect(main()).toMatch(/Runs Tidy up the dependencies, next \S+/);
});
