/** What is open, one tab for each (ADR-0030). A plain click goes on in the tab one is in;
 *  with Ctrl or the middle button what is pressed opens in a tab of its own, behind. */
import { createContext, useEffect, useMemo, useState } from "react";
import type { Place } from "./App";

export type WorkPlace = Extract<Place, { at: "work" }>;
/** Where the Work page has got to by itself, to call its tab by and to come back to. */
export interface Seen { name: string; source: { account: string; project: string; name: string } | null; issue?: string; site?: string }
export interface Tab {
  id: number;
  place: Place;
  /** What Work was last asked for here. The page is kept as it is while the tab shows something else. */
  work?: WorkPlace;
  seen?: Seen;
}
export interface TabsState { tabs: Tab[]; on: number }

const START: Place = { at: "overview" };
const only = (place: Place): TabsState => ({ tabs: [{ id: 1, place, ...(place.at === "work" ? { work: place } : {}) }], on: 1 });

/** Opens what is asked for in a tab of its own if that is what was meant by the press. */
export const Aside = createContext<(to: Place) => boolean>(() => false);
/** The page is kept and not looked at. */
export const Away = createContext(false);

/** Whether what is being pressed right now is to open in another tab. */
let aside = false;

/** What of a place can be come back to another day. */
function lasting({ place, seen }: Tab): Place {
  switch (place.at) {
    case "work": return { at: "work", ...(seen?.source ? { source: seen.source } : {}), ...(seen?.issue ? { issue: seen.issue, site: seen.site } : {}) };
    case "new": return { at: "new", workspace: place.workspace };
    case "list": return { at: "list", id: place.id };
    default: return place;
  }
}

function read(key: string, first: Place): TabsState {
  try {
    const kept = JSON.parse(localStorage.getItem(key) ?? "null") as TabsState | null;
    if (!kept || kept.tabs.length < 2) return only(first);
    const on = kept.tabs.some((t) => t.id === kept.on) ? kept.on : kept.tabs[0].id;
    return { on, tabs: kept.tabs.map((t) => (t.id === on && t.place.at === "work" ? { ...t, work: t.place } : t)) };
  } catch {
    return only(first);
  }
}

/** One tab is as if there were none, and begins with the overview. */
function write(key: string, { tabs, on }: TabsState): void {
  if (tabs.length < 2) localStorage.removeItem(key);
  else localStorage.setItem(key, JSON.stringify({ on, tabs: tabs.map((t) => ({ id: t.id, place: lasting(t), seen: t.seen })) }));
}

export function into(was: TabsState, to: Place): TabsState {
  return {
    ...was, tabs: was.tabs.map((t) => {
      if (t.id !== was.on) return t;
      if (to.at !== "work") return { ...t, place: to };
      // Back to the page as it was left, unless something else is asked of it.
      const back = t.work && t.place.at !== "work" && (!to.issue || to.issue === t.seen?.issue);
      return { ...t, place: to, work: back ? t.work : to };
    }),
  };
}

export function beside(was: TabsState, to: Place, look = false): TabsState {
  const id = Math.max(...was.tabs.map((t) => t.id)) + 1;
  const at = was.tabs.findIndex((t) => t.id === was.on) + 1;
  const tab: Tab = { id, place: to, ...(look && to.at === "work" ? { work: to } : {}) };
  return { tabs: [...was.tabs.slice(0, at), tab, ...was.tabs.slice(at)], on: look ? id : was.on };
}

export function without(was: TabsState, id: number): TabsState {
  if (was.tabs.length < 2) return was;
  const at = was.tabs.findIndex((t) => t.id === id);
  const tabs = was.tabs.filter((t) => t.id !== id);
  return id === was.on ? turned({ tabs, on: 0 }, tabs[Math.min(at, tabs.length - 1)].id) : { ...was, tabs };
}

/** To another tab. One of Work is begun when it is first looked at. */
export function turned(was: TabsState, id: number): TabsState {
  return { on: id, tabs: was.tabs.map((t) => (t.id === id && t.place.at === "work" && !t.work ? { ...t, work: t.place } : t)) };
}

/** What a press on which goes somewhere, and changes nothing. */
const LEADS = ".sidebar .row, .finder .row, .group .line, .goal-name, .outline .what, .jira-card, .jira-row, .lane-name";

export function useTabs(key: string, wanted: Place | null) {
  const [state, set] = useState(() => (wanted ? into(read(key, START), wanted) : read(key, START)));
  useEffect(() => write(key, state), [key, state]);
  const does = useMemo(() => ({
    go: (to: Place) => { const apart = aside; set((was) => (apart ? beside(was, to) : into(was, to))); },
    aside: (to: Place) => { if (aside) set((was) => beside(was, to)); return aside; },
    turn: (id: number) => set((was) => turned(was, id)),
    close: (id: number) => set((was) => without(was, id)),
    /** Where a page has got to without being sent there. */
    tell: (id: number, seen: Seen) => set((was) => {
      const tab = was.tabs.find((t) => t.id === id);
      return !tab || JSON.stringify(tab.seen) === JSON.stringify(seen) ? was : { ...was, tabs: was.tabs.map((t) => (t === tab ? { ...t, seen } : t)) };
    }),
  }), []);

  useEffect(() => {
    const press = (el: HTMLElement) => { aside = true; try { el.click(); } finally { aside = false; } };
    const lead = (e: Event) => (e.target as Element | null)?.closest?.<HTMLElement>(LEADS) ?? null;
    const click = (e: MouseEvent) => {
      if (!e.isTrusted && aside) return;
      aside = e.ctrlKey || e.metaKey;
      // What goes somewhere later, once something is made, goes on where one is.
      if (aside) setTimeout(() => { aside = false; });
    };
    const down = (e: MouseEvent) => { if (e.button === 1 && lead(e)) e.preventDefault(); };
    const up = (e: MouseEvent) => {
      const el = e.button === 1 && lead(e);
      if (!el) return;
      e.preventDefault();
      press(el);
    };
    const keys = (e: KeyboardEvent) => {
      if (!(e.ctrlKey || e.metaKey) || e.altKey) return;
      const stop = () => { e.preventDefault(); e.stopPropagation(); };
      if (e.code === "Tab") {
        stop();
        return set((was) => {
          const at = was.tabs.findIndex((t) => t.id === was.on) + (e.shiftKey ? -1 : 1);
          return turned(was, was.tabs[(at + was.tabs.length) % was.tabs.length].id);
        });
      }
      // The rest means something to what runs in a shell.
      const within = (what: string) => !!(e.target as Element | null)?.closest?.(what);
      if (e.shiftKey || within(".xterm")) return;
      // A browser has tabs of its own.
      if (within("[data-own-keys]") && (e.code === "KeyT" || e.code === "KeyW")) return;
      const el = e.code === "Enter" && lead(e);
      if (el) { stop(); press(el); }
      else if (e.code === "KeyT") { stop(); set((was) => beside(was, START, true)); }
      else if (e.code === "KeyW") { stop(); set((was) => without(was, was.on)); }
      else if (/^Digit[1-9]$/.test(e.code)) {
        stop();
        // The last one by 9, as in browsers.
        set((was) => { const n = Number(e.code[5]); const to = n === 9 ? was.tabs[was.tabs.length - 1] : was.tabs[n - 1]; return to ? turned(was, to.id) : was; });
      }
    };
    window.addEventListener("click", click, true);
    window.addEventListener("mousedown", down, true);
    window.addEventListener("mouseup", up, true);
    window.addEventListener("keydown", keys, true);
    return () => {
      window.removeEventListener("click", click, true);
      window.removeEventListener("mousedown", down, true);
      window.removeEventListener("mouseup", up, true);
      window.removeEventListener("keydown", keys, true);
    };
  }, []);
  return { ...state, ...does, tab: state.tabs.find((t) => t.id === state.on)! };
}
