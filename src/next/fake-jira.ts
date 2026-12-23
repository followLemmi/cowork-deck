/** A made-up Jira behind the made-up host: a board with sprints, one without, and a project that has none. */
import type { JiraCard, JiraMove, JiraState } from "./jira-board";

const STATES: JiraState[] = [
  { id: "1", name: "To Do", done: false }, { id: "3", name: "In Progress", done: false }, { id: "4", name: "Blocked", done: false },
  { id: "5", name: "In Review", done: false }, { id: "6", name: "Done", done: true },
];
const DEV = { id: "u0", name: "Dev" };
const ANN = { id: "u1", name: "Ann Lee", picture: "https://secure.gravatar.com/avatar/ann" };
const EPIC = { key: "SHOP-1", title: "Pay by card" };

type Made = [n: number, title: string, state: number, more?: Partial<JiraCard>];
const SPRINT: Made[] = [
  [12, "Show the total before the card is asked for", 0, { assignee: DEV, parent: EPIC, labels: ["web"] }],
  [15, "The pay button can be pressed twice", 0, { kind: "Bug", priority: "High", parent: EPIC, labels: ["web"] }],
  [17, "Say why a card was refused", 0, { assignee: ANN }],
  [11, "Keep the cart when the session ends", 1, { assignee: DEV, labels: ["web"] }],
  [9, "Refunds from the order page", 1, { assignee: ANN, parent: EPIC, labels: ["orders"] }],
  [14, "Round prices the way the invoice does", 3, { kind: "Bug", assignee: DEV }],
  [8, "Ask for the postcode first", 4, { assignee: ANN, labels: ["web"] }],
];
const BACKLOG: Made[] = [[21, "Pay in two parts", 0], [22, "A receipt in the language of the buyer", 0, { labels: ["orders"] }]];

/** Large work of a project of its own, with its parts in the others. */
const LARGE: Made[] = [
  [101, "Pay in instalments", 1, { key: "BILL-1", project: "BILL", kind: "Capability", assignee: ANN, labels: ["2027"] }],
  [102, "Invoices people understand", 0, { key: "BILL-2", project: "BILL", kind: "Capability" }],
  [103, "Instalment plans in checkout", 1, { key: "BILL-3", project: "BILL", kind: "Feature", assignee: DEV, parent: { key: "BILL-1", title: "Pay in instalments" } }],
];
const PARTS: Made[] = [
  [31, "Refund a part of a plan", 0, { kind: "Feature", parent: { key: "BILL-1", title: "Pay in instalments" } }],
  [32, "Charge on the day that was agreed", 4, { kind: "Feature", assignee: ANN, parent: { key: "BILL-1", title: "Pay in instalments" } }],
  [33, "Show the plan before paying", 0, { kind: "Story", parent: { key: "BILL-3", title: "Instalment plans in checkout" } }],
];

export function fakeJira(): Record<string, (p: Record<string, unknown>) => unknown> {
  const made = ([n, title, state, more]: Made): JiraCard => ({
    key: `SHOP-${n}`, title, url: `https://acme.atlassian.net/browse/SHOP-${n}`, project: "SHOP", state: STATES[state], kind: "Task",
    labels: [], updated: "2026-12-20T10:00:00.000+0100", priority: "Medium", ...more,
  });
  let cards = SPRINT.map(made);
  const backlog = BACKLOG.map(made);
  const said: { id: string; by: string; picture?: string; at: string; body: string }[] = [
    { id: "c1", by: "Ann Lee", picture: ANN.picture, at: "2026-12-20T10:00:00.000+0100", body: "Happens on a slow phone. The second press gets through before the first is answered." },
  ];
  const failed = (message: string) => ({ code: "failed", message });
  const large = LARGE.map(made);
  const parts = PARTS.map(made);
  const all = () => [...cards, ...backlog, ...large, ...parts];
  const one = (key: unknown) => {
    const card = all().find((c) => c.key === key);
    if (!card) throw failed("Jira has nothing there, or nothing this account may see.");
    return card;
  };
  // What is new goes nowhere but to work, as a strict project would have it.
  const moves = (card: JiraCard): JiraMove[] => STATES.filter((s) => s !== card.state && (card.state.id !== "1" || !s.done)).map((to) => ({ id: `t${to.id}`, to }));
  const codes = new Map<unknown, unknown>();
  return {
    read_jira_picture: () => "data:image/svg+xml," + encodeURIComponent(`<svg xmlns="http://www.w3.org/2000/svg" width="160" height="100"><rect width="160" height="100" fill="#d9e4f5"/><rect x="40" y="60" width="80" height="22" rx="6" fill="#3a6fd8"/></svg>`),
    read_jira_face: () => "data:image/svg+xml," + encodeURIComponent(`<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 48 48"><rect width="48" height="48" fill="#8d6bd1"/><circle cx="24" cy="19" r="9" fill="#f3d9c4"/><path d="M6 48c2-14 34-14 36 0z" fill="#f3d9c4"/></svg>`),
    list_jira_people: ({ query }) => [DEV, ANN].filter((p) => p.name.toLowerCase().includes(String(query).toLowerCase())),
    assign_jira_issue: ({ key, person }) => { one(key).assignee = [DEV, ANN].find((p) => p.id === person); return null; },
    list_jira_kinds: ({ project }) => (project === "OPS" ? [] : ["Bug", "Story", "Task"]),
    create_jira_issue: ({ project, kind, title, sprint }) => {
      const card = { ...made([40 + cards.length + backlog.length, String(title), 0]), kind: String(kind), project: String(project) };
      if (sprint === 7) cards.push(card); else backlog.push(card);
      return { key: card.key, astray: sprint === 8 ? "Jira says: You may not plan this sprint." : undefined };
    },
    read_jira_code: ({ project }) => codes.get(project) ?? null,
    /** What the made-up conversations need of it. */
    jira_work: ({ key, workspaceId }) => { const card = one(key); codes.set(card.project, workspaceId); return card; },
    list_jira_boards: ({ project }) => (project === "OPS" ? [{ id: 2, name: "Support", sprints: false }] : project === "SHOP" ? [{ id: 1, name: "Shop sprints", sprints: true }, { id: 2, name: "Support", sprints: false }] : []),
    open_jira_board: ({ board }) => ({
      columns: [{ name: "To do", states: ["1"] }, { name: "In progress", states: ["3", "4"], max: 3 }, { name: "In review", states: ["5"] }, { name: "Done", states: ["6"] }],
      sprints: board === 1 ? [{ id: 7, name: "Sprint 7", active: true, goal: "A card can be paid with" }, { id: 8, name: "Sprint 8", active: false }] : [],
      filters: [{ id: 5, name: "Only bugs" }], ranked: true,
    }),
    list_jira_cards: ({ project, sprint, backlog: later, filters }) => ({
      cards: (later ? backlog : sprint === 8 ? [] : cards).filter((c) => !(filters as number[]).includes(5) || c.kind === "Bug").filter((c) => c.project === project), more: false,
    }),
    list_jira_issues: ({ project, done }) => ({ cards: all().filter((c) => c.project === project && (done || !c.state.done)), more: false }),
    list_jira_parts: ({ key }) => ({ cards: all().filter((c) => c.parent?.key === key), more: false }),
    count_jira_parts: ({ keys }) => Object.fromEntries((keys as string[]).flatMap((k) => {
      const of = all().filter((c) => c.parent?.key === k);
      return of.length ? [[k, { done: of.filter((c) => c.state.done).length, total: of.length }]] : [];
    })),
    find_jira_issues: ({ query, project }) => ({
      cards: project && project !== "SHOP" ? [] : all().filter((c) => `${c.key} ${c.title}`.toLowerCase().includes(String(query).toLowerCase())), more: false,
    }),
    list_jira_moves: ({ key }) => moves(one(key)),
    move_jira_issue: ({ key, transition }) => {
      const card = one(key);
      const to = moves(card).find((m) => m.id === transition);
      if (!to) throw failed("Jira says: It is not on the workflow of this issue.");
      if (key === "SHOP-17") throw failed("Jira says: resolution: Say how it was settled.");
      card.state = to.to;
      return null;
    },
    rank_jira_issue: ({ key, before, after }) => {
      const card = one(key);
      const rest = cards.filter((c) => c !== card);
      const at = rest.findIndex((c) => c.key === (before ?? after));
      rest.splice(before ? at : at + 1, 0, card);
      cards = rest;
      return null;
    },
    open_jira_issue: ({ key }) => {
      const card = one(key);
      return {
        card, body: "The total appears only on the last page, after the card's number.\n\n- Show it **beside the form**\n- Update it when a code is entered",
        by: "Ann Lee", created: "2026-12-18T10:00:00.000+0100", links: key === "SHOP-15" ? [{ how: "is blocked by", card: one("SHOP-9") }] : [], earlier: 0, comments: said, moves: moves(card),
        attachments: key === "SHOP-15" ? [{ id: "a1", name: "twice.mp4", size: 2_400_000, url: "https://acme.atlassian.net/rest/api/3/attachment/content/a1", picture: false }, { id: "2", name: "button.png", size: 48_000, url: "https://acme.atlassian.net/rest/api/3/attachment/content/2", picture: true }] : [],
      };
    },
    comment_jira_issue: ({ body }) => {
      const comment = { id: `c${said.length + 1}`, by: "Dev", at: new Date().toISOString(), body: String(body) };
      said.push(comment);
      return comment;
    },
  };
}
