/** A project's page. What it is called and whom it goes out as. Its recipe: what a task's copy needs that git does not carry, and
 *  the commands that say whether the work is right; nothing in it runs until it is
 *  saved. And its rules: what a task's agents do without asking, and which runtimes
 *  may see the code (ADR-0027). And its tracker, and the agent profile its agents start with. */
import { useEffect, useState } from "react";
import type { Deck } from "./deck";
import { ActionsPart } from "./ActionsPart";
import { messageOf } from "./host";
import type { ReadRules, Recipe, Rules, Workspace } from "./model";
import { Button, Choice } from "./parts";
import { AgentPart } from "./Profiles";
import { ProjectPart } from "./ProjectPart";
import { SecretsPart } from "./SecretsPart";
import { TrackerPart } from "./Tracker";

const PARTS: readonly (readonly [keyof Recipe, string, string, string])[] = [
  ["files", "Files", "Copied from the project into each new copy, because git does not carry them.", ".env"],
  ["setup", "Setup", "Run in a new copy, in order. The first that fails stops the rest, and the agent is told why.", "npm ci"],
  ["checks", "Checks", "Say whether the work is right. The agent runs them before it says it is done.", "npm test"],
];

const lines = (text: string) => text.split("\n").map((l) => l.trim()).filter(Boolean);
const text = (recipe: Recipe) => Object.fromEntries(PARTS.map(([key]) => [key, recipe[key].join("\n")])) as Record<keyof Recipe, string>;

export function RecipePage({ deck, workspace }: { deck: Deck; workspace: Workspace }) {
  const [read, setRead] = useState<{ draft: Record<keyof Recipe, string>; saved: boolean } | null>(null);
  const [profiles, anew] = useState(0);
  const [draft, edit] = useState<Record<keyof Recipe, string> | null>(null);
  const [said, say] = useState<{ text: string; bad: boolean } | null>(null);
  const id = workspace.id;

  useEffect(() => {
    let left = false;
    deck.readRecipe(id).then(
      ({ recipe, saved }) => { if (!left) { setRead({ draft: text(recipe), saved }); edit(text(recipe)); } },
      (why) => { if (!left) say({ text: messageOf(why), bad: true }); },
    );
    return () => { left = true; };
  }, [deck, id]);

  const changed = !!read && !!draft && PARTS.some(([key]) => draft[key] !== read.draft[key]);
  const save = () => {
    if (!draft) return;
    const recipe = { files: lines(draft.files), setup: lines(draft.setup), checks: lines(draft.checks) };
    deck.saveRecipe(id, recipe).then(() => {
      setRead({ draft: text(recipe), saved: true });
      edit(text(recipe));
      say({ text: "Saved. New copies are made with it.", bad: false });
    }, (why) => say({ text: messageOf(why), bad: true }));
  };
  const forget = () => deck.saveRecipe(id, null).then(() => deck.readRecipe(id)).then(({ recipe }) => {
    setRead({ draft: text(recipe), saved: false });
    edit(text(recipe));
    say({ text: "Forgotten. Nothing runs in new copies.", bad: false });
  }, (why) => say({ text: messageOf(why), bad: true }));

  return (
    <div className="page scroll recipe">
      <h2 className="title">{workspace.name}</h2>
      <ProjectPart deck={deck} workspace={workspace} />
      <ActionsPart deck={deck} workspace={workspace} />
      <SecretsPart deck={deck} workspace={workspace} />
      <h3 className="part-of">Recipe</h3>
      <p className="lead">
        {read && !read.saved
          ? "A draft read from the project. Nothing in it runs until you save it."
          : "How a task's copy of this project is made ready, and how its work is checked."}
      </p>
      {draft && (
        <form onSubmit={(e) => { e.preventDefault(); save(); }}>
          {PARTS.map(([key, name, about, example]) => (
            <label key={key} className="part">
              <span className="name">{name}</span>
              <span className="dim">{about} One to a line.</span>
              <textarea className="mono" rows={Math.max(2, draft[key].split("\n").length + 1)} spellCheck={false} placeholder={example}
                value={draft[key]} onChange={(e) => { say(null); edit({ ...draft, [key]: e.target.value }); }} />
            </label>
          ))}
          <p className="dim">
            Commands run in the copy with <code className="mono">sh</code>, and each copy has a port of its own
            in <code className="mono">$COWORK_PORT</code>.
          </p>
          <div className="actions">
            <Button look="filled" type="submit" disabled={read?.saved && !changed}>{read?.saved ? "Save" : "Save and use it"}</Button>
            {read?.saved && <Button look="edged" onClick={() => void forget()}>Forget it</Button>}
            {said && <span className={said.bad ? "bad" : "dim"} role={said.bad ? "alert" : "status"}>{said.text}</span>}
          </div>
        </form>
      )}
      {!draft && said && <p className="bad" role="alert">{said.text}</p>}
      <TrackerPart deck={deck} workspace={workspace} />
      <RulesPart deck={deck} id={id} profiles={profiles} />
      <AgentPart deck={deck} workspace={workspace} changed={() => anew((n) => n + 1)} />
      <RemovePart deck={deck} workspace={workspace} />
    </div>
  );
}

function RemovePart({ deck, workspace }: { deck: Deck; workspace: Workspace }) {
  const [sure, setSure] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  return (
    <section className="remove-part" aria-labelledby="remove">
      <h3 id="remove" className="part-of">Remove</h3>
      <p className="lead">Takes {workspace.name} off the list. Its folder and everything in it stay. Where sync is on, it leaves your other machines' lists too.</p>
      <div className="actions">
        {sure ? (
          <>
            <Button look="edged" className="danger" onClick={() => void deck.removeProject(workspace.id).catch((why) => { setSure(false); setProblem(messageOf(why)); })}>Remove {workspace.name}</Button>
            <Button look="edged" onClick={() => setSure(false)}>Keep it</Button>
          </>
        ) : <Button look="edged" onClick={() => { setProblem(null); setSure(true); }}>Remove from Cowork</Button>}
        {problem && <span className="bad" role="alert">{problem}</span>}
      </div>
    </section>
  );
}

const APPROVALS: readonly (readonly [Exclude<keyof Rules, "runtimes" | "endpoints" | "sessions" | "browser" | "trusted" | "mergingReleases">, string, string])[] = [
  ["push", "Push commits", "git push, from the task's copy"],
  ["pullRequest", "Open a pull request", "gh pr create, and changing one"],
  ["merge", "Merge a pull request", "gh pr merge"],
  ["database", "Migrations and databases", "a migration, psql, mysql and the like"],
  ["containers", "Start containers", "docker run, docker compose up"],
];
const TRUSTS = [["no", "Ask me"], ["yes", "On their own"]] as const;
const RELEASES = [["no", "No"], ["yes", "Yes"]] as const;
const STARTS = [["no", "Off"], ["ask", "Ask me"]] as const;
const BROWSES = [["no", "Off"], ["on", "On"]] as const;
const SAYS = [["ask", "Ask me"], ["allow", "Go ahead"]] as const;

/** `profiles` is another number once they changed, and with them where code may be sent. */
function RulesPart({ deck, id, profiles }: { deck: Deck; id: string; profiles: number }) {
  const [read, setRead] = useState<ReadRules | null>(null);
  const [draft, edit] = useState<Rules | null>(null);
  const [said, say] = useState<{ text: string; bad: boolean } | null>(null);

  useEffect(() => {
    let left = false;
    deck.readRules(id).then(
      (read) => { if (!left) { setRead(read); edit(read.rules); } },
      (why) => { if (!left) say({ text: messageOf(why), bad: true }); },
    );
    return () => { left = true; };
  }, [deck, id]);

  useEffect(() => {
    if (profiles) void deck.readRules(id).then(({ endpoints }) => setRead((was) => was && { ...was, endpoints }), () => {});
  }, [deck, id, profiles]);

  const changed = !!read && !!draft && JSON.stringify(draft) !== JSON.stringify(read.rules);
  const known = read?.endpoints ?? [];
  const servers: [string, string[]][] = [...known, ...(read?.rules.endpoints ?? []).filter((to) => !known.some(([k]) => k === to)).map((to): [string, string[]] => [to, []])];
  const change = (to: Partial<Rules>) => { say(null); edit({ ...draft!, ...to }); };
  const save = () => deck.saveRules(id, draft!).then((read) => {
    setRead(read);
    edit(read.rules);
    say({ text: "Saved. They hold from the agents' next step.", bad: false });
  }, (why) => say({ text: messageOf(why), bad: true }));

  return (
    <section className="rules" aria-labelledby="rules">
      <h3 id="rules" className="part-of">Rules</h3>
      <p className="lead">
        {read && !read.saved
          ? "None are written down, so the project is strict: an agent asks you before each of these, and only Claude Code works on it."
          : "What an agent in a task does without asking you, and who may see the code."}
      </p>
      {draft && read && (
        <form onSubmit={(e) => { e.preventDefault(); void save(); }}>
          <ul className="sheet">
            {draft.trusted !== undefined && (
              <li className="rule">
                <span className="what"><span className="name">How agents work here</span><span className="dim">{draft.trusted
                  ? "They push, open and merge pull requests and use containers and connected services. You are still asked before money is spent, data is deleted for good, anything is released, or somebody is written to"
                  : "You are asked before anything leaves the project's folder"}</span></span>
                <Choice label="How agents work here" hidden value={draft.trusted ? "yes" : "no"} options={TRUSTS} onChange={(to) => change({ trusted: to === "yes" })} />
              </li>
            )}
            {draft.trusted && (
              <li className="rule">
                <span className="what"><span className="name">Merging releases it</span><span className="dim">What is merged goes to real users by itself. Then you are asked before each merge</span></span>
                <Choice label="Merging releases it" hidden value={draft.mergingReleases ? "yes" : "no"} options={RELEASES} onChange={(to) => change({ mergingReleases: to === "yes" })} />
              </li>
            )}
            {!draft.trusted && APPROVALS.map(([key, name, about]) => (
              <li key={key} className="rule">
                <span className="what"><span className="name">{name}</span><span className="dim">{about}</span></span>
                <Choice label={name} hidden value={draft[key]} options={SAYS} onChange={(to) => change({ [key]: to })} />
              </li>
            ))}
            {draft.browser !== undefined && (
              <li className="rule">
                <span className="what"><span className="name">Use the project's browser</span><span className="dim">Pages of its machine's localhost freely. Any other site, and a tab you opened, once you say so</span></span>
                <Choice label="Use the project's browser" hidden value={draft.browser ? "on" : "no"} options={BROWSES} onChange={(to) => change({ browser: to === "on" })} />
              </li>
            )}
            {draft.sessions !== undefined && (
              <li className="rule">
                <span className="what"><span className="name">Start other sessions</span><span className="dim">In any project. You see who does what, and approve each plan</span></span>
                <Choice label="Start other sessions" hidden value={draft.sessions ? "ask" : "no"} options={STARTS} onChange={(to) => change({ sessions: to === "ask" })} />
              </li>
            )}
          </ul>
          <fieldset className="runtimes">
            <legend className="name">Who may work on it</legend>
            <span className="dim">A runtime that is not here sees none of the code: a session with it is refused before it starts.</span>
            {read.runtimes.map(([runtime, name]) => (
              <label key={runtime} className="check">
                <input type="checkbox" checked={draft.runtimes.includes(runtime)}
                  onChange={(e) => change({ runtimes: e.target.checked ? [...draft.runtimes, runtime] : draft.runtimes.filter((r) => r !== runtime) })} />
                {name}
              </label>
            ))}
          </fieldset>
          {draft.endpoints && servers.length > 0 && (
            <fieldset className="runtimes">
              <legend className="name">Where its code may go</legend>
              <span className="dim">Model servers that your agent profiles use instead of the runtime's own. A session with one that is not ticked is refused before it starts.</span>
              {servers.map(([to, by]) => (
                <label key={to} className="check">
                  <input type="checkbox" checked={draft.endpoints!.includes(to)}
                    onChange={(e) => change({ endpoints: e.target.checked ? [...draft.endpoints!, to].sort() : draft.endpoints!.filter((r) => r !== to) })} />
                  {to} <span className="dim">{by.length ? by.join(", ") : "no profile uses it now"}</span>
                </label>
              ))}
            </fieldset>
          )}
          <div className="actions">
            <Button look="filled" type="submit" disabled={read.saved && !changed}>{read.saved ? "Save" : "Save the rules"}</Button>
            {said && <span className={said.bad ? "bad" : "dim"} role={said.bad ? "alert" : "status"}>{said.text}</span>}
          </div>
        </form>
      )}
      {!draft && said && <p className="bad" role="alert">{said.text}</p>}
    </section>
  );
}
