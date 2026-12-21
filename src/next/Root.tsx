/** The window: this machine's deck, and another machine's when one is chosen. */
import { useEffect, useState, useSyncExternalStore } from "react";
import { App } from "./App";
import { Deck } from "./deck";
import type { Host } from "./host";
import { Machines } from "./Machines";

/** Each machine's deck keeps
 *  its connection while another is looked at, so going back finds it as it was. */
export function Root({ hostFor }: { hostFor: (machine: string | null) => Host }) {
  const [local] = useState(() => new Deck(hostFor(null)));
  const [machines] = useState(() => new Machines(hostFor(null)));
  const [others] = useState(() => new Map<string, Deck>());
  const [current, setCurrent] = useState<string | null>(null);
  const link = useSyncExternalStore(local.watch, local.read).link.at;

  useEffect(() => { void local.connect(); }, [local]);
  useEffect(() => { if (link === "open") void machines.load(); }, [link, machines]);

  const choose = (machine: string | null) => {
    if (machine && !others.has(machine)) {
      const deck = new Deck(hostFor(machine));
      others.set(machine, deck);
      void deck.connect();
    }
    setCurrent(machine);
  };
  const deck = current ? others.get(current)! : local;
  return <App key={current ?? ""} deck={deck} looking={{ machines, current, choose }} />;
}

