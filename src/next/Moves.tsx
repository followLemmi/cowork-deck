/** Where the issues of a project in Jira go by themselves as the work on them moves
 *  (#586). It is said once for a project, and nothing moves before it is. */
import { useEffect, useState } from "react";
import type { Deck, Ways } from "./deck";
import { messageOf } from "./host";
import { Button, Icon } from "./parts";

const STAGES = [["started", "When work begins"], ["review", "When a pull request is open"], ["done", "When it is merged"]] as const;

/** What a state of each stage is usually called, to begin with. */
const USUAL = { started: /progress|doing|develop/i, review: /review/i, done: /^(done|closed|resolved|complete)/i };
const guess = (states: string[]): Ways => ({
  started: states.find((s) => USUAL.started.test(s)) ?? null,
  review: states.find((s) => USUAL.review.test(s)) ?? null,
  done: states.find((s) => USUAL.done.test(s)) ?? null,
});

export function Moves({ deck, account, project }: { deck: Deck; account: string; project: string }) {
  const [known, set] = useState<{ states: string[]; ways: Ways | null } | null>(null);
  const [draft, write] = useState<Ways | null>(null);
  const [problem, say] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  useEffect(() => {
    let gone = false;
    // Without it the work begins all the same.
    deck.jiraStates(account, project).then((k) => { if (!gone) set(k); }, () => {});
    return () => { gone = true; };
  }, [deck, account, project]);
  if (!known) return null;
  const { states, ways } = known;
  const save = (to: Ways | null) => {
    setBusy(true);
    say(null);
    deck.saveJiraStates(account, project, to).then(() => { set({ states, ways: to }); write(null); }, (why) => say(messageOf(why))).finally(() => setBusy(false));
  };
  if (!draft) {
    const to = ways && [...new Set(STAGES.map(([id]) => ways[id]).filter(Boolean))];
    return (
      <p className="goes-to dim">
        <span>{to?.length ? <>As the work moves, issues of {project} go to <b>{to.join(", ")}</b> by themselves.</> : `Issues of ${project} stay in the state they are in.`}</span>
        <Button onClick={() => write(ways ?? guess(states))}>{to?.length ? "Change" : "Move them as the work moves"}</Button>
      </p>
    );
  }
  return (
    <div className="goes-to sheet" role="group" aria-label={`States of ${project}`}>
      <p>In Jira an issue of {project} goes to this state by itself. It is the same for all of them, and for the work that is under way.</p>
      {STAGES.map(([id, when]) => (
        <label key={id}>
          <span>{when}</span>
          <span className="pick">
            <select value={draft[id] ?? ""} onChange={(e) => write({ ...draft, [id]: e.target.value || null })}>
              <option value="">stays where it is</option>
              {states.map((s) => <option key={s}>{s}</option>)}
            </select>
            <Icon name="chevron" />
          </span>
        </label>
      ))}
      {problem && <p className="bad" role="alert">{problem}</p>}
      <div className="ends">
        {ways && <Button disabled={busy} onClick={() => save(null)}>Move nothing</Button>}
        <span className="grow" />
        <Button onClick={() => { write(null); say(null); }}>Cancel</Button>
        <Button look="filled" disabled={busy} onClick={() => save(draft)}>Save</Button>
      </div>
    </div>
  );
}
