/** Invented pull requests, for `fake-host.ts`. */
import type { OpenPull, PullDiff, PullFile } from "./pulls";

const REPO = "https://github.com/acme/relay";
const BODY = "Notes that come in one file kept no order of their own, so two with the same time changed places at every sync.\n\n## What changes\n- Each note gets the number it had in its file.\n- `sort()` falls back to it.\n\nCloses #198.";
const PATCH = ["-  notes.sort((a, b) => a.time - b.time);", "+  // Two notes of one minute keep the order of their file.", "+  notes.sort((a, b) => a.time - b.time || a.place - b.place);", "   return notes;", " }"];

export function fakePulls(taken: { number: number; url: string } | null): Record<string, (p: Record<string, unknown>) => unknown> {
  const now = Date.now();
  const pull = (number: number, title: string, hours: number, more: Partial<OpenPull> = {}): OpenPull => ({
    number, title, author: "annlee", isDraft: false, headRefName: `issue-${number}`, headRefOid: `${number}`.padEnd(40, "a"), baseRefName: "main", isCrossRepository: false, reviewDecision: null,
    checks: { kind: "passed", total: 6 }, mergeable: "MERGEABLE", mergeStateStatus: "CLEAN", updatedAt: new Date(now - hours * 3_600_000).toISOString(), url: `${REPO}/pull/${number}`, labels: [], ...more,
  });
  let all = [
    pull(231, "Number the notes of one import", 1, { reviewDecision: "APPROVED" }),
    pull(229, "Read settings from one place", 5, { checks: { kind: "running", done: 3, total: 6 } }),
    pull(226, "Move the parser to its own crate", 30, { checks: { kind: "failed", failed: 1, total: 6 }, author: "dev" }),
    pull(220, "Say what a refund costs", 52, { mergeable: "CONFLICTING", author: "marek", isCrossRepository: true }),
    pull(202, "Try a darker dark theme", 200, { isDraft: true, checks: { kind: "none" } }),
    ...(taken ? [pull(taken.number, "Index notes by their headings", 3, { url: taken.url, author: "dev", reviewDecision: "REVIEW_REQUIRED", mergeStateStatus: "BLOCKED" })] : []),
  ];
  const file = (path: string, more: Partial<PullFile> = {}): PullFile => ({
    path, previousPath: null, status: "modified", additions: 2, deletions: 1, blobUrl: `${REPO}/blob/a/${path}`, omitted: null,
    hunks: [{ header: "@@ -40,3 +40,4 @@ export function ordered(notes: Note[])", lines: PATCH }], ...more,
  });
  const files = [
    file("src/import/order.ts"), file("src/import/place.ts", { status: "added", additions: 2, deletions: 0, hunks: [{ header: "@@ -0,0 +1,2 @@", lines: ["+export const placeOf = (at: number) => at;", "+"] }] }),
    file("docs/import.md", { status: "renamed", previousPath: "docs/importing.md", additions: 0, deletions: 0, hunks: [] }),
    file("tests/import/long.test.ts", { additions: 3120, deletions: 0, hunks: [], omitted: { kind: "tooLargeLocal", lines: 3120 } }),
  ];
  const drop = (number: unknown) => { all = all.filter((p) => p.number !== number); return null; };
  return {
    pr_list: ({ workspaceId }) => (workspaceId === "relay" ? all : []),
    pr_detail: () => ({ body: BODY, additions: 3124, deletions: 1, changedFiles: 4, files: [] }),
    pr_diff: ({ number }): PullDiff => ({ headRefOid: `${number}`.padEnd(40, "a"), files, totalFiles: 4 }),
    pr_file_patch: ({ fileIndex }) => ({ ...files[fileIndex as number], omitted: null, hunks: [{ header: "@@ -0,0 +1,3 @@", lines: ["+import { ordered } from \"../../src/import/order\";", "+", "+it(\"keeps the order\", () => {"] }] }),
    pr_merge_options: () => ({ strategies: ["merge", "squash"], default: "merge", repoDeletesBranch: false }),
    pr_merge: ({ number, headOid }) => {
      if (all.find((p) => p.number === number)?.headRefOid !== headOid) throw { code: "failed", message: "the head of the pull request was moved" };
      return drop(number);
    },
    pr_close: ({ number }) => drop(number),
  };
}
