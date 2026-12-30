// @vitest-environment jsdom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { App } from "../../src/next/App";
import { View, type Download } from "../../src/next/browser";
import { Deck } from "../../src/next/deck";
import { fakeHost } from "../../src/next/fake-host";

/** The daemon's end of a view. */
class Socket {
  static all: Socket[] = [];
  readyState = 0;
  bufferedAmount = 0;
  binaryType = "";
  sent: Record<string, any>[] = [];
  pieces: ArrayBuffer[] = [];
  onopen?: () => void;
  onclose?: () => void;
  onmessage?: (e: { data: unknown }) => void;
  constructor(readonly url: string) { Socket.all.push(this); }
  send(data: string | ArrayBuffer) { if (typeof data === "string") this.sent.push(JSON.parse(data)); else this.pieces.push(data); }
  close() { this.readyState = 3; }
  open() { this.readyState = 1; this.onopen?.(); }
  says(m: object) { this.onmessage?.({ data: JSON.stringify(m) }); }
  picture(head: object) {
    const text = new TextEncoder().encode(JSON.stringify(head));
    const all = new Uint8Array(2 + text.length + 1);
    new DataView(all.buffer).setUint16(0, text.length);
    all.set(text, 2);
    this.onmessage?.({ data: all.buffer });
  }
  of(t: string) { return this.sent.filter((m) => m.t === t); }
  static get last() { return Socket.all[Socket.all.length - 1]; }
}

beforeEach(() => {
  vi.useFakeTimers();
  (globalThis as Record<string, unknown>).IS_REACT_ACT_ENVIRONMENT = true;
  Socket.all = [];
  vi.stubGlobal("WebSocket", Socket);
  vi.stubGlobal("ResizeObserver", class { observe() {} disconnect() {} });
  localStorage.clear();
});
afterEach(() => { vi.unstubAllGlobals(); vi.useRealTimers(); });

const key = (code: string, k: string, more: KeyboardEventInit = {}) => new KeyboardEvent("keydown", { code, key: k, ...more });

describe("a view of a tab", () => {
  let view: View;
  const told = { tab: vi.fn(), download: vi.fn<(d: Download) => void>() };
  const door = vi.fn(async () => ({ port: 4000, key: "k" }));
  beforeEach(async () => {
    vi.clearAllMocks();
    view = new View(door, told);
    view.begin(document.createElement("canvas"), 800, 600);
    await vi.advanceTimersByTimeAsync(0);
    Socket.last.open();
  });

  it("comes by a key of its own and says what it can show", () => {
    expect(Socket.last.url).toBe("ws://127.0.0.1:4000/?key=k");
    expect(Socket.last.sent).toEqual([{ t: "hello", w: 800, h: 600, video: false }]);
  });

  it("answers for a picture when it comes, whether or not it can be drawn", () => {
    vi.stubGlobal("createImageBitmap", () => Promise.reject(new Error("broken")));
    Socket.last.picture({ n: 3, key: true, jpeg: true, ack: 9 });
    expect(Socket.last.of("ack")).toEqual([{ t: "ack", n: 3, ack: 9 }]);
  });

  it("types what the layout gives and commands by where the key is", () => {
    expect(view.keyDown(key("KeyA", "ф"))).toBe(true);
    expect(view.keyDown(key("KeyA", "ф", { ctrlKey: true }))).toBe(true);
    expect(view.keyDown(key("KeyC", "с", { ctrlKey: true }))).toBe(true);
    expect(Socket.last.of("key").map((m) => m.e)).toMatchObject([
      { type: "keyDown", key: "ф", text: "ф", windowsVirtualKeyCode: 65 },
      { type: "rawKeyDown", key: "a", commands: ["selectAll"], modifiers: 2 },
      { type: "rawKeyDown", key: "c", commands: ["copy"] },
    ]);
    // These are the input method's, and the paste's.
    for (const e of [key("Quote", "Dead"), key("KeyA", "あ", { isComposing: true }), key("KeyV", "м", { ctrlKey: true })]) expect(view.keyDown(e)).toBe(false);
    expect(Socket.last.of("key")).toHaveLength(3);
  });

  it("sends where the mouse got to before what was pressed there", () => {
    const at = (x: number) => new MouseEvent("mousemove", { clientX: x, clientY: 5 });
    view.move(at(1));
    view.move(at(2));
    view.press(new MouseEvent("mousedown", { clientX: 3, clientY: 5, button: 0, buttons: 1, detail: 2 }), true);
    expect(Socket.last.of("mouse").map((m) => [m.e.type, m.e.x, m.e.clickCount])).toEqual([["mouseMoved", 2, undefined], ["mousePressed", 3, 2]]);
  });

  it("goes to a tab the page opened, unless it was asked for behind", () => {
    Socket.last.says({ t: "tab", id: "a" });
    expect(told.tab).toHaveBeenCalledWith("a");
    view.press(new MouseEvent("mousedown", { button: 0, ctrlKey: true }), true);
    Socket.last.says({ t: "tab", id: "b" });
    expect(told.tab).toHaveBeenCalledTimes(1);
  });

  it("comes back by itself after a break, and not after somebody took it", async () => {
    Socket.last.onclose!();
    await vi.advanceTimersByTimeAsync(1000);
    expect(Socket.all).toHaveLength(2);
    Socket.last.open();
    Socket.last.says({ t: "taken" });
    Socket.last.onclose!();
    await vi.advanceTimersByTimeAsync(5000);
    expect(Socket.all).toHaveLength(2);
    expect(view.read().is).toBe("taken");
    view.again();
    await vi.advanceTimersByTimeAsync(0);
    expect(Socket.all).toHaveLength(3);
  });

  it("gives up in the end and says so", async () => {
    for (let i = 0; i < 5; i++) { Socket.last.onclose!(); await vi.advanceTimersByTimeAsync(3000); }
    expect(view.read()).toMatchObject({ is: "over", why: "The connection to the tab was lost." });
    expect(Socket.all).toHaveLength(5);
  });

  it("sends files in pieces after their names, and none as none", async () => {
    vi.useRealTimers();
    const file = { name: "отчёт.pdf", size: 300_000, slice: (a: number, b: number) => ({ arrayBuffer: async () => new ArrayBuffer(Math.min(b, 300_000) - a) }) } as unknown as File;
    await view.give([file]);
    expect(Socket.last.of("files")).toEqual([{ t: "files", files: [{ name: "отчёт.pdf", size: 300_000 }] }]);
    expect(Socket.last.pieces.map((p) => p.byteLength)).toEqual([262_144, 37_856]);
    await view.give([]);
    expect(Socket.last.of("files")[1]).toEqual({ t: "files", files: [] });
  });
});

describe("the browser's page", () => {
  let root: Root;
  let page: HTMLElement;
  let calls: string[];
  let sent: { text: string; files: string[] } | null;
  const wait = (ms = 100) => act(() => vi.advanceTimersByTimeAsync(ms));
  const named = (name: string) => page.querySelector<HTMLElement>(`[aria-label="${name}"]`)!;
  const press = async (el: HTMLElement) => { act(() => el.click()); await wait(); };
  const send = async (code: string, on: Element) => { act(() => { on.dispatchEvent(new KeyboardEvent("keydown", { code, key: code, ctrlKey: true, bubbles: true, cancelable: true })); }); await wait(); };
  const tabs = () => [...page.querySelectorAll('.web [role="tab"]')].map((t) => (t.getAttribute("aria-selected") === "true" ? `[${t.textContent}]` : t.textContent));
  const open = async (where: string) => {
    const input = named("Address") as HTMLInputElement;
    act(() => { input.value = where; page.querySelector<HTMLFormElement>(".web-address")!.requestSubmit(); });
    await wait();
  };
  async function start(flags = "") {
    const host = fakeHost(new URLSearchParams(flags));
    const call = host.call.bind(host);
    calls = [];
    // The invented machine lets nobody in, and here it does.
    host.call = ((method: string, params: Record<string, unknown>) => { calls.push(method); if (method === "send_message") sent = params as typeof sent; return method === "look_at_tab" ? Promise.resolve({ port: 1, key: String(params.tab) }) : call(method, params); }) as typeof host.call;
    const deck = new Deck(host);
    void deck.connect();
    await wait(500);
    page = document.body.appendChild(document.createElement("div"));
    root = createRoot(page);
    act(() => root.render(<App deck={deck} />));
    await wait();
    await press(named("Browser of relay"));
  }
  afterEach(() => { act(() => root.unmount()); page.remove(); });

  it("opens what is typed, and what runs there with one press", async () => {
    await start();
    expect(document.activeElement).toBe(named("Address"));
    // The project's own come first.
    expect([...page.querySelectorAll(".web .port")].map((p) => p.textContent)).toEqual(["5173node", "5432postgres"]);
    await press(page.querySelector<HTMLElement>(".web .port button")!);
    expect(Socket.last.url).toContain("key=tab1");
    expect(tabs()).toEqual([]);
    expect(document.activeElement).toBe(page.querySelector(".web-keys"));
  });

  it("has tabs of its own, by the keys a browser has", async () => {
    await start();
    await open("one.test");
    const keys = () => page.querySelector(".web-keys")!;
    await send("KeyT", keys());
    expect(tabs()).toEqual(["one.test", "[New tab]"]);
    expect(page.querySelector(".stage > .tab-strip")).toBeNull();
    await open("two.test");
    expect(tabs()).toEqual(["one.test", "[two.test]"]);
    await send("KeyW", keys());
    expect(tabs()).toEqual([]);
    expect((named("Address") as HTMLInputElement).value).toBe("one.test");
    // With none left the key is the window's again.
    await send("KeyW", keys());
    await send("KeyT", named("Address"));
    expect(page.querySelectorAll(".stage > .tab-strip [role=tab]")).toHaveLength(2);
  });

  it("draws the list, the question and the request for a file that a picture leaves out", async () => {
    await start();
    await open("one.test");
    const s = Socket.last;
    act(() => s.open());
    act(() => s.says({ t: "select", x: 10, y: 20, w: 90, at: 1, items: [["One", false], ["Two", false], ["No", true]] }));
    expect(document.activeElement?.textContent).toBe("Two");
    act(() => page.querySelector<HTMLElement>(".web-list button")!.click());
    expect(s.of("pick")).toEqual([{ t: "pick", i: 0 }]);
    act(() => s.says({ t: "dialog", kind: "confirm", message: "Sure?" }));
    expect(named("one.test says").textContent).toContain("Sure?");
    act(() => named("one.test says").querySelector<HTMLElement>("[type=button]")!.click());
    expect(s.of("dialog")).toEqual([{ t: "dialog", accept: false, text: "" }]);
    act(() => s.says({ t: "file", several: false }));
    act(() => { named("The page asks for a file").dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true })); });
    expect(s.of("files")).toEqual([{ t: "files", files: [] }]);
    act(() => s.says({ t: "download", id: "g", name: "a.pdf", done: 1, total: 2, state: "completed", path: "/home/ann/a (1).pdf" }));
    expect(page.querySelector(".web-line")!.textContent).toContain("Saved on this machine: /home/ann/a (1).pdf");
    act(() => s.says({ t: "crashed" }));
    act(() => page.querySelector<HTMLElement>(".web-over button")!.click());
    expect(s.of("reload")).toHaveLength(1);
  });

  it("says which agent is at a tab and takes it off with one press", async () => {
    await start("browser=agent");
    await open("one.test");
    const said = page.querySelector<HTMLElement>(".web-agent")!;
    expect(said.textContent).toContain("Stop retrying settled refunds");
    await press([...said.querySelectorAll<HTMLElement>("button")].find((b) => b.textContent === "Stop it")!);
    expect(page.querySelector(".web-agent")).toBeNull();
    expect(calls).toContain("stop_agent_at_tab");
  });

  const PART = {
    url: "http://one.test/cart", title: "Cart", area: false, name: "Pay `now`", tag: "button", selector: "form > button.pay", html: "<button class=\"pay\">Pay `now`</button>",
    frame: null, view: { w: 800, h: 600 }, made: { names: ["PayButton", "Cart"], source: "/src/Pay.tsx:7" }, picture: btoa("png"),
  };
  const mouse = (what: string, x: number, y: number) => act(() => { page.querySelector(".web-aim")!.dispatchEvent(new MouseEvent(what, { bubbles: true, cancelable: true, clientX: x, clientY: y })); });
  async function point(at = PART) {
    await open("one.test");
    const s = Socket.last;
    act(() => s.open());
    vi.stubGlobal("createImageBitmap", async () => ({ width: 1, height: 1, close() {} }));
    act(() => s.picture({ n: 1, key: true, jpeg: true }));
    await wait();
    await press(named("Point at a part of the page"));
    mouse("pointerdown", 20, 30);
    mouse("pointerup", 20, 30);
    expect(s.of("point").pop()).toEqual({ t: "point", take: true, x: 20, y: 30, w: 0, h: 0 });
    act(() => s.says({ t: "part", is: at }));
    return s;
  }
  const say = (text: string) => act(() => {
    const area = named("What about it") as HTMLTextAreaElement;
    Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value")!.set!.call(area, text);
    area.dispatchEvent(new Event("input", { bubbles: true }));
  });

  it("sends what is pointed at to a session, with its picture and where it is in the code", async () => {
    await start();
    const s = await point();
    // None of that was a press on the page.
    expect(s.of("mouse")).toEqual([]);
    say("Make it green");
    const to = named("To") as HTMLSelectElement;
    const who = to.selectedOptions[0].textContent!;
    await press(named("Say what about it").querySelector<HTMLElement>("[type=submit]")!);
    await wait(500);
    expect(page.querySelector(".web-about")).toBeNull();
    expect(page.querySelector(".web-line")!.textContent).toContain(who);
    expect(sent!.text).toBe(["Make it green", "", "This is about a part of a page, which the attached picture shows. Quoted from the page:", "",
      "- Page: `http://one.test/cart`, 800 by 600", "- Element: `form > button.pay`", "- HTML: `` <button class=\"pay\">Pay `now`</button> ``",
      "- Made by: `PayButton < Cart`", "- Source: `/src/Pay.tsx:7`"].join("\n"));
    expect(sent!.files).toHaveLength(1);
  });

  it("begins something new with it where no session is to be told", async () => {
    await start();
    await point();
    say("Make it green");
    act(() => { const to = named("To") as HTMLSelectElement; to.value = ""; to.dispatchEvent(new Event("change", { bubbles: true })); });
    await press(named("Say what about it").querySelector<HTMLElement>("[type=submit]")!);
    expect((named("Message") as HTMLTextAreaElement).value).toMatch(/^Make it green\n/);
    expect(page.querySelector(".chip")!.textContent).toContain("part-of-the-page.png");
  });

  it("takes an area that is drawn, and lets go of it step by step", async () => {
    await start();
    const s = await point();
    const escape = () => act(() => { page.querySelector(".web-point")!.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true })); });
    escape();
    expect(page.querySelector(".web-about")).toBeNull();
    mouse("pointerdown", 100, 80);
    mouse("pointermove", 40, 20);
    mouse("pointerup", 40, 20);
    expect(s.of("point").pop()).toEqual({ t: "point", take: true, x: 40, y: 20, w: 60, h: 60 });
    escape();
    expect(page.querySelector(".web-point")).toBeNull();
  });

  it("asks before it downloads a Chrome", async () => {
    await start("browser=missing");
    expect(page.querySelector(".web")!.textContent).toContain("There is no Chrome on this machine");
    await press(page.querySelector<HTMLElement>(".web .button.filled")!);
    await wait(800);
    expect(page.querySelector(".web")!.textContent).toContain("108 MB of 180 MB");
    await wait(1000);
    expect(named("Address")).not.toBeNull();
  });
});
