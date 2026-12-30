/** Issues as rows, each opening to its parts, under whatever names the site has for them. */
import { useCallback, useEffect, useRef, useState, type ReactNode } from "react";
import type { Deck } from "./deck";
import { Face } from "./Face";
import { messageOf } from "./host";
import { isMilestone, shortKey } from "./github";
import { Star } from "./Listed";
import { forest, type Branch, type JiraCard, type Parts } from "./jira-board";
import { Button, Icon } from "./parts";

/** As many as the core counts the parts of at once. */
const AT_ONCE = 100;

export type Work = (card: JiraCard) => { word: string; go: () => void };

/** What stands beside each row that is not a part of another. */
export interface Beside { before?: ReactNode; under?: ReactNode; facts?: ReactNode; after?: ReactNode }

export function Outline({ deck, account, site, cards, project, flat, of, turn, show, work, label, bare, beside, counts, kept, chosen, choose }: {
  deck: Deck;
  account: string;
  site: string;
  cards: JiraCard[];
  /** The one they are of. One that is of another says so. */
  project: string;
  /** Every one is a row of its own and says what it is a part of. */
  flat?: boolean;
  /** What all of them are parts of, where that is said already. */
  of?: string;
  /** Changes when something was done to one of them. */
  turn: number;
  show: (key: string) => void;
  work?: Work;
  label: string;
  /** It is a row of a sheet that is there already. */
  bare?: boolean;
  beside?: Beside;
  /** How many parts these have, where that is known. */
  counts?: Record<string, Parts>;
  /** Where to keep what is unfolded, for when it is shown again. */
  kept?: { in: Map<string, unknown>; at: string };
  /** Those that are ticked, where they can be. */
  chosen?: Map<string, JiraCard>;
  choose?: (card: JiraCard) => void;
}) {
  const [counted, setCount] = useState<Record<string, Parts>>({});
  const count = counts ? { ...counted, ...counts } : counted;
  /** Of those whose tracker says it at once, that is newer than what was counted. */
  const partsOf = (c: JiraCard) => { const p = c.parts ?? count[c.key]; return p?.total ? p : undefined; };
  /** The parts of what is unfolded, once they are read. */
  const [unfolded, unfold] = useState((kept?.in.get(kept.at) ?? {}) as Record<string, JiraCard[] | string | null>);
  useEffect(() => { kept?.in.set(kept.at, unfolded); });
  const gone = useRef(false);
  useEffect(() => { gone.current = false; return () => { gone.current = true; }; }, []);

  const tally = useCallback(async (keys: string[]) => {
    for (let at = 0; at < keys.length && !gone.current; at += AT_ONCE) {
      // Without it the rows are there all the same, and do not unfold.
      const some = await deck.countJiraParts(account, keys.slice(at, at + AT_ONCE)).catch(() => null);
      if (some && !gone.current) setCount((was) => ({ ...was, ...some }));
    }
  }, [deck, account]);
  const keys = cards.filter((c) => !c.parts).map((c) => c.key).join(" ");
  useEffect(() => { if (keys && !counts) void tally(keys.split(" ")); }, [tally, keys, turn, !counts]);

  const read = useCallback(async (key: string) => {
    try {
      const { cards } = await deck.jiraParts(account, key);
      if (gone.current) return;
      unfold((was) => (key in was ? { ...was, [key]: cards } : was));
      void tally(cards.filter((c) => !c.parts).map((c) => c.key));
    } catch (why) {
      if (!gone.current) unfold((was) => (key in was ? { ...was, [key]: messageOf(why) } : was));
    }
  }, [deck, account, tally]);
  // What was unfolded before is shown as it was then, and read again.
  useEffect(() => { if (kept) for (const key of Object.keys(unfolded)) void read(key); }, []);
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
    const parts = partsOf(card);
    const has = !flat && (under.length > 0 || !!parts);
    const open = has && card.key in unfolded;
    const read = unfolded[card.key];
    const inside = Array.isArray(read) ? read.map((c) => ({ card: c, under: [] as Branch[] })) : under;
    const begin = card.state.done ? undefined : work?.(card);
    return (
      <li key={card.key}>
        <div className="item" style={{ paddingLeft: (beside && depth ? 28 : 10) + depth * 22 }}>
          {!depth && beside?.before}
          {choose && (depth ? <span className="pick-one" /> : <input type="checkbox" className="pick-one" aria-label={`Choose ${card.key}`} checked={chosen!.has(card.key)} onChange={() => choose(card)} />)}
          {has
            ? <Button className="square fold" aria-expanded={open} aria-label={`Parts of ${card.key}`} onClick={() => fold(card.key)}><Icon name="chevron" /></Button>
            : <span className="fold" />}
          <span className="mono dim key">{shortKey(card.key)}</span>
          <button type="button" className="what" data-issue={card.key} onClick={() => show(card.key)}>
            <span className="cut">{card.title}</span>
            {(flat || depth === 0) && !beside && card.parent && card.parent.key !== of && <span className="cut dim parent">{card.parent.title || shortKey(card.parent.key)}</span>}
            {beside && <span className="tells">{(!depth && beside.under) || `${card.kind} · ${card.project}`}</span>}
          </button>
          {!depth && beside?.facts}
          {parts && <span className="share dim" title={`${parts.done} of ${parts.total} parts are done`}><i><b style={{ width: `${(100 * parts.done) / parts.total}%` }} /></i>{parts.done} of {parts.total}</span>}
          {!beside && <span className="cut dim kind">{card.project === project ? card.kind : `${card.kind} · ${card.project}`}</span>}
          <span className={`cut state${card.state.done ? " done" : ""}`}>{card.state.name}</span>
          {card.assignee ? <Face deck={deck} name={card.assignee.name} picture={card.assignee.picture} label={`Assigned to ${card.assignee.name}`} /> : <span className={`face nobody${isMilestone(card.key) ? " never" : ""}`} title="Nobody has it" />}
          <Star site={site} card={card} />
          {work && <span className="act">{begin && <Button look="edged" aria-label={`${begin.word}: ${card.key}`} onClick={begin.go}>{begin.word === "Start work" ? "Start" : "Open"}</Button>}</span>}
          {beside && <span className="ends-of">{!depth && beside.after}</span>}
        </div>
        {open && (typeof read === "string" ? <p className="bad" role="alert">{read}</p>
          : !read && !under.length ? <p className="dim" role="status">Reading its parts.</p>
          // A site can be made to say that two issues are parts of each other.
          : <ul>{inside.filter((b) => !seen.includes(b.card.key)).map((b) => row(b, depth + 1, [...seen, b.card.key]))}</ul>)}
      </li>
    );
  };
  const branches = flat ? cards.map((card) => ({ card, under: [] })) : forest(cards);
  return <ul className={`outline${bare ? "" : " sheet"}${beside ? " gathered" : ""}`} aria-label={label}>{branches.map((b) => row(b, 0, [b.card.key]))}</ul>;
}
