/** A list of issues the person gathered: a plan, or Favourites. */
import { useEffect, useLayoutEffect, useRef, useState, type PointerEvent as Pressed } from "react";
import type { Place, SeveralOf } from "./App";
import type { Deck } from "./deck";
import { messageOf } from "./host";
import type { JiraCard } from "./jira-board";
import { issueIn, shortKey } from "./github";
import { daysTo, FAVOURITES, idOf, isDue, lies, sayDay, useLists, whereOf, type Item, type List } from "./lists";
import type { JiraAccount, Session } from "./model";
import { STATUS_WORD } from "./model";
import { Outline } from "./Outline";
import { Button, Icon, Mark } from "./parts";

/** How far a press has to go before it is a drag. */
const SLIP = 4;

type Work = (account: string, card: JiraCard) => { word: string; go: () => void };

interface Props { deck: Deck; accounts: JiraAccount[]; sessions: Session[]; now: number; go: (to: Place) => void; work?: Work; several?: SeveralOf }

export function ListPage({ deck, id, accounts, sessions, now, go, work, several, fresh }: Props & { id: string; /** It was just made, and wants a name. */ fresh?: boolean }) {
  const lists = useLists()!;
  const { all } = lists;
  const list = all.list(id)!;
  const favourites = id === FAVOURITES;
  const pane = useRef<HTMLElement>(null);
  const [noting, note] = useState<string | null>(null);
  const [copied, copy] = useState(false);
  useEffect(() => { if (list.finishedMs) all.show(id); }, [all, id, list.finishedMs]);
  useLayoutEffect(() => {
    const el = pane.current!;
    el.scrollTop = (all.kept.get(`${id} at`) as number | undefined) ?? 0;
    return () => { all.kept.set(`${id} at`, el.scrollTop); };
  }, [all, id]);

  const open = list.items.filter((i) => !all.isDone(i));
  const done = list.items.filter((i) => all.isDone(i));
  // What is due comes first, whatever the order is.
  const due = favourites ? open.filter((i) => isDue(i, now)) : [];
  const rest = open.filter((i) => !due.includes(i));
  const far = all.far(list);
  const left = list.by ? daysTo(list.by, now) : null;
  const text = () => [`${list.name}: ${far.done} of ${far.total} done`, ...list.items.map((i) => {
    const [card, parts] = [lists.cards[idOf(i)], lists.parts[idOf(i)]];
    return `- ${i.key} ${card?.title ?? i.title}${card ? ` (${card.state.name}${parts?.total ? `, ${parts.done} of ${parts.total}` : ""})` : ""}`;
  })].join("\n");

  // Those that can be read here and are neither begun nor over.
  const begins = !favourites && !list.finishedMs && several?.(open.flatMap((i) => {
    const [account, card] = [accounts.find((a) => a.site === i.site), lists.cards[idOf(i)]];
    return account && card ? [{ account: account.id, card }] : [];
  }), false, list.name);

  const row = (i: Item, movable: boolean) => (
    <Row key={idOf(i)} item={i} list={list} movable={movable} deck={deck} accounts={accounts} sessions={sessions} now={now} go={go} work={work}
      noting={noting === idOf(i)} note={(on) => note(on ? idOf(i) : null)} order={rest} />
  );
  return (
    <section className="page scroll listed" data-notes={favourites || undefined} aria-label={list.name} ref={pane}>
      <header>
        {favourites ? <h2 className="title">{list.name}</h2> : <Name key={id} list={list} fresh={fresh} save={(name) => void all.save(list, { name })} />}
        <span className="grow" />
        {begins && <Button look="edged" onClick={begins.go}>{begins.word}</Button>}
        {list.items.length > 0 && !favourites && (
          <Button onClick={() => void navigator.clipboard?.writeText(text()).then(() => { copy(true); setTimeout(() => copy(false), 2000); }, () => {})}>{copied ? "Copied" : "Copy as text"}</Button>
        )}
        {!favourites && (list.finishedMs
          ? <Button look="edged" onClick={() => void all.save(list, { finished: false }).then(() => all.refresh())}>Take it up again</Button>
          : list.items.length ? <Button onClick={() => { void all.finish(list); go({ at: "overview" }); }}>Finish the plan</Button>
          : <Button onClick={() => { void all.remove(id); go({ at: "overview" }); }}>Remove</Button>)}
      </header>
      {!favourites && (
        <div className="listed-far">
          {far.total > 0 && <><span className="progress" aria-hidden="true"><span style={{ width: `${(100 * far.done) / far.total}%` }} /></span><span>{far.done} of {far.total} done</span></>}
          {list.finishedMs ? <span>Finished {new Date(list.finishedMs).toLocaleDateString("en", { day: "numeric", month: "long" })}</span> : <By key={list.by} list={list} save={(by) => void all.save(list, { by })} />}
          {left !== null && !list.finishedMs && <span className={left < 0 ? "due" : undefined}>{left < 0 ? `${-left} ${left === -1 ? "day" : "days"} late` : left === 0 ? "that is today" : `${left} ${left === 1 ? "day" : "days"} left`}</span>}
        </div>
      )}
      {!list.finishedMs && <AddIssue deck={deck} accounts={accounts} list={list} />}
      {lists.problem && <p className="bad" role="alert">{lists.problem} <Button onClick={() => void all.refresh()}>Try again</Button></p>}
      {open.length > 0 && <ul className="sheet listed-rows" aria-label={`In ${list.name}`}>{due.map((i) => row(i, false))}{rest.map((i) => row(i, !list.finishedMs))}</ul>}
      {!list.items.length && <p className="dim listed-none">{favourites
        ? "Nothing is here yet. Press the star of an issue anywhere, and it waits here until you get to it."
        : "Nothing is here yet. Look for an issue above, or tick some on the Work page and add them together."}</p>}
      {done.length > 0 && (
        <>
          <h3 className="listed-over"><span>Done</span>{favourites && <Button onClick={() => void all.take(id, done)}>Take them out</Button>}</h3>
          <ul className="sheet listed-rows" aria-label="Done">{done.map((i) => row(i, false))}</ul>
        </>
      )}
    </section>
  );
}

function Name({ list, fresh, save }: { list: List; fresh?: boolean; save: (name: string) => void }) {
  const [draft, write] = useState<string | null>(fresh ? list.name : null);
  const into = useRef<HTMLInputElement>(null);
  const writing = draft !== null;
  useEffect(() => { if (writing) into.current!.select(); }, [writing]);
  if (draft === null) return <h2 className="title"><button type="button" className="fact" title="Rename" onClick={() => write(list.name)}>{list.name}</button></h2>;
  const over = () => { if (draft.trim() && draft.trim() !== list.name) save(draft); write(null); };
  return (
    <input ref={into} className="field title" aria-label="Name of the plan" maxLength={120} value={draft} autoFocus onChange={(e) => write(e.target.value)} onBlur={over}
      onKeyDown={(e) => { if (e.key === "Enter") over(); if (e.key === "Escape") write(null); }} />
  );
}

/** The day it is to be done by. A half-typed one is no day yet, so it is kept once the person is done. */
function By({ list, save }: { list: List; save: (by: string | null) => void }) {
  const [asked, ask] = useState(false);
  const [day, write] = useState(list.by ?? "");
  if (!list.by && !asked) return <Button className="listed-by" onClick={() => ask(true)}>Set a date</Button>;
  return (
    <label>by <input type="date" className="field" aria-label="To be done by" value={day} autoFocus={asked} onChange={(e) => write(e.target.value)}
      onKeyDown={(e) => { if (e.key === "Enter") e.currentTarget.blur(); }} onBlur={() => { if (day !== (list.by ?? "")) save(day || null); else ask(false); }} /></label>
  );
}

function Row({ item, list, movable, deck, accounts, sessions, now, go, work, noting, note, order }: Props & {
  item: Item; list: List; movable: boolean; noting: boolean; note: (on: boolean) => void;
  /** Those it can be moved among. */
  order: Item[];
}) {
  const lists = useLists()!;
  const { all } = lists;
  const id = idOf(item);
  const [held, hold] = useState(false);
  const favourites = list.id === FAVOURITES;
  const account = accounts.find((a) => a.site === item.site);
  const card = lists.cards[id];
  const parts = lists.parts[id];
  const away = <Button className="square quiet" aria-label={`Take ${item.key} out of ${list.name}`} title="Take it out of this list" onClick={() => void all.take(list.id, [item])}><Icon name="close" /></Button>;
  if (!account || !card) {
    return (
      <li className="listed-lost">
        <span className="mono dim key">{shortKey(item.key)}</span>
        <span className="what"><span className="cut">{item.title}</span>
          <span className="dim">{!account ? `${item.site} is not connected on this machine.` : card === null ? "There is nothing there any more, or nothing this account may see." : "Reading it."}</span></span>
        {away}
      </li>
    );
  }
  const step = (by: number) => {
    const at = order.findIndex((i) => idOf(i) === id);
    const to = at + by;
    if (to < 0 || to >= order.length) return;
    all.place(list.id, item, by < 0 ? order[to] : order[to + 1] ?? null);
  };
  /** Carry it by the grip. It is put before the first row whose middle is below. */
  const press = (e: Pressed<HTMLElement>) => {
    if (e.button !== 0) return;
    e.preventDefault();
    const from = e.clientY;
    const sheet = e.currentTarget.closest(".listed-rows")!;
    let to: string | null | undefined;
    const rows = () => [...sheet.querySelectorAll<HTMLElement>(":scope > li[data-item]")];
    const mark = (on: string | null | undefined) => rows().forEach((r, n, a) => {
      r.toggleAttribute("data-before", r.dataset.item === on);
      r.toggleAttribute("data-after", on === null && n === a.length - 1);
    });
    const move = (e: PointerEvent) => {
      if (to === undefined && Math.abs(e.clientY - from) < SLIP) return;
      hold(true);
      const next = rows().find((r) => { const box = r.getBoundingClientRect(); return r.dataset.item !== id && e.clientY < box.top + box.height / 2; });
      to = next?.dataset.item ?? null;
      mark(to);
    };
    const over = () => {
      for (const [type, f] of [["pointermove", move], ["pointerup", up], ["pointercancel", over], ["keydown", key]] as const) window.removeEventListener(type, f as EventListener, true);
      mark(undefined);
      hold(false);
    };
    const up = () => { const was = to; over(); if (was !== undefined) all.place(list.id, item, order.find((i) => idOf(i) === was) ?? null); };
    const key = (e: KeyboardEvent) => { if (e.key === "Escape") { e.stopPropagation(); over(); } };
    for (const [type, f] of [["pointermove", move], ["pointerup", up], ["pointercancel", over], ["keydown", key]] as const) window.addEventListener(type, f as EventListener, true);
  };
  const runs = all.runs(item, sessions);
  const waits = favourites && !card.state.done ? (item.remind ? sayDay(item.remind, now) : lies(item, now)) : null;
  return (
    <li data-item={movable ? id : undefined} data-held={held || undefined}>
      <Outline deck={deck} account={account.id} site={account.site} cards={[card]} project="" counts={parts?.total ? { [card.key]: parts } : {}} kept={{ in: all.kept, at: `${list.id} ${id}` }} turn={0} label={card.key} bare
        show={(key) => go({ at: "work", issue: key, site: item.site, from: list.id })} work={work && ((c) => work(account.id, c))}
        beside={{
          before: movable
            ? <button type="button" className="listed-grip" aria-label={`Move ${item.key}, with the arrows up and down`} onPointerDown={press}
              onKeyDown={(e) => { const by = { ArrowUp: -1, ArrowDown: 1 }[e.key]; if (by) { e.preventDefault(); step(by); } }}><Icon name="grip" /></button>
            : <span className="listed-grip" />,
          under: item.note && <span className="cut">{item.note}</span>,
          facts: (
            <>
              {lists.told[id] && <span className="listed-told">{lists.told[id]}</span>}
              {waits && <span className={isDue(item, now) ? "listed-when due" : "listed-when dim"}>{waits}</span>}
              {runs.length > 0 && <span className="listed-runs">{runs.slice(0, 3).map((s) => (
                <button key={s.id} type="button" title={`${STATUS_WORD[s.status]}: ${s.title}`} aria-label={`Open ${s.title}`} onClick={() => go({ at: "session", id: s.id })}><Mark status={s.status} /></button>
              ))}{runs.length > 3 && <span className="dim">+{runs.length - 3}</span>}</span>}
            </>
          ),
          after: (
            <>
              {favourites && !card.state.done && <Button className="square quiet" aria-label={`Note and reminder of ${item.key}`} title="Note and reminder" aria-expanded={noting} onClick={() => note(!noting)}><Icon name="clock" /></Button>}
              {away}
            </>
          ),
        }} />
      {noting && <Note item={item} now={now} close={() => note(false)} save={(text, day) => void all.note(list.id, item, text, day).then((ok) => { if (ok) note(false); })} />}
    </li>
  );
}

function Note({ item, now, close, save }: { item: Item; now: number; close: () => void; save: (text: string, day: string | null) => void }) {
  const [text, write] = useState(item.note ?? "");
  const [day, pick] = useState(item.remind ?? "");
  const in_ = (days: number) => { const d = new Date(now + days * 86_400_000); return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`; };
  return (
    <form className="listed-note" onSubmit={(e) => { e.preventDefault(); save(text, day || null); }} onKeyDown={(e) => { if (e.key === "Escape") { e.stopPropagation(); close(); } }}>
      <input className="field" aria-label="Note" placeholder="A note to yourself" maxLength={500} autoFocus value={text} onChange={(e) => write(e.target.value)} />
      <span className="dim">Remind on</span>
      <input className="field" type="date" aria-label="Remind on" value={day} onChange={(e) => pick(e.target.value)} />
      <Button onClick={() => pick(in_(1))}>Tomorrow</Button>
      <Button onClick={() => pick(in_(7))}>In a week</Button>
      {day && <Button onClick={() => pick("")}>Never</Button>}
      <span className="grow" />
      <Button look="filled" type="submit">Save</Button>
    </form>
  );
}

/** Look for an issue and put it in the list, without leaving it. */
function AddIssue({ deck, accounts, list }: { deck: Deck; accounts: JiraAccount[]; list: List }) {
  const { all } = useLists()!;
  const [query, look] = useState("");
  const [found, set] = useState<{ site: string; card: JiraCard }[] | null>(null);
  const [problem, say] = useState<string | null>(null);
  const [at, stand] = useState(0);
  const typed = query.trim();
  const sites = accounts.map((a) => a.id).join(" ");
  useEffect(() => {
    set(null);
    say(null);
    stand(0);
    if (!typed) return;
    let left = false;
    const ask = setTimeout(() => {
      const named = issueIn(typed);
      const on = named?.site ? accounts.filter((a) => a.site === named.site) : accounts;
      if (!on.length) return say(`${named!.site} is not connected on this machine.`);
      Promise.all(on.map((a) => deck.findJira(a.id, named?.key ?? typed).then(({ cards }) => cards.map((card) => ({ site: a.site, card })))))
        .then((some) => { if (!left) set(some.flat().slice(0, 8)); }, (why) => { if (!left) say(messageOf(why)); });
    }, 300);
    return () => { left = true; clearTimeout(ask); };
    // The accounts by who they are, since the list of them is another every time.
  }, [deck, typed, sites]);
  const free = (found ?? []).filter((f) => !all.has(list.id, whereOf(f.site, f.card)));
  const add = (f: { site: string; card: JiraCard }) => { look(""); void all.put(list.id, f.site, [f.card]); };
  return (
    <div className="listed-add">
      <Icon name="plus" />
      <input role="combobox" aria-expanded={!!typed} aria-controls="listed-found" aria-label="Add an issue" placeholder="Add an issue: its key, a link or some words" value={query} onChange={(e) => look(e.target.value)}
        aria-activedescendant={free[at] ? `listed-${free[at].card.key}` : undefined}
        onKeyDown={(e) => {
          if (e.key === "Escape" && query) { e.stopPropagation(); look(""); }
          else if (e.key === "Enter" && free[at]) { e.preventDefault(); add(free[at]); }
          else if (e.key === "ArrowDown" || e.key === "ArrowUp") { e.preventDefault(); stand(Math.max(0, Math.min(free.length - 1, at + (e.key === "ArrowDown" ? 1 : -1)))); }
        }} />
      {typed && (
        <ul className="menu choices" id="listed-found" role="listbox" aria-label="Found">
          {problem ? <li className="bad" role="alert">{problem}</li> : !found ? <li className="dim">Looking.</li> : !found.length ? <li className="dim">Nothing with these words.</li>
            : found.map((f) => {
              const there = !free.includes(f);
              return (
                <li key={idOf(whereOf(f.site, f.card))} id={`listed-${f.card.key}`} role="option" aria-selected={free[at] === f} aria-disabled={there || undefined}>
                  <button type="button" tabIndex={-1} disabled={there} onClick={() => add(f)}>
                    <span className="mono dim">{f.card.key}</span><span className="cut grow">{f.card.title}</span><span className="dim">{there ? "Already here" : `${f.card.kind} · ${f.card.state.name}`}</span>
                  </button>
                </li>
              );
            })}
        </ul>
      )}
    </div>
  );
}

/** The plans that are over. */
export function FinishedPlans({ go }: { go: (to: Place) => void }) {
  const { lists, all } = useLists()!;
  const [sure, ask] = useState<string | null>(null);
  const over = lists.filter((l) => l.finishedMs).sort((a, b) => b.finishedMs! - a.finishedMs!);
  return (
    <section className="page scroll listed" aria-label="Finished plans">
      <header><h2 className="title">Finished plans</h2></header>
      {over.length ? (
        <ul className="sheet">
          {over.map((l) => (
            <li key={l.id} className="listed-was">
              <button type="button" className="line" onClick={() => go({ at: "list", id: l.id })}>
                <Icon name="checks" /><span className="name cut">{l.name}</span>
                <span className="dim">{l.items.length} {l.items.length === 1 ? "issue" : "issues"} · {new Date(l.finishedMs!).toLocaleDateString("en", { day: "numeric", month: "short", year: "numeric" })}</span>
              </button>
              {sure === l.id
                ? <span className="acts"><Button look="edged" onClick={() => { ask(null); void all.remove(l.id); }}>Remove it for good</Button><Button onClick={() => ask(null)}>Keep it</Button></span>
                : <Button className="square quiet" aria-label={`Remove ${l.name}`} title="Remove" onClick={() => ask(l.id)}><Icon name="bin" /></Button>}
            </li>
          ))}
        </ul>
      ) : <p className="dim">There are none.</p>}
    </section>
  );
}
