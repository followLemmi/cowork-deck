/** What is going on on every machine this window reaches, for the lists that show them
 *  together (ADR-0034). Everything else is of the one machine that is looked at. */
import type { Deck, DeckState } from "./deck";
import type { Machines } from "./Machines";
import { sessionsOf, talksOf, type Goal, type Session, type Workspace } from "./model";

export interface OnMachine {
  /** Its id, or `null` for this one. */
  machine: string | null;
  name: string;
  state: DeckState;
  workspaces: Workspace[];
  sessions: Session[];
  /** Those of machines that are not here themselves. */
  talks: Session[];
  goals: Goal[];
  deck: Deck;
}

export interface Everywhere {
  watch: (tell: () => void) => () => void;
  /** This machine first, and the others as they were paired, so that nothing moves. */
  read: () => OnMachine[];
}

const NONE: OnMachine[] = [];
export const NOWHERE: Everywhere = { watch: () => () => {}, read: () => NONE };

export function everywhere(decks: ReadonlyMap<string | null, Deck>, machines: Machines): Everywhere {
  let from: unknown[] = [];
  let all = NONE;
  const parts = new WeakMap<DeckState, Pick<OnMachine, "workspaces" | "sessions" | "talks" | "goals">>();
  const partsOf = (state: DeckState) => {
    let of = parts.get(state);
    if (!of) {
      const { known } = state;
      parts.set(state, of = { workspaces: known?.workspaces ?? [], sessions: known ? sessionsOf(known) : [], talks: known ? talksOf(known) : [], goals: known?.goals ?? [] });
    }
    return of;
  };
  return {
    watch: (tell) => {
      const stops = [machines.watch(tell), ...[...decks.values()].map((d) => d.watch(tell))];
      return () => { for (const stop of stops) stop(); };
    },
    read: () => {
      const { me, hosts } = machines.read();
      const rows = [{ id: null as string | null, name: me?.name ?? "This machine" }, ...hosts].filter((m) => decks.has(m.id));
      const now = [me, hosts, ...rows.map((m) => decks.get(m.id)!.read())];
      if (now.length === from.length && now.every((x, i) => x === from[i])) return all;
      from = now;
      const each = rows.map(({ id, name }) => { const deck = decks.get(id)!; const state = deck.read(); return { machine: id, name, state, deck, ...partsOf(state) }; });
      // The copy of a conversation is for when the machine it is held on is off.
      const held = new Set(each.flatMap((m) => m.sessions.map((s) => s.id)));
      return (all = each.map((m) => ({ ...m, talks: m.talks.filter((t) => !held.has(t.id)) })));
    },
  };
}
