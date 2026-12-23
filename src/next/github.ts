/** GitHub beside Jira: what is said otherwise there. The core answers for it in the
 *  shapes Jira has, so all that is drawn is drawn the same (ADR-0030). */
import { acts, EVERY_PROJECT, JQL, ME, namedIn, type Choice, type Cond, type Query, type Sieve, type Tongue } from "./jira-filter";
import type { JiraAccount } from "./model";

/** The repository a project here is a copy of. */
export interface Code { account: string; project: string; workspace: string }
export interface Reach { found: boolean; accounts: JiraAccount[]; code: Code[] }
export const NO_REACH: Reach = { found: false, accounts: [], code: [] };

export const isHub = (account: string) => account.startsWith("github:");
export const trackerOf = (account: string) => (isHub(account) ? "GitHub" : "Jira");
export const isMilestone = (key: string) => key.includes("/milestone/");

/** A key as it is read: the repository is said elsewhere, and a milestone goes by its name. */
export const shortKey = (key: string) => (isMilestone(key) ? "" : key.includes("#") ? key.slice(key.indexOf("#")) : key);

/** What an issue is called where nothing else says what it is of. */
export const longKey = (key: string) => (isMilestone(key) ? "Milestone" : key);

/** Which issue an address or a text names: `owner/name#12`, or a page on GitHub. */
export function hubNamed(text: string): { key: string; site: string } | null {
  const bare = text.trim();
  const said = /^([\w.-]+\/[\w.-]+)#(\d+)$/.exec(bare);
  if (said) return { key: `${said[1]}#${said[2]}`, site: "github.com" };
  const at = /^https:\/\/github\.com\/([\w.-]+\/[\w.-]+)\/(issues|milestone)\/(\d+)(?:[/?#]\S*)?$/i.exec(bare);
  return at && { key: at[2].toLowerCase() === "issues" ? `${at[1]}#${at[3]}` : `${at[1]}/milestone/${at[3]}`, site: "github.com" };
}

/** The issue a text names, on whichever tracker. */
export const issueIn = (text: string): { key: string; site?: string } | null => namedIn(text) ?? hubNamed(text);

/** What a repository's issues are held back by. Which there are to choose from is asked of it. */
export const hubSieves = (repo: string): Sieve[] => repo === EVERY_PROJECT ? [] : ([
  ["Assignee", "assignee", true], ["Label", "label", false], ["Milestone", "milestone", false], ["Type", "type", false],
] as const).map(([name, jql, people]) => ({ name, jql, ask: `${{ label: "labels", type: "issuetype" }[jql as string] ?? jql} ${repo}`, kind: "pick", people }));

const HUB_ORDERS = [["updated DESC", "Changed last"], ["created DESC", "Newest"], ["created ASC", "Oldest"], ["comments DESC", "Most discussed"]];

const quoted = ({ value }: Choice) => (value === ME.value ? "@me" : `"${value.replace(/"/g, "")}"`);

function said({ by: { jql: f }, op, values }: Cond): string {
  switch (op) {
    case "empty": return `no:${f}`;
    case "filled": return `has:${f}`;
    case "not": return values.map((v) => `-${f}:${quoted(v)}`).join(" ");
    default: return values.length === 1 ? `${f}:${quoted(values[0])}` : `(${values.map((v) => `${f}:${quoted(v)}`).join(" OR ")})`;
  }
}

/** The same query as {@link toJql} makes, for GitHub's search. */
export function toHub(repo: string, q: Query): string {
  if (q.jql !== undefined) return q.jql;
  const [by, way] = q.sort.split(" ");
  // All of GitHub is not what anybody means.
  return [repo === EVERY_PROJECT ? "involves:@me" : `repo:${repo}`, ...(q.done ? [] : ["is:open"]), ...q.conds.filter(acts).map(said), `sort:${by}-${way.toLowerCase()}`].join(" ");
}

export const tongueOf = (account: string, project: string): Tongue =>
  isHub(account) ? { name: "Search", common: hubSieves(project), say: toHub, orders: HUB_ORDERS, more: false } : JQL;
