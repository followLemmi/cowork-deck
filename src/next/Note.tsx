/** What a finished task leaves in the project's memory. */
import { useEffect, useState } from "react";
import type { Deck } from "./deck";
import { messageOf } from "./host";
import { Markdown } from "./Markdown";
import type { NoteOf } from "./notes";
import { Button, Mark } from "./parts";

/** What it takes to write one, said wherever it is asked for. */
export const COST = "Claude Haiku reads what was said, on your Claude account.";

/** How it stands with a note of `session`, or `null` until that is known and where a
 *  daemon knows of none. `now` is what it may change with. */
export function useNote(deck: Deck, session: string, now: unknown): [NoteOf | null, (of: NoteOf) => void] {
  const [of, set] = useState<NoteOf | null>(null);
  useEffect(() => {
    let left = false;
    const look = () => void deck.notes.of(session).then((n) => { if (!left) set(n); }, () => {});
    look();
    const off = deck.notes.watch(look);
    return () => { left = true; off(); };
  }, [deck, session, now]);
  return [of, set];
}

export function NoteLine({ deck, session, now }: { deck: Deck; session: string; now: unknown }) {
  const [of, set] = useNote(deck, session, now);
  const [problem, setProblem] = useState<string | null>(null);
  const [text, show] = useState<string | null>(null);
  if (!of) return null;
  const { last, always } = of;
  const attempt = (done: Promise<unknown>) => {
    setProblem(null);
    done.catch((why) => setProblem(messageOf(why)));
  };
  const leave = () => attempt(deck.notes.leave(session).then(set));
  const row = (said: React.ReactNode, buttons?: React.ReactNode, status?: "working" | "finished" | "failed") => (
    <section className="memo" aria-label="Note in the project's memory">
      <div className="memo-row" role="status">
        {status && <Mark status={status} label={false} />}
        <span>{said}</span>
        {buttons}
      </div>
      {problem && <p className="bad" role="alert">{problem}</p>}
      {text !== null && <div className="memo-text"><Markdown text={text} /></div>}
    </section>
  );
  if (last?.state === "queued" || last?.state === "running") return row("Writing a note for the project's memory", null, "working");
  if (last?.state === "failed") {
    return row(<>The note for the project's memory was not written.{last.error && <span className="dim memo-why">{last.error}</span>}</>,
      <Button look="edged" title={COST} onClick={() => attempt(deck.notes.again(last.job))}>Try again</Button>, "failed");
  }
  // One that was asked for before the task was taken up again says nothing of what came since.
  if (last && !of.fresh) {
    const { path } = last;
    if (!path) return row("There was nothing here worth a note.");
    return row("The project's memory has a note of this", <>
      {always && <Button title="Finished tasks leave no note from here on" onClick={() => attempt(deck.notes.answer(false))}>Stop leaving notes</Button>}
      <Button look="edged" aria-expanded={text !== null} onClick={() => (text !== null ? show(null) : attempt(deck.notes.read(path).then(show)))}>{text !== null ? "Close" : "Read it"}</Button>
    </>, "finished");
  }
  if (of.not || !of.fresh || always === false) return null;
  if (always) return row("This task left no note in the project's memory.", <Button look="edged" title={COST} onClick={leave}>Leave a note</Button>);
  return row(<>Keep what came of this in the project's memory? <span className="dim">{COST}</span></>, <>
    <Button onClick={() => attempt(deck.notes.answer(false))}>Never</Button>
    <Button title="Every task leaves a note when it is done" onClick={() => attempt(deck.notes.answer(true).then(leave))}>After every task</Button>
    <Button look="edged" onClick={leave}>Leave a note</Button>
  </>);
}
