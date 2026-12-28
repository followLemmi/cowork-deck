/** Having the same projects, memory and plans on every computer of one's own: turning it
 *  on, which computers, which projects, and what it wants to know. */
import { useEffect, useState, useSyncExternalStore, type FormEvent } from "react";
import type { Deck } from "./deck";
import { useMachine } from "./elsewhere";
import { messageOf } from "./host";
import type { Machine } from "./Machines";
import type { Workspace } from "./model";
import { Button, Choice, Icon } from "./parts";
import { ago, plainRepo, type Shared } from "./sync";

type Act = (what: () => Promise<unknown>) => Promise<void>;
const day = (ms: number) => new Date(ms).toLocaleDateString("en", { day: "numeric", month: "short", year: "numeric" });
const WHICH = [["every", "All, and new ones"], ["some", "I choose"]] as const;

export function SyncPage({ deck, workspaces, near }: {
  deck: Deck;
  workspaces: Workspace[];
  /** The machines this one reaches, which can be let in without typing a code. */
  near: Machine[];
}) {
  const { sync } = deck;
  const state = useSyncExternalStore(sync.watch, sync.read);
  const machine = useMachine();
  const [busy, setBusy] = useState(false);
  const [problem, say] = useState<string | null>(null);
  /** The recovery key, while it is on the screen. */
  const [key, show] = useState<string | null>(null);
  useEffect(() => { void sync.load(); }, [sync]);
  const act: Act = async (what) => {
    setBusy(true);
    say(null);
    try { await what(); } catch (why) { say(messageOf(why)); } finally { setBusy(false); }
  };
  if (!state) return null;
  const at = { deck, state, busy, act, here: machine === "this machine" };
  return (
    <div className="page scroll settings sync">
      <h2 className="title">Sync</h2>
      <p className="lead">
        Your projects and conversations, what is remembered, your plans and automations, the same on every computer of yours. Everything
        is encrypted before it leaves, and the server cannot read it. The files of a project and your passwords are never sent.
      </p>
      {(problem ?? state.problem) && <p className="bad" role="alert">{problem ?? state.problem}</p>}
      {key && <Recovery value={key} done={() => show(null)} />}
      {state.on ? <>
        <Questions {...at} />
        <Computers {...at} near={near} />
        <Projects {...at} workspaces={workspaces} />
        <Rest {...at} show={show} />
      </> : state.server ? <Begin {...at} show={show} />
        : <p className="dim">This build of cowork-deck was given no sync server.</p>}
    </div>
  );
}

interface At { deck: Deck; state: Shared; busy: boolean; act: Act; /** It is this machine that is looked at. */ here: boolean }

function Begin({ deck, busy, act, here, show }: At & { show: (key: string) => void }) {
  const [which, choose] = useState<"every" | "some">("every");
  const [code, write] = useState("");
  const every = which === "every";
  const join = (e: FormEvent) => {
    e.preventDefault();
    void act(() => deck.sync.act("join_vault", { code, every }));
  };
  return (
    <>
      <section className="group" aria-label="Projects">
        <div className="sheet">
          <div className="settings-row">
            <span className="settings-what"><span className="name">Projects to share</span><span className="dim">Each can be changed later</span></span>
            <Choice label="Projects to share" hidden value={which} onChange={choose} options={WHICH} />
          </div>
        </div>
      </section>
      <div className="sync-ways">
        {here && (
          <section className="sheet" aria-labelledby="sync-first">
            <h3 id="sync-first">This is my first computer</h3>
            <p className="dim">The others are added from here afterwards.</p>
            <Button look="filled" disabled={busy} onClick={() => void act(async () => show(await deck.sync.act<string>("make_vault", { every })))}>Turn on</Button>
          </section>
        )}
        <section className="sheet" aria-labelledby="sync-next">
          <h3 id="sync-next">It is on another one already</h3>
          <p className="dim">There, open Sync and choose “Add a computer”. A recovery key works too.</p>
          <form onSubmit={join}>
            <input className="field mono" aria-label="Code" placeholder="Code" spellCheck={false} autoComplete="off" value={code} onChange={(e) => write(e.target.value)} />
            <Button type="submit" look={code.trim() ? "filled" : "edged"} disabled={busy || !code.trim()}>Join</Button>
          </form>
        </section>
      </div>
    </>
  );
}

function Copied({ text }: { text: string }) {
  const [copied, set] = useState(false);
  return <Button look="edged" onClick={() => void navigator.clipboard?.writeText(text).then(() => set(true), () => {})}>{copied ? "Copied" : "Copy"}</Button>;
}

function Recovery({ value, done }: { value: string; done: () => void }) {
  return (
    <section className="sheet sync-key" aria-label="Recovery key">
      <h3>Keep this recovery key</h3>
      <p className="dim">If you lose every computer, only this brings your data back. Put it in a password manager. It is not shown again.</p>
      <div><code className="mono">{value}</code><Copied text={value} /><Button look="filled" onClick={done}>I have kept it</Button></div>
    </section>
  );
}

function Questions({ deck, state, busy, act }: At) {
  if (state.alike.length === 0) return null;
  return (
    <section className="group" aria-label="Questions">
      <h3>Is it one project?</h3>
      <ul className="sheet">
        {state.alike.map((q) => {
          const answer = (same: boolean) => void act(() => deck.sync.act("answer_alike", { came: q.came, mine: q.mine, same }));
          return (
            <li key={q.came + q.mine} className="settings-row">
              <span className="settings-what">
                <span className="name">{q.mineName}{q.cameName !== q.mineName && `, called ${q.cameName} on another computer`}</span>
                <span className="dim">It is here and on another computer, both of <span className="mono">{plainRepo(q.repo)}</span></span>
              </span>
              <span className="sync-do">
                <Button look="edged" disabled={busy} onClick={() => answer(false)}>Two projects</Button>
                <Button look="filled" disabled={busy} onClick={() => answer(true)}>One project</Button>
              </span>
            </li>
          );
        })}
      </ul>
      <p className="dim settings-lead">Of one project the memory is put together. It keeps its folder and its sessions on each computer.</p>
    </section>
  );
}

function Computers({ deck, state, busy, act, here, near }: At & { near: Machine[] }) {
  const [code, give] = useState<string | null>(null);
  const [sure, ask] = useState<string | null>(null);
  const others = near.filter((m) => !state.machines.some((k) => k.name === m.name));
  // Once it was used it is no good any more.
  const count = state.machines.length;
  useEffect(() => give(null), [count]);
  return (
    <section className="group" aria-label="Computers">
      <h3>Computers</h3>
      <ul className="sheet">
        {state.machines.map((m) => (
          <li key={m.id} className="settings-row">
            <span className="settings-what"><span className="name">{m.name}</span><span className="dim">{m.me ? here ? "This computer" : "The one you look at" : `Since ${day(m.addedMs)}`}</span></span>
            {!m.me && here && (sure === m.id ? <span className="sync-do">
              <Button look="edged" onClick={() => ask(null)}>Keep</Button>
              <Button look="edged" className="danger" disabled={busy} onClick={() => void act(async () => { await deck.sync.act("remove_from_vault", { machine: m.id }); ask(null); })}>Remove {m.name}</Button>
            </span> : <Button look="edged" disabled={busy} title="It keeps what it has, and gets nothing new" onClick={() => ask(m.id)}>Remove</Button>)}
          </li>
        ))}
        {here && others.map((m) => (
          <li key={m.id} className="settings-row">
            <span className="settings-what"><span className="name">{m.name}</span><span className="dim">You reach it from here, so it needs no code</span></span>
            <Button look="edged" disabled={busy} onClick={() => void act(() => deck.sync.act("add_to_vault", { machine: m.id }))}>Add</Button>
          </li>
        ))}
        {here && (
          <li className="settings-row">
            {code ? <>
              <span className="settings-what"><code className="mono sync-code">{code}</code><span className="dim">On the other computer: Settings, Sync, and type it there. It is good for one computer and 10 minutes.</span></span>
              <Copied text={code} />
            </> : <button type="button" className="sync-add" disabled={busy} onClick={() => void act(async () => give(await deck.host.call<string>("invite_to_vault")))}><Icon name="plus" />Add a computer</button>}
          </li>
        )}
      </ul>
    </section>
  );
}

function Projects({ deck, state, busy, act, workspaces }: At & { workspaces: Workspace[] }) {
  const asked = new Set(state.alike.map((q) => q.mine));
  const share = (workspaceId: string | null, travels: boolean) => void act(() => deck.sync.act("share_project", { workspaceId, travels }));
  return (
    <section className="group" aria-label="Projects">
      <h3>Projects</h3>
      <div className="sheet">
        <div className="settings-row">
          <span className="settings-what"><span className="name">Share</span></span>
          <Choice label="Projects to share" hidden value={state.every ? "every" : "some"} onChange={(to) => share(null, to === "every")} options={WHICH} />
        </div>
        {workspaces.map((w) => (
          <label key={w.id} className="settings-row sync-project">
            <input type="checkbox" checked={state.shared.includes(w.id)} disabled={busy || asked.has(w.id)} onChange={(e) => share(w.id, e.target.checked)} />
            <span className="swatch" style={{ background: w.color }} />
            <span className="settings-what"><span className="name cut">{w.name}</span>{asked.has(w.id) && <span className="dim">Waits for your answer above</span>}</span>
          </label>
        ))}
        {state.away.map((w) => (
          <div key={w.id} className="settings-row">
            <span className="settings-what"><span className="name">{w.name}</span><span className="dim">Only on your other computers</span></span>
            <Button look="edged" disabled={busy} onClick={() => void act(() => deck.sync.act("bring_project", { workspaceId: w.id }))}>Have it here</Button>
          </div>
        ))}
      </div>
      <p className="dim settings-lead">A project that is not shared any more stays on every computer that has it, and is deleted from the server.</p>
    </section>
  );
}

function Rest({ deck, state, busy, act, here, show }: At & { show: (key: string) => void }) {
  const [sure, ask] = useState<"leave" | "erase" | null>(null);
  const [now, tick] = useState(() => Date.now());
  useEffect(() => {
    tick(Date.now());
    const timer = setInterval(() => tick(Date.now()), 30_000);
    return () => clearInterval(timer);
  }, [state]);
  const end = (method: string) => void act(async () => { await deck.sync.act(method); ask(null); });
  return (
    <section className="group" aria-label="More">
      <h3>More</h3>
      <div className="sheet">
        <div className="settings-row">
          <span className="settings-what"><span className="name">Last synced</span><span className="dim">{state.doneMs ? ago(state.doneMs, now) : "Not yet"}. It goes on by itself every minute.</span></span>
          <Button look="edged" disabled={busy} onClick={() => void act(() => deck.sync.act("sync_vault"))}>Sync now</Button>
        </div>
        {state.odd.length > 0 && (
          <div className="settings-row">
            <span className="settings-what"><span className="name">Not synced</span><span className="dim">Larger than 1 MB, or not text: <span className="mono">{state.odd.join(", ")}</span></span></span>
          </div>
        )}
        {here && (
          <div className="settings-row">
            <span className="settings-what"><span className="name">Recovery key</span><span className="dim">A new one takes the place of the one you kept</span></span>
            <Button look="edged" disabled={busy} onClick={() => void act(async () => show(await deck.sync.act<string>("renew_vault_key")))}>Make a new one</Button>
          </div>
        )}
        <div className="settings-row">
          <span className="settings-what"><span className="name">Turn off on this computer</span><span className="dim">Everything stays here, and on the others it goes on</span></span>
          {sure === "leave" ? <span className="sync-do"><Button look="edged" onClick={() => ask(null)}>Keep it on</Button><Button look="edged" className="danger" disabled={busy} onClick={() => end("leave_vault")}>Turn it off</Button></span>
            : <Button look="edged" disabled={busy} onClick={() => ask("leave")}>Turn off</Button>}
        </div>
        {here && (
          <div className="settings-row">
            <span className="settings-what"><span className="name">Delete from the server</span><span className="dim">It ends on every computer, and each keeps what it has</span></span>
            {sure === "erase" ? <span className="sync-do"><Button look="edged" onClick={() => ask(null)}>Keep it</Button><Button look="edged" className="danger" disabled={busy} onClick={() => end("erase_vault")}>Delete it for all</Button></span>
              : <Button look="edged" disabled={busy} onClick={() => ask("erase")}>Delete</Button>}
          </div>
        )}
      </div>
    </section>
  );
}
