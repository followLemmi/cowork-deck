// @vitest-environment jsdom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { Root as Window } from "../../src/next/Root";
import { fakeHost } from "../../src/next/fake-host";

let page: HTMLElement;
let root: Root;
let called: [string, Record<string, unknown> | undefined][];
let refuse: string | null;
const wait = (ms: number) => act(async () => { await vi.advanceTimersByTimeAsync(ms); });
const calls = (method: string) => called.filter(([m]) => m === method).map(([, p]) => p);

beforeEach(async () => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  vi.useFakeTimers();
  localStorage.clear();
  called = [];
  refuse = null;
  page = document.body.appendChild(document.createElement("div"));
  root = createRoot(page);
  const host = fakeHost(new URLSearchParams("older"));
  const call = host.call.bind(host);
  host.call = (async (method: string, params?: Record<string, unknown>) => {
    called.push([method, params]);
    if (method === refuse) throw { code: "failed", message: "the disk is full" };
    return call(method, params);
  }) as typeof host.call;
  act(() => root.render(<Window hostFor={() => host} />));
  await wait(600);
});
afterEach(() => {
  act(() => root.unmount());
  page.remove();
  vi.useRealTimers();
});

const click = async (el: Element | null | undefined) => { act(() => (el as HTMLElement).click()); await wait(50); };
const button = (text: string) => [...page.querySelectorAll("button")].find((b) => b.textContent === text || b.ariaLabel === text);
const part = () => page.querySelector('[aria-label="From the terminal window"]');

it("goes on with a session of the terminal window, and shows what was said in it", async () => {
  expect(part()!.querySelectorAll("li").length).toBe(2);
  await click(button("Go on with Why does the search miss the last note"));
  expect(page.querySelector(".session.chat")!.textContent).toContain("goes on here");
  expect(page.querySelector(".session .bar h2")!.textContent).toBe("Why does the search miss the last note");
  await click([...page.querySelectorAll(".sidebar .row")].find((r) => r.textContent!.startsWith("Overview")));
  expect(part()!.querySelectorAll("li").length).toBe(1);
});

it("takes one off the list, and says why one could not go on", async () => {
  refuse = "take_older";
  await click(button("Go on with Try the new linter"));
  expect(part()!.querySelector("[role=alert]")!.textContent).toBe("the disk is full");
  await click(button("Take Try the new linter off the list"));
  expect(calls("leave_older")).toEqual([{ session: "o2" }]);
  expect(part()!.querySelectorAll("li").length).toBe(1);
});
