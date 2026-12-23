/** Where a person looks for work: a project of Jira or a repository of GitHub. What
 *  they pinned and where they were last is kept in this window. */
import { trackerOf } from "./github";
import { EVERY_PROJECT } from "./jira-filter";
import type { JiraAccount } from "./model";

export interface Source { account: string; project: string; name: string }
export interface Kept { pinned: Source[]; recent: Source[] }

const KEPT = "cowork.work.sources";
const RECENT = 6;

export const same = (a: Source, b: { account: string; project: string }) => a.account === b.account && a.project === b.project;
export const everyOf = (account: JiraAccount): Source => ({ account: account.id, project: EVERY_PROJECT, name: trackerOf(account.id) === "GitHub" ? "Everything of yours" : "Every project" });

export function keptSources(): Kept {
  try {
    return { pinned: [], recent: [], ...(JSON.parse(localStorage.getItem(KEPT) ?? "{}") as Partial<Kept>) };
  } catch {
    return { pinned: [], recent: [] };
  }
}
function keep(to: Kept): Kept {
  localStorage.setItem(KEPT, JSON.stringify(to));
  return to;
}
export const wentTo = (k: Kept, s: Source): Kept => keep({ ...k, recent: [s, ...k.recent.filter((r) => !same(r, s))].slice(0, RECENT) });
export const pin = (k: Kept, s: Source): Kept => keep({ ...k, pinned: k.pinned.some((p) => same(p, s)) ? k.pinned.filter((p) => !same(p, s)) : [...k.pinned, s] });
