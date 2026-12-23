// @vitest-environment jsdom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AskCard } from "../../src/next/AskCard";
import { blocksOf, summary, toolName } from "../../src/next/blocks";
import type { Ask, Item, Of } from "../../src/next/chat";
import { fakeHost } from "../../src/next/fake-host";
import { App } from "../../src/next/App";
import { Root as Window } from "../../src/next/Root";
import { Others, Sent, Started } from "../../src/next/Started";
import { Deck } from "../../src/next/deck";
import { below, tokens, type Session } from "../../src/next/model";
import { news } from "../../src/next/notices";

let at: HTMLElement;
let root: Root;
beforeEach(() => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  at = document.body.appendChild(document.createElement("div"));
  root = createRoot(at);
});
afterEach(() => { act(() => root.unmount()); at.remove(); });

const button = (name: string) => [...at.querySelectorAll("button")].find((b) => (b.getAttribute("aria-label") ?? b.textContent) === name)!;
const press = (name: string) => act(async () => { button(name).click(); await new Promise((r) => setTimeout(r, 20)); });
const session = (id: string, more: Partial<Session> = {}): Session => ({
  id, kind: "chat", title: id, status: "working", workspace: null, cwd: "/", startedMs: 0, scheduled: false, exit: null, task: null, agent: null, parent: null, spent: 0, ...more,
});

const plan: Ask = {
  id: "p", item: null, tool: "mcp__cowork__start_sessions", reason: null, by: null, canAlways: false, about: "plan",
  input: { tree: { spent: 0, budget: 2e6 }, sessions: [
    { title: "Look", prompt: "Look at it", task: false, project: "Shop", runtime: "Codex", profile: null, model: null },
    { title: "Change", prompt: "Change it", task: true, project: "Bank", runtime: "Claude Code", profile: "Small", model: "haiku" },
  ] },
};

it("a plan says who does what, where and in what, and is approved as a whole", async () => {
  const answer = vi.fn(async () => {});
  act(() => root.render(<AskCard ask={plan} cwd="/" answer={answer} />));
  const said = at.textContent!;
  for (const part of ["Start 2 sessions?", "Shop · Codex", "Reads only", "Bank · Small · haiku", "Changes code on its own branch", "used 2M tokens"]) expect(said).toContain(part);
  expect(said).not.toContain("Allow in this chat");
  await press("Start all 2");
  expect(answer).toHaveBeenCalledWith({ allow: true });
});

it("more tokens are asked for as that, and a no lets them finish", async () => {
  const answer = vi.fn(async () => {});
  act(() => root.render(<AskCard ask={{ ...plan, about: "budget", tool: "Read", input: {}, reason: "They have used 2M." }} cwd="/" answer={answer} />));
  expect(at.textContent).toContain("Let the started sessions go on?");
  await press("Finish with what there is");
  expect(answer).toHaveBeenCalledWith({ allow: false, message: expect.stringContaining("Finish now") });
});

const tool = (id: number, name: string, progress: Of<"tool">["progress"], output: string | null = null): Item =>
  ({ id, kind: "tool", tool: `mcp__cowork__${name}`, input: {}, progress, output });

it("sessions that wrote enough to each other are let go on, with the next message in view", async () => {
  const answer = vi.fn(async () => {});
  act(() => root.render(<AskCard ask={{ ...plan, about: "messages", tool: "mcp__cowork__send_message", input: { to: "x", text: "And you?" }, reason: "They have sent 20." }} cwd="/" answer={answer} />));
  for (const part of ["go on writing to each other?", "They have sent 20.", "And you?"]) expect(at.textContent).toContain(part);
  await press("Go on");
  expect(answer).toHaveBeenCalledWith({ allow: true });
});

it("a new issue is shown as it would read, and filed only when that is wanted", async () => {
  const answer = vi.fn(async () => {});
  const ask = { ...plan, about: undefined, tool: "mcp__cowork__create_issue", input: { title: "Tooltips overlap", body: "On **hover**." }, reason: "In the GitHub issues of acme/shop." };
  act(() => root.render(<AskCard ask={ask} cwd="/" answer={answer} />));
  for (const part of ["File this issue?", "Tooltips overlap", "On hover.", "In the GitHub issues of acme/shop."]) expect(at.textContent).toContain(part);
  expect(at.querySelector("strong")!.textContent).toBe("hover");
  expect(at.textContent).not.toContain("Allow in this chat");
  await press("File it");
  expect(answer).toHaveBeenCalledWith({ allow: true });
});

it("an issue to be moved is called what it is called, and a no is one", async () => {
  const answer = vi.fn(async () => {});
  act(() => root.render(<AskCard ask={{ ...plan, about: undefined, tool: "mcp__cowork__move_issue", input: { id: "01J", title: "The pill blinks", state: "Done" } }} cwd="/" answer={answer} />));
  for (const part of ["Move this issue to Done?", "The pill blinks"]) expect(at.textContent).toContain(part);
  await press("Don't move");
  expect(answer).toHaveBeenCalledWith({ allow: false, message: "" });
});

it("a comment is shown with what it is on, and a part with what it goes under", async () => {
  const answer = vi.fn(async () => {});
  act(() => root.render(<AskCard ask={{ ...plan, about: undefined, tool: "mcp__cowork__comment_on_issue", input: { id: "SHOP-1", title: "The pill blinks", body: "It is the **timer**." }, reason: "On SHOP-1 at acme.atlassian.net, under your name." }} cwd="/" answer={answer} />));
  for (const part of ["Write this comment?", "The pill blinks", "It is the timer.", "under your name"]) expect(at.textContent).toContain(part);
  await press("Write it");
  expect(answer).toHaveBeenCalledWith({ allow: true });
  act(() => root.render(<AskCard ask={{ ...plan, about: undefined, tool: "mcp__cowork__add_part", input: { title: "Tooltips overlap", body: "" }, reason: "As a part of SHOP-1 “The pill blinks” at acme.atlassian.net." }} cwd="/" answer={answer} />));
  for (const part of ["File this issue?", "As a part of SHOP-1"]) expect(at.textContent).toContain(part);
  const issue = { id: "SHOP-9", title: "Tooltips overlap", url: "https://acme.atlassian.net/browse/SHOP-9" };
  expect(blocksOf([tool(1, "add_part", "done", JSON.stringify({ created: issue })), tool(2, "comment_on_issue", "done", JSON.stringify({ commented: issue }))]))
    .toMatchObject([{ tracked: { issue } }, { tracked: { issue, said: true } }]);
});

it("an issue that was filed or moved is a line of its own, and one that was not is a step", () => {
  const issue = { id: "57", title: "Tooltips overlap", url: "https://github.com/acme/shop/issues/57" };
  const blocks = blocksOf([
    tool(1, "create_issue", "done", JSON.stringify({ created: issue })), tool(2, "create_issue", "done", JSON.stringify({ created: { title: "Unnamed" } })),
    tool(3, "move_issue", "done", JSON.stringify({ moved: issue, state: "closed" })), tool(4, "move_issue", "running"), tool(5, "create_issue", "failed", "no"),
  ]);
  expect(blocks.map((b) => b.kind)).toEqual(["tracked", "tracked", "tracked", "steps"]);
  expect(blocks.slice(0, 3)).toMatchObject([{ tracked: { issue } }, { tracked: { issue: { id: "", title: "Unnamed" } } }, { tracked: { issue, state: "closed" } }]);
});

it("a message that was sent is shown as one, and one that was not is a step", () => {
  const sent = { ...tool(1, "send_message", "done", JSON.stringify({ id: "m", to: "b", title: "B" })), input: { to: "b", text: "Hello" } } as Item;
  const blocks = blocksOf([sent, tool(2, "send_message", "running"), tool(3, "send_message", "failed", "no")]);
  expect(blocks.map((b) => b.kind)).toEqual(["sent", "steps"]);
  expect(blocks[0]).toMatchObject({ sent: { id: "m", to: "b", title: "B", text: "Hello" } });
});

it("a call that started sessions shows them, and one that did not is a step like any other", () => {
  const started = [{ id: "a", title: "A", project: null }];
  const blocks = blocksOf([
    tool(0, "list_projects", "done"), tool(1, "start_sessions", "running"), tool(6, "wait_for_sessions", "running"), tool(2, "start_sessions", "done", JSON.stringify({ started })),
    tool(3, "start_sessions", "failed", "The person refused this."), tool(4, "wait_for_sessions", "done", "{}"), tool(5, "start_sessions", "done", "not JSON"),
  ]);
  expect(blocks.map((b) => b.kind)).toEqual(["started", "steps"]);
  expect(blocks[0]).toMatchObject({ started });
  expect(summary([tool(4, "wait_for_sessions", "done") as Of<"tool">])).toBe("Waited for its sessions");
  expect(toolName("mcp__cowork__start_sessions")).toBe("Start sessions");
});

it("what is below a session is what it set off, and tokens are said in few digits", () => {
  const all = [session("r"), session("a", { parent: "r" }), session("b", { parent: "a" }), session("x", { parent: "gone" })];
  expect(below(all, "r").map((s) => s.id)).toEqual(["a", "b"]);
  expect([950, 38_400, 999_600, 1_240_000, 2_000_000].map(tokens)).toEqual(["950", "38k", "1M", "1.2M", "2M"]);
});

it("the end of a started session is told only when nobody waits for it", () => {
  const child = session("c", { parent: "p", status: "finished" });
  expect(news("working", child, "all", [session("p"), child])).toBeNull();
  expect(news("working", child, "all", [session("p", { status: "idle" }), child])).toBe("Finished");
  expect(news("working", { ...child, status: "needsYou" }, "all", [session("p"), child])).toBe("Needs your answer");
});

it("a session shows what it started and leads there and back, and asks which to stop", async () => {
  const deck = new Deck(fakeHost(new URLSearchParams()));
  const calls = vi.spyOn(deck.host, "call");
  await act(async () => { root.render(<App deck={deck} />); await deck.connect(); });
  const row = (title: string) => [...at.querySelectorAll<HTMLElement>(".sidebar .row")].find((r) => r.textContent!.includes(title))!;
  expect(row("Find “customer” in the relay").parentElement!.className).toBe("sub");
  expect(row("Find “customer” in billing").parentElement!.className, "it is in another project").toBe("");
  const open = (el: HTMLElement) => act(async () => { el.click(); await new Promise((r) => setTimeout(r, 80)); });
  await open(row("Rename a customer everywhere"));
  expect(at.querySelector(".started")!.textContent).toContain("1.2M tokens");
  await press("Stop");
  expect(at.querySelector(".stop-which")!.textContent).toContain("It started 2 sessions still at work: Find “customer” in billing, Find “customer” in deploy.");
  await press("Cancel");
  expect(calls.mock.calls.some(([m]) => m === "stop_conversation")).toBe(false);
  await open([...at.querySelectorAll<HTMLElement>(".started button")][1]);
  expect(at.querySelector(".me.theirs")!.textContent).toContain("From Rename a customer everywhere");
  await press("Started by Rename a customer everywhere");
  await press("Stop");
  await press("Stop all of them");
  expect(calls.mock.calls.find(([m]) => m === "stop_conversation")![1]).toMatchObject({ below: true });
  expect(at.querySelector(".stop-which")).toBeNull();
});

it("a message to a busy session waits in view of both, until the person removes it or lets it in", async () => {
  const deck = new Deck(fakeHost(new URLSearchParams()));
  await act(async () => { root.render(<App deck={deck} />); await deck.connect(); });
  const open = (title: string) => act(async () => {
    [...at.querySelectorAll<HTMLElement>(".sidebar .row")].find((r) => r.textContent!.includes(title))!.click();
    await new Promise((r) => setTimeout(r, 80));
  });
  await open("Rename a customer everywhere");
  const sent = () => [...at.querySelectorAll(".me.theirs")].find((m) => m.textContent!.includes("archived"))!;
  expect(sent().textContent).toContain("To Find “customer” in billing");
  expect(sent().textContent).toContain("Waits to be read");
  await open("Find “customer” in billing");
  const queue = at.querySelector(".queue")!;
  expect(queue.textContent).toContain("Rename a customer everywhere");
  expect([...queue.querySelectorAll("button")].map((b) => b.textContent)).toEqual(["Remove", "Send now"]);
  await press("Send now");
  expect(at.querySelector(".queue")).toBeNull();
  expect([...at.querySelectorAll(".me.theirs")].pop()!.textContent).toContain("From Rename a customer everywhere");
});

it("one on another machine is shown beside what started it, and there and back is one step", async () => {
  act(() => root.render(<Window hostFor={(machine) => fakeHost(new URLSearchParams(), machine)} />));
  await act(() => new Promise((r) => setTimeout(r, 700)));
  const click = (el: Element, ms = 80) => act(async () => { (el as HTMLElement).click(); await new Promise((r) => setTimeout(r, ms)); });
  await click([...at.querySelectorAll(".sidebar .row")].find((r) => r.textContent!.includes("Rename a customer everywhere"))!);
  const far = () => [...at.querySelectorAll<HTMLButtonElement>(".started button")][2];
  expect(far().textContent).toContain("deploy on build-server · Working · 212k tokens");
  const wrote = [...at.querySelectorAll(".me.theirs")].find((m) => m.textContent!.includes("old scripts"))!;
  expect(wrote.querySelector(".from")!.textContent).toBe("To Find “customer” in deployon build-serverWaits to be read");
  await press("Stop");
  expect(at.querySelector(".stop-which")!.textContent).toContain("2 sessions still at work: Find “customer” in billing, Find “customer” in deploy");
  await press("Cancel");
  await click(far());
  await act(() => new Promise((r) => setTimeout(r, 700)));
  expect(at.querySelector(".bar h2")!.textContent).toBe("Find “customer” in deploy");
  expect(at.querySelector(".me.theirs")!.textContent).toContain("From Rename a customer everywhereon workstation");
  await click(button("Started by a session on workstation"), 100);
  expect(at.querySelector(".bar h2")!.textContent).toBe("Rename a customer everywhere");
});

it("a machine that is out of reach leaves its sessions as they were, and what is written to them waits for it", () => {
  const far = session("f", { on: { id: "s", name: "Server" }, away: true, spent: 5000 });
  const sent = { id: "m", to: "f", title: "Far", text: "Hello", machine: "Server" };
  act(() => root.render(
    <Others value={{ sessions: [], far: [far], waiting: ["m"], open: () => null }}>
      <Started started={[{ id: "f", title: "Far", project: "Bank", machine: "Server" }]} /><Sent sent={sent} />
    </Others>));
  const row = at.querySelector<HTMLButtonElement>(".started button")!;
  expect(row.textContent).toContain("Bank on Server · Out of reach");
  expect([row.title, row.disabled]).toEqual(["Server cannot be reached now. This was working when last heard of.", true]);
  expect(at.querySelector(".waits")!.textContent).toBe("Waits for Server");
});
