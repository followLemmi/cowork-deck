// @vitest-environment jsdom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { App } from "../../src/next/App";
import { Deck } from "../../src/next/deck";
import { fakeHost } from "../../src/next/fake-host";
import { cannot, ordered, statusOf, type OpenPull } from "../../src/next/pulls";

let root: Root;
let page: HTMLElement;
let called: [string, Record<string, unknown> | undefined][];
let refuse: string | null;

const wait = (ms: number) => act(() => vi.advanceTimersByTimeAsync(ms));
async function open(flags = "github") {
  root = createRoot(page);
  const host = fakeHost(new URLSearchParams(flags));
  const call = host.call.bind(host);
  host.call = (async (method: string, params?: Record<string, unknown>) => {
    called.push([method, params]);
    if (method === refuse) throw { code: "failed", message: "GitHub is not there" };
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
  refuse = null;
  page = document.body.appendChild(document.createElement("div"));
});
afterEach(() => {
  act(() => root.unmount());
  page.remove();
  vi.useRealTimers();
});

const button = (text: string) => {
  const all = [...page.querySelectorAll("button")];
  return all.find((b) => b.textContent === text || b.ariaLabel === text) ?? all.find((b) => b.textContent?.includes(text));
};
const click = async (text: string) => {
  const found = button(text);
  if (!found) throw new Error(`no button ${text}`);
  act(() => found.click());
  await wait(50);
};
const main = () => page.querySelector("main")!.textContent!;
const last = (method: string) => [...called].reverse().find(([m]) => m === method)?.[1];
const count = (method: string) => called.filter(([m]) => m === method).length;

it("is there only where a project is from GitHub", async () => {
  await open("");
  expect(button("Pull requests")).toBeUndefined();
});

it("lists what needs something first and drafts last", async () => {
  await open();
  await click("Pull requests");
  const names = [...page.querySelectorAll(".pulls .name")].map((n) => n.textContent);
  expect(names.slice(0, 2)).toEqual(["Move the parser to its own crate", "Say what a refund costs"]);
  expect(names[names.length - 1]).toBe("Try a darker dark theme");
  expect(main()).toContain("1 of 6 checks failed");
});

it("asks again sooner while checks run, and not at all once one looks elsewhere", async () => {
  await open();
  await click("Pull requests");
  const once = count("pr_list");
  await wait(16_000);
  expect(count("pr_list")).toBeGreaterThan(once);
  await click("Overview");
  const then = count("pr_list");
  await wait(120_000);
  expect(count("pr_list")).toBe(then);
});

it("merges what was looked at, only after a second press", async () => {
  await open();
  await click("Pull requests");
  await click("Number the notes of one import");
  expect(main()).toContain("kept no order of their own");
  expect(main()).toContain("keep the order of their file");
  await click("Merge");
  expect(count("pr_merge")).toBe(0);
  await click("Squash");
  await click("Merge #231 into main");
  expect(last("pr_merge")).toEqual({ workspaceId: "relay", number: 231, strategy: "squash", headOid: "231".padEnd(40, "a"), deleteBranch: true });
  expect(page.querySelector(".pulls-stands")?.textContent).toBe("Merged");
  expect(button("Merge")).toBeUndefined();
});

it("says why one cannot be merged, and never offers to delete another's branch", async () => {
  await open();
  await click("Pull requests");
  await click("Say what a refund costs");
  expect(button("Merge")!.disabled).toBe(true);
  expect(page.querySelector(".pulls-stands")?.textContent).toContain("It needs main merged into it first");
});

it("keeps what it had when GitHub does not answer", async () => {
  await open();
  await click("Pull requests");
  refuse = "pr_list";
  await wait(16_000);
  expect(page.querySelector('.pulls [role="alert"]')?.textContent).toBe("GitHub is not there");
  expect(main()).toContain("Number the notes of one import");
});

it("begins a session about one with the words ready", async () => {
  await open();
  await click("Pull requests");
  await click("Number the notes of one import");
  await click("Ask about it");
  expect(page.querySelector<HTMLTextAreaElement>('textarea[aria-label="Message"]')?.value).toContain("gh pr diff 231");
  expect(main()).toContain("What do you want done?");
});

it("fetches the lines of a long file when asked", async () => {
  await open();
  await click("Pull requests");
  await click("Number the notes of one import");
  await click("long.test.ts");
  expect(main()).toContain("It has 3,120 lines.");
  await click("Show them");
  expect(last("pr_file_patch")).toEqual({ workspaceId: "relay", number: 231, fileIndex: 3 });
  expect(main()).toContain("keeps the order");
});

it("does not call one ready that is not", () => {
  const p = { isDraft: false, mergeable: "MERGEABLE", mergeStateStatus: "CLEAN", checks: { kind: "none" }, reviewDecision: null, baseRefName: "dev" } as OpenPull;
  expect([cannot(p), statusOf(p)]).toEqual([null, "finished"]);
  expect(statusOf({ ...p, mergeStateStatus: "BLOCKED" })).toBe("inReview");
  // #114: a date that cannot be read is an old one, and the order stays an order.
  const of = (number: number, updatedAt: string) => ({ ...p, number, updatedAt });
  expect(ordered([of(1, "?"), of(2, "2026-01-01T00:00:00Z"), of(3, "?"), of(4, "2026-02-01T00:00:00Z")]).map((o) => o.number)).toEqual([4, 2, 1, 3]);
  expect(cannot({ ...p, mergeable: "UNKNOWN" })).toContain("still working out");
});
