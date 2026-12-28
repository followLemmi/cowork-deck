// @vitest-environment jsdom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { FilesOf } from "../../src/next/attach";
import { Composer } from "../../src/next/Composer";
import { Deck } from "../../src/next/deck";
import { Elsewhere, forwardsOf, localPage, outOfReach, pathsIn, usePages } from "../../src/next/elsewhere";
import type { Host } from "../../src/next/host";
import { Failed } from "../../src/next/Link";
import { Markdown, OpenLink } from "../../src/next/Markdown";
import { Ports } from "../../src/next/Ports";
import { ShellPanel } from "../../src/next/ShellPanel";

let root: Root;
let page: HTMLElement;
beforeEach(() => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  page = document.body.appendChild(document.createElement("div"));
  root = createRoot(page);
});
afterEach(() => { act(() => root.unmount()); page.remove(); });
const settle = () => act(() => new Promise((r) => setTimeout(r, 40)));
const alert = () => page.querySelector("[role=alert]")?.textContent ?? null;

/** A clipboard or a drag. */
const holding = (files: File[], types: Record<string, string> = {}) => ({
  files, items: [], types: [...Object.keys(types), ...(files.length ? ["Files"] : [])], getData: (t: string) => types[t] ?? "",
}) as unknown as DataTransfer;
const fire = async (at: Element, kind: "paste" | "drop" | "dragover", data: DataTransfer) => {
  const e = new Event(kind, { bubbles: true, cancelable: true });
  Object.assign(e, { clipboardData: data, dataTransfer: data });
  act(() => { at.dispatchEvent(e); });
  await settle();
  return e;
};

it("tells a page only the other machine can open from one on the web", () => {
  for (const url of ["http://localhost:5173/a?b#c", "http://127.0.0.1/", "http://0.0.0.0:8000", "http://[::1]:3000/", "https://shop.localhost:4000"]) {
    expect(localPage(url), url).not.toBeNull();
  }
  for (const url of ["https://example.com", "http://localhost.example.com", "http://10.0.0.2:3000", "nothing"]) {
    expect(localPage(url), url).toBeNull();
  }
});

it("opens a page of the other machine through its port here, asked for each time", async () => {
  const opened: string[] = [];
  let local = 5174;
  const host = { forward: async () => local, unforward: async () => {}, open: (u: string) => opened.push(u) } as unknown as Host;
  const forwards = forwardsOf(host);
  await forwards.page(new URL("http://0.0.0.0:5173/a?b#c"));
  // The connection was made anew, and the port here is another.
  local = 5175;
  await forwards.page(new URL("http://shop.localhost:5173/"));
  expect(opened).toEqual(["http://localhost:5174/a?b#c", "http://shop.localhost:5175/"]);
  expect([...forwards.read()]).toEqual([[5173, 5175]]);
  expect(forwardsOf(host)).toBe(forwards);
});

it("shows a port that a link opened in the line of ports", async () => {
  const host = { call: async () => [], forward: async (p: number) => p, unforward: async () => {}, open: () => {} } as unknown as Host;
  act(() => root.render(<Ports host={host} />));
  await settle();
  expect(page.querySelector(".port")).toBeNull();
  await act(() => forwardsOf(host).page(new URL("http://localhost:3000/")));
  expect(page.querySelector(".port.open .num")?.textContent).toBe("3000");
});

it("reads paths out of what a file manager copies, and none out of the web's", () => {
  expect(pathsIn(holding([], { "text/uri-list": "# x\r\nfile:///home/me/a%20b.png\r\n" }))).toEqual(["/home/me/a b.png"]);
  expect(pathsIn(holding([], { "text/uri-list": "https://example.com" }))).toEqual([]);
  expect(pathsIn(holding([], { "text/plain": "see file:///x" }))).toEqual([]);
  expect(pathsIn(holding([], { "text/uri-list": "file:///a%0Arm" }))).toEqual([]);
  expect(outOfReach(["/a/b.png", "/a/c"], "desk", "Drop.")).toBe("b.png, c are on this computer, where desk cannot read them. Drop.");
});

it("refuses a path pasted into a message for another machine, and takes it for this one", async () => {
  const show = (machine: string | null) => act(() => root.render(
    <Elsewhere value={machine}><FilesOf value={{} as Host}><Composer id="path" placeholder="" send={async () => {}} /></FilesOf></Elsewhere>));
  const copied = holding([], { "text/uri-list": "file:///home/me/shot.png" });
  show("desk");
  expect((await fire(page.querySelector("textarea")!, "paste", copied)).defaultPrevented).toBe(true);
  expect(alert()).toBe("shot.png is on this computer, where desk cannot read it. Attach the file with +, or drop it here.");
  show(null);
  expect((await fire(page.querySelector("textarea")!, "paste", copied)).defaultPrevented).toBe(false);
});

/** A shell that is open, on `machine`. */
async function shell(machine: string | null, attach = async (p: { name: string }) => ({ id: "f", path: `/there/${p.name}` })) {
  const typed: string[] = [], outside = vi.fn();
  const screen = { size: { cols: 80, rows: 20 }, element: document.createElement("div"), focus() {}, write() {}, dispose() {} };
  const host = { call: async (method: string, p: { name: string; data: string }) => {
    if (method === "list_sessions") return { sessions: [] };
    if (method === "attach_file") return attach(p);
    if (method === "write_session") typed.push(p.data);
    return null;
  } } as unknown as Host;
  const deck = new Deck(host);
  const beside = { id: "c1", cwd: "/work", workspaceId: null };
  deck.shells.toggle(beside);
  await deck.shells.of("c1")!.begin(screen);
  act(() => root.render(<Elsewhere value={machine}><ShellPanel deck={deck} beside={beside} /></Elsewhere>));
  await settle();
  window.addEventListener("drop", outside, { once: true });
  return { typed, outside, box: page.querySelector(".shellbox .screen")!, done: () => window.removeEventListener("drop", outside) };
}
const shot = () => new File(["png"], "my shot's.png", { type: "image/png" });

it("copies a file dropped on a shell to its machine, and types where it is", async () => {
  const { typed, outside, box, done } = await shell("desk");
  await fire(box, "dragover", holding([shot()]));
  expect(page.querySelector(".drop")!.textContent).toBe("Drop to type its path, once it is copied to desk");
  // The path here is of no use there.
  await fire(box, "drop", holding([shot()], { "text/uri-list": "file:///home/me/x.png" }));
  expect(typed.join("")).toBe(`'/there/my shot'\\''s.png' `);
  expect(outside).not.toHaveBeenCalled();
  expect(page.querySelector(".drop")).toBeNull();
  done();
});

it("types the path of a file on this machine as it is", async () => {
  const { typed, box, done } = await shell(null, async () => { throw new Error("copied"); });
  await fire(box, "drop", holding([shot()], { "text/uri-list": "file:///home/me/x.png" }));
  expect(typed.join("")).toBe("/home/me/x.png ");
  done();
});

it("takes a picture pasted into a shell, leaves text alone, and refuses a path", async () => {
  const { typed, box, done } = await shell("desk");
  await fire(box, "paste", holding([shot()]));
  expect(typed.join("")).toContain("/there/");
  expect((await fire(box, "paste", holding([], { "text/plain": "ls" }))).defaultPrevented).toBe(false);
  expect((await fire(box, "paste", holding([], { "text/uri-list": "file:///x/y.png" }))).defaultPrevented).toBe(true);
  expect(alert()).toContain("y.png is on this computer, where desk cannot read it.");
  done();
});

it("says why a file did not get into the shell", async () => {
  const { typed, box, done } = await shell("desk", async () => { throw { code: "failed", message: "the disk is full" }; });
  await fire(box, "drop", holding([shot()]));
  expect(alert()).toBe("my shot's.png could not be copied: the disk is full");
  expect(typed).toEqual([]);
  done();
});

it("names the machine that cannot be reached", () => {
  act(() => root.render(<Failed why={{ kind: "unreachable", message: "no" }} to={[]} retry={() => {}} machine="desk" />));
  expect(page.querySelector("h1")!.textContent).toBe("desk cannot be reached");
  act(() => root.render(<Failed why={{ kind: "refused", message: "no" }} to={[]} retry={() => {}} machine="desk" />));
  expect(page.querySelector("h1")!.textContent).toBe("The background service on desk did not answer properly");
});

it("opens an agent's localhost link through the machine it is on, or says why not", async () => {
  const opened: string[] = [];
  const host = {
    forward: async (p: number) => { if (p === 9) throw { code: "failed", message: "nothing answers there" }; return p + 1; },
    open: (u: string) => opened.push(u),
  } as unknown as Host;
  const Page = ({ machine }: { machine: string | null }) => {
    const pages = usePages(host, machine);
    return <OpenLink value={pages.open}><Markdown text={"See http://localhost:3000/x and http://localhost:9/ and https://example.com/"} /><p role="alert">{pages.problem}</p></OpenLink>;
  };
  const press = async (n: number) => {
    act(() => page.querySelectorAll("a")[n].click());
    await settle();
  };
  act(() => root.render(<Page machine="desk" />));
  await press(0);
  await press(1);
  expect(alert()).toBe("localhost:9 on desk could not be opened here: nothing answers there");
  await press(2);
  expect(alert()).toBe("");
  act(() => root.render(<Page machine={null} />));
  await press(0);
  expect(opened).toEqual(["http://localhost:3001/x", "https://example.com/", "http://localhost:3000/x"]);
});
