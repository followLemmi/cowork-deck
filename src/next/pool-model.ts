/** The pool of a session (ADR-0035): what `list_pools` says of its tasks and of the
 *  questions to the person, and what is made of it. */
import type { Attached } from "./attach";
import { sayWhen } from "./automations";
import { statusOf, type Pull, type Reported, type Status } from "./model";

/** `Table` in the core: the model of each role, by the name Claude Code takes. An empty
 *  one is whatever it is set to. */
export type Roles = Record<"lead" | "review" | "hard" | "code" | "gather", string>;

export interface Report {
  /** How it looks, before and after, where it can be seen. */
  pictures?: { about: string; file: Attached }[];
  changed: string;
  checked: string;
  /** Why nobody reviewed it, if nobody did. */
  unreviewed?: string;
}

/** `TaskView` in the core: a task as it is kept, and how it stands now. */
export interface PoolTask {
  n: number;
  title: string;
  brief: string;
  /** Those that are to be done before it starts. */
  after?: number[];
  /** The session does it itself, in the project's folder. */
  own?: boolean;
  stage: "ready" | "started" | "aside" | "done" | "dropped";
  role?: keyof Roles;
  /** The task whose changes it reviews. */
  of?: number;
  /** What was tried and did not work out, each time. */
  tried?: string[];
  /** Why it is to be reviewed before it is merged. */
  risk?: string;
  /** The one that works on it. */
  session?: string;
  task?: string;
  /** Why it could not be started. */
  trouble?: string;
  report?: Report;
  accepted?: boolean;
  /** What its agent is at. */
  state?: Reported;
  /** It starts or goes on then, when the model's limits renew. */
  until?: number;
  branch?: string;
  /** Its working copy, while there is one. */
  copy?: string;
  pull?: Pull;
}

/** `Question` in the core. */
export interface PoolQuestion {
  n: number;
  task?: number;
  from: string;
  text: string;
  options?: string[];
  /** What the agent does until it is answered. Without it the task stands. */
  chose?: string;
  why?: string;
  /** Nothing is merged before the answer. */
  dear?: boolean;
  askedMs: number;
  closed?: { person: boolean; how: string; atMs: number };
}

export interface Pool {
  session: string;
  tasks: PoolTask[];
  questions: PoolQuestion[];
}

/** Something stands still until the person has answered it. */
export const holds = (q: PoolQuestion) => !q.closed && (!!q.dear || !q.chose);

/** What is not answered, with what holds something first and then as it was asked. */
export const openOf = (pool: Pool): PoolQuestion[] =>
  pool.questions.filter((q) => !q.closed).sort((a, b) => Number(holds(b)) - Number(holds(a)) || a.askedMs - b.askedMs);

/** What is done and was not looked at yet. */
export const finishedOf = (pool: Pool): PoolTask[] => pool.tasks.filter((t) => t.stage === "done" && !t.accepted);

/** What is wanted, for a count of how far it is. */
export const wantedOf = (pool: Pool): PoolTask[] => pool.tasks.filter((t) => t.stage !== "dropped");

export const isAtWork = (t: PoolTask) => t.stage === "started" && (t.state === "working" || t.state === "waitingInput");

export function taskStatus(t: PoolTask): Status {
  switch (t.stage) {
    case "done": return t.accepted ? "done" : "finished";
    case "dropped": return "ended";
    case "aside": return "failed";
    case "ready": return "planned";
  }
  if (!t.state) return t.own ? "working" : "idle";
  if (t.until) return "planned";
  const turn = statusOf(t.state);
  return t.pull?.state === "OPEN" && turn !== "working" && turn !== "needsYou" ? "inReview" : turn;
}

/** Why a task is where it is, where its agent says nothing of it. */
export function standOf(t: PoolTask, pool: Pool): string {
  const asked = pool.questions.find((q) => q.task === t.n && holds(q));
  switch (t.stage) {
    case "done": return t.pull?.state === "MERGED" ? "Merged" : "Done";
    case "dropped": return "Not wanted any more";
    case "aside": return t.trouble ?? (t.tried?.length ? `Set aside: ${t.tried.length} tries did not work out` : "Set aside");
    case "ready": {
      const before = (t.after ?? []).filter((n) => pool.tasks.some((o) => o.n === n && o.stage !== "done" && o.stage !== "dropped"));
      return before.length ? `Starts after ${before.join(" and ")}` : asked ? "Waits for your answer" : t.until ? `Starts ${sayWhen(t.until, Date.now())}, when the limits renew` : "Starts when there is room";
    }
  }
  if (t.own) return "Done by the session itself";
  if (asked) return "Waits for your answer";
  if (t.until) return `Goes on ${sayWhen(t.until, Date.now())}, when the limits renew`;
  if (t.pull?.state === "OPEN") return `Pull request #${t.pull.number}${{ none: "", running: ", checks running", passed: ", checks passed", failed: ", checks failed" }[t.pull.checks.kind]}`;
  const review = pool.tasks.find((o) => o.of === t.n && o.stage !== "dropped");
  if (review && review.stage !== "done") return "Is being reviewed";
  if (t.risk && !review) return `To be reviewed: ${t.risk}`;
  return "The session looks at what it did";
}

/** What a session waits for that is not the person: its agents, or the checks of what they
 *  made. It is told of either and goes on by itself. */
export function waitsOf(pool: Pool): string | null {
  if (pool.tasks.some(isAtWork)) return "Waits for its agents";
  const checked = pool.tasks.filter((t) => t.stage === "started" && t.pull?.state === "OPEN" && t.pull.checks.kind === "running");
  return checked.length ? `Waits for the checks of ${checked.map((t) => `#${t.pull!.number}`).join(", ")}` : null;
}

/** What a session is, given how its own last turn was. One whose agents are at work is at
 *  work, though it says nothing itself. */
export function sessionStatus(pool: Pool, turn: Status): Status {
  if (turn === "needsYou" || turn === "failed") return turn;
  if (pool.questions.some(holds)) return "needsYou";
  if (turn === "working" || waitsOf(pool)) return "working";
  return finishedOf(pool).length ? "finished" : turn;
}

/** How it all stands, in a line. */
export function sumOf(pool: Pool): { questions: number; working: number; finished: number; done: number; all: number } {
  const all = wantedOf(pool);
  return {
    questions: openOf(pool).length, working: all.filter((t) => isAtWork(t) || (t.own && t.stage === "started")).length,
    finished: finishedOf(pool).length, done: all.filter((t) => t.stage === "done").length, all: all.length,
  };
}
