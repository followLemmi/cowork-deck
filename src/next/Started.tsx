/** Sessions that one session starts (ADR-0026): the plan a person approves, those
 *  that were started, and whose request a session works on. */
import { createContext, useContext, useState } from "react";
import type { Ask, Reply, Sender } from "./chat";
import { messageOf } from "./host";
import { below, STATUS_WORD, tokens, type Session } from "./model";
import { Button, Icon, Mark } from "./parts";

/** Every session there is, and the way to one, for whatever names one in a conversation. */
export const Others = createContext<{ sessions: Session[]; open: (session: string) => void }>({ sessions: [], open: () => {} });

/** What `explain` in the core makes of a plan. */
interface Planned {
  title: string;
  prompt: string;
  task: boolean;
  project: string | null;
  runtime: string;
  profile: string | null;
  model: string | null;
}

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
                  <span className="dim">{[s.project, s.profile ?? s.runtime, s.model].filter(Boolean).join(" · ")}</span>
                </span>
                <span className="kind">{s.task ? "Changes code on its own branch" : "Reads only"}</span>
              </summary>
              <pre tabIndex={0}>{s.prompt}</pre>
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

/** Those one call started, as they are now. */
export function Started({ started }: { started: { id: string; title: string; project: string | null }[] }) {
  const { sessions, open } = useContext(Others);
  return (
    <ul className="started sheet" aria-label="Started sessions">
      {started.map(({ id, title, project }) => {
        const s = sessions.find((x) => x.id === id);
        return (
          <li key={id}>
            <button type="button" disabled={!s} onClick={() => open(id)}>
              {s ? <Mark status={s.status} label={false} /> : <Mark status="ended" label={false} />}
              <span className="name cut">{s?.title ?? title}</span>
              <span className="state cut">{[project, s ? STATUS_WORD[s.status] : "Removed", s && s.spent > 0 && `${tokens(s.spent)} tokens`].filter(Boolean).join(" · ")}</span>
              <Icon name="chevron" />
            </button>
          </li>
        );
      })}
    </ul>
  );
}

/** Above what another session said, in place of the person. */
export function From({ from }: { from: Sender }) {
  const { sessions, open } = useContext(Others);
  const s = sessions.find((x) => x.id === from.session);
  return (
    <span className="from">
      <Icon name="tree" />From {s ? <button type="button" className="cut" onClick={() => open(s.id)}>{s.title}</button> : <span className="cut">{from.title}</span>}
    </span>
  );
}

/** Asked before a session is stopped that has started others: they do not stop by
 *  themselves. */
export function StopWhich({ others, stop, close }: { others: Session[]; stop: (below: boolean) => Promise<unknown>; close: () => void }) {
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
