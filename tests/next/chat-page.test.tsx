// @vitest-environment jsdom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { App } from "../../src/next/App";
import { Deck } from "../../src/next/deck";
import { fakeHost } from "../../src/next/fake-host";

let root: Root;
let page: HTMLElement;

beforeEach(async () => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  vi.useFakeTimers();
  localStorage.clear();
  page = document.body.appendChild(document.createElement("div"));
  root = createRoot(page);
  const deck = new Deck(fakeHost(new URLSearchParams()));
  act(() => root.render(<App deck={deck} />));
  await act(async () => {
    void deck.connect();
    await vi.advanceTimersByTimeAsync(400);
  });
});
afterEach(() => {
  act(() => root.unmount());
  page.remove();
  vi.useRealTimers();
});

const wait = (ms: number) => act(() => vi.advanceTimersByTimeAsync(ms));
const button = (text: string, within: ParentNode = page) => {
  const found = [...within.querySelectorAll("button")].find((b) => b.textContent?.includes(text) || b.ariaLabel === text);
  if (!found) throw new Error(`no button ${text}`);
  return found;
};
const click = async (text: string, within?: ParentNode) => {
  act(() => button(text, within).click());
  await wait(50);
};
const area = () => page.querySelector("textarea")!;
/** As React hears a person type. */
const type = (into: HTMLInputElement | HTMLTextAreaElement, text: string) => act(() => {
  Object.getOwnPropertyDescriptor(Object.getPrototypeOf(into), "value")!.set!.call(into, text);
  into.dispatchEvent(new Event("input", { bubbles: true }));
});
const press = async (key: string, more: KeyboardEventInit = {}) => {
  act(() => { area().dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true, ...more })); });
  await wait(50);
};
const say = async (text: string) => {
  type(area(), text);
  await press("Enter");
};
const feed = () => page.querySelector(".feed")!.textContent;
const asks = () => page.querySelectorAll(".ask");

it("begins a chat in the workspace it was asked for in, and stays with it", async () => {
  await click("New in harbor");
  await click("Chat", page.querySelector(".segments")!);
  expect(page.querySelector("select")!.selectedOptions[0].textContent).toBe("harbor");
  await say("What is in here?");
  expect(page.querySelector("main h2")?.textContent).toBe("What is in here?");
  expect(page.querySelector("main .place")?.textContent).toBe("harbor");
  expect(feed()).toContain("Thinking");
  await wait(5000);
  expect(feed()).toContain("Reading it again before each attempt");
  expect(area().value).toBe("");
});

it("sends with Enter alone, and not while a word is being composed", async () => {
  await click("Why do we retry");
  type(area(), "One");
  await press("Enter", { shiftKey: true });
  await press("Enter", { isComposing: true });
  expect(area().value).toBe("One");
  await press("Enter");
  expect(area().value).toBe("");
  expect(feed()).toContain("One");
});

it("keeps what is not sent yet while something else is looked at", async () => {
  await click("Why do we retry");
  type(area(), "Half a th");
  await click("What broke last night");
  expect(area().value).toBe("");
  await click("Why do we retry");
  expect(area().value).toBe("Half a th");
  type(area(), "");
});

it("holds a message for the agent, and gives it back to be changed", async () => {
  await click("Why do we retry");
  await say("First");
  await say("Second");
  expect(page.querySelector(".queue")?.textContent).toContain("Second");
  type(area(), "Third");
  await click("Edit");
  expect(page.querySelector(".queue")).toBeNull();
  expect(area().value).toBe("Second\n\nThird");
  type(area(), "");
});

it("stops the agent, and keeps what waits until it is told to send it", async () => {
  await click("Why do we retry");
  await say("First");
  await say("Second");
  await click("Stop", page.querySelector("main")!);
  expect(feed()).toContain("Stopped.");
  expect(page.querySelector('[aria-label="Stop"]')).toBeNull();
  await click("Send now");
  expect(page.querySelector(".queue")).toBeNull();
  expect([...page.querySelectorAll(".me")].pop()?.textContent).toBe("Second");
});

it("answers what the agent asks", async () => {
  await click("New");
  await click("Chat", page.querySelector(".segments")!);
  await say("Please ask");
  await wait(1000);
  expect(asks()).toHaveLength(2);
  expect(button("Answer").disabled).toBe(true);
  act(() => asks()[0].querySelector<HTMLInputElement>("input[type=radio]")!.click());
  expect(button("Answer").disabled).toBe(false);
  // What is written instead goes before what was picked.
  type(asks()[0].querySelector<HTMLInputElement>(".field")!, "Neither");
  expect(asks()[0].querySelector("input:checked")).toBeNull();
  await click("Answer");
  expect(asks()).toHaveLength(1);
  expect(page.querySelector(".answered dd")?.textContent).toBe("Neither");
  await click("Allow once");
  await wait(1000);
  expect(asks()).toHaveLength(0);
  expect(feed()).toContain("That is what I needed to know.");
});

it("deletes a chat at the second press, and goes back to the overview", async () => {
  await click("What broke last night");
  await click("Delete this chat");
  expect(document.activeElement).toBe(button("Keep", page.querySelector(".sure")!));
  await click("Keep", page.querySelector(".sure")!);
  await click("Delete this chat");
  await click("Delete", page.querySelector(".sure")!);
  await wait(400);
  expect(page.textContent).not.toContain("What broke last night");
  expect(page.querySelector("main h3")).not.toBeNull();
});

const bar = () => page.querySelector(".bar")!.textContent;

it("begins a task in a copy of its own", async () => {
  await click("New in harbor");
  expect(page.querySelector("main h2")?.textContent).toBe("What needs doing?");
  expect([...page.querySelectorAll("option")].map((o) => o.value)).not.toContain("");
  await say("Show the status");
  expect(feed()).toContain("Making a copy of the project");
  expect(bar()).toContain("a-new-branch");
  expect(page.textContent).not.toContain("Mark done");
  await wait(5000);
  expect(button("Mark done")).toBeTruthy();
});

it("begins a task from an open issue, named after it and linked to it", async () => {
  await click("New in atlas");
  await wait(50);
  const issue = page.querySelector<HTMLSelectElement>('select[aria-label="Issue"]')!;
  expect([...issue.options].map((o) => o.textContent)).toEqual(["no issue", "#204 Links to a renamed note break silently", "#201 Importing a vault twice duplicates its tags"]);
  act(() => { issue.value = "201"; issue.dispatchEvent(new Event("change", { bubbles: true })); });
  expect(area().value).toBe("Do what the issue asks.");
  await press("Enter");
  expect(page.querySelector("main h2")?.textContent).toBe("Importing a vault twice duplicates its tags");
  expect(feed()).toContain("The work of issue #201.");
  const link = page.querySelector<HTMLAnchorElement>(".bar .issue a")!;
  expect([link.textContent, link.getAttribute("href")]).toEqual(["Issue #201", "https://github.com/acme/atlas/issues/201"]);
});

it("offers no issues where the tracker has none", async () => {
  await click("New in harbor");
  await wait(50);
  expect(page.querySelector('select[aria-label="Issue"]')).toBeNull();
});

it("makes a chat a task, and leaves the chat", async () => {
  await click("Why do we retry");
  await click("Make a task");
  expect(area().value).toBe("Do what we agreed.");
  await press("Enter");
  expect(feed()).toContain("Goes on from the chat");
  expect([...page.querySelectorAll("nav .row")].filter((r) => r.textContent?.includes("Why do we retry"))).toHaveLength(2);
});

it("puts a task away, says what stays, and takes it up again", async () => {
  await click("Read the refund again");
  expect(page.querySelector<HTMLElement>(".branch")!.title).toContain("2 commits, 1 not committed");
  await click("Mark done");
  expect(feed()).toContain("Its copy stays, because it holds a file that is not committed.");
  expect(bar()).toContain("Done");
  const row = () => [...page.querySelectorAll("nav .row")].some((r) => r.textContent?.includes("Read the refund again"));
  expect(row()).toBe(true);
  await click("Overview");
  expect(row()).toBe(false);
  act(() => button("Read the refund again", page.querySelector("main")!).click());
  await wait(50);
  await say("One more thing");
  expect(bar()).toContain("Working");
  await click("Overview");
  expect(row()).toBe(true);
});

it("says what deleting a task loses", async () => {
  await click("Read the refund again");
  await click("Delete this task");
  expect(page.querySelector(".sure")?.textContent).toContain("Delete this task and a file that is not committed?");
  await click("Delete", page.querySelector(".sure")!);
  await wait(400);
  expect(page.textContent).not.toContain("Read the refund again");
});

it("drafts a recipe that nothing runs until it is saved, and holds a pull request by its checks", async () => {
  await click("Settings of relay");
  expect(page.querySelector("main")!.textContent).toContain("A draft read from the project");
  const [files, , checks] = page.querySelectorAll<HTMLTextAreaElement>(".recipe textarea");
  expect(files.value).toBe(".env");
  type(checks, "npm run lint\n\n  npx vitest run  \n");
  await click("Save and use it");
  expect(page.querySelector("main")!.textContent).toContain("Saved");
  expect(checks.value).toBe("npm run lint\nnpx vitest run");
  expect(button("Save").disabled).toBe(true);

  await click("Read the refund again");
  await click("Prepare PR", page.querySelector(".bar")!);
  expect(page.querySelector(".round")!.textContent).toContain("Running the project's checks");
  expect(page.querySelector(".bar .word")!.textContent).toBe("Working");
  await wait(700);
  expect(page.querySelector(".round h3")!.textContent).toContain("Before the pull request: held");
  expect(page.querySelector(".waiting")!.textContent).toContain("The project's checks failed");
  const checked = page.querySelector(".checks")!;
  expect(checked.querySelector("h3")!.textContent).toBe("1 of 2 checks failed");
  const [passed, failed] = checked.querySelectorAll("details");
  expect([passed.open, failed.open]).toEqual([false, true]);
  expect(failed.textContent).toContain("npx vitest run");
  expect(failed.querySelector("pre")!.textContent).toContain("expected 0 to be null");

  await click("Settings of relay");
  await click("Forget it");
  expect(page.querySelector("main")!.textContent).toContain("Forgotten");
});

const round = () => page.querySelector(".round")!;
const passes = () => [...round().querySelectorAll("li")].map((li) => li.textContent!.replace(/Skip$/, ""));

it("runs a project's reviews in order, leaves what they found on its lines, and offers the pull request", async () => {
  await click("Read the refund again");
  await click("Prepare PR");
  await wait(700);
  expect(passes()).toEqual(["CorrectnessReading the changes", "MoneyWaits", "TestsWaits"]);
  // Who reads is under the task for as long as they do, and the task is at work.
  expect(page.querySelector(".sidebar")!.textContent).toContain("Review: Correctness");
  expect(page.querySelector(".bar .word")!.textContent).toBe("Working");
  expect([...page.querySelectorAll(".bar button")].some((b) => b.textContent === "Prepare PR")).toBe(false);
  await click("Skip Tests");
  await wait(3100);
  expect(passes()).toEqual(["Correctness1 for you", "MoneyThe agent fixes 1 thing", "TestsSkipped"]);
  await wait(1600);
  expect(passes()[1]).toBe("Money1 for the agent, 1 for you");
  expect(page.querySelector(".sidebar")!.textContent).not.toContain("Review:");
  expect(page.querySelector(".bar .word")!.textContent).toBe("Needs you");
  expect(page.querySelector(".waiting")!.textContent).toContain("Ready for a pull request.");

  await click("See 2 notes");
  await wait(100);
  const noted = () => [...page.querySelectorAll(".noted")];
  expect(noted()).toHaveLength(2);
  // On its own line, though that line has moved.
  expect(noted()[1].previousElementSibling!.textContent).toContain("await pause(n);");
  await click("Dismiss", noted()[0]);
  await wait(400);
  expect(noted()).toHaveLength(1);
  await click("Ask the agent for it", noted()[0]);
  await wait(400);
  expect(noted()).toHaveLength(0);
  expect(page.querySelector(".said")!.textContent).toContain("The last try waits for 32 seconds");
  await click("Send to the agent");
  expect(feed()).toContain("About your changes, in src/refunds/retry.ts");
});

it("stops a round, and goes on with it where it was", async () => {
  await click("Read the refund again");
  await click("Prepare PR");
  await wait(2300);
  await click("Stop", round());
  expect(round().querySelector("h3")!.textContent).toContain("stopped");
  await wait(3000);
  expect(passes()[0]).toBe("Correctness1 for you");
  await click("Go on", round());
  await wait(5600);
  expect(round().querySelector("h3")!.textContent).toContain("all through");
});

it("sets up a project's reviews, in an order of its own", async () => {
  await click("Settings of atlas");
  const part = () => page.querySelector(".reviews-part")!;
  const names = () => [...part().querySelectorAll<HTMLInputElement>(".first input")].map((i) => i.value);
  await click("Correctness", part());
  await click("Security", part());
  await click("One of your own", part());
  await click("Move Security up", part());
  await click("Remove review 3", part());
  expect(names()).toEqual(["Security", "Correctness"]);
  await click("Save the reviews", part());
  expect(part().textContent).toContain("Saved. They run when you prepare a pull request.");
  await click("Overview");
  await click("Settings of atlas");
  expect(names()).toEqual(["Security", "Correctness"]);
  expect([...part().querySelectorAll(".add-review button")].map((b) => b.textContent)).toEqual(["Tests", "Simplicity", "One of your own"]);
});

it("puts what a pull request waits for to the person, with one thing to do", async () => {
  await click("Keep the order of imported notes");
  expect(bar()).toContain("#208checks failed");
  expect(page.querySelector(".bar .word")!.textContent).toBe("Needs you");
  const waiting = page.querySelector(".waiting")!;
  expect(waiting.textContent).toContain("Checks failed on #208: test (macos).");
  await click("Fix it", waiting);
  expect(feed()).toContain("The checks of pull request #208 failed");
  await wait(5000);
  expect(page.querySelector(".waiting")).toBeNull();
  expect(page.querySelector(".bar .word")!.textContent).toBe("In review");

  await click("Index notes by their headings");
  expect(bar()).toContain("#212checks passed");
  expect(page.querySelector(".bar .pull:not(.issue) a")!.getAttribute("href")).toBe("https://github.com/acme/atlas/pull/212");
});

it("adds an agent to a task, shows it under the task, and what became of its work", async () => {
  await click("Index notes by their headings");
  const merges = [...page.querySelectorAll(".merge")];
  expect(merges.map((m) => m.querySelector(".cut")!.textContent)).toEqual([
    "Brought in the work of agent 2: tests/headings.test.ts, tests/fixtures/deep.md",
    "The work of agent 2 conflicts in src/index.ts. Agent 2 is settling it.",
    "Brought in the work of agent 2: src/index.ts, and the conflict settled",
  ]);
  expect((merges[1] as HTMLDetailsElement).open).toBe(true);
  expect(merges[1].querySelector("pre")!.textContent).toContain("<<<<<<< index-headings");
  expect(merges[2].querySelector("pre")!.textContent).toContain('+    .normalize("NFC").trim().toLowerCase();');

  const nav = () => [...page.querySelectorAll("nav li")].map((li) => `${li.className}:${li.textContent}`);
  expect(nav()).toContain("sub:Write tests for nested headings2");
  expect(nav().indexOf("sub:Write tests for nested headings2")).toBe(nav().findIndex((r) => r.includes("Index notes")) + 1);

  await click("Add an agent");
  expect(page.querySelector("main h2")?.textContent).toBe("Another agent on this task");
  await say("Measure the index on a large vault");
  expect(bar()).toContain("Agent 3");
  expect(bar()).not.toContain("Mark done");
  expect(page.querySelector(".bar [aria-label^='Delete']")).toBeNull();
  expect(nav()).toContain("sub:Measure the index on a large vault3");
});

it("starts a project strict, and lets the person say what its agents do without asking", async () => {
  await click("Settings of relay");
  const rules = () => page.querySelector<HTMLElement>(".rules")!;
  expect(rules().textContent).toContain("so the project is strict");
  const pressed = () => [...rules().querySelectorAll(".rule")].map((r) => r.querySelector("[aria-pressed=true]")!.textContent);
  expect(pressed()).toEqual(["Ask me", "Ask me", "Ask me", "Ask me", "Ask me", "Off", "Off"]);
  const push = rules().querySelector('[aria-label="Push commits"]')!;
  await click("Go ahead", push);
  await click("Save the rules");
  expect(rules().textContent).toContain("Saved. They hold from the agents' next step.");
  expect(pressed()[0]).toBe("Go ahead");
  expect(rules().textContent).toContain("who may see the code");
  expect(button("Save", rules()).disabled).toBe(true);
});

it("makes an agent profile that keeps no key, and starts a project's agents with it", async () => {
  await click("Settings of relay");
  const agent = () => page.querySelector<HTMLElement>(".agent-part")!;
  const chosen = () => [...agent().querySelectorAll<HTMLInputElement>("input[type=radio]")].map((r) => r.checked);
  const field = (name: string) => [...agent().querySelectorAll(".entry")]
    .find((f) => f.querySelector(".name")?.textContent === name)!.querySelector<HTMLInputElement>("input, textarea")!;
  expect(agent().textContent).toContain("Claude Code's own settings");
  expect(chosen()).toEqual([true]);

  await click("New profile", agent());
  type(field("Name"), "Work");
  type(field("Model"), "claude-sonnet-5-5");
  await click("A command", agent());
  expect(field("Given as").value).toBe("ANTHROPIC_API_KEY");
  type(field("Command"), "echo sk-ant-api03-abcdefghijklmnopqrstuv");
  await click("Save the profile", agent());
  expect(agent().querySelector("[role=alert]")!.textContent).toContain("a profile does not keep keys");

  type(field("Command"), "secret-tool lookup service anthropic");
  await click("Asks before changes", agent());
  await click("Save the profile", agent());
  expect(agent().textContent).toContain("Saved. This project's next agents start with Work.");
  expect(chosen()).toEqual([false, true]);
  expect(agent().querySelector(".profile:last-child .dim")!.textContent)
    .toBe("Claude Code · claude-sonnet-5-5 · asks before changes · key from a command");

  await click("Change Work", agent());
  expect(field("Command").value).toBe("secret-tool lookup service anthropic");
  await click("Remove it", agent());
  expect(agent().textContent).toContain("Work is removed");
  expect(chosen()).toEqual([true]);
});

it("makes a profile for Codex, and says when the project's rules keep it out", async () => {
  await click("Settings of relay");
  const agent = () => page.querySelector<HTMLElement>(".agent-part")!;
  const field = (name: string) => [...agent().querySelectorAll(".entry")].find((f) => f.querySelector(".name")?.textContent === name);
  await click("New profile", agent());
  await click("A command", agent());
  const runtime = field("Runtime")!.querySelector("select")!;
  await act(async () => {
    runtime.value = "codex";
    runtime.dispatchEvent(new Event("change", { bubbles: true }));
  });
  expect(field("Given as")!.querySelector("input")!.value).toBe("OPENAI_API_KEY");
  await click("Its own login", agent());
  type(field("Name")!.querySelector("input")!, "Cx");
  await click("Save the profile", agent());
  expect(agent().querySelector("[role=alert]")!.textContent).toContain("rules do not let Codex work on it");
  expect(agent().querySelector(".profile:last-child .dim")!.textContent).toBe("Codex · its own model · its own login");
});

it("sends a project's code to another server only once its rules name that", async () => {
  await click("Settings of relay");
  const [agent, rules] = [".agent-part", ".rules"].map((s) => () => page.querySelector<HTMLElement>(s)!);
  const field = (name: string) => [...agent().querySelectorAll(".entry")].find((f) => f.querySelector(".name")?.textContent === name)!.querySelector("input")!;
  expect(rules().textContent).not.toContain("Where its code may go");
  await click("New profile", agent());
  type(field("Name"), "Router");
  type(field("Endpoint"), "https://openrouter.ai/api");
  await click("Save the profile", agent());
  expect(agent().querySelector("[role=alert]")!.textContent).toContain("rules do not let its code go to openrouter.ai");
  const box = [...rules().querySelectorAll<HTMLInputElement>(".check input")].pop()!;
  expect(box.closest("label")!.textContent).toBe("openrouter.ai Router");
  expect(box.checked).toBe(false);
  await act(async () => { box.click(); });
  await click("Save the rules", rules());
  await click("Remove it", (await click("Change Router", agent()), agent()));
  expect(rules().textContent).toContain("no profile uses it now");
});

it("shows what each profile has left only where that is the login it uses", async () => {
  await click("Settings of relay");
  const agent = () => page.querySelector<HTMLElement>(".agent-part")!;
  const left = () => [...agent().querySelectorAll(".profile")].map((p) => [...p.querySelectorAll(".dim")].pop()!.textContent);
  expect(left()).toEqual(["Current session 34% used · Current week 78% used"]);
  await click("New profile", agent());
  await click("A command", agent());
  const field = (name: string) => [...agent().querySelectorAll(".entry")]
    .find((f) => f.querySelector(".name")?.textContent === name)!.querySelector<HTMLInputElement>("input, textarea")!;
  type(field("Name"), "Work");
  type(field("Command"), "secret-tool lookup service anthropic");
  await click("Save the profile", agent());
  expect(left()[1]).toBe("Paid by its key, for which Claude Code reports no limits");
});

it("says of each session what it runs in and how far it goes without asking", async () => {
  await click("Why do we retry refunds");
  expect(page.querySelector(".how")!.textContent).toBe("Claude Code · Reads only");
  await click("Read the refund again before each attempt");
  expect(page.querySelector(".how")!.textContent).toBe("Claude Code · Works freely in its copy");
});

it("shows what a task has changed, and sends the agent what is said about its lines", async () => {
  await click("Read the refund again before each attempt");
  await click("Changes", page.querySelector(".bar")!);
  const files = () => [...page.querySelectorAll(".file .line")].map((f) => f.textContent);
  expect(files()).toEqual(["src/refunds/retry.ts+9 −4", "tests/refunds/retry.test.tsnew+8 −0", "docs/refunds.mdrenamed+0 −0", "docs/flow.pngnot text"]);
  expect(page.querySelectorAll(".codeline.added")).toHaveLength(17);

  const line = "added, line 23: ";
  await click([...page.querySelectorAll("button")].find((b) => b.ariaLabel?.startsWith(line))!.ariaLabel!);
  type(area(), "Say which version.");
  await press("Enter");
  expect(page.querySelector(".said")!.textContent).toBe("Say which version.");
  expect(page.querySelector(".tell")!.textContent).toContain("1 comment not sent");

  // It is still there after a look at something else.
  await click("Overview");
  await click("Read the refund again before each attempt", page.querySelector("main")!);
  await click("Changes", page.querySelector(".bar")!);
  await click("Send to the agent");
  expect(feed()).toContain("About your changes, in src/refunds/retry.ts, line 23:");
  expect(feed()).toContain("Say which version.");
  await click("Changes", page.querySelector(".bar")!);
  expect(page.querySelector(".said")).toBeNull();
});

it("edits a file by hand, and never over what the agent wrote meanwhile", async () => {
  await click("Read the refund again before each attempt");
  await click("Changes", page.querySelector(".bar")!);
  await click("Open a file");
  type(page.querySelector<HTMLInputElement>(".seek input")!, "model");
  await click("src/refunds/model.ts", page.querySelector(".seek")!);
  expect(area().value).toContain("export interface Refund");
  expect(button("Save").disabled).toBe(true);
  const save = async () => {
    // As with a Cyrillic layout.
    act(() => { area().dispatchEvent(new KeyboardEvent("keydown", { key: "ы", code: "KeyS", ctrlKey: true, bubbles: true, cancelable: true })); });
    await wait(50);
  };
  type(area(), "// for the agent\n");
  await save();
  expect(page.querySelector(".edit")!.textContent).toContain("Saved.");

  type(area(), "// mine\n");
  await click("Back");
  await click("src/refunds/model.ts", page.querySelector(".left")!);
  expect(area().value).toBe("// mine\n");
  await save();
  expect(page.querySelector(".both")!.textContent).toContain("Yours is not saved");
  expect(page.querySelector(".both pre")!.textContent).toBe("// for the agent\n// The agent was here.\n");
  expect(area().value).toBe("// mine\n");
  await click("Save mine over it");
  expect(page.querySelector(".both")).toBeNull();
  await click("Back");
  expect(page.querySelector(".left")).toBeNull();
});
