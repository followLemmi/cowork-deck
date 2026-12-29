// @vitest-environment jsdom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { standing, type ActionRecord, type Round } from "../../src/next/actions";
import { App } from "../../src/next/App";
import { Deck } from "../../src/next/deck";
import { fakeHost } from "../../src/next/fake-host";

let root: Root;
let page: HTMLElement;
let called: [string, Record<string, unknown> | undefined][];
let gone: boolean;

const wait = (ms: number) => act(() => vi.advanceTimersByTimeAsync(ms));
const part = () => page.querySelector<HTMLElement>('[aria-labelledby="actions"]')!;
const button = (name: string, within: ParentNode = page) => {
  const all = [...within.querySelectorAll("button")];
  return all.find((b) => (b.getAttribute("aria-label") ?? b.textContent) === name) ?? all.find((b) => b.textContent!.includes(name))!;
};
const press = async (name: string, within?: ParentNode) => { act(() => button(name, within).click()); await wait(200); };
const fill = (at: string, value: string) => act(() => {
  const field = part().querySelector<HTMLInputElement>(`input[placeholder="${at}"]`)!;
  Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(field, value);
  field.dispatchEvent(new Event("input", { bubbles: true }));
});
const find = async (text: string) => {
  act(() => { window.dispatchEvent(new KeyboardEvent("keydown", { code: "KeyK", ctrlKey: true, bubbles: true })); });
  act(() => {
    const field = page.querySelector<HTMLInputElement>(".finder input")!;
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(field, text);
    field.dispatchEvent(new Event("input", { bubbles: true }));
  });
  await wait(50);
};

async function open() {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  vi.useFakeTimers();
  localStorage.clear();
  called = [];
  page = document.body.appendChild(document.createElement("div"));
  root = createRoot(page);
  const host = fakeHost(new URLSearchParams());
  const call = host.call.bind(host);
  host.call = (async (method: string, params?: Record<string, unknown>) => {
    called.push([method, params]);
    if (gone && method.endsWith("_actions")) throw { code: "unknown-method", message: "there is no method" };
    return call(method, params);
  }) as typeof host.call;
  const deck = new Deck(host);
  act(() => root.render(<App deck={deck} />));
  await act(async () => { void deck.connect(); await vi.advanceTimersByTimeAsync(600); });
}
beforeEach(async () => { gone = false; await open(); });
afterEach(() => { act(() => root.unmount()); page.remove(); vi.useRealTimers(); });

const settings = async () => { await find("settings of harbor"); act(() => page.querySelector<HTMLElement>('.finder [aria-selected="true"]')!.click()); await wait(300); };

it("runs one in every copy, and says how it goes and went", async () => {
  await settings();
  expect(part().textContent).toContain("1 of 4 failed");
  await press("Run Lint");
  expect(called).toContainEqual(["run_action", { workspaceId: "harbor", id: "lint", folders: null }]);
  expect(part().textContent).toContain("0 of 4 done");
  expect(part().querySelectorAll(".action-place")).toHaveLength(4);
  await wait(10_000);
  expect(part().textContent).toContain("Done in all 4");
});

it("shows what a place that failed printed, and runs it there alone", async () => {
  await settings();
  await press("npm run lint", part());
  expect(part().querySelector(".action-tail")?.textContent).toContain("assigned but never used");
  await press("Run in Guest checkout");
  expect(called.find(([m]) => m === "run_action")?.[1]).toEqual({ workspaceId: "harbor", id: "lint", folders: ["/home/me/code/harbor-guest-checkout"] });
  await wait(5000);
  expect(part().textContent).toContain("Done");
});

it("stops one, adds one, and takes one off", async () => {
  await settings();
  await press("Run Lint");
  await press("Stop", part());
  expect(part().textContent).toMatch(/Stopped|stopped/);
  await press("Add an action");
  expect(button("Save", part()).disabled).toBe(true);
  fill("Install packages", " Types ");
  fill("npm ci", "npx tsc");
  await press("Save", part());
  expect(called.find(([m]) => m === "save_actions")![1]!.actions).toHaveLength(4);
  expect(part().textContent).toContain("npx tsc");
  await press("Change Types");
  await press("Remove", part());
  expect(part().textContent).not.toContain("npx tsc");
});

it("is found by its name from anywhere", async () => {
  await find("run install");
  const first = page.querySelector<HTMLElement>('.finder [aria-selected="true"]')!;
  expect(first.textContent).toBe("Run Install packagesharbor");
  act(() => first.click());
  await wait(200);
  expect(called).toContainEqual(["run_action", { workspaceId: "harbor", id: "install", folders: null }]);
  expect(part().textContent).toContain("of 4 done");
});

it("is not there with a service that does not know of it", async () => {
  act(() => root.unmount());
  page.remove();
  gone = true;
  await open();
  await settings();
  expect(page.querySelector(".recipe")).not.toBeNull();
  expect(part()).toBeNull();
});

it("says how it went in one line", () => {
  const of = (went: ActionRecord["went"][], endedMs: number | null = 1): Round => ({ command: "x", startedMs: 0, endedMs, records: went.map((w, n) => ({ folder: `${n}`, name: null, went: w, ms: 0, tail: "" })) });
  const says = (r: Round) => standing(r).says;
  expect(says(of(["ok", "failed", "running"], null))).toBe("2 of 3 done, 1 failed");
  expect(says(of(["running"], null))).toBe("Running");
  expect([says(of(["ok"])), says(of(["ok", "ok"])), says(of(["failed"])), says(of(["failed", "failed"]))]).toEqual(["Done", "Done in all 2", "Failed", "Failed in all 2"]);
  expect(says(of(["ok", "failed", "stopped"]))).toBe("1 of 3 failed");
  expect(says(of(["ok", "stopped"]))).toBe("1 of 2 stopped");
});
