/** Everyone who is working, as `read_agents` has them: the sessions of every tree with
 *  their subagents, wherever they are, and what they wrote to each other. */
import { DOING, type Activity } from "./chat";
import { toolName } from "./blocks";
import { statusOf, type Reported, type Session, type Status } from "./model";

export interface Agent {
  session: string;
  title: string;
  /** The session that started it, which may be gone. */
  parent: string | null;
  /** Where it is, when that is another machine. */
  machine: { id: string; name: string } | null;
  /** That machine cannot be reached now, and this is how it was. */
  away: boolean;
  project: string | null;
  task: boolean;
  state: Reported;
  runtime: string | null;
  model: string | null;
  /** What it is at, or asks about. */
  step: { activity: Activity | null; tool: string | null; about: string | null } | null;
  workedMs: number;
  spent: number;
  subagents: Subagent[];
}

export interface Subagent {
  id: number;
  /** The one that started it, when that is not the session's own agent. */
  within: number | null;
  title: string;
  agentType: string;
  progress: "running" | "done" | "failed" | "stopped";
  now: string | null;
  tokens: number;
}

/** What one session wrote to another, with the titles as they were then. */
export interface Letter {
  id: string;
  root: string;
  from: string;
  fromTitle: string;
  to: string;
  toTitle: string;
  text: string;
  atMs: number;
}

export interface Working {
  agents: Agent[];
  messages: Letter[];
}

/** One of a tree: a session, or a subagent of one. */
export interface Node {
  id: string;
  title: string;
  status: Status;
  agent: Agent;
  sub: Subagent | null;
  under: Node[];
}

const SUB: Record<Subagent["progress"], Status> = { running: "working", done: "finished", failed: "failed", stopped: "ended" };

/** The trees they make, each by its root. `sessions` knows more of how a
 *  task stands. */
export function treesOf(agents: Agent[], sessions: Session[]): Node[] {
  const known = new Map(sessions.map((s) => [s.id, s]));
  const nodes = new Map(agents.map((a): [string, Node] => {
    const subs = new Map(a.subagents.map((sub): [number, Node] =>
      [sub.id, { id: `${a.session}/${sub.id}`, title: sub.title, status: SUB[sub.progress], agent: a, sub, under: [] }]));
    const under: Node[] = [];
    for (const n of subs.values()) (subs.get(n.sub!.within ?? -1)?.under ?? under).push(n);
    const turn = statusOf(a.state);
    // The list of sessions is as old as the last thing that changed, and this is new.
    const live = turn === "working" || turn === "needsYou";
    return [a.session, { id: a.session, title: a.title, status: live ? turn : known.get(a.session)?.status ?? turn, agent: a, sub: null, under }];
  }));
  const roots: Node[] = [];
  for (const node of nodes.values()) {
    const above = nodes.get(node.agent.parent ?? "");
    if (above) above.under.push(node); else roots.push(node);
  }
  return roots;
}

/** A node and all under it, each with how deep it is, and none of what is under one
 *  that is `shut`. */
export function flat(roots: Node[], shut?: ReadonlySet<string>, depth = 0): { node: Node; depth: number }[] {
  return roots.flatMap((node) => [{ node, depth }, ...(shut?.has(node.id) ? [] : flat(node.under, shut, depth + 1))]);
}

export const atWork = (n: Node) => n.status === "working" || n.status === "needsYou";

/** Those with anybody at work, the ones that need a person first, and those that are
 *  over, the last first. One that was alone is no run to look back on. */
export function runsOf(roots: Node[]): { now: Node[]; earlier: Node[] } {
  const some = (n: Node, is: (n: Node) => boolean) => flat([n]).some(({ node }) => is(node));
  const now = roots.filter((r) => some(r, atWork));
  const needs = (n: Node) => some(n, (n) => n.status === "needsYou");
  return {
    now: [...now.filter(needs), ...now.filter((r) => !needs(r))],
    earlier: roots.filter((r) => !now.includes(r) && r.under.some((n) => !n.sub)).reverse(),
  };
}

/** That an agent goes on when a command it left running is done. */
export const waitingFor = (command?: string | null) => (command ? `Waiting for: ${command}` : DOING.background!);

/** What it is at, in a line. Nothing where its state says it all. */
export function stepOf({ status, agent: { step, away, machine }, sub }: Node): string | null {
  if (away) return `${machine!.name} cannot be reached now`;
  if (sub) return sub.now;
  if (!step) return null;
  const what = [step.tool && toolName(step.tool), step.about].filter(Boolean).join(" · ");
  if (status === "needsYou") return step.tool === "AskUserQuestion" ? "Has a question for you" : what ? `Asks you: ${what}` : null;
  if (status !== "working") return null;
  if (step.activity === "sessions") return DOING.sessions;
  if (step.activity === "background") return waitingFor(step.about);
  if (!what && step.activity === "waiting") return "Waiting for room on its machine";
  return what || DOING[step.activity ?? "thinking"] || "Writing";
}

/** `claude-sonnet-5-6-20260901` as `Sonnet 5.6`, and one of another maker as it is. */
export function modelName(model: string): string {
  const [, kind, major, minor] = /^claude-([a-z]+)-(\d+)(?:-(\d{1,2}))?(?:-\d{8})?(?:\[.*\])?$/.exec(model) ?? [];
  return kind ? `${kind[0].toUpperCase()}${kind.slice(1)} ${major}${minor ? `.${minor}` : ""}` : model;
}

/** 45 s, 12 min, 1 h 5 min. */
export function span(ms: number): string {
  const s = Math.floor(ms / 1000);
  if (s < 60) return `${s} s`;
  const min = Math.floor(s / 60);
  if (min < 60) return `${min} min`;
  return min % 60 ? `${Math.floor(min / 60)} h ${min % 60} min` : `${min / 60} h`;
}
