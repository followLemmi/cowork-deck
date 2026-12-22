/** The window: this machine's deck, and another machine's when one is chosen. */
import { useCallback, useEffect, useMemo, useRef, useState, useSyncExternalStore } from "react";
import { App } from "./App";
import { Deck } from "./deck";
import type { Host } from "./host";
import { Machines } from "./Machines";
import { NoticesIn, tellOf, type Level } from "./notices";

/** Each machine's deck keeps
 *  its connection while another is looked at, so going back finds it as it was, and
 *  what wants a person there is told of here. */
export function Root({ hostFor }: { hostFor: (machine: string | null) => Host }) {
  const [here] = useState(() => hostFor(null));
  const [local] = useState(() => new Deck(here));
  const [machines] = useState(() => new Machines(here));
  const [decks, setDecks] = useState<ReadonlyMap<string | null, Deck>>(() => new Map([[null, local]]));
  const [current, setCurrent] = useState<string | null>(null);
  const [wanted, want] = useState<{ session: string; machine: string | null } | null>(null);
  const [level, setLevel] = useState<Level | null>(null);
  const link = useSyncExternalStore(local.watch, local.read).link.at;

  useEffect(() => { void local.connect(); }, [local]);
  useEffect(() => {
    if (link !== "open") return;
    void machines.load();
    here.call<{ level: Level }>("read_notices").then((n) => setLevel(n.level), () => setLevel(null));
  }, [link, machines, here]);

  const choose = (machine: string | null) => {
    if (machine && !decks.has(machine)) {
      const deck = new Deck(hostFor(machine));
      setDecks(new Map(decks).set(machine, deck));
      void deck.connect();
    }
    want(null);
    setCurrent(machine);
  };

  // What the timers below read when they run out.
  const now = useRef<{ level: Level; current: string | null; session: string | null }>({ level: "all", current: null, session: null });
  now.current.level = level ?? "all";
  now.current.current = current;
  const seen = useCallback((session: string | null) => { now.current.session = session; }, []);
  useEffect(() => {
    const stops = [...decks].map(([machine, deck]) => tellOf(deck, {
      level: () => now.current.level,
      inSight: (id) => document.hasFocus() && now.current.current === machine && now.current.session === id,
      say: (s, what) => {
        const where = machine && machines.read().hosts.find((h) => h.id === machine)?.name;
        const about = [s.workspace?.name, where].filter(Boolean).join(" on ");
        void here.notify(s.title, about ? `${what} · ${about}` : what).then((clicked) => {
          if (!clicked) return;
          setCurrent(machine);
          want({ session: s.id, machine });
        });
      },
    }));
    return () => { for (const stop of stops) stop(); };
  }, [decks, here, machines]);

  const notices = useMemo(() => level && {
    level,
    choose: (to: Level) => {
      setLevel(to);
      here.call<{ level: Level }>("save_notices", { level: to }).catch(() => setLevel(level));
    },
  }, [level, here]);
  return (
    <NoticesIn.Provider value={notices}>
      <App key={current ?? ""} deck={decks.get(current)!} looking={{ machines, current, choose }} wanted={wanted?.machine === current ? wanted : null} seen={seen} />
    </NoticesIn.Provider>
  );
}
