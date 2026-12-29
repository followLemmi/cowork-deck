/** Automations: a saved prompt, what starts it, and its runs. Nothing here knows of a
 *  screen. */
import { parsePlaceholders } from "./placeholders";
import type { Host } from "./host";
import { messageOf } from "./host";
import type { Status } from "./model";

export interface Clock { hour: number; minute: number }

/** `SchedulePreset` in the core. A weekday is 0 for Sunday. */
export type Rule =
  | { kind: "often"; minutes: number; from?: Clock; to?: Clock }
  | { kind: "hourly"; minute: number }
  | { kind: "daily"; hour: number; minute: number }
  | { kind: "weekly"; weekday: number; hour: number; minute: number };

/** `runs::RunRecord` in the core, as far as it is shown. */
export interface Run {
  runId: string;
  startedAt: number;
  closedAt: number | null;
  trigger: "manual" | "runNow" | "schedule" | "resume";
  status: "running" | "ended" | "error" | "interrupted" | "failed-to-launch";
  skillId: string;
  /** What the automation was called then. */
  name: string;
  workspaceId: string | null;
  sessionId: string | null;
  params: Record<string, string>;
  /** The last thing its agent said. */
  result: string | null;
  /** Why nothing came of it: a code of {@link WHY}, or words. */
  reason: string | null;
  /** When it was due, for one that ran late or was skipped. */
  due?: number;
}

/** `Skill` in the core: it was called a scenario, and is kept as one. */
export interface Automation {
  id: string;
  name: string;
  icon: string;
  prompt: string;
  /** `null` for one that is asked where to run each time. */
  workspaceId: string | null;
  schedule?: { preset: Rule; defaults: Record<string, string>; enabled: boolean } | null;
  /** Its runs are tasks, each with a copy of its own. Else they are chats and only read. */
  works?: boolean;
  /** The agent profile that does it. The project's own when there is none. */
  profile?: string | null;
  nextMs: number | null;
  last: Run | null;
}

/** As it is saved. */
export type Saved = Omit<Automation, "nextMs" | "last">;

/** What is asked for at the start of a run. */
export const asked = (prompt: string): string[] => parsePlaceholders(prompt);

export const DAYS = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"] as const;

const two = (n: number) => String(n).padStart(2, "0");
export const clock = (hour: number, minute: number) => `${two(hour)}:${two(minute)}`;

/** "9", "9:30", "09.30" or "0930" as an hour and a minute. */
export function timeIn(text: string): { hour: number; minute: number } | null {
  const m = /^\s*(\d{1,2})(?:[:.]?([0-5]\d))?\s*$/.exec(text);
  const hour = m ? Number(m[1]) : 24;
  return hour < 24 ? { hour, minute: Number(m![2] ?? 0) } : null;
}

export function sayRule(r: Rule): string {
  if (r.kind === "often") {
    const [from, to] = [r.from, r.to].map((c) => c && clock(c.hour, c.minute));
    const hours = from && to ? `, from ${from} to ${to}` : from ? `, from ${from} on` : to ? `, until ${to}` : "";
    return `${r.minutes === 1 ? "Every minute" : `Every ${r.minutes} minutes`}${hours}`;
  }
  if (r.kind === "hourly") return r.minute ? `Every hour at ${r.minute} past` : "Every hour, on the hour";
  const at = clock(r.hour, r.minute);
  return r.kind === "daily" ? `Every day at ${at}` : `Every ${DAYS[r.weekday] ?? "week"} at ${at}`;
}

const DAY = 86_400_000;
const midnight = (ms: number) => new Date(ms).setHours(0, 0, 0, 0);

/** "today 09:00", "yesterday 09:00", "Monday 09:00", "3 Mar 09:00". */
export function sayWhen(ms: number, now: number): string {
  const at = new Date(ms);
  const days = Math.round((midnight(ms) - midnight(now)) / DAY);
  const day = days === 0 ? "today" : days === 1 ? "tomorrow" : days === -1 ? "yesterday"
    : Math.abs(days) < 7 ? DAYS[at.getDay()] : at.toLocaleDateString("en-GB", { day: "numeric", month: "short" });
  return `${day} ${clock(at.getHours(), at.getMinutes())}`;
}

/** "4 min", "3 h", "2 days". */
export function long(ms: number): string {
  const minutes = Math.round(ms / 60_000);
  if (minutes < 1) return `${Math.max(1, Math.round(ms / 1000))} s`;
  if (minutes < 60) return `${minutes} min`;
  const hours = Math.round(minutes / 60);
  if (hours < 48) return `${hours} h`;
  return `${Math.round(hours / 24)} days`;
}

/** Why a run did not begin. The first two are nobody's fault. */
const WHY: Record<string, string> = {
  missed: "the machine was off, and more than twelve hours had passed",
  "skipped-overlap": "the run before it was still going",
  low: "little was left of the model's limits",
  "no-workspace": "its project is not on the list any more",
  "no-local-path": "its project has no folder on this machine",
  "not-scheduled": "its schedule had just been switched off",
  "claude-not-found": "Claude Code was not found",
  "failed-to-start": "its session did not start",
};

export const skipped = (r: Run) => r.status === "failed-to-launch" && ["missed", "skipped-overlap", "low"].includes(r.reason ?? "");

/** "3 h late", for one that ran but not on time. */
export const lateBy = (r: Run) => (r.due && r.status !== "failed-to-launch" ? `${long(r.startedAt - r.due)} late` : null);

/** What became of a run that is out of the ordinary: late, skipped, failed. */
export function sayRun(r: Run, now: number): string | null {
  const why = r.reason && (WHY[r.reason] ?? r.reason);
  const due = r.due ? sayWhen(r.due, now) : null;
  if (r.status === "failed-to-launch") {
    return `${skipped(r) ? "Skipped" : "Did not run"}${due ? `, due ${due}` : ""}: ${why ?? "nobody knows why"}`;
  }
  const late = due && `Ran ${long(r.startedAt - r.due!)} late, due ${due}`;
  const end = r.status === "error" ? `Failed${why ? `: ${why}` : ""}`
    : r.status === "interrupted" ? (r.reason === "stopped" ? "Stopped" : why ? `Cut off: ${why}` : "Cut off when the machine or Cowork stopped") : null;
  return [late, end].filter(Boolean).join(". ") || null;
}

/** The first line of what it said, without the marks of Markdown. */
export const firstLine = (r: Run) => r.result?.split("\n").map((l) => l.replace(/^[#>*\s-]+|\*\*|`/g, "").trim()).find(Boolean) ?? null;

export function markOf(r: Run): Status {
  switch (r.status) {
    case "running": return "working";
    case "ended": return "finished";
    case "error": return "failed";
    case "interrupted": return "ended";
    default: return skipped(r) ? "ended" : "failed";
  }
}

/** Why it cannot be saved yet, by the field that is to be mended. */
export function missing(a: Saved): { field: string; why: string } | null {
  if (!a.name.trim()) return { field: "name", why: "Give it a name." };
  if (!a.prompt.trim()) return { field: "prompt", why: "Say what the agent is to do." };
  if (!a.schedule) return null;
  if (!a.workspaceId) return { field: "project", why: "On a schedule it runs in one project. Choose which." };
  const empty = asked(a.prompt).find((n) => !a.schedule!.defaults[n]?.trim());
  return empty ? { field: empty, why: `Nobody is there to say what “${empty}” is when it runs on a schedule. Fill it in.` } : null;
}

export interface State {
  all: Automation[] | null;
  /** The newest first. */
  runs: Run[] | null;
  problem: string | null;
}

/** Those of one machine, read when somebody looks and again when a run begins or ends. */
export class Automations {
  private state: State = { all: null, runs: null, problem: null };
  private watchers = new Set<() => void>();
  private asked = 0;

  constructor(private readonly host: Host) {}

  readonly read = (): State => this.state;
  readonly watch = (tell: () => void): (() => void) => {
    this.watchers.add(tell);
    if (this.watchers.size === 1) void this.refresh();
    return () => this.watchers.delete(tell);
  };

  readonly changed = (): void => { if (this.watchers.size) void this.refresh(); };

  readonly refresh = async (): Promise<void> => {
    const mine = ++this.asked;
    try {
      const [all, runs] = await Promise.all([this.host.call<Automation[]>("list_automations"), this.host.call<Run[]>("list_runs", { workspaceId: null, skillId: null })]);
      if (mine === this.asked) this.set({ all, runs, problem: null });
    } catch (why) {
      if (mine === this.asked) this.set({ ...this.state, problem: messageOf(why) });
    }
  };

  readonly save = async (a: Saved): Promise<void> => {
    const { id, name, icon, prompt, workspaceId, schedule, works, profile } = a;
    await this.host.call("save_skill", { sk: { id, name: name.trim(), icon, prompt, workspaceId, schedule: schedule ?? undefined, works: !!works, profile: profile ?? undefined } });
    await this.refresh();
  };

  readonly remove = async (id: string): Promise<void> => {
    await this.host.call("remove_skill", { id });
    await this.refresh();
  };

  /** Forget its runs. Their sessions stay. */
  readonly forget = async (id: string): Promise<void> => {
    await this.host.call("delete_skill_history", { skillId: id, workspaceId: null });
    await this.refresh();
  };

  private set(state: State): void {
    this.state = state;
    this.watchers.forEach((tell) => tell());
  }
}
