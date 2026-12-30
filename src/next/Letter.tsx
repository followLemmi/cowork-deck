/** What agents write to each other, set so that a person can read it too: who wrote it and
 *  about which task, the text with its points apart, and what the deck added to it. */
import { useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { Markdown } from "./Markdown";
import { Button, Icon } from "./parts";

/** Taller than this, in pixels, it is folded until somebody wants all of it. */
const TALL = 420;
/** What is folded away is more than the button that brings it back. */
const WORTH = 80;

/** What `task_stopped` in the core writes when the agent of a task has stopped. */
export interface Report { task: number; of?: number; state: string; branch: string; text: string; note: string | null }

const STOPPED = /^Task (\d+) has stopped \(([^)]*)\), on the branch (\S*?)\. Its last message:\n\n([^]*)$/;
const REVIEWED = /^The review (\d+) of task (\d+) is over \(([^)]*)\)\. It says:\n\n([^]*)$/;
const NOTE = /\n\n\(From cowork-deck: ([^]*?)\)\s*$/;

/** What the core ends the brief of every task in a pool with (`CHILD`). */
const RULES = /\n\n(This task is one of a pool\. [^]*)$/;

/** `text` taken apart, if it says how a task went. */
export function reportOf(text: string): Report | null {
  const note = NOTE.exec(text)?.[1] ?? null;
  const said = note === null ? text : text.replace(NOTE, "");
  const task = STOPPED.exec(said);
  if (task) return { task: Number(task[1]), state: task[2], branch: task[3], text: task[4], note };
  const review = REVIEWED.exec(said);
  return review && { task: Number(review[1]), of: Number(review[2]), state: review[3], branch: "", text: review[4], note };
}

/** Its beginning, and the rest when it is asked for. */
export function Folding({ children }: { children: ReactNode }) {
  const box = useRef<HTMLDivElement>(null);
  const [tall, setTall] = useState(false);
  const [open, setOpen] = useState(false);
  useLayoutEffect(() => {
    const inside = box.current!.firstElementChild!;
    const measure = () => setTall(inside.getBoundingClientRect().height > TALL + WORTH);
    measure();
    if (typeof ResizeObserver === "undefined") return;
    const seen = new ResizeObserver(measure);
    seen.observe(inside);
    return () => seen.disconnect();
  }, []);
  return <>
    <div className={`folding${tall && !open ? " is-folded" : ""}`} ref={box} style={tall && !open ? { maxHeight: TALL } : undefined}><div>{children}</div></div>
    {tall && <Button className="unfold" aria-expanded={open} onClick={() => setOpen(!open)}>{open ? "Show less" : "Show all of it"}</Button>}
  </>;
}

const capital = (s: string) => s.charAt(0).toUpperCase() + s.slice(1);

/** The text of a message between agents. */
export function LetterText({ text }: { text: string }) {
  const report = reportOf(text);
  const rules = report ? null : RULES.exec(text)?.[1];
  const words = report?.text ?? (rules ? text.replace(RULES, "") : text);
  return (
    <div className="letter-text">
      {report && (
        <p className="letter-of">
          <b>{report.of ? `Review of task ${report.of}` : `Task ${report.task}`}</b>
          <span className={report.state === "failed" ? "bad" : undefined}>{capital(report.state)}</span>
          {report.branch && <span className="mono cut" title={report.branch}><Icon name="branch" />{report.branch}</span>}
        </p>
      )}
      <Folding><Markdown letter text={words.trim() || "It said nothing."} /></Folding>
      {rules && <details className="letter-rules"><summary><Icon name="chevron" />What every task is told</summary><p>{rules}</p></details>}
      {report?.note && <p className="letter-note"><Icon name="goal" /><span>{capital(report.note)}</span></p>}
    </div>
  );
}
