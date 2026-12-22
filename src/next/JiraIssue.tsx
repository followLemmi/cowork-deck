/** One issue of Jira, beside the board it was opened from. */
import { useCallback, useEffect, useRef, useState } from "react";
import { sizeOf } from "./attach";
import type { Deck } from "./deck";
import { messageOf } from "./host";
import { timeOf, type JiraCard, type OpenedIssue } from "./jira-board";
import { Link, Markdown } from "./Markdown";
import { ago } from "./model";
import { Button, Icon } from "./parts";

export function JiraIssue({ deck, account, id, now, show, changed }: {
  deck: Deck;
  account: string;
  id: string;
  now: number;
  /** Open another, or none. */
  show: (key: string | null) => void;
  /** Something of it is not as it was. */
  changed: () => void;
}) {
  const [issue, set] = useState<OpenedIssue | null>(null);
  const [problem, say] = useState<string | null>(null);
  const [text, write] = useState("");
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
  const row = (c: JiraCard) => (
    <li key={c.key}>
      <button type="button" className="jira-row" onClick={() => show(c.key)}><span className="mono dim">{c.key}</span><span className="cut">{c.title}</span><span className="dim">{c.state.name}</span></button>
    </li>
  );
  const card = issue?.card;
  return (
    <aside className="jira-issue scroll" aria-label={id} tabIndex={-1} ref={pane} onKeyDown={(e) => { if (e.key === "Escape") show(null); }}>
      <header>
        <span className="mono dim">{card ? <Link to={card.url}>{id}</Link> : id}</span>
        <Button className="square" aria-label="Close" onClick={() => show(null)}><Icon name="close" /></Button>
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
          </div>
          <dl className="facts sheet">
            <div><dt>Assigned to</dt><dd>{card.assignee?.name ?? "Nobody"}</dd></div>
            {card.parent && <div><dt>Part of</dt><dd><button type="button" className="jira-link" onClick={() => show(card.parent!.key)}>{card.parent.key} {card.parent.title}</button></dd></div>}
            {card.labels.length > 0 && <div><dt>Labels</dt><dd>{card.labels.join(", ")}</dd></div>}
            <div><dt>Reported</dt><dd>{issue.by || "Unknown"}, {when(issue.created)}</dd></div>
          </dl>
          {issue.body ? <div className="md"><Markdown text={issue.body} /></div> : <p className="dim">It has no description.</p>}
          {issue.subtasks.length > 0 && <section><h3>Subtasks</h3><ul className="sheet">{issue.subtasks.map(row)}</ul></section>}
          {issue.attachments.length > 0 && (
            <section>
              <h3>Attachments</h3>
              <ul className="jira-files">{issue.attachments.map((a) => <li key={a.id}><Link to={a.url}>{a.name}</Link> <span className="dim">{sizeOf(a.size)}</span></li>)}</ul>
            </section>
          )}
          <section>
            <h3>Comments</h3>
            {issue.earlier > 0 && <p className="dim">{issue.earlier} older {issue.earlier === 1 ? "one is" : "ones are"} in <Link to={card.url}>Jira</Link>.</p>}
            {issue.comments.map((c) => (
              <article key={c.id}><p className="dim"><strong>{c.by}</strong> {when(c.at)}</p><div className="md"><Markdown text={c.body} /></div></article>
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
    </aside>
  );
}
