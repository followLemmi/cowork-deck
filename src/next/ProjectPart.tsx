/** What a project is called, its colour, and the account it goes to GitHub as. */
import { useEffect, useState, useSyncExternalStore } from "react";
import type { Deck } from "./deck";
import { NO_REACH, type Reach } from "./github";
import { messageOf } from "./host";
import type { Workspace } from "./model";
import { Button } from "./parts";

/** `COLORS` in the core's `projects.rs`, by their names. */
const COLORS: readonly (readonly [string, string])[] = [
  ["#6ea0ff", "Blue"], ["#62c490", "Green"], ["#f0b04a", "Amber"], ["#c58af9", "Violet"], ["#f47c70", "Red"],
  ["#7fb7be", "Teal"], ["#d7a98c", "Sand"], ["#9aa4b2", "Grey"], ["#e58fb1", "Pink"], ["#b5c26a", "Olive"],
];

interface Draft { name: string; color: string; account: string; gitName: string; gitEmail: string }
const keyOf = (host: string, login: string) => `${host}/${login}`;
const draftOf = (w: Workspace): Draft => ({
  name: w.name, color: w.color.toLowerCase(), account: w.github ? keyOf(w.github.host, w.github.login) : "",
  gitName: w.github?.gitName ?? "", gitEmail: w.github?.gitEmail ?? "",
});

export function ProjectPart({ deck, workspace: w }: { deck: Deck; workspace: Workspace }) {
  const [draft, edit] = useState(() => draftOf(w));
  const [reach, setReach] = useState<Reach | null>(null);
  const [said, say] = useState<{ text: string; bad: boolean } | null>(null);
  useEffect(() => {
    let left = false;
    deck.reachGithub().then((r) => { if (!left) setReach(r); }, () => { if (!left) setReach(NO_REACH); });
    return () => { left = true; };
  }, [deck]);

  const accounts = (reach?.accounts ?? []).map((a) => ({ key: keyOf(a.site, a.email), host: a.site, login: a.email }));
  const gone = w.github && !accounts.some((a) => a.key === keyOf(w.github!.host, w.github!.login))
    ? { key: keyOf(w.github.host, w.github.login), host: w.github.host, login: w.github.login } : null;
  const all = gone ? [...accounts, gone] : accounts;
  const colors = COLORS.some(([c]) => c === w.color.toLowerCase()) ? COLORS : [...COLORS, [w.color.toLowerCase(), "Its own"] as const];
  const changed = JSON.stringify(draft) !== JSON.stringify(draftOf(w));
  const change = (to: Partial<Draft>) => { say(null); edit({ ...draft, ...to }); };
  const save = () => {
    const by = all.find((a) => a.key === draft.account);
    const github = by ? { host: by.host, login: by.login, gitName: draft.gitName.trim() || null, gitEmail: draft.gitEmail.trim() || null } : null;
    deck.describeProject(w.id, draft.name.trim(), draft.color, github).then(
      (now) => { edit(draftOf(now)); say({ text: by || w.github ? "Saved. Agents started from now on go by it." : "Saved.", bad: false }); },
      (why) => say({ text: messageOf(why), bad: true }),
    );
  };
  const order = useSyncExternalStore(deck.watch, deck.read).known?.workspaces ?? [];
  const at = order.findIndex((o) => o.id === w.id);
  const put = (before: string | null) => void deck.placeProject(w.id, before).catch((why) => say({ text: messageOf(why), bad: true }));
  return (
    <section className="project-part" aria-label="Project">
      <form className="profile-form" onSubmit={(e) => { e.preventDefault(); save(); }}>
        <label className="entry"><span className="name">Name</span>
          <input value={draft.name} required maxLength={80} spellCheck={false} onChange={(e) => change({ name: e.target.value })} />
        </label>
        <div className="entry"><span className="name" id="project-color">Colour</span>
          <span className="colors" role="radiogroup" aria-labelledby="project-color">
            {colors.map(([color, name]) => (
              <label key={color} title={name} style={{ background: color }}>
                <input type="radio" name="project-color" aria-label={name} checked={draft.color === color} onChange={() => change({ color })} />
              </label>
            ))}
          </span>
        </div>
        {reach && (reach.found || gone) && (
          <div className="entry"><label className="name" htmlFor="project-account">GitHub</label>
            <select id="project-account" value={draft.account} onChange={(e) => change({ account: e.target.value })}>
              <option value="">Whichever account gh uses</option>
              {all.map((a) => <option key={a.key} value={a.key}>{a.login}{a.host === "github.com" ? "" : ` at ${a.host}`}{a === gone ? ", not signed in here" : ""}</option>)}
            </select>
            <span className="dim wide">
              {gone && draft.account === gone.key ? <>Its agents cannot push until <code className="mono">gh auth login</code> signs it in on this machine.</>
                : draft.account ? "Its agents push and open pull requests as this account, whichever one gh uses elsewhere."
                : "Choose one here if this project belongs to another account than your usual."}
            </span>
          </div>
        )}
        {draft.account && <>
          <label className="entry"><span className="name">Commits by</span>
            <input value={draft.gitName} placeholder="As git is set up" spellCheck={false} onChange={(e) => change({ gitName: e.target.value })} />
          </label>
          <label className="entry"><span className="name">E-mail</span>
            <input type="email" value={draft.gitEmail} placeholder="As git is set up" spellCheck={false} onChange={(e) => change({ gitEmail: e.target.value })} />
          </label>
        </>}
        {order.length > 1 && at >= 0 && (
          <div className="entry"><span className="name">Place</span>
            <span className="acts">
              <Button look="edged" disabled={at === 0} aria-label={`Move ${w.name} up`} onClick={() => put(order[at - 1].id)}>Up</Button>
              <Button look="edged" disabled={at === order.length - 1} aria-label={`Move ${w.name} down`} onClick={() => put(order[at + 2]?.id ?? null)}>Down</Button>
              <span className="dim">{at + 1} of {order.length}</span>
            </span>
          </div>
        )}
        <div className="actions">
          <Button look="filled" type="submit" disabled={!changed || !draft.name.trim()}>Save</Button>
          {said && <span className={said.bad ? "bad" : "dim"} role={said.bad ? "alert" : "status"}>{said.text}</span>}
        </div>
      </form>
    </section>
  );
}
