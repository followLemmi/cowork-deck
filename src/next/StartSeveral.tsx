/** Several issues started with one action (ADR-0030): which of them, in which project
 *  each has its code, and how many are at work at once. Or one talk about them all. */
import { useCallback, useEffect, useState, type FormEvent } from "react";
import type { Deck, Start } from "./deck";
import { isHub, longKey, shortKey } from "./github";
import { messageOf } from "./host";
import type { JiraCard } from "./jira-board";
import { Moves } from "./Moves";
import { trackersOf, type Workspace } from "./model";
import { Button, Choice, Icon, Mark } from "./parts";

/** An issue picked on the Work page or in a plan. */
export interface Picked { account: string; site: string; card: JiraCard }

/** What a start of several begins with. */
export interface Several {
  picks: Picked[];
  /** Whether they are what was chosen, or what there is to choose from. */
  chosen: boolean;
  /** What they are parts of, or the plan they are in. */
  of?: string;
}

/** As many as the core starts together. */
const MOST = 20;
/** What a task is told where the person has nothing to add. */
export const DO_IT = "Do what the issue asks.";

type CodeOf = (account: string, project: string) => Promise<string | null>;

const groupOf = (p: Picked) => `${p.account} ${p.card.project}`;

/** Which project here has the code of each. It is known where one is bound to the
 *  issue's project, and else from the last time. Chosen for one, it goes for the
 *  others of that project which had none. */
export function useCode(picks: Picked[], workspaces: Workspace[], codeOf?: CodeOf) {
  const [own, setOwn] = useState<Record<string, string>>({});
  const [last, setLast] = useState<Record<string, string>>({});
  const groups = [...new Set(picks.map(groupOf))].join("\n");
  useEffect(() => {
    let gone = false;
    for (const p of new Map(picks.map((p) => [groupOf(p), p])).values()) {
      codeOf?.(p.account, p.card.project).then((id) => { if (!gone && id) setLast((was) => ({ [groupOf(p)]: id, ...was })); }, () => {});
    }
    return () => { gone = true; };
    // The groups by their names, since the picks are others every time.
  }, [codeOf, groups]);
  const here = (id?: string) => (workspaces.some((w) => w.id === id) ? id : undefined);
  const known = (p: Picked) => {
    const bound = workspaces.filter((w) => trackersOf(w).some((t) => t.type === "jira" && t.site === p.site && t.project === p.card.project));
    return (bound.length === 1 ? bound[0].id : here(last[groupOf(p)])) ?? "";
  };
  const of = (p: Picked) => here(own[p.card.url]) ?? known(p);
  const choose = useCallback((p: Picked, id: string, first: boolean) => {
    if (first) setLast((was) => ({ ...was, [groupOf(p)]: id }));
    else setOwn((was) => ({ ...was, [p.card.url]: id }));
  }, []);
  return { of, choose: (p: Picked, id: string) => choose(p, id, !known(p)) };
}

export function CodePick({ label, value, workspaces, change }: { label: string; value: string; workspaces: Workspace[]; change: (id: string) => void }) {
  return (
    <span className="pick">
      <select aria-label={label} value={value} onChange={(e) => change(e.target.value)}>
        {!value && <option value="">Choose one</option>}
        {workspaces.map((w) => <option key={w.id} value={w.id}>{w.name}</option>)}
      </select>
      <Icon name="chevron" />
    </span>
  );
}

export function StartSeveral({ several: { picks, chosen, of }, workspaces, deck, codeOf, started, talk }: {
  several: Several;
  workspaces: Workspace[];
  deck: Deck;
  codeOf?: CodeOf;
  /** Told the first of the tasks. */
  started: (task: string) => void;
  talk: (what: Start, text: string) => Promise<unknown>;
}) {
  const [ticked, tick] = useState(() => new Set(chosen ? picks.slice(0, MOST).map((p) => p.card.url) : []));
  const [kind, setKind] = useState<"task" | "chat">("task");
  const [atOnce, setAtOnce] = useState<"1" | "2" | "3">("1");
  const [text, write] = useState("");
  const [busy, setBusy] = useState(false);
  const [problem, say] = useState<string | null>(null);
  const code = useCode(picks, workspaces, codeOf);
  const mine = picks.filter((p) => ticked.has(p.card.url));
  const lost = mine.filter((p) => !code.of(p));
  const all = mine.length === picks.length;
  const issues = mine.map((p) => ({ account: p.account, issue: p.card.key }));
  const go = async (e: FormEvent) => {
    e.preventDefault();
    setBusy(true);
    say(null);
    try {
      if (kind === "chat") await talk({ kind, workspaceId: code.of(mine[0]) || null, issues }, text.trim());
      else started((await deck.startParts(mine.map((p) => ({ account: p.account, issue: p.card.key, workspaceId: code.of(p) })), Number(atOnce), text.trim())).tasks[0].id);
    } catch (why) {
      say(messageOf(why));
      setBusy(false);
    }
  };
  const why = !mine.length ? "Choose what to start."
    : mine.length > MOST ? `No more than ${MOST} can be started together.`
    : kind === "chat" ? (text.trim() ? null : "Say what you want to talk about.")
    : lost.length ? `Choose the project that has the code of ${shortKey(lost[0].card.key)}.` : null;
  return (
    <div className="page scroll batch">
      <form onSubmit={(e) => void go(e)}>
        <header>
          <h2 className="title">{of ? `Start work on ${of}` : "Start work on several issues"}</h2>
          <p>{kind === "task"
            ? "Each gets an agent, a copy and a pull request of its own. They begin in this order, and the next begins when one before it has a pull request. One that is blocked by another waits until that is merged."
            : "One chat is told what all of them say. Its agent can read the code and changes nothing."}</p>
        </header>
        <div className="batch-how">
          <Choice label="Begin" hidden value={kind} options={[["task", "Work"], ["chat", "Talk first"]]} onChange={setKind} />
          {kind === "task" && <Choice label="At work at once" value={atOnce} options={[["1", "1"], ["2", "2"], ["3", "3"]]} onChange={setAtOnce} />}
          <span className="grow" />
          {picks.length > 1 && <Button onClick={() => tick(new Set(all ? [] : picks.map((p) => p.card.url)))}>{all ? "Choose none" : "Choose all"}</Button>}
        </div>
        <ul className="sheet about" aria-label="What to start">
          {picks.map((p) => {
            const { card } = p;
            const on = ticked.has(card.url);
            return (
              <li key={card.url} data-off={!on || undefined}>
                <label>
                  <input type="checkbox" className="pick-one" checked={on} aria-label={`Choose ${card.key}`} onChange={() => tick((was) => { const now = new Set(was); if (!now.delete(card.url)) now.add(card.url); return now; })} />
                  <span className="mono dim key" title={longKey(card.key)}>{shortKey(card.key)}</span>
                  <span className="cut name" title={card.title}>{card.title}</span>
                  <span className="dim cut state">{card.state.name}</span>
                </label>
                {kind === "task" && <CodePick label={`Project of ${card.key}`} value={code.of(p)} workspaces={workspaces} change={(id) => code.choose(p, id)} />}
              </li>
            );
          })}
        </ul>
        {kind === "task" && [...new Map(mine.filter((p) => !isHub(p.account)).map((p) => [groupOf(p), p])).values()].map((p) => <Moves key={groupOf(p)} deck={deck} account={p.account} project={p.card.project} />)}
        <div className="dock start">
          {problem && <p className="failure" role="alert"><Mark status="failed" label={false} />{problem}</p>}
          <div className="composer glass">
            <div className="writing">
              <textarea rows={2} value={text} onChange={(e) => write(e.target.value)} aria-label={kind === "task" ? "Anything to add" : "Message"}
                placeholder={kind === "task" ? "Anything to add, told to each of them" : "What do you want to talk about?"} />
              <Button look="filled" type="submit" disabled={busy || !!why} title={why ?? undefined}>{busy ? "Starting" : kind === "chat" ? "Start the chat" : mine.length ? `Start ${mine.length}` : "Start"}</Button>
            </div>
          </div>
          {why && <p className="dim how" role="status">{why}</p>}
        </div>
      </form>
    </div>
  );
}
