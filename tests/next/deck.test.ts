import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { Deck, PAUSE } from "../../src/next/deck";
import type { Heard, Host } from "../../src/next/host";
import type { Info } from "../../src/next/model";

const session = (state: Info["state"]): Info => ({
  session: "s1", kind: "agent", cwd: "/work", workspaceId: null, scheduledSkillId: null, startedMs: 1, state, exit: null,
});

/** A daemon whose answers the test holds back when it wants to. */
function daemon() {
  const it = {
    state: "working" as Info["state"],
    tell: (_: Heard) => {},
    attached: 0,
    attach: async () => ({ version: "1", outdated: false }),
    before: {} as Record<string, () => Promise<unknown>>,
    calls: [] as string[],
  };
  const host: Host = {
    attach(heard) {
      it.attached++;
      it.tell = heard;
      return it.attach();
    },
    async call<T>(method: string) {
      it.calls.push(method);
      const answer = {
        list_workspaces: [], list_sessions: { you: "c", sessions: [session(it.state)] },
        load_layout: [], list_conversations: [], list_tasks: [], session_snapshots: { s1: { title: "A title" } },
      }[method];
      await it.before[method]?.();
      return answer as T;
    },
    open() {},
    forward: async (port) => port,
    unforward: async () => {}, editors: async () => [], edit: async () => {},
    zoom: () => {},
    badge: () => {},
    notify: async () => false,
  };
  return Object.assign(it, { host });
}

const state = (deck: Deck) => deck.read().known?.sessions[0].state;

beforeEach(() => { vi.useFakeTimers(); });
afterEach(() => { vi.useRealTimers(); });

describe("Deck", () => {
  it("connects and reads what there is", async () => {
    const deck = new Deck(daemon().host);
    await deck.connect();
    expect(deck.read().link).toEqual({ at: "open", core: { version: "1", outdated: false } });
    expect(state(deck)).toBe("working");
    expect(deck.read().known?.titles).toEqual({ s1: "A title" });
  });

  it("does not end up with an answer that is older than an event", async () => {
    const d = daemon();
    const deck = new Deck(d.host);
    let answer = () => {};
    d.before.list_sessions = () => new Promise<void>((r) => { answer = r; });
    const connected = deck.connect();
    await vi.advanceTimersByTimeAsync(0);
    // Decided already when the state changes, delivered after.
    d.before = {};
    d.state = "waitingInput";
    d.tell({ kind: "event", event: "session://state", data: { session: "s1", state: "waitingInput" } });
    answer();
    await connected;
    expect(state(deck)).toBe("waitingInput");
  });

  it("shows a change of state at once", async () => {
    const d = daemon();
    const deck = new Deck(d.host);
    await deck.connect();
    d.before.list_sessions = () => new Promise(() => {});
    d.tell({ kind: "event", event: "session://state", data: { session: "s1", state: "done" } });
    expect(state(deck)).toBe("done");
  });

  it("connects again after a pause when it was lost, with what was known in sight", async () => {
    const d = daemon();
    const deck = new Deck(d.host);
    await deck.connect();
    d.tell({ kind: "closed" });
    expect(deck.read().link.at).toBe("lost");
    expect(state(deck)).toBe("working");
    await vi.advanceTimersByTimeAsync(PAUSE - 1);
    expect(d.attached).toBe(1);
    await vi.advanceTimersByTimeAsync(1);
    expect(d.attached).toBe(2);
    expect(deck.read().link.at).toBe("open");
  });

  it("waits for another machine that went away, and hears which way it is reached", async () => {
    const d = daemon();
    const deck = new Deck(d.host);
    await deck.connect();
    d.tell({ kind: "route", way: "relayed" });
    expect(deck.read().way).toBe("relayed");
    d.attach = () => Promise.reject({ kind: "unreachable", message: "timed out" });
    d.tell({ kind: "closed" });
    await vi.advanceTimersByTimeAsync(PAUSE + 10);
    expect(d.attached).toBe(2);
    expect(deck.read().link.at).toBe("lost");
    expect(deck.read().known).not.toBeNull();
    d.attach = async () => ({ version: "1", outdated: false });
    await vi.advanceTimersByTimeAsync(PAUSE + 10);
    expect(deck.read().link.at).toBe("open");
  });

  it("does not take a connection for open that closed while it was made", async () => {
    const d = daemon();
    const deck = new Deck(d.host);
    d.attach = async () => { d.tell({ kind: "closed" }); return { version: "1", outdated: false }; };
    await deck.connect();
    expect(deck.read().link.at).toBe("lost");
  });

  it("reads again after a reading that the loss cut short", async () => {
    const d = daemon();
    const deck = new Deck(d.host);
    let fail = (_: unknown) => {};
    d.before.list_sessions = () => new Promise((_, reject) => { fail = reject; });
    const connected = deck.connect();
    await vi.advanceTimersByTimeAsync(0);
    d.before = {};
    d.tell({ kind: "closed" });
    fail({ code: "closed", message: "The connection closed before an answer came." });
    await connected;
    expect(deck.read().problem).toBeNull();
    await vi.advanceTimersByTimeAsync(PAUSE);
    expect(state(deck)).toBe("working");
  });

  it("says why there is no connection, and tries again when asked", async () => {
    const d = daemon();
    const deck = new Deck(d.host);
    const works = d.attach;
    d.attach = async () => { throw { kind: "inUse", message: "Close it." }; };
    await deck.connect();
    expect(deck.read().link).toEqual({ at: "failed", why: { kind: "inUse", message: "Close it." } });
    d.attach = works;
    await deck.connect();
    expect(deck.read().link.at).toBe("open");
  });

  it("says when what is shown could not be read again, and stops saying it", async () => {
    const d = daemon();
    const deck = new Deck(d.host);
    await deck.connect();
    d.before.list_workspaces = async () => { throw { code: "failed", message: "The list is damaged." }; };
    await deck.refresh();
    expect(deck.read().problem).toBe("The list is damaged.");
    expect(state(deck)).toBe("working");
    d.before = {};
    await deck.refresh();
    expect(deck.read().problem).toBeNull();
  });

  it("does without what an older daemon does not know", async () => {
    const d = daemon();
    d.before.list_tasks = () => Promise.reject({ code: "unknown-method", message: "no" });
    const deck = new Deck(d.host);
    await deck.connect();
    expect(deck.read()).toMatchObject({ known: { tasks: null, chats: [] }, problem: null });
  });
});
