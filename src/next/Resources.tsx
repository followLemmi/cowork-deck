/** What every session runs on the machine, what that takes, and Stop for each of it
 *  (ADR-0035). What nobody here started is shown apart and left alone. */
import { useContext, useEffect, useState } from "react";
import type { Place } from "./App";
import { sayWhen } from "./automations";
import type { Deck } from "./deck";
import { Elsewhere } from "./elsewhere";
import { codeOf, messageOf } from "./host";
import { ago, type Heavy, type Limits, type MachineState, type Session } from "./model";
import { Button, Icon, Mark } from "./parts";

/** `running::Item` in the core. */
export interface RunItem {
  id: string;
  what: "agent" | "command" | "container";
  name: string;
  image?: string;
  memory: number;
  /** Of one processor, in percent. */
  cpu: number;
  ports: number[];
  sinceMs: number;
}

export interface RunsOfSession { session: string; items: RunItem[]; folder?: { path: string; bytes: number | null } }

/** `running::Running` in the core. */
export interface Running {
  sessions: RunsOfSession[];
  others: { name: string; container: boolean; count: number; memory: number; cpu: number }[];
  cpu: number;
  cores: number;
  disks: { path: string; total: number; left: number }[];
}

/** How often it is asked while somebody looks. Measuring takes about two seconds itself. */
const EVERY = 4000;

export const bytes = (n: number) => (n >= 1024 ** 3 ? `${(n / 1024 ** 3).toFixed(n >= 10 * 1024 ** 3 ? 0 : 1)} GB` : `${Math.max(1, Math.round(n / 1024 ** 2))} MB`);

export function useRunning(deck: Deck): { all: Running | null; problem: string | null; again: () => void } {
  const [all, set] = useState<Running | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const [turn, setTurn] = useState(0);
  useEffect(() => {
    let left = false;
    let timer: ReturnType<typeof setTimeout>;
    const look = async () => {
      if (!document.hidden && deck.read().link.at === "open") {
        try {
          const all = await deck.host.call<Running>("read_running");
          if (left) return;
          set(all);
          setProblem(null);
        } catch (why) {
          if (left) return;
          if (codeOf(why) === "unknown-method") return setProblem("The background service is of an earlier version, which does not show what runs.");
          setProblem(messageOf(why));
        }
      }
      timer = setTimeout(look, EVERY);
    };
    void look();
    return () => { left = true; clearTimeout(timer); };
  }, [deck, turn]);
  return { all, problem, again: () => setTurn((n) => n + 1) };
}

const ICON = { agent: "tree", command: "shell", container: "machine" } as const;
const SAYS = { agent: "The agent", command: "A command it started", container: "A container" } as const;

const load = (cpu: number, cores: number) => { const n = Math.round(cpu / cores); return n ? `${n}%` : null; };

/** Why nothing new begins, where that is so. It begins by itself again. */
export function Hold({ machine, now }: { machine?: MachineState | null; now: number }) {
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

/** One thing that runs, and the way to stop it. */
export function RunRow({ deck, session, item: i, about, cores, again }: { deck: Deck; session: string; item: RunItem; about?: string | null; cores: number; again: () => void }) {
  const [at, setAt] = useState<"here" | "stopping">("here");
  const [problem, setProblem] = useState<string | null>(null);
  const stop = async () => {
    setAt("stopping");
    setProblem(null);
    try {
      await deck.host.call("stop_running", { session, item: i.id });
      again();
    } catch (why) {
      setProblem(messageOf(why));
      setAt("here");
    }
  };
  const under = [i.image, about, i.ports.length > 0 && `port ${i.ports.join(", ")}`].filter(Boolean).join(" · ");
  return (
    <li className="run">
      <span className="kind" title={SAYS[i.what]}><Icon name={ICON[i.what]} /></span>
      <span className="what">
        <span className={`cut${i.what === "agent" ? "" : " mono"}`} title={i.name}>{i.what === "agent" ? "Agent" : i.name}</span>
        {under && <span className="dim cut">{under}</span>}
        {problem && <span className="bad" role="alert">{problem}</span>}
      </span>
      <span className="takes">{bytes(i.memory)}<span className="dim">{load(i.cpu, cores) ?? "idle"}</span></span>
      <Button className="square" disabled={at === "stopping"} aria-label={`Stop ${i.what === "agent" ? `the agent${about ? ` of ${about}` : ""}` : i.name}`} title="Stop" onClick={() => void stop()}><Icon name="stop" /></Button>
    </li>
  );
}

/** Which of them a session has: its own, and those of its agents, each with the task. */
export function ofSession(all: Running, s: Session): { run: RunsOfSession; about: string | null }[] {
  return all.sessions.flatMap((run): { run: RunsOfSession; about: string | null }[] => {
    if (run.session === s.id) return [{ run, about: null }];
    const t = s.pool?.tasks.find((t) => t.session === run.session);
    return t ? [{ run, about: t.title }] : [];
  });
}

const sum = (items: RunItem[]) => items.reduce((n, i) => n + i.memory, 0);

function Meter({ name, share, says }: { name: string; share: number; says: string }) {
  const full = Math.min(100, Math.max(0, Math.round(share * 100)));
  return (
    <div className={`gauge${full >= 90 ? " full" : ""}`}>
      <span>{name}</span>
      <b>{full}%</b>
      <span className="bar" role="meter" aria-label={name} aria-valuemin={0} aria-valuemax={100} aria-valuenow={full}><i style={{ width: `${full}%` }} /></span>
      <span className="dim">{says}</span>
    </div>
  );
}

/** A session with everything it runs. */
function Group({ deck, title, runs, cores, open, again }: { deck: Deck; title: string; runs: { run: RunsOfSession; about: string | null }[]; cores: number; open?: () => void; again: () => void }) {
  const [busy, setBusy] = useState(false);
  const items = runs.flatMap((r) => r.run.items);
  const copies = runs.filter((r) => r.run.folder);
  const all = async () => {
    setBusy(true);
    // One that has ended meanwhile is what was wanted.
    await Promise.all(runs.filter((r) => r.run.items.length).map((r) => deck.host.call("stop_running", { session: r.run.session }).catch(() => {})));
    setBusy(false);
    again();
  };
  return (
    <section className="group runs" aria-label={title}>
      <h3>
        {open ? <button type="button" className="card-from" onClick={open}><span className="cut">{title}</span><Icon name="chevron" /></button> : <span>{title}</span>}
        {items.length > 0 && <span className="dim">{bytes(sum(items))}</span>}
        {items.length > 1 && <Button look="plain" disabled={busy} onClick={() => void all()}>Stop all</Button>}
      </h3>
      <ul className="sheet">
        {runs.flatMap(({ run, about }) => run.items.map((i) => <RunRow key={`${run.session} ${i.id}`} deck={deck} session={run.session} item={i} about={about} cores={cores} again={again} />))}
        {copies.map(({ run, about }) => (
          <li key={run.folder!.path} className="run">
            <span className="kind" title="A working copy"><Icon name="branch" /></span>
            <span className="what"><span className="cut" title={run.folder!.path}>Working copy</span>{about && <span className="dim cut">{about}</span>}</span>
            <span className="takes">{run.folder!.bytes === null ? <span className="dim">measuring</span> : <>{bytes(run.folder!.bytes)}<span className="dim">on disk</span></>}</span>
          </li>
        ))}
      </ul>
    </section>
  );
}

export function ResourcesPage({ deck, sessions, heavy, machine, now, go }: { deck: Deck; sessions: Session[]; heavy: Heavy[]; machine?: MachineState | null; now: number; go: (to: Place) => void }) {
  const { all, problem, again } = useRunning(deck);
  const inPool = new Set(sessions.flatMap((s) => s.pool?.tasks.map((t) => t.session) ?? []));
  const known = new Set(sessions.map((s) => s.id));
  const groups = all ? sessions.filter((s) => !inPool.has(s.id)).map((s) => ({ s, runs: ofSession(all, s) })).filter((g) => g.runs.length)
    .sort((a, b) => sum(b.runs.flatMap((r) => r.run.items)) - sum(a.runs.flatMap((r) => r.run.items))) : [];
  const left = all?.sessions.filter((r) => !known.has(r.session) && r.items.length) ?? [];
  const total = machine?.memoryTotal ?? 0;
  const used = total - (machine?.memoryLeft ?? 0);
  return (
    <div className="page scroll resources">
      <h2 className="title">Resources</h2>
      <Hold machine={machine} now={now} />
      {problem && <p className="bad" role="alert">{problem}</p>}
      <div className="gauges">
        {total > 0 && <Meter name="Memory" share={used / total} says={`${bytes(used)} of ${bytes(total)}`} />}
        {all && <Meter name="Processor" share={all.cpu / 100} says={`${all.cores} cores`} />}
        {all?.disks.map((d) => <Meter key={d.path} name={all.disks.length > 1 ? `Disk of ${d.path.split("/").pop()}` : "Disk"} share={1 - d.left / d.total} says={`${bytes(d.left)} left`} />)}
      </div>
      {!all && !problem && <p className="dim" role="status">Looking at what runs…</p>}
      <Queue heavy={heavy} sessions={sessions} now={now} go={go} />
      {all && !groups.length && !left.length && <p className="dim">No session runs anything now.</p>}
      {all && groups.map(({ s, runs }) => <Group key={s.id} deck={deck} title={s.title} runs={runs} cores={all.cores} open={() => go({ at: "session", id: s.id })} again={again} />)}
      {all && left.length > 0 && <Group deck={deck} title="Left by sessions that are gone" runs={left.map((run) => ({ run, about: null }))} cores={all.cores} again={again} />}
      {all && all.others.length > 0 && (
        <section className="group runs" aria-label="Not started here">
          <h3><span>Not started here</span><span className="dim">what takes most, left alone</span></h3>
          <ul className="sheet">
            {all.others.map((o) => (
              <li key={`${o.container} ${o.name}`} className="run">
                <span className="kind" title={o.container ? "A container" : "A program"}><Icon name={o.container ? "machine" : "shell"} /></span>
                <span className="what"><span className="cut">{o.name}{o.count > 1 && <span className="dim"> · {o.count} processes</span>}</span></span>
                <span className="takes">{bytes(o.memory)}<span className="dim">{load(o.cpu, all.cores) ?? "idle"}</span></span>
              </li>
            ))}
          </ul>
        </section>
      )}
      {machine && <ThisMachine machine={machine} save={deck.saveLimits} />}
    </div>
  );
}

/** What a session runs besides its agents, beside it. */
export function RunsHere({ deck, session: s, all, again }: { deck: Deck; session: Session; all: Running | null; again: () => void }) {
  const runs = all ? ofSession(all, s) : [];
  const items = runs.flatMap(({ run, about }) => run.items.map((item) => ({ item, about, session: run.session })));
  const rest = items.filter((i) => i.item.what !== "agent");
  if (!all || !items.length) return null;
  return (
    <section aria-label="Runs on this machine">
      <h3>Runs now<span className="dim">{bytes(sum(items.map((i) => i.item)))} with its agents</span></h3>
      {rest.length > 0 && <ul className="sheet runs">{rest.map((i) => <RunRow key={i.item.id} deck={deck} session={i.session} item={i.item} about={i.about} cores={all.cores} again={again} />)}</ul>}
    </section>
  );
}

/** What the machine runs for the agents one at a time, and who waits for it (ADR-0028). */
function Queue({ heavy, sessions, now, go }: { heavy: Heavy[]; sessions: Session[]; now: number; go: (to: Place) => void }) {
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
    <section className="group this-machine" aria-label="How much agents may take">
      <h3>
        <span>How much agents may take</span>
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
