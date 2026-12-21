/** A plan a chat's agent drafted, which the person edits and makes into a goal
 *  with its tasks in one action (ADR-0029). Nothing starts by being made. */
import { createContext, useContext, useState, type FormEvent } from "react";
import { messageOf } from "./host";
import { Markdown } from "./Markdown";
import type { Goal, Plan } from "./model";
import { Button, Icon, Mark } from "./parts";

/** What a chat that may be planned in gives its feed. */
export interface Planning {
  session: string;
  goals: Goal[];
  create: (plan: Plan) => Promise<{ note: string | null }>;
  /** Show the goal's first task. */
  open: (goal: Goal) => void;
}

export const PlanIn = createContext<Planning | null>(null);

const FENCE = /```plan[^\S\n]*\n([\s\S]*?)(?:\n```|$)/;

/** The text around a plan, and the plan as the agent wrote it, which counts its
 *  steps from 1. `plan` is `null` while it is being written, or if it is no plan. */
export function planIn(text: string): { before: string; plan: Plan | null; writing: boolean; after: string } | null {
  const found = FENCE.exec(text);
  if (!found) return null;
  const before = text.slice(0, found.index);
  const after = text.slice(found.index + found[0].length);
  const closed = found[0].trimEnd().endsWith("\n```");
  if (!closed) return { before, plan: null, writing: true, after: "" };
  return { before, plan: readPlan(found[1]), writing: false, after };
}

function readPlan(json: string): Plan | null {
  try {
    const raw = JSON.parse(json) as { title?: unknown; tasks?: unknown };
    if (typeof raw.title !== "string" || !Array.isArray(raw.tasks) || raw.tasks.length === 0) return null;
    const tasks = raw.tasks.map((t: { title?: unknown; brief?: unknown; after?: unknown }, i: number) => ({
      title: String(t.title ?? ""),
      brief: String(t.brief ?? ""),
      after: (Array.isArray(t.after) ? t.after : []).map((n) => Number(n) - 1).filter((n) => Number.isInteger(n) && n >= 0 && n < i),
    }));
    return { title: raw.title, tasks };
  } catch {
    return null;
  }
}

/** A step while it is edited: `key` stays with it as it moves, and so does what it waits for. */
interface Draft { key: number; title: string; brief: string; after: number[] }

const drafts = (plan: Plan): Draft[] => plan.tasks.map((t, i) => ({ key: i, title: t.title, brief: t.brief, after: t.after }));

/** What `create_plan` is sent: places again, and only of steps that are still before. */
export function planOf(title: string, steps: Draft[]): Plan {
  const place = new Map(steps.map((s, i) => [s.key, i]));
  return {
    title: title.trim(),
    tasks: steps.map((s, i) => ({
      title: s.title.trim(),
      brief: s.brief.trim(),
      after: s.after.map((k) => place.get(k)).filter((n): n is number => n !== undefined && n < i),
    })),
  };
}

const tasks = (n: number) => (n === 1 ? "1 task" : `${n} tasks`);

function PlanCard({ plan, planning }: { plan: Plan; planning: Planning }) {
  const [title, setTitle] = useState(plan.title);
  const [steps, setSteps] = useState(() => drafts(plan));
  const [making, setMaking] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const [note, setNote] = useState<string | null>(null);
  // Made already, here or before the page was opened again.
  const made = planning.goals.find((g) => g.chat === planning.session && g.title === plan.title.trim())
    ?? planning.goals.find((g) => g.chat === planning.session && g.title === title.trim());

  if (made) {
    return (
      <section className="plan sheet made" aria-label="Plan">
        <h3><Mark status="finished" label={false} /><span className="cut">Goal “{made.title}”, with {tasks(made.tasks.length)}</span></h3>
        {note && <p className="dim">{note}</p>}
        <Button look="edged" onClick={() => planning.open(made)}>Open the first task</Button>
      </section>
    );
  }

  const change = (key: number, what: Partial<Draft>) => setSteps((all) => all.map((s) => (s.key === key ? { ...s, ...what } : s)));
  const move = (at: number, by: number) => setSteps((all) => {
    const to = at + by;
    if (to < 0 || to >= all.length) return all;
    const next = [...all];
    [next[at], next[to]] = [next[to], next[at]];
    return next;
  });
  const drop = (key: number) => setSteps((all) => all.filter((s) => s.key !== key).map((s) => ({ ...s, after: s.after.filter((k) => k !== key) })));
  const final = planOf(title, steps);
  const empty = !final.title || final.tasks.some((t) => !t.title);
  const submit = (e: FormEvent) => {
    e.preventDefault();
    if (empty || making) return;
    setMaking(true);
    setProblem(null);
    planning.create(final).then((done) => { setNote(done.note); setTitle(final.title); }, (why) => setProblem(messageOf(why))).finally(() => setMaking(false));
  };
  return (
    <form className="plan sheet" aria-label="Plan" onSubmit={submit}>
      <label className="goal">
        <span className="dim">Goal</span>
        <input value={title} onChange={(e) => setTitle(e.target.value)} aria-label="Goal" />
      </label>
      <ol>
        {steps.map((s, i) => {
          const waits = planOf(title, steps).tasks[i].after;
          return (
            <li key={s.key}>
              <span className="n">{i + 1}</span>
              <div className="what">
                <input value={s.title} onChange={(e) => change(s.key, { title: e.target.value })} aria-label={`Task ${i + 1}`} placeholder="What it is" />
                <textarea value={s.brief} rows={Math.min(6, Math.max(2, Math.ceil(s.brief.length / 70)))}
                  onChange={(e) => change(s.key, { brief: e.target.value })} aria-label={`What task ${i + 1} builds`} placeholder="What to build, and how to tell it is done" />
                {i > 0 && (
                  <label className="after">
                    <input type="checkbox" checked={waits.length > 0}
                      onChange={(e) => change(s.key, { after: e.target.checked ? [steps[i - 1].key] : [] })} />
                    {waits.length > 1 || (waits.length === 1 && waits[0] !== i - 1)
                      ? `Starts once ${waits.map((n) => n + 1).join(" and ")} ${waits.length > 1 ? "are" : "is"} merged`
                      : "Starts once the one above is merged"}
                  </label>
                )}
              </div>
              <span className="moves">
                <Button className="square" aria-label={`Move task ${i + 1} up`} title="Up" disabled={i === 0} onClick={() => move(i, -1)}><Icon name="up" /></Button>
                <Button className="square" aria-label={`Move task ${i + 1} down`} title="Down" disabled={i === steps.length - 1} onClick={() => move(i, 1)}><Icon name="down" /></Button>
                <Button className="square" aria-label={`Leave task ${i + 1} out`} title="Leave it out" disabled={steps.length === 1} onClick={() => drop(s.key)}><Icon name="close" /></Button>
              </span>
            </li>
          );
        })}
      </ol>
      {problem && <p className="bad" role="alert">{problem}</p>}
      <footer>
        <span className="dim">Each gets an issue in the tracker. None starts until you start it.</span>
        <Button look="filled" type="submit" disabled={empty || making}>{making ? "Making" : `Make the goal and ${tasks(steps.length)}`}</Button>
      </footer>
    </form>
  );
}

/** What an agent wrote, with its plan as a card where the chat can be planned in. */
export function PlannedText({ text }: { text: string }) {
  const planning = useContext(PlanIn);
  const found = planning && planIn(text);
  if (!planning || !found || (!found.plan && !found.writing)) return <Markdown text={text} />;
  return (
    <>
      {found.before.trim() && <Markdown text={found.before} />}
      {found.plan ? <PlanCard plan={found.plan} planning={planning} />
        : <p className="doing"><Mark status="working" label={false} />Drafting a plan</p>}
      {found.after.trim() && <Markdown text={found.after} />}
    </>
  );
}
