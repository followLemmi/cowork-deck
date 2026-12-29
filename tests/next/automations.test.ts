import { expect, it } from "vitest";
import { firstLine, lateBy, markOf, missing, sayRule, sayRun, sayWhen, timeIn, type Run, type Saved } from "../../src/next/automations";
import { newestRuns, type Session } from "../../src/next/model";

const now = new Date(2026, 6, 24, 12, 0).getTime();
const at = (day: number, hour: number) => new Date(2026, 6, day, hour, 0).getTime();
const run = (more: Partial<Run>): Run => ({
  runId: "r", startedAt: now, closedAt: now, trigger: "schedule", status: "ended", skillId: "a", name: "A", workspaceId: "w", sessionId: "s", params: {}, result: null, reason: null, ...more,
});

it("reads a time as a person types it", () => {
  expect(["9", "9:30", "09.30", "0930", "23:59"].map(timeIn)).toEqual([
    { hour: 9, minute: 0 }, { hour: 9, minute: 30 }, { hour: 9, minute: 30 }, { hour: 9, minute: 30 }, { hour: 23, minute: 59 },
  ]);
  for (const bad of ["", "24:00", "9:60", "nine", "9:3"]) expect(timeIn(bad), bad).toBeNull();
});

it("says rules and times in words", () => {
  expect(sayRule({ kind: "hourly", minute: 5 })).toBe("Every hour at 5 past");
  expect(sayRule({ kind: "often", minutes: 15 })).toBe("Every 15 minutes");
  expect(sayRule({ kind: "often", minutes: 1, from: { hour: 9, minute: 0 }, to: { hour: 18, minute: 30 } })).toBe("Every minute, from 09:00 to 18:30");
  expect(sayRule({ kind: "often", minutes: 5, from: { hour: 9, minute: 0 } })).toBe("Every 5 minutes, from 09:00 on");
  expect(sayRule({ kind: "weekly", weekday: 0, hour: 7, minute: 5 })).toBe("Every Sunday at 07:05");
  expect([at(24, 9), at(23, 9), at(25, 9), at(20, 9), at(3, 9)].map((ms) => sayWhen(ms, now)))
    .toEqual(["today 09:00", "yesterday 09:00", "tomorrow 09:00", "Monday 09:00", "3 Jul 09:00"]);
});

it("tells a late run from a skipped one", () => {
  const late = run({ startedAt: at(24, 12), due: at(24, 9) });
  expect([sayRun(late, now), lateBy(late), markOf(late)]).toEqual(["Ran 3 h late, due today 09:00", "3 h late", "finished"]);
  const missed = run({ status: "failed-to-launch", reason: "missed", due: at(23, 9) });
  expect(sayRun(missed, now)).toBe("Skipped, due yesterday 09:00: the machine was off, and more than twelve hours had passed");
  expect([lateBy(missed), markOf(missed)]).toEqual([null, "ended"]);
  const gone = run({ status: "failed-to-launch", reason: "no-workspace" });
  expect([sayRun(gone, now), markOf(gone)]).toEqual(["Did not run: its project is not on the list any more", "failed"]);
  expect(sayRun(run({ status: "error", reason: "Out of budget", due: at(24, 9) }), now)).toBe("Ran 3 h late, due today 09:00. Failed: Out of budget");
  expect(sayRun(run({}), now)).toBeNull();
  expect(firstLine(run({ result: "\n## **Two** jobs `failed`\nmore" }))).toBe("Two jobs failed");
});

it("does not keep a schedule that could not run", () => {
  const a: Saved = { id: "a", name: "A", icon: "", prompt: "see {{ветка}}", workspaceId: null, schedule: null };
  expect(missing(a)).toBeNull();
  const schedule = { preset: { kind: "daily", hour: 9, minute: 0 }, defaults: {}, enabled: true } as const;
  expect(missing({ ...a, schedule })?.field).toBe("project");
  expect(missing({ ...a, schedule, workspaceId: "w" })?.field).toBe("ветка");
  expect(missing({ ...a, workspaceId: "w", schedule: { ...schedule, defaults: { ветка: "dev" } } })).toBeNull();
  expect(missing({ ...a, name: " " })?.field).toBe("name");
});

it("lists one run of an automation, and those that want something", () => {
  const s = (id: string, startedMs: number, more: Partial<Session> = {}) => ({ id, startedMs, status: "finished", automation: "a", task: null, ...more }) as Session;
  const all = [s("old", 1), s("asks", 2, { status: "needsYou" }), s("work", 3, { task: {} as Session["task"] }), s("new", 4), s("b", 1, { automation: "b" }), s("mine", 0, { automation: null })];
  expect(newestRuns(all).map((x) => x.id)).toEqual(["asks", "work", "new", "b", "mine"]);
});
