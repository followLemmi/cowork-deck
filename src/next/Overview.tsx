/** Every session by what it needs, the ones that wait for a person first. */
import { ago, byStatus, STATUS_WORD, type Goal, type Heavy, type Session } from "./model";
import type { Place } from "./App";
import { Button, Icon, Mark } from "./parts";

/** Whether a task is through: its pull request merged, or it marked done. */
export const through = (s: Session | undefined) => !!s?.task && (s.task.pull?.state === "MERGED" || !!s.task.doneMs);

/** The goals with something left to do, and how far each has got. */
function Goals({ goals, sessions, goTask }: { goals: Goal[]; sessions: Session[]; goTask: (task: string) => void }) {
  const of = (id: string) => sessions.find((s) => s.task?.id === id && !s.agent);
  const open = goals.map((g) => ({ g, tasks: g.tasks.map(of).filter((s): s is Session => !!s) }))
    .filter(({ tasks }) => tasks.some((t) => !through(t)));
  if (open.length === 0) return null;
  return (
    <section className="group goals" aria-label="Goals">
      <h3><span>Goals</span><span className="dim">{open.length}</span></h3>
      <ul className="sheet">
        {open.map(({ g, tasks }) => {
          const done = tasks.filter(through).length;
          const next = tasks.find((t) => !through(t))!;
          return (
            <li key={g.id}>
              <button type="button" className="line" onClick={() => goTask(next.task!.id)} title={`Next: ${next.title}`}>
                <Icon name="goal" />
                <span className="name cut">{g.title}</span>
                <span className="place cut">{g.held ? "Paused" : next.workspace?.name}</span>
                <span className="progress" aria-hidden="true"><span style={{ width: `${(100 * done) / tasks.length}%` }} /></span>
                <span className="count">{done} of {tasks.length}</span>
              </button>
            </li>
          );
        })}
      </ul>
    </section>
  );
}

/** What the machine runs for the agents one at a time, and who waits for it (ADR-0028). */
function Machine({ heavy, sessions, now, go }: { heavy: Heavy[]; sessions: Session[]; now: number; go: (to: Place) => void }) {
  if (heavy.length === 0) return null;
  const waiting = heavy.filter((h) => !h.running).length;
  return (
    <section className="group machine-queue" aria-label="Tests and builds">
      <h3><span>Tests and builds</span><span className="dim">{waiting > 0 ? `1 running, ${waiting} waiting` : "1 running"}</span></h3>
      <ul className="sheet">
        {heavy.map((h, i) => {
          const s = sessions.find((x) => x.id === h.session);
          return (
            <li key={`${h.session}-${i}`}>
              <button type="button" className="line" disabled={!s} onClick={() => s && go({ at: "session", id: s.id })}>
                <Mark status={h.running ? "working" : "idle"} label={false} />
                <span className="name cut mono" title={h.command}>{h.command}</span>
                <span className="place cut">{s?.title}</span>
                <span className="when" title={h.running ? "Running for" : "Waiting for"}>{ago(h.sinceMs, now)}</span>
              </button>
            </li>
          );
        })}
      </ul>
    </section>
  );
}

export function Overview({ sessions, goals, heavy = [], canChat, now, go, goTask }: {
  sessions: Session[];
  goals: Goal[];
  heavy?: Heavy[];
  canChat: boolean;
  now: number;
  go: (to: Place) => void;
  goTask: (task: string) => void;
}) {
  if (sessions.length === 0) {
    return (
      <div className="blank">
        <h2>Nothing is running</h2>
        <p>Everything that runs appears here, and what needs you comes first.</p>
        {canChat && <Button look="filled" onClick={() => go({ at: "new", workspace: null })}>New</Button>}
      </div>
    );
  }
  return (
    <div className="page scroll">
      <h2 className="title">Overview</h2>
      <Machine heavy={heavy} sessions={sessions} now={now} go={go} />
      <Goals goals={goals} sessions={sessions} goTask={goTask} />
      {byStatus(sessions).map(({ status, sessions }) => (
        <section key={status} className="group" aria-label={STATUS_WORD[status]}>
          <h3><span className={`word is-${status}`}>{STATUS_WORD[status]}</span><span className="dim">{sessions.length}</span></h3>
          <ul className="sheet">
            {sessions.map((s) => (
              <li key={s.id}>
                <button type="button" className="line" onClick={() => go({ at: "session", id: s.id })}>
                  <Mark status={status} label={false} />
                  <span className="name cut">{s.title}</span>
                  {s.scheduled && <span className="dim" title="Started by its schedule"><Icon name="clock" /></span>}
                  {/* The folder of a chat about nothing in particular is nobody's business. */}
                  <span className="place cut" title={s.cwd}>{s.workspace?.name ?? (s.kind === "chat" ? "" : s.cwd)}</span>
                  <span className="when">{ago(s.startedMs, now)}</span>
                </button>
              </li>
            ))}
          </ul>
        </section>
      ))}
    </div>
  );
}
