/** Issues go to a session (ADR-0035, #741): to one that is open, or to a new one. What they
 *  say goes into the message as files, and the person writes what they want beside it. */
import { useState } from "react";
import type { Deck } from "./deck";
import { addToDraft, draftOf } from "./drafts";
import { isHub, longKey, shortKey } from "./github";
import { messageOf } from "./host";
import type { Session, Workspace } from "./model";
import { Moves } from "./Moves";
import { Button, Mark } from "./parts";
import { CodePick, useCode, type Several } from "./StartSeveral";

/** As many as the core reads together. */
const MOST = 20;
/** Said where nothing was written yet. */
const DO_THEM = "Do what the attached issues ask.", DO_IT = "Do what the attached issue asks.";

export function Give({ several: { picks, chosen, of }, workspaces, sessions, deck, fresh, open }: {
  several: Several;
  workspaces: Workspace[];
  sessions: Session[];
  deck: Deck;
  /** Go to where one begins, in a project. */
  fresh: (workspace: string) => void;
  open: (session: string) => void;
}) {
  const [ticked, tick] = useState(() => new Set(chosen ? picks.slice(0, MOST).map((p) => p.card.url) : []));
  const [busy, setBusy] = useState(false);
  const [problem, say] = useState<string | null>(null);
  const code = useCode(picks, workspaces, deck.jiraCode);
  const mine = picks.filter((p) => ticked.has(p.card.url));
  const first = mine[0] ?? picks[0];
  const project = code.of(first);
  const all = mine.length === picks.length;
  const take = (id: string, workspace: string | null, then: () => void) => async () => {
    setBusy(true);
    say(null);
    try {
      const files = await deck.attachIssues(mine.map((p) => ({ account: p.account, issue: p.card.key })), workspace);
      addToDraft(id, draftOf(id).text ? "" : files.length > 1 ? DO_THEM : DO_IT, false, files);
      then();
    } catch (why) {
      say(messageOf(why));
      setBusy(false);
    }
  };
  // Those of the project first, and of each the newest.
  const others = sessions.filter((s) => s.pool && s.workspace && s.status !== "done")
    .sort((a, b) => Number(b.workspace!.id === project) - Number(a.workspace!.id === project) || b.startedMs - a.startedMs);
  const why = !mine.length ? "Choose what to give." : mine.length > MOST ? `No more than ${MOST} can be given at once.` : null;
  const off = busy || !!why;
  return (
    <div className="page scroll batch give">
      <div className="give-to">
        <header>
          <h2 className="title">{picks.length === 1 ? picks[0].card.title : of ? `Give work on ${of} to a session` : "Give issues to a session"}</h2>
          <p>{picks.length === 1 ? `${longKey(picks[0].card.key)}. ` : ""}A session looks into the code, splits the work as it sees fit, and gives it to agents of its own. You can write something beside it before it is sent.</p>
        </header>
        {picks.length > 1 && <>
          <div className="batch-how"><span className="grow" /><Button onClick={() => tick(new Set(all ? [] : picks.map((p) => p.card.url)))}>{all ? "Choose none" : "Choose all"}</Button></div>
          <ul className="sheet about" aria-label="What to give">
            {picks.map(({ card }) => (
              <li key={card.url} data-off={!ticked.has(card.url) || undefined}>
                <label>
                  <input type="checkbox" className="pick-one" checked={ticked.has(card.url)} aria-label={`Choose ${card.key}`} onChange={() => tick((was) => { const now = new Set(was); if (!now.delete(card.url)) now.add(card.url); return now; })} />
                  <span className="mono dim key" title={longKey(card.key)}>{shortKey(card.key)}</span>
                  <span className="cut name" title={card.title}>{card.title}</span>
                  <span className="dim cut state">{card.state.name}</span>
                </label>
              </li>
            ))}
          </ul>
        </>}
        {[...new Map(mine.filter((p) => !isHub(p.account)).map((p) => [`${p.account} ${p.card.project}`, p])).values()].map((p) => <Moves key={p.card.project} deck={deck} account={p.account} project={p.card.project} />)}
        {problem && <p className="failure" role="alert"><Mark status="failed" label={false} />{problem}</p>}
        <section className="sheet give-new" aria-label="A new session">
          <span>A new session in</span>
          <CodePick label="Project" value={project} workspaces={workspaces} change={(to) => code.choose(first, to)} />
          <Button look="filled" disabled={off || !project} title={why ?? (project ? undefined : `Choose the project that has the code of ${first.card.project}.`)} onClick={take("new", project, () => fresh(project))}>{busy ? "Reading them" : "New session"}</Button>
        </section>
        {others.length > 0 && (
          <section aria-label="Sessions that are open">
            <h3>Or one that is open</h3>
            <ul className="sheet give-open">
              {others.map((s) => (
                <li key={s.id}>
                  <button type="button" disabled={off} onClick={take(s.id, s.workspace!.id, () => open(s.id))}>
                    <Mark status={s.status} /><span className="cut name">{s.title}</span><span className="dim cut">{s.workspace!.name}</span>
                  </button>
                </li>
              ))}
            </ul>
          </section>
        )}
        {why && <p className="dim how" role="status">{why}</p>}
      </div>
    </div>
  );
}
