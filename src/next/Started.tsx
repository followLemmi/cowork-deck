/** Sessions that one session starts (ADR-0026): the plan a person approves, those
 *  that were started, and whose request a session works on. */
import { createContext, useContext, useState } from "react";
import { modelName } from "./agents-model";
import type { GivenOne, SentOne, StartedOne } from "./blocks";
import type { Ask, Reply, Sender } from "./chat";
import { messageOf } from "./host";
import { Folding, LetterText } from "./Letter";
import { Markdown } from "./Markdown";
import { below, STATUS_WORD, tokens, type Session } from "./model";
import { Button, Icon, Mark } from "./parts";

/** Every session there is, and the way to one, for whatever names one in a conversation. */
export const Others = createContext<{
  sessions: Session[];
  /** Those on other machines that sessions here started. */
  far: Session[];
  /** The messages that wait for another machine, by their ids. */
  waiting: string[];
  /** What shows one, on the machine it is `on`. Nothing where that is out of this
   *  window's reach. */
  open: (session: string, on?: { id: string }) => (() => void) | null;
}>({ sessions: [], far: [], waiting: [], open: () => null });

/** What `explain` in the core makes of a plan. */
interface Planned {
  title: string;
  prompt: string;
  task: boolean;
  project: string | null;
  /** Another machine it is to run on. */
  machine?: string;
  runtime: string;
  profile: string | null;
  model: string | null;
}

/** A project, and the machine it is on where that is another. */
const on = (project: string | null, machine?: string) => [project, machine].filter(Boolean).join(" on ");

const count = (n: number) => (n === 1 ? "a session" : `${n} sessions`);

/** Whether to start these: who does what, where and in what. */
export function PlanCard({ ask, sending, problem, reply }: { ask: Ask; sending: boolean; problem: React.ReactNode; reply: (r: Reply) => void }) {
  const [why, setWhy] = useState("");
  const sessions = (ask.input.sessions ?? []) as Planned[];
  const { spent = 0, budget = 0 } = (ask.input.tree ?? {}) as { spent?: number; budget?: number };
  return (
    <form className="ask sheet starts" onSubmit={(e) => { e.preventDefault(); if (why.trim()) reply({ allow: false, message: why }); }}>
      <h3><Mark status="needsYou" label={false} />Start {count(sessions.length)}?</h3>
      {ask.by && <p className="dim">Asked by the subagent “{ask.by}”.</p>}
      <ul>
        {sessions.map((s, i) => (
          <li key={i}>
            <details>
              <summary>
                <Icon name="chevron" />
                <span className="what">
                  <span className="name">{s.title}</span>
                  <span className="dim">{[on(s.project, s.machine), s.profile ?? s.runtime, s.model && modelName(s.model)].filter(Boolean).join(" · ")}</span>
                </span>
                <span className="kind">{s.task ? "Changes code on its own branch" : "Reads only"}</span>
              </summary>
              <div className="brief"><Markdown letter text={s.prompt} /></div>
            </details>
          </li>
        ))}
      </ul>
      <p className="dim">
        Each reads its context anew and uses your limits. {spent > 0
          ? `Those started before have used ${tokens(spent)} of ${tokens(budget)} tokens. You are asked again when that is used.`
          : `You are asked again once they have used ${tokens(budget)} tokens together.`}
      </p>
      <input type="text" className="field" aria-label="Why not" placeholder="If not, say why. The agent reads this" value={why} onChange={(e) => setWhy(e.target.value)} />
      {problem}
      <div className="go">
        <Button look="filled" disabled={sending} onClick={() => reply({ allow: true })}>{sessions.length === 1 ? "Start it" : `Start all ${sessions.length}`}</Button>
        <Button disabled={sending} onClick={() => reply({ allow: false, message: why })}>Don't start</Button>
      </div>
    </form>
  );
}

/** Whether those that were started may use more. */
export function BudgetCard({ ask, sending, problem, reply }: { ask: Ask; sending: boolean; problem: React.ReactNode; reply: (r: Reply) => void }) {
  return (
    <div className="ask sheet">
      <h3><Mark status="needsYou" label={false} />Let the started sessions go on?</h3>
      <p className="dim">{ask.reason}</p>
      {problem}
      <div className="go">
        <Button look="filled" disabled={sending} onClick={() => reply({ allow: true })}>Go on</Button>
        <Button disabled={sending} onClick={() => reply({ allow: false, message: "The person does not want more tokens used on this. Finish now with what you have." })}>Finish with what there is</Button>
      </div>
    </div>
  );
}

/** Whether sessions may go on writing to each other, with what one is about to write. */
export function MessagesCard({ ask, sending, problem, reply }: { ask: Ask; sending: boolean; problem: React.ReactNode; reply: (r: Reply) => void }) {
  const { sessions, far } = useContext(Others);
  const to = [...sessions, ...far].find((s) => s.id === ask.input.to);
  return (
    <div className="ask sheet">
      <h3><Mark status="needsYou" label={false} />Let the sessions go on writing to each other?</h3>
      <p className="dim">{ask.reason}</p>
      <div className="letter">
        <p className="dim">The next message{to && <>, to “{to.title}”</>}:</p>
        <LetterText text={String(ask.input.text ?? "")} />
      </div>
      {problem}
      <div className="go">
        <Button look="filled" disabled={sending} onClick={() => reply({ allow: true })}>Go on</Button>
        <Button disabled={sending} onClick={() => reply({ allow: false, message: "The person does not want the sessions to write to each other any more. Finish with what you have, and say what is open." })}>Finish without it</Button>
      </div>
    </div>
  );
}

/** Those one call started, as they are now. */
export function Started({ started }: { started: StartedOne[] }) {
  const { sessions, far, open } = useContext(Others);
  return (
    <ul className="started sheet" aria-label="Started sessions">
      {started.map(({ id, title, project, machine }) => {
        const s = sessions.find((x) => x.id === id) ?? far.find((x) => x.id === id);
        const show = s && open(id, s.on);
        const state = !s ? "Removed" : s.away ? "Out of reach" : STATUS_WORD[s.status];
        return (
          <li key={id}>
            <button type="button" disabled={!show} onClick={show || undefined} title={s?.away ? `${s.on!.name} cannot be reached now. This was ${STATUS_WORD[s.status].toLowerCase()} when last heard of.` : undefined}>
              {s && !s.away ? <Mark status={s.status} label={false} /> : <Mark status="ended" label={false} />}
              <span className="name cut">{s?.title ?? title}</span>
              <span className="state cut">{[on(project, machine), state, s && s.spent > 0 && `${tokens(s.spent)} tokens`].filter(Boolean).join(" · ")}</span>
              <Icon name="chevron" />
            </button>
          </li>
        );
      })}
    </ul>
  );
}

/** The tasks one call gave to agents, each with what its agent was told. */
export function Given({ given }: { given: GivenOne[] }) {
  return (
    <ul className="given sheet" aria-label="Tasks it gave out">
      {given.map(({ n, title, brief, after, own }, i) => (
        <li key={i}>
          <details>
            <summary>
              <Icon name="chevron" />
              <span className="name cut">{title}</span>
              <span className="state cut">{[own ? "Does it itself" : after.length > 0 && `After ${after.join(", ")}`, n && `Task ${n}`].filter(Boolean).join(" · ")}</span>
            </summary>
            <div className="brief"><Folding><Markdown letter text={brief} /></Folding></div>
          </details>
        </li>
      ))}
    </ul>
  );
}

/** The other one of a message between sessions, and the way there. */
function Other({ session, title, machine }: Sender) {
  const { sessions, far, open } = useContext(Others);
  const s = sessions.find((x) => x.id === session) ?? far.find((x) => x.id === session);
  const at = s?.on ?? machine;
  const show = (s || machine) && open(session, at);
  const name = s?.title ?? title;
  return <>
    {show ? <button type="button" className="cut" onClick={show}>{name}</button> : <span className="cut">{name}</span>}
    {at && <span className="at">on {at.name}</span>}
  </>;
}

/** Above what another session said, in place of the person. */
export const From = ({ from }: { from: Sender }) => <span className="from"><Icon name="tree" />From <Other {...from} /></span>;

/** What the agent wrote to another session, and whether that has read it. */
export function Sent({ sent }: { sent: SentOne }) {
  const { sessions, far, waiting } = useContext(Others);
  const to = [...sessions, ...far].find((s) => s.id === sent.to);
  const waits = waiting.includes(sent.id) ? `Waits for ${sent.machine ?? "the other machine"}` : to?.unread?.includes(sent.id) && "Waits to be read";
  return (
    <div className="me theirs">
      <span className="from"><Icon name="tree" />To <Other session={sent.to} title={sent.title} />{waits && <span className="waits">{waits}</span>}</span>
      <LetterText text={sent.text} />
    </div>
  );
}

/** Asked before a session is stopped that has started others: they do not stop by
 *  themselves. */
export function StopWhich({ others, stop, close }: { others: { title: string }[]; stop: (below: boolean) => Promise<unknown>; close: () => void }) {
  const [problem, setProblem] = useState<string | null>(null);
  const which = (below: boolean) => void stop(below).then(close, (why) => setProblem(messageOf(why)));
  return (
    <div className="stop-which" role="alertdialog" aria-label="Stop which sessions">
      <p>{problem ?? <>It started {count(others.length)} still at work: {others.map((s) => s.title).join(", ")}.</>}</p>
      <div className="go">
        <Button look="filled" autoFocus onClick={() => which(true)}>Stop all of them</Button>
        <Button look="edged" onClick={() => which(false)}>Only this one</Button>
        <Button onClick={close}>Cancel</Button>
      </div>
    </div>
  );
}

/** What a session set off and is still at work. */
export const atWorkBelow = (sessions: Session[], id: string) =>
  below(sessions, id).filter((s) => s.status === "working" || s.status === "needsYou");
