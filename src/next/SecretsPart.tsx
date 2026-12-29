/** A project's secrets, on its page: variables for the commands the deck runs itself, which no
 *  agent is given (ADR-0036). A value goes in and never comes back: there is nothing here to show
 *  or copy one, since the core does not tell it. */
import { useEffect, useId, useState, type FormEvent } from "react";
import type { Where } from "./actions";
import type { Deck, Secret } from "./deck";
import { codeOf, messageOf } from "./host";
import type { Workspace } from "./model";
import { Button, Icon } from "./parts";

const HELD: Record<Secret["held"], string> = { keychain: "in the system's keychain", file: "in a file only you can read, as there is no keychain" };
const whereOf = (s: Secret) => (!s.folder ? "The whole project" : s.gone ? `${s.copy}, a copy that is gone` : `Only ${s.copy}`);

/** What is being written: one that is there, or a new one. */
type Draft = { of: Secret | null; name: string; folder: string; value: string };

export function SecretsPart({ deck: { secrets, actions }, workspace: { id } }: { deck: Deck; workspace: Workspace }) {
  const [all, setAll] = useState<Secret[] | null>(null);
  const [places, setPlaces] = useState<Where[]>([]);
  const [draft, write] = useState<Draft | null>(null);
  const [busy, setBusy] = useState(false);
  const [problem, say] = useState<string | null>(null);
  const field = useId();

  useEffect(() => {
    let left = false;
    secrets.list(id).then((s) => { if (!left) setAll(s); }, (why) => { if (!left && codeOf(why) !== "unknown-method") say(messageOf(why)); });
    return () => { left = true; };
  }, [secrets, id]);

  if (!all) return problem ? <p className="bad actions-part" role="alert">{problem}</p> : null;

  const begin = (of: Secret | null) => {
    say(null);
    write({ of, name: of?.name ?? "", folder: of?.folder ?? "", value: "" });
    if (!of) actions.places(id).then((p) => setPlaces(p.filter((w) => w.name)), () => {});
  };
  /** Do it and read again. A keychain may ask the person something first. */
  const done = (what: Promise<unknown>) => {
    say(null);
    setBusy(true);
    what.then(() => secrets.list(id)).then((s) => { setAll(s); write(null); }, (why) => say(messageOf(why))).finally(() => setBusy(false));
  };
  const send = (e: FormEvent) => { e.preventDefault(); if (draft) done(secrets.set(id, draft.name.trim(), draft.folder || null, draft.value)); };

  const form = draft && (
    <form className="action-form" onSubmit={send} autoComplete="off">
      {!draft.of && (
        <>
          <label htmlFor={`${field}n`}>Variable</label>
          <input id={`${field}n`} className="field mono" autoFocus spellCheck={false} autoCapitalize="off" autoCorrect="off" placeholder="DATABASE_URL" value={draft.name} onChange={(e) => write({ ...draft, name: e.target.value })} />
        </>
      )}
      <label htmlFor={`${field}v`}>{draft.of ? "New value" : "Value"}</label>
      <textarea id={`${field}v`} className="field mono secret-value" rows={1} autoFocus={!!draft.of} spellCheck={false} autoCapitalize="off" autoCorrect="off" autoComplete="off" value={draft.value} onChange={(e) => write({ ...draft, value: e.target.value })} />
      {!draft.of && places.length > 0 && (
        <>
          <label htmlFor={`${field}w`}>For</label>
          <span className="pick">
            <select id={`${field}w`} value={draft.folder} onChange={(e) => write({ ...draft, folder: e.target.value })}>
              <option value="">The whole project</option>
              {places.map((p) => <option key={p.folder} value={p.folder}>Only {p.name}</option>)}
            </select>
            <Icon name="chevron" />
          </span>
        </>
      )}
      <div className="actions">
        <Button look="filled" type="submit" disabled={busy || !draft.name.trim() || !draft.value.trim()}>{busy ? "Saving" : draft.of ? "Replace" : "Save"}</Button>
        <Button look="edged" disabled={busy} onClick={() => { say(null); write(null); }}>Cancel</Button>
        {draft.of && <Button className="danger action-remove" disabled={busy} onClick={() => done(secrets.remove(id, draft.of!.id))}>Remove</Button>}
      </div>
    </form>
  );

  return (
    <section className="actions-part" aria-labelledby="secrets">
      <h3 id="secrets" className="part-of">Secrets</h3>
      <p className="lead">Variables for the actions above and for setting up a copy. Agents are told only their names: they run an action, and the value is hidden in what it prints.</p>
      {all.length > 0 && (
        <ul className="sheet">
          {all.map((s) => (
            <li key={s.id}>
              {draft?.of?.id === s.id ? <><p className="secret-of"><span className="mono">{s.name}</span><span className="dim">{whereOf(s)}</span></p>{form}</> : (
                <div className="action is-secret">
                  <div className="line secret">
                    <span className="automations-what"><span className="name mono cut">{s.name}</span><span className="dim"><span className={s.gone ? "secret-gone" : undefined}>{whereOf(s)}</span> · {HELD[s.held]}</span></span>
                  </div>
                  {s.gone ? <Button look="edged" aria-label={`Remove ${s.name} of ${s.copy}`} disabled={busy} onClick={() => done(secrets.remove(id, s.id))}>Remove</Button>
                    : <Button className="square" aria-label={`Replace ${s.name}${s.copy ? ` of ${s.copy}` : ""}`} title="Replace or remove" onClick={() => begin(s)}><Icon name="pencil" /></Button>}
                </div>
              )}
            </li>
          ))}
        </ul>
      )}
      {draft && !draft.of && <div className="sheet">{form}</div>}
      {!draft && <div className="actions"><Button look="edged" onClick={() => begin(null)}>Add a secret</Button></div>}
      {problem && <p className="bad" role="alert">{problem}</p>}
    </section>
  );
}
