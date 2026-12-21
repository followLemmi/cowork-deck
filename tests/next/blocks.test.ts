import { describe, expect, it } from "vitest";
import { blocksOf, subject, summary, toolName, whole } from "../../src/next/blocks";
import type { Item, Of } from "../../src/next/chat";

const tool = (id: number, name: string, input: Record<string, unknown> = {}, more: Partial<Of<"tool">> = {}): Of<"tool"> =>
  ({ id, kind: "tool", tool: name, input, progress: "done", output: null, ...more });
const text = (id: number, parent?: number): Item => ({ id, kind: "text", text: "t", ...(parent !== undefined && { parent }) });
const agent = (id: number, parent?: number): Item =>
  ({ id, kind: "subagent", title: "s", agentType: "Explore", progress: "done", now: null, tokens: 0, ...(parent !== undefined && { parent }) });

describe("blocksOf", () => {
  it("takes the steps between two texts together", () => {
    const blocks = blocksOf([text(0), tool(1, "Read"), tool(2, "Bash"), text(3), tool(4, "Read")]);
    expect(blocks.map((b) => [b.kind, b.id])).toEqual([["item", 0], ["steps", 1], ["item", 3], ["steps", 4]]);
  });

  it("leaves out the agent's own notes without parting the steps around them", () => {
    const [steps, ...rest] = blocksOf([tool(0, "Read"), tool(1, "TodoWrite"), tool(2, "ToolSearch"), tool(3, "Read")]);
    expect(steps).toMatchObject({ kind: "steps", steps: [{ id: 0 }, { id: 3 }] });
    expect(rest).toEqual([]);
  });

  it("puts what a subagent did inside it, at any depth", () => {
    const items = [agent(0), text(1, 0), agent(2, 0), text(3, 2), text(4)];
    const blocks = blocksOf(items);
    expect(blocks.map((b) => b.id)).toEqual([0, 4]);
    expect(blocks[0]).toMatchObject({ inside: [{ id: 1 }, { id: 2 }, { id: 3 }] });
    expect(blocksOf(items.slice(1, 4), 0).map((b) => b.id)).toEqual([1, 2]);
  });

  it("shows a question once it is answered", () => {
    expect(blocksOf([tool(0, "AskUserQuestion", {}, { progress: "running" })])).toEqual([]);
    expect(blocksOf([tool(0, "AskUserQuestion")])).toMatchObject([{ kind: "answered" }]);
  });
});

it("says in a line what was done", () => {
  expect(summary([tool(0, "Read"), tool(1, "Read"), tool(2, "Grep"), tool(3, "Glob"), tool(4, "Bash"), tool(5, "mcp__a__b")]))
    .toBe("Read 2 files, searched 2 times, ran a command, used a tool");
  expect(toolName("mcp__tracker__get_issue")).toBe("tracker: get issue");
});

it("names a step by what it is about, from the chat's own folder", () => {
  expect(subject({ file_path: "/w/relay/src/a.ts" }, "/w/relay")).toBe("src/a.ts");
  expect(subject({ command: "ls", description: "List the files" }, "/w")).toBe("List the files");
  expect(subject({ file_path: "/w/a.ts", paths: ["/w/a.ts", "/w/b.ts", "/w/c.ts"], patch: "…" }, "/w")).toBe("a.ts and 2 more");
  expect(subject({ key: "A-1" }, "/w")).toBe("");
});

it("gives a step in full, and nothing twice", () => {
  expect(whole(tool(0, "Read", { file_path: "a.ts" }, { output: "one" }))).toBe("one");
  expect(whole(tool(0, "Bash", { command: "ls", description: "List" }, { output: "a" }))).toBe("$ ls\n\na");
  expect(whole(tool(0, "x", { key: "A-1" }, { output: "a" }))).toBe('{\n  "key": "A-1"\n}\n\na');
  expect(whole(tool(0, "Edit", { file_path: "a.ts", paths: ["a.ts"], patch: "+one" }))).toBe("+one");
  expect(whole(tool(0, "Grep", { pattern: "x" }))).toBe("Nothing came back.");
  expect(whole(tool(0, "Bash", { command: "ls" }, { progress: "running" }))).toBe("$ ls");
});
