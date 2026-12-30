/** The agents of a session at work, drawn: the session, the tasks it gave out, and what
 *  passes between them. Wide it goes from left to right, and narrow from top to bottom. */
import { useEffect, useLayoutEffect, useRef, useState, type CSSProperties } from "react";
import { atWork, modelName, span, stepOf, type Letter, type Node } from "./agents-model";
import type { Status } from "./model";
import { holds, isAtWork, standOf, taskStatus, type Pool, type PoolTask } from "./pool-model";
import { Mark } from "./parts";

/** How long a word is in the air, and then in sight where it arrived. */
export const FLIES = 1400;
export const STAYS = 7000;

const HIGH = 76;
const GAP = 12;
const WIDE = 640;

/** A word on its way from the session to a task, or back. */
interface Flight { id: string; /** The task's number. */ n: number; back: boolean; text: string }

interface Block {
  id: string;
  /** The task's number, which others are said to come after. */
  n?: number;
  depth: number;
  above: string | null;
  title: string;
  status: Status;
  /** What it is at. */
  step: string;
  /** What else there is to know, in a few words. */
  about: string;
  asks: boolean;
  open?: () => void;
}

/** What has passed since the last look: what they wrote to each other, a task that was
 *  given out, and one whose agent has stopped. */
export function passed(was: { pool: Pool; letters: Set<string> }, pool: Pool, letters: Letter[]): Flight[] {
  const of = (session: string) => pool.tasks.find((t) => t.session === session);
  const before = new Map(was.pool.tasks.map((t) => [t.n, t]));
  return [
    ...letters.filter((l) => !was.letters.has(l.id)).flatMap((l): Flight[] => {
      const t = of(l.from === pool.session ? l.to : l.from);
      return t ? [{ id: l.id, n: t.n, back: l.from !== pool.session, text: l.text }] : [];
    }),
    ...pool.tasks.flatMap((t): Flight[] => {
      const b = before.get(t.n);
      if (t.session && !b?.session) return [{ id: `start ${t.n} ${t.session}`, n: t.n, back: false, text: t.brief }];
      if (b && isAtWork(b) && t.session && !isAtWork(t)) return [{ id: `stop ${t.n} ${Date.now()}`, n: t.n, back: true, text: `Task ${t.n} is ready to be looked at` }];
      return [];
    }),
  ];
}

function useFlights(pool: Pool, letters: Letter[] | null): Flight[] {
  const [flights, set] = useState<Flight[]>([]);
  const was = useRef<{ pool: Pool; letters: Set<string> } | null>(null);
  const timers = useRef(new Set<ReturnType<typeof setTimeout>>());
  useEffect(() => {
    // What was there first is not news.
    if (!letters) return;
    const fresh = was.current ? passed(was.current, pool, letters) : [];
    was.current = { pool, letters: new Set(letters.map((l) => l.id)) };
    if (!fresh.length) return;
    set((all) => [...all, ...fresh]);
    const timer = setTimeout(() => {
      timers.current.delete(timer);
      set((all) => all.filter((f) => !fresh.includes(f)));
    }, STAYS);
    timers.current.add(timer);
  }, [pool, letters]);
  useEffect(() => () => { for (const t of timers.current) clearTimeout(t); }, []);
  return flights;
}

function useWidth() {
  const el = useRef<HTMLDivElement>(null);
  const [width, set] = useState(320);
  useLayoutEffect(() => {
    const measure = () => { if (el.current?.clientWidth) set(el.current.clientWidth); };
    measure();
    if (typeof ResizeObserver === "undefined") return;
    const seen = new ResizeObserver(measure);
    seen.observe(el.current!);
    return () => seen.disconnect();
  }, []);
  return [el, width] as const;
}

/** The session, its tasks that are not over, and the helpers of each. */
export function blocksOf(pool: Pool, title: string, status: Status, root: Node | null, open: (session: string) => (() => void) | null): Block[] {
  const nodes = new Map<string, Node>();
  const walk = (n: Node) => { nodes.set(n.agent.session, nodes.get(n.agent.session) ?? n); n.under.forEach(walk); };
  if (root) walk(root);
  const subs = (n: Node | null | undefined, above: string, depth: number): Block[] => (n?.under ?? []).filter((u) => u.sub && atWork(u)).map((u) => ({
    id: `sub ${u.id}`, depth, above, title: u.title, status: u.status, step: u.sub!.now ?? "Working", about: u.sub!.agentType, asks: false,
  }));
  const about = (n: Node | null | undefined, t?: PoolTask) => [
    t?.branch, n?.agent.model && modelName(n.agent.model), n && n.agent.workedMs >= 1000 && span(n.agent.workedMs),
  ].filter(Boolean).join(" · ");
  const busy = root && atWork(root);
  return [
    { id: pool.session, depth: 0, above: null, title, status: busy ? root.status : status === "needsYou" ? "needsYou" : "idle", step: (busy && stepOf(root)) || (pool.tasks.some(isAtWork) ? "Waits for its agents" : "Waits for you"), about: about(root), asks: false },
    ...subs(root, pool.session, 1),
    ...pool.tasks.filter((t) => t.stage !== "dropped" && !(t.stage === "done" && t.accepted)).flatMap((t): Block[] => {
      const node = t.session ? nodes.get(t.session) : null;
      const status = taskStatus(t);
      const id = `task ${t.n}`;
      return [
        { id, n: t.n, depth: 1, above: pool.session, title: t.title, status, step: (isAtWork(t) && node && stepOf(node)) || (isAtWork(t) ? "Working" : standOf(t, pool)), about: about(node, t),
          asks: pool.questions.some((q) => q.task === t.n && holds(q)), open: (t.session && open(t.session)) || undefined },
        ...subs(node, id, 2),
      ];
    }),
  ];
}

interface Laid { x: number; y: number; w: number }

/** Where each is. Narrow, one is under the other and a step to the right. Wide, each depth
 *  is a column, what gave work out is in the middle of those it gave it to, and all of it
 *  is in the middle of the page. */
export function lay(blocks: Block[], width: number): { at: Map<string, Laid>; height: number; wide: boolean } {
  const wide = width >= WIDE;
  const at = new Map<string, Laid>();
  if (!wide) {
    blocks.forEach((b, i) => at.set(b.id, { x: b.depth * 22, y: i * (HIGH + GAP), w: width - b.depth * 22 }));
    return { at, height: blocks.length * (HIGH + GAP) - GAP, wide };
  }
  const deep = Math.max(1, ...blocks.map((b) => b.depth)) + 1;
  const between = 56;
  const w = Math.min(280, (width - between * (deep - 1)) / deep);
  const left = (width - deep * w - between * (deep - 1)) / 2;
  let next = 0;
  const place = (b: Block): number => {
    const under = blocks.filter((c) => c.above === b.id).map(place);
    const y = under.length ? (under[0] + under[under.length - 1]) / 2 : next;
    if (!under.length) next += HIGH + GAP;
    at.set(b.id, { x: left + b.depth * (w + between), y, w });
    return y;
  };
  blocks.filter((b) => !b.above).forEach(place);
  return { at, height: Math.max(next - GAP, HIGH), wide };
}

/** The line from one to another. */
function wire(a: Laid, b: Laid, wide: boolean): string {
  const to = b.y + HIGH / 2;
  if (wide) {
    const [from, y, half] = [a.x + a.w, a.y + HIGH / 2, (b.x - a.x - a.w) / 2];
    return `M${from} ${y}C${from + half} ${y} ${from + half} ${to} ${b.x} ${to}`;
  }
  const x = a.x + 11;
  return `M${x} ${a.y + HIGH}V${to - 9}Q${x} ${to} ${x + 9} ${to}H${b.x}`;
}

export function Team({ pool, title, status, root, letters, open }: {
  pool: Pool;
  title: string;
  status: Status;
  /** The session among those at work, if it is. */
  root: Node | null;
  letters: Letter[] | null;
  open: (session: string) => (() => void) | null;
}) {
  const [el, width] = useWidth();
  const flights = useFlights(pool, letters);
  const blocks = blocksOf(pool, title, status, root, open);
  const { at, height, wide } = lay(blocks, width);
  const byId = new Map(blocks.map((b) => [b.id, b]));
  const wires = blocks.filter((b) => b.above).map((b) => ({ b, d: wire(at.get(b.above!)!, at.get(b.id)!, wide) }));
  return (
    <div className="team" ref={el} style={{ height }} role="list" aria-label="Agents of this session">
      <svg className="wires" width={width} height={height} aria-hidden="true">
        {wires.map(({ b, d }) => <path key={b.id} d={d} className={b.status === "working" ? "live" : b.status === "planned" ? "later-on" : undefined} />)}
      </svg>
      {flights.map((f) => {
        const line = wires.find((w) => w.b.id === `task ${f.n}`);
        return line && <i key={f.id} className={`flight${f.back ? " back" : ""}`} style={{ offsetPath: `path("${line.d}")`, animationDuration: `${FLIES}ms` } as CSSProperties} aria-hidden="true" />;
      })}
      {[...at].map(([id, { x, y, w }]) => {
        const b = byId.get(id)!;
        const heard = [...flights].reverse().find((f) => (f.back ? pool.session : `task ${f.n}`) === id);
        const inside = <>
          <span className="block-name"><Mark status={b.status} /><b className="cut">{b.title}</b>{b.n && <span className="block-n">{b.n}</span>}{b.asks && <span className="block-asks" role="img" aria-label="Has a question for you">?</span>}</span>
          <span className={`block-step cut${heard ? " heard" : ""}`} key={heard?.id ?? "step"}>{heard ? `“${heard.text}”` : b.step}</span>
          <span className="block-about cut">{b.about}</span>
        </>;
        return (
          <div key={id} role="listitem" className="block-at" style={{ transform: `translate(${x}px, ${y}px)`, width: w, height: HIGH }}>
            {b.open ? <button type="button" className={`block is-${b.status}`} title={`Open “${b.title}”`} onClick={b.open}>{inside}</button> : <div className={`block is-${b.status}`} title={b.title}>{inside}</div>}
          </div>
        );
      })}
    </div>
  );
}
