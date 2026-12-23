/** One issue of Jira, as a page over the one it was opened from. */
import { Face } from "./Face";
import { useCallback, useEffect, useRef, useState } from "react";
import { Thumb } from "./Attachments";
import { sizeOf } from "./attach";
import type { Deck } from "./deck";
import { messageOf } from "./host";
import { timeOf, type JiraCard, type OpenedIssue, type JiraPerson } from "./jira-board";
import { Link, Markdown } from "./Markdown";
import { ago } from "./model";
import { Outline } from "./Outline";
import { Button, Icon } from "./parts";

export function JiraIssue({ deck, account, id, now, show, back, turn, changed, work }: {
  deck: Deck;
  account: string;
  id: string;
  now: number;
  /** Open another from this one. */
  show: (key: string) => void;
  /** Where it was opened from. */
  back: { to: string; go: () => void };
  turn: number;
  /** Something of it is not as it was. */
  changed: () => void;
  /** Begin the work of it, or go to what was begun. */
  work?: (card: JiraCard) => { word: string; go: () => void };
}) {
  const [issue, set] = useState<OpenedIssue | null>(null);
  const [problem, say] = useState<string | null>(null);
  const [text, write] = useState("");
  const [parts, setParts] = useState<JiraCard[]>([]);
  const [busy, setBusy] = useState(false);
  const pane = useRef<HTMLElement>(null);
  const gone = useRef(false);
  useEffect(() => { gone.current = false; return () => { gone.current = true; }; }, []);
  const read = useCallback(async () => {
    try {
      const opened = await deck.openJiraIssue(account, id);
      if (!gone.current) set(opened);
    } catch (why) {
      if (!gone.current) say(messageOf(why));
    }
  }, [deck, account, id]);
  useEffect(() => { void read(); }, [read]);
  useEffect(() => { pane.current?.focus(); }, []);
  useEffect(() => {
    let left = false;
    // It can be read without them, and they are often in a project this account may not see.
    deck.jiraParts(account, id).then((all) => { if (!left) setParts(all.cards); }, () => {});
    return () => { left = true; };
  }, [deck, account, id, turn]);

  const does = async (f: () => Promise<unknown>) => {
    setBusy(true);
    say(null);
    try {
      await f();
      changed();
      await read();
      return true;
    } catch (why) {
      say(messageOf(why));
      return false;
    } finally {
      setBusy(false);
    }
  };
  const when = (at: string) => {
    const ms = timeOf(at);
    const since = ago(ms, now);
    const said = since === "just now" ? since : `${since} ago`;
    return Number.isNaN(ms) ? "" : <time dateTime={at} title={new Date(ms).toLocaleString()}>{said}</time>;
  };
  const card = issue?.card;
  const begin = card && work?.(card);
  return (
    <section className="jira-issue scroll" aria-label={id} tabIndex={-1} ref={pane} onKeyDown={(e) => { if (e.key === "Escape" && !text) back.go(); }}>
      <header>
        <Button className="back" onClick={back.go}><Icon name="chevron" />{back.to}</Button>
        <span className="mono dim">{card ? <Link to={card.url}>{id}</Link> : id}</span>
      </header>
      {!card && !problem && <p className="dim" role="status">Reading it.</p>}
      {card && (
        <>
          <h2 className="title">{card.title}</h2>
          <div className="jira-state">
            <span className="jira-pick" data-set>
              <select aria-label="State" value="" disabled={busy || !issue.moves.length} onChange={(e) => void does(() => deck.moveJira(account, id, e.target.value))}>
                <option value="">{card.state.name}</option>
                {issue.moves.filter((m) => m.to.id !== card.state.id).map((m) => <option key={m.id} value={m.id}>{m.to.name}</option>)}
              </select>
              <Icon name="chevron" />
            </span>
            <span className="dim">{[card.kind, card.priority].filter(Boolean).join(" · ")}</span>
            {begin && <Button look="filled" onClick={begin.go}>{begin.word}</Button>}
          </div>
          <dl className="facts sheet">
            <div><dt>Assigned to</dt><dd><Assignee deck={deck} account={account} card={card} busy={busy} give={(to) => void does(() => deck.assignJira(account, id, to))} /></dd></div>
            {card.parent && <div><dt>Part of</dt><dd><button type="button" className="jira-link" onClick={() => show(card.parent!.key)}>{card.parent.key} {card.parent.title}</button></dd></div>}
            {card.labels.length > 0 && <div><dt>Labels</dt><dd>{card.labels.join(", ")}</dd></div>}
            <div><dt>Reported</dt><dd>{issue.by || "Unknown"}, {when(issue.created)}</dd></div>
          </dl>
          {issue.body ? <div className="md"><Markdown text={issue.body} /></div> : <p className="dim">It has no description.</p>}
          {parts.length > 0 && (
            <section>
              <h3>Parts <span className="dim">{parts.filter((p) => p.state.done).length} of {parts.length} done</span></h3>
              <Outline deck={deck} account={account} cards={parts.map((p) => ({ ...p, parent: undefined }))} project={card.project} turn={turn} show={show} work={work} label={`Parts of ${id}`} />
            </section>
          )}
          {issue.links.length > 0 && (
            <section>
              <h3>Linked</h3>
              <ul className="sheet">
                {issue.links.map(({ how, card: c }) => (
                  <li key={how + c.key}>
                    <button type="button" className="jira-row" onClick={() => show(c.key)}><span className="dim">{how} <span className="mono">{c.key}</span></span><span className="cut">{c.title}</span><span className="dim">{c.state.name}</span></button>
                  </li>
                ))}
              </ul>
            </section>
          )}
          {issue.attachments.length > 0 && (
            <section>
              <h3>Attachments</h3>
              <div className="jira-thumbs">
                {issue.attachments.filter((a) => a.picture).map((a) => <Shown key={a.id} deck={deck} account={account} id={a.id} name={a.name} />)}
              </div>
              <ul className="jira-files">{issue.attachments.map((a) => <li key={a.id}><Link to={a.url}>{a.name}</Link> <span className="dim">{sizeOf(a.size)}</span></li>)}</ul>
            </section>
          )}
          <section>
            <h3>Comments</h3>
            {issue.earlier > 0 && <p className="dim">{issue.earlier} older {issue.earlier === 1 ? "one is" : "ones are"} in <Link to={card.url}>Jira</Link>.</p>}
            {issue.comments.map((c) => (
              <article key={c.id}><p className="dim by"><Face deck={deck} name={c.by} picture={c.picture} /><strong>{c.by}</strong> {when(c.at)}</p><div className="md"><Markdown text={c.body} /></div></article>
            ))}
            <form onSubmit={(e) => { e.preventDefault(); if (text.trim() && !busy) void does(() => deck.commentJira(account, id, text)).then((ok) => { if (ok) write(""); }); }}>
              <textarea aria-label="Comment" rows={3} placeholder="Write a comment" value={text} onChange={(e) => write(e.target.value)}
                onKeyDown={(e) => { if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) e.currentTarget.form!.requestSubmit(); }} />
              <Button look="edged" type="submit" disabled={busy || !text.trim()}>Comment</Button>
            </form>
          </section>
        </>
      )}
      {problem && <p className="bad" role="alert">{problem}</p>}
    </section>
  );
}

function Shown({ deck, account, id, name }: { deck: Deck; account: string; id: string; name: string }) {
  const get = useCallback(() => deck.jiraPicture(account, id), [deck, account, id]);
  // Its name with a link is below in any case.
  return <Thumb name={name} get={get} instead={null} />;
}

/** As many people as the core gives at once. Past that they are looked for by name. */
const OFFERED = 50;

function Assignee({ deck, account, card, busy, give }: { deck: Deck; account: string; card: JiraCard; busy: boolean; give: (to: string | null) => void }) {
  const [people, set] = useState<JiraPerson[]>([]);
  const [query, look] = useState("");
  const many = useRef(false);
  useEffect(() => {
    let left = false;
    const ask = setTimeout(() => {
      // Without them it still says who has it.
      deck.jiraPeople(account, card.key, query).then((all) => {
        if (left) return;
        if (!query) many.current = all.length >= OFFERED;
        set(all);
      }, () => {});
    }, query ? 300 : 0);
    return () => { left = true; clearTimeout(ask); };
  }, [deck, account, card.key, query]);
  const now = card.assignee;
  return (
    <span className="jira-assignee">
      {now && <Face deck={deck} name={now.name} picture={now.picture} />}
      <span className="jira-pick" data-set>
        <select aria-label="Assignee" value={now?.id ?? ""} disabled={busy} onChange={(e) => give(e.target.value || null)}>
          <option value="">Nobody</option>
          {now && !people.some((p) => p.id === now.id) && <option value={now.id}>{now.name}</option>}
          {people.map((p) => <option key={p.id} value={p.id}>{p.name}</option>)}
        </select>
        <Icon name="chevron" />
      </span>
      {many.current && <input className="field" aria-label="Find a person" placeholder="Find a person" value={query} onChange={(e) => look(e.target.value)} />}
    </span>
  );
}

/** What an issue is made of before it is one. */
export function JiraNew({ deck, account, project, sprint, close, made }: {
  deck: Deck;
  account: string;
  project: string;
  /** The one that is looked at, which it goes into. */
  sprint: { id: number; name: string } | null;
  close: () => void;
  made: (key: string, astray?: string) => void;
}) {
  const [kinds, set] = useState<string[] | null>(null);
  const [kind, choose] = useState("");
  const [title, name] = useState("");
  const [body, write] = useState("");
  const [busy, setBusy] = useState(false);
  const [problem, say] = useState<string | null>(null);
  useEffect(() => {
    let left = false;
    deck.jiraKinds(account, project).then((all) => {
      if (left) return;
      set(all);
      choose(all.find((k) => k.toLowerCase() === "task") ?? all[0] ?? "");
      if (!all.length) say(`You may not create issues in ${project}.`);
    }, (why) => { if (!left) say(messageOf(why)); });
    return () => { left = true; };
  }, [deck, account, project]);
  const make = async () => {
    setBusy(true);
    say(null);
    try {
      const { key, astray } = await deck.makeJira(account, project, { kind, title, body, sprint: sprint?.id });
      made(key, astray);
    } catch (why) {
      say(messageOf(why));
      setBusy(false);
    }
  };
  return (
    <section className="jira-issue scroll" aria-label="New issue" onKeyDown={(e) => { if (e.key === "Escape" && !title && !body) close(); }}>
      <header>
        <Button className="back" onClick={close}><Icon name="chevron" />Back</Button>
        <span className="dim">{project}{sprint && `, ${sprint.name}`}</span>
      </header>
      <h2 className="title">New issue</h2>
      <form className="jira-new" onSubmit={(e) => { e.preventDefault(); if (title.trim() && kind && !busy) void make(); }}>
        <span className="jira-pick" data-set>
          <select aria-label="Type of the issue" value={kind} disabled={!kinds?.length} onChange={(e) => choose(e.target.value)}>{kinds?.map((k) => <option key={k}>{k}</option>)}</select>
          <Icon name="chevron" />
        </span>
        <input className="field" aria-label="Title" placeholder="What is to be done?" autoFocus value={title} maxLength={255} onChange={(e) => name(e.target.value)} />
        <textarea aria-label="Description" rows={8} placeholder="Describe it. Markdown works." value={body} onChange={(e) => write(e.target.value)} />
        {problem && <p className="bad" role="alert">{problem}</p>}
        <Button look="filled" type="submit" disabled={busy || !title.trim() || !kind}>{busy ? "Creating" : "Create"}</Button>
      </form>
    </section>
  );
}
