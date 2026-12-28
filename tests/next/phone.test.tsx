// @vitest-environment jsdom
import { act } from "react";
import { createRoot, type Root as ReactRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { fakeHost } from "../../src/next/fake-host";
import { forget } from "../../src/next/Phone";
import { Root } from "../../src/next/Root";

let root: ReactRoot;
let page: HTMLElement;
/** What the screen answers to. */
let coarse = true;
const narrow = "(max-width: 760px) and (pointer: coarse)";

beforeEach(() => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  vi.useFakeTimers();
  localStorage.clear();
  forget();
  coarse = true;
  vi.stubGlobal("matchMedia", (query: string) => ({
    // Nothing moves, so that a page is there as soon as it is asked for.
    get matches() { return query === narrow ? coarse : query.includes("reduced-motion") || (query === "(pointer: coarse)" && coarse); },
    addEventListener() {}, removeEventListener() {},
  }));
  page = document.body.appendChild(document.createElement("div"));
  Object.defineProperty(HTMLElement.prototype, "clientWidth", { configurable: true, get: () => 390 });
  root = createRoot(page);
});
afterEach(() => {
  act(() => root.unmount());
  page.remove();
  vi.useRealTimers();
  vi.unstubAllGlobals();
  delete (HTMLElement.prototype as { clientWidth?: number }).clientWidth;
});

const wait = (ms = 600) => act(async () => { await vi.advanceTimersByTimeAsync(ms); });
async function open(ask = ""): Promise<void> {
  act(() => root.render(<Root hostFor={(machine) => fakeHost(new URLSearchParams(ask), machine)} />));
  await wait(1000);
}
const click = async (el: Element | null | undefined) => {
  if (!el) throw new Error("not there");
  act(() => (el as HTMLElement).click());
  await wait();
};
const among = (select: string, text: string) => [...page.querySelectorAll(select)].find((e) => e.textContent!.includes(text) || e.getAttribute("aria-label") === text);
const tab = (name: string) => click(among(".p-tabs button", name));
const line = (title: string) => click(among(".p-line", title));
const back = () => click(page.querySelector(".p-back button"));
const away = () => page.querySelector<HTMLElement>(".p-over")!.dataset.away !== undefined;
const heading = () => page.querySelector(".p-over .session .bar :is(h2, .session-name)")?.textContent;
const swipe = async (from: number, to: number) => {
  const at = (type: string, x: number) => Object.assign(new MouseEvent(type, { bubbles: true, clientX: x, clientY: 300 }), { isPrimary: true, pointerType: "touch" });
  act(() => {
    page.querySelector(".p-over .bar")!.dispatchEvent(at("pointerdown", from));
    for (const x of [(from + to) / 2, to]) window.dispatchEvent(at("pointermove", x));
    window.dispatchEvent(at("pointerup", to));
  });
  await wait();
};

it("is for fingers, and a window made narrow on a desk stays as it was", async () => {
  coarse = false;
  await open();
  expect(page.querySelector(".shell")).not.toBeNull();
  expect(page.querySelector(".phone")).toBeNull();
});

it("opens on what waits for the person, which is put off and answered there", async () => {
  await open();
  const top = () => page.querySelector(".wants-head b")!.textContent;
  const first = top();
  await click(among(".wants .later", "Later"));
  expect(top()).not.toBe(first);
  for (let i = 0; i < 4; i++) await click(among(".wants .later", "Later"));
  expect(top()).toBe(first);
  const waiting = page.querySelector(".p-tabs em")!.textContent;
  while (!among(".wants button", "Allow once")) await click(among(".wants .later", "Later"));
  await click(among(".wants button", "Allow once"));
  expect(Number(page.querySelector(".p-tabs em")!.textContent)).toBe(Number(waiting) - 1);
});

it("lists the sessions by project, of one machine or of all", async () => {
  await open();
  await tab("Sessions");
  const groups = () => [...page.querySelectorAll(".p-page h2")].map((h) => h.textContent);
  expect(groups()).toContain("relay · workstation");
  expect(groups().some((g) => g!.endsWith("build-server"))).toBe(true);
  await click(among(".p-chips button", "build-server"));
  expect(groups().every((g) => g!.endsWith("build-server"))).toBe(true);
});

it("opens a session of any machine, and comes back to the list it was opened from", async () => {
  await open();
  await tab("Sessions");
  await line("in deploy");
  expect(heading()).toContain("in deploy");
  await back();
  expect(away()).toBe(true);
  expect(page.querySelector(".p-tabs [aria-current]")!.textContent).toContain("Sessions");
  await line("Rename a customer everywhere");
  expect(heading()).toContain("Rename a customer everywhere");
});

it("goes to the next session with a finger, and out from the left edge", async () => {
  await open();
  await line("Flaky timer in CI");
  await swipe(300, 40);
  expect(heading()).toContain("What broke last night?");
  await swipe(60, 330);
  expect(heading()).toContain("Flaky timer in CI");
  // Not far enough to be meant.
  await swipe(300, 280);
  expect(heading()).toContain("Flaky timer in CI");
  await swipe(4, 320);
  expect(away()).toBe(true);
});

it("closes what a page has opened over itself before the page", async () => {
  await open("jira");
  await tab("More");
  await line("Work");
  await click(page.querySelector(".outline .what"));
  expect(page.querySelector(".jira-issue")).not.toBeNull();
  await back();
  expect(page.querySelector(".jira-issue")).toBeNull();
  expect(away()).toBe(false);
  await back();
  expect(away()).toBe(true);
  // The work is still kept behind, and has no say in the way back of another page.
  await line("Agents");
  await back();
  expect(away()).toBe(true);
});

it("has the actions of a session behind one button", async () => {
  await open();
  await tab("Sessions");
  await line("Why do we retry refunds");
  expect(among(".bar .button", "Delete this chat")).toBeUndefined();
  await click(page.querySelector(".acts > .button"));
  await click(among(".acts-of .button", "Rename"));
  expect(page.querySelector(".session-name.is-open input")).not.toBeNull();
});

it("shows one of those at work over the tree once it is chosen", async () => {
  await open();
  await tab("More");
  await line("Agents");
  expect(page.querySelector(".agents-page aside")).toBeNull();
  await click(page.querySelectorAll(".node")[1]);
  expect(page.querySelector(".agents-page aside h3")).not.toBeNull();
  await click(among(".agents-page aside button", "Done"));
  expect(page.querySelector(".agents-page aside")).toBeNull();
});
