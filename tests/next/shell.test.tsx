// @vitest-environment jsdom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { Deck } from "../../src/next/deck";
import type { Heard, Host } from "../../src/next/host";
import { ShellPanel, ShellToggle } from "../../src/next/ShellPanel";
import { Shells, type Screen, type Shell } from "../../src/next/shell";

/** A screen that keeps what it is given, and draws it when the test says. */
class Paper implements Screen {
  element = document.createElement("div");
  text = "";
  size = { cols: 80, rows: 20 };
  focused = 0;
  gone = false;
  static slow = false;
  undrawn: (() => void)[] = [];
  write(bytes: Uint8Array, read: () => void) {
    this.text += new TextDecoder().decode(bytes);
    if (Paper.slow) this.undrawn.push(read);
    else read();
  }
  focus() { this.focused++; }
  dispose() { this.gone = true; }
}
vi.mock("../../src/next/Screen", () => ({
  draw: async (_: Shell, into: HTMLElement) => {
    const paper = new Paper();
    into.append(paper.element);
    return paper;
  },
}));

const BESIDE = { id: "c1", cwd: "/work/copy", workspaceId: "w" };
const settle = () => act(() => new Promise((r) => setTimeout(r, 30)));

/** A daemon with one shell at most, whose answers a test may change. */
function daemon() {
  const it = {
    calls: [] as [string, Record<string, unknown>][],
    sessions: [] as unknown[],
    answers: {} as Record<string, (p: Record<string, unknown>) => unknown>,
    named: (method: string) => it.calls.filter(([m]) => m === method).map(([, p]) => p),
  };
  const host = {
    async call(method: string, p: Record<string, unknown> = {}) {
      it.calls.push([method, p]);
      if (it.answers[method]) return it.answers[method](p);
      return method === "list_sessions" ? { you: "c", sessions: it.sessions } : null;
    },
  } as unknown as Host;
  return Object.assign(it, { host });
}

let root: Root;
let page: HTMLElement;
beforeEach(() => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  page = document.body.appendChild(document.createElement("div"));
  root = createRoot(page);
  Paper.slow = false;
});
afterEach(() => { act(() => root.unmount()); page.remove(); });

const show = (there: ReturnType<typeof daemon>, sessions: unknown[] = []) => {
  const shells = new Shells(there.host);
  const known = { known: { sessions } };
  const deck = { shells, watch: () => () => {}, read: () => known } as unknown as Deck;
  act(() => root.render(<div className="session"><textarea aria-label="Message" /><ShellToggle deck={deck} beside={BESIDE} /><ShellPanel deck={deck} beside={BESIDE} /></div>));
  return shells;
};
const click = async (label: string) => {
  act(() => [...page.querySelectorAll("button")].find((b) => b.ariaLabel === label || b.textContent === label)!.click());
  await settle();
};
const printed = (text: string, offset: number): Heard & { kind: "output" } => ({ kind: "output", session: "shell:c1", offset, data: btoa(text) });
const paper = (shells: Shells) => shells.of("c1")!.screen as unknown as Paper;

it("opens a shell where the session works, and ends it without touching the session", async () => {
  const there = daemon();
  const shells = show(there);
  await click("Shell");
  expect(there.named("start_shell_session")).toEqual([{ session: "shell:c1", cwd: "/work/copy", workspaceId: "w", cols: 80, rows: 20 }]);
  const drawn = paper(shells);
  expect(drawn.focused).toBe(1);
  await click("End the shell");
  expect(there.named("close_session")).toEqual([{ session: "shell:c1" }]);
  expect(page.querySelector(".shellbox")).toBeNull();
  expect(drawn.gone).toBe(true);
});

it("asks before it ends a command that runs", async () => {
  const there = daemon();
  there.answers.session_jobs = () => 1;
  show(there);
  await click("Shell");
  await click("End the shell");
  expect(page.textContent).toContain("A command is still running.");
  await click("Keep it");
  expect(there.named("close_session")).toEqual([]);
  await click("End the shell");
  await click("End it");
  expect(there.named("close_session")).toHaveLength(1);
});

it("hides and is found as it was, with the keyboard going along", async () => {
  const shells = show(daemon());
  await click("Shell");
  shells.hear(printed("one", 0));
  const before = paper(shells);
  const key = () => act(() => { window.dispatchEvent(new KeyboardEvent("keydown", { code: "Backquote", ctrlKey: true })); });
  key();
  await settle();
  expect(page.querySelector(".shellbox")).toBeNull();
  expect(document.activeElement?.tagName).toBe("TEXTAREA");
  expect(page.querySelector(".running")).not.toBeNull();
  shells.hear(printed(" two", 3));
  key();
  await settle();
  expect(paper(shells)).toBe(before);
  expect(before.text).toBe("one two");
  expect(before.focused).toBe(2);
});

it("finds one that was opened before the window was", async () => {
  const there = daemon();
  there.sessions = [{ session: "shell:c1", exit: null }];
  show(there, there.sessions);
  expect(page.querySelector(".running")).not.toBeNull();
  await click("Shell");
  expect(there.named("start_shell_session")).toEqual([]);
  expect(there.named("attach_session")).toEqual([{ session: "shell:c1", offset: 0 }]);
  expect(there.named("claim_session")).toHaveLength(1);
});

it("goes on after a lost connection from where it was, and prints nothing twice", async () => {
  const there = daemon();
  const shells = show(there);
  await click("Shell");
  shells.hear(printed("hello", 0));
  shells.restart();
  await settle();
  expect(there.named("attach_session")).toEqual([{ session: "shell:c1", offset: 5 }]);
  shells.hear(printed("lo you", 3));
  expect(paper(shells).text).toBe("hello you");

  // The daemon was started anew, and the shell is gone with the old one.
  there.answers.attach_session = () => { throw { code: "no-session", message: "no-session" }; };
  act(() => shells.restart());
  await settle();
  expect(page.textContent).toContain("It ended by itself.");
});

it("sends keys in the order they were typed, and takes a shell another window had", async () => {
  const there = daemon();
  const shells = show(there);
  await click("Shell");
  const sent: string[] = [];
  let mine = false;
  there.answers.claim_session = () => { mine = true; };
  there.answers.write_session = async ({ data }) => {
    await new Promise((r) => setTimeout(r, 5));
    if (!mine) throw { code: "not-owner", message: "not-owner" };
    sent.push(String(data));
  };
  for (const k of "ls\r") shells.of("c1")!.type(k);
  await settle();
  expect(sent.join("")).toBe("ls\r");
  expect(there.named("resize_session")).toEqual([{ session: "shell:c1", cols: 80, rows: 20 }]);
});

it("asks for no more than can be drawn", async () => {
  Paper.slow = true;
  const there = daemon();
  const shells = show(there);
  await click("Shell");
  const much = "x".repeat(700_000);
  shells.hear(printed(much, 0));
  expect(there.named("detach_session")).toEqual([]);
  shells.hear(printed(much, 700_000));
  expect(there.named("detach_session")).toHaveLength(1);
  paper(shells).undrawn.forEach((read) => read());
  expect(there.named("attach_session")).toEqual([{ session: "shell:c1", offset: 1_400_000 }]);
});

it("closes after `exit`, and says why it did not start", async () => {
  const there = daemon();
  const shells = show(there);
  await click("Shell");
  shells.of("c1")!.type("exit\r");
  await settle();
  act(() => shells.hear({ kind: "ended", session: "shell:c1" }));
  expect(page.querySelector(".shellbox")).toBeNull();

  there.answers.start_shell_session = () => { throw { code: "failed", message: "terminal-limit:8" }; };
  await click("Shell");
  expect(page.querySelector("[role=alert]")!.textContent).toBe("8 shells are open on this machine already. End one of them first.");
});
