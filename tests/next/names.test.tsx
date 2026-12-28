// @vitest-environment jsdom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { App } from "../../src/next/App";
import { Deck } from "../../src/next/deck";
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
  const host = fakeHost(new URLSearchParams("github"));
  const call = host.call.bind(host);
  host.call = (async (method: string, params?: Record<string, unknown>) => {
    called.push([method, params]);
    if (method === refuse) throw { code: "failed", message: "the disk is full" };
    return call(method, params);
  }) as typeof host.call;
  const deck = new Deck(host);
  act(() => root.render(<App deck={deck} />));
  await act(async () => { void deck.connect(); await vi.advanceTimersByTimeAsync(600); });
});
afterEach(() => {
  act(() => root.unmount());
  page.remove();
  vi.useRealTimers();
});

const click = async (el: Element | null | undefined) => { act(() => (el as HTMLElement).click()); await wait(50); };
const button = (text: string) => [...page.querySelectorAll("button")].find((b) => b.textContent === text || b.ariaLabel === text);
const type = (el: Element, text: string) => act(() => {
  const proto = el instanceof HTMLSelectElement ? HTMLSelectElement.prototype : HTMLInputElement.prototype;
  Object.getOwnPropertyDescriptor(proto, "value")!.set!.call(el, text);
  el.dispatchEvent(new Event(el instanceof HTMLSelectElement ? "change" : "input", { bubbles: true }));
});
const press = (el: EventTarget, code: string) => act(() => { el.dispatchEvent(new KeyboardEvent("keydown", { code, key: code, bubbles: true, cancelable: true })); });
const submit = async (el: Element) => { act(() => { el.closest("form")!.dispatchEvent(new Event("submit", { bubbles: true, cancelable: true })); }); await wait(50); };

const field = () => page.querySelector<HTMLInputElement>('[aria-label="Name of the session"]');
const heading = () => page.querySelector(".session .bar h2")?.textContent;
const openRow = async (kind: string) => {
  for (const row of page.querySelectorAll<HTMLElement>("nav .row, aside .row, .sidebar .row")) {
    await click(row);
    if (page.querySelector(kind) && page.querySelector(".session-name")) return;
  }
  throw new Error(`no ${kind}`);
};

it("calls a session something else, here and in the list", async () => {
  await openRow(".session.chat");
  const was = heading()!;
  press(window, "F2");
  expect(field()!.value).toBe(was);
  type(field()!, "  Счета  за март ");
  await submit(field()!);
  expect(calls("rename_conversation")).toHaveLength(1);
  expect(calls("rename_conversation")[0]!.title).toBe("Счета  за март");
  expect(field()).toBeNull();
  expect(heading()).toContain("за март");
  expect(page.querySelector(".sidebar, aside, nav")!.textContent).toContain("за март");
});

it("leaves the name alone on Escape, when empty, and says why it could not be kept", async () => {
  await openRow(".session.chat");
  const was = heading();
  await click(button("Rename the session"));
  type(field()!, "Something");
  press(field()!, "Escape");
  expect([heading(), field()]).toEqual([was, null]);
  await click(button("Rename the session"));
  type(field()!, "  ");
  await submit(field()!);
  expect([heading(), calls("rename_conversation").length]).toEqual([was, 0]);
  refuse = "rename_conversation";
  await click(button("Rename the session"));
  type(field()!, "Another");
  await submit(field()!);
  expect(page.querySelector(".session-name [role=alert]")!.textContent).toBe("the disk is full");
  expect(field()!.value).toBe("Another");
});

it("calls a planned task something else by its own id", async () => {
  await openRow(".session.planned");
  await click(button("Rename the session"));
  type(field()!, "Later");
  await submit(field()!);
  expect(heading()).toBe("Later");
});

it("gives a project a name, a colour and an account", async () => {
  await click(page.querySelector('[aria-label="Settings"]'));
  await click([...page.querySelectorAll(".settings button")].find((b) => b.querySelector(".swatch") && b.textContent!.includes("relay")));
  const part = () => page.querySelector(".project-part")!;
  const [name] = part().querySelectorAll<HTMLInputElement>("input");
  expect(name.value).toBe("relay");
  expect((part().querySelector("button[type=submit]") as HTMLButtonElement).disabled).toBe(true);
  type(name, "Relay 2");
  await click(part().querySelector('[aria-label="Violet"]'));
  type(part().querySelector("select")!, "github.com/dev");
  type(part().querySelector('input[type="email"]')!, "dev@acme.test");
  await submit(name);
  expect(part().querySelector("[role=alert]")!.textContent).toContain("together");
  type([...part().querySelectorAll<HTMLInputElement>("input")].find((i) => i.placeholder === "As git is set up" && i.type !== "email")!, "Dev");
  await submit(name);
  expect(calls("describe_project").pop()).toEqual({ workspaceId: "relay", name: "Relay 2", color: "#c58af9", github: { host: "github.com", login: "dev", gitName: "Dev", gitEmail: "dev@acme.test" } });
  expect(page.querySelector("h2.title")!.textContent).toBe("Relay 2");
  type(part().querySelector("select")!, "");
  await submit(name);
  expect(calls("describe_project").pop()!.github).toBeNull();
});
