/** Files a person looks through: whose they are, what the daemon says of them, and what
 *  of them is open. `work::look` and `work::files` in the core are the other half. */
import { createContext } from "react";
import type { EditorState, Text } from "@codemirror/state";
import type { Deck } from "./deck";

/** A project's folder, or a task's copy of it. */
export type Whose = { workspaceId: string } | { task: string };

export interface Entry { name: string; folder: boolean; ignored: boolean }
export interface Listing { entries: Entry[]; more: boolean }
export interface Names { names: string[]; more: boolean }
export interface Spot { path: string; line: number; text: string }
export interface Spots { places: Spot[]; more: boolean }
/** `known`: whether it is known what a declaration looks like in this language. */
export interface Declared extends Spots { known: boolean }
/** `text` is null if the file is as it was at the mark that was asked about. */
export interface Opened { mark: string; at: string; text: string | null }

/** A file that was opened, as it was left. */
export interface Kept {
  path: string;
  state: EditorState;
  /** What a person's changes began with. */
  from: Text;
  /** What is in the file now, where it is something else and there are changes to it here. */
  theirs: Text | null;
  /** The file's state that `from` or `theirs` is of. */
  mark: string;
  /** Where the file is on the daemon's machine. */
  at: string;
  top: number;
}

export const changed = (k: Kept): boolean => !k.state.doc.eq(k.from);

/** How many files are kept that have nothing unsaved in them. */
const MOST = 30;
const open = new Map<string, Map<string, Kept>>();
export const keyOf = (of: Whose): string => ("task" in of ? `task ${of.task}` : `project ${of.workspaceId}`);
const filesOf = (of: Whose): Map<string, Kept> => {
  const key = keyOf(of);
  return open.get(key) ?? open.set(key, new Map()).get(key)!;
};
export const keptOf = (of: Whose, path: string): Kept | undefined => filesOf(of).get(path);
export const unsaved = (of: Whose): string[] => [...filesOf(of).values()].filter(changed).map((k) => k.path);

export function keep(of: Whose, k: Kept): void {
  const files = filesOf(of);
  files.delete(k.path);
  files.set(k.path, k);
  const clean = [...files.values()].filter((k) => !changed(k));
  for (const old of clean.slice(0, Math.max(0, clean.length - MOST))) files.delete(old.path);
}

/** What makes `now` of `was`: everything between the first and the last difference. */
export function between(was: string, now: string): { from: number; to: number; insert: string } | null {
  if (was === now) return null;
  const least = Math.min(was.length, now.length);
  let head = 0;
  while (head < least && was[head] === now[head]) head++;
  let tail = 0;
  while (tail < least - head && was[was.length - 1 - tail] === now[now.length - 1 - tail]) tail++;
  return { from: head, to: was.length - tail, insert: now.slice(head, now.length - tail) };
}

/** Opens a file an agent named, where there is a page to show it on. */
export const OpenCode = createContext<((path: string, line?: number) => void) | null>(null);

const ENDS = new Set(("ts tsx mts cts js jsx mjs cjs vue svelte rs py pyi go java kt kts scala groovy cs swift php dart c h cc cpp cxx hh hpp m mm rb css scss sass less "
  + "html htm xml svg md mdx json jsonc json5 toml yaml yml ini cfg conf env sh bash zsh fish sql graphql proto txt lock gradle tf nix lua zig ex exs erl hs ml r jl").split(" "));

/** The file, and the line of it, that `text` names; null if it does not look like one. */
export function namesFile(text: string): { path: string; line?: number } | null {
  const [, path, line] = /^((?:\.{0,2}\/)?(?:[^\s/:*?#"'`<>|()]+\/)*[^\s/:*?#"'`<>|()]+)(?:(?::|#L)(\d+)(?:[-:]L?\d+)?)?$/.exec(text) ?? [];
  if (!path || path.includes("://") || !ENDS.has(path.slice(path.lastIndexOf(".") + 1).toLowerCase())) return null;
  return line ? { path, line: Number(line) } : { path };
}

/** `path`, as an agent at work in `cwd` names it, from the folder `root`; null if it is not in it. */
export function pathIn(root: string, cwd: string, path: string): string | null {
  const parts: string[] = [];
  for (const part of (path.startsWith("/") ? path : `${cwd}/${path}`).split("/")) {
    if (part === "..") parts.pop();
    else if (part && part !== ".") parts.push(part);
  }
  const whole = `/${parts.join("/")}`;
  const base = root.replace(/\/+$/, "");
  return whole.startsWith(`${base}/`) ? whole.slice(base.length + 1) : null;
}

/** Where `path` is if it is not there: an agent may name a file without its folder. */
export async function elsewhereIn(deck: Deck, of: Whose, path: string): Promise<string | null> {
  const { names } = await deck.findFiles(of, path);
  const same = names.filter((n) => n.endsWith(`/${path}`));
  return same.length === 1 ? same[0] : null;
}
