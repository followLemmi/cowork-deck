/** What to look for, one condition to a button, with everything the site has to choose from. */
import { useEffect, useMemo, useState } from "react";
import type { Deck } from "./deck";
import { Drop } from "./Drop";
import { messageOf } from "./host";
import { acts, COMMON, first, ME, NOTHING, OPS, toJql, type Choice, type Cond, type Op, type Query, type Saved, type Sieve } from "./jira-filter";
import { Button, Icon } from "./parts";

const ORDERS = [
  ["updated DESC", "Changed last"], ["created DESC", "Newest"], ["created ASC", "Oldest"], ["priority DESC", "Most important"], ["duedate ASC", "Due first"], ["key ASC", "By key"],
];

function Choices({ deck, account, cond, change, seen }: { deck: Deck; account: string; cond: Cond; change: (to: Cond) => void; seen: Choice[] }) {
  const [typed, type] = useState("");
  const [found, set] = useState<Choice[]>([]);
  const [problem, say] = useState<string | null>(null);
  const { ask, people } = cond.by;
  useEffect(() => {
    let left = false;
    const wait = setTimeout(() => {
      deck.jiraChoices(account, ask, typed).then((all) => { if (!left) { set(all); say(null); } }, (why) => { if (!left) say(messageOf(why)); });
    }, typed ? 250 : 0);
    return () => { left = true; clearTimeout(wait); };
  }, [deck, account, ask, typed]);
  const near = (c: Choice) => c.name.toLowerCase().includes(typed.trim().toLowerCase());
  // What is chosen is first and what is on the screen next, or a long list hides both.
  const [top] = useState(cond.values);
  const offered = [...new Map([...(people ? [ME] : []), ...top, ...seen].filter(near).concat(found).map((c) => [c.value.toLowerCase(), c])).values()];
  const on = (c: Choice) => cond.values.some((v) => v.value === c.value);
  return (
    <>
      <input className="field" autoFocus aria-label={`Find in ${cond.by.name}`} placeholder="Find" value={typed} onChange={(e) => type(e.target.value)} />
      {problem && <p className="bad" role="alert">{problem}</p>}
      <ul className="choices scroll">
        {offered.map((c) => (
          <li key={c.value}><label><input type="checkbox" checked={on(c)} onChange={() => change({ ...cond, values: on(c) ? cond.values.filter((v) => v.value !== c.value) : [...cond.values, c] })} /><span className="cut">{c.name}</span></label></li>
        ))}
        {!offered.length && !problem && <li className="dim">Nothing by this name.</li>}
      </ul>
    </>
  );
}

function sayOf(cond: Cond): string {
  const word = OPS[cond.by.kind].find(([op]) => op === cond.op)![1];
  if (cond.op === "empty" || cond.op === "filled") return `${cond.by.name} ${word}`;
  if (!cond.values.length) return cond.by.name;
  const [one, ...more] = cond.values;
  return `${cond.by.name}${cond.op === "in" || cond.op === "is" ? ":" : ` ${word}`} ${one.name}${more.length ? ` +${more.length}` : ""}`;
}

function One({ deck, account, cond, change, seen, drop, fresh }: {
  deck: Deck; account: string; cond: Cond; change: (to: Cond) => void; seen: Choice[]; drop?: () => void; fresh?: boolean;
}) {
  const [open, set] = useState(!!fresh);
  const [text, write] = useState(cond.values[0]?.value ?? "");
  const bare = cond.op === "empty" || cond.op === "filled";
  const input = { date: "date", number: "number" }[cond.by.kind as string] ?? "text";
  const take = (value: string) => { write(value); if (input === "date") change({ ...cond, values: value ? [{ value, name: value }] : [] }); };
  const done = () => { change({ ...cond, values: text.trim() ? [{ value: text.trim(), name: text.trim() }] : [] }); set(false); };
  return (
    <Drop look={<span className="cut">{sayOf(cond)}</span>} label={cond.by.name} open={open} set={set} edge={acts(cond)}>
      <span className="jira-pick" data-set>
        <select aria-label={`How ${cond.by.name} is compared`} value={cond.op} onChange={(e) => change({ ...cond, op: e.target.value as Op })}>{OPS[cond.by.kind].map(([op, word]) => <option key={op} value={op}>{word}</option>)}</select>
        <Icon name="chevron" />
      </span>
      {!bare && (cond.by.kind === "pick"
        ? <Choices deck={deck} account={account} cond={cond} change={change} seen={seen} />
        : (
          <form className="row-of" onSubmit={(e) => { e.preventDefault(); done(); }}>
            <input className="field" type={input} step="any" autoFocus aria-label={cond.by.name} value={text} onChange={(e) => take(e.target.value)} />
            {input !== "date" && <Button look="edged" type="submit">Apply</Button>}
          </form>
        ))}
      <div className="ends">
        {acts(cond) && <Button onClick={() => { write(""); change(first(cond.by)); }}>Clear</Button>}
        {drop && <Button onClick={drop}>Remove</Button>}
      </div>
    </Drop>
  );
}

export function Filters({ deck, account, project, query, set, seen }: {
  deck: Deck; account: string; project: string; query: Query; set: (to: Query) => void;
  /** Values of the common ones that are in sight, by what JQL calls the field. */
  seen: Record<string, Choice[]>;
}) {
  const [all, setAll] = useState<Sieve[] | null>(null);
  const [saved, setSaved] = useState<Saved[]>([]);
  const [adding, add] = useState(false);
  const [named, name] = useState("");
  const [problem, say] = useState<string | null>(null);
  const [fresh, open] = useState<string | null>(null);
  const [text, write] = useState(query.jql ?? "");
  useEffect(() => { write(query.jql ?? ""); }, [query.jql]);
  useEffect(() => {
    let left = false;
    deck.jiraFilters(account).then((some) => { if (!left) setSaved(some); }, () => {});
    return () => { left = true; };
  }, [deck, account]);
  useEffect(() => {
    if (!adding || all) return;
    let left = false;
    deck.jiraFields(account).then((some) => { if (!left) setAll(some); }, (why) => { if (!left) say(messageOf(why)); });
    return () => { left = true; };
  }, [deck, account, adding, all]);

  const of = (by: Sieve) => query.conds.find((c) => c.by.jql === by.jql);
  const change = (to: Cond) => set({ ...query, conds: of(to.by) ? query.conds.map((c) => (c.by.jql === to.by.jql ? to : c)) : [...query.conds, to] });
  const extra = query.conds.filter((c) => !COMMON.some((s) => s.jql === c.by.jql));
  const offered = useMemo(() => (all ?? []).filter((s) => s.name.toLowerCase().includes(named.trim().toLowerCase()) && !COMMON.some((c) => c.jql === s.jql) && !query.conds.some((c) => c.by.jql === s.jql)), [all, named, query.conds]);
  const picked = saved.find((f) => f.jql === query.jql);

  const keep = saved.length > 0 && (
    <span className="jira-pick" data-set={picked ? true : undefined}>
      <select aria-label="Saved filter" value={picked?.id ?? ""} onChange={(e) => {
        const f = saved.find((f) => f.id === e.target.value);
        set(f ? { ...query, jql: f.jql } : { ...query, jql: undefined });
      }}>
        <option value="">Saved filters</option>
        {saved.map((f) => <option key={f.id} value={f.id}>{f.name}</option>)}
      </select>
      <Icon name="chevron" />
    </span>
  );
  if (query.jql !== undefined) {
    return (
      <form className="jira-bar" onSubmit={(e) => { e.preventDefault(); set({ ...query, jql: text }); }}>
        <input className="field mono jql" aria-label="JQL" spellCheck={false} autoComplete="off" value={text} onChange={(e) => write(e.target.value)} />
        <Button look="edged" type="submit" disabled={!text.trim()}>Search</Button>
        {keep}
        <Button onClick={() => set({ ...query, jql: undefined })}>Back to filters</Button>
      </form>
    );
  }
  return (
    <div className="jira-bar">
      <span className="jira-pick" data-set>
        <select aria-label="Which" value={query.done ? "all" : ""} onChange={(e) => set({ ...query, done: e.target.value === "all" })}>
          <option value="">Not done</option>
          <option value="all">Done too</option>
        </select>
        <Icon name="chevron" />
      </span>
      {COMMON.map((by) => <One key={by.jql} deck={deck} account={account} cond={of(by) ?? first(by)} change={change} seen={seen[by.jql] ?? []} />)}
      {extra.map((c) => (
        <One key={c.by.jql} deck={deck} account={account} cond={c} change={change} seen={[]} fresh={fresh === c.by.jql} drop={() => set({ ...query, conds: query.conds.filter((o) => o !== c) })} />
      ))}
      <Drop look="More" label="Another field" open={adding} set={(on) => { add(on); name(""); }}>
        <input className="field" autoFocus aria-label="Find a field" placeholder="Find a field" value={named} onChange={(e) => name(e.target.value)} />
        {problem && <p className="bad" role="alert">{problem}</p>}
        <ul className="choices scroll">
          {offered.map((s) => <li key={s.jql}><button type="button" className="cut" onClick={() => { open(s.jql); change(first(s)); add(false); name(""); }}>{s.name}</button></li>)}
          {!offered.length && !problem && <li className="dim">{all ? "No field by this name." : "Reading them."}</li>}
        </ul>
      </Drop>
      {(query.conds.some(acts) || extra.length > 0) && <Button onClick={() => set({ ...NOTHING, done: query.done, sort: query.sort })}>Clear all</Button>}
      <span className="tail">
      {keep}
      <Button onClick={() => set({ ...query, jql: toJql(project, query) })}>JQL</Button>
      <span className="jira-pick" data-set>
        <select aria-label="Order" value={query.sort} onChange={(e) => set({ ...query, sort: e.target.value })}>{ORDERS.map(([v, n]) => <option key={v} value={v}>{n}</option>)}</select>
        <Icon name="chevron" />
      </span>
      </span>
    </div>
  );
}
