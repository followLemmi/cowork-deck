/** A made-up GitHub behind the made-up host: a repository with milestones and sub-issues. */
import type { Reach } from "./github";
import type { JiraCard, JiraComment, JiraState } from "./jira-board";
import type { FieldKind, Given, JiraField } from "./jira-fields";

const REPO = "acme/relay";
export const HUB = "github:dev@github.com";
const OPEN: JiraState = { id: "open", name: "Open", done: false };
const CLOSED: JiraState = { id: "completed", name: "Closed", done: true };
const DEV = { id: "dev", name: "dev" };
const ANN = { id: "annlee", name: "annlee", picture: "https://avatars.githubusercontent.com/u/1" };
const RELEASE = { key: `${REPO}/milestone/4`, title: "Release 2.4" };
const DARK = { key: `${REPO}#210`, title: "A dark theme" };

const field = (id: string, name: string, kind: FieldKind, more: Partial<JiraField> = {}): JiraField => ({ id, name, kind, required: id === "summary", preset: false, rough: false, ...more });
const named = (...all: string[]) => all.map((name) => ({ id: name, name }));

export function fakeGithub(connected: boolean): { reach_github: () => Reach; asked: Record<string, (p: Record<string, unknown>) => unknown> } {
  const issue = (n: number, title: string, more: Partial<JiraCard> = {}): JiraCard => ({
    key: `${REPO}#${n}`, title, url: `https://github.com/${REPO}/issues/${n}`, project: REPO, state: OPEN, kind: "Issue", labels: [], updated: "2026-12-20T10:00:00Z", ...more,
  });
  const stone = (n: number, title: string): JiraCard => ({ ...issue(n, title), key: `${REPO}/milestone/${n}`, url: `https://github.com/${REPO}/milestone/${n}`, kind: "Milestone" });
  const all = [
    stone(4, RELEASE.title), stone(5, "Release 2.5"),
    issue(204, "Keep the basket for a month", { parent: RELEASE, assignee: ANN, labels: ["web"] }), issue(198, "A faster first page", { parent: RELEASE, state: CLOSED }),
    issue(210, DARK.title, { parent: RELEASE, assignee: DEV, labels: ["design"] }),
    issue(211, "Colours as variables", { parent: DARK, state: CLOSED, assignee: DEV }), issue(212, "Dark pages of products", { parent: DARK, assignee: DEV }), issue(213, "Dark e-mails", { parent: DARK }),
    issue(219, "A broken link in the footer", { kind: "Bug", labels: ["web"] }), issue(220, "Say what a refund costs", { assignee: ANN }),
  ];
  const said: JiraComment[] = [{ id: "c1", mine: false, rough: false, by: "annlee", picture: ANN.picture, at: "2026-12-20T09:00:00Z", body: "The system's setting should win." }];
  const parts = (key: string) => all.filter((c) => c.parent?.key === key);
  const counted = (c: JiraCard): JiraCard => ({ ...c, parts: { done: parts(c.key).filter((p) => p.state.done).length, total: parts(c.key).length } });
  const one = (key: unknown) => { const c = all.find((c) => c.key === key); if (!c) throw { code: "failed", message: "There is nothing there, or nothing this account may see." }; return c; };
  const stones = () => all.filter((c) => c.kind === "Milestone");
  const fields = (c?: JiraCard): JiraField[] => c?.kind === "Milestone"
    ? [field("summary", "Title", "line", { value: c.title }), field("description", "Description", "text", { value: "What ships in January." }), field("due", "Due", "date", { value: "2027-01-20" })]
    : [
      field("summary", "Title", "line", { value: c?.title }), field("description", "Description", "text", { value: c && "Follow the system." }), field("assignees", "Assignees", "people", { value: c?.assignee && [c.assignee] }), field("parent", "Part of", "issue"),
      field("labels", "Labels", "many", { options: named("design", "web"), value: c && named(...c.labels) }),
      field("milestone", "Milestone", "one", { options: stones().map((s) => ({ id: s.key.split("/").pop()!, name: s.title })), value: c?.parent?.key.includes("/milestone/") ? { id: c.parent.key.split("/").pop()!, name: c.parent.title } : undefined }),
    ];
  const take = (c: JiraCard, given: Given[]) => {
    for (const { id, value: v } of given) {
      if (id === "summary") c.title = String(v);
      else if (id === "assignees") c.assignee = [DEV, ANN].find((p) => (v as string[])[0] === p.id);
      else if (id === "labels") c.labels = v as string[];
      else if (id === "milestone") c.parent = v ? { key: `${REPO}/milestone/${v as string}`, title: one(`${REPO}/milestone/${v as string}`).title } : undefined;
      else if (id === "parent") c.parent = v ? { key: String(v), title: one(v).title } : undefined;
    }
  };
  return {
    reach_github: () => ({ found: true, accounts: connected ? [{ id: HUB, site: "github.com", email: "dev", name: "dev" }] : [], code: connected ? [{ account: HUB, project: REPO, workspace: "relay" }] : [] }),
    asked: {
      list_jira_projects: ({ query }) => [REPO, "acme/atlas", "dev/dotfiles"].filter((r) => r.includes(String(query).toLowerCase())).map((r) => ({ key: r, name: r })),
      // As much of its search as the window speaks.
      list_jira_issues: ({ jql }) => {
        const q = String(jql);
        const of = (f: string) => [...q.matchAll(new RegExp(`(?<!-)\\b${f}:(?:"([^"]*)"|(@me))`, "g"))].map((m) => m[1] ?? "dev");
        const [who, labels] = [of("assignee"), of("label")];
        const there = !q.includes("repo:") || q.includes(`repo:${REPO}`);
        return { more: false, cards: all.filter((c) => there && (!q.includes("is:open") || !c.state.done) && (c.kind === "Milestone" || ((!who.length || who.includes(c.assignee?.id ?? "")) && (!labels.length || c.labels.some((l) => labels.includes(l)))))).map(counted) };
      },
      list_jira_choices: ({ field, typed }) => (({ assignee: ["dev", "annlee"], labels: ["design", "web"], milestone: stones().map((s) => s.title), issuetype: ["Bug"] } as Record<string, string[]>)[String(field).split(" ")[0]] ?? []).filter((n) => n.includes(String(typed))).map((n) => ({ value: n, name: n })),
      list_jira_filters: () => [],
      list_jira_boards: () => [],
      list_jira_parts: ({ key }) => ({ cards: parts(String(key)).map(counted), more: false }),
      count_jira_parts: ({ keys }) => Object.fromEntries((keys as string[]).map((k) => [k, counted(one(k)).parts])),
      read_jira_issues: ({ keys }) => Object.fromEntries((keys as string[]).filter((k) => all.some((c) => c.key === k)).map((k) => [k, counted(one(k))])),
      read_jira_news: () => ({ comments: 0, changes: 0 }),
      find_jira_issues: ({ query }) => ({ more: false, cards: all.filter((c) => `${c.key} ${c.title}`.toLowerCase().includes(String(query).toLowerCase())).map(counted) }),
      open_jira_issue: ({ key }) => {
        const c = one(key);
        const large = c.kind === "Milestone";
        return {
          card: { ...counted(c), parent: c.parent?.key.includes("#") ? c.parent : undefined }, body: large ? "What ships in January." : "Follow the system.", by: "annlee", created: "2026-12-18T10:00:00Z", attachments: [], earlier: 0, watched: false,
          links: key === `${REPO}#212` ? [{ id: "b", how: "is blocked by", card: one(`${REPO}#211`) }] : [], comments: large ? [] : [...said],
          moves: c.state.done ? [{ id: "open", to: OPEN }] : [{ id: "completed", to: CLOSED }, ...(large ? [] : [{ id: "not_planned", to: { id: "not_planned", name: "Not planned", done: true } }])],
          lacks: large ? ["links", "files", "comments", "time", "history", "watch"] : ["files", "time"],
        };
      },
      move_jira_issue: ({ key, transition }) => { one(key).state = transition === "open" ? OPEN : CLOSED; return null; },
      comment_jira_issue: ({ body }) => { const c = { id: `c${said.length + 1}`, mine: true, rough: false, by: "dev", at: new Date().toISOString(), body: String(body) }; said.push(c); return c; },
      list_jira_people: ({ query }) => [DEV, ANN].filter((p) => p.name.includes(String(query).toLowerCase())),
      list_jira_types: () => [{ id: "-", name: "Issue", subtask: false, level: 0 }, { id: "Milestone", name: "Milestone", subtask: false, level: 1 }],
      read_jira_form: ({ type }) => fields(type === "Milestone" ? { ...stone(0, ""), title: "" } : undefined).map((f) => ({ ...f, value: undefined })),
      read_jira_fields: ({ key }) => fields(one(key)),
      edit_jira_issue: ({ key, fields }) => { take(one(key), fields as Given[]); return null; },
      create_jira_issue: ({ type, fields }) => { const c = type === "Milestone" ? stone(6, "") : issue(230, ""); all.push(c); take(c, fields as Given[]); return { key: c.key }; },
      list_jira_relations: () => [{ id: "blocks", outward: "blocks", inward: "is blocked by" }],
      list_jira_changes: () => [{ by: "annlee", at: "2026-12-19T10:00:00Z", what: "a label", from: "", to: "design" }],
    },
  };
}
