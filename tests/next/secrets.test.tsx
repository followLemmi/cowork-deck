// @vitest-environment jsdom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it } from "vitest";
import { Deck } from "../../src/next/deck";
import { fakeHost } from "../../src/next/fake-host";
import { SecretsPart } from "../../src/next/SecretsPart";

let root: Root;
let page: HTMLElement;
let called: [string, Record<string, unknown> | undefined][];
let old: boolean;

const rest = () => act(() => new Promise<void>((done) => setTimeout(done, 300)));
const button = (name: string) => [...page.querySelectorAll("button")].find((b) => (b.getAttribute("aria-label") ?? b.textContent) === name)!;
const press = async (name: string) => { act(() => button(name).click()); await rest(); };
const fill = (at: string, value: string) => act(() => {
  const field = page.querySelector<HTMLInputElement>(at)!;
  Object.getOwnPropertyDescriptor(Object.getPrototypeOf(field), "value")!.set!.call(field, value);
  field.dispatchEvent(new Event(field.tagName === "SELECT" ? "change" : "input", { bubbles: true }));
});

beforeEach(() => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  old = false;
  called = [];
  page = document.body.appendChild(document.createElement("div"));
  root = createRoot(page);
});
afterEach(() => { act(() => root.unmount()); page.remove(); });

async function open() {
  const host = fakeHost(new URLSearchParams());
  const call = host.call.bind(host);
  host.call = (async (method: string, params?: Record<string, unknown>) => {
    called.push([method, params]);
    if (old && method.endsWith("_secrets")) throw { code: "unknown-method", message: "there is no method" };
    return call(method, params);
  }) as typeof host.call;
  act(() => root.render(<SecretsPart deck={new Deck(host)} workspace={{ id: "harbor", name: "harbor", color: "", path: "/x" }} />));
  await rest();
}

it("says where each is kept and what it is for, and offers no way to see one", async () => {
  await open();
  const rows = [...page.querySelectorAll("li")].map((r) => r.textContent!);
  expect(rows[0]).toContain("DATABASE_URL");
  expect(rows[0]).toContain("in the system's keychain");
  expect(rows[0]).toContain("The whole project");
  expect(rows[1]).toContain("Old basket, a copy that is gone");
  expect(page.textContent).not.toMatch(/reveal|show|copy value/i);
  await press("Remove DATABASE_URL of Old basket");
  expect(page.querySelectorAll("li")).toHaveLength(2);
});

it("sends a new one once and keeps nothing of its value", async () => {
  await open();
  await press("Add a secret");
  fill("input", "API_KEY");
  fill("textarea", "sesame-open");
  fill("select", page.querySelectorAll<HTMLOptionElement>("option")[1].value);
  await press("Save");
  expect(called.filter(([m]) => m === "set_secret")).toEqual([["set_secret", expect.objectContaining({ workspaceId: "harbor", name: "API_KEY", value: "sesame-open", folder: expect.stringContaining("harbor-") })]]);
  expect(page.querySelector("li")!.textContent).toContain("API_KEY");
  expect(document.documentElement.innerHTML).not.toContain("sesame");
  expect(JSON.stringify({ ...localStorage })).not.toContain("sesame");
});

it("replaces one without showing what it was, and says why it could not", async () => {
  await open();
  await press("Replace PAYMENTS_TEST_KEY");
  expect(page.querySelector("textarea")!.value).toBe("");
  fill("textarea", "abc");
  await press("Replace");
  expect(page.querySelector('[role="alert"]')!.textContent).toContain("at least 4 characters");
  expect(page.querySelector('[role="alert"]')!.textContent).not.toContain("abc");
  fill("textarea", "long-enough");
  await press("Replace");
  expect(page.querySelector("textarea")).toBeNull();
  expect(page.querySelectorAll("li")).toHaveLength(3);
});

it("is not there for a core that has none", async () => {
  old = true;
  await open();
  expect(page.textContent).toBe("");
});
