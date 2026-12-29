// @vitest-environment jsdom
import { act, createRef } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { FilesOf } from "../../src/next/attach";
import { Composer } from "../../src/next/Composer";
import { draftOf, quote, write } from "../../src/next/drafts";
import type { Host } from "../../src/next/host";
import { QuoteThis, Words } from "../../src/next/Quote";
import { matching } from "../../src/next/Slash";

let root: Root;
let page: HTMLElement;
beforeEach(() => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  page = document.body.appendChild(document.createElement("div"));
  root = createRoot(page);
});
afterEach(() => { act(() => root.unmount()); page.remove(); });

const ALL = [{ name: "compact", about: "Shorter" }, { name: "release", about: "Out" }, { name: "kit:compare", about: "Two" }];
const key = (k: string) => act(() => { page.querySelector("textarea")!.dispatchEvent(new KeyboardEvent("keydown", { key: k, bubbles: true, cancelable: true })); });
const names = () => [...page.querySelectorAll("[role=option] b")].map((b) => b.textContent);

it("puts first what begins with what was typed, a plugin's own name counted", () => {
  expect(matching(ALL, "comp").map((c) => c.name)).toEqual(["compact", "kit:compare"]);
  expect(matching(ALL, "ease").map((c) => c.name)).toEqual(["release"]);
  expect(matching(ALL, "nothing")).toEqual([]);
});

it("offers the commands after a slash, and sends one once it is written out", async () => {
  const call = vi.fn(async () => ALL);
  const send = vi.fn(async () => {});
  const type = (text: string) => act(async () => { write("c", text); });
  await act(async () => { root.render(<FilesOf value={{ call } as unknown as Host}><Composer id="c" placeholder="" commands={{ session: "S" }} send={send} /></FilesOf>); });
  await type("see a/b");
  expect(call).not.toHaveBeenCalled();
  await type("/");
  expect(call).toHaveBeenCalledWith("list_commands", { session: "S" });
  expect(names()).toEqual(["/compact", "/release", "/kit:compare"]);
  key("ArrowUp");
  expect(page.querySelector("[aria-selected=true] b")!.textContent).toBe("/kit:compare");
  await type("/co");
  key("Enter");
  expect(draftOf("c").text).toBe("/compact ");
  expect(names()).toEqual([]);
  expect(send).not.toHaveBeenCalled();
  await type("/compact");
  await act(async () => { key("Enter"); });
  expect(send).toHaveBeenCalledWith("/compact", []);
  await type("/re");
  key("Escape");
  expect(names()).toEqual([]);
  expect(draftOf("c").text).toBe("/re");
});

it("is as it was where the daemon knows of no commands", async () => {
  const call = async () => { throw { code: "unknown-method", message: "" }; };
  await act(async () => { root.render(<FilesOf value={{ call } as unknown as Host}><Composer id="old" placeholder="" commands={{ session: "S" }} send={async () => {}} /></FilesOf>); });
  await act(async () => { write("old", "/"); });
  expect(page.querySelector(".slash")).toBeNull();
});

it("quotes what is selected in the conversation, and nothing from elsewhere", () => {
  Range.prototype.getBoundingClientRect = () => ({ bottom: 100, left: 10, right: 90 }) as DOMRect;
  const feed = createRef<HTMLDivElement>();
  const on = vi.fn();
  act(() => root.render(<><p id="out">Other</p><div ref={feed}><p id="in">Prices follow the country.</p></div><QuoteThis feed={feed} id="q" write={on} /></>));
  const select = (id: string) => act(() => { getSelection()!.selectAllChildren(document.getElementById(id)!); document.dispatchEvent(new Event("selectionchange")); });
  select("out");
  expect(page.querySelector("button")).toBeNull();
  select("in");
  act(() => write("q", "First this."));
  act(() => page.querySelector("button")!.click());
  expect(draftOf("q").text).toBe("First this.\n\n> Prices follow the country.\n\n");
  expect(on).toHaveBeenCalled();
  expect(page.querySelector("button")).toBeNull();
});

it("sets a quote apart in what was sent", () => {
  quote("w", "One\n\nTwo");
  act(() => root.render(<Words text={`${draftOf("w").text}Why?`} />));
  expect(page.querySelector("blockquote")!.textContent).toBe("One\n\nTwo");
  expect(page.querySelector("span")!.textContent).toBe("Why?");
});
