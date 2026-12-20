/** What the daemon tells about sessions, and what is made of it. Nothing here
 *  knows of a screen or of a connection. */

export interface Workspace {
  id: string;
  name: string;
  path: string;
  color: string;
}

/** `SessionState` in the core. */
export type Reported = "idle" | "working" | "waitingInput" | "done" | "ended" | "error";

export interface Exit {
  session: string;
  ok: boolean;
  code: number | null;
  signal: string | null;
  unknown: boolean;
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
}

/** The part of a saved layout that names a session. */
export interface Placed {
  sessionId: string;
  name: string;
  userName?: string;
  nameKind?: string;
}

/** What a person needs to know of a session, in the order they need it. */
export const STATUSES = ["needsYou", "failed", "working", "finished", "idle", "ended"] as const;
export type Status = (typeof STATUSES)[number];

export const STATUS_WORD: Record<Status, string> = {
  needsYou: "Needs you",
  failed: "Failed",
  working: "Working",
  finished: "Finished",
  idle: "Idle",
  ended: "Ended",
};

/** A session as it is shown. */
export interface Session {
  id: string;
  /** A chat is drawn here. The other kind runs in a terminal the old window has. */
  kind: "chat" | "terminal";
  title: string;
  status: Status;
  /** The workspace it is in, when that still exists. */
  workspace: Workspace | null;
  cwd: string;
  startedMs: number;
  scheduled: boolean;
  exit: Exit | null;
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
    }));
  const chats = (known.chats ?? []).map((c): Session => ({
    id: c.session,
    kind: "chat",
    title: c.title,
    status: statusOf({ state: c.state, exit: null }),
    workspace: workspace(c.workspaceId),
    cwd: c.cwd,
    startedMs: c.startedMs,
    scheduled: false,
    exit: null,
  }));
  return [...terminals, ...chats].sort((a, b) => a.startedMs - b.startedMs || a.id.localeCompare(b.id));
}

/** Sessions by what they need, without the empty groups. */
export function byStatus(sessions: Session[]): { status: Status; sessions: Session[] }[] {
  return STATUSES
    .map((status) => ({ status, sessions: sessions.filter((s) => s.status === status) }))
    .filter((group) => group.sessions.length > 0);
}

/** How many sessions wait for a person, whatever the reason. */
export function waitingFor(sessions: Session[]): number {
  return sessions.filter((s) => s.status === "needsYou" || s.status === "failed").length;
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
