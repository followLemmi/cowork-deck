/** Everyone who is working, as cards with lines from whoever started one to it. It is
 *  the tree of the list, and is walked and chosen from in the same way. */
import { useContext, useEffect, useRef, useState, type KeyboardEvent, type PointerEvent } from "react";
import { modelName, span, stepOf, type Node } from "./agents-model";
import { placed, towards, type Card } from "./agents-map";
import { STATUS_WORD, tokens } from "./model";
import { Icon, Mark } from "./parts";
import { OnPhone } from "./Phone";

const DESK = { w: 252, h: 56, across: 48, down: 12 };
const PHONE = { w: 224, h: 64, across: 36, down: 12 };
/** Room for the glow of a card at the edge. */
const PAD = 14;

/** What a card says under the name: what is being done, or what it came to. */
function under({ agent, sub, status, ...n }: Node): string {
  const step = stepOf({ agent, sub, status, ...n });
  if (step && (status === "working" || status === "needsYou" || agent.away)) return step;
  const spent = sub ? sub.tokens : agent.spent;
  return [STATUS_WORD[status], sub ? sub.agentType : agent.model && modelName(agent.model), !sub && agent.workedMs >= 1000 && span(agent.workedMs), spent > 0 && tokens(spent)]
    .filter(Boolean).slice(0, 3).join(" · ");
}

export function AgentsMap({ roots, label, at, choose, act }: {
  roots: Node[];
  label: string;
  at: string | null;
  choose: (id: string) => void;
  act: (n: Node) => void;
}) {
  const [opened, setOpened] = useState<ReadonlySet<string>>(new Set());
  const [on, setOn] = useState<string | null>(null);
  const size = useContext(OnPhone) ? PHONE : DESK;
  const box = useRef<HTMLDivElement>(null);
  const { cards, columns, rows } = placed(roots, opened);
  const find = (id: string) => box.current && [...box.current.querySelectorAll<HTMLElement>("[role=treeitem]")].find((c) => c.dataset.id === id);
  const stop = cards.find((c) => c.id === on) ?? cards.find((c) => c.id === at) ?? cards[0];
  // What is said of one takes room from the map, which must not hide the one it is of.
  useEffect(() => {
    if (!at) return;
    setOn(at);
    find(at)?.scrollIntoView?.({ block: "nearest", inline: "nearest" });
  }, [at]);

  const to = (card: Card) => {
    setOn(card.id);
    if (!card.gathered) choose(card.id);
    find(card.id)?.focus();
  };
  const open = (card: Card) => {
    if (!card.gathered) return act(card.node);
    setOpened(new Set([...opened, card.node.id]));
    setOn(card.node.id);
    find(card.node.id)?.focus();
  };
  const walk = (e: KeyboardEvent) => {
    if (e.ctrlKey || e.metaKey || e.altKey) return;
    if (e.key === "Enter" || e.key === " ") { e.preventDefault(); return open(stop); }
    if (!/^(Arrow|Home$|End$)/.test(e.key)) return;
    e.preventDefault();
    const next = towards(cards, stop, e.key);
    if (next) to(next);
  };
  // The ground is taken hold of and moved, as on any map. A finger scrolls by itself.
  const pull = (e: PointerEvent<HTMLDivElement>) => {
    if (e.pointerType !== "mouse" || e.button !== 0 || (e.target as Element).closest("[role=treeitem]")) return;
    const map = e.currentTarget, page = map.closest(".scroll");
    const from = { x: e.clientX + map.scrollLeft, y: e.clientY + (page?.scrollTop ?? 0) };
    const move = (m: globalThis.PointerEvent) => {
      map.scrollLeft = from.x - m.clientX;
      if (page) page.scrollTop = from.y - m.clientY;
    };
    const end = () => {
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", end);
      window.removeEventListener("pointercancel", end);
      map.classList.remove("held");
    };
    e.preventDefault();
    map.classList.add("held");
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", end);
    window.addEventListener("pointercancel", end);
  };

  const left = (c: Card) => PAD + c.x * (size.w + size.across);
  const top = (c: Card) => PAD + c.y * (size.h + size.down);
  const width = 2 * PAD + columns * (size.w + size.across) - size.across;
  const height = 2 * PAD + rows * (size.h + size.down) - size.down;
  const line = (c: Card, from: Card) => {
    const x = left(from) + size.w, y = top(from) + size.h / 2, half = size.across / 2, end = top(c) + size.h / 2;
    return `M${x} ${y}C${x + half} ${y} ${x + half} ${end} ${x + size.across} ${end}`;
  };
  // The ones that matter are drawn over the ones that do not.
  const weight = (c: Card) => (c.carries === "needsYou" ? 2 : c.carries ? 1 : 0);
  return (
    <div className="agents-map" ref={box} role="tree" aria-label={label} onKeyDown={walk} onPointerDown={pull}>
      <div className="ground" style={{ width, height }}>
        <svg width={width} height={height} aria-hidden="true">
          {cards.filter((c) => c.from).sort((a, b) => weight(a) - weight(b)).map((c) =>
            <path key={c.id} className={c.carries ? `live is-${c.carries}` : ""} d={line(c, c.from!)} />)}
        </svg>
        {cards.map((c) => {
          const { node } = c;
          const box = { left: left(c), top: top(c), width: size.w, height: size.h };
          const common = { role: "treeitem", "data-id": c.id, tabIndex: c === stop ? 0 : -1, "aria-level": c.x + 1, style: box };
          if (c.gathered) {
            return (
              <div key={c.id} {...common} className="card gathered" onClick={() => open(c)}>
                <Icon name="tick" /><span className="name">{c.gathered} finished</span><Icon name="chevron" />
              </div>
            );
          }
          return (
            <div key={c.id} {...common} className={`card is-${node.agent.away ? "ended" : node.status}`} aria-selected={c.id === at} title={node.title}
              onClick={() => to(c)} onDoubleClick={() => act(node)}>
              <Mark status={node.agent.away ? "ended" : node.status} />
              <span className="words">
                <span className="name cut">{node.title}</span>
                <span className="says cut">{under(node)}</span>
              </span>
            </div>
          );
        })}
      </div>
    </div>
  );
}
