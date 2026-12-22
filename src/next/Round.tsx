/** What comes before a task's pull request: its project's checks, then its reviews in
 *  order. The core runs them; here a person sees how far it is, skips one, or stops it. */
import { useState } from "react";
import type { Deck } from "./deck";
import { messageOf } from "./host";
import { going, type Pass, type Round, type Status, type Task } from "./model";
import { Button, Mark } from "./parts";

const MARK: Record<Pass["state"], Status> = {
  waiting: "planned", reading: "working", fixing: "working", done: "finished", skipped: "ended", failed: "failed",
};

const count = (n: number, one: string) => `${n} ${one}${n === 1 ? "" : "s"}`;

/** What is left for the person, of a round or of one review. */
export const notesOf = (passes: Pass[]) => passes.flatMap((p) => p.findings.filter((f) => !f.asked));

function wordOf(p: Pass): string {
  if (p.state === "waiting") return "Waits";
  if (p.state === "reading") return "Reading the changes";
  if (p.state === "skipped") return "Skipped";
  if (p.state === "failed") return "No answer";
  const asked = p.findings.filter((f) => f.serious).length;
  if (p.state === "fixing") return `The agent fixes ${count(asked, "thing")}`;
  const notes = notesOf([p]).length;
  return [asked > 0 && `${asked} for the agent`, notes > 0 && `${notes} for you`].filter(Boolean).join(", ") || "Nothing for you";
}

function titleOf(round: Round, task: Task): string {
  const what = task.pull?.state === "OPEN" ? "Before the push" : "Before the pull request";
  if (round.phase === "held") return `${what}: ${round.why ? "held" : "stopped"}`;
  return round.phase === "ready" ? `${what}: all through` : what;
}

export function RoundCard({ deck, task, round, open, see }: {
  deck: Deck;
  task: Task;
  round: Round;
  /** Go to a reviewer's conversation, if it is there. */
  open: (session: string) => (() => void) | null;
  /** See the notes on their lines. */
  see: () => void;
}) {
  const [problem, setProblem] = useState<string | null>(null);
  const attempt = (done: Promise<unknown>) => {
    setProblem(null);
    void done.catch((why) => setProblem(messageOf(why)));
  };
  const at = going(task);
  const notes = notesOf(round.passes).length;
  return (
    <section className="checks round" aria-label="Before the pull request">
      <h3>
        <Mark status={at ? "working" : round.phase === "ready" ? "finished" : round.why ? "needsYou" : "idle"} label={false} />
        <span className="cut">{titleOf(round, task)}</span>
        {at && <Button look="edged" onClick={() => attempt(deck.holdReviews(task.id))}>Stop</Button>}
        {round.phase === "held" && !task.doneMs && <Button look="edged" onClick={() => attempt(deck.preparePull(task.id))}>Go on</Button>}
      </h3>
      {(problem ?? round.why) && <p className={problem ? "bad" : "why"} role={problem ? "alert" : undefined}>{problem ?? round.why}</p>}
      {round.phase === "checking" && <p className="why" role="status">Running the project's checks</p>}
      {round.passes.length > 0 && (
        <ol>
          {round.passes.map((p, i) => {
            const to = p.session ? open(p.session) : null;
            const skippable = round.phase !== "ready" && (p.state === "waiting" || p.state === "reading" || p.state === "failed");
            return (
              <li key={i}>
                <Mark status={MARK[p.state]} label={false} />
                {to ? <button type="button" className="to cut" title={`${p.aim}\n\nOpens its conversation`} onClick={to}>{p.name}</button>
                  : <span className="cut" title={p.aim}>{p.name}</span>}
                <span className="dim">{wordOf(p)}</span>
                {skippable && <Button aria-label={`Skip ${p.name}`} onClick={() => attempt(deck.skipReview(task.id, i))}>Skip</Button>}
              </li>
            );
          })}
        </ol>
      )}
      {notes > 0 && <Button look="edged" className="see" onClick={see}>See {count(notes, "note")} in the changes</Button>}
    </section>
  );
}
