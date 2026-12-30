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
const names = () => [...page.querySelectorAll(".sidebar .on-machine > h2 .cut")].map((n) => n.textContent);
const workspaces = () => [...page.querySelectorAll(".sidebar section section h2 .cut")].map((h) => h.textContent);
const type = (into: HTMLInputElement, text: string) => act(() => {
  Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(into, text);
  into.dispatchEvent(new Event("input", { bubbles: true }));
});

it("shows every machine with its projects, and a press on one leads to its settings", async () => {
  await wait(2600);
  expect(names()).toEqual(["workstation", "build-server"]);
  expect(workspaces()).toContain("relay");
  expect(workspaces()).toContain("deploy");
  await click("Settings of build-server");
  expect(page.querySelector("main h2")!.textContent).toBe("build-serverdirect");
  expect(page.querySelector('.sidebar [aria-label="On build-server"] .named[aria-current]')).not.toBeNull();
  expect(page.querySelector('main [aria-label="Projects"]')!.textContent).toContain("deploy");
  // What holds for the window stays apart from it.
  expect(page.querySelector('main [aria-label="Appearance"]')).toBeNull();
  await click("Settings of deploy");
  expect(page.querySelector(".recipe")).not.toBeNull();
  await click("Settings");
  expect(page.querySelector('main [aria-label="Models"]')).toBeNull();
  expect([...page.querySelectorAll('main [aria-label="Machines"] .name')].map((n) => n.textContent)).toEqual(["workstation", "build-server"]);
});

it("shows a page that is of one machine for whichever is chosen in it", async () => {
  await wait(2000);
  act(() => [...page.querySelectorAll<HTMLElement>(".sidebar .row")].find((r) => r.textContent!.startsWith("Agents"))!.click());
  await wait(50);
  const which = () => [...page.querySelectorAll('.which button')].map((b) => `${b.textContent} ${b.getAttribute("aria-pressed")}`);
  expect(which()).toEqual(["workstation true", "build-server false"]);
  await click("build-server");
  expect(which()).toEqual(["workstation false", "build-server true"]);
  await click("New session");
  expect(which()).toEqual([]);
});

it("keeps a session of each machine open side by side", async () => {
  await wait(2000);
  act(() => rowOf(groups()[0]).click());
  await wait(300);
  act(() => { rowOf(groups()[1]).dispatchEvent(new MouseEvent("click", { bubbles: true, ctrlKey: true })); });
  await wait(300);
  const tabs = () => [...page.querySelectorAll<HTMLElement>('[role="tab"]')];
  expect(tabs()).toHaveLength(2);
  act(() => tabs()[1].click());
  await wait(300);
  expect(page.querySelector("main .bar h2")!.textContent).toBe(tabs()[1].textContent);
  expect(rowOf(groups()[1]).getAttribute("aria-current")).toBe("true");
});

it("takes over the name a machine was given since it was paired", async () => {
  act(() => root.unmount());
  root = createRoot(page);
  act(() => root.render(<Root hostFor={(machine) => fakeHost(new URLSearchParams("renamed=rack-7"), machine)} />));
  await wait(1500);
  expect(names()).toEqual(["workstation", "rack-7"]);
});

it("says when only SSH gets to it", async () => {
  act(() => root.unmount());
  root = createRoot(page);
  act(() => root.render(<Root hostFor={(machine) => fakeHost(new URLSearchParams("route=ssh"), machine)} />));
  await wait(400);
  await wait(400);
  const badge = page.querySelector<HTMLElement>(".sidebar .route.ssh")!;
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
  expect(names()).toContain("home-desktop");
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

it("shows a phone a picture, with a relay of one's own and without", async () => {
  await click("Machines");
  await click("Pair a phone");
  expect(page.querySelector('.invitation svg[role="img"]')).not.toBeNull();
  act(() => root.unmount());
  root = createRoot(page);
  act(() => root.render(<Root hostFor={(machine) => fakeHost(new URLSearchParams("relay"), machine)} />));
  await wait(400);
  await click("Machines");
  await click("Pair a phone");
  expect(page.querySelector('.invitation svg[role="img"] path')!.getAttribute("d")!.length).toBeGreaterThan(1000);
  expect(page.querySelector(".invitation")!.textContent).toContain("Point the phone's camera at it");
});

it("says plainly when another machine no longer lets this one in, and leaves the rest", async () => {
  await click("Machines");
  type(page.querySelector<HTMLInputElement>("#ticket")!, `${"ab".repeat(32)}:7PVX-YW9B`);
  await click("Pair");
  act(() => [...page.querySelectorAll('[aria-labelledby="reaches"] li')][1].querySelector("button")!.click());
  await wait(400);
  expect(page.querySelector("main h1")?.textContent).toBe("home-desktop does not let this one in");
  await click("Back to the overview");
  await wait(50);
  expect(page.querySelector("main .title")!.textContent).toBe("Overview");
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
  act(() => root.unmount());
  root = createRoot(page);
  act(() => root.render(<Root hostFor={(m) => {
    const host = fakeHost(new URLSearchParams(), m);
    return { ...host, open: (url: string) => opened.push(url) };
  }} />));
  await wait(400);
  expect(page.querySelector('[aria-label="Ports"]')).toBeNull();
  await wait(400);
  await click("Settings of build-server");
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

const groups = () => [...page.querySelectorAll<HTMLElement>(".sidebar .on-machine")];
const projects = (group: HTMLElement) => [...group.querySelectorAll("section section > h2 .cut")].map((h) => h.textContent);
const rowOf = (group: HTMLElement) => group.querySelector<HTMLButtonElement>("li .row")!;

it("lists every machine at once, and goes to the one a session is on when it is opened", async () => {
  expect(groups().map((g) => g.querySelector("h2 .cut")!.textContent)).toEqual(["workstation", "build-server"]);
  await wait(400);
  const [here, there] = groups();
  expect(projects(here)).toContain("relay");
  expect(projects(there)).toEqual(["deploy"]);
  const title = rowOf(there).querySelector(".cut")!.textContent;
  act(() => rowOf(there).click());
  await wait(400);
  expect(page.querySelector("main h2")!.textContent).toBe(title);
  // Nothing in the list moved.
  expect(groups().map((g) => g.ariaLabel ?? g.getAttribute("aria-label"))).toEqual(["On this machine", "On build-server"]);
  expect(rowOf(groups()[1]).getAttribute("aria-current")).toBe("true");
  act(() => rowOf(groups()[0]).click());
  await wait(400);
  expect(rowOf(groups()[0]).getAttribute("aria-current")).toBe("true");
  expect(rowOf(groups()[1]).getAttribute("aria-current")).toBeNull();
});

it("folds a machine away, and remembers it", async () => {
  await wait(400);
  act(() => groups()[1].querySelector<HTMLButtonElement>(".fold")!.click());
  expect(projects(groups()[1])).toEqual([]);
  act(() => root.unmount());
  root = createRoot(page);
  act(() => root.render(<Root hostFor={(m) => fakeHost(new URLSearchParams(), m)} />));
  await wait(800);
  expect(projects(groups()[1])).toEqual([]);
  expect(projects(groups()[0])).toContain("relay");
});

it("begins on the machine that has the project, with what was written so far", async () => {
  await wait(400);
  await click("New session");
  const text = page.querySelector("textarea")!;
  act(() => {
    Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value")!.set!.call(text, "Look at the disk");
    text.dispatchEvent(new Event("input", { bubbles: true }));
  });
  const pick = page.querySelector<HTMLSelectElement>(".new .pick select")!;
  expect([...pick.querySelectorAll("optgroup")].map((g) => g.label)).toEqual(["workstation", "build-server"]);
  act(() => { pick.value = "0 deploy"; pick.dispatchEvent(new Event("change", { bubbles: true })); });
  await wait(400);
  expect(page.querySelector("textarea")!.value).toBe("Look at the disk");
  expect(page.querySelector<HTMLSelectElement>(".new .pick select")!.value).toBe("deploy");
});

it("says that a machine is off, tries it again, and goes on with the rest", async () => {
  act(() => root.unmount());
  root = createRoot(page);
  let on = false;
  act(() => root.render(<Root hostFor={(m) => {
    const host = fakeHost(new URLSearchParams(), m);
    const attach = host.attach.bind(host);
    if (m) host.attach = (heard) => (on ? attach(heard) : Promise.reject({ kind: "unreachable", message: "build-server did not answer" }));
    return host;
  }} />));
  await wait(800);
  expect(groups()[1].textContent).toContain("Off or out of reach");
  expect(projects(groups()[0])).toContain("relay");
  on = true;
  await wait(61_000);
  expect(projects(groups()[1])).toEqual(["deploy"]);
});

it("gives an issue of the one tracker there is to a project of another machine", async () => {
  act(() => root.unmount());
  root = createRoot(page);
  const calls: [string | null, string, Record<string, unknown> | undefined][] = [];
  act(() => root.render(<Root hostFor={(m) => {
    const host = fakeHost(new URLSearchParams("jira&lists"), m);
    const call = host.call.bind(host);
    host.call = ((method: string, params?: Record<string, unknown>) => { calls.push([m, method, params]); return call(method, params); }) as typeof host.call;
    return host;
  }} />));
  await wait(2600);
  act(() => [...page.querySelectorAll<HTMLElement>(".sidebar .row")].find((r) => r.textContent!.startsWith("Favourites"))!.click());
  await wait(500);
  act(() => [...page.querySelectorAll("main button")].find((b) => b.textContent === "To a session" || b.ariaLabel?.startsWith("To a session"))!.dispatchEvent(new MouseEvent("click", { bubbles: true })));
  await wait(500);
  const pick = page.querySelector<HTMLSelectElement>('.give select[aria-label="Project"]')!;
  expect([...pick.querySelectorAll("optgroup")].map((g) => g.label)).toEqual(["workstation", "build-server"]);
  act(() => { pick.value = "1 deploy"; pick.dispatchEvent(new Event("change", { bubbles: true })); });
  const boxes = [...page.querySelectorAll<HTMLInputElement>(".give .pick-one")];
  if (boxes.length && !boxes.some((b) => b.checked)) act(() => boxes[0].click());
  act(() => page.querySelector<HTMLButtonElement>(".give-new .button")!.click());
  await wait(800);
  // Read where the tracker is known, and carried to where the code is.
  expect(calls.filter(([, method]) => method === "tell_issues").map(([m]) => m)).toEqual([null]);
  expect(calls.filter(([, method]) => method === "attach_file").map(([m]) => m)).toEqual(["5e7a0c".padEnd(64, "0")]);
  expect(calls.some(([, method]) => method === "attach_issues")).toBe(false);
  expect(page.querySelector<HTMLSelectElement>(".new .pick select")!.value).toBe("deploy");
});
