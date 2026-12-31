/** One conversation, followed for as long as somebody looks at it. The other half
 *  is `conversation` in the core, which says how following works. */
import type { Host } from "./host";
import { codeOf, messageOf } from "./host";
import type { Attached } from "./attach";
import type { Listed } from "./model";

export type Progress = "running" | "done" | "failed";

interface Placed {
  id: number;
  /** The subagent item this belongs to. */
  parent?: number;
}

/** `Body` in the core. */
export type Item = Placed & (
  | { kind: "person"; text: string; files?: Attached[]; from?: Sender }
  | { kind: "text" | "note" | "failure"; text: string }
  | { kind: "tool"; tool: string; input: Record<string, unknown>; progress: Progress; output: string | null }
  | { kind: "subagent"; title: string; agentType: string; progress: Progress; now: string | null; tokens: number }
  | { kind: "other"; name: string; data: unknown }
);
export type Of<K extends Item["kind"]> = Extract<Item, { kind: K }>;

/** A session that says something in place of a person. */
export interface Sender {
  session: string;
  title: string;
  /** Where it is, if that is another machine. */
  machine?: { id: string; name: string };
}

export interface Question {
  question: string;
  header?: string;
  multiSelect?: boolean;
  options?: { label: string; description?: string }[];
}

export interface Ask {
  id: string;
  item: number | null;
  tool: string;
  input: Record<string, unknown>;
  reason: string | null;
  by: string | null;
  canAlways: boolean;
  /** Whether to start the sessions in `input`, or whether those started may use more or
   *  write to each other again. */
  about?: "plan" | "budget" | "messages";
}

export interface Reply {
  allow: boolean;
  always?: boolean;
  message?: string;
  answers?: Record<string, string>;
}

export interface Queued {
  id: string;
  text: string;
  files?: Attached[];
  from?: Sender;
}

/** What an agent is at between two items. */
export type Activity = "copying" | "waiting" | "starting" | "thinking" | "sessions" | "background" | "preparing" | "writing";

/** That for a person. What it writes is seen. */
export const DOING: Record<Activity, string | null> = {
  copying: "Making a copy of the project", waiting: "Waiting for room on", starting: "Starting the agent", thinking: "Thinking",
  sessions: "Waiting for the sessions it started", background: "Waiting for a command to finish", preparing: "Preparing the next step", writing: null,
};

export interface Head extends Listed {
  busy: boolean;
  activity: Activity | null;
  /** The command it left running, which it goes on after. */
  waitsFor?: string;
  stopping: boolean;
  asks: Ask[];
  queue: Queued[];
  held: boolean;
  /** What the agent runs in, by its name for a person. */
  runtime: string;
  mode: Mode;
  /** The model it was given, `""` for what its runtime is set to. `null` where there is no
   *  choosing, and nothing from an older background service. */
  ledBy?: string | null;
  /** And its full name, once the runtime has said it. */
  model?: string | null;
}

/** How far the agent goes without asking: a chat reads, and a task asks before every
 *  change or has a free hand in its own copy. */
export type Mode = "reads" | "asks" | "edits";

type Update = Head & { items: Item[]; rev: number; more: boolean };

export interface ChatState {
  /** `null` until it has been read once. */
  head: Head | null;
  items: Item[];
  /** Why it cannot be read just now. */
  problem: string | null;
  /** It was removed. */
  gone: boolean;
}

/** Before reading is tried again after it failed. */
const PAUSE = 2000;

export class Chat {
  private state: ChatState = { head: null, items: [], problem: null, gone: false };
  private watchers = new Set<() => void>();
  private since = 0;
  /** Counts beginnings, so that what is left of an earlier one is not listened to. */
  private round = 0;
  private following = false;

  constructor(private readonly host: Host, readonly session: string) {}

  readonly read = (): ChatState => this.state;

  readonly watch = (tell: () => void): (() => void) => {
    this.watchers.add(tell);
    if (!this.following) void this.follow();
    return () => this.watchers.delete(tell);
  };

  private set(change: Partial<ChatState>): void {
    this.state = { ...this.state, ...change };
    for (const tell of this.watchers) tell();
  }

  /** The connection is a new one, and the core's count may have begun anew. */
  restart(): void {
    this.round++;
    this.since = 0;
    this.following = false;
    if (this.watchers.size > 0) void this.follow();
  }

  private async follow(): Promise<void> {
    const round = this.round;
    this.following = true;
    // By id, which is their place. Told of only when there is no more to come at
    // once, because a page can hold a later item and not the one before it.
    let items = [...this.state.items];
    while (round === this.round && this.watchers.size > 0 && !this.state.gone) {
      try {
        const since = this.since;
        const { items: changed, rev, more, ...head } = await this.host.call<Update>("read_conversation", { session: this.session, since });
        if (round !== this.round) return;
        if (since === 0) items = [];
        for (const item of changed) items[item.id] = item;
        this.since = rev;
        if (!more) this.set({ head, items: items.filter(Boolean), problem: null });
      } catch (why) {
        if (round !== this.round) return;
        const code = codeOf(why);
        // The connection says so itself, and `restart` follows.
        if (code === "closed") return;
        if (code === "no-session") this.set({ gone: true });
        else {
          this.set({ problem: messageOf(why) });
          await new Promise((r) => setTimeout(r, PAUSE));
        }
      }
    }
    if (round === this.round) this.following = false;
  }

  private call(method: string, params: object = {}): Promise<unknown> {
    return this.host.call(method, { session: this.session, ...params });
  }

  readonly send = (text: string, files: string[] = []) => this.call("send_message", { text, files });
  readonly sendQueued = (message: string) => this.call("send_queued_message", { message });
  readonly unqueue = (message: string) => this.call("unqueue_message", { message });
  /** With `below`, whatever it started as well. */
  readonly stop = (below = false) => this.call("stop_conversation", { below });
  /** From its next step on. */
  readonly chooseModel = (model: string) => this.call("choose_model", { model });
  readonly answer = (ask: string, reply: Reply) => this.call("answer_conversation", { ask, reply });
  readonly remove = () => this.call("remove_conversation");
}
