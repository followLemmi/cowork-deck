/** An invented daemon, for working on the interface in a browser and for tests.
 *
 *  `npm run dev`, then `/next.html`. `?fail=inUse` (or another kind of failure)
 *  shows that screen, `?empty` a deck with nothing in it, `?lose` a connection
 *  that breaks after a moment, `?old` a daemon of an earlier release. */
import { fakeChats } from "./fake-chats";
import type { Heard, Host, NotAttached } from "./host";
import type { Info, Placed, Reported, Workspace } from "./model";

const MIN = 60_000;

const workspaces: Workspace[] = [
  ["relay", "#6ea0ff"], ["harbor", "#62c490"], ["atlas", "#f0b04a"], ["billing-api", "#c58af9"],
  ["design-system", "#f47c70"], ["infrastructure", "#7fb7be"], ["mobile-client", "#d7a98c"],
  ["handbook", "#9aa4b2"], ["data-pipeline", "#e58fb1"], ["playground", "#b5c26a"],
].map(([name, color]) => ({ id: name, name, color, path: `/home/dev/work/${name}` }));

const started: [title: string, workspace: string | null, state: Reported, minutes: number][] = [
  ["Stop retrying settled refunds", "relay", "working", 18],
  ["Review the retry policy", "relay", "idle", 4],
  ["Show refund status to support", "harbor", "waitingInput", 26],
  ["Checkout page jumps on load", "harbor", "working", 3],
  ["Flaky timer in CI", "harbor", "ended", 64],
  ["Import the old notes", "atlas", "done", 47],
  ["Move invoices to the new ledger without losing the rounding rules we agreed on", "billing-api", "working", 190],
  ["Обновить токены темы", "design-system", "done", 75],
  ["Look through the logs", null, "idle", 1500],
];

export function fakeHost(ask: URLSearchParams): Host {
  const now = Date.now();
  const sessions: Info[] = ask.has("empty") ? [] : started.map(([, workspaceId, state, minutes], i) => ({
    session: `s${i}`,
    kind: "agent",
    cwd: `/home/dev/work/${workspaceId ?? "tmp"}`,
    workspaceId,
    scheduledSkillId: i === 5 ? "import" : null,
    startedMs: now - minutes * MIN,
    state,
    exit: state === "ended" ? { session: `s${i}`, ok: false, code: 101, signal: null, unknown: false } : null,
  }));
  const placed: Placed[] = started.map(([name], i) => ({ sessionId: `s${i}`, name }));
  const answers: Record<string, unknown> = {
    list_workspaces: ask.has("empty") ? [] : workspaces,
    list_sessions: { you: "client-1", sessions },
    load_layout: placed,
    session_snapshots: {},
  };
  let tell = (_: Heard) => {};
  const chats = fakeChats((event, data) => tell({ kind: "event", event, data }), ask.has("empty"));
  let losing = ask.has("lose");
  return {
    async attach(heard: (heard: Heard) => void) {
      tell = heard;
      const fail = ask.get("fail") as NotAttached["kind"] | null;
      await new Promise((r) => setTimeout(r, 300));
      if (fail) throw { kind: fail, message: "What the daemon had to say about it." } satisfies NotAttached;
      if (losing) {
        losing = false;
        setTimeout(() => heard({ kind: "closed" }), 1500);
      }
      return { version: "0.6.0", outdated: ask.has("old") };
    },
    async call<T>(method: string, params: Record<string, unknown> = {}) {
      if (method in chats) return structuredClone(await chats[method](params)) as T;
      if (!(method in answers)) throw { code: "unknown-method", message: `there is no method \`${method}\`` };
      return structuredClone(answers[method]) as T;
    },
    open(url) {
      window.open(url, "_blank", "noreferrer");
    },
  };
}
