/** Prompts that run by hand or on a schedule, and what came of each run. The three
 *  pages of the old window in one: scenarios, schedules and the journal. */
import { useContext, useEffect, useRef, useState, useSyncExternalStore, type ReactNode } from "react";
import type { Place } from "./App";
import type { Deck } from "./deck";
import { asked, clock, DAYS, firstLine, lateBy, long, markOf, missing, sayRule, sayRun, sayWhen, timeIn, type Automation, type Rule, type Run, type Saved } from "./automations";
import { Elsewhere } from "./elsewhere";
import { messageOf } from "./host";
import { Markdown } from "./Markdown";
import type { Profile, Session, Workspace } from "./model";
import { Button, Choice, Icon, Mark } from "./parts";

interface Props {
  deck: Deck;
  /** One of them, or `new`. */
  id?: string;
  /** It is about to be run. */
  run?: boolean;
  workspaces: Workspace[];
  sessions: Session[];
  now: number;
  go: (to: Place) => void;
}

/** The agents there are to choose from: the profiles of this machine. */
export function useProfiles(deck: Deck): Profile[] | null {
  const [all, set] = useState<Profile[] | null>(null);
  useEffect(() => {
    let left = false;
    deck.readProfiles().then((r) => { if (!left) set(r.profiles); }, () => {});
    return () => { left = true; };
  }, [deck]);
  return all;
}

/** As many runs as are shown before one asks for more. */
const SOME = 20;

export function AutomationsPage(props: Props) {
  const { deck, id, workspaces, sessions, now, go } = props;
  const { all, runs, problem } = useSyncExternalStore(deck.automations.watch, deck.automations.read);
  const profiles = useProfiles(deck);
  const one = all?.find((a) => a.id === id);
  if (!all) return <div className="page scroll">{problem && <p className="bad" role="alert">{problem}</p>}</div>;
  if (id === "new" || one) return <One key={id} {...props} of={one} runs={(runs ?? []).filter((r) => r.skillId === id)} />;
  return (
    <div className="page scroll automations">
      <header className="automations-head">
        <h2 className="title">Automations</h2>
        {all.length > 0 && <Button look="filled" onClick={() => go({ at: "automations", id: "new" })}>New automation</Button>}
      </header>
      {problem && <p className="bad" role="alert">{problem}</p>}
      {all.length === 0 ? (
        <div className="automations-none">
          <p>Save a prompt you use again and again: a look at last night's build, a tidy-up of dependencies, notes for a release. Run it with one press, or let it run every hour, day or week.</p>
          <Button look="filled" onClick={() => go({ at: "automations", id: "new" })}>New automation</Button>
        </div>
      ) : (
        <ul className="sheet automations-list">
          {all.map((a) => <Row key={a.id} a={a} agent={a.profile ? profiles?.find((p) => p.id === a.profile)?.name : undefined} deck={deck} workspaces={workspaces} now={now} go={go} />)}
        </ul>
      )}
      {!!runs?.length && <Runs runs={runs} named sessions={sessions} now={now} go={go} />}
    </div>
  );
}

const nameOf = (id: string | null, workspaces: Workspace[]) => (id ? workspaces.find((w) => w.id === id)?.name ?? "A project that is gone" : "Any project");

function Row({ a, agent, deck, workspaces, now, go }: { a: Automation; agent?: string; deck: Deck; workspaces: Workspace[]; now: number; go: (to: Place) => void }) {
  const [problem, say] = useState<string | null>(null);
  const [busy, set] = useState(false);
  const running = a.last?.status === "running";
  const on = a.schedule?.enabled;
  // What it needs to know is asked on its own page.
  const plain = !asked(a.prompt).length && !!a.workspaceId;
  const run = () => {
    if (!plain) return go({ at: "automations", id: a.id, run: true });
    set(true);
    say(null);
    deck.runAutomation(a.id, null, {}).catch((why) => say(messageOf(why))).finally(() => set(false));
  };
  return (
    <li>
      <div className="automations-row">
        <button type="button" className="line" onClick={() => go({ at: "automations", id: a.id })}>
          {a.last ? <Mark status={markOf(a.last)} /> : <Mark status="planned" label={false} />}
          <span className="automations-what">
            <span className="name cut">{a.name}</span>
            <span className="dim cut">
              {a.schedule ? `${sayRule(a.schedule.preset)}${on ? "" : ", paused"}` : "By hand"} · {nameOf(a.workspaceId, workspaces)}{agent && ` · ${agent}`}
            </span>
          </span>
          <span className="automations-next">{running ? "Running" : on && a.nextMs ? `Next ${sayWhen(a.nextMs, now)}` : a.last ? `Last ${sayWhen(a.last.startedAt, now)}` : "Has not run yet"}</span>
        </button>
        <Button look="edged" disabled={busy} aria-label={`Run ${a.name}`} onClick={run}>Run</Button>
      </div>
      {problem && <p className="bad automations-why" role="alert">{problem}</p>}
    </li>
  );
}

/** `named`: they are of several automations. */
function Runs({ runs, named, sessions, now, go, head }: { runs: Run[]; named?: boolean; sessions: Session[]; now: number; go: (to: Place) => void; head?: ReactNode }) {
  const [all, showAll] = useState(false);
  const [open, look] = useState<string | null>(null);
  return (
    <section className="group" aria-label="Runs">
      <h3><span>Runs</span><span className="dim">{runs.length}</span>{head}</h3>
      <ul className="sheet">
        {(all ? runs : runs.slice(0, SOME)).map((r) => {
          const odd = sayRun(r, now);
          const session = sessions.find((s) => s.id === r.sessionId);
          // Of one that only ran late, what it said is worth more.
          const word = r.status === "running" ? "Running" : r.status === "ended" ? firstLine(r) ?? "It said nothing" : odd;
          const values = Object.entries(r.params ?? {});
          return (
            <li key={r.runId}>
              <button type="button" className="line automations-run" aria-expanded={open === r.runId} onClick={() => look(open === r.runId ? null : r.runId)}>
                <Mark status={markOf(r)} />
                {named && <span className="automations-of cut">{r.name}</span>}
                <span className={`cut grow ${r.status === "ended" ? "dim" : ""}`}>{word}</span>
                {r.due && lateBy(r) && <span className="automations-late">{lateBy(r)}</span>}
                {r.trigger === "schedule" && <span className="dim" title="Started by its schedule"><Icon name="clock" /></span>}
                <span className="automations-when">{sayWhen(r.startedAt, now)}</span>
              </button>
              {open === r.runId && (
                <div className="automations-told">
                  <p className="dim">
                    {[
                      r.trigger === "schedule" ? "Started by its schedule" : r.trigger === "resume" ? "Taken up again" : "Started by hand",
                      r.closedAt && r.status !== "failed-to-launch" ? `took ${long(r.closedAt - r.startedAt)}` : null,
                      ...values.map(([k, v]) => `${k}: ${v}`),
                    ].filter(Boolean).join(" · ")}
                  </p>
                  {odd && <p>{odd}.</p>}
                  {r.result && <Markdown text={r.result} />}
                  {session ? <div className="actions"><Button look="edged" onClick={() => go({ at: "session", id: session.id })}>Open its session</Button></div>
                    : r.sessionId && <p className="dim">Its session is gone. This is what it said last.</p>}
                </div>
              )}
            </li>
          );
        })}
        {!all && runs.length > SOME && <li><button type="button" className="line dim" onClick={() => showAll(true)}>All {runs.length}</button></li>}
      </ul>
    </section>
  );
}

const STARTS = [["hand", "By hand"], ["often", "Every few minutes"], ["hourly", "Every hour"], ["daily", "Every day"], ["weekly", "Every week"]] as const;
/** From Monday. */
const WEEK = [1, 2, 3, 4, 5, 6, 0].map((d) => [String(d), DAYS[d].slice(0, 3)] as const);

/** The rule of another kind, at the same time as far as that has one. */
function turned(rule: Rule | undefined, kind: Rule["kind"]): Rule {
  if (kind === "often") return { kind, minutes: 15 };
  const { hour, minute } = { hour: 9, minute: 0, ...rule };
  return kind === "hourly" ? { kind, minute } : kind === "daily" ? { kind, hour, minute } : { kind, weekday: rule?.kind === "weekly" ? rule.weekday : 1, hour, minute };
}

function One({ deck, id, run: running, of, runs, workspaces, sessions, now, go }: Props & { of?: Automation; runs: Run[] }) {
  const machine = useContext(Elsewhere);
  const here = workspaces.filter((w) => w.path);
  const blank = (): Saved => ({ id: "", name: "", icon: "play", prompt: "", workspaceId: here.length === 1 ? here[0].id : null, schedule: null, works: false });
  const saved = of ?? null;
  const profiles = useProfiles(deck);
  const [draft, edit] = useState<Saved>(() => saved ?? blank());
  const [said, say] = useState<{ text: string; bad: boolean } | null>(null);
  const [wrong, point] = useState<string | null>(null);
  const [starting, start] = useState(!!running);
  const [sure, ask] = useState<"remove" | "forget" | null>(null);
  const form = useRef<HTMLFormElement>(null);
  const rule = draft.schedule?.preset;
  const names = asked(draft.prompt);
  const change = (to: Partial<Saved>) => { say(null); point(null); edit({ ...draft, ...to }); };
  const plan = (to: Partial<NonNullable<Saved["schedule"]>> & { preset: Rule }) => change({ schedule: { defaults: {}, enabled: true, ...draft.schedule, ...to } });
  const keep = (a: Saved) => JSON.stringify([a.name.trim(), a.prompt, a.workspaceId, !!a.works, a.profile ?? null, a.schedule ? [a.schedule.preset, asked(a.prompt).map((n) => a.schedule!.defaults[n] ?? ""), a.schedule.enabled] : null]);
  const changed = !saved || keep(saved) !== keep(draft);

  const save = async (a: Saved, words: string) => {
    const lack = missing(a);
    if (lack) {
      point(lack.field);
      say({ text: lack.why, bad: true });
      form.current?.querySelector<HTMLElement>(`[data-field="${CSS.escape(lack.field)}"]`)?.focus();
      return;
    }
    const to = { ...a, id: a.id || crypto.randomUUID(), schedule: a.schedule && { ...a.schedule, defaults: Object.fromEntries(asked(a.prompt).map((n) => [n, a.schedule!.defaults[n]])) } };
    try {
      await deck.automations.save(to);
      if (saved) { edit(to); say({ text: words, bad: false }); } else go({ at: "automations", id: to.id });
    } catch (why) {
      say({ text: messageOf(why), bad: true });
    }
  };
  const away = async (what: "remove" | "forget") => {
    ask(null);
    try {
      await deck.automations[what](saved!.id);
      if (what === "remove") go({ at: "automations" });
    } catch (why) {
      say({ text: messageOf(why), bad: true });
    }
  };
  const on = saved?.schedule?.enabled;
  return (
    <div className="page scroll recipe automations">
      <header className="automations-head">
        <Button className="square to-all" aria-label="All automations" title="All automations" onClick={() => go({ at: "automations" })}><Icon name="left" /></Button>
        <h2 className="title cut">{saved?.name ?? "New automation"}</h2>
        {saved?.schedule && <Button look="edged" disabled={changed} onClick={() => void save({ ...saved, schedule: { ...saved.schedule!, enabled: !on } }, on ? "Paused. It runs only by hand until you resume it." : "It runs on its schedule again.")}>{on ? "Pause" : "Resume"}</Button>}
        {saved && <Button look="filled" disabled={changed} title={changed ? "Save it first" : undefined} onClick={() => start(!starting)} aria-expanded={starting}>Run</Button>}
      </header>
      {saved && starting && !changed && <Start key={saved.prompt} a={saved} deck={deck} here={here} close={() => start(false)} go={go} />}
      <form ref={form} onSubmit={(e) => { e.preventDefault(); void save(draft, "Saved."); }}>
        <label className="part">
          <span className="name">Name</span>
          <input className="field" data-field="name" aria-invalid={wrong === "name" || undefined} value={draft.name} autoFocus={!saved} placeholder="Look at last night's build" onChange={(e) => change({ name: e.target.value })} />
        </label>
        <label className="part">
          <span className="name">Prompt</span>
          <span className="dim">What the agent is told. A name in double braces, like <code className="mono">{"{{branch}}"}</code>, is filled in when it runs.</span>
          <textarea data-field="prompt" aria-invalid={wrong === "prompt" || undefined} rows={Math.min(16, Math.max(4, draft.prompt.split("\n").length + 1))} value={draft.prompt} onChange={(e) => change({ prompt: e.target.value })} />
        </label>
        <div className="part">
          <span className="name">What it may do</span>
          <Choice label="What it may do" hidden value={draft.works ? "works" : "reads"} options={[["reads", "Only read"], ["works", "Change code"]]} onChange={(to) => change({ works: to === "works" })} />
          <span className="dim">{draft.works ? "Each run has a copy of the project of its own. A copy in which nothing changed goes when the next run begins." : "The agent reads the code and looks things up, and changes nothing."}</span>
        </div>
        <label className="part automations-project">
          <span className="name">Project</span>
          <span className="pick">
            <select data-field="project" aria-invalid={wrong === "project" || undefined} value={here.some((w) => w.id === draft.workspaceId) ? draft.workspaceId! : ""} onChange={(e) => change({ workspaceId: e.target.value || null })}>
              <option value="">{draft.workspaceId && !here.some((w) => w.id === draft.workspaceId) ? "Its project is not on this machine" : "Ask me when it runs"}</option>
              {here.map((w) => <option key={w.id} value={w.id}>{w.name}</option>)}
            </select>
            <Icon name="chevron" />
          </span>
        </label>
        {profiles && (profiles.length > 0 || !!draft.profile) && (
          <label className="part">
            <span className="name">Agent</span>
            <span className="pick">
              <select data-field="agent" value={draft.profile ?? ""} onChange={(e) => change({ profile: e.target.value || null })}>
                <option value="">The project's own</option>
                {profiles.map((p) => <option key={p.id} value={p.id}>{p.name}</option>)}
                {draft.profile && !profiles.some((p) => p.id === draft.profile) && <option value={draft.profile}>One that was removed</option>}
              </select>
              <Icon name="chevron" />
            </span>
          </label>
        )}
        <div className="part">
          <span className="name">When it runs</span>
          <Choice label="When it runs" hidden value={rule?.kind ?? "hand"} options={STARTS} onChange={(to) => (to === "hand" ? change({ schedule: null }) : plan({ preset: turned(rule, to) }))} />
          {rule?.kind === "weekly" && <Choice label="Day" hidden value={String(rule.weekday)} options={WEEK} onChange={(d) => plan({ preset: { ...rule, weekday: Number(d) } })} />}
          {rule?.kind === "often" ? <Often rule={rule} change={(preset) => plan({ preset })} /> : rule && <At rule={rule} change={(preset) => plan({ preset })} />}
          {rule && names.map((n) => (
            <label key={n} className="automations-value">
              <span className="mono">{n}</span>
              <input className="field" data-field={n} aria-invalid={wrong === n || undefined} value={draft.schedule!.defaults[n] ?? ""} onChange={(e) => plan({ preset: rule, defaults: { ...draft.schedule!.defaults, [n]: e.target.value } })} />
            </label>
          ))}
          {rule && (
            <span className="dim">
              {sayRule(rule)}{machine ? `, by the clock of ${machine}` : ""}{!draft.schedule!.enabled ? ", but it is paused" : saved?.nextMs && !changed ? `. Next ${sayWhen(saved.nextMs, now)}` : ""}.
              {" "}{rule.kind === "often" ? "While a run is still going, the next ones are passed over." : "If the machine is off then, it runs once when it is back, unless twelve hours have passed."}
            </span>
          )}
        </div>
        <div className="actions">
          <Button look="filled" type="submit" disabled={!changed}>Save</Button>
          {saved && changed && <Button look="edged" onClick={() => { edit(saved); say(null); point(null); }}>Undo the changes</Button>}
          {said && <span className={said.bad ? "bad" : "dim"} role={said.bad ? "alert" : "status"}>{said.text}</span>}
        </div>
      </form>
      {runs.length > 0 && <Runs runs={runs} sessions={sessions} now={now} go={go} head={
        <span className="automations-forget">
          {sure === "forget" ? <><Button look="edged" className="danger" onClick={() => void away("forget")}>Forget all {runs.length}</Button><Button look="edged" onClick={() => ask(null)}>Keep them</Button></>
            : <Button onClick={() => ask("forget")}>Forget them</Button>}
        </span>
      } />}
      {saved && (
        <section className="remove-part" aria-label="Remove">
          <div className="actions">
            {sure === "remove" ? <><Button look="edged" className="danger" onClick={() => void away("remove")}>Remove {saved.name}</Button><Button look="edged" onClick={() => ask(null)}>Keep it</Button></>
              : <Button look="edged" onClick={() => ask("remove")}>Remove this automation</Button>}
            <span className="dim">Its sessions and the record of its runs stay.</span>
          </div>
        </section>
      )}
    </div>
  );
}

type Often = Extract<Rule, { kind: "often" }>;

/** How many minutes apart, and between which hours of the day. An empty one is no limit. */
function Often({ rule, change }: { rule: Often; change: (to: Rule) => void }) {
  const minutes = (text: string) => (/^\s*\d{1,3}\s*$/.test(text) && Number(text) >= 1 && Number(text) <= 720 ? Number(text) : null);
  return (
    <div className="automations-often">
      <Typed label="Minutes apart" shown={String(rule.minutes)} good={(t) => minutes(t) !== null} change={(t) => change({ ...rule, minutes: minutes(t)! })} />
      {(["from", "to"] as const).map((end) => (
        <Typed key={end} label={end === "from" ? "Not before" : "Not after"} empty="any time" shown={rule[end] ? clock(rule[end]!.hour, rule[end]!.minute) : ""}
          good={(t) => !t.trim() || !!timeIn(t)} change={(t) => change({ ...rule, [end]: timeIn(t) ?? undefined })} />
      ))}
    </div>
  );
}

/** What cannot be read is left as it was when one goes away. */
function Typed({ label, shown, empty, good, change }: { label: string; shown: string; empty?: string; good: (text: string) => boolean; change: (text: string) => void }) {
  const [typed, type] = useState<string | null>(null);
  return (
    <label className="automations-at">
      <span className="dim">{label}</span>
      <input className="field" inputMode="numeric" placeholder={empty} value={typed ?? shown} aria-invalid={(typed !== null && !good(typed)) || undefined}
        onChange={(e) => { type(e.target.value); if (good(e.target.value)) change(e.target.value); }} onBlur={() => type(null)} />
    </label>
  );
}

/** The time of a rule. What cannot be read as one is left as it was when one goes away. */
function At({ rule, change }: { rule: Exclude<Rule, Often>; change: (to: Rule) => void }) {
  const shown = rule.kind === "hourly" ? String(rule.minute) : clock(rule.hour, rule.minute);
  const [typed, type] = useState<string | null>(null);
  const read = (text: string): Rule | null => {
    if (rule.kind === "hourly") return /^\s*[0-5]?\d\s*$/.test(text) ? { ...rule, minute: Number(text) } : null;
    const time = timeIn(text);
    return time && { ...rule, ...time };
  };
  useEffect(() => type(null), [rule.kind]);
  return (
    <label className="automations-at">
      <span className="dim">{rule.kind === "hourly" ? "Minutes past the hour" : "At"}</span>
      <input className="field" inputMode="numeric" value={typed ?? shown} aria-invalid={(typed !== null && !read(typed)) || undefined}
        onChange={(e) => { type(e.target.value); const to = read(e.target.value); if (to) change(to); }} onBlur={() => type(null)} />
    </label>
  );
}

/** What has to be known before it runs. */
function Start({ a, deck, here, close, go }: { a: Automation; deck: Deck; here: Workspace[]; close: () => void; go: (to: Place) => void }) {
  const names = asked(a.prompt);
  const [values, fill] = useState<Record<string, string>>(() => {
    const before = a.last?.params ?? {};
    return Object.fromEntries(names.map((n) => [n, a.schedule?.defaults[n] ?? before[n] ?? ""]));
  });
  const [project, choose] = useState(a.workspaceId ?? here[0]?.id ?? "");
  const [problem, say] = useState<string | null>(null);
  const [busy, set] = useState(false);
  const begin = () => {
    set(true);
    say(null);
    deck.runAutomation(a.id, a.workspaceId ? null : project || null, values)
      .then((session) => go({ at: "session", id: session }), (why) => { say(messageOf(why)); set(false); });
  };
  const ready = names.every((n) => values[n].trim()) && !!project;
  return (
    <form className="automations-start" aria-label="Run it" onSubmit={(e) => { e.preventDefault(); if (ready && !busy) begin(); }}>
      {!a.workspaceId && (
        <label className="automations-value">
          <span>Project</span>
          <span className="pick">
            <select value={project} onChange={(e) => choose(e.target.value)}>{here.map((w) => <option key={w.id} value={w.id}>{w.name}</option>)}</select>
            <Icon name="chevron" />
          </span>
        </label>
      )}
      {names.map((n, i) => (
        <label key={n} className="automations-value">
          <span className="mono">{n}</span>
          <input className="field" autoFocus={i === 0} value={values[n]} onChange={(e) => fill({ ...values, [n]: e.target.value })} />
        </label>
      ))}
      <div className="actions">
        <Button look="filled" type="submit" disabled={!ready || busy}>Run it now</Button>
        <Button look="edged" onClick={close}>Not now</Button>
        {problem ? <span className="bad" role="alert">{problem}</span> : <span className="dim">{a.works ? "It works in a copy of its own." : "It only reads."}</span>}
      </div>
    </form>
  );
}
