// @vitest-environment jsdom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { App } from "../../src/next/App";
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

const wait = (ms: number) => act(() => vi.advanceTimersByTimeAsync(ms));
async function open(ask = "") {
  const deck = new Deck(fakeHost(new URLSearchParams(ask)));
  act(() => root.render(<App deck={deck} />));
  void deck.connect();
  await wait(400);
}
const button = (text: string) => {
  const found = [...page.querySelectorAll("button")].find((b) => b.textContent === text || b.ariaLabel === text || b.querySelector(".name")?.textContent === text);
  if (!found) throw new Error(`no button ${text}`);
  return found;
};
const click = async (text: string) => {
  act(() => button(text).click());
  await wait(50);
};
const field = (label: string) => page.querySelector<HTMLInputElement>(label)!;
const type = (into: HTMLInputElement, text: string) => act(() => {
  Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(into, text);
  into.dispatchEvent(new Event("input", { bubbles: true }));
});
const submit = async (of: HTMLInputElement) => {
  act(() => of.form!.requestSubmit());
  await wait(50);
};
const path = () => field('[aria-label="Folder"]').value;
const said = () => page.querySelector('.add-project [role="status"]')?.textContent;
const projects = () => [...page.querySelectorAll(".sidebar section h2 .cut")].map((h) => h.textContent);

it("begins with a project where there is none, and goes on to a session in it", async () => {
  await open("empty");
  expect(page.querySelector("main h2")?.textContent).toBe("Begin with a project");
  act(() => page.querySelector<HTMLButtonElement>("main .button.filled")!.click());
  await wait(50);
  expect(path()).toBe("/home/dev");
  await click("work");
  expect(said()).toBe("work is not a git repository. A session can work in it, but its agents need a repository with a commit for copies of their own.");
  await click("ledger");
  await click("web");
  expect(said()).toContain("a part of the repository ledger");
  await click("The folder it is in");
  await click("Add ledger");
  expect(projects()).toEqual(["ledger"]);
  expect(page.querySelector(".new select")?.textContent).toContain("ledger");
});

it("goes where it is told, and says when that is nowhere or is a project already", async () => {
  await open();
  await click("Add a project");
  type(field('[aria-label="Folder"]'), "~/nowhere");
  await submit(field('[aria-label="Folder"]'));
  expect(page.querySelector('[role="alert"]')?.textContent).toBe("There is no folder ~/nowhere.");
  type(field('[aria-label="Folder"]'), "/home/dev/work/relay");
  await submit(field('[aria-label="Folder"]'));
  expect(page.querySelector('[role="alert"]')).toBeNull();
  expect(said()).toBe("This folder is already the project relay.");
  expect(button("Add relay").disabled).toBe(true);
});

it("makes a folder, and fetches a repository into the one shown", async () => {
  await open();
  await click("Add a project");
  await click("New folder");
  type(field("#asked"), "clients");
  await submit(field("#asked"));
  expect(path()).toBe("/home/dev/work/clients");
  await click("Fetch a repository here");
  type(field("#asked"), "shop");
  await submit(field("#asked"));
  expect(page.querySelector('[role="alert"]')?.textContent).toContain("not the address of a repository");
  type(field("#asked"), "git@github.com:acme/shop.git");
  await submit(field("#asked"));
  expect(projects()).toContain("shop");
  expect(page.querySelector<HTMLElement>('.sidebar section[aria-label="shop"] h2')?.title).toBe("/home/dev/work/clients/shop");
});

it("gives a folder to a project that came from another machine", async () => {
  await open();
  const before = projects();
  await click("Choose its folder here");
  expect(page.querySelector("main h2")?.textContent).toBe("A folder for handbook");
  await click("ledger");
  await click("Use ledger");
  expect(projects()).toEqual(before);
  expect(page.querySelector<HTMLSelectElement>(".new select")!.selectedOptions[0].textContent).toBe("handbook");
  expect(page.querySelector(".sidebar")?.textContent).not.toContain("Choose its folder");
});

it("takes a project off the list once that is meant, but not one with tasks open", async () => {
  await open();
  await click("Settings of relay");
  await click("Remove from Cowork");
  await click("Remove relay");
  expect(page.querySelector('.remove-part [role="alert"]')?.textContent).toContain("not done");
  await click("Settings of playground");
  await click("Remove from Cowork");
  await click("Remove playground");
  expect(projects()).not.toContain("playground");
  expect(page.querySelector("main h2")?.textContent).toBe("Overview");
});

it("finds a repository on GitHub, fetches it beside the others and begins a session in it", async () => {
  await open("github&pool");
  await click("Add a project");
  await click("From GitHub");
  expect(page.querySelector(".add-project")?.textContent).toContain("is fetched into /home/dev/work");
  type(field('[aria-label="Find a repository"]'), "dot");
  await wait(400);
  expect([...page.querySelectorAll(".add-project .folders .name")].map((n) => n.textContent)).toEqual(["dev/dotfiles"]);
  await click("dev/dotfiles");
  expect(projects()).toContain("dotfiles");
  expect(page.querySelector("main h2")?.textContent).toBe("What do you want done?");
  expect(page.querySelector<HTMLSelectElement>('[aria-label="Project"]')?.selectedOptions[0].textContent).toBe("dotfiles");
});
