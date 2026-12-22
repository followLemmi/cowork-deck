/** Shells for a person to run commands in, one beside a session (ADR-0020). They are
 *  the daemon's, so they go on while nobody looks, and a window that was reloaded or
 *  has lost its connection finds them again. What is drawn is in `Screen.ts`. */
import { codeOf, messageOf, type Heard, type Host } from "./host";
import type { Info } from "./model";

/** The session a shell is beside, and where that works. */
export interface Beside {
  id: string;
  cwd: string;
  workspaceId: string | null;
}

/** As `BESIDE` in the core has it, which ends them by it. */
export const shellOf = (session: string) => `shell:${session}`;

export interface ShellState {
  shown: boolean;
  at: "starting" | "open" | "ended" | "failed";
  problem: string | null;
}

/** What a shell prints on. */
export interface Screen {
  /** `read` is called when it is drawn. */
  write(bytes: Uint8Array, read: () => void): void;
  readonly size: { cols: number; rows: number };
  dispose(): void;
}

/** How much may wait to be drawn before no more is asked for. The daemon keeps the
 *  last of it, and the rest is what scrolled past faster than anyone could see. */
const BEHIND = 2 ** 20;

const bytesOf = (base64: string): Uint8Array => Uint8Array.from(atob(base64), (c) => c.charCodeAt(0));

export class Shell {
  private now: ShellState = { shown: true, at: "starting", problem: null };
  /** The screen, with what it is drawn by. Kept while another session is looked at. */
  screen: Screen | null = null;
  /** The person asked for it and has not got the focus yet. */
  wanted = true;
  /** It was there before this window looked: what it printed comes again. */
  found = false;
  readonly session: string;
  private seen = 0;
  private unread = 0;
  private paused = false;
  private typed = false;
  private keys = "";
  private sending = false;
  private size = { cols: 0, rows: 0 };

  constructor(private readonly host: Host, readonly beside: Beside, private readonly changed: () => void, private readonly forget: () => void) {
    this.session = shellOf(beside.id);
  }

  readonly read = (): ShellState => this.now;

  private set(to: Partial<ShellState>): void {
    this.now = { ...this.now, ...to };
    this.changed();
  }

  show(shown: boolean): void {
    this.wanted = shown;
    this.set({ shown });
  }

  /** Start it, or find it where it is running already. */
  async begin(screen: Screen): Promise<void> {
    if (this.screen) return;
    this.screen = screen;
    this.size = { ...screen.size };
    const { session, host } = this;
    const { cwd, workspaceId } = this.beside;
    try {
      const { sessions } = await host.call<{ sessions: Info[] }>("list_sessions");
      const there = sessions.find((s) => s.session === session);
      if (there && !there.exit) {
        this.found = true;
        await this.take();
      } else {
        if (there) await host.call("close_session", { session });
        await host.call("start_shell_session", { session, cwd, workspaceId, ...this.size });
      }
      this.opened();
    } catch (why) {
      const limit = /^terminal-limit:(\d+)$/.exec(messageOf(why));
      this.set({ at: "failed", problem: limit ? `${limit[1]} shells are open on this machine already. End one of them first.` : messageOf(why) });
    }
  }

  private opened(): void {
    // It may have ended before the call that started it returned.
    if (this.now.at === "starting") this.set({ at: "open", problem: null });
    this.resize(this.screen!.size);
    void this.send();
  }

  /** Be sent what it prints from where this window is, and be the one who types. */
  private async take(): Promise<void> {
    this.paused = false;
    await this.host.call("attach_session", { session: this.session, offset: this.seen });
    await this.host.call("claim_session", { session: this.session });
  }

  /** The connection is a new one, and it knows nothing of what the last one asked. */
  async restart(): Promise<void> {
    if (this.now.at !== "open") return;
    try {
      await this.take();
      this.opened();
      this.host.call("resize_session", { session: this.session, ...this.size }).catch(() => {});
    } catch (why) {
      // The daemon was started anew, and its shells ended with it.
      if (codeOf(why) === "no-session") this.ended();
      else if (codeOf(why) !== "closed") this.set({ problem: messageOf(why) });
    }
  }

  hear(heard: Extract<Heard, { kind: "output" | "ended" }>): void {
    if (heard.kind === "ended") return this.ended();
    const bytes = bytesOf(heard.data);
    const end = heard.offset + bytes.length;
    // What was on its way when it was asked for anew comes twice.
    if (end <= this.seen) return;
    const fresh = bytes.subarray(Math.max(0, this.seen - heard.offset));
    this.seen = end;
    this.unread += fresh.length;
    this.screen?.write(fresh, () => {
      this.unread -= fresh.length;
      if (this.paused && this.unread < BEHIND / 4) {
        this.paused = false;
        this.host.call("attach_session", { session: this.session, offset: this.seen }).catch(() => {});
      }
    });
    if (!this.paused && this.unread > BEHIND) {
      this.paused = true;
      this.host.call("detach_session", { session: this.session }).catch(() => {});
    }
  }

  private ended(): void {
    if (this.now.at === "ended") return;
    this.host.call("close_session", { session: this.session }).catch(() => {});
    // One that ended by itself has something to say about that.
    if (this.typed) this.gone();
    else this.set({ at: "ended" });
  }

  /** `answer`: the screen's own, to a program that asked it something. */
  type(data: string, answer = false): void {
    this.typed ||= !answer;
    this.keys += data;
    void this.send();
  }

  /** One call at a time, because two on their way may overtake each other. */
  private async send(): Promise<void> {
    if (this.sending || this.now.at !== "open") return;
    this.sending = true;
    try {
      while (this.keys) {
        const data = this.keys;
        this.keys = "";
        await this.write(data);
      }
      if (this.now.problem) this.set({ problem: null });
    } catch (why) {
      // A connection that closed says so itself, and an ended shell is about to.
      if (!["closed", "no-session"].includes(codeOf(why) ?? "")) this.set({ problem: messageOf(why) });
    } finally {
      this.sending = false;
    }
  }

  private async write(data: string): Promise<void> {
    const { session, host } = this;
    try {
      await host.call("write_session", { session, data });
    } catch (why) {
      // Another window has it, or had it and was closed, and then it is nobody's.
      // Whoever types has it now, at the size it has here.
      if (!["not-owner", "no-session"].includes(codeOf(why) ?? "")) throw why;
      await host.call("claim_session", { session });
      await host.call("resize_session", { session, ...this.size });
      await host.call("write_session", { session, data });
    }
  }

  resize({ cols, rows }: { cols: number; rows: number }): void {
    if (cols === this.size.cols && rows === this.size.rows && !this.found) return;
    this.size = { cols, rows };
    if (this.now.at === "open") this.host.call("resize_session", { session: this.session, cols, rows }).catch(() => {});
  }

  private gone(): void {
    this.screen?.dispose();
    this.forget();
  }

  /** How many commands run in it, to ask before they are ended. */
  readonly jobs = (): Promise<number> => this.host.call<number>("session_jobs", { session: this.session });

  async end(): Promise<void> {
    if (this.now.at === "open") await this.host.call("close_session", { session: this.session });
    this.gone();
  }
}

export class Shells {
  private all = new Map<string, Shell>();
  private watchers = new Set<() => void>();

  constructor(private readonly host: Host) {}

  readonly watch = (tell: () => void): (() => void) => {
    this.watchers.add(tell);
    return () => { this.watchers.delete(tell); };
  };
  private readonly tell = () => { for (const tell of this.watchers) tell(); };

  readonly of = (session: string): Shell | null => this.all.get(session) ?? null;
  readonly stateOf = (session: string): ShellState | null => this.of(session)?.read() ?? null;

  /** Show the shell beside a session, and make it if there is none, or hide it. */
  toggle(beside: Beside): void {
    const shell = this.of(beside.id);
    if (shell) return shell.show(!shell.read().shown);
    this.all.set(beside.id, new Shell(this.host, beside, this.tell, () => {
      this.all.delete(beside.id);
      this.tell();
    }));
    this.tell();
  }

  hear(heard: Extract<Heard, { kind: "output" | "ended" }>): void {
    for (const shell of this.all.values()) if (shell.session === heard.session) shell.hear(heard);
  }

  restart(): void {
    for (const shell of this.all.values()) void shell.restart();
  }
}
