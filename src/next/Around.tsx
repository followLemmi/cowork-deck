/** What is kept beside an issue: links, files, comments, time, and what became of it. */
import { useCallback, useEffect, useRef, useState, type ReactNode } from "react";
import { Thumb } from "./Attachments";
import { filesIn, sizeOf, upload } from "./attach";
import type { Deck } from "./deck";
import { Face } from "./Face";
import { FieldInput, type Whose } from "./FieldInput";
import { isHub, shortKey } from "./github";
import { messageOf } from "./host";
import type { JiraChange, JiraComment, JiraRelation, JiraSpent, OpenedIssue } from "./jira-board";
import type { Chosen, JiraField } from "./jira-fields";
import { Described } from "./Described";
import { Link, Markdown } from "./Markdown";
import { Button, Icon } from "./parts";

/** `does` runs something that changes the issue, and says whether it went. */
export interface Beside { deck: Deck; account: string; id: string; issue: OpenedIssue; busy: boolean; does: (f: () => Promise<unknown>) => Promise<boolean>; when: (at: string) => ReactNode }

/** Taking something away is for good, so it takes a second press. */
function Remove({ name, busy, go, word = "Remove" }: { name: string; busy: boolean; go: () => void; word?: string }) {
  const [sure, ask] = useState(false);
  if (!sure) return <Button className="quiet" aria-label={`${word} ${name}`} disabled={busy} onClick={() => ask(true)}>{word}</Button>;
  return (
    <span className="row-of sure-of" role="alertdialog" aria-label={`${word} ${name}?`}>
      <Button look="edged" autoFocus disabled={busy} onClick={go}>{word} for good</Button>
      <Button onClick={() => ask(false)}>Keep</Button>
    </span>
  );
}

export function Links({ whose, issue, busy, does, show }: Beside & { whose: Whose; show: (key: string) => void }) {
  const { deck, account, of } = whose;
  const [adding, add] = useState(false);
  const [all, set] = useState<JiraRelation[] | null>(null);
  const [problem, say] = useState<string | null>(null);
  const [how, choose] = useState("");
  const [other, pick] = useState<Chosen | null>(null);
  useEffect(() => {
    if (!adding || all) return;
    let left = false;
    deck.jiraRelations(account.id).then((all) => {
      if (left) return;
      set(all);
      const usual = all.find((r) => /relate/i.test(r.outward)) ?? all[0];
      if (usual) choose(`${usual.id} out`); else say("This site has no links between issues.");
    }, (why) => { if (!left) say(messageOf(why)); });
    return () => { left = true; };
  }, [deck, account.id, adding, all]);
  const link = async () => {
    const [relation, way] = how.split(" ");
    const [from, to] = way === "out" ? [of, other!.id] : [other!.id, of];
    if (await does(() => deck.linkJira(account.id, relation, from, to))) { add(false); pick(null); }
  };
  // Where both ways read the same there is one.
  const ways = (all ?? []).flatMap((r) => [{ v: `${r.id} out`, n: r.outward }, ...(r.inward !== r.outward ? [{ v: `${r.id} in`, n: r.inward }] : [])]);
  return (
    <section>
      <h3>Linked {!adding && <Button className="h3-act" onClick={() => add(true)}><Icon name="plus" />Link an issue</Button>}</h3>
      {issue.links.length > 0 && (
        <ul className="sheet">
          {issue.links.map(({ id, how, card: c }) => (
            <li key={id} className="jira-linked">
              <button type="button" className="jira-row" onClick={() => show(c.key)}><span className="dim">{how} <span className="mono">{c.key.startsWith(`${issue.card.project}#`) ? shortKey(c.key) : c.key}</span></span><span className="cut">{c.title}</span><span className="dim">{c.state.name}</span></button>
              <Button className="square quiet" aria-label={`Remove the link to ${c.key}`} title="Remove the link" disabled={busy} onClick={() => void does(() => deck.unlinkJira(account.id, id))}><Icon name="close" /></Button>
            </li>
          ))}
        </ul>
      )}
      {adding && (
        <form className="jira-link-new" onSubmit={(e) => { e.preventDefault(); if (other && how && !busy) void link(); }}>
          <span className="jira-pick" data-set>
            <select aria-label="How it is linked" value={how} disabled={!ways.length} onChange={(e) => choose(e.target.value)}>{ways.map((w) => <option key={w.v} value={w.v}>{w.n}</option>)}</select>
            <Icon name="chevron" />
          </span>
          <span className="jira-field"><FieldInput whose={whose} field={ISSUE} value={other} change={(v) => pick(v as Chosen | null)} /></span>
          <Button look="edged" type="submit" disabled={busy || !other || !how}>Link</Button>
          <Button onClick={() => { add(false); pick(null); }}>Cancel</Button>
          {problem && <p className="bad" role="alert">{problem}</p>}
        </form>
      )}
    </section>
  );
}
const ISSUE: JiraField = { id: "link", name: "Issue to link", kind: "issue", required: false, preset: false, rough: false };

/** The files, and a way to send some: `drop` takes what was let go over the page. */
export function useFiles({ deck, account, id, does }: Pick<Beside, "deck" | "account" | "id" | "does">) {
  const [sending, tell] = useState<string | null>(null);
  const [problem, say] = useState<string | null>(null);
  const gone = useRef(false);
  useEffect(() => { gone.current = false; return () => { gone.current = true; }; }, []);
  const send = async (files: File[], folders: string[] = []) => {
    if (sending) return;
    say(folders.length ? `${folders.join(", ")} is a folder. Only files can be attached.` : null);
    for (const file of files) {
      tell(`Sending ${file.name}`);
      try {
        const there = await upload(deck.host, file, (done) => { if (!gone.current && done < 1) tell(`Sending ${file.name}, ${Math.round(done * 100)}%`); return !gone.current; });
        if (!await does(() => deck.attachJira(account, id, there.id))) break;
      } catch (why) {
        if (!gone.current) say(`${file.name} was not attached: ${messageOf(why)}`);
        break;
      }
    }
    if (!gone.current) tell(null);
  };
  return { sending, problem, send, drop: (data: DataTransfer) => { const { files, folders } = filesIn(data); void send(files, folders); } };
}

export function Files({ deck, account, issue, busy, does, files }: Beside & { files: ReturnType<typeof useFiles> }) {
  const chooser = useRef<HTMLInputElement>(null);
  return (
    <section>
      <h3>Attachments <Button className="h3-act" disabled={!!files.sending} onClick={() => chooser.current!.click()}><Icon name="plus" />Add files</Button></h3>
      <input ref={chooser} type="file" multiple hidden aria-label="Files to attach" onChange={(e) => { void files.send([...e.target.files!]); e.target.value = ""; }} />
      {files.sending && <p className="dim" role="status">{files.sending}</p>}
      {files.problem && <p className="bad" role="alert">{files.problem}</p>}
      <div className="jira-thumbs">
        {issue.attachments.filter((a) => a.picture).map((a) => <Shown key={a.id} deck={deck} account={account} id={a.id} name={a.name} />)}
      </div>
      <ul className="jira-files">
        {issue.attachments.map((a) => <li key={a.id}><Link to={a.url}>{a.name}</Link> <span className="dim">{sizeOf(a.size)}</span><Remove name={a.name} busy={busy} go={() => void does(() => deck.detachJira(account, a.id))} /></li>)}
      </ul>
    </section>
  );
}

function Shown({ deck, account, id, name }: { deck: Deck; account: string; id: string; name: string }) {
  const get = useCallback(() => deck.jiraPicture(account, id), [deck, account, id]);
  // Its name with a link is below in any case.
  return <Thumb name={name} get={get} instead={null} />;
}

export function Comment({ deck, account, id, busy, does, when, comment: c }: Omit<Beside, "issue"> & { comment: JiraComment }) {
  const [draft, write] = useState<string | null>(null);
  return (
    <article>
      <div className="dim by">
        <Face deck={deck} name={c.by} picture={c.picture} /><strong>{c.by}</strong> {when(c.at)}
        {c.mine && draft === null && (
          <span className="acts">
            {!c.rough && <Button className="quiet" aria-label="Edit the comment" disabled={busy} onClick={() => write(c.body)}>Edit</Button>}
            <Remove word="Delete" name="the comment" busy={busy} go={() => void does(() => deck.removeJiraComment(account, id, c.id))} />
          </span>
        )}
      </div>
      {draft === null ? <Described text={c.body} html={isHub(account)} /> : (
        <form onSubmit={(e) => { e.preventDefault(); if (draft.trim() && !busy) void does(() => deck.rewriteJiraComment(account, id, c.id, draft)).then((ok) => { if (ok) write(null); }); }}>
          <textarea aria-label="Comment again" rows={4} autoFocus value={draft} onChange={(e) => write(e.target.value)}
            onKeyDown={(e) => { if (e.key === "Escape") { e.stopPropagation(); write(null); } else if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) e.currentTarget.form!.requestSubmit(); }} />
          <div className="ends"><Button onClick={() => write(null)}>Cancel</Button><Button look="edged" type="submit" disabled={busy || !draft.trim()}>Save</Button></div>
        </form>
      )}
    </article>
  );
}

/** Read once it is opened, and again when the issue changes. */
function Later<T>({ title, get, empty, children }: { title: string; get: () => Promise<T[]>; empty: string; children: (all: T[]) => ReactNode }) {
  const [open, turn] = useState(false);
  const [all, set] = useState<T[] | null>(null);
  const [problem, say] = useState<string | null>(null);
  useEffect(() => {
    if (!open) return;
    let left = false;
    get().then((all) => { if (!left) { set(all); say(null); } }, (why) => { if (!left) say(messageOf(why)); });
    return () => { left = true; };
  }, [open, get]);
  return (
    <section>
      <h3><button type="button" className="jira-later" aria-expanded={open} onClick={() => turn(!open)}><Icon name="chevron" />{title}</button></h3>
      {open && (problem ? <p className="bad" role="alert">{problem}</p> : !all ? <p className="dim" role="status">Reading it.</p> : <>{!all.length && <p className="dim">{empty}</p>}{children(all)}</>)}
    </section>
  );
}

export function Time({ deck, account, id, issue, busy, does, when }: Beside) {
  const [time, set] = useState("");
  const [note, write] = useState("");
  // `issue` is new after each change, and so is this.
  // eslint-disable-next-line react-hooks/exhaustive-deps
  const get = useCallback(() => deck.jiraTime(account, id), [deck, account, id, issue]);
  return (
    <Later<JiraSpent> title="Time spent" get={get} empty="Nobody has logged time on it.">
      {(all) => (
        <>
          {all.length > 0 && <ul className="jira-told">{all.map((s, n) => <li key={n}><strong>{s.time}</strong> <span className="dim">{s.by}, {when(s.at)}</span>{s.note && <div className="md"><Markdown text={s.note} /></div>}</li>)}</ul>}
          <form className="jira-log" onSubmit={(e) => { e.preventDefault(); if (time.trim() && !busy) void does(() => deck.logJiraTime(account, id, time, note)).then((ok) => { if (ok) { set(""); write(""); } }); }}>
            <input className="field" aria-label="Time spent" placeholder="1h 30m" value={time} onChange={(e) => set(e.target.value)} />
            <input className="field" aria-label="What it went into" placeholder="What it went into" value={note} onChange={(e) => write(e.target.value)} />
            <Button look="edged" type="submit" disabled={busy || !time.trim()}>Log time</Button>
          </form>
        </>
      )}
    </Later>
  );
}

export function History({ deck, account, id, issue, when }: Beside) {
  // eslint-disable-next-line react-hooks/exhaustive-deps
  const get = useCallback(() => deck.jiraChanges(account, id), [deck, account, id, issue]);
  return (
    <Later<JiraChange> title="History" get={get} empty="Nothing has changed since it was made.">
      {(all) => all.length > 0 && (
        <ul className="jira-told">
          {all.map((c, n) => <li key={n}><strong>{c.by}</strong> changed {c.what}{c.from && <> from <q>{c.from}</q></>}{c.to ? <> to <q>{c.to}</q></> : " to nothing"} <span className="dim">{when(c.at)}</span></li>)}
        </ul>
      )}
    </Later>
  );
}
