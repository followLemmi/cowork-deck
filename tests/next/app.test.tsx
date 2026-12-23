// @vitest-environment jsdom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { App } from "../../src/next/App";
import { blurs } from "../../src/next/appearance";
import { Deck } from "../../src/next/deck";
import { fakeHost } from "../../src/next/fake-host";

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

async function open(ask = ""): Promise<void> {
  const deck = new Deck(fakeHost(new URLSearchParams(ask)));
  act(() => root.render(<App deck={deck} />));
  expect(page.textContent).toBe("Connecting");
  await act(async () => {
    void deck.connect();
    await vi.advanceTimersByTimeAsync(400);
  });
}

const button = (text: string) => {
  const found = [...page.querySelectorAll("button")].find((b) => b.textContent?.includes(text) || b.ariaLabel === text);
  if (!found) throw new Error(`no button ${text}`);
  return found;
};
const click = (text: string) => act(() => button(text).click());
const headings = () => [...page.querySelectorAll("main h3")].map((h) => h.textContent);

it("opens on what needs a person", async () => {
  await open();
  expect(headings()).toEqual(["Tests and builds1 running, 1 waiting", "Goals1", "Needs you5", "Failed2", "Working5", "In review1", "Finished8", "Idle2", "Planned2", "Done1", "Usage", "This machineTasks 3 of 3 · Chats 1 of 4 · 1 waiting for room"]);
  expect(page.querySelector(".count")?.textContent).toBe("7");
});

it("goes to a session and back", async () => {
  await open();
  click("Flaky timer in CI");
  expect(page.querySelector("main h2")?.textContent).toBe("Flaky timer in CI");
  expect(page.querySelector("main")?.textContent).toContain("Ended with code 101");
  expect(page.querySelectorAll("nav [aria-current]")).toHaveLength(1);
  click("Overview");
  expect(headings()).toHaveLength(12);
});

it("walks the list with the arrows, and stops at its ends", async () => {
  await open();
  const rows = [...page.querySelectorAll<HTMLElement>("nav .row")];
  const press = (key: string) => act(() => {
    document.activeElement!.dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true }));
  });
  rows[0].focus();
  press("ArrowUp");
  expect(document.activeElement).toBe(rows[0]);
  press("ArrowDown");
  press("ArrowDown");
  expect(document.activeElement).toBe(rows[2]);
});

it("says what to do about a connection that cannot be made", async () => {
  await open("fail=inUse");
  expect(page.querySelector("h1")?.textContent).toBe("cowork-deck is already open");
  expect(button("Try again")).toBeTruthy();
});

it("keeps everything in sight while a lost connection is made again", async () => {
  await open("lose");
  await act(() => vi.advanceTimersByTimeAsync(1500));
  expect(page.querySelector(".notice")?.textContent).toContain("Connection lost");
  expect(headings()).toHaveLength(12);
  await act(() => vi.advanceTimersByTimeAsync(2500));
  expect(page.querySelector(".notice")).toBeNull();
});

it("has the window look as chosen, and remembers it", async () => {
  await open();
  click("Appearance");
  click("Light");
  click("Solid");
  expect(document.documentElement.dataset).toMatchObject({ theme: "light", glass: "off" });
  expect(JSON.parse(localStorage.getItem("cowork.appearance")!)).toEqual({ theme: "light", glass: false });
  act(() => { document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape" })); });
  expect(page.querySelector(".menu")).toBeNull();
  expect(document.activeElement).toBe(button("Appearance"));
});

it("leaves out the blur where the engine smears what stands on the glass", () => {
  const webkit = "AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Safari/605.1.15";
  expect(blurs(`Mozilla/5.0 (X11; Linux x86_64) ${webkit}`)).toBe(false);
  expect(blurs(`Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) ${webkit}`)).toBe(true);
  expect(blurs("Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0.0.0 Safari/537.36")).toBe(true);
});
