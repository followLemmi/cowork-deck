/** A project's browser (ADR-0022), which runs where its sessions do: its tabs, and the
 *  one that is looked at. What a tab shows comes as video over a connection of its own,
 *  and what is done to it goes back the same way (`crates/cowork-core/src/browser/view.rs`). */
import { messageOf, type Host } from "./host";
import type { Box, Part } from "./point-model";

export interface WebTab {
  id: string;
  url: string;
  title: string;
  /** The session whose agent is at it now. */
  agent?: string;
}
/** Whether there is a Chromium to run on that machine. */
export type Program = { is: "ready" } | { is: "missing" } | { is: "downloading"; done: number; total: number } | { is: "failed"; why: string };
interface Known { program: Program; tabs: WebTab[]; running: boolean }

/** A file that a page has the browser save, on the machine it runs on. */
export interface Download { id: string; name: string; done: number; total: number; state: "inProgress" | "completed" | "canceled" | "failed"; path?: string; why?: string }

export interface BrowserState {
  known: Known | null;
  /** The tab that is looked at. None is one that is about to be opened. */
  on: string | null;
  downloads: Download[];
  problem: string | null;
}

export class Browser {
  private state: BrowserState = { known: null, on: null, downloads: [], problem: null };
  private watchers = new Set<() => void>();
  private asked = 0;

  /** The session that is told what is pointed at, unless another is chosen. */
  about = "?";

  constructor(private readonly host: Host, readonly workspace: string) {}

  readonly read = () => this.state;
  readonly watch = (tell: () => void) => {
    this.watchers.add(tell);
    return () => { this.watchers.delete(tell); };
  };
  get watched(): boolean {
    return this.watchers.size > 0;
  }
  private set(change: Partial<BrowserState>): void {
    this.state = { ...this.state, ...change };
    this.watchers.forEach((tell) => tell());
  }
  private call<T>(method: string, params: Record<string, unknown> = {}): Promise<T> {
    return this.host.call<T>(method, { workspaceId: this.workspace, ...params });
  }

  readonly refresh = async (): Promise<void> => {
    const ask = ++this.asked;
    try {
      const known = await this.call<Known>("read_browser");
      if (ask !== this.asked) return;
      const { known: was, on } = this.state;
      let next = on;
      if (!was || (on && !known.tabs.some((t) => t.id === on))) {
        // The one that took the place of the one that was closed.
        const at = was?.tabs.findIndex((t) => t.id === on) ?? -1;
        next = (at < 0 ? known.tabs[known.tabs.length - 1] : known.tabs[Math.min(at, known.tabs.length - 1)])?.id ?? null;
      }
      this.set({ known, on: next, problem: null });
    } catch (why) {
      if (ask === this.asked) this.set({ problem: messageOf(why) });
    }
  };

  private readonly after = async (does: () => Promise<unknown>): Promise<void> => {
    try {
      await does();
      await this.refresh();
    } catch (why) {
      this.set({ problem: messageOf(why) });
    }
  };

  readonly turn = (tab: string | null) => this.set({ on: tab });
  /** Open a tab at what was typed, and look at it. */
  readonly open = (typed: string) => this.after(async () => {
    const tab = await this.call<WebTab>("add_tab", { url: typed });
    const { known } = this.state;
    this.set({ on: tab.id, ...(known && !known.tabs.some((t) => t.id === tab.id) ? { known: { ...known, tabs: [...known.tabs, tab] } } : {}) });
  });
  readonly close = (tab: string) => this.after(() => this.call("close_tab", { tab }));
  /** Take the agent that is at a tab off it, and out of the browser. */
  readonly stopAgent = (tab: string) => this.after(() => this.call("stop_agent_at_tab", { tab }));
  /** Have a Chromium downloaded to that machine. */
  readonly get = () => this.after(() => this.host.call("get_browser"));
  readonly look = (tab: string) => this.call<{ port: number; key: string }>("look_at_tab", { tab, density: devicePixelRatio || 1 });

  readonly downloaded = (d: Download): void => {
    const had = this.state.downloads.some((o) => o.id === d.id);
    const next = had ? this.state.downloads.map((o) => (o.id === d.id ? { ...o, ...d } : o)) : [...this.state.downloads, d];
    this.set({ downloads: next.filter((o) => o.state !== "canceled") });
  };
  readonly dismiss = (id: string) => this.set({ downloads: this.state.downloads.filter((d) => d.id !== id) });
  readonly calm = () => this.set({ problem: null });
}

/** The browser of each project, the same one every time. */
export class BrowsersOf {
  private all = new Map<string, Browser>();
  constructor(private readonly host: Host) {}
  readonly of = (workspace: string): Browser => {
    let browser = this.all.get(workspace);
    if (!browser) this.all.set(workspace, (browser = new Browser(this.host, workspace)));
    return browser;
  };
  /** Something of one project's changed, or of all if none is named. */
  readonly changed = (workspace: string): void => {
    for (const b of this.all.values()) if (b.watched && (!workspace || b.workspace === workspace)) void b.refresh();
  };
}

/** The list of a `<select>`, under the field. */
export interface List { x: number; y: number; w: number; at: number; items: [label: string, off: boolean][] }
export interface Dialog { kind: "alert" | "confirm" | "prompt" | "beforeunload"; message: string; text?: string }

export interface Seen {
  /** `opening` until there is a picture. */
  is: "opening" | "live" | "crashed" | "taken" | "over";
  why: string | null;
  at: { url: string; title: string; back: boolean; on: boolean } | null;
  loading: boolean;
  cursor: string;
  list: List | null;
  dialog: Dialog | null;
  /** The page asks for files. */
  file: { several: boolean } | null;
  /** A part of the page is looked for: the mouse says where, and the page is not told. */
  aiming: boolean;
  pointed: (Box & { name: string }) | null;
  part: Part | null;
  trouble: string | null;
}

const NEW: Seen = { is: "opening", why: null, at: null, loading: false, cursor: "default", list: null, dialog: null, file: null, aiming: false, pointed: null, part: null, trouble: null };

/** How a picture is drawn: its place in line, and what kind it is. */
interface Head { n: number; key: boolean; w?: number; h?: number; jpeg?: boolean; ack?: number }

const CODEC = "vp09.00.40.08";
const BUTTONS = ["left", "middle", "right"] as const;
const PIECE = 256 * 1024;
const mods = (e: { altKey: boolean; ctrlKey: boolean; metaKey: boolean; shiftKey: boolean }) => +e.altKey | (+e.ctrlKey << 1) | (+e.metaKey << 2) | (+e.shiftKey << 3);

/** One looking at one tab: draws it on a canvas and sends what is done there. */
export class View {
  private state = NEW;
  private watchers = new Set<() => void>();
  private ws: WebSocket | null = null;
  private canvas: HTMLCanvasElement | null = null;
  private size = { w: 0, h: 0 };
  private ended = false;
  private tries = 0;
  private copied: ((text: string) => void) | null = null;
  /** Until when a tab the page opens is meant to stay behind. */
  private behind = 0;

  /** `door` lets one in at the tab once. `on` is told of what concerns the browser. */
  constructor(
    private readonly door: () => Promise<{ port: number; key: string }>,
    private readonly on: { tab: (id: string) => void; download: (d: Download) => void },
  ) {}

  readonly read = () => this.state;
  readonly watch = (tell: () => void) => {
    this.watchers.add(tell);
    return () => { this.watchers.delete(tell); };
  };
  private set(change: Partial<Seen>): void {
    this.state = { ...this.state, ...change };
    this.watchers.forEach((tell) => tell());
  }

  /** Draw on `canvas`, whose place is `w` by `h`. */
  readonly begin = (canvas: HTMLCanvasElement, w: number, h: number): void => {
    this.canvas = canvas;
    this.size = { w, h };
    this.ended = false;
    void this.connect();
  };

  readonly end = (): void => {
    this.ended = true;
    this.ws?.close();
    this.ws = null;
    this.still();
  };

  /** Look again after it ended or somebody else took it. */
  readonly again = (): void => {
    this.tries = 0;
    this.set({ ...NEW, at: this.state.at });
    void this.connect();
  };

  private readonly connect = async (): Promise<void> => {
    this.ws?.close();
    let ws: WebSocket;
    try {
      const { port, key } = await this.door();
      if (this.ended) return;
      ws = new WebSocket(`ws://127.0.0.1:${port}/?key=${key}`);
    } catch (why) {
      if (!this.ended) this.set({ is: "over", why: messageOf(why) });
      return;
    }
    this.ws = ws;
    ws.binaryType = "arraybuffer";
    ws.onopen = () => this.send({ t: "hello", ...this.size, video: typeof VideoDecoder === "function" });
    ws.onmessage = ({ data }) => {
      if (this.ws !== ws) return;
      if (typeof data === "string") this.told(JSON.parse(data) as Told);
      else this.picture(data as ArrayBuffer);
    };
    ws.onclose = () => {
      if (this.ws !== ws) return;
      this.ws = null;
      this.still();
      if (this.ended || this.state.is === "taken" || this.state.is === "over") return;
      // The way to another machine breaks and comes back.
      if (this.tries++ < 4) setTimeout(() => { if (!this.ended && !this.ws) void this.connect(); }, 400 * this.tries);
      else this.set({ is: "over", why: "The connection to the tab was lost." });
    };
  };

  readonly send = (o: Record<string, unknown>): void => {
    if (this.ws?.readyState === 1) this.ws.send(JSON.stringify(o));
  };

  private told(m: Told): void {
    switch (m.t) {
      case "at": return this.set({ at: { url: m.url, title: m.title, back: m.back, on: m.on }, loading: false, list: null, ...(this.state.part ? {} : { pointed: null }) });
      case "pointed": return this.state.aiming && !this.state.part && !this.taking ? this.set({ pointed: m.is }) : undefined;
      case "part":
        this.taking = false;
        return this.state.aiming ? this.set({ part: m.is }) : undefined;
      case "loading": return this.set({ loading: true, trouble: null });
      case "cursor": return this.set({ cursor: m.is });
      case "select": return this.set({ list: { x: m.x, y: m.y, w: m.w, at: m.at, items: m.items } });
      case "dialog": return this.set({ dialog: { kind: m.kind, message: m.message, text: m.text }, list: null });
      case "dialogOver": return this.set({ dialog: null });
      case "file": return this.set({ file: { several: m.several } });
      case "copied":
        if (this.copied) this.copied(m.text);
        // The page copied by itself, after a press on something of its own.
        else void navigator.clipboard?.writeText(m.text).catch(() => {});
        return;
      case "tab":
        if (Date.now() > this.behind) this.on.tab(m.id);
        return;
      case "download": return this.on.download(m);
      case "trouble":
        this.taking = false;
        return this.set({ trouble: m.why, loading: false });
      case "crashed": return this.set({ is: "crashed", loading: false });
      case "taken": return this.set({ is: "taken" });
      case "over": return this.set({ is: "over", why: m.why });
    }
  }

  // --- pictures

  private decoder: VideoDecoder | null = null;
  private configured = "";
  private heads = new Map<number, Head>();
  private shown = 0;
  /** WebKitGTK keeps the last frames back until more arrive. One byte that says "show
   *  the previous picture again" pushes them out. How many are needed is found out by
   *  waiting; an engine that answers at once gets none. */
  private nudges = 0;
  private stills: Promise<unknown> = Promise.resolve();

  private still(): void {
    if (this.decoder && this.decoder.state !== "closed") this.decoder.close();
    this.decoder = null;
    this.configured = "";
    this.heads.clear();
    this.shown = 0;
  }

  private draw(img: VideoFrame | ImageBitmap, head: Head): void {
    const { canvas } = this;
    const [w, h] = "displayWidth" in img ? [img.displayWidth, img.displayHeight] : [img.width, img.height];
    if (canvas) {
      if (canvas.width !== w || canvas.height !== h) { canvas.width = w; canvas.height = h; }
      canvas.getContext("2d", { alpha: false })?.drawImage(img, 0, 0);
    }
    img.close();
    this.shown = head.n;
    this.tries = 0;
    if (this.state.is === "opening") this.set({ is: "live" });
  }

  private picture(data: ArrayBuffer): void {
    const long = new DataView(data).getUint16(0);
    const head = JSON.parse(new TextDecoder().decode(new Uint8Array(data, 2, long))) as Head;
    const body = new Uint8Array(data, 2 + long);
    // On arrival, not once drawn: a decoder may lose a frame, and the sender would wait
    // for it for ever.
    this.send({ t: "ack", n: head.n, ...(head.ack === undefined ? {} : { ack: head.ack }) });
    if (head.jpeg) {
      this.stills = this.stills.then(() => createImageBitmap(new Blob([body], { type: "image/jpeg" }))).then((img) => this.draw(img, head)).catch(() => {});
      return;
    }
    const decoder = (this.decoder ??= new VideoDecoder({
      output: (frame) => {
        const of = this.heads.get(frame.timestamp);
        if (!of) return frame.close();
        this.heads.delete(frame.timestamp);
        this.draw(frame, of);
      },
      error: () => { this.still(); this.send({ t: "lost" }); },
    }));
    // A decoder in WebKitGTK keeps its first size, so a new size begins it anew.
    const size = `${head.w}x${head.h}`;
    if (head.key && this.configured !== size) {
      if (decoder.state === "configured") decoder.reset();
      this.heads.clear();
      decoder.configure({ codec: CODEC, optimizeForLatency: true });
      this.configured = size;
    }
    // One that began in the middle has nothing to go by until a whole picture comes.
    if (!this.configured) return;
    this.heads.set(head.n * 16, head);
    decoder.decode(new EncodedVideoChunk({ type: head.key ? "key" : "delta", timestamp: head.n * 16, data: body }));
    this.push(head.n, this.nudges);
    this.stuck(decoder, head.n, this.nudges);
  }

  private push(n: number, times: number): void {
    for (let z = 1; z <= times; z++) this.decoder?.decode(new EncodedVideoChunk({ type: "delta", timestamp: n * 16 + z, data: new Uint8Array([0x88]) }));
  }

  private stuck(decoder: VideoDecoder, n: number, z: number): void {
    setTimeout(() => {
      if (this.decoder !== decoder || !this.heads.has(n * 16) || this.shown > n) return void this.heads.delete(n * 16);
      if (z < 8) {
        this.push(n, 1);
        this.nudges = Math.min(3, Math.max(this.nudges, z + 1));
        return this.stuck(decoder, n, z + 1);
      }
      this.heads.delete(n * 16);
      this.send({ t: "lost" });
    }, 40);
  }

  // --- what is done to it

  private resizing = 0;
  readonly resize = (w: number, h: number): void => {
    this.size = { w, h };
    clearTimeout(this.resizing);
    this.resizing = window.setTimeout(() => this.send({ t: "size", ...this.size }), 120);
  };

  private moved: Record<string, unknown> | null = null;
  private wheeled: { deltaX: number; deltaY: number } | null = null;
  private place(e: MouseEvent) {
    const r = this.canvas!.getBoundingClientRect();
    return { x: Math.round(e.clientX - r.left), y: Math.round(e.clientY - r.top), modifiers: mods(e) };
  }
  private readonly flush = (): void => {
    if (this.moved) this.send({ t: "mouse", e: this.moved });
    if (this.wheeled) this.send({ t: "mouse", e: this.wheeled });
    this.moved = this.wheeled = null;
  };
  /** As many as there are pictures are enough. */
  private soon(): void {
    if (!this.moved && !this.wheeled) requestAnimationFrame(this.flush);
  }
  readonly move = (e: MouseEvent): void => {
    this.soon();
    this.moved = { type: "mouseMoved", ...this.place(e), button: e.buttons & 1 ? "left" : "none", buttons: e.buttons };
  };
  readonly press = (e: MouseEvent, down: boolean): void => {
    this.flush();
    if (e.button > 2) {
      if (down) this.send({ t: e.button === 3 ? "back" : "on" });
      return;
    }
    if (down) this.behind = e.button === 1 || e.ctrlKey || e.metaKey ? Date.now() + 2000 : 0;
    if (down && this.state.list) this.set({ list: null });
    this.send({ t: "mouse", e: { type: down ? "mousePressed" : "mouseReleased", ...this.place(e), button: BUTTONS[e.button], buttons: e.buttons, clickCount: e.detail || 1 } });
  };
  readonly wheel = (e: WheelEvent): void => {
    this.soon();
    const by = e.deltaMode ? 40 : 1;
    const was = this.wheeled ?? { deltaX: 0, deltaY: 0 };
    this.wheeled = { type: "mouseWheel", ...this.place(e), deltaX: was.deltaX + e.deltaX * by, deltaY: was.deltaY + e.deltaY * by } as typeof was;
  };

  private looked: { x: number; y: number } | null = null;
  private taking = false;
  /** Begin to look for a part of the page, or end it. */
  readonly aim = (on: boolean): void => {
    this.taking = false;
    this.set({ aiming: on, pointed: null, part: null, list: null });
  };
  readonly pointAt = (x: number, y: number): void => {
    if (this.taking) return;
    if (!this.looked) requestAnimationFrame(() => { if (this.looked && !this.taking) this.send({ t: "point", ...this.looked }); this.looked = null; });
    this.looked = { x, y };
  };
  /** Take what is at a point, or in an area. */
  readonly take = (at: Box): void => {
    if (this.taking) return;
    this.taking = true;
    this.send({ t: "point", take: true, ...at });
  };

  /** A key in the field that stands for the page. False if it is the input method's
   *  or becomes a paste, and so is not to be stopped. */
  readonly keyDown = (e: KeyboardEvent): boolean => {
    if (e.isComposing || ["Dead", "Process", "Unidentified"].includes(e.key)) return false;
    const command = e.ctrlKey || e.metaKey;
    if (command && e.code === "KeyV") return false;
    // The layout must not matter: Ctrl+A is the same key under a Cyrillic one.
    const letter = command && !e.altKey ? /^Key([A-Z])$/.exec(e.code)?.[1] : undefined;
    if (letter) {
      if (letter === "C" || letter === "X") this.copy();
      const does = { A: "selectAll", C: "copy", X: "cut", Z: e.shiftKey ? "redo" : "undo", Y: "redo" }[letter];
      this.send({ t: "key", e: { type: "rawKeyDown", key: letter.toLowerCase(), code: e.code, windowsVirtualKeyCode: letter.charCodeAt(0), modifiers: mods(e), ...(does ? { commands: [does] } : {}) } });
      return true;
    }
    this.key(e, true);
    return true;
  };
  readonly keyUp = (e: KeyboardEvent): void => {
    if (!e.isComposing) this.key(e, false);
  };
  private key(e: KeyboardEvent, down: boolean): void {
    const text = !down ? "" : e.key.length === 1 && !e.ctrlKey && !e.metaKey ? e.key : e.key === "Enter" ? "\r" : "";
    this.send({ t: "key", e: {
      type: !down ? "keyUp" : text ? "keyDown" : "rawKeyDown", key: e.key, code: e.code, windowsVirtualKeyCode: /^(Key|Digit).$/.test(e.code) ? e.code.charCodeAt(e.code.length - 1) : e.keyCode,
      modifiers: mods(e), autoRepeat: e.repeat, location: e.location, ...(text ? { text, unmodifiedText: text } : {}),
    } });
  }
  readonly type = (text: string): void => {
    if (text) this.send({ t: "text", text });
  };

  /** The text comes later than the key is pressed, and by then nothing may be put on the
   *  clipboard any more, so what is put there is a promise of it. */
  private copy(): void {
    const text = new Promise<string>((done, fail) => {
      const timer = setTimeout(() => { this.copied = null; fail(new Error("nothing was copied")); }, 1500);
      this.copied = (it) => { clearTimeout(timer); this.copied = null; done(it); };
    });
    const blob = text.then((t) => new Blob([t], { type: "text/plain" }));
    blob.catch(() => {});
    if (typeof ClipboardItem === "function" && navigator.clipboard) void navigator.clipboard.write([new ClipboardItem({ "text/plain": blob })]).catch(() => {});
    else void text.then((t) => navigator.clipboard?.writeText(t)).catch(() => {});
  }

  readonly go = (url: string): void => {
    this.set({ trouble: null, ...(this.state.is === "crashed" ? { is: "opening" } : {}) });
    this.send({ t: "go", url });
  };
  readonly reload = (hard = false): void => {
    if (this.state.is === "crashed") this.set({ is: "opening" });
    this.send({ t: "reload", hard });
  };
  readonly pick = (i: number | null): void => {
    if (i !== null) this.send({ t: "pick", i });
    this.set({ list: null });
  };
  readonly answer = (accept: boolean, text = ""): void => {
    this.send({ t: "dialog", accept, text });
    this.set({ dialog: null });
  };
  readonly calm = (): void => this.set({ trouble: null });

  /** Give the page the files it asks for, or none. */
  readonly give = async (files: File[]): Promise<void> => {
    this.set({ file: null });
    const { ws } = this;
    this.send({ t: "files", files: files.map((f) => ({ name: f.name, size: f.size })) });
    try {
      for (const f of files) for (let at = 0; at < f.size; at += PIECE) {
        const piece = await f.slice(at, at + PIECE).arrayBuffer();
        // What is typed meanwhile goes the same way, and is not to wait for a whole file.
        while (ws && ws.bufferedAmount > 4 * PIECE) await new Promise((r) => setTimeout(r, 20));
        if (!ws || ws !== this.ws || ws.readyState !== 1) return;
        ws.send(piece);
      }
    } catch (why) {
      this.set({ trouble: `The file could not be read (${messageOf(why)}).` });
    }
  };
}

type Told =
  | { t: "at"; url: string; title: string; back: boolean; on: boolean }
  | { t: "loading" | "dialogOver" | "crashed" | "taken" }
  | { t: "cursor"; is: string }
  | ({ t: "select" } & List)
  | ({ t: "dialog" } & Dialog)
  | { t: "file"; several: boolean }
  | { t: "pointed"; is: Seen["pointed"] }
  | { t: "part"; is: Part }
  | { t: "copied"; text: string }
  | { t: "tab"; id: string }
  | ({ t: "download" } & Download)
  | { t: "trouble" | "over"; why: string };

/** An address as it is read: without what every one has. */
export const shortOf = (url: string) => (url === "about:blank" ? "" : url.replace(/^https?:\/\//, "").replace(/^([^/?#]+)\/$/, "$1"));
