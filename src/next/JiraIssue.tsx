/** One issue of Jira, as a page over the one it was opened from. */
import { Face } from "./Face";
import { useCallback, useEffect, useRef, useState } from "react";
import { Comment, Files, History, Links, Time, useFiles } from "./Around";
import type { Deck } from "./deck";
import { Star, ToPlan } from "./Listed";
import { useLists } from "./lists";
import { isMilestone, longKey, shortKey, trackerOf } from "./github";
import { messageOf } from "./host";
import { FieldInput, type Whose } from "./FieldInput";
import { timeOf, type JiraCard, type JiraMove, type OpenedIssue } from "./jira-board";
import { givenOf, isEmpty, sayField, type FieldValue, type JiraField } from "./jira-fields";
import { Described } from "./Described";
import { Link, Markdown } from "./Markdown";
import { useDrop } from "./drop-files";
import { ago, type JiraAccount } from "./model";
import { MoveForm } from "./MoveForm";
import { Outline } from "./Outline";
import { Button, Icon } from "./parts";

export function JiraIssue({ called, deck, account, id, now, show, back, turn, changed, work, several, add }: {
  /** Told its title once it is read, and when that is another. */
  called?: (title: string) => void;
  deck: Deck;
  account: JiraAccount;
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
  /** Choose some of these to start together, if there are any to start. */
  several?: (cards: JiraCard[], of: string) => { word: string; go: () => void } | null;
  /** Make a part of it. */
  add: (card: JiraCard) => void;
}) {
  const at = account.id;
  const [fields, setFields] = useState<JiraField[] | null>(null);
  /** What is being written in the place of the title and the description. */
  const [draft, redraft] = useState<{ title: string; body: string } | null>(null);
  const [way, take] = useState<JiraMove | null>(null);
  const [all, unfold] = useState(false);
  const [issue, set] = useState<OpenedIssue | null>(null);
  const [problem, say] = useState<string | null>(null);
  const [text, write] = useState("");
  const [parts, setParts] = useState<JiraCard[]>([]);
  /** How many, once that is known. */
  const [total, count] = useState<number>();
  /** There are parts that were not read. */
  const [more, cut] = useState(false);
  const [busy, setBusy] = useState(false);
  const pane = useRef<HTMLElement>(null);
  const gone = useRef(false);
  useEffect(() => { gone.current = false; return () => { gone.current = true; }; }, []);
  const read = useCallback(async () => {
    try {
      const opened = await deck.openJiraIssue(at, id);
      if (gone.current) return;
      set(opened);
      // Without them it is read all the same, and is not changed.
      const fields = await deck.jiraIssueFields(at, id).catch(() => []);
      if (!gone.current) setFields(fields);
    } catch (why) {
      if (!gone.current) say(messageOf(why));
    }
  }, [deck, at, id]);
  useEffect(() => { void read(); }, [read]);
  useEffect(() => { pane.current?.focus(); }, []);
  useEffect(() => {
    let left = false;
    // It can be read without them, and they are often in a project this account may not see.
    deck.jiraParts(at, id).then((all) => { if (!left) { setParts(all.cards); count(all.cards.length); cut(all.more); } }, () => {});
    return () => { left = true; };
  }, [deck, at, id, turn]);

  // What is looked at is no news in the lists it is in.
  const lists = useLists()?.all;
  const shown = issue?.card;
  useEffect(() => { if (shown) lists?.saw(account.site, shown, total); }, [lists, account.site, shown, total]);

  useEffect(() => { if (shown) called?.(shown.title); }, [shown?.title]);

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
  const beside = issue && { deck, account: at, id, issue, busy, does, when };
  const files = useFiles({ deck, account: at, id, does });
  const over = useDrop(card && !issue?.lacks?.includes("files") ? files.drop : null);
  const begin = card && work?.(card);
  const begins = card && several?.(parts, card.title);
  const whose: Whose | null = card ? { deck, account, project: card.project, of: id } : null;
  const field = (name: string) => fields?.find((f) => f.id === name);
  const save = (f: JiraField, to: FieldValue) => does(() => deck.editJira(at, id, [givenOf(f, to)]));
  const [title, body] = [field("summary"), field("description")];
  const own = ["summary", "description", "assignee", "assignees", "parent"];
  const tracker = trackerOf(at);
  const has = (what: string) => !issue?.lacks?.includes(what);
  const all_ = field("assignees");
  // Said and never done by itself: that all of it is there is for a person to say.
  const complete = !!card && !card.state.done && !!total && !more && parts.every((p) => p.state.done);
  const move = (to: JiraMove) => { if (to.needs?.length) take(to); else void does(() => deck.moveJira(at, id, to.id)); };
  const facts = (fields ?? []).filter((f) => !own.includes(f.id) && f.kind !== "other" && (f.kind !== "text" || !f.rough || !isEmpty(f.value)));
  const [full, empty] = [facts.filter((f) => !isEmpty(f.value)), facts.filter((f) => isEmpty(f.value))];
  const up = field("parent");
  const [who, whom] = [field("assignee"), card?.assignee ?? null];
  const rewrite = async () => {
    const changes = [
      ...(title && draft!.title.trim() !== card!.title ? [givenOf(title, draft!.title.trim())] : []),
      ...(body && !body.rough && draft!.body !== issue!.body ? [givenOf(body, draft!.body)] : []),
    ];
    if (!changes.length || await does(() => deck.editJira(at, id, changes))) redraft(null);
  };
  return (
    <section className="jira-issue scroll" data-over={over || undefined} aria-label={id} tabIndex={-1} ref={pane} onKeyDown={(e) => { if (e.key === "Escape" && !text && !draft) back.go(); }}>
      <header>
        <Button className="back" onClick={back.go}><Icon name="chevron" />{back.to}</Button>
        <span className="mono dim">{card ? <Link to={card.url}>{longKey(id)}</Link> : longKey(id)}</span>
      </header>
      {!card && !problem && <p className="dim" role="status">Reading it.</p>}
      {card && whose && (
        <>
          {draft && title
            ? <input className="field title" aria-label="Title" autoFocus maxLength={255} disabled={busy} value={draft.title} onChange={(e) => redraft({ ...draft, title: e.target.value })} onKeyDown={(e) => { if (e.key === "Enter") { e.preventDefault(); void rewrite(); } }} />
            : <h2 className="title">{card.title}</h2>}
          <div className="jira-state">
            <span className="jira-pick" data-set>
              <select aria-label="State" value="" disabled={busy || !issue.moves.length} onChange={(e) => move(issue.moves.find((m) => m.id === e.target.value)!)}>
                <option value="">{card.state.name}</option>
                {issue.moves.filter((m) => m.to.id !== card.state.id).map((m) => <option key={m.id} value={m.id}>{m.to.name}</option>)}
              </select>
              <Icon name="chevron" />
            </span>
            <span className="dim">{[!field("issuetype") && card.kind, !full.length && card.priority].filter(Boolean).join(" · ")}</span>
            <span className="grow" />
            {title && !draft && <Button onClick={() => redraft({ title: card.title, body: issue.body })}>Edit</Button>}
            {has("watch") && <Button aria-pressed={issue.watched} title={issue.watched ? `${tracker} tells you of what happens to it` : `Be told by ${tracker} of what happens to it`} disabled={busy} onClick={() => void does(() => deck.watchJira(at, id, !issue.watched))}>{issue.watched ? "Watching" : "Watch"}</Button>}
            <Star site={account.site} card={card} />
            <ToPlan site={account.site} cards={[card]} />
            <Button onClick={() => add(card)}>Add a part</Button>
            {begin && <Button look="filled" onClick={begin.go}>{begin.word}</Button>}
          </div>
          {complete && !way && (
            <p className="jira-through" role="note">
              <Icon name="tick" /><span>{parts.length === 1 ? "Its one part is done." : `All ${parts.length} parts are done.`}</span>
              {issue.moves.filter((m) => m.to.done).map((m) => <Button key={m.id} look="edged" disabled={busy} onClick={() => move(m)}>Move to {m.to.name}</Button>)}
            </p>
          )}
          {way && <MoveForm key={way.id} whose={whose} way={way} busy={busy} leave={() => take(null)} go={(given) => void does(() => deck.moveJira(at, id, way.id, given)).then((ok) => { if (ok) take(null); })} />}
          {/* Said here, since what was pressed is here and the end of the page is not. */}
          {problem && <p className="bad" role="alert">{problem}</p>}
          <dl className="facts sheet">
            {all_ ? <Row whose={whose} field={all_} busy={busy} save={save} /> : !isMilestone(id) && <div><dt>Assignee</dt><dd>{who
              ? <FieldInput whose={whose} plain field={{ ...who, required: false }} value={whom} change={() => {}} disabled={busy} settle={(to) => void does(() => deck.assignJira(at, id, (to as { id: string } | null)?.id ?? null))} />
              : whom ? <span className="by"><Face deck={deck} name={whom.name} picture={whom.picture} />{whom.name}</span> : "Nobody"}</dd></div>}
            {(card.parent || up) && (
              <div><dt>Part of</dt><dd className="jira-parent">
                {card.parent && <button type="button" className="jira-link" onClick={() => show(card.parent!.key)}>{shortKey(card.parent.key)} {card.parent.title}</button>}
                {up && <Fact key={card.parent?.key} whose={whose} field={{ ...up, name: "Part of", value: null }} busy={busy} save={save} said={card.parent && "Change"} drop={card.parent && !up.required ? () => void save(up, null) : undefined} />}
              </dd></div>
            )}
            {full.map((f) => <Row key={f.id} whose={whose} field={f} busy={busy} save={save} />)}
            {!fields?.length && card.labels.length > 0 && <div><dt>Labels</dt><dd>{card.labels.join(", ")}</dd></div>}
            {all && empty.map((f) => <Row key={f.id} whose={whose} field={f} busy={busy} save={save} />)}
            <div><dt>Reported</dt><dd>{issue.by || "Unknown"}, {when(issue.created)}</dd></div>
            {empty.length > 0 && <button type="button" className="jira-empty dim" aria-expanded={all} onClick={() => unfold(!all)}>{all ? "Hide empty fields" : `Show empty fields (${empty.length})`}</button>}
          </dl>
          {draft
            ? (
              <form className="jira-draft" onSubmit={(e) => { e.preventDefault(); if (draft.title.trim() && !busy) void rewrite(); }}>
                {body && !body.rough && <textarea aria-label="Description" rows={12} placeholder="Describe it. Markdown works." disabled={busy} value={draft.body} onChange={(e) => redraft({ ...draft, body: e.target.value })} />}
                {body?.rough && <><p className="dim">The description has things in it that would be lost here, like a table, a picture or somebody's name. <Link to={card.url}>Change it in {tracker}</Link>.</p><div className="md"><Markdown text={issue.body} /></div></>}
                <div className="ends"><Button onClick={() => redraft(null)}>Cancel</Button><Button look="filled" type="submit" disabled={busy || !draft.title.trim()}>Save</Button></div>
              </form>
            )
            : issue.body ? <Described text={issue.body} html={tracker === "GitHub"} /> : <p className="dim">It has no description.</p>}
          {parts.length > 0 && (
            <section>
              <h3>Parts <span className="dim">{parts.filter((p) => p.state.done).length} of {parts.length} done</span>{begins && <Button className="h3-act" onClick={begins.go}>{begins.word}</Button>}</h3>
              <Outline deck={deck} account={at} site={account.site} of={id} cards={parts} project={card.project} turn={turn} show={show} work={work} label={`Parts of ${id}`} />
            </section>
          )}
          {has("links") && <Links {...beside!} whose={whose} show={show} />}
          {has("files") && <Files {...beside!} files={files} />}
          {has("comments") && <section>
            <h3>Comments</h3>
            {issue.earlier > 0 && <p className="dim">{issue.earlier} older {issue.earlier === 1 ? "one is" : "ones are"} in <Link to={card.url}>{tracker}</Link>.</p>}
            {issue.comments.map((c) => <Comment key={c.id} {...beside!} comment={c} />)}
            <form onSubmit={(e) => { e.preventDefault(); if (text.trim() && !busy) void does(() => deck.commentJira(at, id, text)).then((ok) => { if (ok) write(""); }); }}>
              <textarea aria-label="Comment" rows={3} placeholder="Write a comment" value={text} onChange={(e) => write(e.target.value)}
                onKeyDown={(e) => { if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) e.currentTarget.form!.requestSubmit(); }} />
              <Button look="edged" type="submit" disabled={busy || !text.trim()}>Comment</Button>
            </form>
          </section>}
          {has("time") && <Time {...beside!} />}
          {has("history") && <History {...beside!} />}
        </>
      )}
      {problem && !card && <p className="bad" role="alert">{problem}</p>}
    </section>
  );
}

interface OfField { whose: Whose; field: JiraField; busy: boolean; save: (f: JiraField, to: FieldValue) => Promise<boolean> }

/** A field that is kept as soon as the person is done with it. */
function Fact({ whose, field, busy, save, said, drop }: OfField & { said?: string; drop?: () => void }) {
  const was = field.value ?? null;
  const [value, set] = useState<FieldValue>(was);
  const now = JSON.stringify(was);
  useEffect(() => { set(JSON.parse(now) as FieldValue); }, [now]);
  const settle = (to: FieldValue) => {
    if (JSON.stringify(givenOf(field, to)) === JSON.stringify(givenOf(field, was))) return;
    void save(field, to).then((ok) => { if (!ok) set(was); });
  };
  return (
    <>
      <FieldInput whose={whose} field={said ? { ...field, required: true } : field} plain said={said} value={value} change={set} settle={settle} disabled={busy} />
      {drop && <Button disabled={busy} onClick={drop}>Remove</Button>}
    </>
  );
}

function Row(p: OfField) {
  const { field: f } = p;
  return (
    <div>
      <dt>{f.name}</dt>
      <dd>{f.kind === "text" && f.rough ? <div className="md"><Markdown text={sayField(f.kind, f.value)} /></div> : <Fact {...p} />}</dd>
    </div>
  );
}
