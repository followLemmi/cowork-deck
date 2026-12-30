/** The window: this machine's deck, and another machine's when one is chosen. */
import { useCallback, useEffect, useMemo, useRef, useState, useSyncExternalStore } from "react";
import { App, type Place } from "./App";
import { Deck } from "./deck";
import { deskEar, Dictation, DictationIn } from "./dictation";
import { everywhere } from "./everywhere";
import type { Host } from "./host";
import { Machines, wayTo } from "./Machines";
import { sessionsOf, wanting } from "./model";
import { attend } from "./presence";
import { NoticesIn, tellOf, type Level } from "./notices";

/** How often one that was not reached is tried again. */
const AGAIN = 60_000;

/** Every machine that is paired is connected to, and keeps its connection while another is
 *  looked at: the lists show them all, and what wants a person there is told of here. */
export function Root({ hostFor }: { hostFor: (machine: string | null) => Host }) {
  const [here] = useState(() => hostFor(null));
  const [local] = useState(() => new Deck(here));
  const [dictation] = useState(() => new Dictation(here.phone ? (there) => here.phone!.ear(there!) : () => deskEar(here)));
  const [machines] = useState(() => new Machines(here));
  const [decks, setDecks] = useState<ReadonlyMap<string | null, Deck>>(() => new Map([[null, local]]));
  const [current, setCurrent] = useState<string | null>(null);
  const [wanted, want] = useState<{ place: Place; machine: string | null } | null>(null);
  const [level, setLevel] = useState<Level | null>(null);
  const link = useSyncExternalStore(local.watch, local.read).link.at;

  const { phone } = here;
  /** Whose notifications are chosen here: a phone has none of its own, and its first machine
   *  may be off. */
  const teller = phone ? decks.get(current)! : local;
  const tells = useSyncExternalStore(teller.watch, teller.read).link.at === "open";

  useEffect(() => { void local.connect(); }, [local]);
  // What a phone is paired with it knows itself.
  useEffect(() => {
    if (!phone) return;
    void machines.load();
    return phone.watch(() => void machines.load());
  }, [phone, machines]);
  useEffect(() => {
    if (link === "open" && !phone) void machines.load();
  }, [link, machines, phone]);
  useEffect(() => {
    if (tells) teller.host.call<{ level: Level }>("read_notices").then((n) => setLevel(n.level), () => setLevel(null));
  }, [tells, teller]);

  const chosen = useRef(false);
  const choose = useCallback((machine: string | null) => {
    chosen.current = true;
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
  // Under a new name it is met again when the connection is next made.
  useEffect(() => {
    if (phone) return;
    const stops = [...decks].flatMap(([machine, deck]) => {
      if (!machine) return [];
      let open = false;
      const look = () => {
        const now = deck.read().link.at === "open";
        if (now && !open) void machines.meet(machine, deck.host);
        open = now;
      };
      look();
      return [deck.watch(look)];
    });
    return () => { for (const stop of stops) stop(); };
  }, [phone, decks, machines]);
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

  useEffect(() => attend(decks.values()), [decks]);
  // A phone goes to sleep, and is in another network when it wakes.
  useEffect(() => {
    if (!phone) return;
    const again = () => {
      if (document.visibilityState === "visible") for (const deck of decks.values()) if (deck.read().link.at === "failed") void deck.connect();
    };
    document.addEventListener("visibilitychange", again);
    window.addEventListener("online", again);
    return () => {
      document.removeEventListener("visibilitychange", again);
      window.removeEventListener("online", again);
    };
  }, [phone, decks]);
  useEffect(() => phone?.wanted((machine, session) => visit(machine === phone.machines()[0]?.id ? null : machine, { at: "session", id: session })), [phone, visit]);
  // It begins with one that is on, when the first is not.
  useEffect(() => {
    if (!phone) return;
    const instead = () => {
      const other = [...decks].find(([, d]) => d.read().known);
      if (!chosen.current && !local.read().known && other) choose(other[0]);
    };
    const timer = setTimeout(instead, 2500);
    const stops = [...decks.values()].map((d) => d.watch(() => { if (local.read().link.at === "failed") instead(); }));
    return () => { clearTimeout(timer); for (const stop of stops) stop(); };
  }, [phone, decks, local, choose]);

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
      teller.host.call<{ level: Level }>("save_notices", { level: to }).catch(() => setLevel(level));
      // It is each machine that tells a phone.
      if (phone) for (const deck of decks.values()) if (deck !== teller) deck.host.call("save_notices", { level: to }).catch(() => {});
    },
  }, [level, phone, decks, teller]);
  return (
    <NoticesIn.Provider value={notices}>
      <DictationIn value={dictation}>
      <App key={current ?? ""} deck={decks.get(current)!} looking={{ machines, current, choose, visit, all }} wanted={wanted?.machine === current ? wanted : null} seen={seen} />
      </DictationIn>
    </NoticesIn.Provider>
  );
}
