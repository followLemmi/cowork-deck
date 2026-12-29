/** The invented daemon's conversations. An agent in one answers whatever it is told,
 *  slowly enough to be seen writing. `ask` in a message makes it ask, `long` makes
 *  it write for a while. */
import type { Older } from "./Older";
import type { Agent, Letter, Working } from "./agents";
import { subject } from "./blocks";
import type { Ask, Head, Item, Of, Sender } from "./chat";
import type { Attached } from "./attach";
import type { NoteOf } from "./notes";
import type { Pool, PoolTask } from "./pool";
import type { RunsOfSession } from "./Resources";
import type { Changed } from "./changes";
import type { FarOne, Goal, Issue, Limits, Listed, MachineState, Plan, Planned, Profile, Pull, Queue, Recipe, Review, Rules, Standing, TalkOne, Task } from "./model";

const MIN = 60_000;

const NOTE = `---
type: session
---
# Settling a refund once

## TL;DR
The retry looked at a status read before the first request, so a refund that had just settled was sent again. It is read anew before each attempt now.

## Decisions
- No lock: the bank refuses a second refund anyway, and the check makes that rare.
`;

/** An item before it has a place. */
type New = Item extends infer I ? (I extends Item ? Omit<I, "id"> : never) : never;

const read = (file: string, output = "export async function settle(id: string, attempt = 1) {\n  const refund = await refunds.read(id);"): New =>
  ({ kind: "tool", tool: "Read", input: { file_path: `/home/dev/work/relay/${file}` }, progress: "done", output });
const ran = (command: string, output: string, progress: "done" | "failed" = "done"): New =>
  ({ kind: "tool", tool: "Bash", input: { command, description: command }, progress, output });

const ANSWER = `The retry is decided in \`settle.ts\`, and it looks at the **status** before the refund is read again.

1. A refund settles while the first request is still open.
2. The request times out, and \`shouldRetry\` sees the old status.
3. The second request is refused by the bank, which is what support sees.

\`\`\`ts
if (shouldRetry(refund.status, attempt)) {
  await settle(refund.id, attempt + 1);
}
\`\`\`

| Attempt | Waits | Reads the status |
|---|---|---|
| 1 | 0 s | yes |
| 2 | 30 s | no |

Reading it again before each attempt would be enough. The [bank's guide](https://example.com/guide) asks for the same.`;

const PLAN = `Three pull requests, each of which can be reviewed on its own. The page only reads, so nothing waits on a migration except the first.

\`\`\`plan
{
  "title": "A page for refunds",
  "tasks": [
    { "title": "Keep each refund's attempts", "brief": "A table of attempts, written by \`settle.ts\` on every try. Done when a migration adds it and a test settles a refund twice." },
    { "title": "List refunds with their attempts", "brief": "\`GET /refunds\` with paging and the attempts of each. Done when the endpoint has tests for an empty page and a long one.", "after": [1] },
    { "title": "Show the refunds page", "brief": "A table under Payments that reads the endpoint. Done when support can find a refund by its order number.", "after": [2] }
  ]
}
\`\`\`

Support asked for the order number first, so the search is in the third.`;

const NOTICED = `Noted. I'll stay on the headings.

\`\`\`task
{ "title": "Keep emoji in imported headings", "brief": "The importer drops a heading that starts with an emoji, so its notes are filed under the one above. Done when a vault with such headings imports with all of them." }
\`\`\``;

const PLANNING: New[] = [
  { kind: "person", text: "Support wants to see every refund and its attempts. Break it into tasks." },
  read("src/settle.ts"), read("src/routes/payments.ts"),
  { kind: "text", text: PLAN },
];

const SETTLED: New[] = [
  { kind: "person", text: "Why do we retry refunds that have already settled?" },
  { kind: "text", text: "I'll look at where the retry is decided." },
  read("src/settle.ts"), read("src/retry.ts"), read("src/bank/client.ts"),
  ran("rg -n shouldRetry src", "src/retry.ts:12:export function shouldRetry(status, attempt) {\nsrc/settle.ts:41:  if (shouldRetry(refund.status, attempt)) {"),
  ran("npm test", "This is a chat: it reads and changes nothing. Use plain commands that only read.", "failed"),
  { kind: "subagent", title: "Find every place that settles a refund", agentType: "Explore", progress: "done", now: null, tokens: 37_249 },
  { ...read("src/settle.ts"), parent: 7 },
  { kind: "text", text: "Only `settle.ts` does.", parent: 7 },
  { kind: "text", text: ANSWER },
  { kind: "person", text: "Would that slow anything down?" },
  { kind: "tool", tool: "AskUserQuestion", progress: "done", output: "", input: {
    questions: [{ question: "Which of them matters to you?" }], answers: { "Which of them matters to you?": "The nightly run" },
  } },
  { kind: "text", text: "Not so that anybody would notice: one more read for each attempt, about 4 ms." },
];

const ASKS: New[] = [
  { kind: "person", text: "Look up what the ticket says about the empty invoice." },
  { kind: "text", text: "I can read it through the tracker's connection." },
];

const MADE: New[] = [
  { kind: "note", text: "Goes on from the chat “Why do we retry refunds that have already settled?”." },
  { kind: "person", text: "Do what we agreed." },
  { kind: "note", text: "Works in its own copy of the project, on a new branch from main." },
  read("src/settle.ts"),
  { kind: "tool", tool: "Edit", input: { file_path: "/home/dev/work/relay/src/settle.ts", old_string: "a", new_string: "b" }, progress: "done", output: "The file has been updated." },
  ran("npm test", "41 passed"), ran("git commit -am 'Read the refund before each attempt'", ""),
  { kind: "text", text: "Every attempt reads the refund first now, and a test settles one halfway. All 41 tests pass. The branch is `fix-refund-retry`." },
];

const permission: Ask = {
  id: "p1", item: null, tool: "mcp__tracker__get_issue", input: { key: "HAR-212" },
  reason: "This uses a connected service.", by: null, canAlways: true,
};
const question: Ask = {
  id: "q1", item: null, tool: "AskUserQuestion", reason: null, by: null, canAlways: false,
  input: { questions: [{ question: "Which page do you mean?", options: [
    { label: "Checkout", description: "Where the card is entered" }, { label: "Receipt", description: "What is shown after paying" },
  ] }] },
};

/** An issue the agent wants to file, and one it then wants to move. */
const FOOTER = { title: "The footer of an empty invoice covers its total", body: "An invoice without lines draws its footer over the total.\n\n**Seen in** `invoice.ts`, with a customer who has no orders.\n\nDone when:\n- the total can be read\n- a test draws an invoice without lines" };
const issues: Ask[] = [
  { id: "i1", item: null, tool: "mcp__cowork__create_issue", input: FOOTER, reason: "In the GitHub issues of this repository.", by: null, canAlways: false },
  { id: "i2", item: null, tool: "mcp__cowork__move_issue", input: { id: "212", title: "Say what is wrong with an empty invoice", state: "Closed" }, reason: "In the GitHub issues of this repository.", by: null, canAlways: false },
  { id: "i0", item: null, tool: "mcp__cowork__comment_on_issue", input: { id: "SHOP-15", title: "The pay button can be pressed twice", body: "The second press comes from the **timer** that brings the button back, not from the person.\n\nThe same timer is used on the refund page." }, reason: "On SHOP-15 at acme.atlassian.net, under your name.", by: null, canAlways: false },
];
/** What the tracker answers once it is allowed. */
const tracked = (tool: string, input: Record<string, unknown>) => {
  const at = (id: string) => ({ id, title: input.title, url: `https://github.com/harbor/shop/issues/${id}` });
  if (tool === issues[2].tool) return { commented: { id: input.id, title: input.title, url: `https://acme.atlassian.net/browse/${input.id}` } };
  return tool === issues[0].tool ? { created: at("231") } : { moved: at("212"), state: "closed" };
};

const plan: Ask = {
  id: "s1", item: null, tool: "mcp__cowork__start_sessions", reason: null, by: null, canAlways: false, about: "plan",
  input: {
    sessions: [
      { title: "Write invoices in the ledger's format", prompt: "In billing-api, write new invoices in the ledger's format (docs/ledger.md, version 2) beside the old one. Do not remove the old one.\n\nAnswer with the branch and what you could not cover.", task: true, project: "billing-api", runtime: "Codex", profile: null, model: null },
      { title: "Read both formats in the shop", prompt: "Find every place in the shop that reads an invoice, and say what each needs to read version 2 as well.", task: false, project: "harbor", runtime: "Claude Code", profile: "Everyday", model: "sonnet" },
      { title: "See what the nightly job reads", prompt: "Say which fields of an invoice the nightly job in deploy reads.", task: false, project: "deploy", machine: "build-server", runtime: "Claude Code", profile: null, model: null },
    ],
    tree: { live: 0, spent: 0, budget: 2_000_000 },
  },
};

interface Fake {
  head: Head;
  items: Item[];
  /** An item's last change, by its place. */
  revs: number[];
  rev: number;
  wake: Set<() => void>;
  timer?: ReturnType<typeof setTimeout>;
}

/** What the fake trackers hold open. */
const ISSUES: Record<string, Issue[]> = {
  atlas: [
    { id: "204", title: "Links to a renamed note break silently", url: "https://github.com/acme/atlas/issues/204" },
    { id: "201", title: "Importing a vault twice duplicates its tags", url: "https://github.com/acme/atlas/issues/201" },
  ],
};

const changed = (path: string, how: Changed["how"], added: number, removed: number, more: Partial<Changed> = {}): Changed =>
  ({ path, was: null, how, added, removed, binary: false, stamp: 1, ...more });
const CHANGED = [
  changed("src/refunds/retry.ts", "changed", 9, 4), changed("tests/refunds/retry.test.ts", "added", 8, 0),
  changed("docs/refunds.md", "renamed", 0, 0, { was: "docs/refund.md" }), changed("docs/flow.png", "changed", 0, 0, { binary: true }),
];
const FILES: Record<string, string> = {
  "src/refunds/retry.ts": `import { store } from "../store";
import { gateway } from "../gateway";
import type { Refund } from "./model";

/** How often a refund is tried before a person is told. */
const ATTEMPTS = 5;

const pause = (n: number) => new Promise((r) => setTimeout(r, 2 ** n * 1000));

export async function retry(refund: Refund): Promise<void> {
  for (let n = 1; n <= ATTEMPTS; n++) {
    // It may have settled while we waited, and paying twice is worse than late.
    const now = await store.read(refund.id);
    if (now.status === "settled") return;
    const sent = await gateway.refund(now.id, now.amount, { key: \`\${now.id}:\${now.version}\` });
    if (sent.ok) {
      await store.settle(now.id, sent.reference);
      return;
    }
    await pause(n);
  }
  await tell(refund, "It did not settle after five attempts.");
}
`,
  "src/refunds/model.ts": "export interface Refund {\n  id: string;\n  amount: number;\n}\n",
  "src/refunds/refund.css": ".refund {\n  color: #333;\n  margin: 0 8px;\n}\n",
  "src/store.ts": "export const store = open(\"refunds\");\n",
  "src/gateway.ts": "export const gateway = {\n  async refund(id: string, amount: number) {\n    return { ok: amount > 0, reference: id };\n  },\n};\n",
  "docs/refunds.md": "# Refunds\n\nA refund is tried **five times**, and then a person is told. See `src/refunds/retry.ts`.\n",
  "package.json": "{\n  \"name\": \"relay\",\n  \"private\": true\n}\n",
  "tests/refunds/retry.test.ts": "import { expect, it } from \"vitest\";\n",
};
const linesWith = (has: (line: string) => boolean) => Object.entries(FILES)
  .flatMap(([path, text]) => text.split("\n").map((l, i) => ({ path, line: i + 1, text: l.trim() })).filter((l) => has(l.text)));
const PATCHES: Record<string, string> = {
  "src/refunds/retry.ts": `@@ -1,6 +1,7 @@
 import { store } from "../store";
+import { gateway } from "../gateway";
 import type { Refund } from "./model";
 
 /** How often a refund is tried before a person is told. */
 const ATTEMPTS = 5;
 
@@ -18,11 +19,15 @@ export async function retry(refund: Refund): Promise<void> {
   for (let n = 1; n <= ATTEMPTS; n++) {
-    if (refund.status === "settled") return;
-    await gateway.refund(refund.id, refund.amount);
-    const after = await store.read(refund.id);
-    if (after.status === "settled") return;
+    // It may have settled while we waited, and paying twice is worse than late.
+    const now = await store.read(refund.id);
+    if (now.status === "settled") return;
+    const sent = await gateway.refund(now.id, now.amount, { key: \`\${now.id}:\${now.version}\` });
+    if (sent.ok) {
+      await store.settle(now.id, sent.reference);
+      return;
+    }
     await pause(n);
   }
   await tell(refund, "It did not settle after five attempts.");
 }
`,
  "tests/refunds/retry.test.ts": `@@ -0,0 +1,8 @@
+import { expect, it } from "vitest";
+import { retry } from "../../src/refunds/retry";
+import { settledMeanwhile, sent } from "./doubles";
+
+it("does not send a refund that settled meanwhile", async () => {
+  await retry(settledMeanwhile());
+  expect(sent()).toEqual([]);
+});
`,
};

/** The machines of the example, and the one session that is on both. */
export const HERE = { id: "d00d".padEnd(64, "f"), name: "workstation" };
export const SERVER = { id: "5e7a0c".padEnd(64, "0"), name: "build-server" };
const LEAD = { session: "lead", title: "Rename a customer everywhere" };
const FAR = { id: "far", title: "Find “customer” in deploy" };

/** One here, as `read_agents` has it. */
function shownAs(head: Head, items: Item[]): Agent {
  const last = [...items].reverse().find((i): i is Of<"tool"> => i.kind === "tool");
  const ask = head.asks[0];
  const about = (input: Record<string, unknown>) => subject(input, head.cwd) || null;
  return {
    session: head.session, title: head.title, parent: head.parent ?? null, machine: null, away: false, project: head.workspaceId, task: !!head.task, state: head.state,
    runtime: head.runtime, model: head.runtime === "Codex" ? "gpt-5.2-codex" : "claude-sonnet-5-6",
    step: ask ? { activity: null, tool: ask.tool, about: about(ask.input) }
      : !head.busy ? null
      : { activity: head.activity, tool: last && head.activity !== "sessions" ? last.tool : null, about: last ? about(last.input) : null },
    workedMs: (Date.now() - head.startedMs) * 0.7, spent: head.spent ?? 0,
    subagents: items.flatMap((i) => (i.kind === "subagent"
      ? [{ id: i.id, within: i.parent ?? null, title: i.title, agentType: i.agentType, progress: i.progress, now: i.now, tokens: i.tokens }] : [])) as Agent["subagents"],
  };
}

const distantly = (d: FarOne): Agent => ({
  session: d.session, title: d.title, parent: d.parent, machine: d.machine, away: d.away, project: d.project, task: d.task, state: d.state, runtime: "Claude Code",
  model: "claude-sonnet-5-6", step: d.state === "working" ? { activity: null, tool: "Grep", about: "customer_" } : null, workedMs: 11 * MIN, spent: d.spent, subagents: [],
});

/** With `?pool`: a session that has given out five things. */
const POOL = "pool";
const poolOf = (): Pool => {
  const pull = (number: number, more: Partial<Pull> = {}): Pull =>
    ({ number, url: `https://github.com/acme/harbor/pull/${number}`, state: "OPEN", checks: { kind: "running", done: 1, total: 3 }, failed: [], conflicts: false, ...more });
  const one = (n: number, title: string, more: Partial<PoolTask>): PoolTask => ({ n, title, brief: `${title}. Done when a test shows it.`, stage: "started", ...more });
  return {
    session: POOL,
    tasks: [
      one(1, "Say what is wrong with an empty invoice", { stage: "done", session: "p1", pull: pull(311, { state: "MERGED" }), branch: "empty-invoice",
        report: { changed: "An invoice without lines now says that it is empty, instead of a blank page.", checked: "A new test draws one, and all 214 tests pass. It was looked at in the browser in both themes.",
          pictures: ["Before", "After"].map((about) => ({ about, file: { id: about, name: `${about}.svg`, path: "", size: 900, image: true } })) } }),
      one(2, "Remember the address between orders", { session: "p2", branch: "remember-address", copy: "/home/dev/work/harbor-tasks/remember-address" }),
      one(3, "Send the receipt again on request", { session: "p3", branch: "send-again", copy: "/home/dev/work/harbor-tasks/send-again" }),
      one(4, "Prices with a comma where that is usual", { session: "p4", branch: "comma-prices", copy: "/home/dev/work/harbor-tasks/comma-prices", pull: pull(312) }),
      one(5, "Take the old checkout out", { stage: "ready", after: [2, 4] }),
      one(6, "Say how many are left in stock", { stage: "done", accepted: true, pull: pull(309, { state: "MERGED" }), report: { changed: "A product page says how many are left when it is fewer than ten.", checked: "Tests, and the page in the browser." } }),
    ],
    questions: [
      { n: 1, task: 3, from: "p3", text: "May a receipt go to another address than the one of the order?", options: ["Only to the same one", "To any, once confirmed"], dear: true, askedMs: Date.now() - 9 * MIN,
        chose: "Only to the same one", why: "It gives nobody a way to have somebody else's receipt." },
      { n: 2, task: 2, from: "p2", text: "How long is an address remembered?", options: ["30 days", "For ever"], chose: "30 days", why: "The privacy page says so of everything else.", askedMs: Date.now() - 21 * MIN },
      { n: 3, task: 1, from: "p1", text: "Is an invoice without lines ever sent to a customer?", askedMs: Date.now() - 70 * MIN, closed: { person: false, how: "Never: `send.ts` refuses it.", atMs: Date.now() - 64 * MIN } },
    ],
  };
};
function poolRun(pool: Pool, add: (title: string, workspace: string, minutes: number, items: New[], more: Partial<Head>) => unknown, task: (title: string, branch: string) => string): void {
  add("Everything for the shop this week", "harbor", 74, [
    { kind: "person", text: "An empty invoice shows a blank page. The address should be remembered. People ask for the receipt again. Prices in Germany want a comma. And the old checkout can go once that is done." },
    { kind: "text", text: "Five tasks. The old checkout goes last, because two of the others still change it. The rest does not touch the same places and has begun.\n\nOne thing is unclear, and is in the list: where a receipt may be sent." },
    { kind: "person", text: "Also say how many are left in stock." },
    { kind: "text", text: "Added as the sixth. It starts at once." },
  ], { session: POOL, mode: "edits", spent: 96_000 });
  const at = (tool: string, input: Record<string, unknown>): New => ({ kind: "tool", tool, input, progress: "running", output: null });
  const busy = { state: "working", busy: true, activity: "thinking" } as const;
  const child = (n: number, items: New[], more: Partial<Head>) => {
    const t = pool.tasks[n - 1];
    add(t.title, "harbor", 60 - n * 9, [{ kind: "person", text: t.brief, from: { session: POOL, title: "Everything for the shop this week" } }, ...items], { session: t.session!, parent: POOL, task: task(t.title, t.branch!), spent: 40_000 + n * 23_000, ...more });
  };
  child(1, [], { state: "done" });
  child(2, [{ kind: "subagent", title: "Find where the address is read", agentType: "Explore", progress: "running", now: "Reading src/checkout/Address.tsx", tokens: 12_000 }, at("Edit", { file_path: "src/checkout/address.ts" })], busy);
  child(3, [at("Bash", { command: "npx vitest run tests/receipt" })], busy);
  child(4, [{ kind: "text", text: "Prices follow the country now, in the list and at the checkout.\n\n![Before](/tmp/before.svg) ![After](/tmp/after.svg)\n\nThree ways to write a discount. Which one?\n\n![Three ways to write a discount](/tmp/discounts.html)\n\n![How the total counts up](/tmp/total.mp4)" }], { state: "done" });
}

const drawn = (price: string, note: string) => `<svg xmlns="http://www.w3.org/2000/svg" width="640" height="360"><rect width="640" height="360" fill="#f4f1ea"/><rect x="40" y="40" width="240" height="280" rx="16" fill="#d9cfbd"/><text x="320" y="110" font-family="sans-serif" font-size="30" fill="#2b2620">Linen shirt</text><text x="320" y="180" font-family="sans-serif" font-size="46" font-weight="700" fill="#2b2620">${price}</text><text x="320" y="225" font-family="sans-serif" font-size="18" fill="#7a6f60">${note}</text></svg>`;
const before = drawn("1,249.00 €", "Shown to everybody"), after = drawn("1.249,00 €", "In Germany");
/** What the agents show, by its path. The page tries to get out, which it cannot. */
const SHOWN: Record<string, [kind: string, body: string]> = {
  "/tmp/before.svg": ["image/svg+xml", before], "/tmp/after.svg": ["image/svg+xml", after],
  "/tmp/discounts.html": ["text/html", `<!doctype html><title>Discounts</title><style>body{margin:0;padding:24px;font:16px system-ui;display:flex;gap:14px;flex-wrap:wrap}button{flex:1;min-width:150px;padding:18px;border:1px solid #ccc;border-radius:12px;background:#fff;font:inherit;text-align:left}button.on{border-color:#1b4fd0;background:#eef3ff}b{display:block;font-size:22px}s{color:#999}</style>
<button><b>-20%</b><s>1.249 €</s> 999 €</button><button><b>999 €</b>instead of 1.249 €</button><button><b>250 € off</b>until Sunday</button><p id="net" style="flex-basis:100%;margin:0;color:#777"></p>
<script>document.querySelectorAll("button").forEach(b=>b.onclick=()=>{document.querySelectorAll("button").forEach(o=>o.className="");b.className="on"});
const say=t=>net.textContent+=t+" ";fetch("https://example.com").then(()=>say("Reached the network!"),()=>say("No network."));try{say(parent.document.title)}catch{say("No window around it.")}try{localStorage.x=1;say("Storage!")}catch{say("No storage.")}</script>`],
};

/** With `?busy`: a run of twenty agents on two machines. */
const BUSY = "busy";
function busyRun(add: (title: string, workspace: string, minutes: number, items: New[], more: Partial<Head>) => unknown): void {
  const at = (tool: string, input: Record<string, unknown>): New => ({ kind: "tool", tool, input, progress: "running", output: null });
  const busy = { state: "working", busy: true, activity: "thinking" } as const;
  add("Take payments in euros everywhere", "billing-api", 52, [], { ...busy, activity: "sessions", session: BUSY, spent: 310_000 });
  const one = (id: string, parent: string, title: string, workspace: string, items: New[], more: Partial<Head> = busy) =>
    add(title, workspace, 40, items, { session: id, parent, spent: 60_000 + 37_000 * title.length, ...more });
  one("b1", BUSY, "Store the currency with each amount", "billing-api", [at("Edit", { file_path: "src/ledger/amount.ts" })], { ...busy, runtime: "Codex" });
  one("b2", "b1", "Every place that adds two amounts", "billing-api", [at("Grep", { pattern: "amount +" })]);
  one("b3", "b1", "Migrate the amounts that are stored", "billing-api", [], { state: "waitingInput", busy: true, asks: [{ ...permission, id: "b3", tool: "Bash", input: { command: "npm run migrate -- --env staging" } }] });
  one("b4", BUSY, "Show euros at the checkout", "harbor", [
    { kind: "subagent", title: "Find where prices are drawn", agentType: "Explore", progress: "running", now: "Reading src/checkout/Total.tsx", tokens: 31_000 },
    { kind: "subagent", title: "Read how the shop rounds", agentType: "Explore", progress: "done", now: null, tokens: 18_000 },
    at("Bash", { command: "npx vitest run tests/checkout" }),
  ]);
  one("b5", "b4", "Prices on the receipt", "harbor", [at("Read", { file_path: "src/receipt/print.ts" })]);
  one("b6", "b4", "Prices in the emails", "harbor", [], { state: "done" });
  one("b7", BUSY, "Send euros to the bank", "relay", [at("Read", { file_path: "src/bank/client.ts" })]);
  one("b8", "b7", "What the bank refuses", "relay", [at("WebFetch", { url: "https://bank.example/docs/errors" })], { ...busy, runtime: "Codex" });
  one("b9", BUSY, "Exchange rates for the reports", "data-pipeline", [], { state: "error" });
  one("b10", BUSY, "Say it in the handbook", "handbook", [], { state: "done" });
}

const there = (): Agent[] => ([
  ["t1", BUSY, "Take euros on the build server", "working", "Bash", "docker compose up payments"],
  ["t2", "t1", "Certificates for the euro endpoint", "waitingInput", "Bash", "certbot renew --dry-run"],
  ["t3", "t1", "Load test with both currencies", "working", "Bash", "k6 run tests/load/euros.js"],
  ["t4", "t3", "Make the orders for it", "working", "Write", "tests/load/orders.json"],
  ["t5", "t3", "Watch the queue while it runs", "working", "Read", "logs/queue.log"],
  ["t6", "t1", "Alerts when a rate is old", "done", null, null],
  ["t7", "t1", "Dashboards by currency", "working", "Edit", "grafana/payments.json"],
] as const).map(([session, parent, title, state, tool, about], i): Agent => ({
  session, parent, title, state, machine: SERVER, away: false, project: "deploy", task: i % 2 === 0, runtime: i % 3 === 1 ? "Codex" : "Claude Code",
  model: i % 3 === 1 ? "gpt-5.2-codex" : "claude-sonnet-5-6", step: tool && { activity: null, tool, about }, workedMs: (3 + i * 4) * MIN, spent: 90_000 + i * 41_000, subagents: [],
}));

const said = (): Letter[] => ([
  ["b7", "Send euros to the bank", "b1", "Store the currency with each amount", "Which field has the currency? The bank wants ISO 4217, in capitals."],
  ["b1", "Store the currency with each amount", "b7", "Send euros to the bank", "`amount.currency`, always ISO 4217 in capitals. It is never empty after the migration."],
  ["t1", "Take euros on the build server", BUSY, "Take payments in euros everywhere", "The endpoint is up. The load test starts once the certificate is renewed, which needs a person."],
] as const).map(([from, fromTitle, to, toTitle, text], i) => ({ id: `s${i}`, root: BUSY, from, fromTitle, to, toTitle, text, atMs: Date.now() - (20 - i * 7) * MIN }));

export function fakeChats(tell: (event: string, data: unknown) => void, empty: boolean, server = false, busy = false, left = false, elsewhere = false, pooled = false, spent = false) {
  const all = new Map<string, Fake>();
  const tasks = new Map<string, Task & { standing: Standing }>();
  const recipes = new Map<string, Recipe>();
  const roles = { lead: "opus", review: "opus", hard: "opus", code: "sonnet", gather: "haiku" };
  const rules = new Map<string, Rules>();
  const reviews = new Map<string, Review[]>(empty ? [] : [["relay", [
    { name: "Correctness", aim: "Behaviour that is wrong: a case that is not handled, a race, an error that is swallowed." },
    { name: "Money", aim: "What could pay twice, or not at all." },
    { name: "Tests", aim: "Behaviour this adds that no test would notice breaking." },
  ]]]);
  const profiles: Profile[] = [];
  const defaults: Record<string, string> = {};
  let profileIds = 0;
  const readProfiles = () => ({
    profiles: profiles.map((p) => ({ ...p })),
    defaults: { ...defaults },
    runtimes: [
      { id: "claude", name: "Claude Code", key: "ANTHROPIC_API_KEY", elsewhere: ["CLAUDE_CONFIG_DIR"] },
      { id: "codex", name: "Codex", key: "OPENAI_API_KEY", elsewhere: ["CODEX_HOME"] },
    ],
  });
  const goals = new Map<string, Goal>();
  const GB = 1024 ** 3;
  const machine: MachineState = {
    limits: { byMachine: true, changing: 3, reading: 4, memory: 75, containerMemory: 4, containerCpus: 2, treeDepth: 2, treeAgents: 4, treeTokens: 2, treeMessages: 20 },
    atWork: empty ? { changing: 0, reading: 0, waiting: 0 } : { changing: 3, reading: 1, waiting: 1 },
    ceiling: true, memoryTotal: 32 * GB, memoryLeft: 19 * GB,
    strained: false, hold: spent ? { out: true, until: Date.now() + 95 * MIN } : null,
  };
  const runs: RunsOfSession[] = !pooled ? [] : [
    { session: POOL, items: [{ id: "4100", what: "agent", name: "claude", memory: 0.5 * GB, cpu: 0, ports: [], sinceMs: Date.now() - 51 * MIN }] },
    { session: "p2", folder: { path: "/home/dev/work/harbor-tasks/remember-address", bytes: 1.3 * GB }, items: [
      { id: "4210", what: "agent", name: "claude", memory: 0.6 * GB, cpu: 24, ports: [], sinceMs: Date.now() - 29 * MIN },
      { id: "4260", what: "command", name: "npm run dev", memory: 0.4 * GB, cpu: 35, ports: [5174], sinceMs: Date.now() - 12 * MIN },
      { id: "c41", what: "container", name: "remember-address-db-1", image: "postgres:17", memory: 0.1 * GB, cpu: 2, ports: [5433], sinceMs: Date.now() - 25 * MIN },
    ] },
    { session: "p3", folder: { path: "/home/dev/work/harbor-tasks/send-again", bytes: 1.2 * GB }, items: [{ id: "4310", what: "agent", name: "claude", memory: 0.5 * GB, cpu: 0, ports: [], sinceMs: Date.now() - 20 * MIN }] },
    { session: "p4", folder: { path: "/home/dev/work/harbor-tasks/comma-prices", bytes: null }, items: [{ id: "4410", what: "command", name: "npm test -- --watch", memory: 0.7 * GB, cpu: 180, ports: [], sinceMs: Date.now() - 4 * MIN }] },
    { session: "gone", items: [{ id: "3900", what: "command", name: "python3 -m http.server 8000", memory: 0.02 * GB, cpu: 0, ports: [8000], sinceMs: Date.now() - 300 * MIN }] },
  ];
  const addGoal = (title: string, workspaceId: string, chat: string | null, ids: string[], summary: string | null = null): Goal => {
    const goal = { id: `goal${goals.size}`, title, workspaceId, chat, createdMs: Date.now(), tasks: ids, summary };
    goals.set(goal.id, goal);
    for (const id of ids) tasks.get(id)!.goal = goal.id;
    return goal;
  };
  const addTask = (title: string, workspaceId: string, minutes: number, branch: string, commits: number, uncommitted: number, more: Partial<Task> = {}): string => {
    const id = `task${tasks.size}`;
    const copy = { project: `/home/dev/work/${workspaceId}`, path: `/home/dev/work/${workspaceId}-tasks/${branch}`, branch, base: "refs/remotes/origin/main" };
    const standing = { here: !more.doneMs, branch, commits, uncommitted };
    tasks.set(id, { id, title, workspaceId, startedMs: Date.now() - minutes * MIN, doneMs: null, chat: null, copy, standing, ...more });
    return id;
  };
  const queues: Queue[] = [];
  type Whole = { key: string; title: string; url: string } | undefined;
  const gather = (id: string, ws: string, item: Whole) => {
    if (!item) return;
    const { key, title, url } = item;
    const had = [...goals.values()].find((g) => g.item?.url === url);
    if (had) { had.tasks.push(id); tasks.get(id)!.goal = had.id; }
    else addGoal(title, ws, null, [id]).item = { site: new URL(url).host, key, url };
  };
  /** Begin what there is room for, and what nothing blocks. */
  const advance = () => {
    for (const q of queues.filter((q) => !q.held)) {
      const all = q.tasks.map((t) => tasks.get(t)!);
      let room = q.atOnce - all.filter((t) => !t.planned && !t.doneMs && !t.pull).length;
      for (const t of all) if (t.planned && !t.planned.blockers?.length && room-- > 0) methods.start_planned({ task: t.id, text: null });
    }
    tell("sessions://changed", null);
  };
  const add = (title: string, workspaceId: string | null, minutes: number, items: New[], more: Partial<Head> = {}): Fake => {
    const session = more.session ?? `chat${all.size}`;
    const fake: Fake = {
      head: {
        session, title, workspaceId, cwd: `/home/dev/work/${workspaceId ?? "nowhere"}`, startedMs: Date.now() - minutes * MIN,
        state: "done", busy: false, activity: null, stopping: false, asks: [], queue: [], held: false,
        runtime: "Claude Code", mode: more.task ? "edits" : "reads", ...more,
      },
      items: items.map((item, id) => ({ ...item, id }) as Item), revs: items.map((_, i) => i + 1), rev: items.length + 1, wake: new Set(),
    };
    all.set(session, fake);
    return fake;
  };
  const distant: FarOne[] = [];
  const pools = new Map<string, Pool>();
  if (server) {
    const words = "List every script and variable named after a customer. Answer with the list and what each would break.";
    add(FAR.title, "deploy", 14, [
      { kind: "person", text: words, from: { ...LEAD, machine: HERE } }, read("deploy/tenants.sh"),
    ], { session: FAR.id, parent: LEAD.session, parentOn: HERE, spent: 212_000, state: "working", busy: true, activity: "thinking" });
  }
  if (!empty) {
    add("Read the refund again before each attempt", "relay", 20, MADE, { task: addTask("Read the refund again before each attempt", "relay", 20, "fix-refund-retry", 2, 1) });
    add("Round invoices the way the ledger does", "billing-api", 4000, [{ kind: "person", text: "Round invoices the way the ledger does" }, { kind: "text", text: "It is merged." }],
      { task: addTask("Round invoices the way the ledger does", "billing-api", 4000, "ledger-rounding", 4, 0, { doneMs: Date.now() - 900 * MIN }) });
    add("Why do we retry refunds that have already settled?", "relay", 35, SETTLED);
    add("A page for refunds", "relay", 12, PLANNING);
    const pull = (number: number, more: Partial<Pull> = {}): Pull =>
      ({ number, url: `https://github.com/acme/atlas/pull/${number}`, state: "OPEN", checks: { kind: "passed", total: 3 }, failed: [], conflicts: false, ...more });
    const index = addTask("Index notes by their headings", "atlas", 90, "index-headings", 3, 0, {
      pull: pull(212),
      issue: { id: "198", title: "Search finds nothing under a deep heading", url: "https://github.com/acme/atlas/issues/198" },
      helpers: [{ agent: 2, copy: { path: "/home/dev/work/atlas-tasks/index-headings-agent-2", branch: "index-headings-agent-2" } }],
    });
    add("Index notes by their headings", "atlas", 90, [
      ...MADE,
      { kind: "merge", agent: 2, files: ["tests/headings.test.ts", "tests/fixtures/deep.md"], commit: "4f1c2a9e", conflict: null, settled: null },
      { kind: "merge", agent: 2, files: ["src/index.ts"], commit: null, settled: null,
        conflict: "src/index.ts\n  const key = heading.text\n<<<<<<< index-headings\n    .trim().toLowerCase();\n=======\n    .normalize(\"NFC\").trim();\n>>>>>>> index-headings-agent-2\n  return key;" },
      { kind: "person", text: "Make a task: the importer drops headings that start with an emoji." },
      { kind: "text", text: NOTICED },
      { kind: "merge", agent: 2, files: ["src/index.ts"], commit: "9b07d31c", conflict: null,
        settled: "--- a/src/index.ts\n+++ b/src/index.ts\n@@ -12,3 +12,3 @@\n   const key = heading.text\n-    .trim().toLowerCase();\n+    .normalize(\"NFC\").trim().toLowerCase();\n   return key;" },
    ], { task: index });
    const shown = addTask("Show which heading a result is under", "atlas", 30, "show-heading", 0, 0, {
      planned: { brief: "Under each search result, the path of headings it was found under. Done when a deep result shows all of them and the list stays one line.", after: [index] },
      issue: { id: "215", title: "Show which heading a result is under", url: "https://github.com/acme/atlas/issues/215" },
    });
    const jump = addTask("Jump to the heading from a result", "atlas", 30, "jump-heading", 0, 0, {
      planned: { brief: "Opening a result scrolls the note to its heading. Done when it works for a heading that appears twice." },
      issue: { id: "216", title: "Jump to the heading from a result", url: "https://github.com/acme/atlas/issues/216" },
    });
    addGoal("Search by headings", "atlas", null, [index, shown, jump],
      "Headings are indexed by their whole path, not their text alone, because the same title repeats across notes. Results stay one line; the path is cut from the left. Fuzzy matching was ruled out for now.");
    add("Write tests for nested headings", "atlas", 60, [
      { kind: "note", text: "Agent 2 on “Index notes by their headings”, in a copy of its own." },
      { kind: "person", text: "Write tests for nested headings" },
      { kind: "text", text: "Added six cases, deepest first. They pass." },
      { kind: "note", text: "Brought into the task's branch." },
    ], { task: index, agent: 2 });
    add("Keep the order of imported notes", "atlas", 140, MADE, {
      task: addTask("Keep the order of imported notes", "atlas", 140, "keep-import-order", 2, 0, {
        pull: pull(208, { checks: { kind: "failed", failed: 1, total: 3 }, failed: ["test (macos)"] }),
        waiting: { text: "Checks failed on #208: test (macos).", action: "Fix it", ask: "The checks of pull request #208 failed: test (macos). Fix it here, commit, and push." },
      }),
    });
    add("Look up what the ticket says about the empty invoice", "harbor", 6, ASKS, { state: "waitingInput", busy: true, asks: [permission] });
    // One that started two others, in its own project and in another, and asks for more.
    const lead = add(LEAD.title, "relay", 15, [
      { kind: "person", text: "A customer is called an account from now on. What would that take in every project?" },
      { kind: "text", text: "Each project can be looked at by itself, so I propose a session for each." },
      { kind: "tool", tool: "mcp__cowork__start_sessions", input: {}, progress: "done", output: "" },
      { kind: "tool", tool: "mcp__cowork__send_message", input: { text: "Leave the archived invoices out: nothing reads them any more." }, progress: "done", output: "" },
      { kind: "tool", tool: "mcp__cowork__wait_for_sessions", input: {}, progress: "running", output: null },
    ], { state: "working", busy: true, activity: "sessions", spent: 41_000, session: LEAD.session });
    const from = LEAD;
    const near = add("Find “customer” in the relay", "relay", 14, [
      { kind: "person", text: "List every type, table and endpoint named after a customer. Answer with the list and what each would break.", from },
      read("src/bank/client.ts"), { kind: "text", text: "Eleven names in four files. Two of them are endpoints the bank calls." },
    ], { parent: from.session, spent: 86_400 });
    const far = add("Find “customer” in billing", "billing-api", 14, [
      { kind: "person", text: "List every type, table and endpoint named after a customer. Answer with the list and what each would break.", from },
      read("src/invoice.ts"),
    ], { parent: from.session, spent: 1_240_000, runtime: "Codex", state: "working", busy: true, activity: "thinking",
      unread: ["m1"], queue: [{ id: "m1", text: "Leave the archived invoices out: nothing reads them any more.", from }] });
    const wrote = lead.items[3];
    if (wrote.kind === "tool") wrote.output = JSON.stringify({ id: "m1", to: far.head.session, title: far.head.title, arrives: "when it is done with what it is at" });
    const start = lead.items[2];
    if (start.kind === "tool") {
      const started = [near, far].map(({ head }) => ({ id: head.session, title: head.title, project: head.workspaceId as string }));
      start.output = JSON.stringify({ started: [...started, { ...FAR, project: "deploy", machine: SERVER.name }] });
    }
    lead.items.splice(4, 0, { id: 4, kind: "tool", tool: "mcp__cowork__send_message", input: { text: "Leave the old scripts out too." }, progress: "done",
      output: JSON.stringify({ id: "m2", to: FAR.id, title: FAR.title, machine: SERVER.name, arrives: "when it is done with what it is at" }) });
    lead.items[5] = { ...lead.items[5], id: 5 };
    lead.revs.push(lead.rev++);
    distant.push({ session: FAR.id, machine: SERVER, title: FAR.title, project: "deploy", task: false, startedMs: Date.now() - 14 * MIN, state: "working",
      parent: lead.head.session, spent: 212_000, unread: ["m2"], away: false });
    add("Move the invoices to the new ledger", "harbor", 5, [
      { kind: "person", text: "Move the invoices to the new ledger, in the shop and in billing." },
      { kind: "text", text: "The two sides do not depend on each other once the format is fixed, which it is." },
    ], { state: "waitingInput", busy: true, asks: [plan] });
    const agree = add("Agree on one date format", "atlas", 8, [
      { kind: "person", text: "The importer and the search write dates differently. Have them settle on one." },
      { kind: "text", text: "The importer's side answered, and has another question about time zones." },
    ], { state: "waitingInput", busy: true });
    const importer = add("The importer's dates", "atlas", 7, [
      { kind: "person", text: "Which date format does the importer write, and what depends on it?", from: { session: agree.head.session, title: agree.head.title } },
      { kind: "text", text: "It writes local time without a zone. The export reads it back." },
    ], { parent: agree.head.session, spent: 52_000 });
    agree.head = { ...agree.head, asks: [{
      id: "t1", item: null, tool: "mcp__cowork__send_message", by: null, canAlways: false, about: "messages",
      reason: "They have sent each other 20 messages since you last wrote to one of them. Letting them go on allows as many again.",
      input: { to: importer.head.session, text: "Then write UTC with a Z, and keep reading the old form. Does the export need a change for that?" },
    }] };
    if (busy) busyRun(add);
    if (pooled) {
      const pool = poolOf();
      pools.set(POOL, pool);
      poolRun(pool, add, (title, branch) => addTask(title, "harbor", 50, branch, 2, 0));
    }
    add("What broke last night?", null, 300, [
      { kind: "person", text: "What broke last night?" }, { kind: "failure", text: "You've hit your session limit. It resets at 3 am." },
    ], { state: "error", held: true, queue: [{ id: "w1", text: "And who was told?" }] });
  }

  const changed = (f: Fake, change: Partial<Head> = {}) => {
    const before = f.head.state;
    f.head = { ...f.head, ...change };
    f.rev++;
    for (const wake of f.wake) wake();
    f.wake.clear();
    if (before !== f.head.state) tell("session://state", { session: f.head.session, state: f.head.state });
  };
  const put = (f: Fake, item: New, id = f.items.length): number => {
    f.items[id] = { ...item, id } as Item;
    f.revs[id] = f.rev + 1;
    changed(f);
    return id;
  };
  const rest = (f: Fake, change: Partial<Head>) => {
    clearTimeout(f.timer);
    changed(f, { busy: false, stopping: false, activity: null, asks: [], ...change });
    const [next, ...queue] = f.head.queue;
    if (next && !f.head.held) {
      changed(f, { queue });
      begin(f, next.text);
    }
  };
  const write = (f: Fake, text: string) => {
    const id = put(f, { kind: "text", text: "" });
    let at = 0;
    changed(f, { activity: "writing" });
    const more = () => {
      at += 9;
      put(f, { kind: "text", text: text.slice(0, at) }, id);
      if (at < text.length) f.timer = setTimeout(more, 30);
      else rest(f, { state: "done" });
    };
    f.timer = setTimeout(more, 30);
  };
  const begin = (f: Fake, text: string, first: Head["activity"] = "thinking", files: Attached[] = [], from?: Sender) => {
    const task = tasks.get(f.head.task ?? "");
    if (task) Object.assign(task, { doneMs: null, waiting: null });
    put(f, { kind: "person", text, files, from });
    changed(f, { state: "working", busy: true, activity: first, held: false });
    f.timer = setTimeout(() => {
      if (/ask/i.test(text)) changed(f, { state: "waitingInput", activity: null, asks: [question, permission] });
      else if (/file an issue/i.test(text)) changed(f, { state: "waitingInput", activity: null, asks: issues });
      else write(f, /long/i.test(text) ? Array(12).fill(ANSWER).join("\n\n") : /make a task/i.test(text) ? NOTICED : /plan|tasks/i.test(text) && !f.head.task ? PLAN : ANSWER);
    }, 900);
  };

  const get = (session: unknown): Fake => {
    const fake = all.get(String(session));
    if (!fake) throw { code: "no-session", message: "no-session" };
    return fake;
  };
  const take = (f: Fake, id: unknown) => {
    const waiting = f.head.queue.find((q) => q.id === id);
    if (!waiting) throw { code: "failed", message: "it has been sent already" };
    changed(f, { queue: f.head.queue.filter((q) => q !== waiting), unread: f.head.unread?.filter((m) => m !== id) });
    return waiting;
  };
  const talk = (n: number, title: string, workspaceId: string | null, minutes: number, more: Partial<TalkOne>, said: New[]): TalkOne & { said: New[] } => ({
    session: `t${n}`, title, workspaceId, cwd: "", startedMs: Date.now() - (minutes + 20) * MIN, state: "done", machine: "travel-laptop", lastMs: Date.now() - minutes * MIN, onTask: false, ...more, said,
  });
  const talks = elsewhere ? [
    talk(1, "Why refunds are sent twice", "relay", 95, {}, [{ kind: "person", text: "Support says some refunds are sent twice. Why?" }, read("src/settle.ts"), { kind: "text", text: ANSWER }]),
    talk(2, "Round prices the same everywhere", "harbor", 3, { state: "working", onTask: true }, [
      { kind: "person", text: "Prices are rounded in three places, and not the same. Make it one." }, read("src/price.ts"), { kind: "text", text: "Two of them round half up and one to even. I keep the rule of the invoice." },
    ]),
    talk(3, "Name the next release", null, 60 * 30, {}, [{ kind: "person", text: "Give me ten names for a release about search." }, { kind: "text", text: "Lantern, Compass, Lodestar, Beacon, Index, Finder, Trail, Atlas, Signpost, Thread." }]),
  ] : [];
  const attached = new Map<string, { file: Attached; data: string }>();
  const named = (ids: unknown) => ((ids ?? []) as string[]).map((id) => attached.get(id)!.file);
  let always: boolean | null = null;
  let recorded = true;
  const older: Older[] = left ? [
    { session: "o1", title: "Why does the search miss the last note", workspaceId: "atlas", cwd: "/home/dev/work/atlas", atMs: Date.now() - 3 * 3_600_000 },
    { session: "o2", title: "Try the new linter", workspaceId: null, cwd: "/home/dev/work/scratch", atMs: Date.now() - 9 * 86_400_000 },
  ] : [];
  const notes: { of: string; job: string; state: NonNullable<NoteOf["last"]>["state"]; upto: number }[] = [];
  /** A note is of the task, whichever of its agents it is asked for beside. */
  const noteSubject = (session: string) => get(session).head.task ?? session;
  const noteOf = (session: string): NoteOf => {
    const { head, items } = get(session);
    const last = notes.filter((n) => n.of === noteSubject(session)).pop();
    return {
      not: head.workspaceId ? null : "There is no project whose memory it would go to.", always,
      fresh: items.slice(last?.upto ?? 0).some((i) => i.kind === "text"),
      last: last ? { job: last.job, state: last.state, path: last.state === "done" ? "/notes/a.md" : null, error: null } : null,
    };
  };
  const talked: Letter[] = [];
  const letter = (from: string, to: string, text: string) => {
    const name = (id: string) => all.get(id)!.head.title;
    talked.push({ id: `l${talked.length}`, root: POOL, from, fromTitle: name(from), to, toTitle: name(to), text, atMs: Date.now() });
  };
  if (pooled) letter("p2", POOL, "The address is read in two places. I make it one.");
  const poolAs = (pool: Pool): Pool => ({
    ...pool,
    tasks: pool.tasks.map((t) => {
      const state = t.session ? all.get(t.session)?.head.state : undefined;
      return { ...t, state, until: machine.hold && (t.stage === "ready" || (t.stage === "started" && state !== "waitingInput")) ? machine.hold.until : undefined };
    }),
  });
  const poolMethods: typeof methods = !pooled ? {} : {
    list_pools: () => [...pools.values()].map(poolAs),
    begin_session({ workspaceId, text, files }) {
      const f = add(String(text).split("\n")[0], (workspaceId as string) || null, 0, [], { mode: "edits" });
      pools.set(f.head.session, { session: f.head.session, tasks: [], questions: [] });
      begin(f, String(text), "thinking", named(files));
      tell("sessions://changed", null);
      return f.head;
    },
    answer_question({ session, n, answer }) {
      const pool = pools.get(String(session))!;
      const q = pool.questions.find((q) => q.n === n)!;
      pools.set(pool.session, { ...pool, questions: pool.questions.map((o) => (o === q ? { ...q, closed: { person: true, how: String(answer ?? q.chose), atMs: Date.now() } } : o)) });
      if (answer && all.has(q.from)) letter(POOL, q.from, `The answer is: ${String(answer)}`);
      tell("sessions://changed", null);
    },
    accept_task({ session, n }) {
      const pool = pools.get(String(session))!;
      pools.set(pool.session, { ...pool, tasks: pool.tasks.map((t) => (t.n === n ? { ...t, accepted: true } : t)) });
      tell("sessions://changed", null);
    },
  };
  const methods: Record<string, (p: Record<string, unknown>) => unknown> = {
    list_conversations: () => [...all.values()].map(({ head }): Listed => head),
    read_agents: (): Working => ({
      agents: [...all.values()].map(({ head, items }) => shownAs(head, items)).concat(busy ? there() : [], distant.map(distantly))
        .filter((a, _, every) => a.state === "working" || a.state === "waitingInput" || a.parent || every.some((b) => b.parent === a.session)),
      messages: busy ? said() : pooled ? talked : empty ? [] : [
        { id: "m1", root: LEAD.session, from: LEAD.session, fromTitle: LEAD.title, to: [...all.values()].find((f) => f.head.title === "Find “customer” in billing")!.head.session, toTitle: "Find “customer” in billing", text: "Leave the archived invoices out: nothing reads them any more.", atMs: Date.now() - 6 * MIN },
        { id: "m2", root: LEAD.session, from: LEAD.session, fromTitle: LEAD.title, to: FAR.id, toTitle: FAR.title, text: "Leave the old scripts out too.", atMs: Date.now() - 5 * MIN },
      ],
    }),
    say_far: () => null,
    stop_far: ({ session }) => {
      for (const d of distant) if (d.session === session) d.state = "idle";
      tell("sessions://changed", null);
      return null;
    },
    list_far: () => ({ sessions: distant, waiting: [] }),
    list_talks: () => talks.map(({ said: _, ...t }) => t),
    go_on({ session, text, files }) {
      const at = talks.findIndex((t) => t.session === session);
      const [from] = talks.splice(at, 1);
      const f = add(from.title, from.workspaceId, 0, [...from.said, { kind: "note", text: `From here on it is on this computer. Before, it was on ${from.machine}.` }]);
      begin(f, String(text), "thinking", named(files));
      tell("sessions://changed", null);
      return f.head;
    },
    async read_conversation({ session, since }) {
      const talk = talks.find((t) => t.session === session);
      if (talk) {
        if (Number(since) > 0) await new Promise(() => {});
        const { said, ...head } = talk;
        return { ...head, busy: talk.state === "working", activity: null, stopping: false, asks: [], queue: [], held: false, runtime: "Claude Code", mode: "reads", items: said.map((i, id) => ({ ...i, id })), rev: 1, more: false };
      }
      const f = get(session);
      if (f.rev <= Number(since)) await new Promise<void>((r) => f.wake.add(r));
      get(session);
      return { ...f.head, items: f.items.filter((i) => f.revs[i.id] > Number(since)), rev: f.rev, more: false };
    },
    list_tasks: () => [...tasks.values()].map(({ standing: _, ...task }) => task),
    list_issues: ({ workspaceId }) => ISSUES[String(workspaceId)] ?? [],
    list_goals: () => [...goals.values()],
    list_queues: () => queues,
    // `cards` and `items` are what the made-up tracker says of them.
    start_parts({ parts, atOnce, text, cards, items, blockers }) {
      const ids = (parts as { account: string; workspaceId: string }[]).map((p, n) => {
        const card = (cards as Issue[])[n];
        const id = addTask(card.title, p.workspaceId, 0, card.title.toLowerCase().replace(/\W+/g, "-"), 0, 0, { issue: card, planned: { brief: (text as string) || "Do what the issue asks.", blockers: (blockers as Planned["blockers"][])[n] } });
        gather(id, p.workspaceId, (items as Whole[])[n]);
        return id;
      });
      queues.push({ id: `queue${queues.length}`, atOnce: Number(atOnce), held: false, tasks: ids });
      advance();
      return { queue: queues[queues.length - 1].id, tasks: ids.map((id) => tasks.get(id)) };
    },
    change_queue({ queue, held, atOnce }) {
      const q = queues.find((q) => q.id === queue)!;
      if (held !== undefined) q.held = Boolean(held);
      if (atOnce !== undefined) q.atOnce = Number(atOnce);
      advance();
    },
    list_heavy: () => {
      const on = (title: string) => [...all.values()].find((f) => f.head.title === title)?.head.session ?? "";
      return empty ? [] : [
        { session: on("Index notes by their headings"), command: "npm test", sinceMs: Date.now() - 2 * MIN, running: true },
        { session: on("Keep the order of imported notes"), command: "npx vitest run tests/import", sinceMs: Date.now() - MIN, running: false },
      ];
    },
    read_machine: () => ({ ...machine, limits: { ...machine.limits } }),
    read_running: () => ({
      cores: 16, cpu: 31, disks: [{ path: "/home/dev", total: 960 * GB, left: 212 * GB }],
      sessions: runs.map((r) => ({ ...r, items: [...r.items] })),
      others: [
        { name: "firefox", container: false, count: 14, memory: 3.4 * GB, cpu: 40 },
        { name: "analytics-db", container: true, count: 1, memory: 1.1 * GB, cpu: 3 },
        { name: "gnome-shell", container: false, count: 1, memory: 0.4 * GB, cpu: 9 },
      ],
    }),
    stop_running({ session, item }) {
      const run = runs.find((r) => r.session === session);
      if (!run) return null;
      run.items = item ? run.items.filter((i) => i.id !== item) : [];
      return null;
    },
    save_limits({ limits }) {
      machine.limits = { ...(limits as Limits) };
      return machine;
    },
    create_plan({ chat, plan }) {
      const from = get(chat).head;
      const { title, tasks: steps } = plan as Plan;
      const ids = steps.map((t, i) => addTask(t.title, from.workspaceId!, 0, t.title.toLowerCase().replace(/\W+/g, "-"), 0, 0, {
        chat: from.session, planned: { brief: t.brief, after: [] },
        issue: { id: String(300 + tasks.size + i), title: t.title, url: `https://github.com/acme/${from.workspaceId}/issues/${300 + tasks.size + i}` },
      }));
      steps.forEach((t, i) => { tasks.get(ids[i])!.planned!.after = t.after.map((n) => ids[n]); });
      const goal = addGoal(title, from.workspaceId!, from.session, ids);
      setTimeout(() => { goal.summary = "The page only reads. Attempts are kept in a table of their own, written on every try. Support finds a refund by its order number."; tell("sessions://changed", null); }, 1500);
      tell("sessions://changed", null);
      return { goal, tasks: ids.map((id) => tasks.get(id)), note: null };
    },
    hold_goal({ goal, held }) {
      goals.get(String(goal))!.held = Boolean(held);
      tell("sessions://changed", null);
    },
    plan_task({ session, title, brief }) {
      const from = get(session).head;
      const goal = from.task ? goals.get(tasks.get(from.task)?.goal ?? "") : [...goals.values()].reverse().find((g) => g.chat === from.session);
      const n = 300 + tasks.size;
      const id = addTask(String(title), from.workspaceId!, 0, String(title).toLowerCase().replace(/\W+/g, "-"), 0, 0, {
        chat: from.session, planned: { brief: String(brief) },
        issue: { id: String(n), title: String(title), url: `https://github.com/acme/${from.workspaceId}/issues/${n}` },
      });
      if (goal) {
        goal.tasks.push(id);
        tasks.get(id)!.goal = goal.id;
      }
      tell("sessions://changed", null);
      return { task: tasks.get(id), note: null };
    },
    start_planned({ task, text }) {
      const t = tasks.get(String(task))!;
      if (!t.planned) throw { code: "failed", message: "this task is begun already" };
      const brief = t.planned.brief;
      const goal = goals.get(t.goal ?? "");
      t.planned = null;
      t.startedMs = Date.now();
      const f = add(t.title, t.workspaceId, 0, [{ kind: "note", text: goal?.item ? `Started in its turn. The work of issue ${t.issue?.id}, a part of “${goal.title}”.` : goal ? `The work of issue #${t.issue?.id}, planned in the goal “${goal.title}”.` : `Started in its turn. The work of issue ${t.issue?.id}.` }], { task: t.id });
      begin(f, (text as string | null) || brief, "copying");
      tell("sessions://changed", null);
      return f.head;
    },
    start_task({ workspaceId, chat, issue, card: picked, item, text, files }) {
      const from = chat ? get(chat).head : null;
      const card = (picked as Issue | undefined) ?? (issue ? ISSUES[String(workspaceId)]?.find((i) => i.id === issue) : undefined);
      const title = card?.title ?? from?.title ?? String(text).split("\n")[0];
      const ws = (from?.workspaceId ?? workspaceId) as string;
      const id = addTask(title, ws, 0, "a-new-branch", 0, 0, { chat: (chat as string) ?? null, issue: card ?? null });
      gather(id, ws, item as Whole);
      const note = card ? `The work of issue ${picked ? "" : "#"}${card.id}.` : from ? `Goes on from the chat “${title}”.` : null;
      const f = add(title, ws, 0, note ? [{ kind: "note", text: note }] : [], { task: id });
      begin(f, String(text), "copying", named(files));
      tell("sessions://changed", null);
      return f.head;
    },
    read_changes: () => ({ base: "4f1c2a9e", files: CHANGED, more: 0 }),
    read_patch: ({ path }) => ({ text: PATCHES[String(path)] ?? "", cut: false }),
    list_folder({ path }) {
      const under = path ? `${path}/` : "";
      const names = Object.keys(FILES).filter((f) => f.startsWith(under)).map((f) => f.slice(under.length));
      const folders = [...new Set(names.filter((n) => n.includes("/")).map((n) => n.split("/")[0])), ...(path ? [] : ["node_modules"])].sort();
      return { more: false, entries: [
        ...folders.map((name) => ({ name, folder: true, ignored: name === "node_modules" })),
        ...names.filter((n) => !n.includes("/")).sort().map((name) => ({ name, folder: false, ignored: false })),
      ] };
    },
    find_files({ sought }) {
      const words = String(sought).toLowerCase().split(/\s+/);
      return { names: Object.keys(FILES).filter((f) => words.every((w) => f.toLowerCase().includes(w))), more: false };
    },
    search_files: ({ sought, word }) => ({ more: false, places: linesWith((l) => (word ? new RegExp(`\\b${sought}\\b`).test(l) : l.toLowerCase().includes(String(sought).toLowerCase()))) }),
    find_definition: ({ name }) => ({ more: false, known: true, places: linesWith((l) => new RegExp(`(interface|const|function|class) ${name}\\b|^\\s*(async )?${name}\\(.*\\{$`).test(l)) }),
    read_file({ path, was }) {
      const text = FILES[String(path)];
      if (text === undefined) throw { code: "failed", message: `${path} is not there.` };
      const mark = `${text.length} ${text}`;
      return { mark, at: `/home/ann/relay/${path}`, text: mark === was ? null : text };
    },
    write_file({ path, text, from }) {
      const now = FILES[String(path)] ?? "";
      if (now !== from) return { saved: false, merged: false, text: now };
      // What has "agent" in it is changed by one before it can be saved again.
      FILES[String(path)] = String(text) + (/agent/.test(String(text)) ? "// The agent was here.\n" : "");
      return { saved: true, merged: false, text };
    },
    note_of: ({ session }) => noteOf(String(session)),
    leave_note({ session }) {
      const of = noteOf(String(session));
      if (!of.fresh) return of;
      const id = noteSubject(String(session));
      const note = { of: id, job: `j${notes.length}`, state: "running" as NonNullable<NoteOf["last"]>["state"], upto: get(String(session)).items.length };
      notes.push(note);
      setTimeout(() => { note.state = "done"; tell("memory://changed", null); }, 2500);
      return noteOf(String(session));
    },
    load_ui_state: () => ({ captureOnClose: always, recordScenarioRuns: recorded }),
    memory_forget_capture_answer() { always = null; return null; },
    save_ui_state({ ui }) {
      const to = ui as { captureOnClose?: boolean; recordScenarioRuns?: boolean };
      always = to.captureOnClose ?? always;
      recorded = to.recordScenarioRuns ?? recorded;
      return null;
    },
    memory_read_note: ({ file }) => ({ path: file, markdown: NOTE }),
    look_at_task: ({ task }) => tasks.get(String(task))!.standing,
    finish_task({ task }) {
      const t = tasks.get(String(task))!;
      t.doneMs = Date.now();
      t.waiting = null;
      const main = [...all.values()].find((f) => f.head.task === t.id && !f.head.agent);
      if (always && main) setTimeout(() => { methods.leave_note({ session: main.head.session }); tell("memory://changed", null); }, 0);
      t.standing.here = t.standing.uncommitted > 0;
      tell("sessions://changed", null);
      return t.standing;
    },
    add_agent({ task, text, files }) {
      const t = tasks.get(String(task))!;
      const agent = (t.helpers?.length ?? 0) + 2;
      t.helpers = [...(t.helpers ?? []), { agent, copy: { path: `${t.copy.path}-agent-${agent}`, branch: `${t.copy.branch}-agent-${agent}` } }];
      const f = add(String(text).split("\n")[0], t.workspaceId, 0, [{ kind: "note", text: `Agent ${agent} on “${t.title}”, in a copy of its own.` }], { task: t.id, agent });
      begin(f, String(text), "copying", named(files));
      tell("sessions://changed", null);
      return f.head;
    },
    // The first finds a small thing, the second a serious one, and the rest nothing.
    prepare_pull({ task }) {
      const t = tasks.get(String(task))!;
      const main = [...all.values()].find((f) => f.head.task === t.id && !f.head.agent)!;
      if (main.head.busy) throw { code: "failed", message: "The agent is still at work." };
      const checks = recipes.get(t.workspaceId)?.checks ?? [];
      t.waiting = null;
      if (t.round?.phase === "held") for (const p of t.round.passes) if (p.state === "failed" || p.state === "reading") p.state = "waiting";
      t.round = { atMs: Date.now(), phase: "checking", passes: t.round?.phase === "held" ? t.round.passes : (reviews.get(t.workspaceId) ?? []).map((r) => ({ ...r, state: "waiting", findings: [] })) };
      const round = t.round;
      const mine = () => t.round === round && round.phase !== "held" && tasks.has(t.id);
      const finding = (line: number, code: string, text: string, serious = false) =>
        ({ id: `n${Math.random()}`, path: "src/refunds/retry.ts", line, code, text, serious, asked: serious });
      const next = () => {
        if (!mine()) return;
        const at = round.passes.findIndex((p) => p.state === "waiting");
        const p = round.passes[at];
        if (!p) {
          round.phase = "ready";
          const n = round.passes.flatMap((p) => p.findings).filter((f) => !f.asked).length;
          t.waiting = { text: `Ready for a pull request.${n ? ` The reviews left ${n === 1 ? "1 note" : `${n} notes`} for you in Changes.` : ""}`, action: "Open it", ask: "Commit what is not committed yet, push the branch, and open a pull request the way this project does." };
          return tell("sessions://changed", null);
        }
        const f = add(`Review: ${p.name}`, t.workspaceId, 0, [{ kind: "person", text: p.aim, from: { session: main.head.session, title: main.head.title } }], { parent: main.head.session, review: true, state: "working", busy: true, activity: "thinking" });
        [p.state, p.session] = ["reading", f.head.session];
        tell("sessions://changed", null);
        setTimeout(() => {
          rest(f, { state: "done" });
          if (!mine() || p.state !== "reading") return p.state === "skipped" ? next() : undefined;
          p.findings = at === 0 ? [finding(30, "    await pause(n);", "The last try waits for 32 seconds before the person is told, though nothing is tried after it.")]
            : at === 1 ? [finding(24, "    if (sent.ok) {", "A refund that the bank took but answered late is sent again under a new key.", true),
              finding(5, "/** How often a refund is tried before a person is told. */", "Five tries can take a minute, and support is told nothing meanwhile.")] : [];
          p.state = at === 1 ? "fixing" : "done";
          put(main, { kind: "note", text: at === 2 ? `The review “${p.name}” found nothing.` : `The review “${p.name}” left 1 note for you, on the lines in Changes.` });
          tell("sessions://changed", null);
          if (at === 1) setTimeout(() => { if (mine()) { p.state = "done"; next(); } }, 1500);
          else next();
        }, 1500);
      };
      setTimeout(() => {
        if (!mine()) return;
        if (checks.length > 0) methods.check_task({ task });
        if (t.checked?.ran.some((r) => !r.ok)) {
          Object.assign(round, { phase: "held", why: "The checks failed." });
          t.waiting = { text: "The project's checks failed, so its pull request is held.", action: "Fix it", ask: "These checks of the project fail in this copy. Find out why, fix it, run them again, and commit." };
          return tell("sessions://changed", null);
        }
        round.phase = "reviewing";
        next();
      }, 600);
      tell("sessions://changed", null);
    },
    hold_reviews({ task }) {
      tasks.get(String(task))!.round!.phase = "held";
      tell("sessions://changed", null);
    },
    skip_review({ task, review }) {
      tasks.get(String(task))!.round!.passes[Number(review)].state = "skipped";
      tell("sessions://changed", null);
    },
    dismiss_finding({ task, finding }) {
      for (const p of tasks.get(String(task))!.round!.passes) p.findings = p.findings.filter((f) => f.id !== finding);
      tell("sessions://changed", null);
    },
    read_reviews: ({ workspaceId }) => reviews.get(String(workspaceId)) ?? [],
    save_reviews({ workspaceId, reviews: to }) {
      reviews.set(String(workspaceId), to as Review[]);
      return to;
    },
    check_task({ task }) {
      const t = tasks.get(String(task))!;
      const recipe = recipes.get(t.workspaceId)!;
      t.checked = { atMs: Date.now(), ran: recipe.checks.map((command, i) => ({ command, ok: i < 1, ms: 1800 + i * 700, tail: i < 1 ? "" : "FAIL  tests/cart.test.ts > total of an empty cart\nexpected 0 to be null" })) };
      return t.checked;
    },
    read_recipe({ workspaceId }) {
      const saved = recipes.get(String(workspaceId));
      return { recipe: saved ?? { files: [".env"], setup: ["npm ci"], checks: ["npm run lint", "npm test"] }, saved: !!saved };
    },
    save_recipe({ workspaceId, recipe }) {
      if (recipe) recipes.set(String(workspaceId), recipe as Recipe);
      else recipes.delete(String(workspaceId));
    },
    read_roles: () => ({ ...roles }),
    save_roles: ({ roles: to }) => Object.assign(roles, to),
    read_rules({ workspaceId }) {
      const saved = rules.get(String(workspaceId));
      const strict: Rules = { trusted: false, mergingReleases: false, push: "ask", pullRequest: "ask", merge: "ask", database: "ask", containers: "ask", sessions: false, browser: false, runtimes: ["claude"], endpoints: [] };
      const servers = profiles.filter((p) => p.endpoint).map((p): [string, string[]] => [new URL(p.endpoint!).host, [p.name]]);
      return { rules: saved ?? strict, saved: !!saved, runtimes: [["claude", "Claude Code"], ["codex", "Codex"]], endpoints: servers };
    },
    usage_snapshot() {
      const at = (hours: number) => new Date(Date.now() + hours * 3_600_000).setMinutes(0, 0, 0);
      const w = (id: string, label: string, usedFraction: number, resetsAt: number) =>
        ({ id, label, usedFraction, amount: null, resetsAt, state: usedFraction >= 0.85 ? "near" : "ok", source: "reported", note: null });
      return [
        { provider: "claude", plan: "max", windows: [w("session", "Current session", 0.34, at(3)), w("week", "Current week", 0.78, at(70))], credit: null, error: null },
        { provider: "codex", plan: "plus", windows: [w("primary", "5-hour limit", 0.06, at(4)), w("secondary", "Weekly limit", 0.93, at(28))], credit: "12.5 credits left", error: null },
        { provider: "gemini", plan: null, windows: [], credit: null, error: null },
      ];
    },
    read_profiles() {
      return readProfiles();
    },
    save_profile({ profile }) {
      const p = { ...(profile as Profile) };
      if (!p.name.trim()) throw new Error("A profile needs a name.");
      if (/\bsk-[\w-]{16,}/.test(JSON.stringify(p))) {
        throw new Error("It looks like a key, and a profile does not keep keys. Give it as the profile's key instead, which says where the key is read from.");
      }
      p.name = p.name.trim();
      if (!p.id) {
        p.id = `p${++profileIds}`;
        profiles.push(p);
      } else {
        profiles.splice(profiles.findIndex((q) => q.id === p.id), 1, p);
      }
      return { ...p };
    },
    remove_profile({ id }) {
      profiles.splice(profiles.findIndex((p) => p.id === id), 1);
      for (const [w, p] of Object.entries(defaults)) if (p === id) delete defaults[w];
      return readProfiles();
    },
    choose_profile({ workspaceId, id }) {
      if (id) defaults[String(workspaceId)] = String(id);
      else delete defaults[String(workspaceId)];
      return readProfiles();
    },
    save_rules({ workspaceId, rules: to }) {
      rules.set(String(workspaceId), { ...(to as Rules) });
      return methods.read_rules({ workspaceId });
    },
    remove_task({ task }) {
      tasks.delete(String(task));
      for (const g of [...goals.values(), ...queues]) g.tasks = g.tasks.filter((t) => t !== task);
      for (const f of all.values()) if (f.head.task === task) methods.remove_conversation({ session: f.head.session });
    },
    start_conversation({ workspaceId, text, files }) {
      const f = add(String(text).split("\n")[0] || named(files)[0]?.name, (workspaceId as string) || null, 0, []);
      begin(f, String(text), "thinking", named(files));
      tell("sessions://changed", null);
      return f.head;
    },
    send_message({ session, text, files }) {
      const f = get(session);
      if (f.head.busy) changed(f, { held: false, queue: [...f.head.queue, { id: `w${f.rev}`, text: String(text), files: named(files) }] });
      else begin(f, String(text), "thinking", named(files));
    },
    send_queued_message({ session, message }) {
      const f = get(session);
      const { text, files, from } = take(f, message);
      if (f.head.busy) methods.stop_conversation({ session });
      begin(f, text, "thinking", files, from);
    },
    attach_file({ id, name, at, data }) {
      const it = attached.get(String(id)) ?? { file: { id: `f${attached.size}`, name: String(name), path: `/home/dev/.config/cowork-deck/${name}`, size: 0, image: /\.(png|jpe?g|gif|webp)$/i.test(String(name)) }, data: "" };
      if (at !== it.file.size) throw { code: "failed", message: "a part of it was lost on the way" };
      it.data += atob(String(data));
      it.file = { ...it.file, size: it.data.length };
      attached.set(it.file.id, it);
      return it.file;
    },
    attach_issues: ({ issues }) => (issues as { issue: string }[]).map(({ issue }) => {
      const file = { id: `f${attached.size}`, name: `${issue.replace(/^.*#/, "#")} From the tracker.md`, path: `/home/dev/.config/cowork-deck/${issue}.md`, size: 900, image: false };
      attached.set(file.id, { file, data: "" });
      return file;
    }),
    list_commands: () => [
      { name: "compact", about: "Free up context by summarizing the conversation so far", takes: "<optional custom summarization instructions>" },
      { name: "context", about: "Show what fills the context now" },
      { name: "code-review", about: "Review the current diff for correctness bugs", takes: "[low|medium|high]" },
      { name: "release", about: "Cut a release of the shop: version, notes and tag", takes: "<version>" },
      { name: "design-kit:mockup", about: "Draw several ways a screen could look" },
    ],
    read_shown({ path }) {
      const [kind, body] = SHOWN[String(path)] ?? [];
      if (!kind) throw { code: "failed", message: "It is not there any more." };
      const bytes = new TextEncoder().encode(body);
      return { kind, size: bytes.length, data: btoa(String.fromCharCode(...bytes)) };
    },
    read_attachment: ({ id }) => id === "Before" || id === "After" ? `data:image/svg+xml;base64,${btoa(unescape(encodeURIComponent(id === "Before" ? before : after)))}` : `data:image/png;base64,${btoa(attached.get(String(id))!.data)}`,
    unqueue_message: ({ session, message }) => take(get(session), message),
    stop_conversation({ session, below }) {
      const f = get(session);
      if (below) for (const c of all.values()) if (c.head.parent === f.head.session && c.head.busy) methods.stop_conversation({ session: c.head.session, below });
      put(f, { kind: "note", text: "Stopped." });
      changed(f, { held: f.head.queue.length > 0 });
      rest(f, { state: "idle" });
    },
    answer_conversation({ session, ask, reply }) {
      const f = get(session);
      const asks = f.head.asks.filter((a) => a.id !== ask);
      const asked = f.head.asks.find((a) => a.id === ask);
      const { answers, allow } = reply as { answers?: Record<string, string>; allow: boolean };
      if (asked && allow && issues.some((i) => i.id === asked.id)) put(f, { kind: "tool", tool: asked.tool, input: asked.input, progress: "done", output: JSON.stringify(tracked(asked.tool, asked.input)) });
      if (asked && answers) put(f, { kind: "tool", tool: asked.tool, input: { ...asked.input, answers }, progress: "done", output: "" });
      changed(f, asks.length ? { asks } : { asks, state: "working", activity: "thinking" });
      if (asks.length === 0) write(f, "Thank you. That is what I needed to know.");
    },
    list_older: () => older.map((o) => ({ ...o })),
    leave_older({ session }) { older.splice(older.findIndex((o) => o.session === session), 1); return null; },
    take_older({ session }) {
      const [o] = older.splice(older.findIndex((o) => o.session === session), 1);
      const f = add(o.title, o.workspaceId, 0, [
        { kind: "person", text: "Why does the search miss the last note?" }, { kind: "text", text: "It is indexed only when the next one is written." },
        { kind: "note", text: "This was a session in a terminal, and goes on here. What its tools did is not shown. As a chat it reads the code and changes nothing: make a task of it for that." },
      ]);
      tell("sessions://changed", null);
      return f.head;
    },
    rename_conversation({ session, title }) {
      const f = all.get(String(session));
      if (f) f.head.title = String(title);
      const task = tasks.get(f && !f.head.agent ? f.head.task ?? "" : String(session));
      if (task) task.title = String(title);
      tell("sessions://changed", null);
    },
    remove_conversation({ session }) {
      const f = get(session);
      clearTimeout(f.timer);
      all.delete(f.head.session);
      changed(f);
      tell("sessions://changed", null);
    },
  };
  return Object.assign(methods, poolMethods);
}
