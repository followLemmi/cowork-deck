/** What is drawn of a conversation: its items, with the steps between two texts
 *  taken together and what a subagent did put inside it. */
import type { Item, Of } from "./chat";
import type { Issue } from "./model";

export type Block =
  | { kind: "item"; id: number; item: Of<"person" | "text" | "note" | "failure" | "other"> }
  | { kind: "steps"; id: number; steps: Of<"tool">[] }
  | { kind: "started"; id: number; started: StartedOne[] }
  | { kind: "given"; id: number; given: GivenOne[] }
  | { kind: "sent"; id: number; sent: SentOne }
  | { kind: "tracked"; id: number; tracked: TrackedOne }
  | { kind: "answered"; id: number; item: Of<"tool"> }
  | { kind: "subagent"; id: number; item: Of<"subagent">; inside: Item[] };

/** An issue the agent filed, or moved into another state. */
export interface TrackedOne {
  issue: Issue;
  /** Where it was moved to. A new one is nowhere else yet. */
  state?: string;
  /** It was commented on. */
  said?: boolean;
}

export interface StartedOne {
  id: string;
  title: string;
  project: string | null;
  /** The other machine it is on, by name. */
  machine?: string;
}

/** A task that was put into the pool. */
export interface GivenOne {
  /** Its number there, if that is known. */
  n: number | null;
  title: string;
  brief: string;
  after: number[];
  /** No agent has it: whoever gave it does it. */
  own: boolean;
}

/** A message to another session. */
export interface SentOne {
  id: string;
  to: string;
  title: string;
  text: string;
  /** The other machine that one is on, by name. */
  machine?: string | null;
}

/** The agent's own notes and lookups, which say nothing to a person. */
const UNSEEN = /^(ToolSearch|TodoWrite|Task(Create|Get|List|Update|Output)|mcp__cowork__(list_(projects|sessions)|browser_tabs))$/;

const START = "mcp__cowork__start_sessions";
const WAIT = "mcp__cowork__wait_for_sessions";
const SEND = "mcp__cowork__send_message";
const ADD = "mcp__cowork__add_tasks";
export const CREATE = "mcp__cowork__create_issue";
export const MOVE = "mcp__cowork__move_issue";
export const COMMENT = "mcp__cowork__comment_on_issue";
export const PART = "mcp__cowork__add_part";

/** What a call of `name` came back with, if that was what it does. */
function cameOf<T>({ tool, output, progress }: Of<"tool">, name: string): Partial<T> | null {
  if (tool !== name || progress !== "done") return null;
  try {
    return JSON.parse(output ?? "") as Partial<T> | null;
  } catch {
    return null;
  }
}

/** The sessions a call started, if it did. */
function startedBy(item: Of<"tool">): StartedOne[] | null {
  const started = cameOf<{ started: StartedOne[] }>(item, START)?.started;
  return Array.isArray(started) && started.length > 0 ? started : null;
}

/** The tasks a call put into the pool, if it did. */
function givenBy(item: Of<"tool">): GivenOne[] | null {
  const added = cameOf<{ added: unknown }>(item, ADD)?.added;
  const tasks = item.input?.tasks;
  if (!added || !Array.isArray(tasks) || tasks.length === 0) return null;
  return (tasks as Partial<GivenOne>[]).map((t, i) => ({
    n: Array.isArray(added) && typeof added[i] === "number" ? added[i] : null,
    title: String(t.title ?? ""), brief: String(t.brief ?? ""), after: Array.isArray(t.after) ? t.after : [], own: t.own === true,
  }));
}

/** The message a call sent, if it did. */
function sentBy(item: Of<"tool">): SentOne | null {
  const { id, to, title, machine } = cameOf<SentOne>(item, SEND) ?? {};
  return id && to ? { id, to, title: title ?? "", machine, text: String(item.input?.text ?? "") } : null;
}

/** The issue a call filed or moved, if it did. */
function trackedBy(item: Of<"tool">): TrackedOne | null {
  const created = cameOf<{ created: Partial<Issue> }>(item, item.tool === PART ? PART : CREATE)?.created;
  if (created?.title) return { issue: { id: "", ...created, title: created.title } };
  const commented = cameOf<{ commented: Issue }>(item, COMMENT)?.commented;
  if (commented) return { issue: commented, said: true };
  const { moved, state } = cameOf<{ moved: Issue; state: string }>(item, MOVE) ?? {};
  return moved && state ? { issue: moved, state } : null;
}

export function blocksOf(items: Item[], parent?: number): Block[] {
  const blocks: Block[] = [];
  for (const item of items) {
    if (item.parent !== parent) continue;
    const { id } = item;
    if (item.kind === "subagent") {
      const within = new Set([id]);
      // Parents come before what is in them.
      const inside = items.filter((i) => i.parent !== undefined && within.has(i.parent) && within.add(i.id));
      blocks.push({ kind: "subagent", id, item, inside });
    } else if (item.kind !== "tool") {
      blocks.push({ kind: "item", id, item });
    } else if (item.tool === "AskUserQuestion") {
      // While it is open, it is asked below the conversation.
      if (item.progress !== "running") blocks.push({ kind: "answered", id, item });
    } else if ([START, WAIT, SEND, CREATE, MOVE, COMMENT, PART].includes(item.tool) && item.progress === "running") {
      // Asked about below the conversation, or said there as what goes on.
    } else if (startedBy(item)) {
      blocks.push({ kind: "started", id, started: startedBy(item)! });
    } else if (givenBy(item)) {
      blocks.push({ kind: "given", id, given: givenBy(item)! });
    } else if (sentBy(item)) {
      blocks.push({ kind: "sent", id, sent: sentBy(item)! });
    } else if (trackedBy(item)) {
      blocks.push({ kind: "tracked", id, tracked: trackedBy(item)! });
    } else if (!UNSEEN.test(item.tool)) {
      const last = blocks[blocks.length - 1];
      if (last?.kind === "steps") last.steps.push(item);
      else blocks.push({ kind: "steps", id, steps: [item] });
    }
  }
  return blocks;
}

/** The deck's own tools, for a person. */
const OURS: Record<string, string> = {
  [START]: "Start sessions",
  [WAIT]: "Wait for sessions",
  [SEND]: "Write to a session",
  [ADD]: "Give out tasks",
  mcp__cowork__read_pool: "Look at its tasks",
  mcp__cowork__change_task: "Change a task",
  mcp__cowork__report_task: "Report on a task",
  mcp__cowork__task_failed: "Say that a task went wrong",
  mcp__cowork__ask_person: "Ask you",
  mcp__cowork__close_question: "Close a question",
  mcp__cowork__name_session: "Name the session",
  mcp__cowork__merging_releases: "Note that merging releases",
  mcp__cowork__stop_session: "Stop a session",
  mcp__cowork__list_issues: "List the issues",
  mcp__cowork__read_issue: "Read an issue",
  mcp__cowork__browser_open: "Open a page",
  mcp__cowork__browser_read: "Read a page",
  mcp__cowork__browser_act: "Use a page",
  mcp__cowork__browser_screenshot: "Look at a page",
  [CREATE]: "File an issue",
  [MOVE]: "Move an issue",
  [COMMENT]: "Comment on the issue",
  [PART]: "File a part of the issue",
};

/** A tool's name without what connects it. */
export function toolName(tool: string): string {
  if (OURS[tool]) return OURS[tool];
  return tool.replace(/^mcp__/, "").replace(/__/g, ": ").replace(/_/g, " ");
}

/** What a step can be about, the plainest first. */
const ABOUT = ["description", "file_path", "pattern", "command", "query", "url", "skill", "title", "id"];

/** What a step is about, in a line. */
export function subject(input: Record<string, unknown>, cwd: string): string {
  const said = ABOUT.map((key) => input?.[key]).find((v) => typeof v === "string" && v);
  const more = Array.isArray(input?.paths) ? input.paths.length - 1 : 0;
  return String(said ?? "").replaceAll(`${cwd}/`, "") + (more > 0 ? ` and ${more} more` : "");
}

/** A step in full: what it was given, unless its line has said all of that, and what
 *  came back. */
export function whole({ input, output, progress }: Of<"tool">): string {
  const keys = Object.keys(input ?? {});
  const given = typeof input?.command === "string" ? `$ ${input.command}`
    : typeof input?.patch === "string" ? input.patch
    : keys.length === 1 && ABOUT.includes(keys[0]) ? ""
    : JSON.stringify(input, null, 2);
  const came = output || (progress === "running" || input?.patch ? "" : "Nothing came back.");
  return [given, came].filter(Boolean).join("\n\n");
}

const DID: Record<string, (n: number) => string> = {
  Read: (n) => `read ${n === 1 ? "a file" : `${n} files`}`,
  Grep: (n) => (n === 1 ? "searched" : `searched ${n} times`),
  Bash: (n) => `ran ${n === 1 ? "a command" : `${n} commands`}`,
  Edit: (n) => (n === 1 ? "made a change" : `made ${n} changes`),
  WebFetch: (n) => `opened ${n === 1 ? "a page" : `${n} pages`}`,
  WebSearch: (n) => (n === 1 ? "searched the web" : `searched the web ${n} times`),
  [SEND]: (n) => (n === 1 ? "wrote to a session" : `wrote to sessions ${n} times`),
  mcp__cowork__read_pool: () => "looked at its tasks",
  mcp__cowork__change_task: (n) => `changed ${n === 1 ? "a task" : `${n} tasks`}`,
  mcp__cowork__report_task: (n) => `reported on ${n === 1 ? "a task" : `${n} tasks`}`,
  mcp__cowork__ask_person: (n) => `asked you ${n === 1 ? "something" : `${n} questions`}`,
  [WAIT]: () => "waited for its sessions",
  mcp__cowork__stop_session: (n) => `stopped ${n === 1 ? "a session" : `${n} sessions`}`,
  mcp__cowork__list_issues: () => "looked through the issues",
  mcp__cowork__read_issue: (n) => `read ${n === 1 ? "an issue" : `${n} issues`}`,
  mcp__cowork__browser_open: (n) => `opened ${n === 1 ? "a page" : `${n} pages`}`,
  mcp__cowork__browser_read: () => "read a page in the browser",
  mcp__cowork__browser_act: (n) => (n === 1 ? "used a page" : `used a page ${n} times`),
  mcp__cowork__browser_screenshot: () => "looked at a page",
  [CREATE]: (n) => `filed ${n === 1 ? "an issue" : `${n} issues`}`,
  [COMMENT]: (n) => `wrote ${n === 1 ? "a comment" : `${n} comments`}`,
  [PART]: (n) => `filed ${n === 1 ? "an issue" : `${n} issues`}`,
  [MOVE]: (n) => `moved ${n === 1 ? "an issue" : `${n} issues`}`,
  Skill: (n) => `used ${n === 1 ? "a skill" : `${n} skills`}`,
};

/** "Read 3 files, ran a command". */
export function summary(steps: Of<"tool">[]): string {
  const counts = new Map<string, number>();
  for (const { tool } of steps) {
    const kind = tool === "Glob" ? "Grep" : /^(MultiEdit|Write|NotebookEdit)$/.test(tool) ? "Edit" : tool in DID ? tool : "";
    counts.set(kind, (counts.get(kind) ?? 0) + 1);
  }
  const other = (n: number) => `used ${n === 1 ? "a tool" : `${n} tools`}`;
  const all = [...counts].map(([kind, n]) => (DID[kind] ?? other)(n)).join(", ");
  return all.charAt(0).toUpperCase() + all.slice(1);
}

/** 950, 12k. */
export function thousands(n: number): string {
  return n < 1000 ? String(n) : `${Math.round(n / 1000)}k`;
}
