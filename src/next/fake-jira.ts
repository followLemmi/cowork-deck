/** A made-up Jira behind the made-up host: a board with sprints, one without, and a project that has none. */
import type { JiraCard, JiraChange, JiraComment, JiraMove, JiraSpent, JiraState } from "./jira-board";
import type { Item, List } from "./lists";
import type { FieldKind, Given, JiraField } from "./jira-fields";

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
  [1, EPIC.title, 1, { kind: "Epic", assignee: DEV }],
];

const field = (id: string, name: string, kind: FieldKind, more: Partial<JiraField> = {}): JiraField => ({ id, name, kind, required: false, preset: false, rough: false, ...more });
const named = (...all: string[]) => all.map((name) => ({ id: name, name }));
const TYPES: [name: string, level: number][] = [["Capability", 2], ["Feature", 1], ["Epic", 1], ["Bug", 0], ["Story", 0], ["Task", 0], ["Sub-task", -1]];
/** What a type of issue has. A bug has to say how bad it is. */
const formOf = (type: string): JiraField[] => [
  field("summary", "Summary", "line", { required: true }), field("description", "Description", "text"), field("assignee", "Assignee", "person"),
  field("priority", "Priority", "one", { preset: true, options: named("High", "Medium", "Low"), value: { id: "Medium", name: "Medium" } }),
  field("labels", "Labels", "labels"), field("parent", "Parent", "issue"),
  ...(type === "Bug" ? [field("customfield_9", "Severity", "one", { required: true, options: named("Blocks a release", "Annoys") }), field("customfield_7", "Sprint", "sprint")] : []),
  field("components", "Components", "many", { options: named("checkout", "invoices", "orders") }), field("fixVersions", "Fix versions", "many", { options: named("2.4", "2.5") }),
  field("customfield_1", "Market", "cascade", { options: [{ id: "eu", name: "Europe", under: named("Norway", "Poland") }, { id: "us", name: "America" }] }),
  field("customfield_2", "Reviewers", "people"), field("customfield_16", "Story Points", "number"), field("duedate", "Due date", "date"), field("customfield_3", "Goes live", "time"),
  field("timetracking", "Estimate", "estimate"), field("customfield_4", "How to try it", "text"), field("customfield_5", "Rank", "other"),
];

/** `gathered`: the person has lists already. */
export function fakeJira(gathered = false): Record<string, (p: Record<string, unknown>) => unknown> {
  const made = ([n, title, state, more]: Made): JiraCard => ({
    key: `SHOP-${n}`, title, url: `https://acme.atlassian.net/browse/SHOP-${n}`, project: "SHOP", state: STATES[state], kind: "Task",
    labels: [], updated: "2026-12-20T10:00:00.000+0100", priority: "Medium", ...more,
  });
  let cards = SPRINT.map(made);
  const backlog = BACKLOG.map(made);
  const said: JiraComment[] = [
    { id: "c1", mine: false, rough: false, by: "Ann Lee", picture: ANN.picture, at: "2026-12-20T10:00:00.000+0100", body: "Happens on a slow phone. The second press gets through before the first is answered." },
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
  const moves = (card: JiraCard): JiraMove[] => STATES.filter((s) => s !== card.state && (card.state.id !== "1" || !s.done)).map((to) => ({
    id: `t${to.id}`, to,
    // A bug that is done has to say how it was settled.
    ...(to.done && card.kind === "Bug" ? { needs: [field("resolution", "Resolution", "one", { required: true, options: named("Fixed", "Cannot be repeated") })] } : {}),
  }));
  /** What was filled in, past what a card says. */
  const filled = new Map<string, Record<string, unknown>>();
  const bodies = new Map<string, string>();
  const take = (card: JiraCard, given: Given[]) => {
    const all = formOf(card.kind);
    for (const { id, value: v } of given) {
      const f = all.find((f) => f.id === id);
      const option = (o: unknown) => f?.options?.find((c) => c.id === o) ?? { id: String(o), name: String(o) };
      const person = (o: unknown) => [DEV, ANN].find((p) => p.id === o)!;
      if (id === "summary") card.title = String(v);
      else if (id === "description") bodies.set(card.key, String(v ?? ""));
      else if (id === "assignee") card.assignee = v ? person(v) : undefined;
      else if (id === "priority") card.priority = String(v);
      else if (id === "labels") card.labels = v as string[];
      else if (id === "parent") card.parent = v ? { key: String(v), title: one(v).title } : undefined;
      else {
        const shown = v === null ? null : f?.kind === "many" ? (v as string[]).map(option) : f?.kind === "people" ? (v as string[]).map(person) : f?.kind === "one" ? option(v)
          : f?.kind === "sprint" ? { id: v, name: `Sprint ${v as string}` } : f?.kind === "cascade" ? { ...option((v as { id: string }).id), child: (v as { child: string | null }).child ? named((v as { child: string }).child)[0] : undefined } : v;
        filled.set(card.key, { ...filled.get(card.key), [id]: shown });
      }
    }
  };
  const links = [{ id: "1", of: "SHOP-15", how: "is blocked by", to: "SHOP-9" }];
  const watched = new Set<string>();
  const spent: JiraSpent[] = [{ by: "Ann Lee", at: "2026-12-21T10:00:00.000+0100", time: "2h", note: "Found where the second press goes." }];
  const changes: JiraChange[] = [
    { by: "Ann Lee", at: "2026-12-20T12:00:00.000+0100", what: "priority", from: "Medium", to: "High" }, { by: "Dev", at: "2026-12-19T12:00:00.000+0100", what: "labels", from: "", to: "web" },
  ];
  const files = [
    { of: "SHOP-15", id: "a1", name: "twice.mp4", size: 2_400_000, url: "https://acme.atlassian.net/rest/api/3/attachment/content/a1", picture: false },
    { of: "SHOP-15", id: "2", name: "button.png", size: 48_000, url: "https://acme.atlassian.net/rest/api/3/attachment/content/2", picture: true },
  ];
  const ways = new Map<unknown, unknown>();
  const codes = new Map<unknown, unknown>();
  const SITE = "acme.atlassian.net";
  const DAY = 86_400_000;
  const day = (n: number) => { const d = new Date(Date.now() + n * DAY); return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`; };
  const put = (key: string, more: Partial<Item> = {}): Item => ({ site: SITE, key, title: one(key).title, addedMs: Date.now() - DAY, seen: { updated: one(key).updated, parts: all().filter((c) => c.parent?.key === key).length }, ...more });
  let lists: List[] = [
    { id: "favourites", name: "Favourites", items: gathered ? [put("SHOP-22", { addedMs: Date.now() - 9 * DAY }), put("SHOP-17", { note: "Support asks about it every day", remind: day(0) }), put("SHOP-8")] : [] },
    ...(gathered ? [{ id: "p1", name: "My MVP", by: day(17), items: [
      put("BILL-1", { seen: { updated: one("BILL-1").updated, parts: 1 } }), put("BILL-2"), put("SHOP-15", { seen: { updated: "2026-12-19T10:00:00.000+0100", parts: 0 } }), put("SHOP-8"),
    ] }] : []),
  ];
  const same = (a: { site: string; key: string }, b: { site: string; key: string } | null) => a.site === b?.site && a.key === b.key;
  const within = (id: unknown, f: (l: List) => List) => {
    if (!lists.some((l) => l.id === id)) throw failed("This plan is not there any more.");
    return (lists = lists.map((l) => (l.id === id ? f(l) : l)));
  };
  const before = (items: Item[], some: Item[], next: unknown) => {
    const at = items.findIndex((i) => same(i, next as Item | null));
    return at < 0 ? [...items, ...some] : [...items.slice(0, at), ...some, ...items.slice(at)];
  };
  return {
    read_jira_issues: ({ keys }) => Object.fromEntries((keys as string[]).flatMap((k) => { const c = all().find((c) => c.key === k); return c ? [[k, { ...c }]] : []; })),
    read_jira_news: () => ({ comments: 1, changes: 0 }),
    read_lists: () => lists,
    make_list: ({ name }) => (lists = [...lists, { id: `p${Date.now()}`, name: String(name), items: [] }]),
    save_list: ({ id, name, by, finished }) => within(id, (l) => ({ ...l, name: String(name), by: (by as string | null) ?? undefined, finishedMs: finished ? l.finishedMs ?? Date.now() : undefined })),
    remove_list: ({ id }) => (lists = lists.filter((l) => l.id !== id)),
    put_in_list: ({ list, items, before: next }) => within(list, (l) => ({ ...l, items: before(l.items, (items as Item[]).filter((n) => !l.items.some((i) => same(i, n))).map((i) => ({ ...i, addedMs: i.addedMs || Date.now() })), next) })),
    take_from_list: ({ list, item }) => within(list, (l) => ({ ...l, items: l.items.filter((i) => !same(i, item as Item)) })),
    place_in_list: ({ list, item, before: next }) => within(list, (l) => ({ ...l, items: before(l.items.filter((i) => !same(i, item as Item)), l.items.filter((i) => same(i, item as Item)), next) })),
    note_in_list: ({ list, item, note, remind }) => within(list, (l) => ({ ...l, items: l.items.map((i) => (same(i, item as Item) ? { ...i, note: String(note) || undefined, remind: (remind as string | null) ?? undefined } : i)) })),
    saw_issues: ({ issues }) => (lists = lists.map((l) => ({ ...l, items: l.items.map((i) => {
      const saw = (issues as (Item & { updated: string; parts: number })[]).find((s) => same(s, i));
      return saw ? { ...i, seen: { updated: saw.updated, parts: saw.parts } } : i;
    }) }))),
    read_jira_picture: () => "data:image/svg+xml," + encodeURIComponent(`<svg xmlns="http://www.w3.org/2000/svg" width="160" height="100"><rect width="160" height="100" fill="#d9e4f5"/><rect x="40" y="60" width="80" height="22" rx="6" fill="#3a6fd8"/></svg>`),
    read_jira_face: () => "data:image/svg+xml," + encodeURIComponent(`<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 48 48"><rect width="48" height="48" fill="#8d6bd1"/><circle cx="24" cy="19" r="9" fill="#f3d9c4"/><path d="M6 48c2-14 34-14 36 0z" fill="#f3d9c4"/></svg>`),
    list_jira_people: ({ query }) => [DEV, ANN].filter((p) => p.name.toLowerCase().includes(String(query).toLowerCase())),
    assign_jira_issue: ({ key, person }) => { one(key).assignee = [DEV, ANN].find((p) => p.id === person); return null; },
    find_jira_people: ({ query }) => [DEV, ANN].filter((p) => p.name.toLowerCase().includes(String(query).toLowerCase())),
    list_jira_types: ({ project }) => (project === "OPS" ? [] : TYPES.filter(([, level]) => project === "BILL" || level < 1).map(([name, level]) => ({ id: name, name, subtask: level < 0, level }))),
    list_jira_sprints: () => [{ id: "7", name: "Sprint 7" }, { id: "8", name: "Sprint 8" }],
    read_jira_form: ({ type }) => formOf(String(type)),
    read_jira_fields: ({ key }) => {
      const card = one(key);
      const has: Record<string, unknown> = {
        summary: card.title, description: bodies.get(card.key) ?? "x", assignee: card.assignee, priority: card.priority && { id: card.priority, name: card.priority }, labels: card.labels,
        parent: card.parent && { id: card.parent.key, name: card.parent.title }, ...(card.kind === "Bug" ? { customfield_9: { id: "Annoys", name: "Annoys" } } : {}), ...filled.get(card.key),
      };
      return formOf(card.kind).map((f) => ({ ...f, preset: false, value: has[f.id] ?? undefined, rough: f.id === "description" && card.key === "SHOP-17" }));
    },
    edit_jira_issue: ({ key, fields }) => {
      if ((fields as Given[]).some((f) => f.id === "customfield_16" && Number(f.value) > 100)) throw failed("Jira says: Story Points: That is too much for one issue.");
      take(one(key), fields as Given[]);
      return null;
    },
    create_jira_issue: ({ project, type, fields, sprint }) => {
      const card = { ...made([40 + cards.length + backlog.length, "", 0]), kind: String(type), project: String(project) };
      take(card, fields as Given[]);
      const into = sprint ?? (fields as Given[]).find((f) => f.kind === "sprint")?.value;
      if (Number(into) === 7) cards.push(card); else backlog.push(card);
      return { key: card.key, astray: sprint === 8 ? "Jira says: You may not plan this sprint." : undefined };
    },
    read_jira_code: ({ project }) => codes.get(project) ?? null,
    /** What the made-up conversations need of it. */
    read_jira_states: ({ project }) => ({ states: STATES.map((s) => s.name), ways: ways.get(project) ?? null }),
    save_jira_states: ({ project, ways: to }) => { if (to) ways.set(project, to); else ways.delete(project); return null; },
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
    // As much of its language as the window speaks.
    list_jira_issues: ({ jql }) => {
      const q = String(jql);
      if (q.includes("nonsense")) throw failed("Jira says: Field 'nonsense' does not exist or you do not have permission to view it.");
      const within = (field: string) => { const m = new RegExp(`(?:^| )${field} (?:IN \\(([^)]*\\)?)\\)|= ("[^"]*"))`).exec(q); return m && [...(m[1] ?? m[2]).matchAll(/"([^"]*)"|currentUser\(\)/g)].map((v) => v[1] ?? DEV.id); };
      const has = (field: string, of: (c: JiraCard) => string[]) => { const all = within(field); return (c: JiraCard) => !all || of(c).some((v) => all.includes(v)); };
      const tests = [
        has("project", (c) => [c.project]), has("status", (c) => [c.state.name]), has("issuetype", (c) => [c.kind]), has("labels", (c) => c.labels), has("priority", (c) => [c.priority!]),
        has("assignee", (c) => (c.assignee ? [c.assignee.id] : [])), (c: JiraCard) => !q.includes("assignee IS EMPTY") || !c.assignee, (c: JiraCard) => !q.includes("!= Done") || !c.state.done,
      ];
      return { cards: all().filter((c) => tests.every((t) => t(c))), more: false };
    },
    list_jira_fields: () => [
      { name: "Created", jql: "created", ask: "created", kind: "date", people: false }, { name: "Fix versions", jql: "fixVersion", ask: "fixVersion", kind: "pick", people: false },
      { name: "Reporter", jql: "reporter", ask: "reporter", kind: "pick", people: true }, { name: "Story Points", jql: "\"Story Points\"", ask: "cf[10016]", kind: "number", people: false },
      { name: "Summary", jql: "summary", ask: "summary", kind: "text", people: false },
    ],
    list_jira_choices: ({ field, typed }) => (({
      assignee: [DEV, ANN], reporter: [DEV, ANN], fixVersion: [{ id: "2.4", name: "2.4" }, { id: "2.5", name: "2.5" }], status: STATES.map((s) => ({ id: s.name, name: s.name })),
      issuetype: ["Bug", "Capability", "Epic", "Feature", "Story", "Task"].map((n) => ({ id: n, name: n })), priority: ["High", "Medium", "Low"].map((n) => ({ id: n, name: n })), labels: ["2027", "orders", "web"].map((n) => ({ id: n, name: n })),
    } as Record<string, { id: string; name: string }[]>)[String(field)] ?? []).filter((v) => v.name.toLowerCase().includes(String(typed).toLowerCase())).map((v) => ({ value: v.id, name: v.name })),
    list_jira_filters: () => [{ id: "1", name: "What Ann has", jql: "assignee = \"u1\"" }],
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
        card: { ...card }, body: bodies.get(card.key) ?? "The total appears only on the last page, after the card's number.\n\n- Show it **beside the form**\n- Update it when a code is entered",
        by: "Ann Lee", created: "2026-12-18T10:00:00.000+0100", links: links.filter((l) => l.of === key).map(({ id, how, to }) => ({ id, how, card: one(to) })), earlier: 0, comments: [...said], moves: moves(card), watched: watched.has(card.key),
        attachments: files.filter((f) => f.of === key),
      };
    },
    list_jira_relations: () => [{ id: "1", outward: "blocks", inward: "is blocked by" }, { id: "2", outward: "relates to", inward: "relates to" }],
    link_jira_issues: ({ relation, from, to }) => {
      const [out, into] = relation === "1" ? ["blocks", "is blocked by"] : ["relates to", "relates to"];
      links.push({ id: `${links.length + 1}`, of: String(from), how: out, to: String(to) }, { id: `${links.length + 1}`, of: String(to), how: into, to: String(from) });
      return null;
    },
    unlink_jira_issues: ({ link }) => { for (let n = links.length; n--;) if (links[n].id === link) links.splice(n, 1); return null; },
    attach_jira_file: ({ key, file }) => { files.push({ of: String(key), id: String(file), name: `file ${String(file)}.txt`, size: 10, url: "https://acme.atlassian.net/x", picture: false }); return null; },
    detach_jira_file: ({ file }) => { files.splice(files.findIndex((f) => f.id === file), 1); return null; },
    rewrite_jira_comment: ({ comment, body }) => { said.find((c) => c.id === comment)!.body = String(body); return null; },
    remove_jira_comment: ({ comment }) => { said.splice(said.findIndex((c) => c.id === comment), 1); return null; },
    watch_jira_issue: ({ key, on }) => { if (on) watched.add(String(key)); else watched.delete(String(key)); return null; },
    list_jira_changes: () => changes,
    list_jira_time: () => spent,
    log_jira_time: ({ time, note }) => {
      if (!/^(\d+[wdhm]\s*)+$/.test(String(time))) throw failed("Jira says: timeLogged: Invalid time duration entered.");
      spent.unshift({ by: "Dev", at: new Date().toISOString(), time: String(time), note: String(note) });
      return null;
    },
    comment_jira_issue: ({ body }) => {
      const comment = { id: `c${said.length + 1}`, mine: true, rough: false, by: "Dev", at: new Date().toISOString(), body: String(body) };
      said.push(comment);
      return comment;
    },
  };
}
