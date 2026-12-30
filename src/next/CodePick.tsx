/** Issues that were picked, and which project here has the code of each. */
import { useCallback, useEffect, useState } from "react";
import type { JiraCard } from "./jira-board";
import { trackersOf, type Workspace } from "./model";
import { Icon } from "./parts";

/** An issue picked on the Work page or in a plan. */
export interface Picked { account: string; site: string; card: JiraCard }

/** What is to be given to a session. */
export interface Several {
  picks: Picked[];
  /** Whether they are what was chosen, or what there is to choose from. */
  chosen: boolean;
  /** What they are parts of, or the plan they are in. */
  of?: string;
}

type CodeOf = (account: string, project: string) => Promise<string | null>;

const groupOf = (p: Picked) => `${p.account} ${p.card.project}`;

/** Which project here has the code of each. It is known where one is bound to the
 *  issue's project, and else from the last time. Chosen for one, it goes for the
 *  others of that project which had none. */
export function useCode(picks: Picked[], workspaces: Workspace[], codeOf?: CodeOf) {
  const [own, setOwn] = useState<Record<string, string>>({});
  const [last, setLast] = useState<Record<string, string>>({});
  const groups = [...new Set(picks.map(groupOf))].join("\n");
  useEffect(() => {
    let gone = false;
    for (const p of new Map(picks.map((p) => [groupOf(p), p])).values()) {
      codeOf?.(p.account, p.card.project).then((id) => { if (!gone && id) setLast((was) => ({ [groupOf(p)]: id, ...was })); }, () => {});
    }
    return () => { gone = true; };
    // The groups by their names, since the picks are others every time.
  }, [codeOf, groups]);
  const here = (id?: string) => (workspaces.some((w) => w.id === id) ? id : undefined);
  const known = (p: Picked) => {
    const bound = workspaces.filter((w) => trackersOf(w).some((t) => t.type === "jira" && t.site === p.site && t.project === p.card.project));
    return (bound.length === 1 ? bound[0].id : here(last[groupOf(p)])) ?? "";
  };
  const of = (p: Picked) => here(own[p.card.url]) ?? known(p);
  const choose = useCallback((p: Picked, id: string, first: boolean) => {
    if (first) setLast((was) => ({ ...was, [groupOf(p)]: id }));
    else setOwn((was) => ({ ...was, [p.card.url]: id }));
  }, []);
  return { of, choose: (p: Picked, id: string) => choose(p, id, !known(p)) };
}

export function CodePick({ label, value, workspaces, groups, change }: { label: string; value: string; workspaces: Workspace[]; /** The same by the machine they are on. */ groups?: { name: string; of: Workspace[] }[]; change: (id: string) => void }) {
  const option = (w: Workspace) => <option key={w.id} value={w.id}>{w.name}</option>;
  return (
    <span className="pick">
      <select aria-label={label} value={value} onChange={(e) => change(e.target.value)}>
        {!value && <option value="">Choose one</option>}
        {groups ? groups.filter((g) => g.of.length).map((g) => <optgroup key={g.of[0].id} label={g.name}>{g.of.map(option)}</optgroup>) : workspaces.map(option)}
      </select>
      <Icon name="chevron" />
    </span>
  );
}
