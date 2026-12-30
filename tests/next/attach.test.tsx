// @vitest-environment jsdom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { FilesOf, type Attached } from "../../src/next/attach";
import { Composer } from "../../src/next/Composer";
import { addToDraft, draftOf } from "../../src/next/drafts";
import type { Host } from "../../src/next/host";

let root: Root;
let page: HTMLElement;
let id = "";
let n = 0;
let sent: [string, string[]][];

/** A daemon that keeps what it is given, and refuses while `refuses`. */
function daemon() {
  const it = { refuses: false, pieces: [] as number[], names: new Map<string, string>(), host: null as unknown as Host };
  it.host = {
    async call(_: string, p: { id: string | null; name: string; at: number; data: string }) {
      if (it.refuses) throw { code: "failed", message: "the disk is full" };
      const size = p.at + atob(p.data).length;
      it.pieces.push(size - p.at);
      const id = p.id ?? `id-${++n}`;
      it.names.set(id, p.name);
      return { id, name: p.name, path: `/there/${p.name}`, size, image: false } satisfies Attached;
    },
  } as unknown as Host;
  return it;
}

const show = (host: Host) => act(() => root.render(
  <FilesOf value={host}><Composer id={id} placeholder="Say" send={async (text, files) => { sent.push([text, files]); }} /></FilesOf>,
));

beforeEach(() => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  page = document.body.appendChild(document.createElement("div"));
  root = createRoot(page);
  id = `draft-${++n}`;
  sent = [];
});
afterEach(() => { act(() => root.unmount()); page.remove(); });

const settle = () => act(() => new Promise((r) => setTimeout(r, 60)));
const chips = () => [...page.querySelectorAll(".chip")].map((c) => c.textContent);
const click = async (label: string) => { act(() => page.querySelector<HTMLElement>(`[aria-label="${label}"]`)!.click()); await settle(); };
/** jsdom has neither of the two events with files in them. */
const fire = async (on: EventTarget, type: string, data: object) => {
  const e = Object.assign(new Event(type, { bubbles: true, cancelable: true }), { dataTransfer: data, clipboardData: data });
  act(() => { on.dispatchEvent(e); });
  await settle();
  return e;
};
const holding = (files: File[], words = "") => ({ types: ["Files"], files, items: [], getData: () => words });
const choose = async (...files: File[]) => {
  const input = page.querySelector<HTMLInputElement>("input[type=file]")!;
  Object.defineProperty(input, "files", { value: files, configurable: true });
  Object.defineProperty(input, "value", { value: "", writable: true, configurable: true });
  act(() => { input.dispatchEvent(new Event("change", { bubbles: true })); });
  await settle();
};

it("sends files with a message, and without one", async () => {
  const there = daemon();
  show(there.host);
  await choose(new File(["x".repeat(2 ** 20 + 5)], "run.log"), new File([], "empty.txt"));
  // A machine at work takes longer than a moment to read a megabyte.
  await act(() => vi.waitFor(() => expect(there.pieces).toHaveLength(3), 5000));
  await settle();
  expect(there.pieces.sort((a, b) => a - b)).toEqual([0, 5, 2 ** 20]);
  expect(chips()).toEqual(["run.log1.0 MB", "empty.txt0 B"]);
  await click("Take out empty.txt");
  await click("Send");
  expect(sent).toHaveLength(1);
  expect(sent[0][1].map((i) => there.names.get(i))).toEqual(["run.log"]);
  expect(chips()).toEqual([]);
});

it("takes what is dropped anywhere on the window, and no folders", async () => {
  show(daemon().host);
  const over = await fire(window, "dragover", holding([]));
  expect(over.defaultPrevented).toBe(true);
  expect(page.textContent).toContain("Drop to attach");
  const item = (name: string, isDirectory: boolean) =>
    ({ kind: "file", getAsFile: () => new File(["x"], name), webkitGetAsEntry: () => ({ isDirectory, name }) });
  await fire(window, "drop", { types: ["Files"], files: [], items: [item("a.txt", false), item("src", true)] });
  expect(page.textContent).not.toContain("Drop to attach");
  expect(chips()).toEqual(["a.txt1 B"]);
  expect(page.querySelector("[role=alert]")!.textContent).toBe("src is a folder. Only files can be attached.");
});

it("takes a pasted picture, and leaves copied text to be text", async () => {
  show(daemon().host);
  const area = page.querySelector("textarea")!;
  const shot = new File(["x"], "image.png", { type: "image/png" });
  expect((await fire(area, "paste", holding([shot], "Some words"))).defaultPrevented).toBe(false);
  expect(chips()).toEqual([]);
  expect((await fire(area, "paste", holding([shot]))).defaultPrevented).toBe(true);
  expect(chips()).toEqual(["image.png1 B"]);
  expect(page.querySelector<HTMLImageElement>(".chip img")!.src).toMatch(/^data:image\/png;base64,/);
});

it("sends nothing while a file is not there, and tries it again", async () => {
  const there = daemon();
  there.refuses = true;
  show(there.host);
  await choose(new File(["x"], "a.txt"));
  expect(chips()).toEqual(["a.txtnot attached"]);
  await click("Send");
  expect(sent).toEqual([]);
  expect(page.querySelector("[role=alert]")!.textContent).toBe("a.txt could not be attached: the disk is full");
  there.refuses = false;
  await click("Send");
  expect(sent).toHaveLength(1);
});

it("carries a draft's files to the machine it is sent from", async () => {
  const one = daemon(), other = daemon();
  show(one.host);
  await choose(new File(["x"], "a.txt"));
  show(other.host);
  await click("Send");
  expect([...other.names.keys()]).toEqual(sent[0][1]);
});

it("gives a message that waited back with its files", async () => {
  addToDraft(id, "look", false, [{ id: "kept", name: "a.txt", path: "/there/a.txt", size: 1, image: false }]);
  show(daemon().host);
  await click("Send");
  expect(sent).toEqual([["look", ["kept"]]]);
  expect(draftOf(id)).toEqual({ text: "", files: [] });
});
