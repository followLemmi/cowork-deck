/** Issues as rows, each opening to its parts, under whatever names the site has for them. */
import { useCallback, useEffect, useRef, useState } from "react";
import type { Deck } from "./deck";
import { Face } from "./Face";
import { messageOf } from "./host";
import { forest, type Branch, type JiraCard, type Parts } from "./jira-board";
import { Button, Icon } from "./parts";

/** As many as the core counts the parts of at once. */
const AT_ONCE = 100;

export type Work = (card: JiraCard) => { word: string; go: () => void };

export function Outline({ deck, account, cards, project, flat, turn, show, work, label }: {
  deck: Deck;
  account: string;
  cards: JiraCard[];
  /** The one they are of. One that is of another says so. */
  project: string;
  /** Every one is a row of its own and says what it is a part of. */
  flat?: boolean;
  /** Changes when something was done to one of them. */
  turn: number;
  show: (key: string) => void;
  work?: Work;
  label: string;
}) {
  const [count, setCount] = useState<Record<string, Parts>>({});
  /** The parts of what is unfolded, once they are read. */
  const [unfolded, unfold] = useState<Record<string, JiraCard[] | string | null>>({});
  const gone = useRef(false);
  useEffect(() => { gone.current = false; return () => { gone.current = true; }; }, []);

  const tally = useCallback(async (keys: string[]) => {
    for (let at = 0; at < keys.length && !gone.current; at += AT_ONCE) {
      // Without it the rows are there all the same, and do not unfold.
      const some = await deck.countJiraParts(account, keys.slice(at, at + AT_ONCE)).catch(() => null);
      if (some && !gone.current) setCount((was) => ({ ...was, ...some }));
    }
  }, [deck, account]);
  const keys = cards.map((c) => c.key).join(" ");
  useEffect(() => { if (keys) void tally(keys.split(" ")); }, [tally, keys, turn]);

  const read = useCallback(async (key: string) => {
    try {
      const { cards } = await deck.jiraParts(account, key);
      if (gone.current) return;
      unfold((was) => (key in was ? { ...was, [key]: cards } : was));
      void tally(cards.map((c) => c.key));
    } catch (why) {
      if (!gone.current) unfold((was) => (key in was ? { ...was, [key]: messageOf(why) } : was));
    }
  }, [deck, account, tally]);
  const last = useRef(turn);
  useEffect(() => {
    if (last.current === turn) return;
    last.current = turn;
    for (const key of Object.keys(unfolded)) void read(key);
  }, [turn, read, unfolded]);

  const fold = (key: string) => {
    if (key in unfolded) return unfold(({ [key]: _, ...rest }) => rest);
    unfold((was) => ({ ...was, [key]: null }));
    void read(key);
  };

  const row = ({ card, under }: Branch, depth: number, seen: string[]) => {
    const parts = count[card.key];
    const has = !flat && (under.length > 0 || !!parts);
    const open = has && card.key in unfolded;
    const read = unfolded[card.key];
    const inside = Array.isArray(read) ? read.map((c) => ({ card: c, under: [] as Branch[] })) : under;
    const begin = card.state.done ? undefined : work?.(card);
    return (
      <li key={card.key}>
        <div className="item" style={{ paddingLeft: 10 + depth * 22 }}>
          {has
            ? <Button className="square fold" aria-expanded={open} aria-label={`Parts of ${card.key}`} onClick={() => fold(card.key)}><Icon name="chevron" /></Button>
            : <span className="fold" />}
          <span className="mono dim key">{card.key}</span>
          <button type="button" className="what" data-issue={card.key} onClick={() => show(card.key)}>
            <span className="cut">{card.title}</span>
            {(flat || depth === 0) && card.parent && <span className="cut dim parent">{card.parent.title || card.parent.key}</span>}
          </button>
          {parts && <span className="share dim" title={`${parts.done} of ${parts.total} parts are done`}><i><b style={{ width: `${(100 * parts.done) / parts.total}%` }} /></i>{parts.done} of {parts.total}</span>}
          <span className="cut dim kind">{card.project === project ? card.kind : `${card.kind} · ${card.project}`}</span>
          <span className={`cut state${card.state.done ? " done" : ""}`}>{card.state.name}</span>
          {card.assignee ? <Face deck={deck} name={card.assignee.name} picture={card.assignee.picture} label={`Assigned to ${card.assignee.name}`} /> : <span className="face nobody" title="Nobody has it" />}
          {work && <span className="act">{begin && <Button look="edged" aria-label={`${begin.word}: ${card.key}`} onClick={begin.go}>{begin.word === "Start work" ? "Start" : "Open"}</Button>}</span>}
        </div>
        {open && (typeof read === "string" ? <p className="bad" role="alert">{read}</p>
          : !read && !under.length ? <p className="dim" role="status">Reading its parts.</p>
          // A site can be made to say that two issues are parts of each other.
          : <ul>{inside.filter((b) => !seen.includes(b.card.key)).map((b) => row(b, depth + 1, [...seen, b.card.key]))}</ul>)}
      </li>
    );
  };
  const branches = flat ? cards.map((card) => ({ card, under: [] })) : forest(cards);
  return <ul className="sheet outline" aria-label={label}>{branches.map((b) => row(b, 0, [b.card.key]))}</ul>;
}
