/** A project's reviews: what is looked for in a task's changes before its pull request,
 *  in which order, and with which agent profile (ADR-0027). */
import { useEffect, useState } from "react";
import type { Deck } from "./deck";
import { messageOf } from "./host";
import type { Profile, Review } from "./model";
import { Button, Icon } from "./parts";

/** As in the core. */
const MOST = 6;

/** To begin with, and to change. */
const READY: readonly Review[] = [
  { name: "Correctness", aim: "Behaviour that is wrong: a case that is not handled, a wrong result, a race, an error that is swallowed, something that worked before and does not now." },
  { name: "Security", aim: "What lets somebody do or see what they should not: input that is trusted, a missing check of who asks, a secret that is written down or logged, a path or a command built from what a user sent." },
  { name: "Tests", aim: "Behaviour this adds or changes that no test would notice breaking, and tests that pass whatever the code does." },
  { name: "Simplicity", aim: "Code that is more than the task needs: something the project already has, a part nobody uses, a layer that only passes things on." },
];

type Draft = Review & { key: number };
let keys = 0;
const draftOf = (r: Review): Draft => ({ ...r, key: ++keys });
const plain = (all: Draft[]): Review[] => all.map(({ name, aim, profile }) => ({ name: name.trim(), aim: aim.trim(), ...(profile ? { profile } : {}) }));

export function ReviewsPart({ deck, id }: { deck: Deck; id: string }) {
  const [saved, setSaved] = useState<Review[] | null>(null);
  const [draft, edit] = useState<Draft[]>([]);
  const [profiles, setProfiles] = useState<Profile[]>([]);
  const [said, say] = useState<{ text: string; bad: boolean } | null>(null);
  useEffect(() => {
    let left = false;
    deck.readReviews(id).then(
      (r) => { if (!left) { setSaved(r); edit(r.map(draftOf)); } },
      (why) => { if (!left) say({ text: messageOf(why), bad: true }); },
    );
    deck.readProfiles().then((r) => { if (!left) setProfiles(r.profiles); }, () => {});
    return () => { left = true; };
  }, [deck, id]);

  const change = (to: Draft[]) => { say(null); edit(to); };
  const set = (key: number, to: Partial<Review>) => change(draft.map((r) => (r.key === key ? { ...r, ...to } : r)));
  const move = (i: number, by: number) => {
    const to = [...draft];
    [to[i], to[i + by]] = [to[i + by], to[i]];
    change(to);
  };
  const changed = !!saved && JSON.stringify(plain(draft)) !== JSON.stringify(plain(saved.map(draftOf)));
  const save = () => deck.saveReviews(id, plain(draft)).then((r) => {
    setSaved(r);
    edit(r.map(draftOf));
    say({ text: r.length > 0 ? "Saved. They run when you prepare a pull request." : "Saved. A pull request is offered once the checks pass.", bad: false });
  }, (why) => say({ text: messageOf(why), bad: true }));
  const offered = READY.filter((r) => !draft.some((d) => d.name.trim() === r.name));

  return (
    <section className="reviews-part" aria-labelledby="reviews">
      <h3 id="reviews" className="part-of">Reviews</h3>
      <p className="lead">
        Before a pull request, each reads the task's changes for one thing, in this order. The task's agent fixes what is
        serious, once, and the rest is left for you on its lines. Each uses your limits, so a few with a clear aim do best.
      </p>
      {saved && (
        <form onSubmit={(e) => { e.preventDefault(); void save(); }}>
          {draft.length > 0 && (
            <ol className="sheet">
              {draft.map((r, i) => {
                const name = r.name.trim() || `review ${i + 1}`;
                return (
                  <li key={r.key}>
                    <div className="first">
                      <input aria-label="Name" placeholder="Name" value={r.name} maxLength={60} required onChange={(e) => set(r.key, { name: e.target.value })} />
                      {(profiles.length > 0 || r.profile) && (
                        <select aria-label={`Agent profile of ${name}`} value={r.profile ?? ""} onChange={(e) => set(r.key, { profile: e.target.value || undefined })}>
                          <option value="">The project's agent</option>
                          {profiles.map((p) => <option key={p.id} value={p.id}>{p.model ? `${p.name} · ${p.model}` : p.name}</option>)}
                          {r.profile && !profiles.some((p) => p.id === r.profile) && <option value={r.profile}>A profile that is gone</option>}
                        </select>
                      )}
                      <Button className="square" aria-label={`Move ${name} up`} title="Earlier" disabled={i === 0} onClick={() => move(i, -1)}><Icon name="up" /></Button>
                      <Button className="square" aria-label={`Move ${name} down`} title="Later" disabled={i === draft.length - 1} onClick={() => move(i, 1)}><Icon name="down" /></Button>
                      <Button className="square" aria-label={`Remove ${name}`} title="Remove" onClick={() => change(draft.filter((d) => d !== r))}><Icon name="close" /></Button>
                    </div>
                    <textarea aria-label={`What ${name} looks for`} placeholder="The one thing it looks for" rows={2} value={r.aim} required
                      onChange={(e) => set(r.key, { aim: e.target.value })} />
                  </li>
                );
              })}
            </ol>
          )}
          {draft.length < MOST && (
            <div className="add-review" role="group" aria-label="Add a review">
              <span className="dim">Add</span>
              {offered.map((r) => <Button key={r.name} look="edged" onClick={() => change([...draft, draftOf(r)])}>{r.name}</Button>)}
              <Button look="edged" onClick={() => change([...draft, draftOf({ name: "", aim: "" })])}>One of your own</Button>
            </div>
          )}
          {(changed || said) && (
            <div className="actions">
              <Button look="filled" type="submit" disabled={!changed}>Save the reviews</Button>
              {said && <span className={said.bad ? "bad" : "dim"} role={said.bad ? "alert" : "status"}>{said.text}</span>}
            </div>
          )}
        </form>
      )}
      {!saved && said && <p className="bad" role="alert">{said.text}</p>}
    </section>
  );
}
