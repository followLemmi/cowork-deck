/** The window on a phone (#721): two lists and what else there is, in a bar at the
 *  bottom, and everything that is opened over them, with the way back at the left edge.
 *
 *  What is opened are the same pages as on a desk. A session is swiped to the next one
 *  in the order the lists had when it was opened, so that nothing moves under a finger. */
import { atWork } from "./ChatPage";
import { createContext, useContext, useEffect, useLayoutEffect, useRef, useState, useSyncExternalStore, type PointerEvent, type ReactNode } from "react";
import type { Place } from "./App";
import { askedOf, Asks, From, QuestionCard, ReportsOf, endedOf, type Placed } from "./Pool";
import type { Deck } from "./deck";
import type { OnMachine } from "./everywhere";
import { ago, apart, newestRuns, STATUS_WORD, type Session, type Status } from "./model";
import { Button, Icon, Mark } from "./parts";
import { UsagePart } from "./Usage";

/** Fingers and little room. A window on a desk made narrow stays what it is. */
const NARROW = "(max-width: 760px) and (pointer: coarse)";
export const useNarrow = (): boolean => useSyncExternalStore(
  (tell) => {
    const query = window.matchMedia?.(NARROW);
    query?.addEventListener("change", tell);
    return () => query?.removeEventListener("change", tell);
  },
  () => window.matchMedia?.(NARROW).matches ?? false,
);

export const OnPhone = createContext(false);

/** What can be done with a session: at the head of its page, and behind one button where
 *  there is no room. What asks again before it does something is in `stays`. */
export function Acts({ children, stays, rename }: { children: ReactNode; stays?: ReactNode; rename?: boolean }) {
  const phone = useContext(OnPhone);
  const [open, setOpen] = useState(false);
  const el = useRef<HTMLSpanElement>(null);
  useEffect(() => {
    if (!open) return;
    const away = (e: Event) => { if (!el.current?.contains(e.target as Node)) setOpen(false); };
    document.addEventListener("pointerdown", away);
    return () => document.removeEventListener("pointerdown", away);
  }, [open]);
  if (!phone) return <>{children}{stays}</>;
  return (
    <span className="acts" ref={el}>
      <Button className="square" aria-label="More" aria-expanded={open} onClick={() => setOpen(!open)}><Icon name="more" /></Button>
      {open && (
        <span className="acts-of">
          <span onClick={() => setOpen(false)}>
            {rename && <Button onClick={() => window.dispatchEvent(new KeyboardEvent("keydown", { code: "F2" }))}>Rename</Button>}
            {children}
          </span>
          {stays}
        </span>
      )}
    </span>
  );
}

/** A session, and the machine it is on. */
interface One { s: Session; on: OnMachine }

const ORDER: Status[] = ["needsYou", "failed", "working", "finished", "inReview", "idle", "planned", "ended", "done"];
const keyOf = ({ s, on }: One) => `${on.machine ?? ""} ${s.id}`;

function rowsOf(machines: OnMachine[]): One[] {
  // A review counts as its task's work, unless it asks something itself.
  return machines.flatMap((on) => newestRuns(apart(on.sessions)).filter((s) => !s.review || s.status === "needsYou").map((s) => ({ s, on })))
    .sort((a, b) => ORDER.indexOf(a.s.status) - ORDER.indexOf(b.s.status) || b.s.startedMs - a.s.startedMs);
}

/** `bare`: under the name of its project. */
function Where({ one: { s, on }, many, now, bare }: { one: One; many: boolean; now: number; bare?: boolean }) {
  return (
    <span className="where cut">
      {!bare && s.workspace && <i style={{ background: s.workspace.color }} />}
      {[bare ? STATUS_WORD[s.status] : s.workspace?.name, many ? on.name : null, ago(s.startedMs, now)].filter(Boolean).join(" · ")}
    </span>
  );
}

function Line({ one, many, now, open, bare }: { one: One; many: boolean; now: number; open: () => void; bare?: boolean }) {
  return (
    <li><button type="button" className="p-line" onClick={open}>
      <Mark status={one.s.status} />
      <span className="p-two"><b className="cut">{one.s.title}</b><Where one={one} many={many} now={now} bare={bare} /></span>
      <Icon name="chevron" />
    </button></li>
  );
}

/** A session as the cards of its pool want it. */
const placedOf = (rows: One[], many: boolean, open: (one: One) => void): Placed[] =>
  rows.map((one) => ({ session: one.s, deck: one.on.deck, on: many ? one.on.name : null, go: () => open(one) }));

/** Those that stand still for the person: what one asks itself, and not what is in its pool. */
const standing = ({ s }: One) => s.status === "needsYou" && (!s.pool || !!s.asks);

/** What waits for the person, one at a time. The others are behind it. */
function Pile({ rows, many, now, open }: { rows: One[]; many: boolean; now: number; open: (one: One) => void }) {
  const [later, put] = useState<string[]>([]);
  const cards: { key: string; card: ReactNode }[] = [
    ...rows.filter(standing).map((one) => ({ key: keyOf(one), card: <>
      <button type="button" className="wants-head" onClick={() => open(one)}><b>{one.s.title}</b><Where one={one} many={many} now={now} /></button>
      {one.s.kind === "chat" && <Asks deck={one.on.deck} session={one.s} />}
    </> })),
    ...askedOf(placedOf(rows, many, open)).map(({ p, q }) => ({ key: `${p.on} ${p.session.id} ${q.n}`, card: <QuestionCard deck={p.deck} pool={p.session.pool!} q={q} of={<From session={p.session} on={p.on} go={p.go} />} /> })),
  ];
  const [top, ...rest] = cards.sort((a, b) => later.indexOf(a.key) - later.indexOf(b.key));
  if (!top) return null;
  return (
    <section className="pile" aria-label={STATUS_WORD.needsYou} data-more={Math.min(2, rest.length)}>
      <div className="wants" key={top.key}>
        {top.card}
        {rest.length > 0 && <button type="button" className="later" onClick={() => put([...later.filter((k) => k !== top.key), top.key])}>Later<span className="dim"> · {rest.length} more</span></button>}
      </div>
    </section>
  );
}

const PARTS: [name: string, of: Status[]][] = [["Failed", ["failed"]], ["Working", ["working"]], ["Finished", ["finished", "inReview"]]];

interface HomeProps { rows: One[]; machines: OnMachine[]; now: number; open: (one: One) => void; go: (to: Place) => void }

function Now({ rows, machines, now, open }: HomeProps) {
  const many = machines.length > 1;
  const placed = placedOf(rows, many, open);
  const waiting = rows.some(standing) || askedOf(placed).length > 0;
  return <>
    <h1>Now</h1>
    <Pile rows={rows} many={many} now={now} open={open} />
    {endedOf(placed).length > 0 && <section aria-label="To look at"><h2>To look at</h2><div className="cards"><ReportsOf all={placed} /></div></section>}
    {!waiting && <p className="calm">{rows.length ? "Nothing waits for you." : "Nothing is running. Begin with the plus below."}</p>}
    {PARTS.map(([name, of]) => {
      // One that has only a question in its pool goes on with the rest of it.
      const some = rows.filter((r) => of.includes(r.s.status) || (name === "Working" && r.s.status === "needsYou" && !standing(r)));
      return some.length > 0 && (
        <section key={name} aria-label={name}><h2>{name}</h2><ul className="p-list">{some.map((r) => <Line key={keyOf(r)} one={r} many={many} now={now} open={() => open(r)} />)}</ul></section>
      );
    })}
  </>;
}

function Sessions({ rows, machines, now, open, go, begin, find }: HomeProps & { begin: (on: OnMachine, workspace: string) => void; find: () => void }) {
  const [only, choose] = useState<Deck | null>(null);
  const many = machines.length > 1;
  const shown = machines.filter((m) => only === null || m.deck === only);
  const [past, showPast] = useState(false);
  return <>
    <h1>Sessions</h1>
    <button type="button" className="p-find" onClick={find}><Icon name="search" />Find anything</button>
    {many && (
      <div className="p-chips" role="group" aria-label="Machines">
        <button type="button" aria-pressed={!only} onClick={() => choose(null)}>All machines</button>
        {machines.map((m) => <button key={m.machine ?? ""} type="button" aria-pressed={only === m.deck} onClick={() => choose(m.deck)}>{m.name}</button>)}
      </div>
    )}
    {shown.map((on) => {
      const { link } = on.state;
      const why = link.at === "failed" ? `${on.name} is off or out of reach.` : !on.state.known ? `Connecting to ${on.name}.` : null;
      const its = rows.filter((r) => r.on === on && r.s.status !== "done");
      const places = [...on.workspaces.filter((w) => w.path).map((w) => ({ id: w.id as string | null, name: w.name })), { id: null, name: "Without a project" }];
      return (
        <div key={on.machine ?? ""}>
          {why && <p className="calm" role="status">{why}</p>}
          {places.map(({ id, name }) => {
            const some = its.filter((r) => (r.s.workspace?.id ?? null) === id);
            if (!some.length && (id === null || !on.state.known?.chats)) return null;
            return (
              <section key={id ?? ""} aria-label={name}>
                <h2><span className="cut">{many ? `${name} · ${on.name}` : name}</span>
                  {id && on.state.known?.chats && <Button className="square" aria-label={`New session in ${name}`} onClick={() => begin(on, id)}><Icon name="plus" /></Button>}
                </h2>
                {some.length > 0 && <ul className="p-list">{some.map((r) => <Line key={keyOf(r)} one={r} many={false} now={now} bare open={() => open(r)} />)}</ul>}
              </section>
            );
          })}
        </div>
      );
    })}
    {(() => {
      const done = rows.filter((r) => shown.includes(r.on) && r.s.status === "done");
      const copies = shown.flatMap((on) => on.talks.map((s) => ({ s, on })));
      return <>
        {copies.length > 0 && <section aria-label="On other computers"><h2>On other computers</h2><ul className="p-list">{copies.map((r) => <Line key={keyOf(r)} one={r} many={false} now={now} open={() => open(r)} />)}</ul></section>}
        {done.length > 0 && (past
          ? <section aria-label="Done"><h2>Done</h2><ul className="p-list">{done.map((r) => <Line key={keyOf(r)} one={r} many={many} now={now} open={() => open(r)} />)}</ul></section>
          : <button type="button" className="later" onClick={() => showPast(true)}>Show {done.length} done</button>)}
      </>;
    })()}
    {!machines.some((m) => m.workspaces.length) && <Button look="filled" onClick={() => go({ at: "add" })}>Add a project</Button>}
  </>;
}

/** A place among the others: its name and its sign. */
export interface Way { name: string; sign: ReactNode; go: () => void }

function More({ ways, deck, now }: { ways: [title: string, of: Way[]][]; deck: Deck; now: number }) {
  return <>
    <h1>More</h1>
    {ways.filter(([, of]) => of.length).map(([title, of]) => (
      <section key={title} aria-label={title}>
        {title && <h2>{title}</h2>}
        <ul className="p-list">{of.map((w, i) => <li key={i}><button type="button" className="p-line" onClick={w.go}>{w.sign}<span className="cut">{w.name}</span><Icon name="chevron" /></button></li>)}</ul>
      </section>
    ))}
    <UsagePart deck={deck} now={now} />
  </>;
}

const TABS = [["now", "Now", "overview"], ["sessions", "Sessions", "bubble"], ["more", "More", "more"]] as const;
type TabName = (typeof TABS)[number][0];

/** Kept while the window is drawn anew. */
const kept = {
  tab: "now" as TabName,
  order: [] as string[],
  /** Where the next one comes in from after a swipe. */
  from: 0,
};
/** For tests, which open one phone after another. */
export const forget = () => Object.assign(kept, { tab: "now", order: [], from: 0 });

/** How much of the screen iOS leaves out of what it says there is, for a page that was put
 *  on the home screen: the height of the status bar, though the page is drawn there. */
function leftOut(): number {
  if (!(navigator as { standalone?: boolean }).standalone) return 0;
  const { innerWidth, innerHeight, screen } = window;
  // Its screen is measured upright however it is held.
  const out = (innerWidth > innerHeight ? screen.width : screen.height) - innerHeight;
  return out > 0 && out < 100 ? out : 0;
}

/** iOS lays the keyboard over the page, and moves the page up behind it. */
function useFit(): void {
  useLayoutEffect(() => {
    const view = window.visualViewport;
    if (!view) return;
    const { style, dataset } = document.documentElement;
    const fit = () => {
      const keys = window.innerHeight - view.height > 120;
      style.setProperty("--view", `${view.height + (keys ? 0 : leftOut())}px`);
      style.setProperty("--view-top", `${view.offsetTop}px`);
      dataset.keys = keys ? "up" : "down";
    };
    fit();
    view.addEventListener("resize", fit);
    view.addEventListener("scroll", fit);
    return () => {
      view.removeEventListener("resize", fit);
      view.removeEventListener("scroll", fit);
      style.removeProperty("--view");
      style.removeProperty("--view-top");
      delete dataset.keys;
    };
  }, []);
}

/** Light where glass is touched. */
function light(e: PointerEvent<HTMLElement>): void {
  const glass = (e.target as Element).closest<HTMLElement>(".glass");
  if (!glass) return;
  const { left, top } = glass.getBoundingClientRect();
  glass.style.setProperty("--touch-x", `${e.clientX - left}px`);
  glass.style.setProperty("--touch-y", `${e.clientY - top}px`);
}

/** What is dragged sideways for a reason of its own. */
const OWN = "pre, table, input, textarea, select, .shellbox, .p-chips, .chips, .cm-editor, .board, [data-own-keys]";
const SLIDE = "transform 300ms cubic-bezier(.2, .9, .25, 1)";
const still = () => window.matchMedia?.("(prefers-reduced-motion: reduce)").matches ?? false;

/** Where one was on the way here. */
interface Step { place: Place; on: string | null }

export function Phone({ machines, current, place, deck, now, ways, canChat, go, find, notice, children }: {
  /** Every one that is reached, this window's own among them. */
  machines: OnMachine[];
  current: string | null;
  place: Place;
  deck: Deck;
  now: number;
  ways: [title: string, of: Way[]][];
  canChat: boolean;
  go: (to: Place, on?: string | null) => void;
  find: () => void;
  notice: ReactNode;
  /** The page of `place`, drawn also while the lists are looked at. */
  children: ReactNode;
}) {
  useFit();
  const [tab, setTab] = useState(kept.tab);
  const [small, setSmall] = useState(false);
  const top = useRef(0);
  const over = useRef<HTMLDivElement>(null);
  const home = place.at === "overview";
  const rows = rowsOf(machines);
  const to = (machine: string | null, where: Place) => go(where, machine);
  const open = (one: One) => {
    kept.order = rows.map(keyOf);
    to(one.on.machine, { at: "session", id: one.s.id });
  };

  // The way back is the way one came, and at last to the lists.
  const trail = useRef<Step[]>([]);
  const step: Step = { place, on: current };
  const aside = useRef(false);
  const same = (a: Step | undefined, b: Step) => JSON.stringify(a) === JSON.stringify(b);
  useEffect(() => {
    const { current: way } = trail;
    if (home) {
      trail.current = [];
      atWork.clear();
    }
    else if (same(way[way.length - 2], step)) way.pop();
    else if (!same(way[way.length - 1], step)) {
      // To the session beside it is no step deeper, nor is one that was begun just now.
      if (place.at === "session" && (aside.current || way[way.length - 1]?.place.at === "new")) way.pop();
      way.push(step);
    }
    aside.current = false;
  }, [home, place, current]);
  const before = (): Step | null => {
    const { current: way } = trail;
    if (way.length > 1) return way[way.length - 2];
    // One that no list led to, as from a notice, goes back to the session that started it.
    if (place.at !== "session" || at >= 0) return null;
    const all = machines.find((m) => m.machine === current)?.sessions ?? [];
    const parent = all.find((s) => s.id === place.id)?.parent;
    return all.some((s) => s.id === parent) ? { place: { at: "session", id: parent! }, on: current } : null;
  };
  const inside = () => [...over.current!.querySelectorAll<HTMLElement>(".back")].find((b) => !b.closest(".kept[data-away]"));
  const back = () => {
    // What a page has opened over itself is closed before the page is.
    const nearer = inside();
    if (nearer) return nearer.click();
    const to = before();
    if (!to) return leave();
    if (trail.current.length < 2) trail.current = [to];
    if (to.place.at === "session") kept.from = -1;
    go(to.place, to.on);
  };
  const slide = (x: string, then: () => void) => {
    const { style } = over.current!;
    if (still()) return then();
    style.transition = SLIDE;
    style.transform = `translateX(${x})`;
    setTimeout(then, 240);
  };
  const leave = () => slide("100%", () => go({ at: "overview" }));

  const at = place.at === "session" ? kept.order.indexOf(`${current ?? ""} ${place.id}`) : -1;
  const beside = (by: 1 | -1): One | null => {
    for (let i = at + by; at >= 0 && i >= 0 && i < kept.order.length; i += by) {
      const one = rows.find((r) => keyOf(r) === kept.order[i]);
      if (one) return one;
    }
    return null;
  };
  // In from the side it was swiped from, or from the right as whatever is opened.
  useLayoutEffect(() => {
    const el = over.current!;
    el.style.transition = "none";
    el.style.transform = "";
    if (home || still() || !el.animate) return;
    const from = kept.from || 1;
    kept.from = 0;
    el.animate([{ transform: `translateX(${from * 100}%)` }, { transform: "none" }], { duration: 300, easing: "cubic-bezier(.2, .9, .25, 1)" });
  }, [home, current, place.at === "session" ? place.id : ""]);

  const [peek, setPeek] = useState<{ one: One; by: 1 | -1 } | null>(null);
  const drag = (e: PointerEvent<HTMLElement>) => {
    if (!e.isPrimary || e.pointerType === "mouse") return;
    const edge = e.clientX < 24;
    if (!edge && (at < 0 || (e.target as Element).closest(OWN))) return;
    const { clientX: x, clientY: y, timeStamp: began } = e;
    const { style, clientWidth } = over.current!;
    let by = 0, sure = false, next: One | null = null;
    const move = (m: globalThis.PointerEvent) => {
      by = m.clientX - x;
      if (!sure) {
        if (Math.hypot(by, m.clientY - y) < 10) return;
        if (Math.abs(by) < 1.6 * Math.abs(m.clientY - y)) return end();
        sure = true;
        style.transition = "none";
      }
      const side = by < 0 ? 1 : -1;
      next = edge ? null : beside(side);
      setPeek((was) => (!next ? null : was?.one.s.id === next.s.id ? was : { one: next, by: side }));
      style.transform = `translateX(${edge ? Math.max(0, by) : next ? by : by / 5}px)`;
    };
    const up = (u: globalThis.PointerEvent) => {
      end();
      if (!sure) return;
      const far = Math.abs(by) > clientWidth * 0.3 || (Math.abs(by) > 40 && Math.abs(by) / (u.timeStamp - began) > 0.5);
      if (far && edge && by > 0) return inside() || before() ? (style.transform = "", back()) : leave();
      if (far && next && !edge) {
        const one = next;
        return slide(by < 0 ? "-100%" : "100%", () => { setPeek(null); kept.from = by < 0 ? 1 : -1; aside.current = true; to(one.on.machine, { at: "session", id: one.s.id }); });
      }
      setPeek(null);
      style.transition = SLIDE;
      style.transform = "";
    };
    const cancel = () => { end(); setPeek(null); style.transition = SLIDE; style.transform = ""; };
    const end = () => {
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", up);
      window.removeEventListener("pointercancel", cancel);
    };
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", up);
    window.addEventListener("pointercancel", cancel);
  };

  const waiting = rows.filter(standing).length + askedOf(placedOf(rows, false, open)).length;
  const props = { rows, machines, now, open, go };
  return (
    <OnPhone.Provider value>
      <div className="phone" onPointerDownCapture={light}>
        <div className="p-home" aria-hidden={!home || undefined} inert={!home}>
          <div className="p-page" key={tab} onScroll={(e) => {
            const { scrollTop } = e.currentTarget;
            if (Math.abs(scrollTop - top.current) < 8) return;
            setSmall(scrollTop > top.current && scrollTop > 40);
            top.current = scrollTop;
          }}>
            {tab === "now" ? <Now {...props} />
              : tab === "sessions" ? <Sessions {...props} find={find} begin={(on, workspace) => to(on.machine, { at: "new", workspace })} />
              : <More ways={ways} deck={deck} now={now} />}
          </div>
          <nav className="p-bar" data-small={small || undefined} aria-label="Places">
            <div className="p-tabs glass">
              <i style={{ transform: `translateX(${TABS.findIndex(([id]) => id === tab) * 100}%)` }} />
              {TABS.map(([id, name, icon]) => (
                <button key={id} type="button" aria-current={id === tab ? "page" : undefined} onClick={() => { kept.tab = id; setTab(id); setSmall(false); top.current = 0; }}>
                  <Icon name={icon} /><span>{name}</span>{id === "now" && waiting > 0 && <em aria-label={`${waiting} need you`}>{waiting}</em>}
                </button>
              ))}
            </div>
            {canChat && <span className="p-round glass"><button type="button" aria-label="New session" onClick={() => go({ at: "new", workspace: null })}><Icon name="plus" /></button></span>}
          </nav>
        </div>
        {peek && <p className="p-peek" data-by={peek.by}><Mark status={peek.one.s.status} /><b>{peek.one.s.title}</b></p>}
        <div className="p-over" ref={over} data-away={home || undefined} onPointerDown={drag}>
          <i className="p-edge" aria-hidden="true" />
          <span className="p-round p-back glass"><button type="button" aria-label="Back" onClick={back}><Icon name="left" /></button></span>
          {children}
        </div>
        {notice}
      </div>
    </OnPhone.Provider>
  );
}
