/** What is drawn of a conversation: its items, with the steps between two texts
 *  taken together and what a subagent did put inside it. */
import type { Item, Of } from "./chat";

export type Block =
  | { kind: "item"; id: number; item: Of<"person" | "text" | "note" | "failure" | "merge" | "other"> }
  | { kind: "steps"; id: number; steps: Of<"tool">[] }
  | { kind: "started"; id: number; started: StartedOne[] }
  | { kind: "answered"; id: number; item: Of<"tool"> }
  | { kind: "subagent"; id: number; item: Of<"subagent">; inside: Item[] };

export interface StartedOne {
  id: string;
  title: string;
  project: string | null;
}

/** The agent's own notes and lookups, which say nothing to a person. */
const UNSEEN = /^(ToolSearch|TodoWrite|Task(Create|Get|List|Update|Output)|mcp__cowork__list_(projects|sessions))$/;

const START = "mcp__cowork__start_sessions";
const WAIT = "mcp__cowork__wait_for_sessions";

/** The sessions a call started, if it did. */
function startedBy({ tool, output, progress }: Of<"tool">): StartedOne[] | null {
  if (tool !== START || progress !== "done") return null;
  try {
    const { started } = JSON.parse(output ?? "") as { started?: StartedOne[] };
    return Array.isArray(started) && started.length > 0 ? started : null;
  } catch {
    return null;
  }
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
    } else if ((item.tool === START || item.tool === WAIT) && item.progress === "running") {
      // One is asked about below the conversation, the other is said there as what goes on.
    } else if (startedBy(item)) {
      blocks.push({ kind: "started", id, started: startedBy(item)! });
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
  mcp__cowork__wait_for_sessions: "Wait for sessions",
  mcp__cowork__stop_session: "Stop a session",
};

/** A tool's name without what connects it. */
export function toolName(tool: string): string {
  if (OURS[tool]) return OURS[tool];
  return tool.replace(/^mcp__/, "").replace(/__/g, ": ").replace(/_/g, " ");
}

/** What a step can be about, the plainest first. */
const ABOUT = ["description", "file_path", "pattern", "command", "query", "url", "skill"];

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
  mcp__cowork__wait_for_sessions: () => "waited for its sessions",
  mcp__cowork__stop_session: (n) => `stopped ${n === 1 ? "a session" : `${n} sessions`}`,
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
