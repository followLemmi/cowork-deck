/** What a task has changed, file by file, with a place at each line to say something
 *  about it to the agent. */
import { useEffect, useMemo, useState, type KeyboardEvent } from "react";
import { adrift, commentOn, hunksOf, lineName, lineOf, messageFor, notesFrom, placeOf, unsent, type Changed, type Changes, type Comment, type Line, type Note, type Patch } from "./changes";
import type { Deck } from "./deck";
import { EditFile, OpenFile, unsaved } from "./EditFile";
import { messageOf } from "./host";
import type { Pass } from "./model";
import { Button, Icon } from "./parts";

/** How often to look again while the agent is at work. */
const EVERY = 4000;
/** What is open to begin with: files a person reads at a glance, until there are too many. */
const SHORT = 400;
const OPEN = 12;

/** Looked at again when the agent comes to rest, and now and then while it works. What
 *  was there stays until the next answer is. */
function useChanges(deck: Deck, task: string, working: boolean, edited: boolean) {
  const [changes, set] = useState<Changes | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  useEffect(() => {
    let left = false;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const look = async () => {
      try {
        const now = await deck.readChanges(task);
        if (left) return;
        set((was) => (JSON.stringify(was) === JSON.stringify(now) ? was : now));
        setProblem(null);
      } catch (why) {
        if (left) return;
        setProblem(messageOf(why));
      }
      if (working) timer = setTimeout(look, EVERY);
    };
    void look();
    return () => { left = true; clearTimeout(timer); };
    // What a person edits changes it too.
  }, [deck, task, working, edited]);
  return { changes, problem };
}

/** Writing about a line. Enter keeps it, as in the message box. */
function Write({ line, text, keep, leave }: { line: Line; text: string; keep: (text: string) => void; leave: () => void }) {
  const [now, set] = useState(text);
  const key = (e: KeyboardEvent) => {
    if (e.key === "Escape") leave();
    if (e.key !== "Enter" || e.shiftKey || e.nativeEvent.isComposing) return;
    e.preventDefault();
    keep(now);
  };
  return (
    <div className="write">
      <textarea autoFocus rows={2} aria-label={`About ${lineName(line)}`} placeholder="What should the agent do about this line?"
        value={now} onChange={(e) => set(e.target.value)} onKeyDown={key} />
      <div className="go">
        <Button look="filled" disabled={!now.trim() && !text} onClick={() => keep(now)}>{!now.trim() && text ? "Remove" : "Keep"}</Button>
        <Button look="edged" onClick={leave}>Cancel</Button>
      </div>
    </div>
  );
}

const Said = ({ comment, change }: { comment: Comment; change: () => void }) => (
  <button type="button" className="said" title="Change it" onClick={change}>{comment.text}</button>
);

/** What a review left on a line. To ask for it makes it a comment of the person's own,
 *  which they can still change before it is sent. */
const Left = ({ note: { by, finding }, line, notes }: { note: Note; line: Line; notes: Notes }) => (
  <div className="noted">
    <span className="whose">{by}</span>
    <p>{finding.text}</p>
    <div className="go">
      <Button look="edged" onClick={() => notes.ask(finding.path, line, finding)}>Ask the agent for it</Button>
      <Button onClick={() => notes.dismiss(finding.id)}>Dismiss</Button>
    </div>
  </div>
);

interface Notes {
  all: Note[];
  ask: (path: string, line: Line, finding: Note["finding"]) => void;
  dismiss: (id: string) => void;
}

/** Up and down go from line to line, so that the lines are one stop for the tab key. */
function walk(e: KeyboardEvent<HTMLElement>) {
  if (e.key !== "ArrowDown" && e.key !== "ArrowUp") return;
  const at = (e.target as HTMLElement).closest(".at");
  if (!at) return;
  const all = [...e.currentTarget.querySelectorAll<HTMLElement>(".at")];
  const to = all[all.indexOf(at as HTMLElement) + (e.key === "ArrowDown" ? 1 : -1)];
  if (!to) return;
  e.preventDefault();
  to.focus();
}

type Keep = (line: Line, text: string) => void;

function Lines({ file, patch, comments, notes, keep }: { file: Changed; patch: Patch; comments: Comment[]; notes: Notes; keep: Keep }) {
  const hunks = useMemo(() => hunksOf(patch.text), [patch]);
  const placed = notes.all.filter((n) => n.finding.path === file.path).map((note) => ({ note, line: placeOf(note.finding, hunks) }));
  const [writing, write] = useState<Line | null>(null);
  const [lost, setLost] = useState<Comment | null>(null);
  const done = (line: Line) => (text: string) => { keep(line, text); write(null); setLost(null); };
  let first = true;
  return (
    <div className="lines" onKeyDown={walk}>
      {adrift(comments, file.path, hunks).map((c, i) => (
        <div key={i} className="adrift">
          <p className="dim">On {lineName(c.line)}, which has changed since: <span className="mono">{c.line.text.trim()}</span></p>
          {lost === c ? <Write line={c.line} text={c.text} keep={done(c.line)} leave={() => setLost(null)} /> : <Said comment={c} change={() => setLost(c)} />}
        </div>
      ))}
      {placed.filter((p) => !p.line).map(({ note }) => (
        <div key={note.finding.id} className="adrift">
          <p className="dim">{note.finding.line === null ? "On the file" : <>On {lineName(lineOf(note.finding))}: <span className="mono">{note.finding.code.trim()}</span></>}</p>
          <Left note={note} line={lineOf(note.finding)} notes={notes} />
        </div>
      ))}
      {hunks.length === 0 && <p className="dim none">{file.how === "renamed" ? "Only its name has changed." : "There are no lines to show."}</p>}
      {hunks.map((h, i) => (
        <div key={i} className="hunk">
          {(i > 0 || h.within) && <p className="within mono cut">{h.within || "…"}</p>}
          {h.lines.map((l) => {
            const comment = commentOn(comments, file.path, l);
            const tab = first ? 0 : -1;
            first = false;
            return (
              <div key={`${l.before}:${l.after}`}>
                <div className={`codeline ${l.kind}`}>
                  <span className="num" aria-hidden="true">{l.before}</span>
                  <button type="button" className="num at" tabIndex={tab} title="Say something about this line" onClick={() => write(l)}
                    aria-label={`${l.kind === "same" ? "" : `${l.kind}, `}${lineName(l)}: ${l.text}`}>{l.after}</button>
                  <span className="code">{l.text}</span>
                </div>
                {placed.filter((p) => p.line === l).map(({ note }) => <Left key={note.finding.id} note={note} line={l} notes={notes} />)}
                {writing === l ? <Write line={l} text={comment?.text ?? ""} keep={done(l)} leave={() => write(null)} />
                  : comment && <Said comment={comment} change={() => write(l)} />}
              </div>
            );
          })}
        </div>
      ))}
      {patch.cut && <p className="dim none">It goes on. The rest is too long to show here.</p>}
    </div>
  );
}

const HOW: Record<Changed["how"], string> = { added: "new", changed: "", deleted: "deleted", renamed: "renamed" };

function File({ deck, task, base, file, begin, comments, notes, keep, edit }: {
  deck: Deck;
  task: string;
  base: string;
  file: Changed;
  /** Open to begin with. */
  begin: boolean;
  comments: Comment[];
  notes: Notes;
  keep: Keep;
  /** Not where there is nothing to edit. */
  edit?: () => void;
}) {
  const [open, setOpen] = useState(begin);
  const [patch, setPatch] = useState<Patch | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const { path, was, stamp, added, removed, binary } = file;
  useEffect(() => {
    if (!open || binary) return;
    let left = false;
    deck.readPatch(task, path, was).then(
      (p) => { if (!left) { setPatch(p); setProblem(null); } },
      (why) => { if (!left) setProblem(messageOf(why)); },
    );
    return () => { left = true; };
  }, [deck, task, base, path, was, stamp, added, removed, binary, open]);
  const mine = comments.filter((c) => c.path === path).length;
  const left = notes.all.filter((n) => n.finding.path === path).length;
  const slash = path.lastIndexOf("/") + 1;
  return (
    <li className="sheet file">
      <div className="head">
        <button type="button" className="line" aria-expanded={open} onClick={() => setOpen(!open)}>
          <Icon name="chevron" />
          <span className="name cut" title={was ? `${was} → ${path}` : path}><span className="dim">{path.slice(0, slash)}</span>{path.slice(slash)}</span>
          {left > 0 && <span className="mine">{left === 1 ? "1 note" : `${left} notes`}</span>}
          {mine > 0 && <span className="mine">{mine} to send</span>}
          {HOW[file.how] && <span className="dim">{HOW[file.how]}</span>}
          {binary ? <span className="dim">not text</span> : <span className="size"><span className="plus">+{added}</span> <span className="minus">−{removed}</span></span>}
        </button>
        {edit && <Button look="edged" aria-label={`Edit ${path}`} onClick={edit}>Edit</Button>}
      </div>
      {open && (problem ? <p className="bad none" role="alert">{problem}</p>
        : binary ? <p className="dim none">It is not text, so there are no lines to show.</p>
        : patch && <Lines file={file} patch={patch} comments={comments} notes={notes} keep={keep} />)}
    </li>
  );
}

export function ChangesPage({ deck, task, passes, session, working, uncommitted, here, send }: {
  deck: Deck;
  task: string;
  /** Its reviews, for what they left on the lines. */
  passes: Pass[];
  session: string;
  working: boolean;
  /** How many files hold what is not committed. */
  uncommitted: number;
  /** Its copy is there, so that files can be edited. */
  here: boolean;
  /** Tell the agent, and go back to the conversation. */
  send: (text: string) => Promise<unknown>;
}) {
  const [editing, edit] = useState<string | null>(null);
  const { changes, problem } = useChanges(deck, task, working, editing !== null);
  const [comments, set] = useState<Comment[]>(() => unsent.get(session) ?? []);
  const [sending, setSending] = useState(false);
  const [refused, setRefused] = useState<string | null>(null);
  const hold = (to: Comment[]) => { unsent.set(session, to); set(to); };
  const keep = (path: string): Keep => (line, text) => {
    const was = commentOn(comments, path, line);
    const now = text.trim() ? { path, line, text: text.trim() } : null;
    hold(was ? comments.flatMap((c) => (c !== was ? [c] : now ? [now] : [])) : now ? [...comments, now] : comments);
  };
  const drop = (id: string) => void deck.dismissFinding(task, id).catch((why) => setRefused(messageOf(why)));
  const notes: Notes = {
    all: notesFrom(passes),
    ask: (path, line, finding) => {
      const said = commentOn(comments, path, line)?.text;
      keep(path)(line, said ? `${said}\n\n${finding.text}` : finding.text);
      drop(finding.id);
    },
    dismiss: drop,
  };
  const submit = async () => {
    setSending(true);
    setRefused(null);
    try {
      await send(messageFor(comments));
      hold([]);
    } catch (why) {
      setRefused(messageOf(why));
      setSending(false);
    }
  };
  const files = changes?.files ?? [];
  const total = files.length + (changes?.more ?? 0);
  // A file that is back as it was has nowhere to show what was said about it.
  const gone = changes ? comments.filter((c) => !files.some((f) => f.path === c.path)) : [];
  const elsewhere = changes ? notes.all.filter((n) => !files.some((f) => f.path === n.finding.path)) : [];
  if (editing !== null) return <EditFile key={editing} deck={deck} task={task} path={editing} close={() => edit(null)} />;
  const left = here ? unsaved(task) : [];
  return (
    <div className="page scroll changes">
      <div className="all">
        {left.length > 0 && (
          <p className="left">
            <span className="dim">Edited and not saved:</span>
            {left.map((path) => <Button key={path} look="edged" onClick={() => edit(path)}>{path}</Button>)}
          </p>
        )}
        {problem && <p className="failure" role="alert">{problem}</p>}
        {changes && total === 0 && <p className="aside"><span>{working ? "Nothing is changed yet" : "Nothing is changed"}</span></p>}
        {changes && total > 0 && (
          <p className="dim sum">
            {total === 1 ? "1 file" : `${total} files`} changed since the task began, {uncommitted > 0 ? `${uncommitted} with changes not committed` : "all committed"}.
            {changes.more > 0 && ` The first ${files.length} are here.`}
          </p>
        )}
        <ul className="files" aria-label="Changed files">
          {files.map((f, i) => (
            <File key={f.path} deck={deck} task={task} base={changes!.base} file={f} begin={notes.all.some((n) => n.finding.path === f.path) || i < OPEN && f.added + f.removed <= SHORT && f.how !== "deleted"}
              comments={comments} notes={notes} keep={keep(f.path)}
              edit={here && f.how !== "deleted" && !f.binary ? () => edit(f.path) : undefined} />
          ))}
        </ul>
        {elsewhere.length > 0 && (
          <section className="sheet file" aria-label="Notes on other files">
            {elsewhere.map((n) => (
              <div key={n.finding.id} className="adrift">
                <p className="dim">{n.finding.path ? `On ${n.finding.path}${n.finding.line === null ? "" : `, line ${n.finding.line}`}, which is not changed` : "On the changes as a whole"}</p>
                <Left note={n} line={lineOf(n.finding)} notes={notes} />
              </div>
            ))}
          </section>
        )}
        {here && <OpenFile deck={deck} task={task} open={edit} />}
        {gone.length > 0 && (
          <section className="sheet file" aria-label="On files that are not changed any more">
            {gone.map((c, i) => (
              <div key={i} className="adrift">
                <p className="dim">On {c.path}, which is not changed any more: <span className="mono">{c.line.text.trim()}</span></p>
                <p>{c.text}</p>
                <Button look="edged" onClick={() => hold(comments.filter((x) => x !== c))}>Remove</Button>
              </div>
            ))}
          </section>
        )}
      </div>
      {(comments.length > 0 || refused) && (
        <div className="dock">
          <div className="tell glass">
            {refused ? <span className="bad" role="alert">{refused}</span> : <span>{comments.length === 1 ? "1 comment" : `${comments.length} comments`} not sent</span>}
            <Button look="filled" disabled={sending || comments.length === 0} title={working ? "It waits for the agent" : undefined} onClick={() => void submit()}>Send to the agent</Button>
          </div>
        </div>
      )}
    </div>
  );
}
