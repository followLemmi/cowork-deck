/** Actions: commands of a project that a person starts by name, in its folder and every
 *  copy of it. Nothing here knows of a screen. */
import { codeOf, messageOf, type Host } from "./host";
import type { Status } from "./model";

export interface Action { id: string; name: string; command: string }

/** The project's own folder, or a copy, which has a name. */
export interface Where { folder: string; name: string | null }

export interface ActionRecord extends Where {
  went: "waiting" | "running" | "ok" | "failed" | "stopped";
  ms: number;
  /** The end of what it printed. */
  tail: string;
}

/** The last time one was started. */
export interface Round { command: string; startedMs: number; endedMs: number | null; records: ActionRecord[] }
export interface ActionsOf { workspaceId: string; actions: Action[]; rounds: Record<string, Round> }

export interface ActionsState {
  /** `null` until it is read, and for a core that has none. */
  all: ActionsOf[] | null;
  problem: string | null;
}

export const MARK_OF: Record<ActionRecord["went"], Status> = { waiting: "planned", running: "working", ok: "finished", failed: "failed", stopped: "ended" };

/** How it stands or went, in all of its places together. */
export function standing(r: Round): { status: Status; says: string } {
  const of = r.records.length;
  const count = (went: ActionRecord["went"]) => r.records.filter((x) => x.went === went).length;
  const [failed, stopped, left] = [count("failed"), count("stopped"), count("waiting") + count("running")];
  const some = (n: number, word: string) => (of === 1 ? word[0].toUpperCase() + word.slice(1) : n === of ? `${word[0].toUpperCase()}${word.slice(1)} in all ${of}` : `${n} of ${of} ${word}`);
  if (r.endedMs === null) return { status: "working", says: of === 1 ? "Running" : `${of - left} of ${of} done${failed ? `, ${failed} failed` : ""}` };
  if (failed) return { status: "failed", says: some(failed, "failed") };
  if (stopped) return { status: "ended", says: some(stopped, "stopped") };
  return { status: "finished", says: some(of, "done") };
}

export class Actions {
  private state: ActionsState = { all: null, problem: null };
  private watchers = new Set<() => void>();
  private asked = 0;

  constructor(private readonly host: Host) {}

  readonly read = (): ActionsState => this.state;
  readonly watch = (tell: () => void): (() => void) => {
    this.watchers.add(tell);
    if (this.watchers.size === 1) void this.refresh();
    return () => this.watchers.delete(tell);
  };
  readonly changed = (): void => { if (this.watchers.size) void this.refresh(); };

  readonly refresh = async (): Promise<void> => {
    const mine = ++this.asked;
    try {
      const all = await this.host.call<ActionsOf[]>("list_actions");
      if (mine === this.asked) this.set({ all, problem: null });
    } catch (why) {
      if (mine === this.asked) this.set(codeOf(why) === "unknown-method" ? { all: null, problem: null } : { ...this.state, problem: messageOf(why) });
    }
  };

  readonly of = (workspaceId: string): ActionsOf | undefined => this.state.all?.find((a) => a.workspaceId === workspaceId);
  readonly places = (workspaceId: string) => this.host.call<Where[]>("list_places", { workspaceId });
  readonly save = async (workspaceId: string, actions: Action[]): Promise<void> => {
    await this.host.call("save_actions", { workspaceId, actions });
    await this.refresh();
  };
  /** In every place, or in these folders. */
  readonly run = async (workspaceId: string, id: string, folders: string[] | null = null): Promise<void> => {
    await this.host.call("run_action", { workspaceId, id, folders });
    await this.refresh();
  };
  readonly stop = (workspaceId: string, id: string) => this.host.call("stop_action", { workspaceId, id });

  private set(state: ActionsState): void {
    this.state = state;
    this.watchers.forEach((tell) => tell());
  }
}
