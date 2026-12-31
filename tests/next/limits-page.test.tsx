// @vitest-environment jsdom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { App } from "../../src/next/App";
import { Deck } from "../../src/next/deck";
import { fakeHost } from "../../src/next/fake-host";
import type { LimitWindow } from "../../src/next/model";
import { shortName } from "../../src/next/Usage";

let root: Root;
let page: HTMLElement;

beforeEach(() => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  vi.useFakeTimers();
  localStorage.clear();
  page = document.body.appendChild(document.createElement("div"));
  root = createRoot(page);
});
afterEach(() => {
  act(() => root.unmount());
  page.remove();
  vi.useRealTimers();
});

const wait = (ms: number) => act(() => vi.advanceTimersByTimeAsync(ms));
const open = async () => {
  const deck = new Deck(fakeHost(new URLSearchParams()));
  act(() => root.render(<App deck={deck} />));
  await act(async () => {
    void deck.connect();
    await vi.advanceTimersByTimeAsync(400);
  });
};
const lines = () => [...page.querySelectorAll<HTMLElement>("aside .quota")];
const cells = (line: HTMLElement) => [...line.querySelectorAll(".limit")].map((c) => [...c.querySelectorAll(":scope > span:not(.progress)")].map((s) => s.textContent).join(" "));
// React makes its enter of an over.
const point = (at: HTMLElement, type: "pointerover" | "pointerout") => act(() => { at.dispatchEvent(new Event(type, { bubbles: true })); });
const tip = () => document.querySelector('[role="tooltip"]');

it("shows on a machine a line for each account, with the session, the week and the model with a week of its own", async () => {
  await open();
  expect(lines().map(cells)).toEqual([["Session 34%", "Weekly 78%", "Fable 12%"], ["5-hour 6%", "Weekly 93%"]]);
  expect(lines().map((l) => l.querySelector(".of")?.textContent)).toEqual(["Claude Code", "Codex"]);
  expect(page.querySelector("aside section[data-project] .quota")).toBeNull();
});

it("says whose limits they are when it is pointed at, and leads to all that is known", async () => {
  await open();
  point(lines()[0], "pointerover");
  await wait(100);
  expect(tip()).toBeNull();
  await wait(200);
  expect(tip()?.textContent).toContain("dev@example.com");
  expect(tip()?.textContent).toContain("Current week (Fable)");
  point(lines()[0], "pointerout");
  expect(tip()).toBeNull();

  act(() => lines()[0].click());
  await wait(50);
  const main = page.querySelector("main")!;
  expect(main.querySelector("h2")?.textContent).toBe("Limits");
  expect(main.textContent).toContain("dev@example.com");
  expect(main.querySelector('[aria-label="What was used, Last 24h"]')?.textContent).toContain("76%Start fresh when you switch tasksrun /clear");
  expect(main.querySelector('[aria-label="By project"]')?.textContent).toContain("tokens");
  act(() => [...main.querySelectorAll("button")].find((b) => b.textContent === "Codex")!.click());
  await wait(50);
  expect(main.querySelector('[aria-label="What Codex has left"]')?.textContent).toContain("Weekly limit93% used");
});

it("names a window by what tells it from the others", () => {
  const names = ["Current session", "Current week (all models)", "Current week (Opus)", "5-hour limit", "Weekly limit"].map((label) => shortName({ label } as LimitWindow));
  expect(names).toEqual(["Session", "Weekly", "Opus", "5-hour", "Weekly"]);
});
