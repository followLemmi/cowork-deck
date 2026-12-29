// @vitest-environment jsdom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { App } from "../../src/next/App";
import { Deck } from "../../src/next/deck";
import { fakeHost } from "../../src/next/fake-host";
import { ProjectPart } from "../../src/next/ProjectPart";

let root: Root;
let page: HTMLElement;
let deck: Deck;

const wait = (ms: number) => act(() => vi.advanceTimersByTimeAsync(ms));
const order = () => deck.read().known!.workspaces.map((w) => w.name);
const shown = () => [...page.querySelectorAll<HTMLElement>(".sidebar section[data-project]")];

beforeEach(async () => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  vi.useFakeTimers();
  localStorage.clear();
  page = document.body.appendChild(document.createElement("div"));
  root = createRoot(page);
  deck = new Deck(fakeHost(new URLSearchParams()));
  await act(async () => { void deck.connect(); await vi.advanceTimersByTimeAsync(600); });
});
afterEach(() => { act(() => root.unmount()); page.remove(); vi.useRealTimers(); });

/** Each is 100 high, one under the other. */
const lay = () => shown().forEach((s, n) => { s.getBoundingClientRect = () => new DOMRect(0, n * 100, 200, 100); });
const pointer = (type: string, y: number, at: EventTarget = window) => act(() => { at.dispatchEvent(new MouseEvent(type, { clientY: y, button: 0, bubbles: true })); });

it("carries a project to another place in the list, and Escape leaves it", async () => {
  act(() => root.render(<App deck={deck} />));
  await wait(300);
  const was = order();
  expect(shown().map((s) => s.getAttribute("aria-label"))).toEqual(was);
  lay();
  pointer("pointerdown", 10, shown()[0].querySelector("h2")!);
  pointer("pointermove", 260);
  expect(shown()[3].hasAttribute("data-before")).toBe(true);
  act(() => { window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape" })); });
  pointer("pointerup", 260);
  await wait(300);
  expect(order()).toEqual(was);

  pointer("pointerdown", 10, shown()[0].querySelector("h2")!);
  pointer("pointermove", 160);
  pointer("pointerup", 160);
  await wait(600);
  expect(order().slice(0, 3)).toEqual([was[1], was[0], was[2]]);
  expect(page.querySelector("[data-before], [data-after], [data-held]")).toBeNull();
});

it("a press on a project's own button carries nothing", async () => {
  act(() => root.render(<App deck={deck} />));
  await wait(300);
  const was = order();
  lay();
  pointer("pointerdown", 10, shown()[0].querySelector("h2 button")!);
  pointer("pointermove", 260);
  pointer("pointerup", 260);
  await wait(300);
  expect(order()).toEqual(was);
});

it("goes up and down by its settings, as far as there is a place", async () => {
  const was = order();
  const Page = () => <ProjectPart deck={deck} workspace={deck.read().known!.workspaces.find((w) => w.name === was[1])!} />;
  act(() => root.render(<Page />));
  await wait(300);
  const button = (name: string) => page.querySelector<HTMLButtonElement>(`[aria-label="Move ${was[1]} ${name}"]`)!;
  act(() => button("down").click());
  await wait(600);
  expect(order().slice(0, 3)).toEqual([was[0], was[2], was[1]]);
  act(() => button("up").click());
  await wait(600);
  act(() => button("up").click());
  await wait(600);
  expect(order()[0]).toBe(was[1]);
  expect(button("up").disabled).toBe(true);
});
