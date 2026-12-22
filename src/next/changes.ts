/** What a task has changed, and what a person says about it line by line. The other
 *  half is `work::changes` in the core. */
import type { Finding, Pass } from "./model";

/** `changes::Changed`. */
export interface Changed {
  path: string;
  was: string | null;
  how: "added" | "changed" | "deleted" | "renamed";
  added: number;
  removed: number;
  binary: boolean;
  /** Another one means that it was written since. */
  stamp: number;
}

/** `changes::Changes`. */
export interface Changes {
  base: string;
  files: Changed[];
  more: number;
}

/** `changes::Patch`. */
export interface Patch {
  text: string;
  cut: boolean;
}

/** `files::Written`: what became of a person's text. */
export interface Written {
  /** Not if the file was changed meanwhile in the same lines. */
  saved: boolean;
  /** Changes made meanwhile in other lines are in it too. */
  merged: boolean;
  /** What is in the file now. */
  text: string;
}

export interface Line {
  kind: "same" | "added" | "removed";
  /** Its number before and after, where it is in either. */
  before: number | null;
  after: number | null;
  text: string;
}

export interface Hunk {
  /** What git says it is in, a function's first line say. */
  within: string;
  lines: Line[];
}

export function hunksOf(patch: string): Hunk[] {
  const hunks: Hunk[] = [];
  let before = 0;
  let after = 0;
  for (const line of patch.split("\n")) {
    const head = /^@@ -(\d+)(?:,\d+)? \+(\d+)(?:,\d+)? @@ ?(.*)$/.exec(line);
    if (head) {
      [before, after] = [Number(head[1]), Number(head[2])];
      hunks.push({ within: head[3], lines: [] });
      continue;
    }
    const lines = hunks[hunks.length - 1]?.lines;
    const text = line.slice(1);
    if (line[0] === "+") lines?.push({ kind: "added", before: null, after: after++, text });
    else if (line[0] === "-") lines?.push({ kind: "removed", before: before++, after: null, text });
    else if (line[0] === " ") lines?.push({ kind: "same", before: before++, after: after++, text });
    // What is left says that there is no line break at the end.
  }
  return hunks;
}

export interface Comment {
  path: string;
  /** The line as it was when this was said. */
  line: Line;
  text: string;
}

const isAt = (a: Line, b: Line) => a.text === b.text && a.kind === b.kind && a.before === b.before && a.after === b.after;

/** The comment on a line, if there is one. */
export const commentOn = (comments: Comment[], path: string, line: Line) =>
  comments.find((c) => c.path === path && isAt(c.line, line));

/** The comments on lines that are not in the patch any more, because the agent went on. */
export const adrift = (comments: Comment[], path: string, hunks: Hunk[]) =>
  comments.filter((c) => c.path === path && !hunks.some((h) => h.lines.some((l) => isAt(c.line, l))));

export const lineName = ({ before, after }: Line) => (before === null && after === null ? "the file" : after === null ? `line ${before} before the change` : `line ${after}`);

/** What the agent is told: where, which line in its own words, since it may have moved, and what about it. */
export function messageFor(comments: Comment[]): string {
  const quoted = ({ line: l }: Comment) => (l.before === null && l.after === null ? "" : `> ${l.text.trim() || "(an empty line)"}\n\n`);
  const one = (c: Comment) => `${c.path || "All of it"}, ${lineName(c.line)}:\n\n${quoted(c)}${c.text.trim()}`;
  return comments.length === 1 ? `About your changes, in ${one(comments[0])}`
    : `About your changes:\n\n${comments.map((c, i) => `**${i + 1}.** ${one(c)}`).join("\n\n")}`;
}

/** What a review left for the person, and which. */
export interface Note {
  by: string;
  finding: Finding;
}

export const notesFrom = (passes: Pass[]): Note[] =>
  passes.flatMap((p) => p.findings.filter((f) => !f.asked).map((finding) => ({ by: p.name, finding })));

/** Where a note belongs now: on its line, or where that line went. `null` if it is
 *  not among what is shown. */
export function placeOf({ line, code }: Finding, hunks: Hunk[]): Line | null {
  if (line === null) return null;
  const same = hunks.flatMap((h) => h.lines).filter((l) => l.after !== null && l.text === code);
  const far = (l: Line) => Math.abs(l.after! - line);
  return same.reduce<Line | null>((best, l) => (!best || far(l) < far(best) ? l : best), null);
}

/** The line a note is about where none is shown for it. */
export const lineOf = ({ line, code }: Finding): Line => ({ kind: "same", before: null, after: line, text: code });

/** What is not sent yet stays, whatever is looked at in the meantime. */
export const unsent = new Map<string, Comment[]>();
