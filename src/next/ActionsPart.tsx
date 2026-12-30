/** A project's actions, on its page: what each is, where it runs, and how it went there. */
import { useEffect, useId, useState, useSyncExternalStore, type FormEvent } from "react";
import { MARK_OF, standing, type Action, type ActionRecord, type Where } from "./actions";
import type { Deck } from "./deck";
import { messageOf } from "./host";
import { span } from "./agents-model";
import { ago, type Workspace } from "./model";
import { Button, Icon, Mark } from "./parts";

const nameOf = (w: Where) => w.name ?? "The project's own folder";

export function ActionsPart({ deck: { actions }, workspace: { id } }: { deck: Deck; workspace: Workspace }) {
  const { all, problem: unread } = useSyncExternalStore(actions.watch, actions.read);
  const [places, setPlaces] = useState<Where[] | null>(null);
  const [open, setOpen] = useState<string | null>(null);
  const [writing, write] = useState<Action | null>(null);
  const [problem, say] = useState<string | null>(null);
  const mine = all && (all.find((a) => a.workspaceId === id) ?? null);
  const running = !!mine && Object.values(mine.rounds).some((r) => r.endedMs === null);

  // Copies come and go with tasks, so they are looked for again when something begins or ends.
  useEffect(() => {
    let left = false;
    if (mine) actions.places(id).then((p) => { if (!left) setPlaces(p); }, () => {});
    return () => { left = true; };
  }, [actions, id, !mine, running, open]);

  if (!mine) return unread ? <p className="bad actions-part" role="alert">{unread}</p> : null;
  const failed = (why: unknown) => say(messageOf(why));
  const run = (a: Action, folders?: string[]) => { say(null); setOpen(a.id); actions.run(id, a.id, folders).catch(failed); };
  const save = (to: Action[]) => { say(null); return actions.save(id, to).then(() => write(null), failed); };
  const isNew = writing && !mine.actions.some((a) => a.id === writing.id);
  const form = writing && (
    <ActionForm key={writing.id} at={writing} save={(a) => save(isNew ? [...mine.actions, a] : mine.actions.map((b) => (b.id === a.id ? a : b)))}
      cancel={() => { say(null); write(null); }} remove={isNew ? undefined : () => save(mine.actions.filter((b) => b.id !== writing.id))} />
  );

  return (
    <section className="actions-part" aria-labelledby="actions">
      <h3 id="actions" className="part-of">Actions</h3>
      <p className="lead">Commands you run often. One click runs a command in the project's folder and in every working copy of it.</p>
      {mine.actions.length > 0 && (
        <ul className="sheet">
          {mine.actions.map((a) => {
            if (writing?.id === a.id) return <li key={a.id}>{form}</li>;
            const round = mine.rounds[a.id];
            const now = round && standing(round);
            const going = round?.endedMs === null;
            const shown = open === a.id;
            return (
              <li key={a.id}>
                <div className="action">
                  <button type="button" className="line" aria-expanded={shown} onClick={() => setOpen(shown ? null : a.id)}>
                    <span className="automations-what"><span className="name cut">{a.name}</span><span className="dim mono cut">{a.command}</span></span>
                    {now && <span className="action-went" role="status"><Mark status={now.status} label={false} /><span>{now.says}</span>{!going && <span className="dim">{ago(round.endedMs!, Date.now())}</span>}</span>}
                  </button>
                  <Button className="square" aria-label={`Change ${a.name}`} title="Change" disabled={going} onClick={() => { say(null); write(a); }}><Icon name="pencil" /></Button>
                  {going ? <Button look="edged" onClick={() => void actions.stop(id, a.id)}>Stop</Button>
                    : <Button look="edged" aria-label={`Run ${a.name}`} onClick={() => run(a)}>{places && places.length > 1 ? `Run in all ${places.length}` : "Run"}</Button>}
                </div>
                {shown && <Places records={round?.records ?? []} places={places ?? []} run={going ? undefined : (folder) => run(a, [folder])} />}
              </li>
            );
          })}
        </ul>
      )}
      {isNew && <div className="sheet">{form}</div>}
      {!writing && <div className="actions"><Button look="edged" onClick={() => { say(null); write({ id: crypto.randomUUID(), name: "", command: "" }); }}>Add an action</Button></div>}
      {problem && <p className="bad" role="alert">{problem}</p>}
    </section>
  );
}

/** Where it ran, and where it could. */
function Places({ records, places, run }: { records: ActionRecord[]; places: Where[]; run?: (folder: string) => void }) {
  const [shown, show] = useState<string | null>(null);
  const rest = places.filter((p) => !records.some((r) => r.folder === p.folder));
  const only = records.length === 1;
  return (
    <ul className="action-places">
      {[...records, ...rest].map((p) => {
        const r = records.find((x) => x.folder === p.folder);
        const open = !!r?.tail && (shown === p.folder || (shown === null && (only || r.went === "failed")));
        return (
          <li key={p.folder}>
            <div className="action-place">
              {r ? <Mark status={MARK_OF[r.went]} /> : <span className="mark" />}
              <span className="cut" title={p.folder}>{nameOf(p)}</span>
              {!!r?.ms && <span className="dim">{span(r.ms)}</span>}
              {!!r?.tail && <Button aria-expanded={open} aria-label={`What it printed in ${nameOf(p)}`} onClick={() => show(open ? "" : p.folder)}>{open ? "Hide" : "Output"}</Button>}
              {run && places.some((w) => w.folder === p.folder) && places.length > 1 && <Button aria-label={`Run in ${nameOf(p)}`} onClick={() => run(p.folder)}>Run here</Button>}
            </div>
            {open && <pre className="mono action-tail">{r!.tail}</pre>}
          </li>
        );
      })}
    </ul>
  );
}

function ActionForm({ at, save, cancel, remove }: { at: Action; save: (a: Action) => void; cancel: () => void; remove?: () => void }) {
  const [draft, edit] = useState(at);
  const id = useId();
  const send = (e: FormEvent) => { e.preventDefault(); save({ ...draft, name: draft.name.trim(), command: draft.command.trim() }); };
  return (
    <form className="action-form" onSubmit={send}>
      <label htmlFor={`${id}n`}>Name</label>
      <input id={`${id}n`} className="field" autoFocus maxLength={60} placeholder="Install packages" value={draft.name} onChange={(e) => edit({ ...draft, name: e.target.value })} />
      <label htmlFor={`${id}c`}>Command</label>
      <input id={`${id}c`} className="field mono" spellCheck={false} autoCapitalize="off" placeholder="npm ci" value={draft.command} onChange={(e) => edit({ ...draft, command: e.target.value })} />
      <div className="actions">
        <Button look="filled" type="submit" disabled={!draft.name.trim() || !draft.command.trim()}>Save</Button>
        <Button look="edged" onClick={cancel}>Cancel</Button>
        {remove && <Button className="danger action-remove" onClick={remove}>Remove</Button>}
      </div>
    </form>
  );
}
