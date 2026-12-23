/** What issues are looked for by, and how that is said to Jira. */

/** `ask` is what to call it when asking for its values. */
export interface Sieve { name: string; jql: string; ask: string; kind: "pick" | "date" | "number" | "text" | "word"; people: boolean }
export interface Choice { value: string; name: string }
export interface Saved { id: string; name: string; jql: string }

export type Op = "in" | "not" | "empty" | "filled" | "has" | "after" | "before" | "least" | "most" | "is";
/** One thing an issue has to pass. Without values it lets everything through. */
export interface Cond { by: Sieve; op: Op; values: Choice[] }
/** `jql` is what somebody wrote, and stands in the place of the rest. */
export interface Query { done: boolean; conds: Cond[]; sort: string; jql?: string }

export const EVERY_PROJECT = "*";
export const ME: Choice = { value: "currentUser()", name: "Me" };

const pick = (name: string, jql: string, people = false): Sieve => ({ name, jql, ask: jql, kind: "pick", people });
/** Always at hand. The rest of what the site has is found by name. */
export const COMMON: Sieve[] = [pick("State", "status"), pick("Assignee", "assignee", true), pick("Type", "issuetype"), pick("Priority", "priority"), pick("Label", "labels")];
export const NOTHING: Query = { done: false, conds: [], sort: "updated DESC" };

export const OPS: Record<Sieve["kind"], [Op, string][]> = {
  pick: [["in", "is"], ["not", "is not"], ["empty", "is empty"], ["filled", "is not empty"]],
  date: [["after", "from"], ["before", "until"], ["empty", "is empty"], ["filled", "is not empty"]],
  number: [["is", "is"], ["least", "at least"], ["most", "at most"], ["empty", "is empty"], ["filled", "is not empty"]],
  text: [["has", "has the words"], ["empty", "is empty"], ["filled", "is not empty"]],
  word: [["is", "is"], ["not", "is not"], ["empty", "is empty"], ["filled", "is not empty"]],
};
export const first = (by: Sieve): Cond => ({ by, op: OPS[by.kind][0][0], values: [] });

/** Whether it holds anything back. */
export const acts = (c: Cond) => c.op === "empty" || c.op === "filled" || c.values.length > 0;

/** As JQL has it, so that nothing in it is read as anything else. */
const quoted = (v: string) => (v === ME.value ? v : `"${v.replace(/\\/g, "\\\\").replace(/"/g, '\\"')}"`);

function said({ by: { jql: f, kind }, op, values }: Cond): string {
  const [v] = values.map((c) => (kind === "number" ? String(Number(c.value)) : quoted(c.value)));
  switch (op) {
    case "empty": return `${f} IS EMPTY`;
    case "filled": return `${f} IS NOT EMPTY`;
    case "in": return `${f} IN (${values.map((c) => quoted(c.value)).join(", ")})`;
    // What is empty is not that either, and Jira would leave it out.
    case "not": return `(${f} NOT IN (${values.map((c) => quoted(c.value)).join(", ")}) OR ${f} IS EMPTY)`;
    case "has": return `${f} ~ ${v}`;
    case "is": return `${f} = ${v}`;
    case "after": case "least": return `${f} >= ${v}`;
    // The day itself is meant too, and a date alone is its first moment.
    case "before": return `${f} < ${quoted(dayAfter(values[0].value))}`;
    case "most": return `${f} <= ${v}`;
  }
}

function dayAfter(day: string): string {
  const at = new Date(`${day}T00:00:00Z`);
  at.setUTCDate(at.getUTCDate() + 1);
  return at.toISOString().slice(0, 10);
}

export function toJql(project: string, q: Query): string {
  if (q.jql !== undefined) return q.jql;
  const only = q.conds.filter(acts).map(said);
  if (project !== EVERY_PROJECT) only.unshift(`project = ${quoted(project)}`);
  // Jira does not answer for all there is with nothing to go by.
  else if (!only.length) only.push("updated >= -30d");
  if (!q.done) only.push("statusCategory != Done");
  return `${only.join(" AND ")} ORDER BY ${q.sort}`;
}

/** What a site calls all this, and how a query is said to it. */
export interface Tongue { name: string; common: Sieve[]; say: (project: string, q: Query) => string; orders: string[][]; more: boolean }
export const JQL: Tongue = {
  name: "JQL", common: COMMON, say: toJql, more: true,
  orders: [["updated DESC", "Changed last"], ["created DESC", "Newest"], ["created ASC", "Oldest"], ["priority DESC", "Most important"], ["duedate ASC", "Due first"], ["key ASC", "By key"]],
};

/** The issue a text names: a key and nothing else, or an address that leads to one. */
export function namedIn(text: string): { key: string; site?: string } | null {
  const bare = text.trim();
  if (/^[a-z][a-z0-9_]+-\d+$/i.test(bare)) return { key: bare.toUpperCase() };
  if (!/^https:\/\/\S+$/i.test(bare)) return null;
  let url: URL;
  try {
    url = new URL(bare);
  } catch {
    return null;
  }
  if (!/\.(atlassian\.net|jira\.com)$/.test(url.hostname)) return null;
  const key = url.searchParams.get("selectedIssue") ?? /\/(?:browse|issues)\/([a-z][a-z0-9_]+-\d+)/i.exec(url.pathname)?.[1];
  return key && /^[a-z][a-z0-9_]+-\d+$/i.test(key) ? { key: key.toUpperCase(), site: url.hostname } : null;
}
