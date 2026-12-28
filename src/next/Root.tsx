/** The window: this machine's deck, and another machine's when one is chosen. */
import { useCallback, useEffect, useMemo, useRef, useState, useSyncExternalStore } from "react";
import { App, type Place } from "./App";
import { Deck } from "./deck";
import { everywhere } from "./everywhere";
import type { Host } from "./host";
import { Machines, wayTo } from "./Machines";
import { sessionsOf, wanting } from "./model";
import { NoticesIn, tellOf, type Level } from "./notices";

/** How often one that was not reached is tried again. */
const AGAIN = 60_000;

/** Every machine that is paired is connected to, and keeps its connection while another is
 *  looked at: the lists show them all, and what wants a person there is told of here. */
export function Root({ hostFor }: { hostFor: (machine: string | null) => Host }) {
  const [here] = useState(() => hostFor(null));
  const [local] = useState(() => new Deck(here));
  const [machines] = useState(() => new Machines(here));
  const [decks, setDecks] = useState<ReadonlyMap<string | null, Deck>>(() => new Map([[null, local]]));
  const [current, setCurrent] = useState<string | null>(null);
  const [wanted, want] = useState<{ place: Place; machine: string | null } | null>(null);
  const [level, setLevel] = useState<Level | null>(null);
  const link = useSyncExternalStore(local.watch, local.read).link.at;

  useEffect(() => { void local.connect(); }, [local]);
  useEffect(() => {
    if (link !== "open") return;
    void machines.load();
    here.call<{ level: Level }>("read_notices").then((n) => setLevel(n.level), () => setLevel(null));
  }, [link, machines, here]);

  const choose = useCallback((machine: string | null) => {
    setDecks((decks) => (machine && !decks.has(machine) ? new Map(decks).set(machine, new Deck(hostFor(machine))) : decks));
    want(null);
    setCurrent(machine);
  }, [hostFor]);
  const visit = useCallback((machine: string | null, place: Place) => {
    choose(machine);
    want({ place, machine });
  }, [choose]);
  const { hosts } = useSyncExternalStore(machines.watch, machines.read);
  useEffect(() => {
    setDecks((decks) => {
      const more = hosts.filter((h) => !decks.has(h.id));
      return more.length ? new Map([...decks, ...more.map((h) => [h.id, new Deck(hostFor(h.id))] as const)]) : decks;
    });
  }, [hosts, hostFor]);
  const all = useMemo(() => everywhere(decks, machines), [decks, machines]);
  const met = useRef(new Set<Deck>([local]));
  useEffect(() => {
    for (const deck of decks.values()) {
      if (met.current.has(deck)) continue;
      met.current.add(deck);
      void deck.connect();
    }
  }, [decks]);
  // One that was off may be on by now. The one on the screen has a button for it.
  useEffect(() => {
    const timer = setInterval(() => {
      for (const [machine, deck] of decks) {
        const { link } = deck.read();
        if (machine && machine !== now.current.current && link.at === "failed" && link.why.kind === "unreachable") void deck.connect();
      }
    }, AGAIN);
    return () => clearInterval(timer);
  }, [decks]);

  // What the timers below read when they run out.
  const now = useRef<{ level: Level; current: string | null; session: string | null }>({ level: "all", current: null, session: null });
  now.current.level = level ?? "all";
  now.current.current = current;
  const seen = useCallback((session: string | null) => { now.current.session = session; }, []);
  useEffect(() => {
    const stops = [...decks].map(([machine, deck]) => tellOf(deck, {
      level: () => now.current.level,
      // Where a window looks at that machine too, it hears of it there.
      elsewhere: (id) => decks.has(id),
      inSight: (id) => document.hasFocus() && now.current.current === machine && now.current.session === id,
      say: (s, what) => {
        const where = s.on?.name ?? (machine && machines.read().hosts.find((h) => h.id === machine)?.name);
        const about = [s.workspace?.name, where].filter(Boolean).join(" on ");
        void here.notify(s.title, about ? `${what} · ${about}` : what).then((clicked) => {
          if (!clicked) return;
          // One on another machine is shown there, or else beside what started it.
          const to = s.on && wayTo(machines.read(), s.on.id);
          if (!s.on) visit(machine, { at: "session", id: s.id });
          else if (to !== undefined) visit(to, { at: "session", id: s.id });
          else if (s.parent) visit(machine, { at: "session", id: s.parent });
        });
      },
    }));
    return () => { for (const stop of stops) stop(); };
  }, [decks, here, machines, visit]);

  // How many need the person, on whichever machines are connected.
  const said = useRef(-1);
  useEffect(() => {
    const count = () => {
      const now = [...decks.values()].reduce((n, d) => { const { known } = d.read(); return n + (known ? wanting(sessionsOf(known)).length : 0); }, 0);
      if (now !== said.current) here.badge((said.current = now));
    };
    count();
    const stops = [...decks.values()].map((d) => d.watch(count));
    return () => { for (const stop of stops) stop(); };
  }, [decks, here]);

  const notices = useMemo(() => level && {
    level,
    choose: (to: Level) => {
      setLevel(to);
      here.call<{ level: Level }>("save_notices", { level: to }).catch(() => setLevel(level));
    },
  }, [level, here]);
  return (
    <NoticesIn.Provider value={notices}>
      <App key={current ?? ""} deck={decks.get(current)!} looking={{ machines, current, choose, visit, all }} wanted={wanted?.machine === current ? wanted : null} seen={seen} />
    </NoticesIn.Provider>
  );
}
