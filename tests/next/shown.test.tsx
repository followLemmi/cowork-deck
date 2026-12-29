// @vitest-environment jsdom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { FilesOf, Saying, showable, Within } from "../../src/next/attach";
import type { Host } from "../../src/next/host";
import { Markdown } from "../../src/next/Markdown";

let root: Root;
let page: HTMLElement;
beforeEach(() => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  page = document.body.appendChild(document.createElement("div"));
  root = createRoot(page);
  URL.createObjectURL = vi.fn((b: Blob) => `blob:${b.type}:${b.size}`) as never;
});
afterEach(() => { act(() => root.unmount()); page.remove(); });

const draw = async (text: string, call: Host["call"] = async () => { throw new Error("not asked for"); }) => {
  const host = { call, mockup: "about:blank" } as unknown as Host;
  await act(async () => { root.render(<FilesOf value={host}><Within value="S"><Saying value={7}><Markdown text={text} /></Saying></Within></FilesOf>); });
  await act(async () => { await new Promise((r) => setTimeout(r, 10)); });
};

it("knows what can be shown by its name, and nothing on the web", () => {
  expect(["/a/b.PNG", "c.webm", "d.html", "notes.txt", "https://x.dev/a.png", "data:image/png;base64,x", "//x.dev/a.png"].map(showable))
    .toEqual(["picture", "video", "page", null, null, null, null]);
});

it("shows a picture of the agent's, put together from its pieces", async () => {
  const asked: unknown[] = [];
  const whole = "abcdef";
  await draw("![Before](/tmp/a.png) ![After](/tmp/b.png)", (async (_: string, p: { path: string; at: number }) => {
    asked.push(p);
    return { kind: "image/png", size: 6, data: btoa(whole.slice(p.at, p.at + 4)) };
  }) as Host["call"]);
  expect(asked[0]).toEqual({ session: "S", item: 7, path: "/tmp/a.png", at: 0 });
  expect(asked).toHaveLength(4);
  expect([...page.querySelectorAll(".shows img")].map((i) => i.getAttribute("src"))).toEqual(["blob:image/png:6", "blob:image/png:6"]);
  expect([...page.querySelectorAll("figcaption")].map((f) => f.textContent)).toEqual(["Before", "After"]);
});

it("leaves an image on the web a link, and names what is not there", async () => {
  await draw("![A](https://x.dev/a.png)\n\n![B](/tmp/gone.png)", async () => { throw { code: "failed", message: "It is not there any more." }; });
  expect(page.querySelector("img")).toBeNull();
  expect(page.querySelector("a")?.getAttribute("href")).toBe("https://x.dev/a.png");
  expect(page.querySelector(".chip")?.textContent).toContain("gone.png");
});

it("gives a page to a frame that is a stranger here, and to nobody else", async () => {
  const code = "<p>hi</p>";
  await draw("![Three ways](/tmp/a.html)", (async () => ({ kind: "text/html", size: code.length, data: btoa(code) })) as Host["call"]);
  const frame = page.querySelector("iframe")!;
  expect(frame.getAttribute("sandbox")).toBe("allow-scripts");
  const given = vi.spyOn(frame.contentWindow!, "postMessage").mockImplementation(() => {});
  const say = (source: Window, data: unknown) => act(() => { dispatchEvent(new MessageEvent("message", { source, data })); });
  say(window, { ready: true });
  expect(given).not.toHaveBeenCalled();
  say(frame.contentWindow!, { ready: true });
  say(frame.contentWindow!, { ready: true });
  expect(given).toHaveBeenCalledTimes(1);
  expect((given.mock.calls[0]![0] as unknown as { html: string }).html.startsWith(code)).toBe(true);
  say(frame.contentWindow!, { tall: 99_999 });
  expect(frame.style.height).toBe("520px");
});

it("draws a whole page that was written as code, and shows the code when asked", async () => {
  const svg = "<svg viewBox='0 0 1 1'><rect/></svg>";
  await draw("```svg\n" + svg + "\n```\n\n```html\n<button>Only a piece</button>\n```\n\n```html\n<!doctype html><p>not finished");
  expect(page.querySelectorAll("iframe")).toHaveLength(1);
  expect(page.querySelectorAll("pre")).toHaveLength(2);
  act(() => { [...page.querySelectorAll("button")].find((b) => b.textContent === "Code")!.click(); });
  expect(page.querySelector("iframe")).toBeNull();
  expect(page.querySelector("pre")!.textContent).toBe(svg);
});

it("leaves code as it is in what no agent said here", async () => {
  const host = { mockup: "about:blank" } as unknown as Host;
  await act(async () => { root.render(<FilesOf value={host}><Markdown text={"```html\n<!doctype html><p>x\n```"} /></FilesOf>); });
  expect(page.querySelector("iframe")).toBeNull();
});
