// @vitest-environment jsdom
import { act } from "react";
import { createRoot, type Root as ReactRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { fakeHost } from "../../src/next/fake-host";
import { Root } from "../../src/next/Root";

let root: ReactRoot;
let page: HTMLElement;

beforeEach(async () => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  vi.useFakeTimers();
  localStorage.clear();
  page = document.body.appendChild(document.createElement("div"));
  root = createRoot(page);
  act(() => root.render(<Root hostFor={(machine) => fakeHost(new URLSearchParams(), machine)} />));
  await wait(400);
});
afterEach(() => {
  act(() => root.unmount());
  page.remove();
  vi.useRealTimers();
});

const wait = (ms: number) => act(() => vi.advanceTimersByTimeAsync(ms));
const button = (text: string) => {
  const found = [...page.querySelectorAll("button")].find((b) => b.textContent === text || b.ariaLabel === text);
  if (!found) throw new Error(`no button ${text}`);
  return found;
};
const click = async (text: string) => {
  act(() => button(text).click());
  await wait(50);
};
const machine = () => page.querySelector<HTMLSelectElement>('select[aria-label="Machine"]')!;
const pickMachine = async (value: string) => {
  act(() => { machine().value = value; machine().dispatchEvent(new Event("change", { bubbles: true })); });
  await wait(400);
};
const workspaces = () => [...page.querySelectorAll(".sidebar section h2 .cut")].map((h) => h.textContent);
const type = (into: HTMLInputElement, text: string) => act(() => {
  Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(into, text);
  into.dispatchEvent(new Event("input", { bubbles: true }));
});
const SERVER = "5e7a0c".padEnd(64, "0");

it("looks at another machine and back, and says which way it is reached", async () => {
  expect([...machine().options].map((o) => o.textContent)).toEqual(["This machine · workstation", "build-server"]);
  expect(workspaces()).toContain("relay");
  await pickMachine(SERVER);
  expect(workspaces()).toEqual(["deploy"]);
  expect(page.querySelector(".machine .route")?.textContent).toBe("relayed");
  await wait(2000);
  expect(page.querySelector(".machine .route")?.textContent).toBe("direct");
  await pickMachine("");
  expect(workspaces()).toContain("relay");
  expect(page.querySelector(".machine .route")).toBeNull();
});

it("says when only SSH gets to it", async () => {
  act(() => root.unmount());
  root = createRoot(page);
  act(() => root.render(<Root hostFor={(machine) => fakeHost(new URLSearchParams("route=ssh"), machine)} />));
  await wait(400);
  await pickMachine(SERVER);
  const badge = page.querySelector<HTMLElement>(".machine .route")!;
  expect(badge.textContent).toBe("SSH");
  expect(badge.title).toContain("neither a direct connection nor the relay got through");
});

it("pairs with another machine by its ticket, and forgets it", async () => {
  await click("Machines");
  expect(page.querySelector("main h2")?.textContent).toBe("Machines");
  const ticket = page.querySelector<HTMLInputElement>("#ticket")!;
  const other = "ab".repeat(32);
  type(ticket, `${other}:AAAA-AAAA`);
  await click("Pair");
  expect(page.querySelector('[role="alert"]')?.textContent).toBe("that is not the code this machine showed");
  type(ticket, ` ${other}:7PVX-YW9B `);
  await click("Pair");
  expect(page.querySelector('[role="alert"]')).toBeNull();
  expect(ticket.value).toBe("");
  const reached = () => [...page.querySelectorAll('[aria-labelledby="reaches"] li .name')].map((n) => n.textContent);
  expect(reached()).toEqual(["build-server", "home-desktop"]);
  expect([...machine().options].map((o) => o.textContent)).toContain("home-desktop");
  act(() => [...page.querySelectorAll('[aria-labelledby="reaches"] li')][1].querySelectorAll("button")[1].click());
  await wait(50);
  expect(reached()).toEqual(["build-server"]);
});

it("lets a machine in by a code, with what that allows said, and unpairs at the second press", async () => {
  await click("Machines");
  await click("Let a machine in");
  const invitation = page.querySelector(".invitation")!;
  expect(invitation.querySelector(".ticket")?.textContent).toMatch(/^[0-9a-f]{64}:7PVX-YW9B$/);
  expect(invitation.textContent).toContain("good once, for 10 minutes");
  expect(invitation.textContent).toContain("can do here all that you can");
  const reaching = () => [...page.querySelectorAll('[aria-labelledby="reached"] li .name')].map((n) => n.textContent);
  expect(reaching()).toEqual(["travel-laptop"]);
  await click("Unpair");
  expect(reaching()).toEqual(["travel-laptop"]);
  await click("Unpair, and close what it has open");
  expect(reaching()).toEqual([]);
});

it("says plainly when another machine no longer lets this one in, and goes back", async () => {
  await click("Machines");
  type(page.querySelector<HTMLInputElement>("#ticket")!, `${"ab".repeat(32)}:7PVX-YW9B`);
  await click("Pair");
  act(() => [...page.querySelectorAll('[aria-labelledby="reaches"] li')][1].querySelector("button")!.click());
  await wait(400);
  expect(page.querySelector("main h1")?.textContent).toBe("home-desktop does not let this one in");
  await click("Back to this machine");
  await wait(50);
  expect(workspaces()).toContain("relay");
});

it("sets up a machine from the SSH config, with its key checked first, and takes it off again", async () => {
  await click("Machines");
  const hosts = page.querySelector<HTMLSelectElement>("#ssh-host")!;
  expect([...hosts.options].map((o) => o.value)).toEqual(["gpu-box", "old-nas"]);
  await click("Set up");
  const card = page.querySelector('[aria-label="Host key"]')!;
  expect(card.textContent).toContain("gpu-box is not among your known hosts yet");
  expect(card.querySelector(".ticket")?.textContent).toBe("ssh-ed25519 SHA256:q8Yt3fakeKeyForTheGpuBox0000000000000000");
  await click("Cancel");
  expect(page.querySelector('[aria-label="Host key"]')).toBeNull();
  await click("Set up");
  await click("It is the one, set it up");
  expect(page.querySelector('.machines > [role="status"]')?.textContent).toBe("gpu-box is set up and paired.");
  const reached = () => [...page.querySelectorAll('[aria-labelledby="reaches"] li .name')].map((n) => n.textContent);
  expect(reached()).toEqual(["build-server", "gpu-box"]);
  await click("Remove");
  expect(reached()).toEqual(["build-server", "gpu-box"]);
  await click("Take cowork-deck off gpu-box");
  expect(reached()).toEqual(["build-server"]);
  expect(page.querySelector('.machines > [role="status"]')?.textContent).toContain("cowork-deckd is off gpu-box");
});

it("says why a machine of another kind is not set up", async () => {
  await click("Machines");
  const hosts = page.querySelector<HTMLSelectElement>("#ssh-host")!;
  act(() => { hosts.value = "old-nas"; hosts.dispatchEvent(new Event("change", { bubbles: true })); });
  await click("Set up");
  expect(page.querySelector('[role="alert"]')?.textContent).toContain("set up from one of its own kind");
});

it("opens a port of the machine looked at in this machine's browser, and stops", async () => {
  const opened: string[] = [];
  act(() => root.render(<Root hostFor={(m) => {
    const host = fakeHost(new URLSearchParams(), m);
    return { ...host, open: (url: string) => opened.push(url) };
  }} />));
  await wait(400);
  expect(page.querySelector('[aria-label="Ports"]')).toBeNull();
  await pickMachine(SERVER);
  const chips = () => [...page.querySelectorAll('[aria-label="Ports"] .port')].map((p) => p.textContent);
  expect(chips()).toEqual(["5173node", "8080java"]);
  act(() => page.querySelector<HTMLButtonElement>('[aria-label="Ports"] .go')!.click());
  await wait(300);
  expect(opened).toEqual(["http://localhost:5174/"]);
  expect(chips()[0]).toBe("5173→ 5174node");
  act(() => page.querySelector<HTMLButtonElement>('[aria-label="Ports"] .go')!.click());
  await wait(300);
  expect(opened).toEqual(["http://localhost:5174/", "http://localhost:5174/"]);
  act(() => [...page.querySelectorAll<HTMLButtonElement>('[aria-label="Ports"] .go')][1].click());
  await wait(300);
  expect(page.querySelector('[aria-label="Ports"] [role="alert"]')?.textContent).toContain("nothing answers on port 8080");
  await click("Stop opening 5173 here");
  expect(chips()).toEqual(["5173node", "8080java"]);
  expect(page.querySelector('[aria-label="Ports"] .open')).toBeNull();
});
