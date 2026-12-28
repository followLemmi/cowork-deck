// @vitest-environment jsdom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { Described } from "../../src/next/Described";
import { OpenLink } from "../../src/next/Markdown";

let root: Root;
let page: HTMLElement;
const open = vi.fn();
const complained = vi.spyOn(console, "error");

beforeEach(() => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  page = document.body.appendChild(document.createElement("div"));
  root = createRoot(page);
  open.mockClear();
  complained.mockClear();
});
afterEach(() => {
  act(() => root.unmount());
  page.remove();
  expect(complained).not.toHaveBeenCalled();
});
const show = (text: string, html?: boolean) => {
  act(() => root.render(<OpenLink value={open}><Described text={text} html={html} /></OpenLink>));
  return page.querySelector(".md")!;
};

it("folds what is folded, with Markdown and HTML in it", () => {
  const md = show('Bumps it.\n\n<details>\n<summary>Notes</summary>\n<ul>\n<li>Fixed <code>blur</code> (<a href="https://a.test/x"><code>@who</code></a>)</li>\n</ul>\n\n- and *this*\n</details>\n<br />\n\n---\n');
  const part = md.querySelector("details")!;
  expect(part.open).toBe(false);
  expect(part.querySelector("summary")?.textContent).toBe("Notes");
  expect([...part.querySelectorAll("li")].map((l) => l.textContent)).toEqual(["Fixed blur (@who)", "and this"]);
  act(() => part.querySelector("a")!.click());
  expect(open).toHaveBeenCalledWith("https://a.test/x");
});

it("runs and loads nothing, and carries no attribute over", () => {
  const md = show('<img src="https://a.test/p.png" onerror="alert(1)" alt="A picture"><script>alert(1)</script><iframe src="https://a.test"></iframe>\n\n<p style="position:fixed" onclick="alert(1)" class="page">text</p>\n\n<a href="javascript:alert(1)">press</a><form action="https://a.test"><input name="q"><button>go</button></form>');
  expect(md.querySelector("img, script, iframe, form, button, [style], [onclick], input")).toBeNull();
  expect(md.querySelector("p.page")).toBeNull();
  expect([...md.querySelectorAll("a")].map((a) => a.textContent)).toEqual(["A picture"]);
  expect(md.textContent).toContain("press");
});

it("leaves out the remarks of a template", () => {
  expect(show("<!-- Say why. -->\nBecause.").textContent!.trim()).toBe("Because.");
});

it("draws lists of things to do, tables and code as Markdown does", () => {
  const md = show("- [x] one\n- [ ] two\n\n3. three\n\n| a | b |\n| - | - |\n| 1 | 2 |\n\n```ts\nconst a = `<b>`;\n```\n\n# Head");
  expect([...md.querySelectorAll<HTMLInputElement>("li.task input")].map((i) => i.checked)).toEqual([true, false]);
  expect(md.querySelector("ol")?.start).toBe(3);
  expect(md.querySelectorAll(".table td")).toHaveLength(2);
  expect(md.querySelector("pre code")?.textContent).toBe("const a = `<b>`;\n");
  expect(md.querySelector("h3")?.textContent).toBe("Head");
});

it("takes HTML for what it is where text is not from GitHub", () => {
  expect(show("a <b>c</b>", false).textContent).toBe("a <b>c</b>");
});
