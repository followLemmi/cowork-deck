import { describe, expect, it } from "vitest";
import { ago, byStatus, exitWords, sessionsOf, statusOf, titleOf, wanting, type Exit, type Info } from "../../src/next/model";

const info = (over: Partial<Info> = {}): Info => ({
  session: "s1", kind: "agent", cwd: "/home/dev/work/relay", workspaceId: "w1",
  scheduledSkillId: null, startedMs: 1000, state: "idle", exit: null, ...over,
});
const exit = (over: Partial<Exit> = {}): Exit => ({ session: "s1", ok: true, code: 0, signal: null, unknown: false, ...over });
const known = (sessions: Info[]) => ({
  workspaces: [{ id: "w1", name: "relay", path: "/home/dev/work/relay", color: "#fff" }],
  sessions, placed: [], titles: {}, chats: [], tasks: [], goals: [],
});

describe("statusOf", () => {
  it("goes by how the process ended before what it was last seen doing", () => {
    expect(statusOf(info({ state: "working", exit: exit({ ok: false, code: 1 }) }))).toBe("failed");
    expect(statusOf(info({ state: "working", exit: exit() }))).toBe("ended");
    expect(statusOf(info({ state: "working" }))).toBe("working");
    expect(statusOf(info({ state: "waitingInput" }))).toBe("needsYou");
  });
});

describe("titleOf", () => {
  const at = { sessionId: "s1", name: "☑ Fix the timer" };
  it("prefers a typed name, then the launch's, then the conversation's", () => {
    expect(titleOf(info(), { ...at, userName: "Mine" }, "From the chat")).toBe("Mine");
    expect(titleOf(info(), at, "From the chat")).toBe("☑ Fix the timer");
    expect(titleOf(info(), { ...at, name: "session · relay", nameKind: "placeholder" }, "From the chat")).toBe("From the chat");
  });
  it("names the folder when there is nothing else", () => {
    expect(titleOf(info({ cwd: "/home/dev/work/relay/" }), undefined, null)).toBe("Session in relay");
  });
});

describe("sessionsOf", () => {
  it("keeps the order they were started in, and leaves shells out", () => {
    const list = sessionsOf(known([
      info({ session: "late", startedMs: 3000 }),
      info({ session: "shell", kind: "shell", startedMs: 1 }),
      info({ session: "early", startedMs: 2000, state: "waitingInput" }),
    ]));
    expect(list.map((s) => s.id)).toEqual(["early", "late"]);
  });
  it("shows a session whose workspace is gone", () => {
    const [s] = sessionsOf(known([info({ workspaceId: "deleted" })]));
    expect(s.workspace).toBeNull();
  });
});

it("groups by need, with what waits for a person first", () => {
  const list = sessionsOf(known([
    info({ session: "a", state: "working" }),
    info({ session: "b", state: "waitingInput" }),
    info({ session: "c", state: "error" }),
  ]));
  expect(byStatus(list).map((g) => g.status)).toEqual(["needsYou", "failed", "working"]);
  expect(wanting(list)).toHaveLength(2);
});

it("says how long ago", () => {
  const min = 60_000;
  const at = (m: number) => ago(0, m * min);
  expect([at(0), at(59), at(60), at(60 * 24), at(60 * 48)]).toEqual(["just now", "59 min", "1 h", "1 day", "2 days"]);
  // Another machine's clock may be ahead of ours.
  expect(ago(5 * min, 0)).toBe("just now");
});

it("says how a process ended", () => {
  expect(exitWords(exit())).toBe("Ended normally");
  expect(exitWords(exit({ ok: false, code: 101 }))).toBe("Ended with code 101");
  expect(exitWords(exit({ ok: false, code: null, signal: "Killed" }))).toBe("Stopped by Killed");
  expect(exitWords(exit({ ok: false, code: null, unknown: true }))).toBe("Nobody saw how it ended");
});
