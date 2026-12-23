/** What a Jira board is made of, and what moving a card on it comes to. */
import type { JiraField } from "./jira-fields";

export interface Board { id: number; name: string; sprints: boolean }
export interface JiraColumn { name: string; states: string[]; max?: number }
export interface Sprint { id: number; name: string; active: boolean; goal?: string; end?: string }
export interface Laid { columns: JiraColumn[]; sprints: Sprint[]; filters: { id: number; name: string }[]; ranked: boolean }
export interface JiraState { id: string; name: string; done: boolean }
/** `picture` is where it is, for the core to fetch. */
export interface JiraPerson { id: string; name: string; picture?: string }
export interface JiraCard {
  key: string;
  title: string;
  url: string;
  project: string;
  state: JiraState;
  kind: string;
  labels: string[];
  updated: string;
  assignee?: JiraPerson;
  priority?: string;
  /** The epic it is part of, or the issue it is a subtask of. */
  parent?: { key: string; title: string };
  /** How many it has, where the tracker says so along with it. */
  parts?: Parts;
}
export interface Cards { cards: JiraCard[]; more: boolean }
/** `needs` is what Jira wants to be told with it. */
export interface JiraMove { id: string; to: JiraState; needs?: JiraField[] }
/** How one issue can stand to another: `outward` is said of the first. */
export interface JiraRelation { id: string; outward: string; inward: string }
export interface JiraChange { by: string; at: string; what: string; from: string; to: string }
export interface JiraSpent { by: string; at: string; time: string; note: string }
/** `mine` can be changed, unless it is `rough` and would lose something. */
export interface JiraComment { id: string; mine: boolean; rough: boolean; by: string; picture?: string; at: string; body: string }
export interface OpenedIssue {
  card: JiraCard;
  body: string;
  by: string;
  created: string;
  /** What it is linked to, in the words Jira has for it. */
  links: { id: string; how: string; card: JiraCard }[];
  attachments: { id: string; name: string; size: number; url: string; picture: boolean }[];
  comments: JiraComment[];
  /** How many older comments were not read. */
  earlier: number;
  moves: JiraMove[];
  watched: boolean;
  /** What its tracker has no place for on it: `files`, `time` and so on. */
  lacks?: string[];
}
/** An issue that is made, and why it is not in its sprint, if it is not. */
export interface MadeIssue { key: string; astray?: string }
/** A board can hold the work of several projects, and `project` is the one that is looked at. */
export interface Which { project?: string; sprint?: number; backlog?: boolean; filters: number[] }

/** How many issues name one as their parent. */
export interface Parts { done: number; total: number }

/** An issue with those of its parts that are at hand. */
export interface Branch { card: JiraCard; under: Branch[] }

/** Issues under their parents, where those are among them. The order is kept. */
export function forest(cards: JiraCard[]): Branch[] {
  const all = new Map(cards.map((card) => [card.key, { card, under: [] } as Branch]));
  const roots: Branch[] = [];
  for (const one of all.values()) (all.get(one.card.parent?.key ?? "")?.under ?? roots).push(one);
  return roots;
}

/** Whom, what kind and which label is in sight. Empty is everything. */
export interface Sieve { who: string; kind: string; label: string }
export const ALL: Sieve = { who: "", kind: "", label: "" };
export const NOBODY = "nobody";

export const passes = (s: Sieve) => (c: JiraCard) =>
  (!s.who || (s.who === NOBODY ? !c.assignee : c.assignee?.id === s.who)) && (!s.kind || c.kind === s.kind) && (!s.label || c.labels.includes(s.label));

export const columnOf = (columns: JiraColumn[], c: JiraCard) => columns.findIndex((col) => col.states.includes(c.state.id));

/** The parts of one item on a board, by column. Those that are part of nothing have no key. */
export interface Lane { key: string; title: string; cells: JiraCard[][] }

/** One lane for each item with parts, in the order of the board, and the rest after them. */
export function lanesOf(cards: JiraCard[], columns: JiraColumn[]): Lane[] {
  const all = new Map<string, Lane>();
  for (const c of cards) {
    const n = columnOf(columns, c);
    if (n < 0) continue;
    const key = c.parent?.key ?? "";
    if (!all.has(key)) all.set(key, { key, title: c.parent?.title || key, cells: columns.map(() => []) });
    all.get(key)!.cells[n].push(c);
  }
  return [...all.values()].sort((a, b) => Number(!a.key) - Number(!b.key));
}

/** Where a card is put: a column, and the one it comes before there, or `null` for the end. */
export interface Spot { column: number; before: string | null }

/** What it is put beside, for Jira, which keeps one order for all columns. `null`
 *  where it is where it was, or is alone. `list` is what is in sight of the column. */
export function besideOf(list: JiraCard[], key: string, before: string | null): { before?: string; after?: string } | null {
  const was = list.findIndex((c) => c.key === key);
  const rest = list.filter((c) => c.key !== key);
  const at = before === null ? rest.length : rest.findIndex((c) => c.key === before);
  if (at < 0 || was === at || !rest.length) return null;
  return at < rest.length ? { before: rest[at].key } : { after: rest[at - 1].key };
}

/** All cards, with one in another state or place. */
export function put(cards: JiraCard[], key: string, state: JiraState | null, beside: { before?: string; after?: string } | null): JiraCard[] {
  const card = cards.find((c) => c.key === key);
  if (!card) return cards;
  const now = state ? { ...card, state } : card;
  if (!beside) return cards.map((c) => (c === card ? now : c));
  const rest = cards.filter((c) => c !== card);
  const at = rest.findIndex((c) => c.key === (beside.before ?? beside.after));
  if (at < 0) return cards.map((c) => (c === card ? now : c));
  rest.splice(beside.before ? at : at + 1, 0, now);
  return rest;
}

/** Jira writes a time zone without the colon that not every browser does without. */
export const timeOf = (at: string) => Date.parse(at.replace(/([+-]\d\d)(\d\d)$/, "$1:$2"));

export const initials = (name: string) => name.split(/\s+/).filter(Boolean).slice(0, 2).map((w) => [...w][0].toUpperCase()).join("");
