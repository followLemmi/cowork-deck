import { describe, expect, it } from "vitest";
import { ago, byStatus, sessionsOf, statusOf, wanting, type Listed } from "../../src/next/model";

const chat = (over: Partial<Listed> = {}): Listed => ({
  session: "s1", title: "A title", cwd: "/home/dev/work/relay", workspaceId: "w1", startedMs: 1000, state: "idle", ...over,
});
const known = (chats: Listed[]) => ({
  workspaces: [{ id: "w1", name: "relay", path: "/home/dev/work/relay", color: "#fff" }],
  sessions: [], chats, tasks: [],
});

it("says what a session wants by what its last turn was", () => {
  expect((["working", "waitingInput", "error", "done"] as const).map(statusOf)).toEqual(["working", "needsYou", "failed", "finished"]);
});

describe("sessionsOf", () => {
  it("keeps the order they were started in", () => {
    const list = sessionsOf(known([chat({ session: "late", startedMs: 3000 }), chat({ session: "early", startedMs: 2000 })]));
    expect(list.map((s) => s.id)).toEqual(["early", "late"]);
  });
  it("shows a session whose workspace is gone", () => {
    const [s] = sessionsOf(known([chat({ workspaceId: "deleted" })]));
    expect(s.workspace).toBeNull();
  });
});

it("groups by need, with what waits for a person first", () => {
  const list = sessionsOf(known([
    chat({ session: "a", state: "working" }),
    chat({ session: "b", state: "waitingInput" }),
    chat({ session: "c", state: "error" }),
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
