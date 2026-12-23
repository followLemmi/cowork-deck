/** The issues a person gathered by hand, and what they are like now (ADR-0031). What
 *  is on record says which they are; the rest is read from the tracker. */
import { createContext, useContext, useSyncExternalStore } from "react";
import type { Deck } from "./deck";
import { hubNamed } from "./github";
import { messageOf } from "./host";
import type { JiraCard, Parts } from "./jira-board";
import type { JiraAccount, Session } from "./model";

export const FAVOURITES = "favourites";
/** How often they are read again while somebody looks at the window. */
const EVERY = 5 * 60_000;
/** An issue that has a session is part of something at most this far up. */
const UP = 3;
const DAY = 86_400_000;
/** After this many days it is said how long one lies there. */
const LONG = 7;

export interface Where { site: string; key: string }
export interface Item extends Where {
  title: string;
  addedMs: number;
  note?: string;
  /** The day to be reminded of it, `2027-01-09`. */
  remind?: string;
  reminded?: boolean;
  seen?: { updated: string; parts: number };
}
export interface List { id: string; name: string; by?: string; finishedMs?: number; items: Item[] }
export interface News { comments: number; changes: number; state?: string }

export interface ListsState {
  /** `null` until they are read, and where the core has none. */
  lists: List[] | null;
  /** By {@link idOf}. `null` is one that the account cannot see, or that is gone. */
  cards: Record<string, JiraCard | null>;
  parts: Record<string, Parts>;
  /** What is new with them since the person looked, in words. */
  told: Record<string, string>;
  problem: string | null;
  /** What was just done, and can be undone. */
  done: { said: string; undo: () => void } | null;
}

export const idOf = (w: Where) => `${w.site} ${w.key}`;
export const whereOf = (site: string, card: { key: string }): Where => ({ site, key: card.key });
const bare = ({ site, key }: Where): Where => ({ site, key });
/** Which issue an address is of. */
export function issueAt(url: string | null | undefined): Where | null {
  const hub = hubNamed(url ?? "");
  if (hub) return bare(hub);
  const found = /^https:\/\/([^/]+)\/browse\/([A-Z][A-Z0-9_]*-\d+)$/.exec(url ?? "");
  return found && { site: found[1], key: found[2] };
}

const many = (n: number, one: string, more: string) => (n === 1 ? one : `${n} ${more}`);
/** What there is to say of what others did, or nothing. */
export function sayNews(n: News): string | null {
  if (n.state) return `Now ${n.state}`;
  if (n.comments) return many(n.comments, "New comment", "new comments");
  return n.changes ? "Changed" : null;
}

/** The day it is here, as days are kept. */
export const today = (now: number) => {
  const d = new Date(now);
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
};
const noon = (day: string) => new Date(`${day}T12:00:00`).getTime();
export const daysTo = (day: string, now: number) => Math.round((noon(day) - noon(today(now))) / DAY);
export const sayDay = (day: string, now: number) => {
  const n = daysTo(day, now);
  if (n === 0) return "Today";
  if (n === 1) return "Tomorrow";
  const at = new Date(noon(day));
  return n > 1 && n < 7 ? at.toLocaleDateString("en", { weekday: "long" })
    : at.toLocaleDateString("en", { day: "numeric", month: "short", ...(at.getFullYear() === new Date(now).getFullYear() ? {} : { year: "numeric" }) });
};
export const isDue = (i: Item, now: number) => !!i.remind && daysTo(i.remind, now) <= 0;
export const lies = (i: Item, now: number) => { const days = Math.floor((now - i.addedMs) / DAY); return days >= LONG ? `Here for ${days} days` : null; };

export class Lists {
  private state: ListsState = { lists: null, cards: {}, parts: {}, told: {}, problem: null, done: null };
  private watchers = new Set<() => void>();
  private accounts: JiraAccount[] = [];
  /** What each issue is part of, by what is at hand. */
  private above = new Map<string, string | null>();
  /** What was already asked of an issue as it is, so that it is asked once. */
  private asked = new Map<string, { updated: string; said: string | null }>();
  private forget: ReturnType<typeof setTimeout> | undefined;
  /** A finished plan that is looked at. */
  private shown: string | null = null;
  private running: string[] = [];
  /** Items that are goals here, which are read along with those of the lists. */
  private goals: Where[] = [];
  /** What is unfolded in each list and how far it is scrolled, to come back to. */
  readonly kept = new Map<string, unknown>();

  constructor(private deck: Deck) {}

  readonly read = () => this.state;
  readonly watch = (tell: () => void): (() => void) => {
    this.watchers.add(tell);
    return () => this.watchers.delete(tell);
  };
  private set(more: Partial<ListsState>) {
    this.state = { ...this.state, ...more };
    for (const tell of this.watchers) tell();
  }

  /** Begin with the accounts there are. Returns the way to stop. */
  readonly begin = (accounts: JiraAccount[]): (() => void) => {
    this.accounts = accounts;
    void this.refresh();
    const timer = setInterval(() => { if (!document.hidden) void this.refresh(); }, EVERY);
    return () => clearInterval(timer);
  };

  readonly accountOf = (site: string) => this.accounts.find((a) => a.site === site);
  readonly list = (id: string) => this.state.lists?.find((l) => l.id === id);
  readonly has = (id: string, w: Where) => !!this.list(id)?.items.some((i) => i.key === w.key && i.site === w.site);
  /** The plans that are not finished. */
  readonly plans = () => (this.state.lists ?? []).filter((l) => l.id !== FAVOURITES && !l.finishedMs);

  readonly refresh = async (): Promise<void> => {
    try {
      this.set({ lists: await this.deck.host.call<List[]>("read_lists"), problem: null });
    } catch (why) {
      // A core from before there were any. Without them the rest is as it was.
      return this.state.lists ? this.set({ problem: messageOf(why) }) : undefined;
    }
    await this.look();
  };

  /** Told which goals somebody is at work on, to say how far they are. */
  readonly follow = (goals: Where[]) => {
    const fresh = goals.some((g) => !this.goals.some((h) => idOf(h) === idOf(g)));
    this.goals = goals;
    if (fresh) void this.look();
  };

  readonly show = (id: string) => { this.shown = id; void this.look(); };

  /** Read what the issues in sight are like, and what is new with them. */
  private look = async (): Promise<void> => {
    const items = (this.state.lists ?? []).filter((l) => !l.finishedMs || l.id === this.shown).flatMap((l) => l.items);
    await Promise.all(this.accounts.filter((a, n) => this.accounts.findIndex((b) => b.site === a.site) === n).map(async (a) => {
      const here = [...new Map(items.filter((i) => i.site === a.site).map((i) => [i.key, i])).values()];
      const keys = [...new Set([...here, ...this.goals.filter((g) => g.site === a.site)].map((i) => i.key))];
      if (!keys.length) return;
      try {
        const cards = await this.deck.host.call<Record<string, JiraCard>>("read_jira_issues", { account: a.id, keys });
        this.set({ cards: { ...this.state.cards, ...Object.fromEntries(keys.map((k) => [idOf({ site: a.site, key: k }), cards[k] ?? null])) }, problem: null });
        const parts: Record<string, Parts> = {};
        const there = keys.filter((k) => cards[k]);
        for (let n = 0; n < there.length; n += 100) {
          const some = there.slice(n, n + 100);
          const count = await this.deck.countJiraParts(a.id, some.map((k) => cards[k].key));
          // One that has none any more is not in the answer.
          for (const k of some) parts[idOf({ site: a.site, key: k })] = count[cards[k].key] ?? { done: 0, total: 0 };
        }
        this.set({ parts: { ...this.state.parts, ...parts } });
        await this.hear(a, here, cards, parts);
      } catch (why) {
        this.set({ problem: messageOf(why) });
      }
    }));
  };

  private hear = async (a: JiraAccount, items: Item[], cards: Record<string, JiraCard>, parts: Record<string, Parts>) => {
    const told: Record<string, string> = {};
    const saw: (Where & { updated: string; parts: number })[] = [];
    for (const i of items) {
      const card = cards[i.key];
      if (!card) continue;
      const [id, total] = [idOf(i), parts[idOf(i)]?.total ?? 0];
      const now = { ...bare(i), updated: card.updated, parts: total };
      if (!i.seen) saw.push(now);
      else if (total > i.seen.parts) told[id] = many(total - i.seen.parts, "New part", "new parts");
      else if (card.updated !== i.seen.updated) {
        const key = `${id} ${i.seen.updated}`;
        let known = this.asked.get(key);
        if (known?.updated !== card.updated) {
          const news = await this.deck.host.call<News>("read_jira_news", { account: a.id, key: card.key, since: i.seen.updated }).catch(() => null);
          // Asked again with the next reading.
          if (!news) continue;
          this.asked.set(key, (known = { updated: card.updated, said: sayNews(news) }));
        }
        if (known.said) told[id] = known.said; else saw.push(now);
      } else if (total < i.seen.parts) saw.push(now);
    }
    const here = new Set(items.map(idOf));
    this.set({ told: { ...Object.fromEntries(Object.entries(this.state.told).filter(([id]) => !here.has(id))), ...told } });
    if (saw.length) await this.does("saw_issues", { issues: saw }).catch(() => {});
  };

  /** The person looks at an issue, as it is now. */
  readonly saw = (site: string, card: JiraCard, parts?: number) => {
    const w = whereOf(site, card);
    const item = this.state.lists?.flatMap((l) => l.items).find((i) => i.key === w.key && i.site === w.site);
    const id = idOf(w);
    if (!item) {
      // A goal is in no list, and what it is like is known by the same card.
      if (this.goals.some((g) => idOf(g) === id)) this.set({ cards: { ...this.state.cards, [id]: card } });
      return;
    }
    const { [id]: _, ...told } = this.state.told;
    const seen = { updated: card.updated, parts: parts ?? this.state.parts[id]?.total ?? item.seen?.parts ?? 0 };
    this.set({ told, cards: { ...this.state.cards, [id]: card } });
    if (seen.updated !== item.seen?.updated || seen.parts !== item.seen?.parts) void this.does("saw_issues", { issues: [{ ...w, ...seen }] }).catch(() => {});
  };

  private does = async (method: string, params: Record<string, unknown>) => {
    const lists = await this.deck.host.call<List[]>(method, params);
    this.set({ lists });
    return lists;
  };
  /** The same for what a person did, which says so when it did not work. */
  private act = async (method: string, params: Record<string, unknown>): Promise<List[] | null> => {
    try {
      return await this.does(method, params);
    } catch (why) {
      this.set({ done: null, problem: messageOf(why) });
      return null;
    }
  };
  private say = (said: string, undo: () => void) => {
    clearTimeout(this.forget);
    this.set({ done: { said, undo: () => { this.quiet(); undo(); } } });
    this.forget = setTimeout(this.quiet, 8000);
  };
  readonly quiet = () => { clearTimeout(this.forget); this.set({ done: null }); };
  readonly calm = () => this.set({ problem: null });

  /** Make a plan and say which it is. */
  readonly make = async (name: string, site?: string, cards: JiraCard[] = []): Promise<string | null> => {
    const lists = await this.act("make_list", { name });
    const id = lists?.[lists.length - 1].id ?? null;
    if (id && site && cards.length) await this.put(id, site, cards);
    return id;
  };
  readonly save = (l: List, to: { name?: string; by?: string | null; finished?: boolean }) =>
    this.act("save_list", { id: l.id, name: to.name ?? l.name, by: to.by === undefined ? l.by ?? null : to.by, finished: to.finished ?? !!l.finishedMs });
  readonly finish = async (l: List) => {
    if (await this.save(l, { finished: true })) this.say(`${l.name} is finished.`, () => void this.save(l, { finished: false }).then(this.look));
  };
  readonly remove = (id: string) => this.act("remove_list", { id });

  readonly put = async (id: string, site: string, cards: JiraCard[]): Promise<void> => {
    const now = cards.filter((c) => !this.has(id, whereOf(site, c)));
    if (!now.length) return;
    // Shown at once as what it is, before it is read anew.
    this.set({ cards: { ...this.state.cards, ...Object.fromEntries(now.map((c) => [idOf(whereOf(site, c)), c])) } });
    const lists = await this.act("put_in_list", { list: id, items: now.map((c) => ({ ...whereOf(site, c), title: c.title })), before: null });
    if (lists) {
      const name = lists.find((l) => l.id === id)!.name;
      this.say(`${now.length === 1 ? now[0].key : `${now.length} issues`} added to ${name}.`, () => void (async () => {
        for (const c of now) await this.act("take_from_list", { list: id, item: whereOf(site, c) });
      })());
      void this.look();
    }
  };
  readonly take = async (id: string, all: Where[]): Promise<void> => {
    const list = this.list(id);
    if (!list) return;
    const was = all.flatMap((w) => {
      const at = list.items.findIndex((i) => i.key === w.key && i.site === w.site);
      return at < 0 ? [] : [{ item: list.items[at], next: list.items.slice(at + 1).find((i) => !all.some((o) => idOf(o) === idOf(i))) }];
    });
    for (const { item } of was) if (!await this.act("take_from_list", { list: id, item: bare(item) })) return;
    if (was.length) this.say(`${was.length === 1 ? was[0].item.key : `${was.length} issues`} taken out of ${list.name}. ${was.length === 1 ? "It is" : "They are"} as before in ${was[0].item.key.includes("/") ? "GitHub" : "Jira"}.`, () => void (async () => {
      for (const { item, next } of was) await this.act("put_in_list", { list: id, items: [item], before: next ? bare(next) : null });
      void this.look();
    })());
  };
  readonly star = (site: string, card: JiraCard) => {
    const w = whereOf(site, card);
    return this.has(FAVOURITES, w) ? this.take(FAVOURITES, [w]) : this.put(FAVOURITES, site, [card]);
  };
  readonly place = (id: string, item: Where, before: Where | null) => {
    const list = this.list(id);
    const at = list?.items.find((i) => idOf(i) === idOf(item));
    if (!list || !at || (before && idOf(before) === idOf(item))) return;
    const rest = list.items.filter((i) => i !== at);
    const to = before ? rest.findIndex((i) => idOf(i) === idOf(before)) : rest.length;
    // It stays where it was put while the core is told.
    this.set({ lists: this.state.lists!.map((l) => (l === list ? { ...l, items: [...rest.slice(0, to), at, ...rest.slice(to)] } : l)) });
    void this.act("place_in_list", { list: id, item: bare(item), before: before && bare(before) }).then((ok) => { if (!ok) void this.refresh(); });
  };
  readonly note = (id: string, item: Where, note: string, remind: string | null) => this.act("note_in_list", { list: id, item: bare(item), note, remind });

  /** Told which sessions there are, to know what each is a part of. */
  readonly begun = async (sessions: Session[]): Promise<void> => {
    const on = [...new Map(sessions.flatMap((s) => { const w = issueAt(s.task?.issue?.url); return w ? [[idOf(w), w] as const] : []; })).values()];
    const now = on.map(idOf);
    if (now.join() === this.running.join()) return;
    this.running = now;
    let ask = on;
    for (let n = 0; n < UP && ask.length; n++) {
      const next: Where[] = [];
      for (const a of this.accounts) {
        const keys = ask.filter((w) => w.site === a.site && !this.above.has(idOf(w))).map((w) => w.key);
        if (!keys.length) continue;
        const cards = await this.deck.host.call<Record<string, JiraCard>>("read_jira_issues", { account: a.id, keys }).catch(() => null);
        // Tried again when there is another session.
        if (!cards) this.running = [];
        for (const key of cards ? keys : []) {
          const up = cards![key]?.parent?.key ?? null;
          this.above.set(idOf({ site: a.site, key }), up);
          if (up) next.push({ site: a.site, key: up });
        }
      }
      ask = next;
    }
    this.set({});
  };
  /** The sessions on an issue or on a part of it that somebody may want to go to. */
  readonly runs = (w: Where, sessions: Session[]): Session[] => sessions.filter((s) => {
    const on = issueAt(s.task?.issue?.url);
    if (!on || on.site !== w.site || s.agent || s.review || s.status === "done" || s.status === "ended" || s.status === "planned") return false;
    for (let key: string | null = on.key, n = 0; key && n <= UP; key = this.above.get(idOf({ site: w.site, key })) ?? null, n++) if (key === w.key) return true;
    return false;
  });

  /** How far a list has got: parts where there are some, and else the issue itself. */
  readonly far = (l: List): Parts => l.items.reduce((sum, i) => {
    const [card, parts] = [this.state.cards[idOf(i)], this.state.parts[idOf(i)]];
    if (card && !card.state.done && parts?.total) return { done: sum.done + parts.done, total: sum.total + parts.total };
    const n = card?.state.done && parts?.total ? parts.total : 1;
    return { done: sum.done + (card?.state.done ? n : 0), total: sum.total + n };
  }, { done: 0, total: 0 });
  readonly isDone = (i: Item) => !!this.state.cards[idOf(i)]?.state.done;
}

export const ListsIn = createContext<Lists | null>(null);
const NOBODY = () => () => {};
/** `null` where there are none to be had. */
export function useLists(): (ListsState & { lists: List[]; all: Lists }) | null {
  const all = useContext(ListsIn);
  const state = useSyncExternalStore(all?.watch ?? NOBODY, all?.read ?? (() => null));
  return all && state?.lists ? { ...state, lists: state.lists, all } : null;
}
