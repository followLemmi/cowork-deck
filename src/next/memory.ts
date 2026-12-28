/** What is kept of all that was done: notes of finished tasks, facts of a project, and
 *  lessons that hold in every one. Markdown files on the daemon's machine. */
import type { Host } from "./host";
import { messageOf } from "./host";

/** `corpus::Listed` in the core. */
export interface Kept {
  file: string;
  /** The project, or `Diaries`. */
  scope: string;
  room: string | null;
  kind: "session" | "facts" | "diary" | "other";
  /** A day for a note, a month for lessons, empty for the rest. */
  when: string;
  title: string;
  size: number;
  /** Seconds. */
  mtime: number;
}
/** `sidecar::Status`. */
export interface IndexState {
  state: "absent" | "empty" | "ready";
  files: number;
  chunks: number;
  model: { state: "absent" | "partial" | "present"; have: number; total: number };
}
export interface Hit { file: string; scope: string; room: string | null; text: string; date: string | null; score: number }
/** `memory::ModelDownload`. */
export interface Fetching { phase: "fetching" | "verifying" | "ready" | "failed"; got: number; total: number; error?: string }
/** `queue::WrapupJob`, as much of it as is shown. */
export interface Job {
  jobId: string;
  workspaceId: string;
  sessionName: string | null;
  sessionId: string;
  state: "queued" | "running" | "done" | "failed";
  lastError: string | null;
  cost: { inputTokens: number; outputTokens: number; usd?: number } | null;
}
export interface Room { name: string; description: string }
export interface Fact { date: string; text: string; /** The day it stopped being true. */ until: string | null }
export interface Lesson { date: string; project: string; severity: string; category: string; what: string; avoid: string }

export interface MemoryState {
  /** `null` until the daemon has answered. */
  notes: Kept[] | null;
  jobs: Job[];
  index: IndexState | null;
  fetching: Fetching | null;
  problem: string | null;
}

export class Memory {
  private state: MemoryState = { notes: null, jobs: [], index: null, fetching: null, problem: null };
  private watchers = new Set<() => void>();
  constructor(private readonly host: Host) {}

  readonly read = (): MemoryState => this.state;
  /** Read again for as long as somebody looks. */
  readonly watch = (tell: () => void): (() => void) => {
    this.watchers.add(tell);
    if (this.watchers.size === 1) void this.refresh();
    return () => this.watchers.delete(tell);
  };
  private set(change: Partial<MemoryState>): void {
    this.state = { ...this.state, ...change };
    this.watchers.forEach((tell) => tell());
  }
  readonly changed = (): void => { if (this.watchers.size) void this.refresh(); };

  readonly refresh = async (): Promise<void> => {
    // What can be searched is told by a program that may be missing, and the notes are there without it.
    void this.host.call<IndexState>("memory_status").then((index) => this.set({ index }), () => this.set({ index: null }));
    try {
      const [notes, jobs] = await Promise.all([this.host.call<Kept[]>("memory_notes"), this.host.call<Job[]>("memory_jobs")]);
      this.set({ notes, jobs, problem: null });
    } catch (why) {
      this.set({ problem: messageOf(why) });
    }
  };

  readonly fetched = (fetching: Fetching): void => {
    this.set({ fetching });
    if (fetching.phase === "ready" || fetching.phase === "failed") this.changed();
  };
  /** Fetches the model that finds notes by what they mean. */
  readonly fetch = async (): Promise<void> => {
    this.set({ fetching: { phase: "fetching", got: this.state.index?.model.have ?? 0, total: this.state.index?.model.total ?? 0 } });
    try {
      await this.host.call("memory_download_model");
    } catch (why) {
      this.set({ fetching: { phase: "failed", got: 0, total: 0, error: messageOf(why) } });
    }
  };
  /** So that the first question is not the one that waits for the model. */
  readonly warm = (): void => void this.host.call("memory_warm").catch(() => {});
  readonly find = (query: string) => this.host.call<Hit[]>("memory_search", { query, workspaceId: null, top: 12 });
  readonly open = async (file: string): Promise<string> => (await this.host.call<{ markdown: string }>("memory_read_note", { file })).markdown;
  readonly save = (file: string, markdown: string) => this.host.call("memory_save_note", { file, markdown });
  readonly again = (jobId: string) => this.host.call<boolean>("memory_retry_job", { jobId });
  /** Says which file it is. */
  readonly write = (workspaceId: string, title: string, tldr: string, body: string) => this.host.call<string>("memory_write_note", { workspaceId, title, tldr, body });
  readonly addFact = (workspaceId: string, fact: string) => this.host.call("memory_add_fact", { workspaceId, fact });
  readonly replaceFact = async (workspaceId: string, old: string, replacement: string): Promise<void> => {
    if (!await this.host.call<boolean>("memory_supersede_fact", { workspaceId, old, replacement })) throw { code: "failed", message: "This fact was changed meanwhile. Look at the list again." };
  };
  readonly addLesson = (room: string, workspace: string, severity: string, category: string, what: string, avoid: string) =>
    this.host.call("memory_add_lesson", { room, workspace, severity, category, what, avoid });
  readonly rooms = () => this.host.call<Room[]>("memory_rooms");
  readonly saveRoom = (name: string, description: string) => this.host.call<string>("memory_save_room", { name, description });
  readonly renameRoom = (from: string, to: string) => this.host.call<string>("memory_rename_room", { from, to });
  readonly closeRoom = (name: string) => this.host.call<boolean>("memory_retire_room", { name });
}

/** The front matter, which is the machine's, and what a person reads. */
export function apart(markdown: string): [string, string] {
  const front = /^---\n[\s\S]*?\n---\n\s*/.exec(markdown)?.[0] ?? "";
  return [front, markdown.slice(front.length)];
}
/** Without the heading that the page has already. */
export const bodyOf = (text: string): string => text.replace(/^# .*\n+/, "").trim();
export const hasSummary = (text: string): boolean => text.split("\n").some((l) => /^##\s?TL;DR\s*$/i.test(l));

/** A note's own heading begins with its day, which is shown beside it. */
export function nameOf(n: { kind: Kept["kind"]; title: string; when: string; room: string | null }): string {
  if (n.kind === "facts") return "What is known";
  if (n.kind === "diary") return `Lessons: ${n.room}`;
  return (n.when && n.title.startsWith(n.when) && n.title.slice(n.when.length).replace(/^\s*[—–-]\s*/, "")) || n.title;
}

/** `2026-08-31` or `2026-08`, as it is said. */
export function dayOf(when: string, now: number): string {
  const [y, m, d] = when.split("-").map(Number);
  if (!y || !m) return "";
  const year = y === new Date(now).getFullYear() ? {} : { year: "numeric" as const };
  return new Date(y, m - 1, d || 1, 12).toLocaleDateString("en-GB", d ? { day: "numeric", month: "short", ...year } : { month: "long", ...year });
}

export interface Shelf { id: string; name: string; notes: Kept[] }
/** One for each project, the one last written in first, and the lessons after them. */
export function shelves(notes: Kept[], projects: { id: string; name: string }[]): Shelf[] {
  const of = new Map<string, Kept[]>();
  for (const n of notes) {
    const id = n.kind === "diary" ? "Diaries" : n.scope;
    of.set(id, [...(of.get(id) ?? []), n]);
  }
  const last = (s: Shelf) => (s.id === "Diaries" ? -1 : Math.max(...s.notes.map((n) => n.mtime)));
  const order = (a: Kept, b: Kept) => Number(b.kind === "facts") - Number(a.kind === "facts") || b.when.localeCompare(a.when) || b.mtime - a.mtime;
  return [...of].map(([id, all]) => ({
    id, notes: all.sort(order),
    name: id === "Diaries" ? "Lessons, for every project" : projects.find((p) => p.id === id)?.name ?? "A project that is gone",
  })).sort((a, b) => last(b) - last(a));
}

/** The lines of `Facts.md`, and what else somebody wrote there. */
export function factsIn(markdown: string): { facts: Fact[]; rest: string } {
  const facts: Fact[] = [];
  const rest: string[] = [];
  for (const line of markdown.split("\n")) {
    const at = /^\s*- (\S+) \[(active|superseded(?: (\S+))?)\] (.*)$/.exec(line);
    if (at) facts.push({ date: at[1], text: at[4].trim(), until: at[2] === "active" ? null : at[3] ?? at[1] });
    else rest.push(line);
  }
  return { facts, rest: rest.join("\n").replace(/^# .*$/m, "").trim() };
}

/** The lines of a room's month, and what else somebody wrote there. */
export function lessonsIn(markdown: string): { lessons: Lesson[]; rest: string } {
  const lessons: Lesson[] = [];
  const rest: string[] = [];
  for (const line of markdown.split("\n")) {
    const of = /^- (\d{4}-\d\d-\d\d) \| /.test(line) ? line.slice(2).split("|").map((p) => p.trim()) : [];
    if (of.length === 6) lessons.push({ date: of[0], project: of[1], severity: of[2], category: of[3], what: of[4], avoid: of[5] });
    else rest.push(line);
  }
  return { lessons: lessons.reverse(), rest: rest.join("\n").replace(/^# .*$/m, "").trim() };
}

/** A found passage in one line. */
export const passage = (text: string): string => text.replace(/^#+\s*/gm, "").replace(/[*`]/g, "").split(/\s+/).filter(Boolean).join(" ");

/** A found file as a listed one, where the list has it no more or not yet. */
export const listed = (hit: Hit, notes: Kept[]): Kept => notes.find((n) => n.file === hit.file) ?? {
  file: hit.file, scope: hit.scope, room: hit.room, when: hit.date ?? "", size: 0, mtime: 0,
  kind: hit.room ? "diary" : hit.file.endsWith("/Facts.md") ? "facts" : "session",
  title: titleOf(hit.file),
};

const mb = (bytes: number) => `${Math.round(bytes / 1_000_000)} MB`;
/** Why notes are not found by what they say, and whether fetching the model helps. */
export function lacks(index: IndexState | null): { why: string; fetch?: string } | null {
  if (!index) return { why: "Only titles can be searched: the part of the deck that reads notes did not answer." };
  const { state, total, have } = index.model;
  if (state === "partial") return { why: `The search model is partly here, ${mb(have)} of ${mb(total)}.`, fetch: "Finish the download" };
  if (state === "absent") return { why: `To find notes by what they say, and to let agents find them, the deck needs a search model. It is ${mb(total)}, downloaded once, and runs on this machine.`, fetch: "Download it" };
  if (index.files > 0 && !index.chunks) return { why: "Only titles can be searched so far: what is written is too short to be found by what it says." };
  if (index.state === "absent") return { why: "The notes are being read for the first time. Until then only titles can be searched." };
  return null;
}
export function progress(f: Fetching): string {
  if (f.phase === "verifying") return "Checking that the model works";
  if (f.phase === "ready") return "The model is here.";
  if (f.phase === "failed") return f.error ?? "The model could not be downloaded.";
  return f.total ? `Downloading, ${mb(f.got)} of ${mb(f.total)}` : "Downloading";
}

/** What the notes written lately took, or `null` if there are none. */
export function took(jobs: Job[]): string | null {
  const paid = jobs.filter((j) => j.cost);
  if (!paid.length) return null;
  const tokens = paid.reduce((n, j) => n + j.cost!.inputTokens + j.cost!.outputTokens, 0);
  const usd = paid.reduce((n, j) => n + (j.cost!.usd ?? 0), 0);
  return `${paid.length === 1 ? "The last note" : `The last ${paid.length} notes`} took ${tokens.toLocaleString("en")} tokens${usd ? `, about $${usd.toFixed(usd < 0.1 ? 3 : 2)}` : ""}.`;
}

/** What a file is called before it is read. */
export function titleOf(file: string): string {
  const parts = file.split("/");
  if (parts[0] === "Diaries") return `Lessons: ${parts[1]}`;
  const name = parts[parts.length - 1].replace(/\.md$/, "");
  return name === "Facts" ? "What is known" : name.replace(/^\d\d-/, "").replace(/-/g, " ");
}
