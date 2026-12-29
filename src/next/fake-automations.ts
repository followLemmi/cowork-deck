/** Invented automations, for `fake-host.ts`. */
import type { Automation, Rule, Run, Saved } from "./automations";

const HOUR = 3_600_000;

/** `begin` starts a session and says which. */
export function fakeAutomations(empty: boolean, begin: (a: Saved, workspaceId: string | null, prompt: string) => { session: string }, tell: (event: string) => void): Record<string, (p: Record<string, unknown>) => unknown> {
  const now = Date.now();
  const at = (days: number, hour: number, minute = 0) => new Date(now - days * 24 * HOUR).setHours(hour, minute, 0, 0);
  const made = (id: string, name: string, prompt: string, workspaceId: string | null, preset: Rule | null, more: Partial<Saved> = {}, defaults = {}): Saved =>
    ({ id, name, icon: "bolt", prompt, workspaceId, schedule: preset && { preset, defaults, enabled: true }, ...more });
  let all: Saved[] = empty ? [] : [
    made("nightly", "Look at last night's build", "Read the CI run of {{branch}} from last night.\nSay what failed, since when, and whose change it was.", "relay", { kind: "daily", hour: 9, minute: 0 }, {}, { branch: "dev" }),
    made("deps", "Tidy up the dependencies", "Update what has a patch release. Run the checks.\nLeave out what needs a decision, and list it.", "harbor", { kind: "weekly", weekday: 1, hour: 7, minute: 30 }, { works: true }),
    made("notes", "Release notes", "Write the notes for version {{version}} from what was merged since {{since}}.", null, null),
    made("digest", "What support heard", "Sum up the new tickets.", "billing-api", { kind: "hourly", minute: 15 }),
  ];
  if (all.length) all[3].schedule!.enabled = false;
  let count = 0;
  const run = (skillId: string, startedAt: number, more: Partial<Run> = {}): Run => ({
    runId: `r${++count}`, startedAt, closedAt: startedAt + 4 * 60_000, trigger: "schedule", status: "ended", skillId, name: all.find((a) => a.id === skillId)!.name,
    workspaceId: all.find((a) => a.id === skillId)!.workspaceId, sessionId: `gone${count}`, params: {}, result: null, reason: null, ...more,
  });
  const skipped = { status: "failed-to-launch", sessionId: null } as const;
  let runs: Run[] = empty ? [] : [
    run("nightly", at(1, 11, 40), { due: at(1, 9), params: { branch: "dev" }, result: "**Two jobs failed**, both since yesterday's merge of the retry policy.\n\n- `ledger-tests`: the clock in the test runs in UTC now.\n- `lint`: an unused import in `src/refunds/retry.ts`." }),
    run("notes", at(1, 10, 12), { trigger: "manual", closedAt: at(1, 10, 14), params: { version: "0.7.0", since: "0.6.0" }, result: "Refunds are tried again three times, and support sees each try." }),
    run("deps", at(2, 7, 30), { status: "error", closedAt: at(2, 7, 31), reason: "You have hit your weekly limit" }),
    run("nightly", at(2, 21), { ...skipped, closedAt: at(2, 21), due: at(2, 9), reason: "missed" }),
    run("digest", at(3, 14, 15), { ...skipped, closedAt: at(3, 14, 15), reason: "skipped-overlap" }),
    run("nightly", at(3, 9), { params: { branch: "dev" }, result: "Everything passed." }),
    run("digest", at(3, 13, 15), { status: "interrupted", reason: "stopped", result: "Four tickets so far." }),
  ];
  const next = (r: Rule): number => {
    const d = new Date();
    if (r.kind === "often") {
      const step = r.minutes * 60_000;
      const next = Math.floor(Date.now() / step) * step + step;
      const begin = new Date().setHours(r.from?.hour ?? 0, r.from?.minute ?? 0, 0, 0);
      const end = new Date().setHours(r.to?.hour ?? 23, r.to?.minute ?? 59, 0, 0);
      return next < begin ? begin : next > end ? begin + 24 * HOUR : next;
    }
    if (r.kind === "hourly") { d.setMinutes(r.minute, 0, 0); return d.getTime() > Date.now() ? d.getTime() : d.getTime() + HOUR; }
    d.setHours(r.hour, r.minute, 0, 0);
    while (d.getTime() <= Date.now() || (r.kind === "weekly" && d.getDay() !== r.weekday)) d.setDate(d.getDate() + 1);
    return d.getTime();
  };
  return {
    list_automations: () => all.map((a): Automation => ({ ...a, nextMs: a.schedule?.enabled ? next(a.schedule.preset) : null, last: runs.find((r) => r.skillId === a.id) ?? null })),
    list_runs: () => runs,
    save_skill: ({ sk }) => {
      const to = sk as Saved;
      all = all.some((a) => a.id === to.id) ? all.map((a) => (a.id === to.id ? to : a)) : [...all, to];
      return all;
    },
    remove_skill: ({ id }) => (all = all.filter((a) => a.id !== id)),
    delete_skill_history: ({ skillId }) => {
      if (runs.some((r) => r.skillId === skillId && r.status === "running")) throw { code: "failed", message: "one of its runs is still going" };
      runs = runs.filter((r) => r.skillId !== skillId);
      return null;
    },
    run_automation: ({ id, workspaceId, values }) => {
      const a = all.find((a) => a.id === id)!;
      const params = values as Record<string, string>;
      const said = Object.entries(params).reduce((text, [k, v]) => text.split(`{{${k}}}`).join(v), a.prompt);
      const head = begin(a, a.workspaceId ?? (workspaceId as string | null), said);
      const mine = run(a.id, Date.now(), { trigger: "manual", status: "running", closedAt: null, sessionId: head.session, params });
      runs = [mine, ...runs];
      setTimeout(() => {
        runs = runs.map((r) => (r === mine ? { ...r, status: "ended", closedAt: Date.now(), result: "Done." } : r));
        tell("runs://changed");
      }, 4000);
      tell("runs://changed");
      return head;
    },
  };
}
