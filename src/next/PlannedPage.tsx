/** A task that is planned and not begun: what it is to do, where it stands in its
 *  goal, and the one action that begins it. */
import { useState, type FormEvent } from "react";
import type { Deck } from "./deck";
import { messageOf } from "./host";
import { Link, Markdown } from "./Markdown";
import { STATUS_WORD, type Goal, type Queue, type Session } from "./model";
import { issueName } from "./New";
import { through } from "./Overview";
import { shortKey } from "./github";
import { Button, Choice, Icon, Mark } from "./parts";
import { SessionName } from "./SessionName";

export function PlannedPage({ deck, session: s, sessions, goal: inGoal, queue: together, goTask, started }: {
  deck: Deck;
  session: Session;
  sessions: Session[];
  goal: Goal | null;
  /** What it was started together with. It begins in its turn there, and not by its goal. */
  queue?: Queue | null;
  goTask: (task: string) => void;
  started: (session: string) => void;
}) {
  const task = s.task!;
  const goal = together ? null : inGoal;
  const [text, setText] = useState("");
  const [starting, setStarting] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const [sure, setSure] = useState(false);
  // Each task of the goal by its first agent's conversation, or as planned.
  const of = (id: string) => sessions.find((x) => x.task?.id === id && !x.agent);
  const waits = (task.planned?.after ?? []).map(of).filter((x): x is Session => !!x && !through(x));
  const start = (e: FormEvent) => {
    e.preventDefault();
    setStarting(true);
    setProblem(null);
    deck.startPlanned(task.id, text.trim()).then(started, (why) => { setProblem(messageOf(why)); setStarting(false); });
  };
  // What the goal will do about this task by itself (ADR-0029).
  const goalTasks = (goal?.tasks ?? []).map(of).filter((x): x is Session => !!x);
  const begun = goalTasks.filter((x) => x.kind !== "planned");
  const atWork = begun.find((x) => !through(x) && x.task?.pull?.state !== "OPEN");
  const next = goalTasks.find((x) => x.kind === "planned")?.id === s.id;
  const names = (list: Session[]) => list.map((w) => `“${w.title}”`).join(" and ");
  const blockers = (task.planned?.blockers ?? []).map((b) => `“${b.title}” (${shortKey(b.key)})`).join(" and ");
  const steps = together?.tasks.filter(of) ?? goal?.tasks ?? [];
  const queue = together ? (
    together.held ? "The queue is paused: what is left of it waits for you."
      : blockers ? `Starts by itself once ${blockers} ${task.planned!.blockers!.length > 1 ? "are" : "is"} merged.`
      : together.why ? `It could not start by itself: ${together.why}. That is tried again every minute.`
      : "Starts by itself in its turn, when one before it has a pull request.")
    : !goal ? null
    : goal.held ? "The goal is paused: its tasks wait for you."
    : !next ? null
    : begun.length === 0 ? "Nothing in this goal has begun. Start this one and the rest follow, one at a time."
    : waits.length > 0 ? `Starts by itself once ${names(waits)} ${waits.length > 1 ? "are" : "is"} merged.`
    : atWork ? `Starts by itself once “${atWork.title}” is in review.`
    : "Starts by itself within a minute.";
  const hold = (held: boolean) => deck.holdGoal(goal!.id, held).catch((why) => setProblem(messageOf(why)));
  const change = (to: { held?: boolean; atOnce?: number }) => void deck.changeQueue(together!.id, to).catch((why) => setProblem(messageOf(why)));
  const takeOut = (id: string) => void deck.removeTask(id, false).then(() => deck.refresh(), (why) => setProblem(messageOf(why)));
  const remove = () => deck.removeTask(task.id, false).then(() => deck.refresh(), (why) => setProblem(messageOf(why)));
  return (
    <div className="session planned">
      <header className="bar glass">
        <SessionName key={s.id} deck={deck} session={s} />
        <span className="place cut">{s.workspace?.name}</span>
        {task.issue && (
          <span className="pull issue" title={task.issue.title}>
            {task.issue.url ? <Link to={task.issue.url}>Issue {issueName(task.issue)}</Link> : `Issue ${issueName(task.issue)}`}
          </span>
        )}
        <span className={`word is-${s.status}`}><Mark status={s.status} label={false} />{STATUS_WORD[s.status]}</span>
        {sure ? (
          <span className="sure">
            <span role="alert">Delete this planned task?</span>
            <Button look="edged" autoFocus onClick={() => setSure(false)}>Keep</Button>
            <Button className="bad" onClick={() => void remove()}>Delete</Button>
          </span>
        ) : <Button className="square" aria-label="Delete this task" title="Delete this task" onClick={() => setSure(true)}><Icon name="bin" /></Button>}
      </header>
      <div className="page scroll">
        <div className="brief">
          {(goal || together) && (
            <section className="sheet steps-of" aria-label={goal ? `Goal ${goal.title}` : "Started together"}>
              <h3>
                <Icon name="goal" /><span className="cut">{inGoal?.title ?? "Started together"}</span>
                {together && <>
                  <Choice label="At once" value={String(together.atOnce)} options={[["1", "1"], ["2", "2"], ["3", "3"]]} onChange={(n) => change({ atOnce: Number(n) })} />
                  <Button look="edged" title={together.held ? "The next ones start by themselves again" : "The next ones wait for you"} onClick={() => change({ held: !together.held })}>{together.held ? "Go on" : "Pause"}</Button>
                </>}
                {goal && begun.length > 0 && goalTasks.some((x) => x.kind === "planned") && (
                  <Button look="edged" title={goal.held ? "Its next task starts by itself again" : "Its next task waits for you"}
                    onClick={() => void hold(!goal.held)}>{goal.held ? "Go on" : "Pause"}</Button>
                )}
              </h3>
              <ol>
                {steps.map((id, n) => {
                  const t = of(id);
                  const here = id === task.id;
                  return (
                    <li key={id} aria-current={here || undefined}>
                      <button type="button" className="line" disabled={here || !t} onClick={() => goTask(id)}>
                        <span className="n">{n + 1}</span>
                        <span className="name cut">{t?.title ?? "Deleted"}</span>
                        {t && <span className={`word is-${t.status}`}><Mark status={t.status} label={false} />{STATUS_WORD[t.status]}</span>}
                      </button>
                      {together && !here && t?.kind === "planned" && <Button className="square" aria-label={`Take ${t.title} out`} title="Take it out: it is not started" onClick={() => takeOut(id)}><Icon name="close" /></Button>}
                    </li>
                  );
                })}
              </ol>
              {goal?.summary && (
                <details>
                  <summary><Icon name="chevron" />What the discussion settled</summary>
                  <Markdown text={goal.summary} />
                </details>
              )}
            </section>
          )}
          <section aria-label="What it is to do">
            <h3 className="dim">What it is to do</h3>
            {task.planned?.brief ? <Markdown text={task.planned.brief} /> : <p className="dim">The plan said nothing more than its title.</p>}
          </section>
        </div>
        <form className="dock start" onSubmit={start}>
          {(queue || waits.length > 0) && (
            <p className="aside" role="status"><span>
              {queue}{queue && waits.length > 0 && " "}
              {waits.length > 0 && (queue?.includes("merged") ? "Starting it now does not wait." : `Starting it now does not wait for ${names(waits)}.`)}
            </span></p>
          )}
          {problem && <p className="failure" role="alert"><Mark status="failed" label={false} />{problem}</p>}
          <div className="composer glass">
            <div className="writing">
              <textarea value={text} rows={2} onChange={(e) => setText(e.target.value)} aria-label="Anything to add"
                placeholder={together ? "Anything to add. The agent starts from its issue" : "Anything to add. The agent starts from its issue, the brief and what the chat settled"} />
              <Button look="filled" type="submit" disabled={starting}>{starting ? "Starting" : "Start"}</Button>
            </div>
          </div>
        </form>
      </div>
    </div>
  );
}
