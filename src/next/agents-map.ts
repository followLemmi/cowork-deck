/** Where each of a tree stands on the map: who started one is to its left, and it is
 *  level with the middle of what it started. */
import { atWork, flat, type Node } from "./agents-model";
import type { Status } from "./model";

/** One that is shown, or the `gathered` ones of `node` that are over, as a single card. */
export interface Card {
  id: string;
  node: Node;
  gathered: number;
  from: Card | null;
  /** In columns and in rows, which need not be whole. */
  x: number;
  y: number;
  /** What the way to it carries: somebody below who needs a person, or is at work. */
  carries: Status | null;
}

/** How many that are over and led nowhere are shown each by itself. */
const FEW = 3;
/** Between a tree and what is next to it, in rows. Those that are alone stand as a column. */
const APART = 0.6;

const over = (n: Node) => n.under.length === 0 && ["finished", "ended", "done"].includes(n.status);

function carried(n: Node): Status | null {
  const all = flat([n]).map((r) => r.node).filter(atWork);
  return all.some((n) => n.status === "needsYou") ? "needsYou" : all.length > 0 ? "working" : null;
}

/** `opened`: those of whom every one is to be seen. */
export function placed(roots: Node[], opened: ReadonlySet<string>): { cards: Card[]; columns: number; rows: number } {
  const cards: Card[] = [];
  let row = 0;
  const put = (node: Node, from: Card | null): Card => {
    const card: Card = { id: node.id, node, gathered: 0, from, x: from ? from.x + 1 : 0, y: 0, carries: carried(node) };
    cards.push(card);
    const quiet = node.under.filter(over);
    const gather = quiet.length > FEW && !opened.has(node.id);
    const under = node.under.filter((n) => !gather || !quiet.includes(n)).map((n) => put(n, card));
    if (gather) {
      const rest: Card = { id: `${node.id}/over`, node, gathered: quiet.length, from: card, x: card.x + 1, y: row++, carries: null };
      cards.push(rest);
      under.push(rest);
    }
    card.y = under.length > 0 ? (under[0].y + under[under.length - 1].y) / 2 : row++;
    return card;
  };
  roots.forEach((r, i) => {
    if (i > 0 && (r.under.length > 0 || roots[i - 1].under.length > 0)) row += APART;
    put(r, null);
  });
  return { cards, columns: Math.max(0, ...cards.map((c) => c.x + 1)), rows: row };
}

/** The card an arrow leads to. Up and down keep to the column, past the end of a tree. */
export function towards(cards: Card[], at: Card, key: string): Card | undefined {
  const column = cards.filter((c) => c.x === at.x).sort((a, b) => a.y - b.y);
  switch (key) {
    case "ArrowLeft": return at.from ?? undefined;
    case "ArrowRight": return cards.find((c) => c.from === at);
    case "ArrowUp": return column[column.indexOf(at) - 1];
    case "ArrowDown": return column[column.indexOf(at) + 1];
    case "Home": return cards[0];
    case "End": return cards[cards.length - 1];
  }
}
