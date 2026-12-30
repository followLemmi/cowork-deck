/** What the interface stands on: one connection to one daemon, of this machine or
 *  of another that paired it.
 *
 *  Everything in `src/next` is written against this and nothing else, so that the
 *  same interface can reach another machine's daemon, or run in a browser. The app's
 *  implementation is `tauri-host.ts`, the only module here that may import Tauri
 *  (ADR-0021); `tests/next/host.test.ts` holds the rest to that. */

import type { Ear } from "./dictation";
import type { Machine } from "./Machines";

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

/** What a phone has of its own, having no daemon. */
export interface PhoneSide {
  /** What it is paired with, the first of them in the place of "this machine". The same
   *  array until it changes. */
  machines(): Machine[];
  watch(tell: () => void): () => void;
  /** Pair with the machine that showed `ticket`. Rejects with a message. */
  pair(ticket: string): Promise<Machine>;
  forget(id: string): Promise<void>;
  /** Whether it is told while the page is closed. `unable` is a browser that cannot, and
   *  `refused` one where the person said no. */
  told(): Promise<"on" | "off" | "unable" | "refused">;
  tell(on: boolean): Promise<void>;
  /** Which page this is, for telling what is wrong with it. */
  build: string;
  /** Its microphone, for a machine to write down what it hears. Called while the person's
   *  finger is on the button. */
  ear(there: Host): Ear;
  /** Hear which session a notification was pressed for. */
  wanted(go: (machine: string, session: string) => void): () => void;
}

export interface Editor { id: string; name: string }

export interface Host {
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
  /** How long to wait before connecting anew, where it is not as long as usual. */
  pause?: number;
  /** The address of the empty frame a page an agent made is shown in: `phone/public/mockup.html`. */
  mockup?: string;
  /** Newer releases of the app, on the machine the window is on. `check` is null when there
   *  is none, or when this copy was not installed from one; `alone`: nobody is asked for a password. `install` starts the app anew,
   *  and rejects with a message. The same object for as long as the host is. */
  update?: { check(): Promise<{ version: string; alone: boolean } | null>; install(): Promise<void> };
  /** Set where this is a phone. */
  phone?: PhoneSide;
}

/** What the core says of GitHub in a word, somewhere in the message. */
const MARKS: [mark: string, says: string][] = [
  ["no-account", "gh is not signed in where this project is from. Run gh auth login in a terminal."],
  ["no-auth", "GitHub no longer accepts this project's account. Sign in again with gh auth login in a terminal."],
  ["gh-not-found", "GitHub is reached with its own tool, gh, which is not on this machine."],
];

/** The text of whatever was thrown: one of the two above, or a defect. */
export function messageOf(why: unknown): string {
  const said = typeof why === "object" && why !== null && "message" in why ? String(why.message) : String(why);
  return MARKS.find(([mark]) => said.includes(mark))?.[1] ?? said;
}

/** The `code` of a {@link CallFailed}, or null for anything else. */
export function codeOf(why: unknown): string | null {
  return typeof why === "object" && why !== null && "code" in why ? String(why.code) : null;
}
