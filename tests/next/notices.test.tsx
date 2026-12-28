// @vitest-environment jsdom
import { act } from "react";
import { createRoot, type Root as ReactRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { Heard, Host } from "../../src/next/host";
import type { Session } from "../../src/next/model";
import { news } from "../../src/next/notices";
import { Root } from "../../src/next/Root";

const SERVER = "5e7a0c".padEnd(64, "0");

/** A daemon with one chat, whose state the test sets. */
function daemon(chat: string, machine: string | null, told: [string, string][], click: { does: boolean }) {
  const it = { state: "working", tell: (_: Heard) => {} , level: "all" };
  const listed = () => ({ session: chat, title: `Chat ${chat}`, workspaceId: "w", cwd: "/w", startedMs: 1, state: it.state, task: null, agent: null });
  const answers: Record<string, () => unknown> = {
    list_workspaces: () => [{ id: "w", name: machine ? "deploy" : "relay", color: "#fff", path: "/w" }],
    list_sessions: () => ({ you: "c", sessions: [] }), load_layout: () => [], list_conversations: () => [listed()],
    list_tasks: () => [], list_goals: () => [], list_heavy: () => [], read_machine: () => null,
    this_device: () => ({ id: "d", name: "workstation" }), list_devices: () => [],
    list_hosts: () => [{ id: SERVER, name: "build-server", pairedMs: 1 }],
    read_notices: () => ({ level: it.level }),
  };
  const host = {
    attach: async (heard: (h: Heard) => void) => { it.tell = heard; return { version: "1", outdated: false }; },
    call: async (method: string, params: { level?: string } = {}) => {
      if (method === "save_notices") return { level: (it.level = params.level!) };
      if (!answers[method]) throw { code: "unknown-method", message: method };
      return answers[method]();
    },
    zoom: () => {},
    badge: () => {},
    notify: async (title: string, body: string) => { told.push([title, body]); return click.does; },
    open() {}, forward: async (p: number) => p, unforward: async () => {},
  } as unknown as Host;
  const now = (state: string) => {
    it.state = state;
    it.tell({ kind: "event", event: "session://state", data: { session: chat, state } });
  };
  return { host, now, it };
}

let root: ReactRoot;
let page: HTMLElement;
let told: [string, string][];
let click: { does: boolean };
let here: ReturnType<typeof daemon>;
let there: ReturnType<typeof daemon>;
const wait = (ms: number) => act(() => vi.advanceTimersByTimeAsync(ms));

beforeEach(async () => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  vi.useFakeTimers();
  localStorage.clear();
  told = [];
  click = { does: false };
  here = daemon("a", null, told, click);
  there = daemon("b", SERVER, told, click);
  vi.spyOn(document, "hasFocus").mockReturnValue(true);
  page = document.body.appendChild(document.createElement("div"));
  root = createRoot(page);
  act(() => root.render(<Root hostFor={(machine) => (machine ? there : here).host} />));
  await wait(100);
});
afterEach(() => {
  act(() => root.unmount());
  page.remove();
  vi.restoreAllMocks();
  vi.useRealTimers();
});
const on = () => page.querySelector(".sidebar .row[aria-current]")?.textContent;

it("tells of what needs a person, unless it is on the screen or was seen to at once", async () => {
  await wait(5000);
  expect(told).toEqual([]);
  act(() => here.now("waitingInput"));
  await wait(500);
  act(() => here.now("working"));
  await wait(5000);
  expect(told).toEqual([]);
  act(() => here.now("waitingInput"));
  await wait(5000);
  expect(told).toEqual([["Chat a", "Needs your answer · relay"]]);

  act(() => [...page.querySelectorAll<HTMLElement>(".sidebar .row")].find((r) => r.textContent?.includes("Chat a"))!.click());
  act(() => here.now("working"));
  await wait(100);
  act(() => here.now("done"));
  await wait(5000);
  expect(told).toHaveLength(1);
  vi.mocked(document.hasFocus).mockReturnValue(false);
  act(() => here.now("working"));
  await wait(100);
  act(() => here.now("done"));
  await wait(5000);
  expect(told[1]).toEqual(["Chat a", "Finished · relay"]);
});

it("tells of another machine too, and a click goes there", async () => {
  const pick = page.querySelector<HTMLSelectElement>('select[aria-label="Machine"]')!;
  act(() => { pick.value = SERVER; pick.dispatchEvent(new Event("change", { bubbles: true })); });
  await wait(100);
  act(() => { const back = page.querySelector<HTMLSelectElement>('select[aria-label="Machine"]')!; back.value = ""; back.dispatchEvent(new Event("change", { bubbles: true })); });
  await wait(100);
  expect(on()).toBe("Overview");
  click.does = true;
  act(() => there.now("waitingInput"));
  await wait(5000);
  expect(told).toEqual([["Chat b", "Needs your answer · deploy on build-server"]]);
  expect(page.querySelector<HTMLSelectElement>('select[aria-label="Machine"]')!.value).toBe(SERVER);
  expect(on()).toContain("Chat b");
});

it("keeps to what was chosen in the settings", async () => {
  const press = (text: string) => act(() => [...page.querySelectorAll("button")].find((b) => b.textContent === text || b.ariaLabel === text)!.click());
  press("Settings");
  press("Nothing");
  await wait(10);
  expect(here.it.level).toBe("none");
  act(() => here.now("waitingInput"));
  await wait(5000);
  expect(told).toEqual([]);
});

it("knows what is news", () => {
  const s = (status: Session["status"], agent: number | null = null) => ({ status, agent }) as Session;
  expect(news("working", s("finished"), "all")).toBe("Finished");
  expect(news("working", s("inReview"), "all")).toBe("Finished");
  expect(news("needsYou", s("finished"), "all")).toBeNull();
  expect(news("working", s("finished", 2), "all")).toBeNull();
  expect(news("working", { ...s("failed"), review: true }, "all")).toBeNull();
  expect(news("working", s("needsYou", 2), "needed")).toBe("Needs your answer");
  expect(news("working", s("finished"), "needed")).toBeNull();
  expect(news("failed", s("failed"), "all")).toBeNull();
  expect(news(undefined, s("failed"), "all")).toBe("Stopped with an error");
});
