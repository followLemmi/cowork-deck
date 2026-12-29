// @vitest-environment jsdom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { Markdown, OpenLink, webPage } from "../../src/next/Markdown";

let root: Root;
let page: HTMLElement;
const open = vi.fn();

beforeEach(() => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  page = document.body.appendChild(document.createElement("div"));
  root = createRoot(page);
  open.mockClear();
});
afterEach(() => {
  act(() => root.unmount());
  page.remove();
});

const show = (text: string) => {
  act(() => root.render(<OpenLink value={open}><Markdown text={text} /></OpenLink>));
  return page.querySelector(".md")!;
};

it("shows HTML as the characters it is", () => {
  const md = show('<img src=x onerror="alert(1)">\n\nand <b>this</b> <script>alert(1)</script>');
  expect(md.querySelector("img, b, script")).toBeNull();
  expect(md.textContent).toContain('<img src=x onerror="alert(1)">');
  expect(md.textContent).toContain("<b>this</b>");
});

it("loads no picture, and links to it instead", () => {
  const md = show("![a chart](https://example.com/c.png)");
  expect(md.querySelector("img")).toBeNull();
  expect(md.querySelector("a")?.textContent).toBe("a chart");
});

it("opens pages in the person's browser, and nothing else", () => {
  const md = show("[page](https://example.com/a) [script](javascript:alert(1)) [file](file:///etc/passwd) [near](src/a.ts)");
  expect([...md.querySelectorAll("a")].map((a) => a.textContent)).toEqual(["page"]);
  const click = new MouseEvent("click", { bubbles: true, cancelable: true });
  act(() => { md.querySelector("a")!.dispatchEvent(click); });
  expect(click.defaultPrevented).toBe(true);
  expect(open.mock.calls).toEqual([["https://example.com/a"]]);
  expect(webPage("//example.com")).toBeNull();
});

it("shows a link by its words while its address is being written", () => {
  expect(show("See the [guide](https://exam").textContent).toBe("See the guide");
  expect(show("See the [guide](https://example.com) now").querySelector("a")?.textContent).toBe("guide");
});

it("keeps the elements of what is finished while more is written", () => {
  const first = show("One.\n\nTw").querySelector("p");
  expect(show("One.\n\nTwo.\n\n- a").querySelector("p")).toBe(first);
});

it("draws lists, tables, code, and tasks", () => {
  const md = show("3. c\n4. d\n\n- [x] done\n\n| a | b |\n|---|--:|\n| 1 | `2` |\n\n```ts\na < b && c\n```");
  expect(md.querySelector("ol")?.start).toBe(3);
  expect(md.querySelector<HTMLInputElement>(".task input")?.checked).toBe(true);
  expect(md.querySelector("td code")?.textContent).toBe("2");
  expect(md.querySelector("pre")?.textContent).toBe("a < b && c");
});

it("lets only a long cell of a table take several lines", () => {
  const md = show("| When | What |\n|---|---|\n| after 1 | The address is remembered between orders |");
  expect([...md.querySelectorAll("td")].map((td) => td.className)).toEqual(["", "long"]);
});

it("follows a link whose address stands further down", () => {
  expect(show("The [guide][1].\n\n[1]: https://example.com/g").querySelector("a")?.getAttribute("href")).toBe("https://example.com/g");
});
