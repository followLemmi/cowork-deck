/** What `gh` is signed in with on each machine, read once for all that show it. */
import { useEffect, useSyncExternalStore } from "react";
import type { Deck, DeckState } from "./deck";
import { NO_REACH, type Reach } from "./github";

interface Kept { reach: Reach | null; /** The projects it was asked for. */ of?: string }

const kept = new WeakMap<Deck, Kept>();
const watchers = new Set<() => void>();
let version = 0;
const watch = (tell: () => void) => { watchers.add(tell); return () => { watchers.delete(tell); }; };

export const reachOf = (deck: Deck): Reach | null => kept.get(deck)?.reach ?? null;

/** It takes `gh` a moment, and who is signed in there changes seldom. */
export async function lookAtGithub(deck: Deck): Promise<void> {
  const reach = await deck.reachGithub().catch(() => NO_REACH);
  kept.set(deck, { of: kept.get(deck)?.of, reach });
  version++;
  for (const tell of watchers) tell();
}

/** Asked of each machine when it is connected to, and when its projects change. */
export function useReaches(machines: { deck: Deck; state: DeckState }[]): void {
  useSyncExternalStore(watch, () => version);
  useEffect(() => {
    for (const { deck, state: { link, known } } of machines) {
      const was = kept.get(deck);
      const of = link.at === "open" ? known?.workspaces.map((w) => w.path).join("\n") : undefined;
      if (was?.of === of) continue;
      kept.set(deck, { reach: was?.reach ?? null, of });
      if (of !== undefined) void lookAtGithub(deck);
    }
  }, [machines]);
}
