/** What the daemon tells about sessions, and what is made of it. Nothing here
 *  knows of a screen or of a connection. */
import { sessionStatus, type Pool } from "./pool";

export interface Workspace {
  id: string;
  name: string;
  path: string;
  color: string;
  /** The account it goes to GitHub as: without one, whichever `gh` uses. */
  github?: Github | null;
  /** Its tracker as it is kept: a list, for older versions' sake. See {@link trackersOf}. */
  tracker?: { providers: Tracker[] } | null;
}

/** `WorkspaceGithub` in the core. */
export interface Github { host: string; login: string; gitName?: string | null; gitEmail?: string | null }

/** `TrackerProvider` in the core. One this version does not know is kept as it is. */
export interface Tracker {
  type: string;
  root?: { kind: "project" } | { kind: "path"; path: string };
  repo?: string;
  /** With `type: "jira"`: `Scope` in the core. */
  account?: string;
  site?: string;
  project?: string;
  filter?: string;
}

/** A Jira account connected on the machine. */
export interface JiraAccount {
  id: string;
  site: string;
  email: string;
  name: string;
  /** Where its token is: a file is for a machine that has no keychain. One of GitHub has it with `gh`. */
  held?: "keychain" | "file";
}

export interface JiraProject {
  key: string;
  name: string;
}

/** What is on record as a workspace's tracker. More than one means that the person
 *  has yet to say which, and none of them is used. */
export const trackersOf = (w: Workspace): Tracker[] => w.tracker?.providers ?? [];

/** `SessionState` in the core. */
export type Reported = "idle" | "working" | "waitingInput" | "done" | "ended" | "error";

export interface Exit {
  session: string;
  ok: boolean;
  code: number | null;
  signal: string | null;
  unknown: boolean;
}

/** What `look_in_folder` says of a folder on the daemon's machine. */
export interface Folder {
  path: string;
  parent: string | null;
  /** The repository it is, or is somewhere in. */
  repository: string | null;
  /** The project it already is. */
  project: string | null;
  folders: { name: string; git: boolean }[];
  /** There are more than are listed. */
  more: boolean;
}

/** One entry of `list_sessions`. */
export interface Info {
  session: string;
  kind: "agent" | "command" | "shell";
  cwd: string;
  workspaceId: string | null;
  scheduledSkillId: string | null;
  startedMs: number;
  state: Reported;
  exit: Exit | null;
}

/** A chat as `list_conversations` has it, apart from what only `chat.ts` reads. */
export interface Listed {
  session: string;
  title: string;
  workspaceId: string | null;
  cwd: string;
  startedMs: number;
  state: Reported;
  /** The task it works on. An older daemon has none and does not say so. */
  task?: string | null;
  /** Which of the task's agents it is, if not the first. */
  agent?: number | null;
  /** The session that started it, which may be gone. A person started one without. */
  parent?: string | null;
  /** The machine that one is on, if it is another. */
  parentOn?: { id: string; name: string } | null;
  /** Tokens it has used. An older daemon does not count. */
  spent?: number;
  /** The messages of other sessions that wait for it, by their ids. */
  unread?: string[];
  /** It reviews the changes of the task its parent works on. */
  review?: boolean;
  /** The automation it is a run of, by its id. */
  automation?: string | null;
  /** It goes on by itself then, when the model's limits renew. */
  until?: number;
  /** It went on in another conversation, and nothing was said in it since. */
  goneOn?: { session: string; machine: string | null };
}

/** One held on another of the person's computers, as `list_talks` has it: the sync brings
 *  a copy of it. */
export interface TalkOne extends Listed {
  machine: string;
  /** When something was last said in it. */
  lastMs: number;
  /** It works on a task there. */
  onTask: boolean;
  /** And that is done. */
  taskDone?: boolean;
}

/** One that a session here started on another machine, as `list_far` has it. */
export interface FarOne {
  session: string;
  machine: { id: string; name: string };
  title: string;
  project: string | null;
  task: boolean;
  startedMs: number;
  state: Reported;
  parent: string;
  spent: number;
  unread: string[];
  /** That machine cannot be reached now, and this is how it was. */
  away: boolean;
  /** How many of it and those it started are at work. */
  working?: number;
}

export interface Far {
  sessions: FarOne[];
  /** The messages that wait for another machine, by their ids. */
  waiting: string[];
}

/** `Task` in the core's `work`. */
export interface Task {
  id: string;
  title: string;
  workspaceId: string;
  startedMs: number;
  doneMs: number | null;
  /** The chat it came out of. */
  chat: string | null;
  copy: { project: string; path: string; branch: string; base: string | null };
  /** Its copy's own port. An older daemon gives none. */
  port?: number | null;
  /** How the recipe's checks went last. */
  checked?: Checked | null;
  /** Its pull request, as it was last seen. */
  pull?: Pull | null;
  /** What it waits for a person to decide, until they say something in it. */
  waiting?: Waiting | null;
  /** How its pull request is being prepared, or was last. */
  round?: Round | null;
  /** The issue in the project's tracker it is the work of. */
  issue?: Issue | null;
  /** Its other agents, each in a copy of its own. */
  helpers?: { agent: number; copy: { path: string; branch: string } }[];
  /** The goal it is one of the tasks of. */
  goal?: string | null;
  /** What it is to start from, while nobody has begun it. */
  planned?: Planned | null;
}

/** `reviews::Review` in the core: a pass over a task's changes with one aim. */
export interface Review {
  name: string;
  aim: string;
  /** The agent profile it runs with. The project's usual one if there is none. */
  profile?: string;
}

/** `reviews::Finding`. */
export interface Finding {
  id: string;
  path: string;
  line: number | null;
  /** That line as it was then. */
  code: string;
  text: string;
  serious: boolean;
  /** The task's agent was asked to fix it. */
  asked: boolean;
}

/** `reviews::Pass`: one review of a round. */
export interface Pass extends Review {
  state: "waiting" | "reading" | "fixing" | "done" | "skipped" | "failed";
  session?: string;
  findings: Finding[];
}

/** `reviews::Round`. */
export interface Round {
  atMs: number;
  phase: "checking" | "reviewing" | "held" | "ready";
  /** Why it is held. Nothing if the person stopped it. */
  why?: string;
  passes: Pass[];
}

export interface Planned {
  /** What to build and how to tell it is done. */
  brief: string;
  /** The tasks whose pull requests are to be merged before it starts. */
  after?: string[];
  /** What its issue waits for, as the tracker said last. */
  blockers?: { site: string; key: string; title: string }[];
}

/** `queues::Queue` in the core: issues that were started together. */
export interface Queue {
  id: string;
  atOnce: number;
  held: boolean;
  /** Those that were begun too, in the order they were chosen in. */
  tasks: string[];
  /** Why the next one could not begin, the last time it was tried. */
  why?: string;
}

/** `Goal` in the core's `work::goals`: what several tasks add up to. */
export interface Goal {
  id: string;
  title: string;
  workspaceId: string;
  /** The chat whose plan it is. */
  chat: string | null;
  createdMs: number;
  /** In the order they are to be done. */
  tasks: string[];
  /** What the discussion settled, once the cheap model has said. */
  summary?: string | null;
  /** The person paused it: its next task waits for them. */
  held?: boolean;
  /** What it is in a tracker, whose parts its tasks are. */
  item?: { site: string; key: string; url: string };
  /** How many of those parts are done, as the window last read it. */
  far?: { done: number; total: number };
  /** All its parts are done there and it is not. It is never closed by itself (ADR-0025). */
  closable?: boolean;
}

/** A plan as `create_plan` takes it. `after` counts places, from 0. */
export interface Plan {
  title: string;
  tasks: { title: string; brief: string; after: number[] }[];
}

/** An issue in a project's tracker, as a task names it. `id` is a number on GitHub. */
export interface Issue {
  id: string;
  title: string;
  url?: string | null;
}

/** `ChecksSummary` in the core. */
export type ChecksSummary =
  | { kind: "none" }
  | { kind: "running"; done: number; total: number }
  | { kind: "passed"; total: number }
  | { kind: "failed"; failed: number; total: number };

export interface Pull {
  number: number;
  url: string;
  state: "OPEN" | "MERGED" | "CLOSED";
  checks: ChecksSummary;
  failed: string[];
  conflicts: boolean;
}

export interface Waiting {
  text: string;
  /** What its button says. */
  action: string;
  /** What the agent is told when it is pressed. */
  ask: string;
}

/** A project's recipe, as `read_recipe` has it. Each line is one entry. */
export interface Recipe {
  /** What git does not carry, brought from the project into each new copy. */
  files: string[];
  setup: string[];
  checks: string[];
}

/** How one command went. */
export interface Ran {
  command: string;
  ok: boolean;
  ms: number;
  /** The end of what it printed. */
  tail: string;
}

export interface Checked {
  atMs: number;
  ran: Ran[];
}

/** What a task's copy holds, as `look_at_task` has it. */
export interface Standing {
  here: boolean;
  branch: string;
  commits: number;
  uncommitted: number;
}

/** The part of a saved layout that names a session. */
export interface Placed {
  sessionId: string;
  name: string;
  userName?: string;
  nameKind?: string;
}

/** What a person needs to know of a session, in the order they need it. */
export const STATUSES = ["needsYou", "failed", "working", "inReview", "finished", "idle", "planned", "ended", "done"] as const;
export type Status = (typeof STATUSES)[number];

export const STATUS_WORD: Record<Status, string> = {
  needsYou: "Needs you",
  failed: "Failed",
  working: "Working",
  inReview: "In review",
  finished: "Finished",
  idle: "Idle",
  planned: "Planned",
  ended: "Ended",
  done: "Done",
};

/** A session as it is shown. */
export interface Session {
  id: string;
  /** A chat is drawn here. A terminal runs in the old window. A planned task has
   *  no conversation yet, and its id is the task's. One held on another computer is
   *  read here and goes on as a chat of this one. */
  kind: "chat" | "terminal" | "planned" | "elsewhere";
  title: string;
  status: Status;
  /** The workspace it is in, when that still exists. */
  workspace: Workspace | null;
  cwd: string;
  startedMs: number;
  scheduled: boolean;
  exit: Exit | null;
  /** What it works on. A chat works on nothing. */
  task: Task | null;
  /** Which of the task's agents it is, if not the first. */
  agent: number | null;
  /** The session that started it, which may be gone. */
  parent: string | null;
  /** The machine that one is on, if it is another. */
  parentOn?: { id: string; name: string } | null;
  /** The machine it is on itself, if that is another: see {@link farOf}. */
  on?: { id: string; name: string };
  /** Where one of kind `elsewhere` is held, and when something was last said in it. */
  held?: { machine: string; lastMs: number; onTask: boolean };
  /** That machine cannot be reached now. */
  away?: boolean;
  /** How many of it and those it started there are at work. */
  atWork?: number;
  /** Tokens it has used, or 0 where nobody counts. */
  spent: number;
  /** The messages of other sessions that wait for it, by their ids. */
  unread?: string[];
  /** It reviews the changes of the task its parent works on. */
  review?: boolean;
  /** The automation it is a run of, by its id. */
  automation?: string | null;
  /** Its tasks and its questions, if it is one that hands out work. */
  pool?: Pool;
  /** Its agent asks something itself and stands still for it, which is not in its pool. */
  asks?: boolean;
  /** It works on this task of that session's pool, where it is shown. */
  inPool?: { session: string; n: number };
}

/** How a process ended outranks what it was doing: the last word of an agent that
 *  crashed is usually "working". */
export function statusOf(info: Pick<Info, "state" | "exit">): Status {
  if (info.exit) return info.exit.ok ? "ended" : "failed";
  switch (info.state) {
    case "waitingInput": return "needsYou";
    case "error": return "failed";
    case "working": return "working";
    case "done": return "finished";
    case "ended": return "ended";
    default: return "idle";
  }
}

/** The last name in a path. */
export function folderOf(path: string): string {
  return path.split("/").filter(Boolean).pop() ?? path;
}

/** A name a person typed, then the one its launch gave it, then the title of the
 *  conversation. A saved `placeholder` name is what stands in for having none. */
export function titleOf(info: Info, placed?: Placed, title?: string | null): string {
  const given = placed?.nameKind === "placeholder" ? "" : placed?.name;
  return placed?.userName || given || title || `Session in ${folderOf(info.cwd)}`;
}

export interface Known {
  workspaces: Workspace[];
  sessions: Info[];
  placed: Placed[];
  titles: Record<string, string | null>;
  /** `null` when the daemon is too old to have any. */
  chats: Listed[] | null;
  /** What was started from here on other machines. An older daemon starts none. */
  far?: Far | null;
  /** Those held on the person's other computers. An older daemon has none. */
  talks?: TalkOne[] | null;
  /** `null` likewise. */
  tasks: Task[] | null;
  /** `null` likewise. */
  goals: Goal[] | null;
  /** What each session has to do. An older daemon has none. */
  pools?: Pool[] | null;
  /** What was started together and is not all begun. An older daemon has none. */
  queues?: Queue[] | null;
  /** Tests, builds and containers that run on the machine, then those that wait. An older daemon has none. */
  heavy?: Heavy[] | null;
  /** What the agents may take of the machine, and take now. An older daemon does not say. */
  machine?: MachineState | null;
}

/** `rules::Rules` in the core: what a task's agents do without asking, and who may see the code. */
export interface Rules {
  /** Its agents ask only about what is grave, whatever the approvals below say. An older daemon has no such rule. */
  trusted?: boolean;
  /** What is merged goes to real users by itself, so merging is asked about. */
  mergingReleases?: boolean;
  push: "ask" | "allow";
  pullRequest: "ask" | "allow";
  merge: "ask" | "allow";
  database: "ask" | "allow";
  containers: "ask" | "allow";
  /** Its agents may propose to start other sessions. An older daemon has no such rule. */
  sessions?: boolean;
  /** Its agents may use the tabs of its browser. An older daemon has no such rule. */
  browser?: boolean;
  runtimes: string[];
  /** Where its code may go besides those runtimes' own servers. An older daemon has no such rule. */
  endpoints?: string[];
}

/** `rules::Read`: `saved` is false for a project with none, which is strict. */
export interface ReadRules {
  rules: Rules;
  saved: boolean;
  /** Every runtime there is, as `[id, name]`. */
  runtimes: [string, string][];
  /** Every model server that a profile sends code to, with the profiles' names. */
  endpoints?: [string, string[]][];
}

/** `profiles::Source`: where a key is read from. */
export type KeySource = { kind: "variable"; name: string } | { kind: "command"; line: string };

/** `profiles::Profile` in the core. It holds where a key is read from, never a key. */
export interface Profile {
  /** Empty for one not saved yet. */
  id: string;
  name: string;
  runtime: string;
  /** The runtime's own when there is none. */
  endpoint: string | null;
  model: string | null;
  permissions: "ask" | "edits";
  env: { name: string; value: string }[];
  /** The runtime's own login when there is none. */
  credential: { variable: string; from: KeySource } | null;
}

/** What `read_profiles` answers. */
export interface ReadProfiles {
  profiles: Profile[];
  /** A workspace's profile id, by the workspace's id. */
  defaults: Record<string, string>;
  /** The runtimes a profile may name, and the variable each reads its key from. */
  runtimes: Offered[];
}

/** `conversation::Offered` in the core. */
export interface Offered {
  id: string;
  name: string;
  key: string;
  /** The variables that take it to an account other than its own login's. An older daemon does not say. */
  elsewhere?: string[];
}

/** `usage::LimitWindow` in the core. */
export interface LimitWindow {
  id: string;
  label: string;
  /** Unknown when `null`, which is not zero. */
  usedFraction: number | null;
  amount: { used: number; limit: number | null; unit: string } | null;
  resetsAt: number | null;
  state: "ok" | "near" | "exhausted" | "unknown";
  /** Where the number comes from (ADR-0009). */
  source: "unknown" | "estimated" | "observed" | "reported";
  note: string | null;
}

/** `usage::AiUsage` in the core: what the login of a runtime has left. */
export interface Usage {
  /** The runtime's id. */
  provider: string;
  plan: string | null;
  windows: LimitWindow[];
  /** What is paid for beyond the plan, in words. Never part of a window. */
  credit?: string | null;
  error: string | null;
}

/** A runtime and what it reports: `null` when it is not on the machine. */
export interface RuntimeUsage {
  runtime: Offered;
  usage: Usage | null;
}

/** `machine::Limits` in the core. */
export interface Limits {
  /** As many tasks at once as the machine can take, and `changing` says how many that
   *  is. An older daemon knows only the person's own number. */
  byMachine?: boolean;
  /** Agents at work at once that change code (tasks), and that only read (chats). */
  changing: number;
  reading: number;
  /** The share of memory all agents together may take, in percent. */
  memory: number;
  /** What one container gets, in gigabytes and processors. */
  containerMemory: number;
  containerCpus: number;
  /** What the sessions one session starts may come to: how deep, how many at work at
   *  once, and how many million tokens before a person is asked. An older daemon does
   *  not say. */
  treeDepth?: number;
  treeAgents?: number;
  treeTokens?: number;
  treeMessages?: number;
}

/** `machine::Machine` in the core. */
export interface MachineState {
  limits: Limits;
  atWork: { changing: number; reading: number; waiting: number };
  /** The agents run in a slice that holds them to their share of memory. */
  ceiling: boolean;
  /** It has so much to do that nothing new begins. An older daemon does not say. */
  strained?: boolean;
  /** Little of the model's limits is left, or nothing (`out`), so nothing new begins until then. */
  hold?: { out: boolean; until: number } | null;
  memoryTotal: number | null;
  memoryLeft: number | null;
}

/** `heavy::Line` in the core. */
export interface Heavy {
  session: string;
  command: string;
  sinceMs: number;
  running: boolean;
}

/** Every session worth showing, oldest first, so that a row keeps its place while
 *  its state changes. A plain shell is not one: it belongs to its workspace. */
export function sessionsOf(known: Known): Session[] {
  const workspaces = new Map(known.workspaces.map((w) => [w.id, w]));
  const placed = new Map(known.placed.map((p) => [p.sessionId, p]));
  const workspace = (id: string | null) => workspaces.get(id ?? "") ?? null;
  const terminals = known.sessions
    .filter((info) => info.kind !== "shell")
    .map((info): Session => ({
      id: info.session,
      kind: "terminal",
      title: titleOf(info, placed.get(info.session), known.titles[info.session]),
      status: statusOf(info),
      workspace: workspace(info.workspaceId),
      cwd: info.cwd,
      startedMs: info.startedMs,
      scheduled: info.scheduledSkillId !== null,
      exit: info.exit,
      task: null,
      agent: null,
      parent: null,
      spent: 0,
    }));
  const tasks = new Map(known.tasks?.map((t) => [t.id, t]));
  const pools = new Map(known.pools?.map((p) => [p.session, p]));
  const inPools = new Map(known.pools?.flatMap((p) => p.tasks.filter((t) => t.session).map((t) => [t.session!, { session: p.session, n: t.n }] as const)));
  // One that went on somewhere is there, with all that was said in it. A task stays: its
  // changes are here.
  const chats = (known.chats ?? []).filter((c) => !c.goneOn || c.task || c.state === "working" || c.state === "waitingInput").map((c): Session => {
    const task = tasks.get(c.task ?? "") ?? null;
    const agent = c.agent ?? null;
    // What its pull request waits for is the first agent's to see to.
    const turn = c.until ? "planned" : statusOf({ state: c.state, exit: null });
    const pool = pools.get(c.session);
    const status = pool ? sessionStatus(pool, turn) : !agent ? taskStatus(task, turn) : task?.doneMs && turn !== "working" && turn !== "needsYou" ? "done" : turn;
    return {
      id: c.session,
      kind: "chat",
      title: c.title,
      status,
      workspace: workspace(c.workspaceId),
      cwd: c.cwd,
      startedMs: c.startedMs,
      scheduled: false,
      exit: null,
      task,
      agent,
      parent: c.parent ?? null,
      parentOn: c.parentOn,
      spent: c.spent ?? 0,
      unread: c.unread,
      review: c.review,
      automation: c.automation,
      pool,
      asks: turn === "needsYou",
      inPool: inPools.get(c.session),
    };
  });
  const planned = (known.tasks ?? []).filter((t) => t.planned).map((t): Session => ({
    id: t.id,
    kind: "planned",
    title: t.title,
    status: "planned",
    workspace: workspace(t.workspaceId),
    cwd: t.copy.project,
    startedMs: t.startedMs,
    scheduled: false,
    exit: null,
    task: t,
    agent: null,
    parent: null,
    spent: 0,
  }));
  return [...terminals, ...chats, ...planned].sort((a, b) => a.startedMs - b.startedMs || a.id.localeCompare(b.id));
}

/** Those held on the person's other computers, but for the helpers of a task. */
export const talksOf = (known: Known): Session[] => (known.talks ?? []).filter((t) => !t.agent && !t.review).map((t): Session => ({
  id: t.session,
  kind: "elsewhere",
  title: t.title,
  status: t.taskDone ? "done" : statusOf({ state: t.state, exit: null }),
  workspace: known.workspaces.find((w) => w.id === t.workspaceId) ?? null,
  cwd: "",
  startedMs: t.startedMs,
  scheduled: false,
  exit: null,
  task: null,
  agent: null,
  parent: t.parent ?? null,
  held: { machine: t.machine, lastMs: t.lastMs, onTask: t.onTask },
  spent: t.spent ?? 0,
  automation: t.automation,
}));

/** The conversation to show for `id`: what it went on in, if it did. */
export function wentOn(known: Known, id: string): string {
  for (let n = 0; n < 50; n++) {
    const next = known.chats?.find((c) => c.session === id && !c.task)?.goneOn?.session;
    if (!next) break;
    id = next;
  }
  return id;
}

/** Its pull request is being prepared. */
export const going = (task: Task) => task.round?.phase === "checking" || task.round?.phase === "reviewing";

/** What a task's conversation is, given what its last turn was. What its pull request
 *  waits for counts for more than how a turn went, and a turn at work for more than both. */
function taskStatus(task: Task | null, status: Status): Status {
  if (!task || status === "working") return status;
  if (going(task)) return status === "needsYou" ? status : "working";
  if (task.waiting) return "needsYou";
  // How its last turn went is of no interest any more.
  if (task.doneMs) return status === "needsYou" ? status : "done";
  if (task.round?.phase === "held" && task.round.why) return "needsYou";
  if (task.pull?.state === "OPEN" && status !== "needsYou" && status !== "failed") return "inReview";
  return status;
}

/** Those on other machines that sessions here started. They are listed there and not
 *  here, and are only named beside whatever started them. */
export const farOf = (known: Known): Session[] => (known.far?.sessions ?? []).map((f) => ({
  id: f.session,
  kind: "chat",
  title: f.title,
  status: statusOf({ state: f.state, exit: null }),
  workspace: null,
  cwd: "",
  startedMs: f.startedMs,
  scheduled: false,
  exit: null,
  task: null,
  agent: null,
  parent: f.parent,
  on: f.machine,
  away: f.away,
  atWork: f.working,
  spent: f.spent,
  unread: f.unread,
}));

/** Everything a session set off, itself and through others. */
export function below(sessions: Session[], id: string): Session[] {
  const all: Session[] = [];
  for (let at = [id]; at.length > 0;) {
    const next = sessions.filter((s) => s.parent && at.includes(s.parent) && !all.includes(s));
    all.push(...next);
    at = next.map((s) => s.id);
  }
  return all;
}

/** 950, 38k, 1.2M. */
export function tokens(n: number): string {
  if (n < 1000) return String(n);
  return n < 999_500 ? `${Math.round(n / 1000)}k` : `${(n / 1e6).toFixed(1).replace(".0", "")}M`;
}

/** Sessions by what they need, without the empty groups. */
export function byStatus(sessions: Session[]): { status: Status; sessions: Session[] }[] {
  return STATUSES
    .map((status) => ({ status, sessions: sessions.filter((s) => s.status === status) }))
    .filter((group) => group.sessions.length > 0);
}

/** Without the runs of an automation that a newer one followed, unless they want
 *  something or left work behind. The automation's page has them all. */
export function newestRuns(sessions: Session[]): Session[] {
  const newest = new Map(sessions.filter((s) => s.automation).map((s) => [s.automation, Math.max(...sessions.filter((o) => o.automation === s.automation).map((o) => o.startedMs))]));
  return sessions.filter((s) => !s.automation || !!s.task || s.status === "needsYou" || s.status === "working" || s.startedMs === newest.get(s.automation));
}

/** Without those that work on a task of a session, which are shown with it, unless they ask
 *  something themselves. */
export const apart = (sessions: Session[]): Session[] => sessions.filter((s) => !s.inPool || s.status === "needsYou");

/** Those that wait for a person. A review that failed is its task's to tell of. */
export function wanting(sessions: Session[]): Session[] {
  return newestRuns(sessions).filter((s) => s.status === "needsYou" || (s.status === "failed" && !s.review && !s.inPool));
}

/** The one to look at next, going round from the one on the screen. */
export function nextWanting(sessions: Session[], on: string | null): Session | null {
  const all = wanting(sessions);
  return all[(all.findIndex((s) => s.id === on) + 1) % all.length] ?? null;
}

/** "just now", "12 min", "3 h", "5 days". */
export function ago(ms: number, now: number): string {
  const minutes = Math.floor(Math.max(0, now - ms) / 60_000);
  if (minutes < 1) return "just now";
  if (minutes < 60) return `${minutes} min`;
  const hours = Math.floor(minutes / 60);
  if (hours < 24) return `${hours} h`;
  const days = Math.floor(hours / 24);
  return days === 1 ? "1 day" : `${days} days`;
}

/** How a process ended, in words. */
export function exitWords(exit: Exit): string {
  if (exit.unknown) return "Nobody saw how it ended";
  if (exit.signal) return `Stopped by ${exit.signal}`;
  if (exit.ok) return "Ended normally";
  return exit.code === null ? "Ended with an error" : `Ended with code ${exit.code}`;
}
