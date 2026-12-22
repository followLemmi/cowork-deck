import { expect, it } from "vitest";
import { adrift, commentOn, hunksOf, lineOf, messageFor, placeOf, type Comment } from "../../src/next/changes";
import { found } from "../../src/next/EditFile";

const PATCH = "@@ -3,3 +3,4 @@ function pay() {\n a\n-b\n+c\n+d\n e\n@@ -20 +21 @@\n-x\n+y\n\\ No newline at end of file\n";

it("numbers each line before and after the change", () => {
  const [one, two] = hunksOf(PATCH);
  expect(one.within).toBe("function pay() {");
  expect(one.lines.map((l) => [l.kind, l.before, l.after, l.text])).toEqual([
    ["same", 3, 3, "a"], ["removed", 4, null, "b"], ["added", null, 4, "c"], ["added", null, 5, "d"], ["same", 5, 6, "e"],
  ]);
  expect(two.lines.map((l) => [l.before, l.after])).toEqual([[20, null], [null, 21]]);
  expect(hunksOf("")).toEqual([]);
});

it("keeps a comment on its line, and says when that line is another one now", () => {
  const [{ lines }] = hunksOf(PATCH);
  const said: Comment[] = [{ path: "a.ts", line: lines[2], text: "why?" }];
  expect(commentOn(said, "a.ts", hunksOf(PATCH)[0].lines[2])).toBe(said[0]);
  expect(commentOn(said, "b.ts", lines[2])).toBeUndefined();
  expect(adrift(said, "a.ts", hunksOf(PATCH))).toEqual([]);
  expect(adrift(said, "a.ts", hunksOf(PATCH.replace("+c", "+cc")))).toEqual(said);
});

it("tells the agent the file, the line and what is on it", () => {
  const [{ lines }] = hunksOf(PATCH);
  const c = (n: number, text: string): Comment => ({ path: "src/a.ts", line: lines[n], text });
  expect(messageFor([c(2, "Name it.")])).toBe("About your changes, in src/a.ts, line 4:\n\n> c\n\nName it.");
  expect(messageFor([c(1, "Keep it."), c(2, "Name it.")]))
    .toBe("About your changes:\n\n**1.** src/a.ts, line 4 before the change:\n\n> b\n\nKeep it.\n\n**2.** src/a.ts, line 4:\n\n> c\n\nName it.");
});

it("finds a file by parts of its name, its last part before its folders", () => {
  const files = ["src/retry/index.ts", "src/refunds/retry.ts", "tests/refunds/retry.test.ts", "README.md"];
  expect(found(files, "retry")).toEqual(["src/refunds/retry.ts", "tests/refunds/retry.test.ts", "src/retry/index.ts"]);
  expect(found(files, "tests RETRY")).toEqual(["tests/refunds/retry.test.ts"]);
  expect(found(files, " ")).toEqual([]);
});

it("finds the line a note is about again, and says so where it is gone", () => {
  const note = (line: number | null, code: string) => ({ id: "n", path: "pay.ts", line, code, text: "Wrong.", serious: false, asked: false });
  const hunks = hunksOf("@@ -1,2 +1,4 @@\n+x\n a\n+b\n+x\n");
  expect(placeOf(note(4, "x"), hunks)?.after).toBe(4);
  expect(placeOf(note(9, "a"), hunks)?.after).toBe(2);
  expect(placeOf(note(2, "gone"), hunks)).toBeNull();
  expect(placeOf(note(null, ""), hunks)).toBeNull();
  expect(messageFor([{ path: "pay.ts", line: lineOf(note(null, "")), text: "Wrong." }])).toBe("About your changes, in pay.ts, the file:\n\nWrong.");
});
