/** What the accounts of a machine have left: a line for each under the machine's name in the
 *  sidebar, what it says of itself when it is pointed at, and the page it leads to. */
import { useEffect, useId, useRef, useState } from "react";
import { createPortal } from "react-dom";
import type { Place } from "./App";
import type { Deck } from "./deck";
import { messageOf } from "./host";
import { ago, tokens, type RuntimeUsage, type Session, type Usage } from "./model";
import { Button, Choice, Icon } from "./parts";
import { known, level, reading, resets, shareOf, shortName, silence, useUsage } from "./Usage";

const agoWords = (ms: number, now: number) => (now - ms < 60_000 ? "just now" : `${ago(ms, now)} ago`);

/** Whose limits they are, as far as that is said. */
function Account({ usage }: { usage: Usage }) {
  const plan = usage.plan === "apiKey" ? "API key" : usage.plan;
  return <>{usage.account && <span className="account">{usage.account}</span>}{plan && <span className="plan dim">{plan}</span>}</>;
}

/** Long enough that the way across the sidebar opens none of them. */
const DWELL = 250;

/** A line for each runtime on the machine that says what is left. */
export function MachineLimits({ deck, machine, open }: { deck: Deck; /** Its name, where there are several. */ machine: string | null; open: (runtime: string) => void }) {
  const all = useUsage(deck);
  const told = Array.isArray(all) ? all.flatMap(({ runtime, usage }) => (usage && known(usage).length > 0 ? [{ runtime, usage }] : [])) : [];
  return told.map((of) => <Line key={of.runtime.id} of={of} named={told.length > 1} machine={machine} open={() => open(of.runtime.id)} />);
}

function Line({ of: { runtime, usage }, named, machine, open }: {
  of: { runtime: RuntimeUsage["runtime"]; usage: Usage };
  /** There is another one, so it is said whose these are. */
  named: boolean;
  machine: string | null;
  open: () => void;
}) {
  const id = useId();
  const line = useRef<HTMLButtonElement>(null);
  const timer = useRef<ReturnType<typeof setTimeout>>(undefined);
  const [at, setAt] = useState<{ left: number; top: number; now: number } | null>(null);
  const show = () => {
    const box = line.current?.getBoundingClientRect();
    // Beside the sidebar, so that what is under it can still be read.
    if (box) setAt({ left: (line.current!.closest(".sidebar")?.getBoundingClientRect() ?? box).right + 8, top: box.top, now: Date.now() });
  };
  const hide = () => { clearTimeout(timer.current); setAt(null); };
  useEffect(() => () => clearTimeout(timer.current), []);
  const windows = known(usage);
  const said = windows.map((w) => `${shortName(w)} ${reading(w)}`).join(", ");
  return (
    <>
      <button ref={line} type="button" className="quota" aria-label={`Limits of ${runtime.name}${machine ? ` on ${machine}` : ""}: ${said}`} aria-describedby={at ? id : undefined}
        onClick={() => { hide(); open(); }}
        onPointerEnter={(e) => { if (e.pointerType !== "touch") timer.current = setTimeout(show, DWELL); }} onPointerLeave={hide}
        onFocus={(e) => { if (e.currentTarget.matches(":focus-visible")) show(); }} onBlur={hide}
        onKeyDown={(e) => { if (e.key === "Escape" && at) { e.stopPropagation(); hide(); } }}>
        {named && <span className="of cut">{runtime.name}</span>}
        {windows.map((w) => {
          const share = shareOf(w);
          return (
            <span key={w.id} className="limit">
              <span className="cut">{shortName(w)}</span>
              <span className={`share ${level(w)}`}>{share === null ? "used" : `${w.source === "reported" ? "" : "~"}${Math.round(share * 100)}%`}</span>
              {share !== null && <span className={`progress ${level(w)}`}><span style={{ width: `${share * 100}%` }} /></span>}
            </span>
          );
        })}
      </button>
      {at && createPortal(
        <div id={id} role="tooltip" className="quota-more" style={{ left: at.left, top: `min(${at.top}px, calc(100vh - 250px))` }}>
          <p className="who"><b>{runtime.name}</b><Account usage={usage} />{machine && <span className="dim">On {machine}</span>}</p>
          {windows.map((w) => (
            <p key={w.id} className="window">
              <span>{w.label}</span><span className={`share ${level(w)}`}>{reading(w)}</span>
              {w.resetsAt !== null && <span className="dim">Resets {resets(w.resetsAt, at.now)}</span>}
            </p>
          ))}
          {usage.credit && <p><span className="dim">Paid apart from the plan:</span> {usage.credit}</p>}
          {usage.fetchedAt && <p className="dim">Read {agoWords(usage.fetchedAt, at.now)}. Press for more.</p>}
        </div>, document.body)}
    </>
  );
}

/** What the sessions of each project on this machine used with one runtime, the most first. */
function byProject(sessions: Session[], runtime: string): { name: string; color?: string; spent: number; count: number }[] {
  const sums = new Map<string, { name: string; color?: string; spent: number; count: number }>();
  for (const s of sessions) {
    if (s.runsIn !== runtime || !s.spent) continue;
    const key = s.workspace?.id ?? "";
    const sum = sums.get(key) ?? { name: s.workspace?.name ?? "Without a project", color: s.workspace?.color, spent: 0, count: 0 };
    sums.set(key, { ...sum, spent: sum.spent + s.spent, count: sum.count + 1 });
  }
  return [...sums.values()].sort((a, b) => b.spent - a.spent);
}

export function LimitsPage({ deck, machine, runtime, sessions, now, go }: {
  deck: Deck;
  machine: string | null;
  /** The first there is when none was asked for. */
  runtime?: string;
  sessions: Session[];
  now: number;
  go: (to: Place) => void;
}) {
  const all = useUsage(deck);
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const here = Array.isArray(all) ? all.filter((u) => u.usage) : [];
  const shown = here.find((u) => u.runtime.id === runtime) ?? here[0];
  const again = async () => {
    setBusy(true);
    setProblem(null);
    try { await deck.readUsage(true); } catch (why) { setProblem(messageOf(why)); }
    setBusy(false);
  };
  const title = <h2 className="title">Limits{machine && <span className="dim"> on {machine}</span>}</h2>;
  if (!shown) {
    return <div className="page scroll">{title}<p className="dim">{all === null ? "Reading the limits…" : all === "failed" ? "The limits could not be read." : "Nothing on this machine reports limits."}</p></div>;
  }
  const { runtime: r, usage: u } = shown as { runtime: RuntimeUsage["runtime"]; usage: Usage };
  const windows = known(u);
  const projects = byProject(sessions, r.id);
  return (
    <div className="page scroll quota-page">
      {title}
      {here.length > 1 && <Choice label="Provider" hidden value={r.id} options={here.map((h) => [h.runtime.id, h.runtime.name] as const)} onChange={(runtime) => go({ at: "limits", runtime })} />}
      <section className="group" aria-label={`What ${r.name} has left`}>
        <h3><span>{r.name}</span><span className="who"><Account usage={u} /></span>
          <span className="dim read">{busy ? "Reading…" : u.fetchedAt ? `Read ${agoWords(u.fetchedAt, now)}` : null}</span>
          <Button className="square" disabled={busy} aria-label="Read again" title="Read again" onClick={() => void again()}><Icon name="again" /></Button>
        </h3>
        {problem && <p className="bad" role="alert">{problem}</p>}
        <ul className="sheet">
          {windows.map((w) => {
            const share = shareOf(w);
            return (
              <li key={w.id} className="limit">
                <span className="name">{w.label}</span>
                <span className={`share ${level(w)}`}>{reading(w)}</span>
                {share !== null && <span className={`progress ${level(w)}`} aria-hidden="true"><span style={{ width: `${share * 100}%` }} /></span>}
                {(w.resetsAt !== null || w.note) && <span className="dim">{[w.resetsAt !== null && `Resets ${resets(w.resetsAt, now)}`, w.note].filter(Boolean).join(". ")}</span>}
              </li>
            );
          })}
          {windows.length === 0 && <li className="limit"><span className="dim">{silence(r.name, u)}</span></li>}
          {u.credit && <li className="limit"><span className="name">Paid apart from the plan</span><span className="share">{u.credit}</span></li>}
        </ul>
      </section>
      {u.details?.spans.map((span) => (
        <section key={span.title} className="group" aria-label={`What was used, ${span.title}`}>
          <h3><span>{span.title}</span>{span.about && <span className="dim">{span.about}</span>}</h3>
          <ul className="sheet">
            {span.facts.map((f, i) => (
              <li key={i} className="went-on">
                <span className="share">{f.share !== null && `${Math.round(f.share * 100)}%`}</span>
                <span><span>{f.text}</span>{f.hint && <span className="dim">{f.hint}</span>}</span>
              </li>
            ))}
          </ul>
        </section>
      ))}
      {u.details?.note && <p className="dim says-so">{r.name} says of this: {u.details.note}.</p>}
      {projects.length > 0 && (
        <section className="group" aria-label="By project">
          <h3><span>By project</span><span className="dim">Sessions of this app here, since each began</span></h3>
          <ul className="sheet">
            {projects.map((p) => (
              <li key={p.name} className="limit">
                <span className="name"><span className={p.color ? "swatch" : "swatch none"} style={{ background: p.color }} />{p.name}</span>
                <span className="share">{tokens(p.spent)} tokens</span>
                <span className="progress" aria-hidden="true"><span style={{ width: `${(p.spent / projects[0].spent) * 100}%` }} /></span>
                <span className="dim">{p.count === 1 ? "1 session" : `${p.count} sessions`}</span>
              </li>
            ))}
          </ul>
        </section>
      )}
    </div>
  );
}
