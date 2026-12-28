/** PROTOTYPE (#721), wipe me. What the three layouts have in common: the sessions of
 *  two invented machines, a conversation, a new session, glass, and dragging. */
import { useEffect, useLayoutEffect, useMemo, useRef, useState, useSyncExternalStore, type PointerEvent, type ReactNode, type RefObject } from "react";
import { AskCard } from "../../../src/next/AskCard";
import { FilesOf, Within } from "../../../src/next/attach";
import { Composer } from "../../../src/next/Composer";
import { Deck } from "../../../src/next/deck";
import { SERVER } from "../../../src/next/fake-chats";
import { fakeHost } from "../../../src/next/fake-host";
import { Blocks, Doing } from "../../../src/next/Feed";
import { ago, sessionsOf, STATUS_WORD, type Session } from "../../../src/next/model";
import { Icon, Mark } from "../../../src/next/parts";
import { Others } from "../../../src/next/Started";

const ask = new URLSearchParams();
export const DECKS = [
  { name: "home-desktop", deck: new Deck(fakeHost(ask, null)) },
  { name: SERVER.name, deck: new Deck(fakeHost(ask, SERVER.id)) },
] as const;

export interface One { s: Session; deck: Deck; machine: string; key: string }

const ORDER: Session["status"][] = ["needsYou", "failed", "working", "finished", "inReview", "idle", "planned", "ended", "done"];

/** All conversations of both, what needs the person first. */
export function useAll(): One[] {
  const a = useSyncExternalStore(DECKS[0].deck.watch, DECKS[0].deck.read).known;
  const b = useSyncExternalStore(DECKS[1].deck.watch, DECKS[1].deck.read).known;
  return useMemo(() => [a, b].flatMap((known, i) => (known ? sessionsOf(known) : [])
    .filter((s) => s.kind === "chat" && !s.agent && !s.review)
    .map((s) => ({ s, deck: DECKS[i].deck, machine: DECKS[i].name, key: `${i}/${s.id}` })))
    .sort((x, y) => ORDER.indexOf(x.s.status) - ORDER.indexOf(y.s.status) || y.s.startedMs - x.s.startedMs), [a, b]);
}

export const useChat = ({ deck, s }: One) => { const chat = deck.chat(s.id); return { chat, ...useSyncExternalStore(chat.watch, chat.read) }; };

/** Light where it is touched. */
const lit = (e: PointerEvent<HTMLElement>) => {
  const r = e.currentTarget.getBoundingClientRect();
  e.currentTarget.style.setProperty("--px", `${e.clientX - r.left}px`);
  e.currentTarget.style.setProperty("--py", `${e.clientY - r.top}px`);
};

export function Glass({ className = "", children, ...rest }: { className?: string; children: ReactNode } & React.HTMLAttributes<HTMLDivElement>) {
  return <div className={`lg ${className}`} onPointerDownCapture={lit} onPointerMoveCapture={lit} {...rest}><i className="rim" aria-hidden="true" />{children}</div>;
}

export function Round({ icon, name, onClick, className = "" }: { icon: Parameters<typeof Icon>[0]["name"]; name: string; onClick?: () => void; className?: string }) {
  return <Glass className={`round-one ${className}`}><button type="button" aria-label={name} onClick={onClick}><Icon name={icon} /></button></Glass>;
}

export const Where = ({ one: { s, machine } }: { one: One }) => (
  <span className="where cut">{s.workspace && <i style={{ background: s.workspace.color }} />}{s.workspace?.name ?? "No project"} · {machine} · {ago(s.startedMs, Date.now())}</span>
);

export function Row({ one, open }: { one: One; open: () => void }) {
  return (
    <button type="button" className="p-row" onClick={open}>
      <Mark status={one.s.status} /><span className="cut-2"><b className="cut">{one.s.title}</b><Where one={one} /></span><Icon name="chevron" />
    </button>
  );
}

/** Its last words. */
export function useLast(one: One): string {
  const { items, problem } = useChat(one);
  const last = [...items].reverse().find((i) => i.kind === "text" || i.kind === "person");
  return problem ?? (last && "text" in last ? last.text.replace(/[*`#|]|```\w*/g, "").slice(0, 240) : "");
}

/** What it asks, answered in place. */
export function Question({ one }: { one: One }) {
  const { chat, head } = useChat(one);
  const first = head?.asks[0];
  if (!first) return null;
  return <FilesOf value={one.deck.host}><AskCard key={first.id} ask={first} cwd={one.s.cwd} answer={(r) => chat.answer(first.id, r)} /></FilesOf>;
}

/** The conversation. `foot` is what stands under the place to write. */
export function Talk({ one, foot, pad }: { one: One; foot?: ReactNode; pad?: ReactNode }) {
  const { chat, head, items } = useChat(one);
  const page = useRef<HTMLDivElement>(null);
  const atEnd = useRef(true);
  const [far, setFar] = useState(false);
  const toEnd = (smooth = false) => page.current?.scrollTo({ top: page.current.scrollHeight, behavior: smooth ? "smooth" : "instant" });
  useLayoutEffect(() => { if (atEnd.current) toEnd(); }, [items, head]);
  useEffect(() => {
    const again = () => { if (atEnd.current) toEnd(); };
    visualViewport?.addEventListener("resize", again);
    return () => visualViewport?.removeEventListener("resize", again);
  }, []);
  const working = head && (head.busy || head.state === "working") && !head.asks.length;
  const all = useAll();
  const others = useMemo(() => ({ sessions: all.filter((o) => o.deck === one.deck).map((o) => o.s), far: [], waiting: [], open: () => null }), [all, one.deck]);
  return (
    <FilesOf value={one.deck.host}><Others value={others}><div className="talk">
      <div className="talk-page" ref={page} onScroll={() => {
        const { scrollHeight, scrollTop, clientHeight } = page.current!;
        atEnd.current = scrollHeight - scrollTop - clientHeight < 60;
        setFar(!atEnd.current);
      }}>
        {pad}
        <div className="feed" role="log">
          <Within value={one.s.id}><Blocks items={items} cwd={one.s.cwd} /></Within>
          {head && <Doing head={head} />}
          {head?.asks.map((a) => <AskCard key={a.id} ask={a} cwd={one.s.cwd} answer={(r) => chat.answer(a.id, r)} />)}
        </div>
      </div>
      <div className="talk-foot">
        {far && <Round className="to-end" icon="down" name="To the latest" onClick={() => toEnd(true)} />}
        <Glass className="write-in"><Composer id={one.s.id} placeholder={working ? "Next message" : "Reply"} send={(t, f) => { atEnd.current = true; return chat.send(t, f); }} stop={working ? () => chat.stop() : undefined} /></Glass>
        {foot}
      </div>
    </div></Others></FilesOf>
  );
}

/** Begin something: what, where, and the first words. */
export function Begin({ opened }: { opened: (key: string) => void }) {
  const [kind, setKind] = useState<"chat" | "task">("chat");
  const [to, setTo] = useState<{ machine: number; id: string }>({ machine: 0, id: "relay" });
  const known = DECKS.map(({ deck }) => useSyncExternalStore(deck.watch, deck.read).known); // eslint-disable-line react-hooks/rules-of-hooks
  const { deck } = DECKS[to.machine];
  return (
    <FilesOf value={deck.host}><div className="begin">
      <h2>{kind === "chat" ? "What do you want to know?" : "What is to be done?"}</h2>
      <div className="seg" role="group" aria-label="Kind">
        {(["chat", "task"] as const).map((k) => <button key={k} type="button" aria-pressed={k === kind} onClick={() => setKind(k)}>{k === "chat" ? "Chat" : "Task"}</button>)}
      </div>
      <p className="dim">{kind === "chat" ? "Reads the project and changes nothing." : "Works in a copy of its own, on a branch."}</p>
      {known.map((k, i) => k && (
        <div key={i} className="places"><h3><Icon name="machine" />{DECKS[i].name}</h3><div className="chips-row">
          {k.workspaces.filter((w) => w.path).map((w) => <button key={w.id} type="button" className="p-chip" aria-pressed={to.machine === i && to.id === w.id} onClick={() => setTo({ machine: i, id: w.id })}><i style={{ background: w.color }} />{w.name}</button>)}
        </div></div>
      ))}
      <Glass className="write-in"><Composer id={`new-${kind}`} placeholder={kind === "chat" ? "Ask" : "Describe it"} send={async (text, files) => { const s = await deck.start(kind === "chat" ? { kind, workspaceId: to.id } : { kind, workspaceId: to.id }, text, files); opened(`${to.machine}/${s}`); }} /></Glass>
    </div></FilesOf>
  );
}

/** Follow a finger along one way, and say when it went far or fast enough. */
export function useDrag(el: RefObject<HTMLElement | null>, axis: "x" | "y", done: () => void, from?: (e: globalThis.PointerEvent) => boolean) {
  const then = useRef(done);
  then.current = done;
  return (e: PointerEvent) => {
    if (from && !from(e.nativeEvent)) return;
    const node = el.current;
    if (!node) return;
    const at = axis === "x" ? e.clientX : e.clientY, began = e.timeStamp;
    let by = 0;
    const move = (m: globalThis.PointerEvent) => {
      by = Math.max(0, (axis === "x" ? m.clientX : m.clientY) - at);
      node.style.transition = "none";
      node.style.transform = axis === "x" ? `translateX(${by}px)` : `translateY(${by}px)`;
    };
    const up = (u: globalThis.PointerEvent) => {
      removeEventListener("pointermove", move); removeEventListener("pointerup", up); removeEventListener("pointercancel", up);
      const size = axis === "x" ? node.clientWidth : node.clientHeight;
      const go = by > size * 0.33 || (by > 40 && by / (u.timeStamp - began) > 0.5);
      node.style.transition = "transform 320ms var(--spring)";
      node.style.transform = go ? (axis === "x" ? "translateX(105%)" : "translateY(105%)") : "";
      if (go) setTimeout(() => then.current(), 230);
    };
    addEventListener("pointermove", move); addEventListener("pointerup", up); addEventListener("pointercancel", up);
  };
}

/** A page that comes up from below and is pulled down again. */
export function Sheet({ close, title, children, tall = true }: { close: () => void; title: ReactNode; children: ReactNode; tall?: boolean }) {
  const el = useRef<HTMLDivElement>(null);
  const drag = useDrag(el, "y", close);
  return (
    <div className="sheet-over">
      <button type="button" className="sheet-back" aria-label="Close" onClick={close} />
      <div className={`p-sheet ${tall ? "tall" : ""}`} ref={el} role="dialog">
        <header onPointerDown={drag}><i className="grab" />{title}</header>
        {children}
      </div>
    </div>
  );
}

export const Title = ({ one }: { one: One }) => <span className="p-title"><b className="cut">{one.s.title}</b><Where one={one} /></span>;
export const word = (one: One) => STATUS_WORD[one.s.status];
export { Mark, Icon };
