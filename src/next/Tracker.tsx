/** Which tracker a project's work comes from: cards in a folder, a repository's issues
 *  on GitHub, or a project in Jira (ADR-0025). One or none. Where an older version put several on
 *  record, none is used until the person says which. */
import { useState } from "react";
import type { Deck } from "./deck";
import { messageOf } from "./host";
import { JiraFields, jiraDraftOf, jiraOf, NO_JIRA, useJira, type JiraDraft } from "./Jira";
import { trackersOf, type JiraAccount, type Tracker, type Workspace } from "./model";
import { Button, Choice } from "./parts";

type Kind = "none" | "cards" | "github" | "jira" | "kept";

interface Draft {
  kind: Kind;
  /** Whether it is the project's own folder or repository. */
  own: boolean;
  path: string;
  repo: string;
  jira: JiraDraft;
}

const KINDS = [["none", "None"], ["cards", "Cards"], ["github", "GitHub issues"], ["jira", "Jira"]] as const;
const ABOUT: Record<Kind, string> = {
  none: "Tasks start from what you write.",
  cards: "Each piece of work is a markdown file.",
  github: "Read and written with gh, as the account this project uses.",
  jira: "One project of a Jira Cloud site.",
  kept: "This version cannot read it, so it is kept as it is. Choosing another replaces it.",
};

function draftOf(t: Tracker | undefined): Draft {
  const empty = { own: true, path: "", repo: "", jira: NO_JIRA };
  if (!t) return { ...empty, kind: "none" };
  if (t.type === "github") return { ...empty, kind: "github" };
  if (t.type === "github-repo" && typeof t.repo === "string") return { ...empty, kind: "github", own: false, repo: t.repo };
  if (t.type === "fs" && t.root?.kind === "project") return { ...empty, kind: "cards" };
  if (t.type === "fs" && t.root?.kind === "path") return { ...empty, kind: "cards", own: false, path: t.root.path };
  const jira = t.type === "jira" && jiraDraftOf(t);
  if (jira) return { ...empty, kind: "jira", jira };
  return { ...empty, kind: "kept" };
}

function trackerOf(d: Draft): Tracker | null {
  if (d.kind === "cards") return { type: "fs", root: d.own ? { kind: "project" } : { kind: "path", path: d.path.trim() } };
  if (d.kind === "github") return d.own ? { type: "github" } : { type: "github-repo", repo: d.repo.trim() };
  if (d.kind === "jira") return jiraOf(d.jira);
  return null;
}

/** A tracker in a few words. */
function nameOf(t: Tracker): string {
  const d = draftOf(t);
  if (d.kind === "github") return d.own ? "GitHub issues of this project's repository" : `GitHub issues of ${d.repo}`;
  if (d.kind === "cards") return d.own ? "Cards in the project" : `Cards in ${d.path}`;
  if (d.kind === "jira") return `Jira project ${d.jira.project} on ${d.jira.site}`;
  return `“${t.type}”, which this version cannot read`;
}

export function TrackerPart({ deck, workspace }: { deck: Deck; workspace: Workspace }) {
  const [said, say] = useState<{ text: string; bad: boolean } | null>(null);
  const [busy, setBusy] = useState(false);
  const all = trackersOf(workspace);

  const save = async (to: Tracker | null) => {
    setBusy(true);
    say(null);
    try {
      await deck.saveTracker(workspace.id, to);
      if (!to || draftOf(to).kind === "kept") return say({ text: "Saved.", bad: false });
      say({ text: "Saved. Reading it.", bad: false });
      // It is saved either way. Read once, so that a wrong name shows now and not later.
      await deck.listIssues(workspace.id).then(
        async (open) => {
          const lacks = to.type === "jira" ? (await deck.checkJira(to)).lacks : [];
          const read = open.length ? "Saved. It can be read, and new tasks can start from what is open in it." : "Saved. It can be read, and nothing is open in it.";
          say({ text: lacks.length ? `${read} This account may not ${lacks.join(" or ")} there.` : read, bad: lacks.length > 0 });
        },
        (why) => say({ text: `Saved, but it cannot be read: ${messageOf(why)}`, bad: true }),
      );
    } catch (why) {
      say({ text: messageOf(why), bad: true });
    } finally {
      setBusy(false);
    }
  };

  return (
    <section className="tracker-part" aria-labelledby="tracker">
      <h3 id="tracker" className="part-of">Tracker</h3>
      {all.length > 1 ? (
        <>
          <p className="lead">{workspace.name} has {all.length} trackers on record, and works with one. None is used until you choose. The others are only taken off the record: nothing in them changes.</p>
          <ul className="sheet several">
            {all.map((t, n) => (
              <li key={n} className="rule">
                <span className="name">{nameOf(t)}</span>
                <Button look="edged" disabled={busy} aria-label={`Keep ${nameOf(t)}`} onClick={() => void save(t)}>Keep this one</Button>
              </li>
            ))}
          </ul>
        </>
      ) : (
        <>
          <p className="lead">Where this project's work is written down. New tasks can start from it, and a plan's tasks are filed in it.</p>
          <One key={JSON.stringify(all)} deck={deck} now={all[0]} busy={busy} changed={() => say(null)} save={save} />
        </>
      )}
      {said && <p className={said.bad ? "bad" : "dim"} role={said.bad ? "alert" : "status"}>{said.text}</p>}
    </section>
  );
}

function One({ deck, now, busy, changed, save }: {
  deck: Deck;
  now: Tracker | undefined;
  busy: boolean;
  changed: () => void;
  save: (to: Tracker | null) => Promise<void>;
}) {
  const [draft, edit] = useState(() => draftOf(now));
  const change = (to: Partial<Draft>) => { changed(); edit({ ...draft, ...to }); };
  const { kind, own } = draft;
  const use = (a: JiraAccount | null) => change({ jira: { ...NO_JIRA, account: a?.id ?? "", site: a?.site ?? "" } });
  const jira = useJira(deck, kind === "jira", draft.jira.account, use);
  const connecting = kind === "jira" && !!jira.connecting;
  const missing = kind === "jira" ? !draft.jira.account || !draft.jira.project : !own && ((kind === "cards" && !draft.path.trim()) || (kind === "github" && !draft.repo.trim()));
  const same = JSON.stringify(trackerOf(draft)) === JSON.stringify(trackerOf(draftOf(now))) && kind === draftOf(now).kind;

  return (
    <form onSubmit={(e) => { e.preventDefault(); if (connecting) void jira.connect(); else if (!missing) void save(trackerOf(draft)); }}>
      <div className="part">
        {kind === "kept" && now && <span className="name">{nameOf(now)}</span>}
        <Choice<Kind> label="Tracker" hidden value={kind} options={KINDS} onChange={(to) => change({ kind: to, own: true })} />
        <span className="dim">{ABOUT[kind]}</span>
      </div>
      {kind === "cards" && (
        <div className="part">
          <Choice label="Where the cards are" hidden value={own ? "own" : "other"} options={[["own", "In the project"], ["other", "Another folder"]]}
            onChange={(to) => change({ own: to === "own" })} />
          {own ? <span className="dim">In <code className="mono">.cowork/tasks</code>.</span> : (
            <>
              <input className="field mono" aria-label="Folder for the cards" placeholder="/home/you/notes" spellCheck={false} autoComplete="off"
                value={draft.path} onChange={(e) => change({ path: e.target.value })} />
              <span className="dim">The project gets a folder of its own in there, under <code className="mono">cowork-deck-tasks</code>.</span>
            </>
          )}
        </div>
      )}
      {kind === "github" && (
        <div className="part">
          <Choice label="Whose issues" hidden value={own ? "own" : "other"} options={[["own", "This project's repository"], ["other", "Another repository"]]}
            onChange={(to) => change({ own: to === "own" })} />
          {!own && (
            <>
              <input className="field mono" aria-label="Repository" placeholder="owner/name" spellCheck={false} autoComplete="off"
                value={draft.repo} onChange={(e) => change({ repo: e.target.value })} />
              <span className="dim">Only its issues. Branches and pull requests stay in the project's own repository.</span>
            </>
          )}
        </div>
      )}
      {kind === "jira" && <JiraFields deck={deck} jira={jira} draft={draft.jira} use={use} change={(to) => change({ jira: { ...draft.jira, ...to } })} />}
      {!connecting && (
        <div className="actions">
          <Button look="filled" type="submit" disabled={busy || same || missing}>Save</Button>
          {!same && now && kind !== "kept" && <span className="dim">Nothing is moved. What is linked already stays linked.</span>}
        </div>
      )}
    </form>
  );
}
