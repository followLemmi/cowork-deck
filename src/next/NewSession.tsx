/** Where a session begins (ADR-0035): a project, and what is wanted. What is a task and who
 *  does it is the session's to say. */
import { useEffect, useState } from "react";
import { Composer } from "./Composer";
import type { Deck } from "./deck";
import { ModelPick } from "./models";
import type { ReadRules, Workspace } from "./model";
import { Choice, Icon } from "./parts";

/** Where else one can begin: the projects of the other machines. */
export interface Machines { here: string; others: { name: string; workspaces: Workspace[]; go: (workspace: string) => void; add: () => void }[] }

const LAST = "cowork.workspace";
const TRUSTS = [["ask", "Ask me"], ["own", "On their own"]] as const;

/** Whether the project's agents are trusted, asked before the first of them begins. */
function useTrust(deck: Deck, workspace: string) {
  const [read, set] = useState<{ of: string; rules: ReadRules } | null>(null);
  const [own, choose] = useState(false);
  useEffect(() => {
    choose(false);
    if (!workspace) return;
    let left = false;
    deck.readRules(workspace).then((rules) => { if (!left) set({ of: workspace, rules }); }, () => {});
    return () => { left = true; };
  }, [deck, workspace]);
  const rules = read?.of === workspace ? read.rules : null;
  const asked = !!rules && !rules.saved && rules.rules.trusted !== undefined;
  return { asked, own, choose, keep: async () => { if (asked) await deck.saveRules(workspace, { ...rules.rules, trusted: own }); } };
}

/** What leads the session: as Settings has it, unless another is chosen for this one. */
function useLeader(deck: Deck, workspace: string) {
  const [set, read] = useState<{ of: string; model: string | null } | null>(null);
  const [chosen, choose] = useState<string | null>(null);
  useEffect(() => {
    let left = false;
    // An older background service does not say, and has no choosing either.
    deck.readLeader(workspace || null).then((model) => { if (!left) read({ of: workspace, model }); }, () => {});
    return () => { left = true; };
  }, [deck, workspace]);
  const model = set?.of === workspace ? set.model : null;
  return { model: model === null ? null : (chosen ?? model), choose, own: model === null ? undefined : (chosen ?? undefined) };
}

export function NewSession({ deck, workspaces, workspace, started, machines, add }: {
  deck: Deck;
  workspaces: Workspace[];
  /** The one it was asked for in, if any. */
  workspace: string | null;
  started: (session: string) => void;
  machines?: Machines;
  /** Make a project first. */
  add: () => void;
}) {
  // One that came from another machine has no folder here until it is given one.
  const here = workspaces.filter((w) => w.path);
  const [chosen, choose] = useState(() => workspace ?? localStorage.getItem(LAST) ?? here[0]?.id ?? "");
  const id = here.some((w) => w.id === chosen) ? chosen : "";
  const at = here.find((w) => w.id === id);
  const trust = useTrust(deck, id);
  const leader = useLeader(deck, id);
  return (
    <div className="blank new">
      <h2>What do you want done?</h2>
      <p>One thing or several, related or not. You can add more at any time. It splits the work, gives it to agents of its own, and keeps what it has to ask in one list.</p>
      <Composer id="new" commands={{ workspace: id || null }} placeholder="Write it as it comes to mind" send={async (text, files) => { await trust.keep(); started(await deck.beginSession(id || null, text, files, leader.own)); }}>
        <div className="about">
          <label>
            in
            <span className="pick">
              <select value={id} aria-label="Project" onChange={(e) => {
                // It begins where the project is. What was written goes along.
                const [, there, of] = /^(\d+) (.+)$/.exec(e.target.value) ?? [];
                if (there) return machines!.others[Number(there)].go(of);
                if (e.target.value === "+") return add();
                choose(e.target.value);
                localStorage.setItem(LAST, e.target.value);
              }}>
                {machines ? <optgroup label={machines.here}>{here.map((w) => <option key={w.id} value={w.id}>{w.name}</option>)}</optgroup>
                  : here.map((w) => <option key={w.id} value={w.id}>{w.name}</option>)}
                <option value="">no project</option>
                <option value="+">Add a project…</option>
                {machines?.others.map((m, n) => (
                  <optgroup key={n} label={m.name}>{m.workspaces.filter((w) => w.path).map((w) => <option key={w.id} value={`${n} ${w.id}`}>{w.name}</option>)}</optgroup>
                ))}
              </select>
              <Icon name="chevron" />
            </span>
          </label>
          {leader.model !== null && <label>led by <ModelPick label="Model" value={leader.model} onChange={leader.choose} /></label>}
        </div>
      </Composer>
      {trust.asked && (
        <section className="trust sheet" aria-label={`How agents work in ${at!.name}`}>
          <div>
            <b>How should agents work in {at!.name}?</b>
            <p className="dim">{trust.own
              ? "They push, open and merge pull requests by themselves. You are still asked before money is spent, data is deleted for good, anything is released, or somebody is written to."
              : "You are asked before anything leaves the project's folder. This is asked once, and can be changed in the project's settings."}</p>
          </div>
          <Choice label={`How agents work in ${at!.name}`} hidden value={trust.own ? "own" : "ask"} options={TRUSTS} onChange={(to) => trust.choose(to === "own")} />
        </section>
      )}
    </div>
  );
}
