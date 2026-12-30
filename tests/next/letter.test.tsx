// @vitest-environment jsdom
import { act, type ReactNode } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { blocksOf } from "../../src/next/blocks";
import type { Item } from "../../src/next/chat";
import { LetterText, reportOf } from "../../src/next/Letter";
import { Markdown } from "../../src/next/Markdown";
import { Mark } from "../../src/next/parts";
import { Given } from "../../src/next/Started";

let root: Root;
let page: HTMLElement;

beforeEach(() => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  page = document.body.appendChild(document.createElement("div"));
  root = createRoot(page);
});
afterEach(() => {
  act(() => root.unmount());
  page.remove();
  vi.restoreAllMocks();
});

const show = (what: ReactNode) => { act(() => root.render(what)); return page; };

const STOPPED = "Task 4 has stopped (finished), on the branch comma-prices. Its last message:\n\nPrices follow the country.\n\nTwo files.";

it("takes apart what the core says of a task that stopped", () => {
  expect(reportOf(STOPPED)).toEqual({ task: 4, state: "finished", branch: "comma-prices", text: "Prices follow the country.\n\nTwo files.", note: null });
  expect(reportOf(`${STOPPED}\n\n(From cowork-deck: have it reviewed (src/price.ts).)`)).toMatchObject({ text: "Prices follow the country.\n\nTwo files.", note: "have it reviewed (src/price.ts)." });
  expect(reportOf("The review 7 of task 4 is over (failed). It says:\n\nNo.")).toEqual({ task: 7, of: 4, state: "failed", branch: "", text: "No.", note: null });
});

it("leaves an ordinary message whole", () => {
  expect(reportOf("Task 4 has stopped, I think.")).toBeNull();
  expect(show(<LetterText text="Look at task 4." />).querySelector(".letter-of")).toBeNull();
  expect(page.textContent).toBe("Look at task 4.");
});

it("says which task it is about above its text, and what the deck added below", () => {
  show(<LetterText text={`${STOPPED}\n\n(From cowork-deck: have it reviewed.)`} />);
  expect(page.querySelector(".letter-of")?.textContent).toBe("Task 4Finishedcomma-prices");
  expect(page.querySelector(".letter-note")?.textContent).toBe("Have it reviewed.");
  expect(page.querySelector(".md")?.textContent).not.toContain("has stopped");
});

it("folds away what every task is told", () => {
  show(<LetterText text={"Fix the price.\n\nThis task is one of a pool. Commit your work."} />);
  expect(page.querySelector(".md")?.textContent).toBe("Fix the price.");
  expect(page.querySelector("details")!.open).toBe(false);
  expect(page.querySelector("details p")?.textContent).toBe("This task is one of a pool. Commit your work.");
});

it("folds a long one and opens it", () => {
  vi.spyOn(Element.prototype, "getBoundingClientRect").mockReturnValue({ height: 2000 } as DOMRect);
  show(<LetterText text="Long." />);
  const button = page.querySelector("button")!;
  expect(page.querySelector(".is-folded")).not.toBeNull();
  act(() => button.click());
  expect(page.querySelector(".is-folded")).toBeNull();
  expect(button.textContent).toBe("Show less");
});

it("sets the points, lines and file names of a message apart, and only of a message", () => {
  const text = "First.\nSecond.\n\n1. Rounding: see src/price.ts now.\n2. A sign. Say which.";
  const md = show(<Markdown letter text={text} />);
  expect(md.querySelector("br")).not.toBeNull();
  expect([...md.querySelectorAll("li b, li strong")].map((b) => b.textContent)).toEqual(["Rounding:", "A sign."]);
  expect(md.querySelector("li code")?.textContent).toBe("src/price.ts");
  show(<Markdown text={text} />);
  expect(page.querySelector("br, li b, li strong, li code")).toBeNull();
});

it("shows the tasks a call gave out with what each agent was told", () => {
  const add = (over: object) => ({
    id: 1, kind: "tool", call: "c", tool: "mcp__cowork__add_tasks", progress: "done",
    input: { tasks: [{ title: "Prices", brief: "- Round once." }, { title: "Stock", brief: "Say it.", after: [2], own: false }] },
    output: JSON.stringify({ added: [5, 6] }), ...over,
  }) as unknown as Item;
  const [block] = blocksOf([add({})]);
  expect(block).toMatchObject({ kind: "given", given: [{ n: 5, title: "Prices" }, { n: 6, title: "Stock", after: [2] }] });
  if (block.kind !== "given") throw new Error(block.kind);
  show(<Given given={block.given} />);
  expect([...page.querySelectorAll("summary")].map((s) => s.textContent)).toEqual(["PricesTask 5", "StockAfter 2 · Task 6"]);
  expect(page.querySelector(".brief li")?.textContent).toBe("Round once.");
  expect(blocksOf([add({ progress: "failed", output: "no such task" })])[0].kind).toBe("steps");
});

it("goes on with the light of a ring that is drawn anew", () => {
  vi.spyOn(performance, "now").mockReturnValue(1400);
  show(<Mark status="working" />);
  expect(page.querySelector<HTMLElement>(".ring")!.style.getPropertyValue("--since")).toBe("-300ms");
});
