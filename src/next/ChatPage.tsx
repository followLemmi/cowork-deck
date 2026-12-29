/** A conversation with an agent, and the place to go on with it. */
import { useCallback, useContext, useEffect, useLayoutEffect, useRef, useState, useSyncExternalStore } from "react";
import { AskCard } from "./AskCard";
import { Beside, useBeside } from "./Agents";
import { ChangesPage } from "./ChangesPage";
import type { Place } from "./App";
import type { Chat, Head, Mode } from "./chat";
import { Within, type Attached } from "./attach";
import { Composer } from "./Composer";
import { OpenCode, pathIn } from "./code";
import { addToDraft } from "./drafts";
import type { Deck } from "./deck";
import { Blocks, Doing } from "./Feed";
import { Link } from "./Markdown";
import { messageOf } from "./host";
import { COST, NoteLine, useNote } from "./Note";
import { going, type Checked, type Issue, type Pull, type Session, type Standing, type Task } from "./model";
import { issueName } from "./New";
import { below, STATUS_WORD } from "./model";
import { Button, Icon, Mark } from "./parts";
import { QuoteThis } from "./Quote";
import { PoolLine, PoolWork } from "./Pool";
import { Acts, OnPhone } from "./Phone";
import { SessionName } from "./SessionName";
import { RoundCard } from "./Round";
import { atWorkBelow, Others, StopWhich } from "./Started";
import { ShellPanel, ShellToggle } from "./ShellPanel";
import { ToBrowser } from "./BrowserPage";

/** How near the end counts as being at it. */
const NEAR = 80;

function Waiting({ chat, head, edit }: { chat: Chat; head: Head; edit: (text: string, files?: Attached[]) => void }) {
  const [problem, setProblem] = useState<string | null>(null);
  const attempt = (done: Promise<unknown>) => {
    setProblem(null);
    return done.then(() => true, (why) => { setProblem(messageOf(why)); return false; });
  };
  if (head.queue.length === 0) return null;
  return (
    <ul className="queue" aria-label="Messages that wait">
      {problem && <li className="bad" role="alert">{problem}</li>}
      {head.queue.map((q) => (
        <li key={q.id}>
          {q.from && <span className="whose cut" title={`From ${q.from.title}`}><Icon name="tree" />{q.from.title}</span>}
          <span className="cut" title={q.text}>{q.text || q.files?.map((f) => f.name).join(", ")}</span>
          {q.text && !!q.files?.length && <span className="dim" title={q.files.map((f) => f.name).join("\n")}>{q.files.length} file{q.files.length === 1 ? "" : "s"}</span>}
          {q.from
            ? <Button onClick={() => void attempt(chat.unqueue(q.id))}>Remove</Button>
            : <Button onClick={() => void attempt(chat.unqueue(q.id)).then((done) => { if (done) edit(q.text, q.files); })}>Edit</Button>}
          <Button title={head.busy ? "Interrupts the agent" : undefined} onClick={() => void attempt(chat.sendQueued(q.id))}>Send now</Button>
        </li>
      ))}
    </ul>
  );
}

const files = (n: number) => (n === 1 ? "a file that is" : `${n} files that are`);

/** Removes it and leaves a note of it, if there is something to say in one. */
function NoteFirst({ deck, session, remove, fail }: { deck: Deck; session: string; remove: () => Promise<unknown>; fail: (why: unknown) => void }) {
  const [note] = useNote(deck, session, null);
  if (!note || note.not || !note.fresh) return null;
  return <Button look="edged" title={`A note of it stays in the project's memory. ${COST}`} onClick={() => void deck.notes.leave(session).then(remove, fail)}>Leave a note and delete</Button>;
}

/** Removing is for good, so it takes a second press. */
function Remove({ deck, session, what, standing, remove }: {
  deck: Deck;
  session: string;
  what: "chat" | "task" | "session";
  standing: Standing | null;
  remove: (meant: boolean) => Promise<unknown>;
}) {
  const [sure, setSure] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const name = `Delete this ${what}`;
  if (!sure) return <Button className="square" aria-label={name} title={name} onClick={() => setSure(true)}><Icon name="bin" /></Button>;
  const loses = standing?.uncommitted ?? 0;
  const fail = (why: unknown) => setProblem(messageOf(why));
  const away = () => remove(loses > 0).catch(fail);
  return (
    <span className="sure">
      <span role="alert">{problem ?? (loses > 0 ? `${name} and ${files(loses)} not committed?` : `${name} for good?`)}</span>
      <Button look="edged" autoFocus onClick={() => { setSure(false); setProblem(null); }}>Keep</Button>
      <NoteFirst deck={deck} session={session} remove={away} fail={fail} />
      <Button className="bad" onClick={() => void away()}>Delete</Button>
    </span>
  );
}

/** What a task's copy holds, looked at again whenever its agent comes to rest. */
function useStanding(deck: Deck, task: Task | null, status: Session["status"]): Standing | null {
  const [standing, set] = useState<Standing | null>(null);
  const id = task?.id;
  useEffect(() => {
    if (!id) return;
    let left = false;
    // What it cannot say is not worth a word here. Deleting asks the daemon again.
    deck.lookAtTask(id).then((s) => { if (!left) set(s); }, () => {});
    return () => { left = true; };
  }, [deck, id, status, task?.doneMs]);
  return standing;
}

function Branch({ standing: { branch, commits, uncommitted } }: { standing: Standing }) {
  const about = [commits > 0 && `${commits} commit${commits === 1 ? "" : "s"}`, uncommitted > 0 && `${uncommitted} not committed`].filter(Boolean).join(", ");
  return (
    <span className="branch" title={about ? `${branch}: ${about}` : branch}>
      <Icon name="branch" /><span className="mono cut">{branch}</span>
    </span>
  );
}

const CHECKS: Record<Pull["checks"]["kind"], string> = { none: "", running: "checks running", passed: "checks passed", failed: "checks failed" };

/** Its pull request: where it is, and the one thing about it worth a glance. */
/** The issue a task is the work of. */
function IssueChip({ issue }: { issue: Issue }) {
  const name = `Issue ${issueName(issue)}`;
  return <span className="pull issue" title={issue.title}>{issue.url ? <Link to={issue.url}>{name}</Link> : name}</span>;
}

function PullChip({ pull }: { pull: Pull }) {
  const how = pull.state === "MERGED" ? "merged" : pull.state === "CLOSED" ? "closed" : pull.conflicts ? "conflicts" : CHECKS[pull.checks.kind];
  const bad = pull.state === "OPEN" && (pull.conflicts || pull.checks.kind === "failed");
  return (
    <span className={`pull ${bad ? "bad" : ""}`}>
      <Link to={pull.url}>#{pull.number}</Link>{how && <span className="holds">{how}</span>}
    </span>
  );
}

const took = (ms: number) => (ms < 1000 ? `${ms} ms` : ms < 60_000 ? `${(ms / 1000).toFixed(1)} s` : `${Math.round(ms / 60_000)} min`);

/** How the project's checks went last in a task's copy. What failed is open. */
function Checks({ checked }: { checked: Checked }) {
  const failed = checked.ran.filter((r) => !r.ok).length;
  const said = failed === 0 ? (checked.ran.length === 1 ? "The check passed" : `All ${checked.ran.length} checks passed`)
    : `${failed} of ${checked.ran.length} check${checked.ran.length === 1 ? "" : "s"} failed`;
  return (
    <section className="checks" aria-label="Checks">
      <h3><Mark status={failed ? "failed" : "finished"} label={false} />{said}</h3>
      <ul>
        {checked.ran.map((r, i) => (
          <li key={i}>
            <details open={!r.ok}>
              <summary>
                <Mark status={r.ok ? "finished" : "failed"} />
                <span className="mono cut" title={r.command}>{r.command}</span>
                <span className="dim">{took(r.ms)}</span>
              </summary>
              {r.tail ? <pre>{r.tail}</pre> : <p className="dim">It printed nothing.</p>}
            </details>
          </li>
        ))}
      </ul>
    </section>
  );
}

const MODES: Record<Mode, readonly [string, string]> = {
  reads: ["Reads only", "A chat changes nothing. Make a task of it for that."],
  asks: ["Asks before changes", "You see every edit, and every command that may change something, before it is made. Its project's profile says so."],
  edits: ["Works freely in its copy", "It edits and runs what it needs in the task's own copy. What reaches beyond it goes by the project's rules."],
};

const IN_FOLDER: readonly [string, string] = ["Works in the project's folder", "It makes small changes there itself, and gives everything longer to agents with copies of their own. What reaches beyond goes by the project's rules."];

/** Room for two beside each other. */
const ROOM = "(min-width: 1081px)";
const useRoom = (): boolean => useSyncExternalStore(
  (tell) => {
    const query = window.matchMedia?.(ROOM);
    query?.addEventListener("change", tell);
    return () => query?.removeEventListener("change", tell);
  },
  () => window.matchMedia?.(ROOM).matches ?? true,
);

/** `does` by one identity, so that what was drawn with it need not be drawn again. */
function useStable<A extends unknown[]>(does: ((...a: A) => void) | null) {
  const now = useRef(does);
  now.current = does;
  const same = useCallback((...a: A) => now.current?.(...a), []);
  return does ? same : null;
}

export function ChatPage({ deck, session: s, canTask, go }: {
  deck: Deck;
  session: Session;
  canTask: boolean;
  go: (to: Place) => void;
}) {
  const chat = deck.chat(s.id);
  const phone = useContext(OnPhone);
  const { task, pool } = s;
  const standing = useStanding(deck, task, s.status);
  const [said, say] = useState<string | null>(null);
  const finish = (id: string) => deck.finishTask(id).then(
    (left) => say(left.here ? `Done. Its copy stays, because it holds ${files(left.uncommitted)} not committed.` : null),
    (why) => say(messageOf(why)),
  );
  /** Its changes are looked at, in place of the conversation. */
  const [changes, seeChanges] = useState(false);
  /** What it gave out is, likewise. */
  const [large, enlarge] = useState(false);
  const prepare = (id: string) => {
    say(null);
    deck.preparePull(id).then(() => { seeChanges(false); requestAnimationFrame(() => page.current && toEnd()); }, (why) => { seeChanges(false); say(messageOf(why)); });
  };
  const { head, items, problem } = useSyncExternalStore(chat.watch, chat.read);
  const page = useRef<HTMLDivElement>(null);
  const atEnd = useRef(true);
  const [behind, setBehind] = useState(false);
  // Another draft makes another composer, which is how text gets into one.
  const [draft, setDraft] = useState(0);

  const toEnd = () => { page.current!.scrollTop = page.current!.scrollHeight; };
  const scrolled = () => {
    const { scrollHeight, scrollTop, clientHeight } = page.current!;
    atEnd.current = scrollHeight - scrollTop - clientHeight < NEAR;
    setBehind(!atEnd.current);
  };
  // Whoever reads further up is left there.
  useLayoutEffect(() => { if (atEnd.current && page.current) toEnd(); }, [items, head, changes, large]);

  const feed = useRef<HTMLDivElement>(null);
  const dock = useRef<HTMLDivElement>(null);
  const writeOn = () => {
    const area = dock.current?.querySelector("textarea");
    area?.focus();
    area?.setSelectionRange(area.value.length, area.value.length);
    area?.scrollTo?.(0, area.scrollHeight);
  };
  const send = (text: string, files: string[] = []) => {
    atEnd.current = true;
    say(null);
    return chat.send(text, files);
  };
  // Where the agent works, as long as that is there. A chat about nothing has no folder.
  const inShell = s.workspace && (!task || standing?.here) ? { id: s.id, cwd: s.cwd, workspaceId: s.workspace.id } : null;
  const { sessions, far, open } = useContext(Others);
  const parent = sessions.find((p) => p.id === s.parent)?.title ?? (s.parentOn && `a session on ${s.parentOn.name}`);
  const toParent = parent && open(s.parent!, s.parentOn ?? undefined);
  // Its reviews are stopped where the round is.
  const own = [...sessions, ...far].filter((o) => !o.review);
  const others = atWorkBelow(own, s.id);
  const [stopping, askStop] = useState(false);
  const stop = async () => { if (others.length > 0) askStop(true); else await chat.stop(); };
  // Whoever is one of several can have them all beside it.
  const several = !!s.parent || below(own, s.id).length > 0 || items.some((i) => i.kind === "subagent")
    || !!task && sessions.some((o) => o.task?.id === task.id && o.id !== s.id);
  const [beside, setBeside] = useBeside(!!pool);
  const room = useRoom() && !phone;
  const showing = (pool ? room && !large : several) && beside && !changes;
  /** The files it works on: of its task's copy while that is there, and of its project otherwise. */
  const inCopy = task && standing?.here ? task : null;
  const root = inCopy ? inCopy.copy.path : s.workspace?.path;
  const openCode = (path?: string, line?: number) => { if (s.workspace) go({ at: "code", workspace: s.workspace.id, ...(inCopy ? { task: inCopy.id } : {}), path, line }); };
  // An agent beside the first has a copy of its own, which is not looked through.
  const openNamed = useStable(root && !s.agent ? (path: string, line?: number) => { const at = pathIn(root, s.cwd, path); if (at) openCode(at, line); } : null);
  const modeOf = (mode: Mode) => (pool && mode === "edits" ? IN_FOLDER : MODES[mode]);
  const working = head && (head.busy || head.state === "working");
  return (
    <div className={`session chat ${showing ? "has-beside" : ""} ${pool ? "has-pool" : ""}`}>
      <header className="bar glass">
        <SessionName key={s.id} deck={deck} session={s} />
        <span className="place cut" title={s.cwd}>{s.workspace?.name}</span>
        {parent && (
          <button type="button" className="parent" title={s.parentOn ? `Started by a session on ${s.parentOn.name}` : `Started by “${parent}”`} aria-label={`Started by ${parent}`} disabled={!toParent} onClick={toParent || undefined}>
            <Icon name="tree" /><span className="cut">{parent}</span>
          </button>
        )}
        {s.agent ? <span className="agent">Agent {s.agent}</span> : <>
          {standing && task?.copy.base && <Branch standing={standing} />}
          {task?.issue && <IssueChip issue={task.issue} />}
          {task?.pull && <PullChip pull={task.pull} />}
        </>}
        <span className={`word is-${s.status}`} title={STATUS_WORD[s.status]}><Mark status={s.status} label={false} /><span className="in-words">{STATUS_WORD[s.status]}</span></span>
        <Acts rename={!s.on} stays={!s.agent && <Remove deck={deck} session={s.id} what={task ? "task" : pool ? "session" : "chat"} standing={standing} remove={(meant) => (task ? deck.removeTask(task.id, meant) : chat.remove())} />}>
        {task && !s.agent && <>
          {(standing || changes) && (
            <Button look="edged" onClick={() => seeChanges(!changes)}>{changes ? "Conversation" : "Changes"}</Button>
          )}
          {standing?.here && !working && !task.doneMs && !going(task) && task.round?.phase !== "held" && !(task.waiting && task.round?.phase === "ready") && (
            <Button look="edged" title="Runs the project's checks and reviews, and then offers it to you" onClick={() => prepare(task.id)}>{task.pull?.state === "OPEN" ? "Prepare the push" : "Prepare PR"}</Button>
          )}
          {s.status !== "done" && !working && !going(task) && <Button look="edged" title="Deletes its copy and keeps its branch" onClick={() => void finish(task.id)}>Mark done</Button>}
          {!task.doneMs && (
            <Button className="square" aria-label="Add an agent" title="Add an agent, in a copy of its own" onClick={() => go({ at: "new", workspace: null, joining: s })}><Icon name="plus" /></Button>
          )}
        </>}
        {pool && (large || !room
          ? <Button look="edged" onClick={() => enlarge(!large)}>{large ? "Conversation" : "Its work"}</Button>
          : <Button className="square" aria-label="Its work" title="What it gave out, and what it asks" aria-pressed={beside} onClick={() => setBeside(!beside)}><Icon name="tree" /></Button>)}
        {!pool && several && !changes && (
          <Button className="square" aria-label="Agents of this run" title="Agents of this run" aria-pressed={beside} onClick={() => setBeside(!beside)}><Icon name="tree" /></Button>
        )}
        {s.workspace && !s.agent && <ToBrowser of={s.workspace} from={s.id} go={go} />}
        {root && !s.agent && canTask && <Button className="square" aria-label="Code" title={inCopy ? "Files of its copy" : `Files of ${s.workspace!.name}`} onClick={() => openCode()}><Icon name="file" /></Button>}
        {inShell && <ShellToggle deck={deck} beside={inShell} />}
        {!task && !pool && !s.review && canTask && s.workspace && <Button look="edged" onClick={() => go({ at: "new", workspace: null, chat: s })}>Make a task</Button>}
        </Acts>
      </header>
      {changes && task ? (
        <ChangesPage deck={deck} task={task.id} passes={task.round?.passes ?? []} session={s.id} working={!!working} uncommitted={standing?.uncommitted ?? 0} here={!!standing?.here} edit={(path) => openCode(path)} send={(text) => send(text).then(() => seeChanges(false))} />
      ) : large && pool ? (
        <div className="page scroll whole-work">{phone && <Button className="back" onClick={() => enlarge(false)}>Conversation</Button>}<PoolWork deck={deck} session={s} pool={pool} /></div>
      ) : <div className="page scroll" ref={page} onScroll={scrolled}>
        <div className="feed" ref={feed} role="log" aria-busy={head?.busy}>
          <Within value={s.id}><OpenCode value={canTask ? openNamed : null}><Blocks items={items} cwd={s.cwd} /></OpenCode></Within>
          {head && <Doing head={head} />}
          {task?.checked && task.round?.phase !== "checking" && <Checks checked={task.checked} />}
          {task?.round && !s.agent && <RoundCard deck={deck} task={task} round={task.round} open={open} see={() => seeChanges(true)} />}
          {task?.waiting && !working && (
            <div className="waiting" role="status">
              <Mark status="needsYou" label={false} />
              <span>{task.waiting.text}</span>
              <Button look="filled" title={task.waiting.ask} onClick={() => void send(task.waiting!.ask)}>{task.waiting.action}</Button>
            </div>
          )}
          {head?.asks.map((ask) => <AskCard key={ask.id} ask={ask} cwd={s.cwd} answer={(reply) => chat.answer(ask.id, reply)} />)}
          {said && <p className="aside" role="status"><span>{said}</span></p>}
          {task?.doneMs && !s.agent && !working && <NoteLine deck={deck} session={s.id} now={task.doneMs} />}
          {problem && <p className="failure" role="alert"><Mark status="failed" label={false} />{problem}</p>}
        </div>
        <QuoteThis feed={feed} id={chat.session} write={writeOn} />
        <div className="dock" ref={dock}>
          {behind && <Button look="edged" className="latest" onClick={toEnd}>To the latest</Button>}
          {pool && !showing && <PoolLine pool={pool} open={() => (room ? setBeside(true) : enlarge(true))} />}
          <Composer key={draft} id={chat.session} commands={{ session: chat.session }} send={send} stop={(working && !head.stopping) || others.length > 0 ? stop : undefined}
            placeholder={!head?.busy ? "Reply" : phone ? "Next message" : "Write the next message. It waits for the agent"}>
            {stopping && others.length > 0 && <StopWhich others={others} stop={chat.stop} close={() => askStop(false)} />}
            {head && <Waiting chat={chat} head={head} edit={(text, files) => { addToDraft(chat.session, text, false, files); setDraft((n) => n + 1); }} />}
          </Composer>
          {head && <p className="how dim" title={modeOf(head.mode)[1]}>{head.runtime} · {modeOf(head.mode)[0]}</p>}
        </div>
      </div>}
      {showing && (pool ? <aside className="beside scroll" aria-label="Its work"><PoolWork deck={deck} session={s} pool={pool} enlarge={() => enlarge(true)} /></aside> : <Beside deck={deck} session={s.id} />)}
      {inShell && <ShellPanel deck={deck} beside={inShell} />}
    </div>
  );
}
