/** Dictating a message: the microphone of the machine the person sits at, whichever one is
 *  looked at. The other half is `hearing` in the core (ADR-0037). */
import { createContext } from "react";
import { messageOf, type Host } from "./host";
import type { CommandsOf } from "./Slash";

/** `hearing::Shown`. */
export interface Hearing {
  unable: string | null;
  model: { state: "absent" | "partial" | "present"; have: number; total: number } | null;
  fetching: { got: number; total: number } | null;
  problem: string | null;
  recording: { seconds: number; level: number; ended: boolean } | null;
}

/** What is said in one go, in seconds. */
export const LONGEST = 600;

export interface Dictating {
  /** The draft it is for, or `null` while there is none. */
  draft: string | null;
  /** `asks`: the model is to be downloaded first. */
  at: "off" | "opening" | "asks" | "hears" | "writes";
  hearing: Hearing | null;
  /** Why it went wrong, for the draft it is for. */
  problem: string | null;
}

const OFF: Dictating = { draft: null, at: "off", hearing: null, problem: null };

/** One for the window, since there is one microphone. */
export class Dictation {
  private state = OFF;
  private watchers = new Set<() => void>();
  private timer: ReturnType<typeof setTimeout> | undefined;
  private done: (() => void) | null = null;

  /** `here` is the daemon of this machine. */
  constructor(private readonly here: Host) {}

  readonly read = (): Dictating => this.state;
  readonly watch = (tell: () => void): (() => void) => {
    this.watchers.add(tell);
    return () => { this.watchers.delete(tell); };
  };
  private set(change: Partial<Dictating>): void {
    this.state = { ...this.state, ...change };
    for (const tell of this.watchers) tell();
  }

  /** Begin for a draft. `there` is where the names are, and `put` takes what was said. */
  readonly start = async (draft: string, there: Host | null, of: CommandsOf | undefined, put: (words: string) => void): Promise<void> => {
    if (this.state.at === "hears" || this.state.at === "writes" || this.state.at === "opening") return;
    this.set({ ...OFF, draft, at: "opening" });
    this.done = () => void this.write(there, of, put);
    try {
      const hearing = await this.here.call<Hearing>("read_dictation");
      if (hearing.unable) return this.fail(hearing.unable);
      if (hearing.model?.state !== "present") {
        this.set({ at: "asks", hearing });
        return this.look();
      }
      await this.here.call("start_dictation");
      this.set({ at: "hears", hearing });
      this.look();
    } catch (why) {
      this.fail((why as { code?: string }).code === "unknown-method" ? "The deck on this machine is older than its window. Start it again to dictate." : messageOf(why));
    }
  };

  /** That is all of it. */
  readonly end = (): void => { if (this.state.at === "hears") this.done?.(); };

  /** Never mind. */
  readonly drop = (): void => {
    const { at } = this.state;
    clearTimeout(this.timer);
    this.set(OFF);
    if (at === "hears") this.here.call("drop_dictation").catch(() => {});
  };

  readonly fetch = async (): Promise<void> => {
    try {
      await this.here.call("fetch_dictation");
      await this.again();
    } catch (why) {
      this.fail(messageOf(why));
    }
  };

  private fail(problem: string): void {
    clearTimeout(this.timer);
    this.set({ at: "off", hearing: null, problem });
  }

  /** Ask again for as long as something goes on, which is also what keeps it going. */
  private look(): void {
    clearTimeout(this.timer);
    this.timer = setTimeout(() => void this.again().catch((why) => this.fail(messageOf(why))), this.state.at === "hears" ? 80 : 400);
  }
  private async again(): Promise<void> {
    const { at } = this.state;
    if (at !== "hears" && at !== "asks") return;
    const hearing = await this.here.call<Hearing>("read_dictation");
    if (this.state.at !== at) return;
    if (at === "hears") {
      if (!hearing.recording) return this.fail("The recording broke off, and nothing of it is left.");
      if (hearing.recording.ended || hearing.recording.seconds >= LONGEST) return this.end();
    } else if (hearing.model?.state === "present" && !hearing.fetching) {
      // Not begun by itself: whoever waited for it may be talking to somebody by now.
      return this.set(OFF);
    }
    this.set({ hearing });
    this.look();
  }

  private async write(there: Host | null, of: CommandsOf | undefined, put: (words: string) => void): Promise<void> {
    clearTimeout(this.timer);
    this.set({ at: "writes" });
    try {
      // What it is called there is worth a moment, and no more than that.
      const names = there && of ? there.call<string[]>("list_words", of).catch(() => []) : Promise.resolve([]);
      const words = await Promise.race([names, new Promise<string[]>((r) => setTimeout(() => r([]), 2000))]);
      put(await this.here.call<string>("end_dictation", { words }));
      this.set(OFF);
    } catch (why) {
      this.fail(messageOf(why));
    }
  }
}

/** `null` where there is no microphone to ask for: a phone has one in its keyboard. */
export const DictationIn = createContext<Dictation | null>(null);

/** `text` with `words` put in between `from` and `to`, and where the caret is then. */
export function putIn(text: string, from: number, to: number, words: string): { text: string; at: number } {
  const [before, after] = [text.slice(0, from), text.slice(to)];
  const said = (before && !/\s$/.test(before) ? " " : "") + words + (after && !/^[\s.,;:!?)]/.test(after) ? " " : "");
  return { text: before + said + after, at: before.length + said.length };
}

export const clock = (seconds: number): string => `${Math.floor(seconds / 60)}:${String(seconds % 60).padStart(2, "0")}`;
