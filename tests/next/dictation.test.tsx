// @vitest-environment jsdom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { FilesOf } from "../../src/next/attach";
import { Composer } from "../../src/next/Composer";
import { clock, deskEar, Dictation, DictationIn, putIn } from "../../src/next/dictation";
import { draftOf, write } from "../../src/next/drafts";
import { fakeDictation } from "../../src/next/fake-dictation";
import type { Host } from "../../src/next/host";

let root: Root;
let page: HTMLElement;
let id = "";
let n = 0;
let sent: string[];

/** A machine with a microphone, and what was asked of it. */
function machine(is: string | null = null) {
  const all = fakeDictation(is);
  const asked: [string, unknown][] = [];
  const host = {
    async call(method: string, p: Record<string, unknown> = {}) {
      if (method !== "read_dictation") asked.push([method, p]);
      if (!all[method]) throw { code: "unknown-method", message: method };
      return all[method](p);
    },
  } as unknown as Host;
  return { asked, all, host, methods: () => asked.map(([m]) => m) };
}

const show = (here: Host | null, there: Host = here!) => act(() => root.render(
  <DictationIn value={here && new Dictation(() => deskEar(here))}>
    <FilesOf value={there}><Composer id={id} placeholder="Say" commands={{ session: "s1" }} send={async (text) => { sent.push(text); }} /></FilesOf>
  </DictationIn>,
));

beforeEach(() => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  page = document.body.appendChild(document.createElement("div"));
  root = createRoot(page);
  id = `said-${++n}`;
  sent = [];
});
afterEach(() => { act(() => root.unmount()); page.remove(); });

const settle = () => act(() => new Promise((r) => setTimeout(r, 30)));
const until = (what: () => void) => act(() => vi.waitFor(what, 5000));
const button = (name: string) => page.querySelector<HTMLButtonElement>(`[aria-label="${name}"]`) ?? [...page.querySelectorAll("button")].find((b) => b.textContent === name)!;
const click = async (name: string) => { act(() => button(name).click()); await settle(); };
const key = async (on: EventTarget, init: KeyboardEventInit) => { act(() => { on.dispatchEvent(new KeyboardEvent("keydown", { bubbles: true, cancelable: true, ...init })); }); await settle(); };
const area = () => page.querySelector("textarea")!;

it("puts what was said where the caret is, with the names of the other machine", async () => {
  const [here, there] = [machine(), machine()];
  write(id, "First. Then stop.");
  show(here.host, there.host);
  area().focus();
  area().setSelectionRange(6, 6);
  await click("Dictate");
  expect(page.textContent).toContain("Listening");
  expect(button("Send").disabled).toBe(true);
  await click("Write it down");
  await until(() => expect(draftOf(id).text).toContain("rebase"));
  expect(draftOf(id).text).toBe("First. Сделай rebase ветки feature/login на dev и открой pull request. Then stop.");
  expect(here.asked).toEqual([["start_dictation", {}], ["end_dictation", { words: ["dev", "feature/login"] }]]);
  expect(there.asked).toEqual([["list_words", { session: "s1" }]]);
  expect(sent).toEqual([]);
});

it("is begun and ended without the mouse, whatever the layout, and thrown away with Escape", async () => {
  const here = machine();
  show(here.host);
  await key(window, { code: "KeyD", key: "В", ctrlKey: true, shiftKey: true });
  expect(here.methods()).toEqual(["start_dictation"]);
  await key(area(), { key: "Escape" });
  expect(here.methods()).toEqual(["start_dictation", "drop_dictation"]);
  expect(page.querySelector(".hearing")).toBeNull();
  await key(window, { code: "KeyD", key: "D", ctrlKey: true, shiftKey: true });
  await key(area(), { key: "Enter" });
  await until(() => expect(draftOf(id).text).toContain("rebase"));
  expect(sent, "Enter ended the dictating and sent nothing").toEqual([]);
});

it("asks before it downloads the model, and does not listen by itself after", async () => {
  const here = machine("none");
  show(here.host);
  await click("Dictate");
  expect(page.textContent).toContain("It is 253 MB, downloaded once. It runs on this computer, and no sound leaves it.");
  expect(here.methods()).toEqual([]);
  await click("Download it");
  await until(() => expect(page.querySelector("progress")).not.toBeNull());
  // It goes on without the line.
  await click("Hide");
  expect(page.querySelector(".hearing")).toBeNull();
  while (here.all.read_dictation({}) && (here.all.read_dictation({}) as { fetching: unknown }).fetching);
  await click("Dictate");
  expect(here.methods()).toEqual(["fetch_dictation", "start_dictation"]);
});

it("says why it cannot, and leaves the draft as it was", async () => {
  write(id, "Kept");
  show(machine("unable").host);
  await click("Dictate");
  expect(page.querySelector("[role=alert]")!.textContent).toContain("none of them is installed");
  show(machine("deaf").host);
  await click("Dictate");
  await click("Write it down");
  await until(() => expect(page.querySelector("[role=alert]")?.textContent).toBe("No words were heard in it."));
  expect(draftOf(id).text).toBe("Kept");
  show({ call: async () => { throw { code: "unknown-method", message: "read_dictation" }; } } as unknown as Host);
  await click("Dictate");
  expect(page.querySelector("[role=alert]")!.textContent).toContain("older than its window");
});

it("ends when its page is left, and is not there at all without a microphone", async () => {
  const here = machine();
  show(here.host);
  await click("Dictate");
  act(() => root.render(null));
  expect(here.methods()).toEqual(["start_dictation", "drop_dictation"]);
  show(null, here.host);
  expect(button("Dictate")).toBeUndefined();
});

it("puts words in with the spaces they need", () => {
  expect(putIn("", 0, 0, "Да")).toEqual({ text: "Да", at: 2 });
  expect(putIn("a b", 2, 3, "c")).toEqual({ text: "a c", at: 3 });
  expect(putIn("one, two", 3, 3, "more")).toEqual({ text: "one more, two", at: 8 });
  expect(putIn("ab", 1, 1, "x").text).toBe("a x b");
  expect([clock(0), clock(75)]).toEqual(["0:00", "1:15"]);
});
