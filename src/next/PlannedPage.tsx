/** A task that is planned and not begun: what it is to do, where it stands in its
 *  goal, and the one action that begins it. */
import { useState, type FormEvent } from "react";
import type { Deck } from "./deck";
import { messageOf } from "./host";
import { Link, Markdown } from "./Markdown";
import { STATUS_WORD, type Goal, type Session } from "./model";
import { issueName } from "./New";
import { through } from "./Overview";
import { Button, Icon, Mark } from "./parts";


export function PlannedPage({ deck, session: s, sessions, goal, goTask, started }: {
  deck: Deck;
  session: Session;
  sessions: Session[];
  goal: Goal | null;
  goTask: (task: string) => void;
  started: (session: string) => void;
}) {
  const task = s.task!;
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
  const remove = () => deck.removeTask(task.id, false).then(() => deck.refresh(), (why) => setProblem(messageOf(why)));
  return (
    <div className="session planned">
      <header className="bar glass">
        <h2 className="cut" title={s.title}>{s.title}</h2>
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
          {goal && (
            <section className="sheet steps-of" aria-label={`Goal ${goal.title}`}>
              <h3><Icon name="goal" /><span className="cut">{goal.title}</span></h3>
              <ol>
                {goal.tasks.map((id, n) => {
                  const t = of(id);
                  const here = id === task.id;
                  return (
                    <li key={id} aria-current={here || undefined}>
                      <button type="button" className="line" disabled={here || !t} onClick={() => goTask(id)}>
                        <span className="n">{n + 1}</span>
                        <span className="name cut">{t?.title ?? "Deleted"}</span>
                        {t && <span className={`word is-${t.status}`}><Mark status={t.status} label={false} />{STATUS_WORD[t.status]}</span>}
                      </button>
                    </li>
                  );
                })}
              </ol>
              {goal.summary && (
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
          {waits.length > 0 && (
            <p className="aside" role="status"><span>
              It was to wait for {waits.map((w) => `“${w.title}”`).join(" and ")} to be merged. Starting it now begins it anyway.
            </span></p>
          )}
          {problem && <p className="failure" role="alert"><Mark status="failed" label={false} />{problem}</p>}
          <div className="composer glass">
            <div className="writing">
              <textarea value={text} rows={2} onChange={(e) => setText(e.target.value)} aria-label="Anything to add"
                placeholder="Anything to add. The agent starts from its issue, the brief and what the chat settled" />
              <Button look="filled" type="submit" disabled={starting}>{starting ? "Starting" : "Start"}</Button>
            </div>
          </div>
        </form>
      </div>
    </div>
  );
}
