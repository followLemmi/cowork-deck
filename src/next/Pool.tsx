/** What a session has given out and what it wants to know (ADR-0035): beside its
 *  conversation, in place of it where there is no room, and in parts on the first page. */
import { useContext, useEffect, useState, useSyncExternalStore, type FormEvent, type ReactNode } from "react";
import { AskCard } from "./AskCard";
import { FilesOf, picture } from "./attach";
import { Thumb } from "./Attachments";
import { flat, treesOf } from "./agents-model";
import { Letters, useWorking } from "./Agents";
import type { Deck } from "./deck";
import { messageOf } from "./host";
import { Link } from "./Markdown";
import type { Session } from "./model";
import { bytes, RunsHere, useRunning } from "./Resources";
import { finishedOf, holds, openOf, sumOf, type Pool, type PoolQuestion, type PoolTask } from "./pool-model";
import { Button, Icon, Mark } from "./parts";
import { Others } from "./Started";
import { Team } from "./Team";

/** One thing at a time, and why it did not work. */
function useDoing() {
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const run = (doing: Promise<unknown>, then?: () => void) => {
    setBusy(true);
    setProblem(null);
    doing.then(() => then?.(), (why) => setProblem(messageOf(why))).finally(() => setBusy(false));
  };
  return { busy, run, problem: problem && <p className="bad" role="alert">{problem}</p> };
}

/** A question, answered where it is seen. `of` says where it comes from, on a page with
 *  those of several sessions. */
export function QuestionCard({ deck, pool, q, of }: { deck: Deck; pool: Pool; q: PoolQuestion; of?: ReactNode }) {
  const [own, setOwn] = useState("");
  const { busy, run, problem } = useDoing();
  const task = pool.tasks.find((t) => t.n === q.task);
  const answer = (text?: string) => run(deck.answerQuestion(pool.session, q.n, text));
  const others = (q.options ?? []).filter((o) => o !== q.chose);
  return (
    <form className={`p-question sheet${holds(q) ? " stands" : ""}`} onSubmit={(e: FormEvent) => { e.preventDefault(); if (own.trim()) answer(own.trim()); }}>
      {of}
      <p className="asked-of dim">{task ? task.title : "About the whole session"}{" · "}{!q.chose ? "waits for you" : q.dear ? "not merged before you answer" : "goes on meanwhile"}</p>
      <h4>{q.text}</h4>
      {q.chose && <p className="chose"><span>Meanwhile: </span><b>{q.chose}</b>{q.why && <span className="dim"> {q.why}</span>}</p>}
      {(q.chose || others.length > 0) && (
        <div className="picks">
          {q.chose && <Button look="filled" disabled={busy} onClick={() => answer()}>That is right</Button>}
          {others.map((o) => <Button key={o} look="edged" disabled={busy} onClick={() => answer(o)}>{o}</Button>)}
        </div>
      )}
      <div className="own-words">
        <input type="text" className="field" aria-label={`Your answer to: ${q.text}`} placeholder={q.chose || others.length ? "Or in your own words" : "Your answer"} value={own} onChange={(e) => setOwn(e.target.value)} />
        <Button type="submit" className="square" look={own.trim() ? "filled" : "edged"} aria-label="Answer" title="Answer" disabled={busy || !own.trim()}><Icon name="send" /></Button>
      </div>
      {problem}
    </form>
  );
}

/** What a finished task came to. It is accepted, or sent back with what is wrong. */
export function ReportCard({ deck, pool, t, of }: { deck: Deck; pool: Pool; t: PoolTask; of?: ReactNode }) {
  const [fixing, fix] = useState<string | null>(null);
  const { busy, run, problem } = useDoing();
  const { report, pull } = t;
  return (
    <form className="p-report sheet" onSubmit={(e) => {
      e.preventDefault();
      if (fixing?.trim()) run(deck.say(pool.session, `Task ${t.n}, “${t.title}”, is not right yet: ${fixing.trim()}`, []).then(() => deck.acceptTask(pool.session, t.n)), () => fix(null));
    }}>
      {of}
      <h4><Mark status="finished" label={false} />{t.title}</h4>
      <p>{report?.changed ?? "Its pull request was merged."}</p>
      {report && <p className="dim">{report.checked}</p>}
      {!!report?.pictures?.length && (
        <div className="shows">
          {report.pictures.map(({ about, file }) => (
            <figure key={file.id}><Thumb look="shown" name={about || file.name} get={() => picture(deck.host, file.id, pool.session)} instead={<span className="dim">{file.name} is not there any more</span>} />{about && <figcaption>{about}</figcaption>}</figure>
          ))}
        </div>
      )}
      {report?.unreviewed && <p className="dim">Not reviewed: {report.unreviewed}</p>}
      {fixing !== null && (
        <textarea className="field" rows={2} autoFocus aria-label={`What is wrong with ${t.title}`} placeholder="What is wrong?" value={fixing} onChange={(e) => fix(e.target.value)} />
      )}
      {problem}
      <div className="picks">
        {fixing === null ? <>
          <Button look="filled" disabled={busy} onClick={() => run(deck.acceptTask(pool.session, t.n))}>Accept</Button>
          <Button look="edged" disabled={busy} onClick={() => fix("")}>Fix</Button>
        </> : <>
          <Button type="submit" look="filled" disabled={busy || !fixing.trim()}>Send it back</Button>
          <Button look="edged" disabled={busy} onClick={() => fix(null)}>Cancel</Button>
        </>}
        {pull && <span className="pull"><Link to={pull.url}>#{pull.number}</Link></span>}
      </div>
    </form>
  );
}

/** What there is no need to look at, until somebody wants to. */
function Folded({ name, count, children }: { name: string; count: number; children: ReactNode }) {
  if (!count) return null;
  return <details className="folded"><summary><Icon name="chevron" />{name}<span className="dim">{count}</span></summary>{children}</details>;
}

/** The way to a working copy, for a terminal or an editor of the person's own. */
function CopyPath({ path, of }: { path: string; of: string }) {
  const [copied, say] = useState(false);
  useEffect(() => { const t = copied && setTimeout(() => say(false), 2000); return () => { if (t) clearTimeout(t); }; }, [copied]);
  return (
    <>
      <Button aria-label={`Copy the path of ${of}`} title={path} onClick={() => void navigator.clipboard?.writeText(path).then(() => say(true), () => {})}>{copied ? "Copied" : "Copy path"}</Button>
      <span className="unseen" role="status">{copied ? "The path is copied" : ""}</span>
    </>
  );
}

export function PoolWork({ deck, session: s, pool, enlarge }: { deck: Deck; session: Session; pool: Pool; /** Give it the whole page. */ enlarge?: () => void }) {
  const { all, problem } = useWorking(deck);
  const running = useRunning(deck);
  const { sessions, open } = useContext(Others);
  const root = (all && treesOf(all.agents, sessions).find((r) => flat([r]).some((x) => x.node.id === s.id))) ?? null;
  const letters = all && all.messages.filter((m) => m.root === s.id);
  const asked = openOf(pool);
  const finished = finishedOf(pool);
  const copies = pool.tasks.filter((t) => t.copy);
  const sizeOf = (session?: string) => { const n = running.all?.sessions.find((r) => r.session === session)?.folder?.bytes; return n ? bytes(n) : null; };
  const settled = pool.questions.filter((q) => q.closed).reverse();
  const accepted = pool.tasks.filter((t) => t.stage === "done" && t.accepted).reverse();
  return (
    <div className="pool-work">
      {problem && <p className="bad" role="alert">{problem}</p>}
      {asked.length > 0 && (
        <section aria-label="Questions">
          <h3>Questions<span className="dim">{asked.length}</span></h3>
          {asked.map((q) => <QuestionCard key={q.n} deck={deck} pool={pool} q={q} />)}
        </section>
      )}
      <section aria-label="Agents">
        <h3>Agents{enlarge && <Button className="square" aria-label="Show it large" title="Show it large" onClick={enlarge}><Icon name="out" /></Button>}</h3>
        <Team pool={pool} title={s.title} status={s.status} root={root} letters={letters} open={(id) => (id === s.id ? null : open(id))} />
        {pool.tasks.length === 0 && <p className="dim">What it does in one go it does itself. Everything longer it gives to an agent, which appears here.</p>}
      </section>
      {finished.length > 0 && (
        <section aria-label="Finished">
          <h3>Finished<span className="dim">{finished.length}</span></h3>
          {finished.map((t) => <ReportCard key={t.n} deck={deck} pool={pool} t={t} />)}
        </section>
      )}
      <RunsHere deck={deck} session={s} all={running.all} again={running.again} />
      {copies.length > 0 && (
        <section aria-label="Working copies">
          <h3>Working copies<span className="dim">{copies.length}</span></h3>
          <ul className="sheet copies">
            {copies.map((t) => (
              <li key={t.n} title={t.copy}><Icon name="branch" /><span className="mono cut">{t.branch}</span><span className="dim cut">{t.title}</span>{sizeOf(t.session) && <span className="dim">{sizeOf(t.session)}</span>}
                <CopyPath path={t.copy!} of={t.branch ?? t.title} />
              </li>
            ))}
          </ul>
        </section>
      )}
      <Folded name="Answered questions" count={settled.length}>
        <ul className="settled">{settled.map((q) => <li key={q.n}><Mark status="done" label={false} /><span><b>{q.text}</b><span>{q.closed!.how}<span className="dim">{q.closed!.person ? " You said so." : " It found this itself."}</span></span></span></li>)}</ul>
      </Folded>
      <Folded name="Accepted" count={accepted.length}>
        <ul className="settled">{accepted.map((t) => <li key={t.n}><Mark status="done" label={false} /><span><b>{t.title}</b>{t.report && <span>{t.report.changed}</span>}{t.pull && <span className="pull"><Link to={t.pull.url}>#{t.pull.number}</Link></span>}</span></li>)}</ul>
      </Folded>
      <Folded name="Messages between agents" count={letters?.length ?? 0}><Letters all={letters ?? []} now={Date.now()} /></Folded>
    </div>
  );
}

/** What one asks, to be answered where it is seen. */
export function Asks({ deck, session: s }: { deck: Deck; session: Session }) {
  const chat = deck.chat(s.id);
  const { head, problem } = useSyncExternalStore(chat.watch, chat.read);
  const ask = head?.asks[0];
  if (problem) return <p className="bad" role="alert">{problem}</p>;
  if (!ask) return null;
  return <FilesOf value={deck.host}><AskCard key={ask.id} ask={ask} cwd={s.cwd} answer={(reply) => chat.answer(ask.id, reply)} /></FilesOf>;
}

/** Where a card comes from, on a page with those of several sessions: the way there. */
export function From({ session: s, on, go }: { session: Session; on?: string | null; go: () => void }) {
  return (
    <button type="button" className="card-from" onClick={go}>
      {s.workspace && <i style={{ background: s.workspace.color }} />}
      <span className="cut">{[s.title, s.workspace?.name, on].filter(Boolean).join(" · ")}</span><Icon name="chevron" />
    </button>
  );
}

/** A session with where it is, for what is shown of several of them together. */
export interface Placed { session: Session; deck: Deck; on: string | null; go: () => void }

/** Every question of every session, what holds something first and then the oldest. */
export const askedOf = (all: Placed[]) => all.flatMap((p) => (p.session.pool ? openOf(p.session.pool).map((q) => ({ p, q })) : []))
  .sort((a, b) => Number(holds(b.q)) - Number(holds(a.q)) || a.q.askedMs - b.q.askedMs);

export const endedOf = (all: Placed[]) => all.flatMap((p) => (p.session.pool ? finishedOf(p.session.pool).map((t) => ({ p, t })) : []));

export const QuestionsOf = ({ all }: { all: Placed[] }) => askedOf(all).map(({ p, q }) => (
  <QuestionCard key={`${p.on} ${p.session.id} ${q.n}`} deck={p.deck} pool={p.session.pool!} q={q} of={<From session={p.session} on={p.on} go={p.go} />} />
));

export const ReportsOf = ({ all }: { all: Placed[] }) => endedOf(all).map(({ p, t }) => (
  <ReportCard key={`${p.on} ${p.session.id} ${t.n}`} deck={p.deck} pool={p.session.pool!} t={t} of={<From session={p.session} on={p.on} go={p.go} />} />
));

/** How it stands, where the rest is not in sight, and the way to it. */
export function PoolLine({ pool, open }: { pool: Pool; open: () => void }) {
  const { questions, working, finished, done, all } = sumOf(pool);
  if (!all && !questions) return null;
  return (
    <button type="button" className="pool-line glass" onClick={open}>
      {questions > 0 && <span className="is-needsYou"><Mark status="needsYou" label={false} />{questions} question{questions === 1 ? "" : "s"}</span>}
      {working > 0 && <span><Mark status="working" label={false} />{working} working</span>}
      {finished > 0 && <span><Mark status="finished" label={false} />{finished} to look at</span>}
      {all > 0 && <span className="dim">{done} of {all} done</span>}
      <Icon name="chevron" />
    </button>
  );
}
