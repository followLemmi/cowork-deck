/** Where everything is: each goal with its sessions, whichever projects they are in, and
 *  each workspace with the others. A row keeps its
 *  place whatever happens to the session; what needs a person is `Overview`'s. */
import type { KeyboardEvent, ReactNode } from "react";
import type { Place } from "./App";
import { newestRuns, wanting, type Goal, type Session, type Workspace } from "./model";
import { FAVOURITES, idOf, useLists } from "./lists";
import { FindButton } from "./Finder";
import { Button, Icon, Mark } from "./parts";

interface Props {
  workspaces: Workspace[];
  sessions: Session[];
  /** Those held on the person's other computers. */
  talks?: Session[];
  /** Those on other machines that sessions here started. */
  far?: Session[];
  /** What several of them add up to, wherever each is. */
  goals?: Goal[];
  openGoal?: (goal: Goal) => void;
  canChat: boolean;
  /** Tasks, and so recipes, are there. */
  canTask: boolean;
  /** A tracker is connected, so there is something to put in a plan. */
  listed?: boolean;
  /** Some project here is from GitHub. */
  hosted?: boolean;
  /** What the sync wants of a person, in words. */
  synced?: string | null;
  place: Place;
  go: (to: Place) => void;
  /** Open the way to anything by its name. */
  find?: () => void;
  /** Which machine this is, under the header. */
  machine?: ReactNode;
}

/** Arrows go from row to row, so that the list is not walked by Tab alone. */
function walk(e: KeyboardEvent<HTMLElement>): void {
  const step = { ArrowDown: 1, ArrowUp: -1 }[e.key];
  if (!step) return;
  const rows = [...e.currentTarget.querySelectorAll<HTMLElement>(".row, .goal-name")];
  const at = rows.indexOf(document.activeElement as HTMLElement);
  if (at < 0) return;
  e.preventDefault();
  rows[Math.min(rows.length - 1, Math.max(0, at + step))].focus();
}

export function Sidebar({ workspaces, sessions: all, talks = [], far = [], goals = [], openGoal, canChat, canTask, synced, listed, hosted, place, go, find, machine }: Props) {
  // What is done is in the overview. A task that is looked at does not vanish.
  // Nor is a review that is over: what it found is with its task.
  const over = (s: Session) => s.status === "done" || (s.review && s.status !== "working" && s.status !== "needsYou");
  const lists = useLists();
  const newest = newestRuns(all);
  const sessions = all.filter((s) => (!over(s) && newest.includes(s)) || (place.at === "session" && place.id === s.id));
  const waiting = wanting(all).length;
  // One on another machine counts with those it started there.
  const working = sessions.filter((s) => s.kind === "chat" && !s.review && s.status === "working").length
    + far.reduce((n, s) => n + (s.away ? 0 : s.atWork ?? Number(s.status === "working")), 0);
  // What a session of a goal started is with it, or its own would be somewhere else.
  const goalOf = (s: Session, up = 0): string | null => {
    const own = s.task?.goal && goals.some((g) => g.id === s.task!.goal) ? s.task.goal : null;
    const by = !own && s.parent && up < 8 ? all.find((p) => p.id === s.parent) : undefined;
    return own ?? (by ? goalOf(by, up + 1) : null);
  };
  const [of, free] = [new Map<string, Session[]>(), [] as Session[]];
  for (const s of sessions) {
    const goal = goalOf(s);
    if (goal) of.set(goal, [...(of.get(goal) ?? []), s]); else free.push(s);
  }
  // One held on another computer is where its project is, after those of this one.
  free.push(...newestRuns(talks).filter((s) => s.status !== "done" || (place.at === "session" && place.id === s.id)));
  const elsewhere = free.filter((s) => !s.workspace);
  // Another agent on a task is shown under the task's first.
  const helpers = (s: Session) => (s.task && !s.agent ? sessions.filter((h) => h.agent && h.task?.id === s.task!.id) : []);
  const row = (s: Session, depth: number, apart?: boolean) => (
    <li key={s.id} className={depth > 0 ? "sub" : undefined} style={depth > 1 ? { paddingLeft: 12 * (depth - 1) } : undefined}>
      <button type="button" className="row" aria-current={(place.at === "session" && place.id === s.id) || undefined} onClick={() => go({ at: "session", id: s.id })}>
        <Mark status={s.status} />
        <span className="cut" title={s.title}>{s.title}</span>
        {s.held ? <span className="kind dim" title={`On ${s.held.machine}`}><Icon name="machine" /></span>
          : s.automation ? <span className="kind" title="A run of an automation"><Icon name="clock" /></span>
          : s.kind === "chat" && !s.task && <span className="kind" title="A chat"><Icon name="bubble" /></span>}
        {s.parent && depth === 0 && <span className="kind dim" title={`Started by ${all.find((p) => p.id === s.parent)?.title ?? "a session that is gone"}`}><Icon name="tree" /></span>}
        {s.agent && <span className="kind dim" title={`Agent ${s.agent}`}>{s.agent}</span>}
        {apart && s.workspace && <span className="swatch" role="img" aria-label={`In ${s.workspace.name}`} title={s.workspace.name} style={{ background: s.workspace.color }} />}
      </button>
    </li>
  );
  // And one that a session here started is under that. In another project it is in its own.
  const rows = (list: Session[], apart?: boolean) => {
    const under = (s: Session, depth: number): ReactNode[] =>
      [row(s, depth, apart), ...helpers(s).map((h) => row(h, depth + 1, apart)), ...list.filter((c) => c.parent === s.id).flatMap((c) => under(c, depth + 1))];
    return list.filter((s) => (!s.agent || !list.some((m) => !m.agent && m.task?.id === s.task?.id)) && !list.some((p) => p.id === s.parent))
      .flatMap((s) => under(s, 0));
  };
  return (
    <aside className="sidebar glass">
      <header>
        <h1>Cowork</h1>
        {find && <FindButton open={find} />}
        <Button className="square" aria-label="Settings" title="Settings" aria-pressed={place.at === "settings"} onClick={() => go({ at: "settings" })}><Icon name="settings" /></Button>
      </header>
      {machine}
      <nav aria-label="Sessions" onKeyDown={walk}>
        <button type="button" className="row" aria-current={place.at === "overview" || undefined} onClick={() => go({ at: "overview" })}>
          <Icon name="overview" />
          <span className="cut">Overview</span>
          {waiting > 0 && <span className="count" aria-label={`${waiting} need you`}>{waiting}</span>}
        </button>
        {canChat && (
          <button type="button" className="row" aria-current={place.at === "agents" || undefined} onClick={() => go({ at: "agents" })}>
            <Icon name="tree" />
            <span className="cut">Agents</span>
            {working > 0 && <span className="count at-work">{working} working</span>}
          </button>
        )}
        <button type="button" className="row" aria-current={place.at === "work" || undefined} onClick={() => go({ at: "work" })}>
          <Icon name="board" />
          <span className="cut">Work</span>
        </button>
        {canChat && (
          <button type="button" className="row" aria-current={place.at === "automations" || undefined} onClick={() => go({ at: "automations" })}>
            <Icon name="clock" />
            <span className="cut">Automations</span>
          </button>
        )}
        {canChat && (
          <button type="button" className="row" aria-current={place.at === "memory" || undefined} onClick={() => go({ at: "memory" })}>
            <Icon name="memory" />
            <span className="cut">Memory</span>
          </button>
        )}
        {hosted && (
          <button type="button" className="row" aria-current={place.at === "pulls" || undefined} onClick={() => go({ at: "pulls" })}>
            <Icon name="pull" />
            <span className="cut">Pull requests</span>
          </button>
        )}
        {canChat && (
          <button type="button" className="row" aria-current={place.at === "new" || undefined} onClick={() => go({ at: "new", workspace: null })}>
            <Icon name="plus" />
            <span className="cut">New</span>
          </button>
        )}
        {synced && (
          <button type="button" className="row" aria-current={place.at === "sync" || undefined} onClick={() => go({ at: "sync" })}>
            <Mark status="needsYou" label={false} /><span className="cut">{synced}</span>
          </button>
        )}
        {listed && lists && (
          <section aria-label="Plans" className="plans">
            <h2><span className="cut">Plans</span></h2>
            {[lists.all.list(FAVOURITES)!, ...lists.all.plans()].map((l) => {
              const far = lists.all.far(l);
              const left = l.items.filter((i) => !lists.all.isDone(i)).length;
              return (
                <button key={l.id} type="button" className="row" aria-current={(place.at === "list" && place.id === l.id) || undefined} onClick={() => go({ at: "list", id: l.id })}>
                  <Icon name={l.id === FAVOURITES ? "star" : "checks"} />
                  <span className="cut" title={l.name}>{l.name}</span>
                  {l.items.some((i) => lists.told[idOf(i)]) && <span className="listed-new-in" role="img" aria-label="Something is new" title="Something is new" />}
                  {l.id === FAVOURITES ? left > 0 && <span className="tally">{left}</span> : far.total > 0 && <span className="tally" title={`${far.done} of ${far.total} done`}>{far.done}/{far.total}</span>}
                </button>
              );
            })}
            <button type="button" className="row dim" onClick={() => void lists.all.make("New plan").then((id) => { if (id) go({ at: "list", id, fresh: true }); })}>
              <Icon name="plus" /><span className="cut">New plan</span>
            </button>
            {lists.lists.some((l) => l.finishedMs) && (
              <button type="button" className="row dim" aria-current={place.at === "finished" || undefined} onClick={() => go({ at: "finished" })}>
                <Icon name="tick" /><span className="cut">Finished plans</span>
              </button>
            )}
          </section>
        )}
        {goals.filter((g) => of.has(g.id)).map((g) => {
          const tasks = all.filter((s) => s.task?.goal === g.id && !s.agent && !s.review);
          const far = g.far?.total ? g.far : { done: tasks.filter((s) => s.status === "done").length, total: tasks.length };
          return (
            <section key={g.id} aria-label={`Goal ${g.title}`}>
              <button type="button" className="goal-name" title={g.title} aria-current={(g.item && place.at === "work" && place.issue === g.item.key) || undefined} onClick={() => openGoal?.(g)}>
                <Icon name="goal" /><span className="cut">{g.title}</span><span className="tally" title={`${far.done} of ${far.total} done`}>{far.done}/{far.total}</span>
              </button>
              <ul>{rows(of.get(g.id)!, true)}</ul>
            </section>
          );
        })}
        {workspaces.map((w) => {
          const here = free.filter((s) => s.workspace?.id === w.id);
          return (
            <section key={w.id} aria-label={w.name}>
              <h2 title={w.path} className={here.length ? "" : "empty"}>
                <span className="swatch" style={{ background: w.color }} />
                <span className="cut">{w.name}</span>
                {canChat && w.path && (
                  <Button className="square add" aria-label={`Browser of ${w.name}`} title={`Browser of ${w.name}`}
                    aria-current={(place.at === "browser" && place.workspace === w.id) || undefined}
                    onClick={() => go({ at: "browser", workspace: w.id })}><Icon name="globe" /></Button>
                )}
                {canTask && w.path && (
                  <Button className="square add" aria-label={`Code of ${w.name}`} title={`Code of ${w.name}`}
                    aria-current={(place.at === "code" && !place.task && place.workspace === w.id) || undefined}
                    onClick={() => go({ at: "code", workspace: w.id })}><Icon name="file" /></Button>
                )}
                {canTask && w.path && (
                  <Button className="square add" aria-label={`Settings of ${w.name}`} title={`Settings of ${w.name}`}
                    aria-current={(place.at === "recipe" && place.workspace === w.id) || undefined}
                    onClick={() => go({ at: "recipe", workspace: w.id })}><Icon name="recipe" /></Button>
                )}
                {canChat && w.path && (
                  <Button className="square add" aria-label={`New in ${w.name}`} title={`New in ${w.name}`} onClick={() => go({ at: "new", workspace: w.id })}><Icon name="plus" /></Button>
                )}
              </h2>
              {!w.path && (
                <button type="button" className="row dim" aria-current={(place.at === "add" && place.workspace === w.id) || undefined} onClick={() => go({ at: "add", workspace: w.id })}>
                  <Icon name="folder" /><span className="cut">Choose its folder here</span>
                </button>
              )}
              {here.length > 0 && <ul>{rows(here)}</ul>}
            </section>
          );
        })}
        <button type="button" className="row dim add-one" aria-current={(place.at === "add" && !place.workspace) || undefined} onClick={() => go({ at: "add" })}>
          <Icon name="folder" />
          <span className="cut">Add a project</span>
        </button>
        {elsewhere.length > 0 && (
          <section aria-label="Without a workspace">
            <h2><span className="swatch none" /><span className="cut">Without a workspace</span></h2>
            <ul>{rows(elsewhere)}</ul>
          </section>
        )}
      </nav>
    </aside>
  );
}
