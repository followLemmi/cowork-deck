// @vitest-environment jsdom
import { EditorView } from "@codemirror/view";
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { App } from "../../src/next/App";
import { Deck } from "../../src/next/deck";
import { fakeHost } from "../../src/next/fake-host";
import type { Host } from "../../src/next/host";

let root: Root;
let page: HTMLElement;
let host: Host;

// jsdom lays nothing out, and CodeMirror measures.
Range.prototype.getClientRects = () => [] as unknown as DOMRectList;
Range.prototype.getBoundingClientRect = () => new DOMRect();
await import("../../src/next/CodePage");

beforeEach(async () => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  vi.useFakeTimers();
  localStorage.clear();
  page = document.body.appendChild(document.createElement("div"));
  root = createRoot(page);
  host = fakeHost(new URLSearchParams());
  const deck = new Deck(host);
  act(() => root.render(<App deck={deck} />));
  await act(async () => { void deck.connect(); await vi.advanceTimersByTimeAsync(400); });
});
afterEach(() => {
  act(() => root.unmount());
  page.remove();
  vi.useRealTimers();
});

const wait = (ms: number) => act(() => vi.advanceTimersByTimeAsync(ms));
const button = (text: string, within: ParentNode = page) => {
  const all = [...within.querySelectorAll("button")];
  const found = all.find((b) => b.textContent === text || b.ariaLabel === text) ?? all.find((b) => b.textContent?.includes(text));
  if (!found) throw new Error(`no button ${text}`);
  return found;
};
const click = async (text: string, within?: ParentNode) => { act(() => button(text, within).click()); await wait(150); };
const side = () => page.querySelector(".reader-side")!;
const list = () => page.querySelector(".reader-list")!;
const title = () => page.querySelector(".reader-open h2")?.textContent;
const view = () => EditorView.findFromDOM(page.querySelector<HTMLElement>(".cm-editor")!)!;
const text = () => view().state.doc.toString();
const line = () => page.querySelector(".where")!.textContent;
/** As a person who replaces the first `was` by `now`. */
const change = async (was: string, now: string) => {
  const from = text().indexOf(was);
  act(() => view().dispatch({ changes: { from, to: from + was.length, insert: now }, userEvent: "input" }));
  await wait(20);
};
const press = async (code: string, more: KeyboardEventInit = {}) => {
  act(() => { view().contentDOM.dispatchEvent(new KeyboardEvent("keydown", { key: code, code, bubbles: true, cancelable: true, ...more })); });
  await wait(300);
};
const on = async (name: string, nth = 0) => {
  let at = -1;
  for (let i = 0; i <= nth; i++) at = text().indexOf(name, at + 1);
  act(() => view().dispatch({ selection: { anchor: at } }));
  await wait(20);
};
const seek = async (sought: string) => {
  const into = page.querySelector<HTMLInputElement>(".reader-seek input")!;
  act(() => {
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(into, sought);
    into.dispatchEvent(new Event("input", { bubbles: true }));
  });
  await wait(300);
};
const read = (path: string) => host.call<{ text: string }>("read_file", { workspaceId: "relay", path }).then((o) => o.text);

it("opens a file from its folders, from a part of its name, and from a line in it", async () => {
  await click("Code of relay");
  expect([...list().querySelectorAll("[role=treeitem]")].map((r) => r.textContent)).toEqual(["docs", "node_modules", "src", "tests", "package.json"]);
  await click("src", list());
  await click("store.ts", list());
  expect(title()).toBe("src/store.ts");
  expect(text()).toContain("open(\"refunds\")");

  await seek("model");
  act(() => { page.querySelector(".reader-seek input")!.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true })); });
  await wait(100);
  expect(title()).toBe("src/refunds/model.ts");
  await seek("nowhere");
  expect(list().textContent).toBe("No file is called that.");

  // With a Cyrillic layout too.
  await press("KeyF", { key: "А", ctrlKey: true, shiftKey: true });
  await seek("settled while");
  expect(list().textContent).toContain("1 line in 1 file");
  await click("It may have", list());
  expect([title(), line()]).toEqual(["src/refunds/retry.ts", "Line 12, column 20"]);
  expect(list().querySelector("mark")!.textContent).toBe("settled while");
  // Back the way one came.
  await press("ArrowLeft", { altKey: true });
  expect(title()).toBe("src/refunds/model.ts");
  await click("Forward");
  expect([title(), line()]).toEqual(["src/refunds/retry.ts", "Line 12, column 5"]);
});

it("goes to where a name is declared, in this file or in another, and lists where it is used", async () => {
  await click("Code of relay");
  await seek("retry.ts");
  await click("retry.ts", list());
  await on("pause", 1);
  await press("F12");
  expect(line()).toBe("Line 8, column 7");
  await on("Refund", 3);
  await press("F12");
  expect([title(), line()]).toEqual(["src/refunds/model.ts", "Line 1, column 18"]);
  // On the declaration itself the same key shows who uses it.
  await press("F12");
  expect(list().textContent).toContain("Where it is used: Refund");
  await press("ArrowLeft", { altKey: true });
  await on("tell");
  await click("Declaration");
  expect(page.querySelector(".reader-open header [role=status]")!.textContent).toBe("Nothing here looks like a declaration of tell.");
  await on("import");
  expect(page.querySelector(".reader-open footer")!.textContent).not.toContain("Declaration");
});

it("shows what an agent writes, and never saves over it", async () => {
  await click("Code of relay");
  await seek("gateway");
  await click("gateway.ts", list());
  const was = text();
  const agent = (now: string) => read("src/gateway.ts").then((from) => host.call("write_file", { workspaceId: "relay", path: "src/gateway.ts", text: now, from }));
  await act(async () => { await agent(was.replace("amount > 0", "amount > 1")); });
  await wait(2100);
  expect(text()).toContain("amount > 1");
  expect(page.querySelector(".reader-dot")).toBeNull();

  // Now there is something here to lose.
  await change("async refund", "async pay");
  expect(page.querySelector(".reader-dot")).not.toBeNull();
  await act(async () => { await agent(was.replace("amount > 0", "amount > 2")); });
  await wait(2100);
  expect(text()).toContain("amount > 1");
  expect(page.querySelector(".reader-news")!.textContent).toContain("It was changed meanwhile");

  // It is kept while another file is looked at, and is in the list of what is not saved.
  await seek("");
  await click("package.json", list());
  await click("gateway.ts", side().querySelector(".reader-left")!);
  expect(text()).toContain("async pay");
  // As with a Cyrillic layout. This daemon cannot put two changes together.
  await press("KeyS", { key: "ы", ctrlKey: true });
  expect(page.querySelector(".both")!.textContent).toContain("Yours is not saved");
  expect(await read("src/gateway.ts")).toContain("amount > 2");
  await click("Save mine over it");
  expect(page.querySelector(".both")).toBeNull();
  expect(await read("src/gateway.ts")).toContain("async pay");
  expect(page.querySelector(".reader-dot")).toBeNull();

  await change("async pay", "async other");
  await click("Discard");
  expect(text()).toContain("async pay");
});

it("opens the files a task's agent changed, in the task's copy, and comes back", async () => {
  await click("Read the refund again before each attempt");
  await click("Changes", page.querySelector(".bar")!);
  await click("Edit src/refunds/retry.ts");
  expect(title()).toBe("src/refunds/retry.ts");
  expect(side().textContent).toContain("The task's copy, on ");
  await click("Read the refund again", side());
  expect(page.querySelector(".chat .bar h2")!.textContent).toBe("Read the refund again before each attempt");
});

it("hands a file of this machine to a whole editor, at the line one is on", async () => {
  const edit = vi.spyOn(host, "edit");
  await click("Code of relay");
  await seek("retry.ts");
  await click("retry.ts", list());
  await on("setTimeout");
  await click("Open in VS Code");
  expect(edit).toHaveBeenLastCalledWith("code", expect.any(String), "/home/ann/relay/src/refunds/retry.ts", 8);
  const which = page.querySelector<HTMLSelectElement>(".reader-out select")!;
  act(() => { which.value = "zed"; which.dispatchEvent(new Event("change", { bubbles: true })); });
  await wait(20);
  expect(button("Open in Zed")).toBeTruthy();
  expect(edit.mock.lastCall![0]).toBe("zed");
});
