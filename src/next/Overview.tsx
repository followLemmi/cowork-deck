/** Every session by what it needs, the ones that wait for a person first. */
import { useContext, useState } from "react";
import { ago, apart, byStatus, newestRuns, STATUS_WORD, type Goal, type Heavy, type Limits, type MachineState, type Session, type Status, type Workspace } from "./model";
import { askedOf, Asks, endedOf, From, QuestionsOf, ReportsOf, type Placed } from "./Pool";
import { Elsewhere } from "./elsewhere";
import { messageOf } from "./host";
import type { Place } from "./App";
import type { Deck } from "./deck";
import { sayWhen } from "./automations";
import { Button, Icon, Mark } from "./parts";
import { FAVOURITES, idOf, isDue, lies, sayDay, useLists, type Item } from "./lists";
import { OlderPart, useOlder } from "./Older";
import { UsagePart } from "./Usage";

/** Whether a task is through: its pull request merged, or it marked done. */
export const through = (s: Session | undefined) => !!s?.task && (s.task.pull?.state === "MERGED" || !!s.task.doneMs);

/** As many as are shown of what waits for its turn. */
const SHORT = 5;

/** What the person put by to get to, with what is due first. */
function Favourites({ items, now, go }: { items: Item[]; now: number; go: (to: Place) => void }) {
  const lists = useLists();
  if (!lists || !items.length) return null;
  const some = [...items.filter((i) => isDue(i, now)), ...items.filter((i) => !isDue(i, now))].slice(0, SHORT);
  return (
    <section className="group" aria-label="Favourites">
      <h3><span>Favourites</span><span className="dim">{items.length}</span></h3>
      <ul className="sheet">
        {some.map((i) => (
          <li key={idOf(i)}>
            <button type="button" className="line" onClick={() => go({ at: "work", issue: i.key, site: i.site, from: FAVOURITES })}>
              <Icon name="star" />
              <span className="name cut">{lists.cards[idOf(i)]?.title ?? i.title}</span>
              <span className="place cut">{i.note ?? i.key}</span>
              <span className={`listed-when ${isDue(i, now) ? "due" : "dim"}`}>{i.remind ? sayDay(i.remind, now) : lies(i, now)}</span>
            </button>
          </li>
        ))}
        {items.length > SHORT && <li><button type="button" className="line dim" onClick={() => go({ at: "list", id: FAVOURITES })}>All {items.length}</button></li>}
      </ul>
    </section>
  );
}

/** The goals with something left to do, be it only to close them, and how far each has got. */
function Goals({ goals, sessions, openGoal }: { goals: Goal[]; sessions: Session[]; openGoal: (goal: Goal) => void }) {
  const of = (id: string) => sessions.find((s) => s.task?.id === id && !s.agent);
  const open = goals.map((g) => ({ g, tasks: g.tasks.map(of).filter((s): s is Session => !!s) }))
    .filter(({ g, tasks }) => g.closable || tasks.some((t) => !through(t)));
  if (open.length === 0) return null;
  return (
    <section className="group goals" aria-label="Goals">
      <h3><span>Goals</span><span className="dim">{open.length}</span></h3>
      <ul className="sheet">
        {open.map(({ g, tasks }) => {
          const far = g.far?.total ? g.far : { done: tasks.filter(through).length, total: tasks.length };
          const next = tasks.find((t) => !through(t));
          return (
            <li key={g.id}>
              <button type="button" className="line" onClick={() => openGoal(g)} title={g.item || !next ? g.title : `Next: ${next.title}`}>
                <Icon name="goal" />
                <span className="name cut">{g.title}</span>
                <span className="place cut">{g.closable ? "Can be closed" : g.held ? "Paused" : next?.workspace?.name}</span>
                <span className="progress" aria-hidden="true"><span style={{ width: `${(100 * far.done) / far.total}%` }} /></span>
                <span className="count">{far.done} of {far.total}</span>
              </button>
            </li>
          );
        })}
      </ul>
    </section>
  );
}

/** What the machine runs for the agents one at a time, and who waits for it (ADR-0028). */
function Machine({ heavy, sessions, now, go }: { heavy: Heavy[]; sessions: Session[]; now: number; go: (to: Place) => void }) {
  if (heavy.length === 0) return null;
  const waiting = heavy.filter((h) => !h.running).length;
  return (
    <section className="group machine-queue" aria-label="Tests and builds">
      <h3><span>Tests and builds</span><span className="dim">{waiting > 0 ? `1 running, ${waiting} waiting` : "1 running"}</span></h3>
      <ul className="sheet">
        {heavy.map((h, i) => {
          const s = sessions.find((x) => x.id === h.session);
          return (
            <li key={`${h.session}-${i}`}>
              <button type="button" className="line" disabled={!s} onClick={() => s && go({ at: "session", id: s.id })}>
                <Mark status={h.running ? "working" : "idle"} label={false} />
                <span className="name cut mono" title={h.command}>{h.command}</span>
                <span className="place cut">{s?.title}</span>
                <span className="when" title={h.running ? "Running for" : "Waiting for"}>{ago(h.sinceMs, now)}</span>
              </button>
            </li>
          );
        })}
      </ul>
    </section>
  );
}

const LIMITS: { key: Exclude<keyof Limits, "byMachine">; label: string; unit: string; min: number; max: number }[] = [
  { key: "changing", label: "Tasks at work at once", unit: "", min: 1, max: 16 },
  { key: "reading", label: "Chats at work at once", unit: "", min: 1, max: 16 },
  { key: "memory", label: "Memory for all agents", unit: "%", min: 25, max: 95 },
  { key: "containerMemory", label: "Memory for one container", unit: "GB", min: 1, max: 256 },
  { key: "containerCpus", label: "Processors for one container", unit: "", min: 1, max: 128 },
  { key: "treeAgents", label: "Sessions one session has at work at once", unit: "", min: 1, max: 16 },
  { key: "treeDepth", label: "How deep sessions start others", unit: "", min: 1, max: 5 },
  { key: "treeTokens", label: "Tokens they use before you are asked", unit: "M", min: 1, max: 1000 },
  { key: "treeMessages", label: "Messages they exchange before you are asked", unit: "", min: 1, max: 1000 },
];

/** How many agents are at work on the machine and what they may take of it, which
 *  the person can change (ADR-0028). */
function ThisMachine({ machine, save }: { machine: MachineState; save?: (limits: Limits) => Promise<void> }) {
  const [draft, setDraft] = useState<Limits | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const { limits, atWork } = machine;
  const elsewhere = useContext(Elsewhere);
  const name = elsewhere ?? "This machine";
  const held = machine.ceiling
    ? `Together the agents get at most ${limits.memory}% of memory, and the processor serves you first.`
    : `Nothing on ${elsewhere ?? "this machine"} can hold the agents to a share of memory, so only the number at work and the queue of tests and builds do. Their processes still give way to yours.`;
  const submit = async (limits: Limits) => {
    setBusy(true);
    setProblem(null);
    try {
      await save!(limits);
      setDraft(null);
    } catch (why) {
      setProblem(messageOf(why));
    } finally {
      setBusy(false);
    }
  };
  return (
    <section className="group this-machine" aria-label={name}>
      <h3>
        <span>{name}</span>
        <span className="dim">
          Tasks {atWork.changing} of {limits.changing} · Chats {atWork.reading} of {limits.reading}
          {atWork.waiting > 0 && ` · ${atWork.waiting} waiting for room`}
        </span>
      </h3>
      {draft ? (
        <form className="limits" onSubmit={(e) => { e.preventDefault(); void submit(draft); }}>
          {draft.byMachine !== undefined && (
            <label>
              <span>As many tasks at once as it can take</span>
              <input type="checkbox" checked={draft.byMachine} onChange={(e) => setDraft({ ...draft, byMachine: e.target.checked })} />
            </label>
          )}
          {LIMITS.filter(({ key }) => draft[key] !== undefined && !(key === "changing" && draft.byMachine)).map(({ key, label, unit, min, max }) => (
            <label key={key}>
              <span>{label}</span>
              <span className="amount">
                <input className="field" type="number" min={min} max={max} step={1} value={draft[key]}
                  onChange={(e) => setDraft({ ...draft, [key]: Number(e.target.value) })} />
                <span className="dim" aria-hidden={!unit}>{unit}</span>
              </span>
            </label>
          ))}
          {problem && <p className="bad" role="alert">{problem}</p>}
          <div className="actions">
            <Button look="filled" type="submit" disabled={busy}>Save</Button>
            <Button look="edged" disabled={busy} onClick={() => { setDraft(null); setProblem(null); }}>Cancel</Button>
          </div>
        </form>
      ) : (
        <p className="held">
          {held}{" "}
          {save && <Button look="plain" onClick={() => setDraft(limits)}>Change the limits</Button>}
        </p>
      )}
    </section>
  );
}

/** Why nothing new begins, where that is so. It begins by itself again. */
function Hold({ machine, now }: { machine?: MachineState | null; now: number }) {
  const elsewhere = useContext(Elsewhere);
  const hold = machine?.hold && machine.hold.until > now ? machine.hold : null;
  if (!hold && !machine?.strained) return null;
  return (
    <p className="on-hold" role="status">
      <Icon name="clock" />
      <span>
        {hold ? `${hold.out ? "The model's limits are used up. Everything goes on" : "Little of the model's limits is left. What is at work comes to its end, and new tasks start"} by ${hold.out ? "itself" : "themselves"} ${sayWhen(hold.until, now)}.`
          : `${elsewhere ?? "This machine"} has its hands full. New tasks start once there is room.`}
      </span>
    </p>
  );
}

export function Overview({ projects, sessions: all, abroad = [], goals, heavy = [], machine, saveLimits, deck, canChat, now, go, openGoal, placed = [] }: {
  /** All of them again, each with the daemon that has it, for what is answered here. */
  placed?: Placed[];
  projects?: Workspace[];
  sessions: Session[];
  /** Those on the other machines, with where that is. */
  abroad?: { s: Session; on: string; open: () => void }[];
  goals: Goal[];
  heavy?: Heavy[];
  machine?: MachineState | null;
  saveLimits?: (limits: Limits) => Promise<void>;
  deck?: Deck;
  canChat: boolean;
  now: number;
  go: (to: Place) => void;
  openGoal: (goal: Goal) => void;
}) {
  // A review counts as its task's work, unless it asks something itself.
  const shown = (all: Session[]) => newestRuns(apart(all)).filter((s) => !s.review || s.status === "needsYou");
  const sessions = [...shown(all), ...shown(abroad.map((a) => a.s))];
  const away = new Map(abroad.map((a) => [a.s.id, a]));
  const [older, again] = useOlder(deck);
  const lists = useLists()?.all;
  const waiting = lists?.list(FAVOURITES)?.items.filter((i) => !lists.isDone(i)) ?? [];
  if (sessions.length === 0 && projects?.length === 0 && !older.length) {
    return (
      <div className="blank">
        <h2>Begin with a project</h2>
        <p>A project is a folder with your code. Agents work on its tasks in copies of their own.</p>
        <div className="row-of">
          <Button look="filled" onClick={() => go({ at: "add" })}>Add a project</Button>
          {canChat && <Button look="edged" onClick={() => go({ at: "new", workspace: null })}>Just chat</Button>}
        </div>
      </div>
    );
  }
  if (sessions.length === 0 && !waiting.length && !older.length) {
    return (
      <div className="blank">
        <h2>Nothing is running</h2>
        <p>Everything that runs appears here, and what needs you comes first.</p>
        {canChat && <Button look="filled" onClick={() => go({ at: "new", workspace: null })}>New</Button>}
      </div>
    );
  }
  const asked = askedOf(placed).length;
  const ended = endedOf(placed).length;
  const asking = placed.filter((p) => p.session.asks);
  const here = (s: Session) => asking.some((p) => p.session.id === s.id);
  /** What is asked is answered over the lists, and has no row in them besides. */
  const rows = byStatus(sessions.filter((s) => !(s.status === "needsYou" && here(s)))
    // One whose agents are at work is among those at work, though one of them has a question.
    .map((s) => (s.pool && s.status === "needsYou" ? { ...s, status: "working" as const } : s)));
  const list = (some: typeof rows) => some.map(({ status, sessions }) => (
        <section key={status} className="group" aria-label={STATUS_WORD[status]}>
          <h3><span className={`word is-${status}`}>{STATUS_WORD[status]}</span><span className="dim">{sessions.length}</span></h3>
          <ul className="sheet">
            {sessions.map((s) => (
              <li key={s.id}>
                <button type="button" className="line" onClick={() => { const a = away.get(s.id); if (a) a.open(); else go({ at: "session", id: s.id }); }}>
                  <Mark status={status} label={false} />
                  <span className="name cut">{s.title}</span>
                  {(s.scheduled || s.automation) && <span className="dim" title={s.automation ? "A run of an automation" : "Started by its schedule"}><Icon name="clock" /></span>}
                  {/* The folder of a chat about nothing in particular is nobody's business. */}
                  <span className="place cut" title={s.cwd}>{[s.workspace?.name ?? (s.kind === "chat" ? "" : s.cwd), away.get(s.id)?.on].filter(Boolean).join(" on ")}</span>
                  <span className="when">{ago(s.startedMs, now)}</span>
                </button>
              </li>
            ))}
          </ul>
        </section>
  ));
  const first = ({ status }: { status: Status }) => status === "needsYou" || status === "failed" || status === "working";
  return (
    <div className="page scroll">
      <h2 className="title">Overview</h2>
      <Hold machine={machine} now={now} />
      {asked > 0 && <section className="group" aria-label="Questions"><h3><span className="word is-needsYou">Questions</span><span className="dim">{asked}</span></h3><div className="cards"><QuestionsOf all={placed} /></div></section>}
      {asking.length > 0 && (
        <section className="group" aria-label="Needs you now">
          <h3><span className="word is-needsYou">Waits for you</span><span className="dim">{asking.length}</span></h3>
          <div className="cards">{asking.map((p) => <div key={`${p.on} ${p.session.id}`} className="asks-here"><From session={p.session} on={p.on} go={p.go} /><Asks deck={p.deck} session={p.session} /></div>)}</div>
        </section>
      )}
      {ended > 0 && <section className="group" aria-label="To look at"><h3><span className="word is-finished">To look at</span><span className="dim">{ended}</span></h3><div className="cards"><ReportsOf all={placed} /></div></section>}
      {list(rows.filter(first))}
      <Machine heavy={heavy} sessions={sessions} now={now} go={go} />
      <Favourites items={waiting} now={now} go={go} />
      <Goals goals={goals} sessions={sessions} openGoal={openGoal} />
      {list(rows.filter((r) => !first(r)))}
      {deck && <OlderPart deck={deck} older={older} again={again} workspaces={projects ?? []} now={now} open={(id) => go({ at: "session", id })} />}
      {deck && <UsagePart deck={deck} now={now} />}
      {machine && <ThisMachine machine={machine} save={saveLimits} />}
    </div>
  );
}
