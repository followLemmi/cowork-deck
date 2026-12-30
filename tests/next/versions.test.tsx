// @vitest-environment jsdom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { Deck } from "../../src/next/deck";
import type { Host } from "../../src/next/host";
import { AllVersions, BY_HAND, VersionsPart, type Machine, type Versions } from "../../src/next/Versions";

let root: Root;
let page: HTMLElement;

beforeEach(() => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  page = document.body.appendChild(document.createElement("div"));
  root = createRoot(page);
});
afterEach(() => {
  act(() => root.unmount());
  page.remove();
  vi.useRealTimers();
});

const has = (deck: Partial<Versions["deck"]> = {}, claude: Partial<Versions["agents"][number]> = {}): Versions => ({
  deck: { version: "0.8.0", latest: null, going: null, problem: null, ...deck },
  agents: [
    { id: "claude", name: "Claude Code", version: "2.1.354", latest: null, busy: false, problem: null, ...claude },
    { id: "codex", name: "Codex", version: null, latest: null, busy: false, problem: null },
  ],
});

/** A machine whose daemon answers with what `says` gives at the moment. */
async function machine(name: string, says: () => Versions) {
  const call = vi.fn(async (method: string) => {
    if (method === "read_updates") return says();
    if (["update_deck", "leave_update", "update_agent"].includes(method)) return null;
    throw { code: "unknown-method", message: method };
  });
  const deck = new Deck({ attach: async () => ({ version: "0.8.0", outdated: false }), call } as unknown as Host);
  await act(() => deck.connect());
  const asked = () => call.mock.calls.filter(([m]) => m !== "read_updates" && /update/.test(m)) as unknown[][];
  return { of: { machine: name === "here" ? null : name, name, deck } satisfies Machine, asked };
}
const show = (what: React.ReactNode) => act(async () => root.render(what));
const button = (name: string) => [...page.querySelectorAll("button")].find((b) => b.textContent === name);
const press = (name: string) => act(async () => button(name)!.click());

it("says what a machine has, and updates each of it there", async () => {
  const { of, asked } = await machine("box", () => has({ latest: "0.9.0" }, { latest: "2.1.358" }));
  await show(<VersionsPart of={of} own={false} />);
  expect(page.textContent).toContain("Codex");
  expect(page.textContent).toContain("Not installed");
  await press("Update to 2.1.358");
  await press("Update to 0.9.0");
  expect(asked()).toEqual([["update_agent", { id: "claude" }], ["update_deck", { now: false }]]);
});

it("waits for the agents at work, unless the person says otherwise", async () => {
  let is = has({ latest: "0.9.0", going: { to: "0.9.0", stage: "waiting" } });
  const { of, asked } = await machine("box", () => is);
  await show(<VersionsPart of={of} own={false} />);
  expect(page.textContent).toContain("It starts when no agent works");
  await press("Start it at once");
  await press("Not now");
  expect(asked()).toEqual([["update_deck", { now: true }], ["leave_update"]]);
  is = has({ latest: "0.9.0", problem: "Version 0.9.0 is not taken: it is not signed by the project." });
  await act(() => new Promise((r) => setTimeout(r, 2100)));
  expect(page.querySelector("[role=alert]")!.textContent).toContain("not signed by the project");
});

it("says what to run once where the release does not know how yet", async () => {
  const { of } = await machine("box", () => { throw { code: "unknown-method", message: "read_updates" }; });
  await show(<VersionsPart of={of} own={false} />);
  expect(page.textContent).toContain(BY_HAND);
});

it("updates all of them with one press, and leaves alone what is up to date", async () => {
  const box = await machine("box", () => has({ latest: "0.9.0" }, { latest: "2.1.358" }));
  const here = await machine("here", () => has({}, { latest: "2.1.358" }));
  const fine = await machine("fine", () => has());
  await show(<AllVersions list={[here.of, box.of, fine.of]} open={() => {}} />);
  expect(page.textContent).toContain("Cowork 0.9.0, Claude Code 2.1.358");
  expect(page.textContent).toContain("Up to date");
  await press("Update everything");
  expect(box.asked()).toEqual([["update_agent", { id: "claude" }], ["update_deck", { now: false }]]);
  expect(here.asked()).toEqual([["update_agent", { id: "claude" }]]);
  expect(fine.asked()).toEqual([]);
});
