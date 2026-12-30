/** Issues go to a session (ADR-0035, #741): to one that is open, or to a new one. What they
 *  say goes into the message as files, and the person writes what they want beside it. */
import { useMemo, useState } from "react";
import type { Deck } from "./deck";
import { addToDraft, attach, draftOf } from "./drafts";
import type { OnMachine } from "./everywhere";
import { isHub, longKey, shortKey } from "./github";
import { messageOf } from "./host";
import { Moves } from "./Moves";
import { Button, Mark } from "./parts";
import { CodePick, useCode, type Several } from "./CodePick";

/** As many as the core reads together. */
const MOST = 20;
/** Where the code of an issue's project was the last time, on whichever machine. */
const lastOf = (account: string, project: string) => `cowork.code ${account} ${project}`;
/** Said where nothing was written yet. */
const DO_THEM = "Do what the attached issues ask.", DO_IT = "Do what the attached issue asks.";

export function Give({ several: { picks, chosen, of }, machines, deck, fresh, open }: {
  several: Several;
  /** All that have projects: what is given goes to where its code is. */
  machines: OnMachine[];
  /** The one that knows the trackers. */
  deck: Deck;
  /** Go to where one begins, in a project. */
  fresh: (workspace: string, machine: string | null) => void;
  open: (session: string, machine: string | null) => void;
}) {
  const [ticked, tick] = useState(() => new Set(chosen ? picks.slice(0, MOST).map((p) => p.card.url) : []));
  const [busy, setBusy] = useState(false);
  const [problem, say] = useState<string | null>(null);
  // One project may be on two machines under one id.
  const { workspaces, sessions, whereOf, codeOf } = useMemo(() => {
    const own = machines.findIndex((m) => m.deck === deck);
    const name = (n: number, id: string) => (n === own ? id : `${n} ${id}`);
    const there = machines.map((m, n) => m.workspaces.filter((w) => w.path && m.state.known?.chats).map((w) => ({ ...w, id: name(n, w.id) })));
    return {
      workspaces: there,
      sessions: machines.flatMap((m, n) => m.sessions.filter((s) => s.pool && s.workspace && s.status !== "done").map((s) => ({ s, m, in: name(n, s.workspace!.id) }))),
      whereOf: (id: string) => { const [, n = own, of = id] = /^(\d+) (.+)$/.exec(id) ?? []; return { m: machines[Number(n)], workspace: of }; },
      codeOf: async (account: string, project: string) => {
        const [machine, workspace] = JSON.parse(localStorage.getItem(lastOf(account, project)) ?? "[]") as string[];
        const n = machines.findIndex((m) => (m.machine ?? "") === machine);
        if (n >= 0) return name(n, workspace);
        const id = await deck.jiraCode(account, project);
        return id;
      },
    };
  }, [machines, deck]);
  const code = useCode(picks, workspaces.flat(), codeOf);
  const mine = picks.filter((p) => ticked.has(p.card.url));
  const first = mine[0] ?? picks[0];
  const project = code.of(first);
  const all = mine.length === picks.length;
  const take = (id: string, project: string, then: (at: ReturnType<typeof whereOf>) => void) => async () => {
    setBusy(true);
    say(null);
    try {
      const at = whereOf(project);
      const issues = mine.map((p) => ({ account: p.account, issue: p.card.key }));
      const text = draftOf(id).text ? "" : issues.length > 1 ? DO_THEM : DO_IT;
      if (at.m.deck === deck) addToDraft(id, text, false, await deck.attachIssues(issues, at.workspace));
      else {
        // That machine need not know the tracker: what the issues say is read here and carried over.
        const told = await deck.tellIssues(issues);
        addToDraft(id, text);
        attach(id, at.m.deck.host, told.map((t) => new File([t.text], t.name, { type: "text/markdown" })));
      }
      for (const p of mine) localStorage.setItem(lastOf(p.account, p.card.project), JSON.stringify([at.m.machine ?? "", at.workspace]));
      then(at);
    } catch (why) {
      say(messageOf(why));
      setBusy(false);
    }
  };
  // Those of the project first, and of each the newest.
  const others = [...sessions].sort((a, b) => Number(b.in === project) - Number(a.in === project) || b.s.startedMs - a.s.startedMs);
  const many = machines.length > 1;
  // Issues are moved by the machine that knows the tracker, as its own sessions go on.
  const moves = !project || whereOf(project).m.deck === deck;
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
        {moves && [...new Map(mine.filter((p) => !isHub(p.account)).map((p) => [`${p.account} ${p.card.project}`, p])).values()].map((p) => <Moves key={p.card.project} deck={deck} account={p.account} project={p.card.project} />)}
        {problem && <p className="failure" role="alert"><Mark status="failed" label={false} />{problem}</p>}
        <section className="sheet give-new" aria-label="A new session">
          <span>A new session in</span>
          <CodePick label="Project" value={project} workspaces={workspaces.flat()} groups={many ? workspaces.map((of, n) => ({ name: machines[n].name, of })) : undefined} change={(to) => code.choose(first, to)} />
          <Button look="filled" disabled={off || !project} title={why ?? (project ? undefined : `Choose the project that has the code of ${first.card.project}.`)} onClick={take("new", project, (at) => fresh(at.workspace, at.m.machine))}>{busy ? "Reading them" : "New session"}</Button>
        </section>
        {others.length > 0 && (
          <section aria-label="Sessions that are open">
            <h3>Or one that is open</h3>
            <ul className="sheet give-open">
              {others.map(({ s, m, in: project }) => (
                <li key={s.id}>
                  <button type="button" disabled={off} onClick={take(s.id, project, () => open(s.id, m.machine))}>
                    <Mark status={s.status} /><span className="cut name">{s.title}</span><span className="dim cut">{many ? `${s.workspace!.name} on ${m.name}` : s.workspace!.name}</span>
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
