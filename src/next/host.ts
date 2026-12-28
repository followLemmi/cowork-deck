/** What the interface stands on: one connection to one daemon, of this machine or
 *  of another that paired it.
 *
 *  Everything in `src/next` is written against this and nothing else, so that the
 *  same interface can reach another machine's daemon, or run in a browser. The app's
 *  implementation is `tauri-host.ts`, the only module here that may import Tauri
 *  (ADR-0021); `tests/next/host.test.ts` holds the rest to that. */

/** What the daemon said about itself when it was greeted. */
export interface Core {
  version: string;
  /** It is of another release and goes on running for the sake of its sessions. */
  outdated: boolean;
}

/** Straight to another machine, through a relay, or through ssh when neither gets there. */
export type Way = "direct" | "relayed" | "ssh";

/** What the daemon sends unasked. `closed` is the last thing a connection says. */
export type Heard =
  | { kind: "event"; event: string; data: unknown }
  /** What a shell printed, in base64, and where that is in all it printed. */
  | { kind: "output"; session: string; offset: number; data: string }
  | { kind: "ended"; session: string }
  /** Which way the connection to another machine goes. */
  | { kind: "route"; way: Way }
  | { kind: "closed" };

/** Why there is no connection. `message` is for a person. */
export interface NotAttached {
  kind: "version" | "refused" | "inUse" | "didNotStart" | "unreachable" | "notPaired";
  message: string;
}

/** Why a call came to nothing. `message` is for a person, `code` is for matching. */
export interface CallFailed {
  code: string;
  message: string;
}

export interface Editor { id: string; name: string }

export interface Host {
  /** PROTOTYPE (#717): how long a lost connection is left alone. */
  pause?: number;
  /** Connect, or connect anew. Rejects with {@link NotAttached}. */
  attach(heard: (heard: Heard) => void): Promise<Core>;
  /** Call a method of the daemon. Rejects with {@link CallFailed}. */
  call<T>(method: string, params?: Record<string, unknown>): Promise<T>;
  /** Show a page in the person's browser. Only for `http` and `https`. */
  open(url: string): void;
  /** Draw everything in the window `by` times as large. */
  zoom(by: number): void;
  /** Say on the dock or the taskbar how many sessions need the person. */
  badge(count: number): void;
  /** Tell the person outside the window, and whether they clicked on it. Resolves when
   *  the notification is gone, which may be hours later. */
  notify(title: string, body: string): Promise<boolean>;
  /** Open `port` of the daemon's machine on this one's `localhost`, and the port it
   *  has here: the same where that was free. Rejects with a message. */
  forward(port: number): Promise<number>;
  /** Stop opening it here. */
  unforward(port: number): Promise<void>;
  /** The code editors on this machine, the one to offer first. */
  editors(): Promise<Editor[]>;
  /** Open a file of this machine in one of them, with `folder` around it. */
  edit(editor: string, folder: string, path: string, line: number): Promise<void>;
}

/** The text of whatever was thrown: one of the two above, or a defect. */
export function messageOf(why: unknown): string {
  if (typeof why === "object" && why !== null && "message" in why) return String(why.message);
  return String(why);
}

/** The `code` of a {@link CallFailed}, or null for anything else. */
export function codeOf(why: unknown): string | null {
  return typeof why === "object" && why !== null && "code" in why ? String(why.code) : null;
}
