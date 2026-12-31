/** Where everything is (ADR-0039): what is the person's own at the top, and under it each
 *  machine with its projects, and each project with its sessions. Nothing is switched: every
 *  machine is here at once, and what is pressed opens where it is. A row keeps its place
 *  whatever happens to the session; what needs a person is `Overview`'s. */
import { useState, type CSSProperties, type KeyboardEvent, type PointerEvent as Pressed, type ReactNode } from "react";
import type { Place } from "./App";
import { carry } from "./carry";
import type { OnMachine } from "./everywhere";
import { WAYS } from "./Machines";
import { sumOf, waitsOf, type Pool } from "./pool-model";
import { newestRuns, STATUS_WORD, wanting, type Session, type Workspace } from "./model";
import { ProjectLimits } from "./Limits";
import { FAVOURITES, idOf, useLists } from "./lists";
import { shortNames } from "./short-names";
import { FindButton } from "./Finder";
import { Button, Icon, Mark } from "./parts";
import { useUsage, usageOf } from "./Usage";

type Go = (to: Place, on?: string | null) => void;

interface Props {
  /** Every machine that is reached, the window's own first. */
  machines: OnMachine[];
  own: OnMachine;
  /** Whether each has a heading. There is none where others cannot be paired. */
  grouped: boolean;
  /** The one that `place` is on. */
  on: string | null;
  /** Those on other machines that sessions here started. */
  far?: Session[];
  canChat: boolean;
  /** A tracker is connected, so there is something to put in a plan. */
  listed?: boolean;
  /** A machine with a project from GitHub. */
  hosted?: string | null;
  /** What the sync wants of a person, in words. */
  synced?: string | null;
  place: Place;
  go: Go;
  /** Open the way to anything by its name. */
  find?: () => void;
}

const FOLDED = "cowork.folded";
const HERE = "here";

/** A project by two letters on its colour, as colours alone are soon too many. */
export function Badge({ of, among }: { of: Workspace; among: Workspace[] }) {
  return <span className="badge" style={{ "--of": of.color } as CSSProperties} data-short={shortNames(among).get(of.id)} aria-hidden="true" />;
}

/** Arrows go from row to row, so that the list is not walked by Tab alone. */
function walk(e: KeyboardEvent<HTMLElement>): void {
  const step = { ArrowDown: 1, ArrowUp: -1 }[e.key];
  if (!step) return;
  const rows = [...e.currentTarget.querySelectorAll<HTMLElement>(".row, .named")];
  const at = rows.indexOf(document.activeElement as HTMLElement);
  if (at < 0) return;
  e.preventDefault();
  rows[Math.min(rows.length - 1, Math.max(0, at + step))].focus();
}

/** How far what a session was given is. */
function tally(pool: Pool): ReactNode {
  const { done, all } = sumOf(pool);
  return all > 0 && <span className="tally" title={`${done} of ${all} done`}>{done}/{all}</span>;
}

/** What goes on in one, in words, where there is something to say. */
function stateOf(s: Session): string | null {
  const { questions, working, finished } = s.pool ? sumOf(s.pool) : { questions: 0, working: 0, finished: 0 };
  const atWork = working > 0 && `${working} at work`;
  switch (s.status) {
    case "needsYou": return [questions > 1 ? `${questions} questions` : questions ? "A question for you" : STATUS_WORD.needsYou, atWork].filter(Boolean).join(" · ");
    case "working": return atWork || (s.pool && waitsOf(s.pool)) || STATUS_WORD.working;
    case "finished": return finished ? `${finished} to look at` : STATUS_WORD.finished;
    case "failed": case "inReview": return STATUS_WORD[s.status];
    default: return null;
  }
}

/** The projects of one machine, each with its sessions. */
function Projects({ of: { workspaces, sessions: all, talks, state, deck, name }, named, place, go, add, move }: {
  of: OnMachine; /** There are several machines, so it is said which this is. */ named: boolean; place: Place; go: (to: Place) => void;
  /** Put a project before another, or last. */
  move: (id: string, before: string | null) => void;
  /** Between those of a project and those of none. */
  add?: ReactNode;
}) {
  const canChat = !!state.known?.chats, canTask = !!state.known?.tasks;
  const usage = useUsage(deck);
  // What is done is in the overview. A task that is looked at does not vanish.
  // Nor is a review that is over: what it found is with its task.
  // What works on a session's task is with that session, until it asks something itself.
  const over = (s: Session) => s.status === "done" || (s.inPool && s.status !== "needsYou") || (s.review && s.status !== "working" && s.status !== "needsYou");
  const newest = newestRuns(all);
  const sessions = all.filter((s) => (!over(s) && newest.includes(s)) || (place.at === "session" && place.id === s.id));
  // One held on another computer is where its project is, after those of this one.
  const free = [...sessions, ...newestRuns(talks).filter((s) => s.status !== "done" || (place.at === "session" && place.id === s.id))];
  const elsewhere = free.filter((s) => !s.workspace);
  const [held, hold] = useState<string | null>(null);
  const press = (id: string) => (e: Pressed<HTMLElement>) => {
    if ((e.target as Element).closest(".add")) return;
    const among = e.currentTarget.closest("nav")!;
    carry(e, {
      id, hold: (on) => hold(on ? id : null), rows: () => [...among.querySelectorAll<HTMLElement>("section[data-project]")], nameOf: (r) => r.dataset.project,
      place: (before) => move(id, before),
    });
  };
  const row = (s: Session, depth: number, apart?: boolean) => {
    const says = stateOf(s);
    return (
    <li key={s.id} className={depth > 0 ? "sub" : undefined} style={depth > 1 ? { paddingLeft: 12 * (depth - 1) } : undefined}>
      <button type="button" className="row" aria-current={(place.at === "session" && place.id === s.id) || undefined} onClick={() => go({ at: "session", id: s.id })}>
        <Mark status={s.status} />
        <span className="told">
          <span className="cut" title={s.title}>{s.title}</span>
          {says && <span className={`says is-${s.status}`}>{says}</span>}
        </span>
        {s.held ? <span className="kind dim" title={`On ${s.held.machine}`}><Icon name="machine" /></span>
          : s.automation ? <span className="kind" title="A run of an automation"><Icon name="clock" /></span>
          : s.pool && tally(s.pool)}
        {s.parent && depth === 0 && <span className="kind dim" title={`Started by ${all.find((p) => p.id === s.parent)?.title ?? "a session that is gone"}`}><Icon name="tree" /></span>}
        {apart && s.workspace && <span className="swatch" role="img" aria-label={`In ${s.workspace.name}`} title={s.workspace.name} style={{ background: s.workspace.color }} />}
      </button>
    </li>
    );
  };
  // And one that a session here started is under that. In another project it is in its own.
  const rows = (list: Session[], apart?: boolean) => {
    const under = (s: Session, depth: number): ReactNode[] =>
      [row(s, depth, apart), ...list.filter((c) => c.parent === s.id).flatMap((c) => under(c, depth + 1))];
    return list.filter((s) => !list.some((p) => p.id === s.parent))
      .flatMap((s) => under(s, 0));
  };
  return (
    <>
        {workspaces.map((w) => {
          const here = free.filter((s) => s.workspace?.id === w.id);
          const limits = canChat && w.path ? usageOf(w.id, deck.profiles, usage) : null;
          return (
            <section key={w.id} aria-label={w.name} data-project={workspaces.length > 1 ? w.id : undefined} data-held={held === w.id || undefined} data-of="" style={{ "--of": w.color } as CSSProperties}>
              <h2 title={w.path} className={here.length ? "" : "empty"} onPointerDown={press(w.id)}>
                {canTask && w.path ? (
                  <button type="button" className="named" aria-label={`Settings of ${w.name}`} title={`${w.path}. Press for its settings`}
                    aria-current={(place.at === "recipe" && place.workspace === w.id) || undefined} onClick={() => go({ at: "recipe", workspace: w.id })}>
                    <Badge of={w} among={workspaces} /><span className="cut">{w.name}</span>
                  </button>
                ) : <span className="named"><Badge of={w} among={workspaces} /><span className="cut">{w.name}</span></span>}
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
                {canChat && w.path && (
                  <Button className="square add" aria-label={`New session in ${w.name}`} title={`New session in ${w.name}`} onClick={() => go({ at: "new", workspace: w.id })}><Icon name="plus" /></Button>
                )}
              </h2>
              {limits && (
                <ProjectLimits of={limits} project={w.name} machine={named ? name : null} open={() => go({ at: "limits", runtime: limits.runtime.id })} />
              )}
              {!w.path && (
                <button type="button" className="row dim" aria-current={(place.at === "add" && place.workspace === w.id) || undefined} onClick={() => go({ at: "add", workspace: w.id })}>
                  <Icon name="folder" /><span className="cut">Choose its folder here</span>
                </button>
              )}
              {here.length > 0 && <ul>{rows(here)}</ul>}
            </section>
          );
        })}
        {add}
        {elsewhere.length > 0 && (
          <section aria-label="Without a workspace" data-of="">
            <h2><span className="named"><span className="swatch none" /><span className="cut">Without a workspace</span></span></h2>
            <ul>{rows(elsewhere)}</ul>
          </section>
        )}
    </>
  );
}

/** A machine's name over what is on it, or why nothing is. */
function MachineGroup({ of, alone, folded, fold, place, go, children }: {
  of: OnMachine; /** There is no other. */ alone: boolean; folded: boolean; fold: () => void; place: Place; go: (to: Place) => void; children: ReactNode;
}) {
  const { machine, name, sessions, state: { link, known, way } } = of;
  const waiting = wanting(sessions).length;
  const why = link.at === "failed" ? link.why.kind === "unreachable" ? "Off or out of reach" : link.why.message : !known ? "Connecting" : null;
  // Where there is one, what holds for it is with the rest of the settings.
  const to: Place = { at: alone ? "settings" : "machine" };
  return (
    <section className="on-machine" aria-label={machine ? `On ${name}` : "On this machine"} data-off={!!why || undefined}>
      <h2>
        <button type="button" className="named" aria-label={`Settings of ${name}`} title={`${machine ? name : `${name}, this machine`}. Press for its settings`}
          aria-current={place.at === "machine" || undefined} onClick={() => go(to)}>
          <Icon name="machine" /><span className="cut">{name}</span>
          {!machine && !alone && <span className="route">here</span>}
          {machine && link.at === "open" && way && <span className={`route ${way}`} title={WAYS[way].means}>{WAYS[way].name}</span>}
        </button>
        {folded && waiting > 0 && <span className="count" aria-label={`${waiting} need you`}>{waiting}</span>}
        {link.at === "open" && <Button className="square add" aria-label={`Add a project on ${name}`} title={`Add a project on ${name}`} onClick={() => go({ at: "add" })}><Icon name="plus" /></Button>}
        <Button className="square fold" aria-expanded={!folded} aria-label={folded ? `Show what is on ${name}` : `Fold ${name}`} title={folded ? "Show what is on it" : "Fold it"} onClick={fold}><Icon name="chevron" /></Button>
      </h2>
      {!folded && (why ? <p className="dim why" title={link.at === "failed" ? link.why.message : undefined}>{why}</p> : children)}
    </section>
  );
}

const NOT_HERE: Place = { at: "overview" };

function foldedOnes(): string[] {
  try { return JSON.parse(localStorage.getItem(FOLDED) ?? "[]") as string[]; } catch { return []; }
}

export function Sidebar({ machines, own, grouped, on, far = [], canChat, synced, listed, hosted, place, go, find }: Props) {
  const lists = useLists();
  const all = own.sessions;
  const waiting = machines.reduce((n, m) => n + wanting(m.sessions).length, 0);
  // One on another machine counts with those it started there.
  const working = newestRuns(all).filter((s) => s.kind === "chat" && !s.review && s.status === "working").length
    + far.reduce((n, s) => n + (s.away ? 0 : s.atWork ?? Number(s.status === "working")), 0);
  const [folded, setFolded] = useState(foldedOnes);
  const fold = (key: string) => {
    const now = folded.includes(key) ? folded.filter((k) => k !== key) : [...folded, key];
    setFolded(now);
    localStorage.setItem(FOLDED, JSON.stringify(now));
  };
  const alone = machines.length === 1;
  const projects = (m: OnMachine) => (
    <Projects of={m} named={!alone} place={m.machine === on ? place : NOT_HERE} go={(to) => go(to, m.machine)} move={(id, before) => void m.deck.placeProject(id, before).catch(() => {})} add={alone && (
      <button type="button" className="row dim add-one" aria-current={(place.at === "add" && !place.workspace) || undefined} onClick={() => go({ at: "add" }, m.machine)}>
        <Icon name="folder" />
        <span className="cut">Add a project</span>
      </button>
    )} />
  );
  return (
    <aside className="sidebar glass">
      <header>
        <h1>Cowork</h1>
        {find && <FindButton open={find} />}
        <Button className="square" aria-label="Settings" title="Settings" aria-pressed={place.at === "settings"} onClick={() => go({ at: "settings" })}><Icon name="settings" /></Button>
      </header>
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
        {canChat && (
          <button type="button" className="row" aria-current={place.at === "resources" || undefined} onClick={() => go({ at: "resources" })}>
            <Icon name="machine" />
            <span className="cut">Resources</span>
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
        {hosted !== undefined && (
          <button type="button" className="row" aria-current={place.at === "pulls" || undefined} onClick={() => go({ at: "pulls" }, hosted)}>
            <Icon name="pull" />
            <span className="cut">Pull requests</span>
          </button>
        )}
        {canChat && (
          <button type="button" className="row" aria-current={place.at === "new" || undefined} onClick={() => go({ at: "new", workspace: null })}>
            <Icon name="plus" />
            <span className="cut">New session</span>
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
        {!grouped ? projects(own) : machines.map((m) => {
          const key = m.machine ?? HERE;
          return <MachineGroup key={key} of={m} alone={alone} folded={folded.includes(key)} fold={() => fold(key)} place={m.machine === on ? place : NOT_HERE} go={(to) => go(to, m.machine)}>{projects(m)}</MachineGroup>;
        })}
        {grouped && (
          <button type="button" className="row dim add-one" aria-current={place.at === "machines" || undefined} onClick={() => go({ at: "machines" })}>
            <Icon name="machine" />
            <span className="cut">Machines</span>
          </button>
        )}
      </nav>
    </aside>
  );
}
