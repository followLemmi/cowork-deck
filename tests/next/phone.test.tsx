// @vitest-environment jsdom
import { act } from "react";
import { createRoot, type Root as ReactRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { fakeHost } from "../../src/next/fake-host";
import type { Host, PhoneSide } from "../../src/next/host";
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

it("comes back from an agent to the session that started it", async () => {
  await open("pool");
  await tab("Sessions");
  await line("Everything for the shop");
  await click(page.querySelector(".pool-line"));
  await click(among(".team button", "Remember the address between orders"));
  expect(heading()).toContain("Remember the address");
  // To the agents, where it was opened, and only then to the conversation.
  await back();
  expect(heading()).toContain("Everything for the shop");
  expect(page.querySelector(".whole-work .team")).not.toBeNull();
  await back();
  expect(page.querySelector(".p-over .feed")).not.toBeNull();
  await back();
  expect(away()).toBe(true);
});

it("says of an agent only which model it is, where there is little room", async () => {
  await open();
  await tab("More");
  await line("Agents");
  const by = [...page.querySelectorAll(".agents .by")].map((e) => e.textContent!);
  expect(by.some((t) => t.includes("Sonnet"))).toBe(true);
  expect(by.filter((t) => t.includes("Sonnet") && t.includes("Claude Code"))).toEqual([]);
  expect([...page.querySelectorAll(".agents .step")].filter((e) => /:\s*$/.test(e.textContent!))).toEqual([]);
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
  expect(among(".bar .button", "Delete this session")).toBeUndefined();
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

it("is a client of its own: machines by their names, no browser, and one that is on to begin with", async () => {
  const [HOME, WORK] = ["5e7a0c".padEnd(64, "0"), "b".repeat(64)];
  const machines = [{ id: WORK, name: "work", pairedMs: 1 }, { id: HOME, name: "home", pairedMs: 2 }];
  let told: "on" | "off" = "off";
  let go: ((machine: string, session: string) => void) | undefined;
  const phone: PhoneSide = {
    build: "today", machines: () => machines, watch: () => () => {}, pair: async () => machines[0], forget: async () => {},
    told: async () => told, tell: async (on) => { told = on ? "on" : "off"; }, ear: () => { throw new Error("nobody dictates"); }, wanted: (to) => { go = to; return () => {}; },
  };
  const hosts = new Map<string | null, Host>();
  const hostFor = (machine: string | null): Host => {
    if (!hosts.has(machine)) {
      const inner = fakeHost(new URLSearchParams(), machine);
      hosts.set(machine, {
        ...inner, phone,
        attach: machine === null ? () => Promise.reject({ kind: "unreachable", message: "No answer." }) : inner.attach,
        call: <T,>(method: string, params?: Record<string, unknown>) =>
          method === "this_device" ? Promise.resolve({ id: WORK, name: "work" } as T) : method === "list_hosts" ? Promise.resolve([machines[1]] as T)
          : method === "list_devices" ? Promise.resolve([] as T) : inner.call<T>(method, params),
      });
    }
    return hosts.get(machine)!;
  };
  act(() => root.render(<Root hostFor={hostFor} />));
  await wait();
  await wait();
  // `work` is off, so `home` is what is shown.
  expect(page.querySelector(".phone")).not.toBeNull();
  expect(page.textContent).not.toContain("This machine");
  const press = async (name: string) => {
    const b = [...page.querySelectorAll("button")].find((b) => b.textContent === name || b.ariaLabel === name);
    if (!b) throw new Error(`no ${name}`);
    act(() => b.click());
    await wait();
  };
  await press("More");
  await press("Machines");
  expect([...page.querySelectorAll(".machines .list .name")].map((n) => n.textContent)).toEqual(["work", "home"]);
  await press("Back");
  await press("Settings");
  expect(page.querySelector(".settings")!.textContent).toContain("So that you hear of a question while Cowork is closed");
  await press("Turn on");
  expect(page.querySelector(".settings")!.textContent).toContain("Also while Cowork is closed");
  // Whose trackers and plans it shows is said, and what is of a machine is on that one's page.
  expect(page.querySelector('[aria-label="Your own things"] [aria-pressed="true"]')!.textContent).toBe("homeShown here");
  expect(page.querySelector('[aria-label="This phone"]')).not.toBeNull();
  expect(page.querySelector(".settings")!.textContent).not.toContain("Where everything is kept");
  act(() => go!(WORK, "s1"));
  await wait();
  expect(page.querySelector("main h1")!.textContent).toBe("work cannot be reached");
  await press("Back to the overview");
  expect(page.querySelector(".phone")).not.toBeNull();
});

it("reaches the end of the screen where iOS says that it is shorter, and not under the keyboard", async () => {
  const view = Object.assign(new EventTarget(), { height: 873, offsetTop: 0 });
  vi.stubGlobal("visualViewport", view);
  vi.stubGlobal("innerWidth", 430);
  vi.stubGlobal("innerHeight", 873);
  vi.stubGlobal("screen", { width: 430, height: 932 });
  const tall = () => document.documentElement.style.getPropertyValue("--view");
  await open();
  expect(tall()).toBe("873px");
  Object.defineProperty(navigator, "standalone", { configurable: true, value: true });
  try {
    view.dispatchEvent(new Event("resize"));
    expect(tall()).toBe("932px");
    view.height = 540;
    view.dispatchEvent(new Event("resize"));
    expect(tall()).toBe("540px");
  } finally {
    delete (navigator as { standalone?: boolean }).standalone;
  }
});

it("has the questions of sessions in the pile, and their work in place of the conversation", async () => {
  await open("pool");
  const waiting = () => Number(page.querySelector(".p-tabs em")!.textContent);
  const before = waiting();
  for (let i = 0; i < 12 && !among(".wants h4", "How long is an address remembered?"); i++) await click(among(".wants .later", "Later"));
  await click(among(".wants button", "For ever"));
  expect(waiting()).toBe(before - 1);
  await line("Everything for the shop this week");
  // The conversation stands at its end, and what is opened over it begins at its top.
  const talk = page.querySelector(".chat .page.scroll")!;
  talk.scrollTop = 400;
  await click(page.querySelector(".pool-line"));
  expect(page.querySelector(".whole-work .team")).not.toBeNull();
  expect(page.querySelector(".chat .page.scroll")).not.toBe(talk);
  expect(page.querySelector(".whole-work")!.scrollTop).toBe(0);
  expect(page.querySelector(".p-over .feed")).toBeNull();
  await back();
  expect(page.querySelector(".p-over .feed")).not.toBeNull();
  expect(away()).toBe(false);
});
