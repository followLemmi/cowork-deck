/** The open pull requests of the projects whose code is on GitHub. */
import type { Hunk as Lines } from "./changes";
import { hunksOf } from "./changes";
import type { Host } from "./host";
import { messageOf } from "./host";
import type { ChecksSummary, Session, Status } from "./model";

/** `gh_pr::PullRequest` in the core. */
export interface OpenPull {
  number: number;
  title: string;
  author: string;
  isDraft: boolean;
  headRefName: string;
  /** What is merged is what was looked at, and nothing pushed since. */
  headRefOid: string;
  baseRefName: string;
  isCrossRepository: boolean;
  reviewDecision: string | null;
  checks: ChecksSummary;
  mergeable: string;
  mergeStateStatus: string;
  updatedAt: string;
  url: string;
  labels: string[];
}
export interface PullText { body: string; additions: number; deletions: number; changedFiles: number }
interface FileHunk { header: string; lines: string[] }
export interface PullFile {
  path: string;
  previousPath: string | null;
  status: string;
  additions: number;
  deletions: number;
  blobUrl: string;
  hunks: FileHunk[];
  omitted: { kind: "tooLargeUpstream" | "unreported" } | { kind: "tooLargeLocal"; lines: number } | null;
}
export interface PullDiff { headRefOid: string; files: PullFile[]; totalFiles: number }
export type Way = "merge" | "squash" | "rebase";
export interface MergeOptions { strategies: Way[]; default: Way; repoDeletesBranch: boolean }

export interface Of { pulls: OpenPull[] | null; problem: string | null }
export type PullsState = Record<string, Of>;

/** Checks that run are over in a minute or so, and otherwise only a person changes anything. */
const FAST = 15_000;
const SLOW = 60_000;

export class Pulls {
  private state: PullsState = {};
  private watchers = new Set<() => void>();
  private of: string[] = [];
  private timer: ReturnType<typeof setTimeout> | undefined;
  constructor(private readonly host: Host) {}

  readonly read = (): PullsState => this.state;
  readonly watch = (tell: () => void): (() => void) => {
    this.watchers.add(tell);
    return () => {
      this.watchers.delete(tell);
      if (!this.watchers.size) { clearTimeout(this.timer); this.of = []; }
    };
  };
  /** Which projects are looked at from here on, for as long as somebody does. */
  readonly look = (workspaces: string[]): void => {
    this.of = workspaces;
    void this.refresh();
  };
  readonly refresh = async (): Promise<void> => {
    clearTimeout(this.timer);
    const asked = this.of;
    await Promise.all(asked.map(async (id) => {
      let now: Of;
      try {
        now = { pulls: await this.host.call<OpenPull[]>("pr_list", { workspaceId: id }), problem: null };
      } catch (why) {
        // What was there is still the best there is.
        now = { pulls: this.state[id]?.pulls ?? null, problem: sayWhy(messageOf(why)) };
      }
      this.state = { ...this.state, [id]: now };
      this.watchers.forEach((tell) => tell());
    }));
    if (asked !== this.of || !this.watchers.size) return;
    clearTimeout(this.timer);
    const running = asked.some((id) => this.state[id]?.pulls?.some((p) => p.checks.kind === "running" || p.mergeable === "UNKNOWN"));
    this.timer = setTimeout(() => void this.refresh(), running ? FAST : SLOW);
  };

  readonly text = (workspaceId: string, number: number) => this.host.call<PullText>("pr_detail", { workspaceId, number });
  readonly diff = (workspaceId: string, number: number) => this.host.call<PullDiff>("pr_diff", { workspaceId, number });
  /** One file by itself, which GitHub tells more of than it does among many. */
  readonly file = (workspaceId: string, number: number, fileIndex: number) => this.host.call<PullFile>("pr_file_patch", { workspaceId, number, fileIndex });
  readonly ways = (workspaceId: string) => this.host.call<MergeOptions>("pr_merge_options", { workspaceId });
  readonly merge = async (workspaceId: string, p: OpenPull, strategy: Way, deleteBranch: boolean): Promise<void> => {
    await this.host.call("pr_merge", { workspaceId, number: p.number, strategy, headOid: p.headRefOid, deleteBranch });
    this.gone(workspaceId, p.number);
  };
  readonly close = async (workspaceId: string, p: OpenPull): Promise<void> => {
    await this.host.call("pr_close", { workspaceId, number: p.number });
    this.gone(workspaceId, p.number);
  };
  /** GitHub lists it for a moment longer. */
  private gone(workspaceId: string, number: number): void {
    const was = this.state[workspaceId];
    if (was?.pulls) this.state = { ...this.state, [workspaceId]: { ...was, pulls: was.pulls.filter((p) => p.number !== number) } };
    this.watchers.forEach((tell) => tell());
    void this.refresh();
  }
}

function sayWhy(why: string): string {
  if (why.includes("no-account")) return "gh is not signed in where this project is from. Run gh auth login in a terminal.";
  if (why.includes("gh-not-found")) return "GitHub is reached with its own tool, gh, which is not on this machine.";
  return why;
}

/** Why it cannot be merged as it is, or `null`. */
export function cannot(p: OpenPull): string | null {
  if (p.isDraft) return "It is a draft.";
  if (p.mergeable === "CONFLICTING") return `It needs ${p.baseRefName} merged into it first.`;
  if (p.mergeable !== "MERGEABLE") return "GitHub is still working out whether it can be merged.";
  if (p.checks.kind === "running") return "Its checks are running.";
  if (p.mergeStateStatus === "BLOCKED") return "A review or a check it needs is missing.";
  return null;
}
export const statusOf = (p: OpenPull): Status =>
  p.isDraft ? "planned" : p.checks.kind === "failed" || p.mergeable === "CONFLICTING" ? "failed" : p.reviewDecision === "CHANGES_REQUESTED" ? "needsYou"
    : p.checks.kind === "running" ? "working" : cannot(p) ? "inReview" : "finished";

const CHECKS = (c: ChecksSummary): string => c.kind === "none" ? "" : c.kind === "running" ? `checks running, ${c.done} of ${c.total} done` : c.kind === "passed" ? "checks passed" : `${c.failed} of ${c.total} checks failed`;
const REVIEWS: Record<string, string> = { APPROVED: "approved", CHANGES_REQUESTED: "changes asked for", REVIEW_REQUIRED: "waits for a review" };
/** How it stands, the worst first. */
export const stands = (p: OpenPull): string =>
  [p.isDraft && "draft", p.mergeable === "CONFLICTING" && "conflicts", CHECKS(p.checks), REVIEWS[p.reviewDecision ?? ""]].filter(Boolean).join(", ");

const RANK: Partial<Record<Status, number>> = { failed: 0, needsYou: 0, planned: 2 };
/** What needs something first, drafts last. */
export const ordered = (all: OpenPull[]): OpenPull[] =>
  [...all].sort((a, b) => (RANK[statusOf(a)] ?? 1) - (RANK[statusOf(b)] ?? 1) || Date.parse(b.updatedAt) - Date.parse(a.updatedAt));

export const taskOf = (p: OpenPull, sessions: Session[]): Session | undefined => sessions.find((s) => s.task?.pull?.url === p.url && !s.agent && !s.review);
export const linesOf = (f: PullFile): Lines[] => hunksOf(f.hunks.flatMap((h) => [h.header, ...h.lines]).join("\n"));

/** What an agent is asked first of one. */
export const askAbout = (p: OpenPull): string =>
  `Read pull request #${p.number} with \`gh pr view ${p.number}\` and \`gh pr diff ${p.number}\`. Tell me what it changes, what may break, and what you would ask its author.`;
