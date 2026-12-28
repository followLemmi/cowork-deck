// @vitest-environment jsdom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { App } from "../../src/next/App";
import { Deck } from "../../src/next/deck";
import { fakeHost } from "../../src/next/fake-host";
import { sessionsOf, wentOn, type Known, type Listed } from "../../src/next/model";

let root: Root;
let page: HTMLElement;
let called: [string, Record<string, unknown> | undefined][];

const wait = (ms: number) => act(() => vi.advanceTimersByTimeAsync(ms));
async function open(flags: string, change?: (method: string, answer: unknown) => unknown) {
  root = createRoot(page);
  const host = fakeHost(new URLSearchParams(flags));
  const call = host.call.bind(host);
  host.call = (async (method: string, params?: Record<string, unknown>) => {
    called.push([method, params]);
    const answer = await call(method, params);
    return change ? change(method, answer) : answer;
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
  page = document.body.appendChild(document.createElement("div"));
});
afterEach(() => {
  act(() => root.unmount());
  page.remove();
  vi.useRealTimers();
});
const row = (text: string) => [...page.querySelectorAll<HTMLElement>(".sidebar .row")].find((r) => r.textContent!.includes(text));
const press = async (el: HTMLElement) => { act(() => el.click()); await wait(200); };

it("shows a conversation of another computer with its project, and goes on with it here", async () => {
  await open("sync");
  const one = row("Why refunds are sent twice")!;
  expect(one.closest("section")!.getAttribute("aria-label")).toBe("relay");
  expect(one.querySelector('[title="On travel-laptop"]')).not.toBeNull();
  await press(one);
  expect(page.querySelector(".bar")!.textContent).toContain("On travel-laptop");
  expect(page.querySelector(".feed")!.textContent).toContain("Support says some refunds are sent twice");
  expect(page.querySelector(".bar .session-name"), "it is renamed where it is held").toBeNull();

  const area = page.querySelector<HTMLTextAreaElement>(".composer textarea")!;
  act(() => {
    Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value")!.set!.call(area, "Fix it then");
    area.dispatchEvent(new Event("input", { bubbles: true }));
  });
  act(() => { area.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true })); });
  await wait(300);
  expect(called.find(([m]) => m === "go_on")?.[1]).toEqual({ session: "t1", text: "Fix it then", files: [] });
  const feed = page.querySelector(".feed")!.textContent!;
  expect(feed).toContain("Support says some refunds are sent twice");
  expect(feed).toContain("From here on it is on this computer");
  expect(feed).toContain("Fix it then");
  expect([...page.querySelectorAll(".sidebar .row")].filter((r) => r.textContent!.includes("Why refunds are sent twice"))).toHaveLength(1);
  expect(row("Why refunds are sent twice")!.querySelector('[title="On travel-laptop"]')).toBeNull();
});

it("says of a task that its changes are there, and of a project without a folder where to begin", async () => {
  await open("sync", (method, answer) => (method === "list_workspaces" ? (answer as { id: string; path: string }[]).map((w) => (w.id === "relay" ? { ...w, path: "" } : w)) : answer));
  await press(row("Round prices the same everywhere")!);
  expect(page.querySelector(".dock .how")!.textContent).toContain("still at it on travel-laptop");
  expect(page.querySelector(".dock .how")!.textContent).toContain("The changes it made are on travel-laptop");
  await press(row("Why refunds are sent twice")!);
  expect(page.querySelector(".composer")).toBeNull();
  await press([...page.querySelectorAll<HTMLElement>(".dock button")].find((b) => b.textContent === "Choose its folder")!);
  expect(row("Choose its folder here")!.getAttribute("aria-current")).toBe("true");
});

it("leaves one that went on elsewhere to that one, unless something is to be done here", () => {
  const chat = (session: string, more: Partial<Listed> = {}): Listed => ({ session, title: session, workspaceId: null, cwd: "", startedMs: 1, state: "done", ...more });
  const to = (session: string) => ({ goneOn: { session, machine: "laptop" } });
  const known = {
    workspaces: [], sessions: [], placed: [], titles: {}, goals: [], tasks: [],
    chats: [chat("a", to("b")), chat("b", to("c")), chat("d", { ...to("e"), state: "waitingInput" }), chat("f", { ...to("g"), task: "t" })],
  } as Known;
  expect(sessionsOf(known).map((s) => s.id)).toEqual(["d", "f"]);
  expect(wentOn(known, "a")).toBe("c");
  expect(wentOn(known, "f")).toBe("f");
});
