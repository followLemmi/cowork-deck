/** Work: every project of Jira and every repository of GitHub the person can open, as a list
 *  or by its boards (ADR-0030). It is their own page, so no project's tracker narrows it. */
import { Face } from "./Face";
import { Fragment, useCallback, useContext, useEffect, useMemo, useRef, useState, type CSSProperties, type KeyboardEvent, type PointerEvent as Pressed, type ReactNode } from "react";
import type { Deck } from "./deck";
import { messageOf } from "./host";
import {
  ALL, besideOf, columnOf, lanesOf, NOBODY, passes, put, type Board, type Cards, type JiraCard, type JiraColumn, type JiraMove, type Laid, type Lane, type Parts, type Sieve, type Spot, type Which,
} from "./jira-board";
import { Filters } from "./Filters";
import { isHub, isMilestone, issueIn, longKey, shortKey, tongueOf, type Reach } from "./github";
import { acts, EVERY_PROJECT, NOTHING, type Choice, type Query } from "./jira-filter";
import { JiraIssue } from "./JiraIssue";
import { JiraNew, type Seed } from "./JiraNew";
import { MoveForm } from "./MoveForm";
import type { Given } from "./jira-fields";
import type { JiraAccount } from "./model";
import { SourcePick } from "./SourcePick";
import { everyOf, keptSources, pin, wentTo, type Source } from "./sources";
import { Trackers } from "./Trackers";
import { Aside, Away, type Seen, type WorkPlace } from "./tabs";
import { Star, ToPlan } from "./Listed";
import type { SeveralOf } from "./App";
import { useLists } from "./lists";
import { Outline } from "./Outline";
import { Button, Icon } from "./parts";

const LAST = "cowork.jira";
/** How often a board that is looked at is read again. */
const EVERY = 60_000;
/** A list is longer than a board, and what it takes to read it is too. */
const LIST_EVERY = 5 * EVERY;
/** In the place of an open issue: one that is being made. */
const NEW = "+";
/** How far a press has to go before it is a drag. */
const SLIP = 5;
/** How near the edge a drag turns the board. */
const EDGE = 48;

interface Last { account?: string; project?: string; name?: string; board?: number; view?: "list" | "board" }

function lastOf(): Last {
  try {
    return JSON.parse(localStorage.getItem(LAST) ?? "{}") as Last;
  } catch {
    return {};
  }
}

function Pick({ label, value, change, children }: { label: string; value: string; change: (to: string) => void; children: ReactNode }) {
  return (
    <span className="jira-pick" data-set={value !== "" || undefined}>
      <select aria-label={label} value={value} onChange={(e) => change(e.target.value)}>{children}</select>
      <Icon name="chevron" />
    </span>
  );
}

interface Page {
  deck: Deck;
  accounts: JiraAccount[];
  /** What there is of GitHub. `null` until that is known. */
  reach: Reach | null;
  /** Ask that again. */
  look: () => Promise<unknown>;
  /** An account of Jira was connected or taken away. */
  changed: () => void;
  now: number;
  /** An issue to have open, or none, each time anew. And where to look, the first time. */
  asked?: WorkPlace;
  /** Told what is looked at. */
  seen?: (now: Seen) => void;
  /** What that issue was opened from, if not from here. */
  from?: { to: string; go: () => void };
  /** Begin the work of an issue, or go to what was begun. */
  work?: (account: string, card: JiraCard) => { word: string; go: () => void };
  /** Start some issues together, or choose which `of` something. */
  several?: SeveralOf;
}

export function WorkPage(p: Page) {
  const [managing, manage] = useState(false);
  if (!p.accounts.length || managing) return <div className="jira-page"><Trackers deck={p.deck} reach={p.reach} look={p.look} changed={p.changed} leave={p.accounts.length ? () => manage(false) : undefined} /></div>;
  return <Sourced {...p} trackers={() => manage(true)} />;
}

/** An issue that is open, or {@link NEW}, and the account it is looked at by. `null`: whoever has what was asked for. */
interface Stop { at: string | null; key: string }

function Sourced({ deck, accounts, reach, now, asked, seen, work, several, from, trackers }: Page & { trackers: () => void }) {
  const [last, setLast] = useState((): Last => (asked?.source ? { ...asked.source } : lastOf()));
  const [kept, keep] = useState(keptSources);
  const [boards, setBoards] = useState<Board[] | null>(null);
  const [problem, say] = useState<string | null>(null);
  const [query, look] = useState("");
  const aside = useContext(Aside);
  /** What was opened, one from another, with the last in sight. */
  const [trail, tread] = useState<Stop[]>([]);
  const top = trail[trail.length - 1];
  const opener = useRef<HTMLElement | null>(null);
  const known = accounts.find((a) => a.id === last.account);
  const account = known ?? accounts[0];
  const hub = isHub(account.id);
  /** Who is asked for an issue that is named. One of Jira does not say whose it is. */
  const holder = ({ site, key }: { key: string; site?: string }) =>
    site ? (site === account.site ? account : accounts.find((a) => a.site === site)) : key.includes("/") === hub ? account : accounts.find((a) => key.includes("/") === isHub(a.id));
  // Accounts become known one after another, so whose it is may be learnt later than that it is open.
  const held = asked?.issue ? holder({ key: asked.issue, site: asked.site })?.id ?? (reach ? account.id : undefined) : undefined;
  const at = top?.at ?? held;
  const open = top && at ? { at, key: top.key } : null;
  const project = (known && last.project) ?? "";
  const show = (key: string, at = open?.at ?? account.id) => {
    if (aside({ at: "work", issue: key, site: accounts.find((a) => a.id === at)?.site, ...(project ? { source: { account: account.id, project, name: now_.name } } : {}) })) return;
    if (!open) opener.current = document.activeElement as HTMLElement | null;
    tread((was) => [...was, { at, key }]);
  };
  const [seed, plant] = useState<Seed>({});
  const add = (from: Seed) => { plant(from); tread((was) => [...was, { at: open?.at ?? account.id, key: NEW }]); };
  const first = trail.length === 1 && trail[0].key === asked?.issue;
  const back = () => (from && first ? from.go() : tread((was) => was.slice(0, -1)));
  useEffect(() => { if (!open) opener.current?.focus(); }, [!open]);
  const [sprint, setSprint] = useState<{ id: number; name: string } | null>(null);
  const [turn, setTurn] = useState(0);
  const every = project === EVERY_PROJECT;
  const now_: Source = { account: account.id, project, name: every ? everyOf(account).name : last.name || project || "Reading them" };

  const go = (to: Last) => {
    const next = { ...last, account: account.id, ...to };
    localStorage.setItem(LAST, JSON.stringify(next));
    setLast(next);
    say(null);
    tread([]);
  };
  const choose = (to: Source) => { look(""); keep((k) => wentTo(k, to)); go({ ...to, board: undefined }); };

  const begun = useRef(false);
  useEffect(() => {
    if (asked?.issue) tread([{ at: null, key: asked.issue }]);
    // To Work from Work is to its list.
    else if (begun.current) tread([]);
    if (begun.current) look("");
    begun.current = true;
    // Only when it is asked for, whatever else changes.
  }, [asked]);

  // The first time there is nothing to go on with, so it is what is at hand.
  useEffect(() => {
    if (project || !reach) return;
    const here = reach.code.find((c) => accounts.some((a) => a.id === c.account));
    const begin = (to: Source) => setLast((was) => ({ ...was, ...to }));
    if (here) return begin({ account: here.account, project: here.project, name: here.project });
    let left = false;
    deck.jiraProjects(account.id, "").then((all) => { if (!left && all.length) begin({ account: account.id, project: all[0].key, name: all[0].name }); }, (why) => { if (!left) say(messageOf(why)); });
    return () => { left = true; };
  }, [deck, account.id, project, reach]);

  useEffect(() => {
    setBoards(null);
    if (!project || every || hub) return;
    let left = false;
    deck.jiraBoards(account.id, project).then((all) => { if (!left) setBoards(all); }, (why) => { if (!left) say(messageOf(why)); });
    return () => { left = true; };
  }, [deck, account.id, project]);

  /** What the open issue is called, once it is read. */
  const [called, call] = useState<{ key: string; title: string } | null>(null);
  const [key, site] = [open && open.key !== NEW ? open.key : undefined, accounts.find((a) => a.id === open?.at)?.site];
  const name = open?.key === NEW ? "New issue" : key ? [shortKey(key), called?.key === key && called.title].filter(Boolean).join(" ") || "Milestone" : project ? now_.name : "Work";
  useEffect(() => {
    seen?.({ name, source: project ? { account: account.id, project, name: now_.name } : null, ...(key ? { issue: key, site } : {}) });
    // The way to tell is made anew each time and says the same.
  }, [name, account.id, project, now_.name, key, site]);

  const board = last.view === "board" ? boards?.find((b) => b.id === last.board) ?? boards?.[0] : undefined;
  const searching = query.trim() !== "";
  const reachFor = (named: { key: string; site?: string }) => {
    const on = holder(named);
    if (!on) return say(`${named.key} is on ${named.site ?? "a tracker"}, which is not connected here.`);
    look("");
    show(named.key, on.id);
  };
  const start = work && ((card: JiraCard) => work(account.id, card));
  const by = accounts.find((a) => a.id === open?.at) ?? account;
  return (
    <div className={`jira-page${open ? " covered" : ""}`}>
      <header>
        <h2 className="title">Work</h2>
        <SourcePick deck={deck} accounts={accounts} code={reach?.code ?? []} now={now_} kept={kept} choose={choose} pin={(s) => keep((k) => pin(k, s))} trackers={trackers} />
        {board && boards!.length > 1 && (
          <Pick label="Board" value={String(board.id)} change={(id) => go({ board: Number(id) })}>
            {boards!.map((b) => <option key={b.id} value={b.id}>{b.name}</option>)}
          </Pick>
        )}
        {!!boards?.length && (
          <div className="segments" role="group" aria-label="View">
            <button type="button" aria-pressed={!board} onClick={() => go({ view: "list" })}>List</button>
            <button type="button" aria-pressed={!!board} onClick={() => go({ view: "board" })}>Board</button>
          </div>
        )}
        <input className="field jira-query" type="search" aria-label="Search the work" placeholder={hub ? "Words, a number or a link" : "Words, a key or a link"} value={query} onChange={(e) => look(e.target.value)}
          onPaste={(e) => {
            const named = issueIn(e.clipboardData.getData("text/plain"));
            if (!named || query.trim()) return;
            e.preventDefault();
            reachFor(named);
          }}
          onKeyDown={(e) => {
            const named = e.key === "Enter" && issueIn(query);
            if (e.key === "Escape") look("");
            else if (named) reachFor(named);
          }} />
        {project && <Button look="edged" onClick={() => add(every ? {} : { project, name: now_.name, sprint: board ? sprint : null })}><Icon name="plus" />New issue</Button>}
      </header>
      {problem && <p className="bad jira-said" role="alert">{problem}</p>}
      <div className="jira-main">
        {searching ? <Found key={account.id} deck={deck} account={account.id} site={account.site} project={project} query={query.trim()} open={open?.key ?? null} show={show} />
          : board ? <BoardView key={`${account.id} ${project} ${board.id}`} deck={deck} account={account} project={project} board={board} open={open?.key ?? null} show={show} turn={turn} within={setSprint} />
          : project && <ListView key={`${account.id} ${project}`} deck={deck} account={account} project={project} show={show} turn={turn} work={start} several={several && ((cards) => several(cards.map((card) => ({ account: account.id, card })), true))} />}
      </div>
      {open?.key === NEW && (
        <JiraNew key={`${by.id} ${trail.length}`} deck={deck} account={by} seed={seed} close={back}
          made={(key, astray) => {
            tread((was) => [...was.slice(0, -1), { at: by.id, key }]);
            setTurn((n) => n + 1);
            if (astray) say(isHub(by.id) ? `${shortKey(key)} is made. ${astray}` : `${key} is made, and is in the backlog: it could not be put in the sprint. ${astray}`);
          }} />
      )}
      {open && open.key !== NEW && (
        <JiraIssue key={`${trail.length} ${open.at} ${open.key}`} called={(title) => call({ key: open.key, title })} deck={deck} account={by} id={open.key} now={now} add={(card) => add({ project: card.project, parent: { key: card.key, title: card.title, kind: card.kind } })} show={show} turn={turn}
          back={{ to: trail.length > 1 ? shortKey(trail[trail.length - 2].key) || "Milestone" : from && first ? from.to : now_.name, go: back }} changed={() => setTurn((n) => n + 1)} work={work && ((card) => work(by.id, card))} several={several && ((cards, of) => several(cards.map((card) => ({ account: by.id, card })), false, of))} />
      )}
    </div>
  );
}

/** Whom, what kind and which label, of what is at hand. */
function Sift({ sieve, sift, cards, me }: { sieve: Sieve; sift: (to: Sieve) => void; cards: JiraCard[]; me: string }) {
  const people = useMemo(() => [...new Map(cards.flatMap((c) => (c.assignee ? [[c.assignee.id, c.assignee.name] as const] : []))).entries()]
    .sort((a, b) => Number(b[1] === me) - Number(a[1] === me) || a[1].localeCompare(b[1])), [cards, me]);
  const kinds = useMemo(() => [...new Set(cards.map((c) => c.kind))].sort(), [cards]);
  const labels = useMemo(() => [...new Set(cards.flatMap((c) => c.labels))].sort(), [cards]);
  return (
    <>
      <Pick label="Assigned to" value={sieve.who} change={(who) => sift({ ...sieve, who })}>
        <option value="">Anyone</option>
        {people.map(([id, name]) => <option key={id} value={id}>{name === me ? `${name} (you)` : name}</option>)}
        <option value={NOBODY}>Nobody</option>
      </Pick>
      {(kinds.length > 1 || sieve.kind) && (
        <Pick label="Type" value={sieve.kind} change={(kind) => sift({ ...sieve, kind })}>
          <option value="">Any type</option>
          {kinds.map((k) => <option key={k}>{k}</option>)}
        </Pick>
      )}
      {(labels.length > 0 || sieve.label) && (
        <Pick label="Label" value={sieve.label} change={(label) => sift({ ...sieve, label })}>
          <option value="">Any label</option>
          {labels.map((l) => <option key={l}>{l}</option>)}
        </Pick>
      )}
    </>
  );
}

/** What was looked for in a project last. */
const KEPT = "cowork.jira.filters";
function keptOf(at: string): Query {
  try {
    return { ...NOTHING, ...(JSON.parse(localStorage.getItem(KEPT) ?? "{}") as Record<string, Query>)[at] };
  } catch {
    return NOTHING;
  }
}

/** What is in a project, or in all of them, whether there is a board or not. */
function ListView({ deck, account, project, show, turn, work, several }: {
  deck: Deck; account: JiraAccount; project: string; show: (key: string) => void; turn: number; work?: (card: JiraCard) => { word: string; go: () => void };
  several?: (cards: JiraCard[]) => { word: string; go: () => void } | null;
}) {
  const away = useContext(Away);
  const at = `${account.id} ${project}`;
  const [query, look] = useState(() => keptOf(at));
  const [got, set] = useState<Cards | null>(null);
  const [problem, say] = useState<string | null>(null);
  /** What was in sight before anything was held back, to choose from. */
  const [whole, setWhole] = useState<JiraCard[]>([]);
  const tongue = useMemo(() => tongueOf(account.id, project), [account.id, project]);
  const jql = tongue.say(project, query);
  const sifted = query.jql !== undefined || query.conds.some(acts);
  useEffect(() => { set(null); }, [jql]);
  useEffect(() => {
    if (away) return;
    let left = false;
    const read = () => deck.jiraIssues(account.id, jql).then((all) => {
      if (left) return;
      set(all);
      say(null);
      setWhole((was) => (sifted && was.length ? was : all.cards));
    }, (why) => { if (!left) { set(null); say(messageOf(why)); } });
    void read();
    const timer = setInterval(() => { if (!document.hidden) void read(); }, LIST_EVERY);
    return () => { left = true; clearInterval(timer); };
  }, [deck, account.id, jql, sifted, turn, away]);
  const seen = useMemo((): Record<string, Choice[]> => {
    const names = (of: (c: JiraCard) => (string | undefined)[]) => [...new Set(whole.flatMap(of))].filter((n) => n !== undefined).sort().map((n) => ({ value: n, name: n }));
    const people = [...new Map(whole.flatMap((c) => (c.assignee ? [[c.assignee.id, { value: c.assignee.id, name: c.assignee.name }] as const] : []))).values()].sort((a, b) => a.name.localeCompare(b.name));
    if (isHub(account.id)) return { assignee: people, label: names((c) => c.labels), milestone: names((c) => [isMilestone(c.key) ? c.title : undefined]), type: [] };
    return {
      status: names((c) => [c.state.name]), issuetype: names((c) => [c.kind]), priority: names((c) => [c.priority]), labels: names((c) => c.labels),
      assignee: people,
    };
  }, [whole, account.id]);
  const change = (to: Query) => {
    look(to);
    const all = (() => { try { return JSON.parse(localStorage.getItem(KEPT) ?? "{}") as object; } catch { return {}; } })();
    localStorage.setItem(KEPT, JSON.stringify({ ...all, [at]: to }));
  };
  const lists = useLists();
  const [chosen, setChosen] = useState<Map<string, JiraCard>>(new Map());
  const pick = (card: JiraCard) => setChosen((was) => {
    const now = new Map(was);
    if (!now.delete(card.key)) now.set(card.key, card);
    return now;
  });
  const drop = () => setChosen(new Map());
  const begins = several?.([...chosen.values()]);
  // A milestone passes no filter of its issues, and is there for those under it.
  const cards = (got?.cards ?? []).filter((c) => !sifted || !isMilestone(c.key));
  const label = project === EVERY_PROJECT ? "Issues of every project" : `Issues of ${project}`;
  return (
    <section className="jira-view" aria-label={label}>
      <Filters tongue={tongue} deck={deck} account={account.id} project={project} query={query} set={change} seen={seen} />
      {problem && <p className="bad jira-said" role="alert">{problem}</p>}
      <div className="jira-list scroll">
        {cards.length > 0 && <Outline deck={deck} account={account.id} site={account.site} chosen={chosen} choose={lists ? pick : undefined} cards={cards} project={project} flat={sifted} turn={turn} show={show} work={work} label={label} />}
        {!got && !problem && <p className="dim" role="status">Reading the issues.</p>}
        {got && !cards.length && <p className="dim">{sifted ? "Nothing passes these filters." : query.done ? "There are no issues in this project." : "Everything in this project is done, or there is nothing in it."}</p>}
        {got?.more && <p className="dim">These are the first 500. The filters and the search above look through all.</p>}
      </div>
      {lists && chosen.size > 0 && (
        <div className="listed-bar glass" role="group" aria-label="What is chosen" onKeyDown={(e) => { if (e.key === "Escape") drop(); }}>
          <strong>{chosen.size}<span className="in-words"> chosen</span></strong>
          <Button onClick={drop}>Clear</Button>
          <span className="grow" />
          <Button look="edged" aria-label="Add to Favourites" onClick={() => { void lists.all.put("favourites", account.site, [...chosen.values()]); drop(); }}><Icon name="star" /><span className="in-words">Add to Favourites</span></Button>
          <ToPlan site={account.site} cards={[...chosen.values()]} after={drop} />
          {begins && <Button look="filled" onClick={() => { begins.go(); drop(); }}>{begins.word}</Button>}
        </div>
      )}
    </section>
  );
}

function Found({ deck, account, site, project, query, open, show }: {
  deck: Deck; account: string; site: string; project: string; query: string; open: string | null; show: (key: string) => void;
}) {
  const [everywhere, widen] = useState(project === EVERY_PROJECT);
  const [found, set] = useState<Cards | null>(null);
  const [problem, say] = useState<string | null>(null);
  useEffect(() => {
    let left = false;
    const ask = setTimeout(() => {
      deck.findJira(account, query, everywhere ? undefined : project).then((all) => {
        if (left) return;
        set(all);
        say(null);
      }, (why) => { if (!left) say(messageOf(why)); });
    }, 350);
    return () => { left = true; clearTimeout(ask); };
  }, [deck, account, project, query, everywhere]);
  return (
    <section className="jira-found scroll" aria-label="Found">
      {project !== EVERY_PROJECT && <div className="segments" role="group" aria-label="Where to look">
        <button type="button" aria-pressed={!everywhere} onClick={() => widen(false)}>In {isHub(account) ? "this repository" : project}</button>
        <button type="button" aria-pressed={everywhere} onClick={() => widen(true)}>Everywhere</button>
      </div>}
      {problem ? <p className="bad" role="alert">{problem}</p>
        : !found ? <p className="dim">Looking.</p>
        : !found.cards.length ? <p className="dim">Nothing with these words{everywhere ? "" : ` in ${isHub(account) ? "this repository" : project}`}.</p>
        : (
          <ul className="sheet">
            {found.cards.map((c) => (
              <li key={c.key} className="jira-linked">
                <button type="button" className="jira-row" aria-current={open === c.key || undefined} onClick={() => show(c.key)}>
                  <span className="mono dim">{everywhere ? longKey(c.key) : shortKey(c.key)}</span><span className="cut">{c.title}</span><span className="dim">{c.state.name}</span>
                </button>
                <Star site={site} card={c} />
              </li>
            ))}
          </ul>
        )}
      {found?.more && !problem && <p className="dim">There are more. Add a word to narrow it.</p>}
    </section>
  );
}

function Inside({ deck, card, laned }: { deck: Deck; card: JiraCard; /** Its lane says what it is a part of. */ laned?: boolean }) {
  return (
    <>
      <span className="what">{card.title}</span>
      {!laned && card.parent && <span className="cut dim parent" title={`${card.parent.key} ${card.parent.title}`}>{card.parent.title || card.parent.key}</span>}
      <span className="foot">
        <span className="mono dim">{card.key}</span>
        <span className="cut dim">{[card.kind, card.priority !== "Medium" && card.priority].filter(Boolean).join(" · ")}</span>
        {card.assignee && <Face deck={deck} name={card.assignee.name} picture={card.assignee.picture} label={`Assigned to ${card.assignee.name}`} />}
      </span>
    </>
  );
}

/** Read now, and again while somebody looks. */
function useCards(deck: Deck, account: string, board: number, which: Which | null, turn: number, still: { current: boolean }) {
  const [got, set] = useState<Cards | null>(null);
  const [problem, say] = useState<string | null>(null);
  /** Counts what is done here, so that an answer from before it is not shown after it. */
  const done = useRef(0);
  const asked = JSON.stringify(which);
  const read = useCallback(async (left: () => boolean) => {
    const which = JSON.parse(asked) as Which | null;
    if (!which) return;
    const at = done.current;
    try {
      const cards = await deck.jiraCards(account, board, which);
      if (left() || at !== done.current || still.current) return;
      set(cards);
      say(null);
    } catch (why) {
      if (!left()) say(messageOf(why));
    }
  }, [deck, account, board, asked, still]);
  const away = useContext(Away);
  useEffect(() => { set(null); }, [asked]);
  useEffect(() => {
    if (away) return;
    let gone = false;
    void read(() => gone);
    const timer = setInterval(() => { if (!document.hidden && !still.current) void read(() => gone); }, EVERY);
    return () => { gone = true; clearInterval(timer); };
  }, [read, turn, still, away]);
  const change = (f: (cards: JiraCard[]) => JiraCard[]) => {
    done.current++;
    set((was) => was && { ...was, cards: f(was.cards) });
  };
  return { got, problem, say, change, again: () => read(() => false) };
}

/** Which lanes of which board are folded, while the window is open. */
const FOLDED = new Map<string, Set<string>>();

interface Drag { card: JiraCard; x: number; y: number; dx: number; dy: number; width: number; spot: Spot | null; moves: JiraMove[] | null }

function BoardView({ deck, account, project, board, open, show, turn, within }: {
  deck: Deck; account: JiraAccount; project: string; board: Board; open: string | null; show: (key: string) => void; turn: number;
  /** Told which sprint is looked at. */
  within: (sprint: { id: number; name: string } | null) => void;
}) {
  const [laid, setLaid] = useState<Laid | null>(null);
  const [failed, fail] = useState<string | null>(null);
  const [period, setPeriod] = useState("");
  const [quick, setQuick] = useState<number[]>([]);
  const [sieve, sift] = useState<Sieve>(ALL);
  const [drag, setDrag] = useState<Drag | null>(null);
  const [asking, ask] = useState<{ card: JiraCard; ways: JiraMove[]; spot: Spot } | null>(null);
  /** A card is held or on its way, so what is read meanwhile is not shown. */
  const still = useRef(false);
  const slid = useRef(false);
  const scroller = useRef<HTMLDivElement>(null);

  useEffect(() => {
    let left = false;
    deck.openJiraBoard(account.id, board.id).then((laid) => {
      if (left) return;
      setLaid(laid);
      if (laid.sprints.length || board.sprints) setPeriod(String(laid.sprints.find((s) => s.active)?.id ?? "backlog"));
    }, (why) => { if (!left) fail(messageOf(why)); });
    return () => { left = true; };
  }, [deck, account.id, board]);

  const which: Which | null = laid && { project, filters: quick, ...(period === "backlog" ? { backlog: true } : period ? { sprint: Number(period) } : {}) };
  const { got, problem, say, change, again } = useCards(deck, account.id, board.id, which, turn, still);
  const cards = got?.cards ?? [];
  const columns = laid?.columns ?? [];
  const lanes = useMemo(() => lanesOf(cards.filter(passes(sieve)), columns), [cards, columns, sieve]);
  const laned = lanes.some((l) => l.key);
  /** Those that stand under each other with this one. */
  const cell = (card: JiraCard, column: number) => lanes.find((l) => l.key === (card.parent?.key ?? ""))?.cells[column] ?? [];

  const here = `${account.id} ${board.id}`;
  const [folded, fold] = useState(() => FOLDED.get(here) ?? new Set<string>());
  const turnLane = (key: string) => {
    const next = new Set(folded);
    if (!next.delete(key)) next.add(key);
    FOLDED.set(here, next);
    fold(next);
  };
  /** Of all its parts, and not only of those on this board. */
  const [parts, count] = useState<Record<string, Parts>>({});
  const whole = lanes.map((l) => l.key).filter(Boolean).sort().join(" ");
  useEffect(() => {
    if (!whole) return;
    let left = false;
    // A lane is there without it, too.
    deck.countJiraParts(account.id, whole.split(" ").slice(0, 100)).then((all) => { if (!left) count((was) => ({ ...was, ...all })); }, () => {});
    return () => { left = true; };
  }, [deck, account.id, whole, got]);

  const [telling, tell] = useState<{ card: JiraCard; way: JiraMove; spot: Spot } | null>(null);
  const carry = async (card: JiraCard, spot: Spot, way: JiraMove | null, given?: Given[]) => {
    if (way?.needs?.length && !given) return tell({ card, way, spot });
    const beside = laid!.ranked ? besideOf(cell(card, spot.column), card.key, spot.before) : null;
    if (!way && !beside) return;
    still.current = true;
    say(null);
    change((all) => put(all, card.key, way?.to ?? null, beside));
    try {
      if (way) await deck.moveJira(account.id, card.key, way.id, given);
      if (beside) await deck.rankJira(account.id, card.key, beside);
      still.current = false;
    } catch (why) {
      still.current = false;
      await again();
      say(`${card.key} was not moved. ${messageOf(why)}`);
    }
  };

  const drop = async (card: JiraCard, spot: Spot, known: JiraMove[] | null) => {
    if (columnOf(columns, card) === spot.column) return carry(card, spot, null);
    const to = columns[spot.column];
    try {
      const moves = known ?? await deck.jiraMoves(account.id, card.key);
      const ways = moves.filter((m) => to.states.includes(m.to.id));
      if (ways.length > 1) return ask({ card, ways, spot });
      if (ways.length) return await carry(card, spot, ways[0]);
      say(`${card.key} cannot go from ${card.state.name} to ${to.name}. ${moves.length ? `Jira lets it go to ${moves.map((m) => m.to.name).join(", ")}.` : "Jira lets it go nowhere from there."}`);
    } catch (why) {
      say(messageOf(why));
    }
  };

  /** A card goes from column to column of its lane. What it is a part of is changed on its page. */
  const spotAt = (x: number, y: number, card: JiraCard): Spot | null => {
    const at = document.elementFromPoint(x, y)?.closest<HTMLElement>("[data-column]");
    if (!at || at.dataset.lane !== (card.parent?.key ?? "")) return null;
    const next = [...at.querySelectorAll<HTMLElement>("[data-key]")].find((c) => {
      const box = c.getBoundingClientRect();
      return c.dataset.key !== card.key && y < box.top + box.height / 2;
    });
    return { column: Number(at.dataset.column), before: next?.dataset.key ?? null };
  };

  const press = (e: Pressed<HTMLButtonElement>, card: JiraCard) => {
    if (e.button !== 0 || asking || telling) return;
    const from = { x: e.clientX, y: e.clientY };
    const box = e.currentTarget.getBoundingClientRect();
    let held: Drag | null = null;
    const move = (e: PointerEvent) => {
      if (!held) {
        if (Math.hypot(e.clientX - from.x, e.clientY - from.y) < SLIP) return;
        held = { card, x: 0, y: 0, dx: from.x - box.left, dy: from.y - box.top, width: box.width, spot: null, moves: null };
        still.current = true;
        // Where it cannot go is shown while it is held. The drop asks again if this fails.
        deck.jiraMoves(account.id, card.key).then((moves) => { if (held) setDrag((held = { ...held, moves })); }, () => {});
      }
      const pane = scroller.current?.getBoundingClientRect();
      if (pane) {
        scroller.current!.scrollLeft += e.clientX > pane.right - EDGE ? 14 : e.clientX < pane.left + EDGE ? -14 : 0;
        scroller.current!.scrollTop += e.clientY > pane.bottom - EDGE ? 14 : e.clientY < pane.top + EDGE ? -14 : 0;
      }
      setDrag((held = { ...held, x: e.clientX, y: e.clientY, spot: spotAt(e.clientX, e.clientY, card) }));
    };
    const over = () => {
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", up);
      window.removeEventListener("pointercancel", cancel);
      window.removeEventListener("keydown", key, true);
      if (held) still.current = false;
      setDrag(null);
    };
    const up = () => {
      const was = held;
      over();
      if (!was) return;
      // Where the press ends on the card it began on, a click follows that is none.
      slid.current = true;
      setTimeout(() => { slid.current = false; });
      if (was.spot) void drop(card, was.spot, was.moves);
    };
    const cancel = () => { over(); held = null; };
    const key = (e: globalThis.KeyboardEvent) => {
      if (e.key !== "Escape" || !held) return;
      e.stopPropagation();
      cancel();
    };
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", up);
    window.addEventListener("pointercancel", cancel);
    window.addEventListener("keydown", key, true);
  };

  /** Arrows go from card to card, and with Alt they take the card along. */
  const walk = (e: KeyboardEvent<HTMLElement>, card: JiraCard, column: number, at: number) => {
    const step = { ArrowUp: [0, -1], ArrowDown: [0, 1], ArrowLeft: [-1, 0], ArrowRight: [1, 0] }[e.key];
    if (!step || e.ctrlKey || e.metaKey || e.shiftKey) return;
    e.preventDefault();
    const [aside, down] = step;
    const key = card.parent?.key ?? "";
    const cells = lanes.find((l) => l.key === key)!.cells;
    const list = cells[column];
    if (!e.altKey) {
      const open = lanes.filter((l) => !laned || !folded.has(l.key));
      const lane = open.findIndex((l) => l.key === key);
      // From lane to lane, and over what is empty.
      const under = (from: Lane[], n: number) => { const c = from.find((l) => l.cells[column].length)?.cells[column]; return c?.[n < 0 ? c.length - 1 : 0]; };
      const past = (from: JiraCard[][]) => { const c = from.find((c) => c.length); return c?.[Math.min(at, c.length - 1)]; };
      const next = down > 0 ? list[at + 1] ?? under(open.slice(lane + 1), 0)
        : down ? list[at - 1] ?? under(open.slice(0, lane).reverse(), -1)
        : aside > 0 ? past(cells.slice(column + 1)) : past(cells.slice(0, column).reverse());
      if (next) e.currentTarget.closest(".jira-board")!.querySelector<HTMLElement>(`[data-key="${next.key}"]`)?.focus();
    } else if (aside && columns[column + aside]) {
      void drop(card, { column: column + aside, before: cells[column + aside][0]?.key ?? null }, null);
    } else if (down && list[at + down]) {
      void drop(card, { column, before: down < 0 ? list[at - 1].key : list[at + 2]?.key ?? null }, null);
    }
  };

  const sprint = laid?.sprints.find((s) => String(s.id) === period);
  useEffect(() => {
    within(sprint ? { id: sprint.id, name: sprint.name } : null);
    return () => within(null);
  }, [within, sprint]);

  const closed = (col: JiraColumn, n: number) => !!drag?.moves && columnOf(columns, drag.card) !== n && !drag.moves.some((m) => col.states.includes(m.to.id));
  const head = (col: JiraColumn, n: number) => {
    const many = lanes.reduce((sum, l) => sum + l.cells[n].length, 0);
    return <h3><span className="cut">{col.name}</span><span className={col.max && many > col.max ? "bad" : "dim"}>{got && (col.max ? `${many} of ${col.max}` : many)}</span></h3>;
  };
  /** The cards of a column, or of a lane's part of it. */
  const pile = (lane: string, list: JiraCard[], n: number) => {
    const mine = drag && columnOf(columns, drag.card) === n;
    const spot = drag?.spot?.column === n && (drag.card.parent?.key ?? "") === lane && !closed(columns[n], n) ? drag.spot : null;
    const line = spot && (!mine || laid!.ranked) ? <li key="line" className="line-here" aria-hidden="true" /> : null;
    return (
      <ul className={laned ? undefined : "scroll"}>
        {list.flatMap((c, at) => [
          spot?.before === c.key && line,
          <li key={c.key}>
            <button type="button" className={`jira-card${drag?.card.key === c.key ? " lifted" : ""}`} data-key={c.key} aria-current={open === c.key || undefined}
              onPointerDown={(e) => press(e, c)} onKeyDown={(e) => walk(e, c, n, at)} onClick={() => { if (!slid.current) show(c.key); }}><Inside deck={deck} card={c} laned={laned} /></button>
            <Star site={account.site} card={c} className="on-card" />
          </li>,
        ])}
        {spot && spot.before === null && line}
      </ul>
    );
  };

  if (failed) return <div className="blank"><h2>The board could not be opened</h2><p>{failed}</p></div>;
  const sifted = sieve.who || sieve.kind || sieve.label || quick.length;
  const lost = got ? cards.filter((c) => columnOf(columns, c) < 0).length : 0;
  return (
    <section className="jira-view" aria-label={board.name}>
      <div className="jira-bar">
        {period !== "" && (
          <Pick label="Sprint" value={period} change={setPeriod}>
            {laid!.sprints.map((s) => <option key={s.id} value={s.id}>{s.name}{s.active ? "" : " (not started)"}</option>)}
            <option value="backlog">Backlog</option>
          </Pick>
        )}
        <Sift sieve={sieve} sift={sift} cards={cards} me={account.name} />
        {laid?.filters.map((f) => (
          <button key={f.id} type="button" className="jira-quick" aria-pressed={quick.includes(f.id)}
            onClick={() => setQuick(quick.includes(f.id) ? quick.filter((q) => q !== f.id) : [...quick, f.id])}>{f.name}</button>
        ))}
        {!!sifted && <Button onClick={() => { sift(ALL); setQuick([]); }}>Show all</Button>}
        {sprint?.goal && <span className="cut dim goal" title={sprint.goal}>{sprint.goal}</span>}
      </div>
      {problem && <p className="bad jira-said" role="alert">{problem}<Button onClick={() => say(null)}>Close</Button></p>}
      {asking && (
        <p className="jira-said" role="alertdialog" aria-label={`State of ${asking.card.key}`}>
          {columns[asking.spot.column].name} has several states. Which one is {asking.card.key} in?
          {asking.ways.map((w) => <Button key={w.id} look="edged" onClick={() => { ask(null); void carry(asking.card, asking.spot, w); }}>{w.to.name}</Button>)}
          <Button onClick={() => ask(null)}>Leave it</Button>
        </p>
      )}
      {telling && (
        <div className="jira-said">
          <MoveForm whose={{ deck, account, project: telling.card.project, of: telling.card.key }} way={telling.way} leave={() => tell(null)}
            go={(given) => { tell(null); void carry(telling.card, telling.spot, telling.way, given); }} />
        </div>
      )}
      <div className={`jira-board scroll${drag ? " held" : ""}${laned ? " laned" : ""}`} ref={scroller} style={{ "--columns": columns.length } as CSSProperties}>
        {laned ? (
          <>
            <div className="lane-heads">{columns.map((col, n) => <Fragment key={n}>{head(col, n)}</Fragment>)}</div>
            {lanes.map((lane) => {
              const shut = folded.has(lane.key);
              const far = parts[lane.key];
              const name = lane.key ? lane.title : "Part of nothing larger";
              return (
                <section key={lane.key} className={`lane${drag && (drag.card.parent?.key ?? "") !== lane.key ? " shut" : ""}`} aria-label={name}>
                  <header>
                    <Button className="square" aria-expanded={!shut} aria-label={`${shut ? "Show" : "Hide"} what is in: ${name}`} onClick={() => turnLane(lane.key)}><Icon name="chevron" /></Button>
                    {lane.key ? <button type="button" className="lane-name" data-lane-of={lane.key} onClick={() => show(lane.key)}><span className="mono dim">{lane.key}</span><strong className="cut">{name}</strong></button> : <strong>{name}</strong>}
                    {far?.total ? <span className="share dim" title={`${far.done} of ${far.total} parts are done, on this board and off it`}><i><b style={{ width: `${(100 * far.done) / far.total}%` }} /></i>{far.done} of {far.total}</span>
                      : <span className="dim">{lane.cells.reduce((sum, c) => sum + c.length, 0)}</span>}
                  </header>
                  {!shut && <div className="lane-row">{columns.map((col, n) => <div key={n} className={`jira-column${closed(col, n) ? " shut" : ""}`} role="group" aria-label={col.name} data-column={n} data-lane={lane.key}>{pile(lane.key, lane.cells[n], n)}</div>)}</div>}
                </section>
              );
            })}
          </>
        ) : columns.map((col, n) => (
          <section key={n} className={`jira-column${closed(col, n) ? " shut" : ""}`} aria-label={col.name} data-column={n} data-lane="">
            {head(col, n)}
            {pile("", lanes[0]?.cells[n] ?? [], n)}
          </section>
        ))}
      </div>
      {!got && !problem && <p className="dim jira-said" role="status">Reading the board.</p>}
      {got && !cards.length && <p className="dim jira-said">{sprint || !period ? "There is nothing on this board." : "The backlog is empty."}</p>}
      {(got?.more || lost > 0) && (
        <p className="dim jira-said">
          {got?.more && "Only the first 500 are shown. "}
          {lost > 0 && `${lost} ${lost === 1 ? "is" : "are"} in a state that no column of this board has.`}
        </p>
      )}
      {drag && <div className="jira-card ghost" style={{ width: drag.width, transform: `translate(${drag.x - drag.dx}px, ${drag.y - drag.dy}px)` }}><Inside deck={deck} card={drag.card} laned={laned} /></div>}
    </section>
  );
}
