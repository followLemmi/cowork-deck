/** Invented actions of invented projects, that take a few seconds and print a line. */
import type { Action, ActionsOf, Round, Where } from "./actions";

export function fakeActions(empty: boolean, workspace: string, tell: (event: string) => void): Record<string, (params: Record<string, unknown>) => unknown> {
  const home = "/home/me/code/";
  const places: Where[] = [
    { folder: `${home}${workspace}`, name: null },
    { folder: `${home}${workspace}-remember-address`, name: "Remember the address between orders" },
    { folder: `${home}${workspace}-guest-checkout`, name: "Guest checkout" },
    { folder: `${home}${workspace}-fix-login`, name: "fix/login" },
  ];
  const round = (command: string, ago: number, bad?: string): Round => ({
    command, startedMs: Date.now() - ago - 40_000, endedMs: Date.now() - ago,
    records: places.map((p, n) => (p.name === bad
      ? { ...p, went: "failed", ms: 2100, tail: "src/checkout/address.ts:41:7 error  'saved' is assigned but never used\n\n1 problem (1 error, 0 warnings)\n(It ended with 1.)" }
      : { ...p, went: "ok", ms: 6000 + n * 1700, tail: "No problems." })),
  });
  const all: ActionsOf[] = empty ? [] : [{
    workspaceId: workspace,
    actions: [{ id: "install", name: "Install packages", command: "npm ci" }, { id: "lint", name: "Lint", command: "npm run lint" }, { id: "seed", name: "Fill the test database", command: "npm run db:seed" }],
    rounds: { install: round("npm ci", 3 * 3_600_000), lint: round("npm run lint", 12 * 60_000, "Guest checkout") },
  }];
  const of = (id: unknown): ActionsOf => {
    const mine = all.find((a) => a.workspaceId === id);
    if (mine) return mine;
    all.push({ workspaceId: String(id), actions: [], rounds: {} });
    return all[all.length - 1];
  };
  return {
    list_actions: () => structuredClone(all),
    list_places: ({ workspaceId }) => (workspaceId === workspace ? places : [{ folder: `${home}${workspaceId}`, name: null }]),
    save_actions: ({ workspaceId, actions }) => { of(workspaceId).actions = actions as Action[]; return null; },
    run_action: ({ workspaceId, id, folders }) => {
      const mine = of(workspaceId);
      const action = mine.actions.find((a) => a.id === id)!;
      const where = (workspaceId === workspace ? places : [places[0]]).filter((p) => !folders || (folders as string[]).includes(p.folder));
      const now: Round = { command: action.command, startedMs: Date.now(), endedMs: null, records: where.map((p, n) => ({ ...p, went: n < 2 ? "running" : "waiting", ms: 0, tail: "" })) };
      mine.rounds[action.id] = now;
      const step = () => {
        if (now.endedMs !== null) return;
        const at = now.records.findIndex((r) => r.went === "running");
        if (at >= 0) now.records[at] = { ...now.records[at], went: "ok", ms: 2300 + at * 900, tail: "Done." };
        const next = now.records.findIndex((r) => r.went === "waiting");
        if (next >= 0) now.records[next] = { ...now.records[next], went: "running" };
        if (now.records.every((r) => r.went === "ok")) now.endedMs = Date.now(); else setTimeout(step, 1200);
        tell("actions://changed");
      };
      setTimeout(step, 1800);
      return null;
    },
    stop_action: ({ workspaceId, id }) => {
      const now = of(workspaceId).rounds[String(id)];
      now.records = now.records.map((r) => (r.went === "ok" ? r : { ...r, went: "stopped" }));
      now.endedMs = Date.now();
      tell("actions://changed");
      return null;
    },
  };
}
