import { expect, it } from "vitest";
import { between, namesFile, pathIn } from "../../src/next/code";
import { known, nameAt, stateOf } from "../../src/next/editor";
import { languageOf } from "../../src/next/languages";

it("finds the one stretch that is different", () => {
  const made = (was: string, now: string) => { const c = between(was, now)!; return was.slice(0, c.from) + c.insert + was.slice(c.to); };
  for (const [was, now] of [["a\nb\nc", "a\nx\nc"], ["aa", "aaa"], ["aaa", "aa"], ["", "a"], ["a", ""], ["abc", "xyz"]]) expect(made(was, now)).toBe(now);
  expect(between("one\ntwo\nthree", "one\n2\nthree")).toEqual({ from: 4, to: 7, insert: "2" });
  expect(between("a", "a")).toBeNull();
});

it("knows the name of a file from other words", () => {
  expect(namesFile("src/next/deck.ts:42")).toEqual({ path: "src/next/deck.ts", line: 42 });
  expect(namesFile("/home/ann/a.rs:4-9")).toEqual({ path: "/home/ann/a.rs", line: 4 });
  expect(namesFile("src/a.ts#L7")).toEqual({ path: "src/a.ts", line: 7 });
  expect(namesFile("README.md")).toEqual({ path: "README.md" });
  expect(namesFile("заметки/план.md")).toEqual({ path: "заметки/план.md" });
  for (const no of ["state.tabs", "npm test", "https://a.b/c.ts", "src/next", "Array.at", "a b.ts", ""]) expect(namesFile(no)).toBeNull();
});

it("says where in the folder a file is that an agent named", () => {
  expect(pathIn("/p", "/p", "src/a.ts")).toBe("src/a.ts");
  expect(pathIn("/p", "/p/web", "./src/../a.ts")).toBe("web/a.ts");
  expect(pathIn("/p/", "/p", "/p/a.ts")).toBe("a.ts");
  for (const no of ["../a.ts", "/pp/a.ts", "/etc/hosts", "/p"]) expect(pathIn("/p", "/p", no)).toBeNull();
});

const CODE = `import { store } from "./store";
import * as all from "../all.js";

const limit = 5;

function pay(limit: number, card) {
  const go = (n) => n + limit;
  return go(card.limit) + store.read(all.x);
}

class Till { open() { return pay(limit); } }
`;

/** The state with its language, as it is once that is loaded. */
async function parsed(path: string, text: string) {
  const language = await languageOf(path)!();
  const { EditorState } = await import("@codemirror/state");
  return EditorState.create({ doc: text, extensions: [language] });
}

it("finds a declaration in the file by its tree, in the scope the name is in", async () => {
  const state = await parsed("a.ts", CODE);
  const at = (text: string, inside = 0) => nameAt(state, CODE.indexOf(text) + inside)!;
  const line = (k: ReturnType<typeof known>) => (k.how === "here" ? state.doc.lineAt(k.at).number : k);
  // The parameter, not the constant of the same name above it.
  expect(line(known(state, at("n + limit", 4)))).toBe(6);
  expect(line(known(state, at("pay(limit)", 4)))).toBe(4);
  expect(line(known(state, at("pay(limit)")))).toBe(6);
  expect(line(known(state, at("go(card")))).toBe(7);
  expect(line(known(state, at("n + limit")))).toBe(7);
  expect(known(state, at("limit = 5"))).toEqual({ how: "itself" });
  // Whose `limit` it is, the tree does not know.
  expect(known(state, at("card.limit", 5))).toEqual({ how: "elsewhere" });
  // An import is no declaration, and says where to look for it.
  expect(known(state, at("store.read"))).toEqual({ how: "elsewhere", from: "./store" });
  expect(known(state, at("all.x"))).toEqual({ how: "elsewhere", from: "../all.js" });
});

it("does so in Rust and in Python too", async () => {
  const rust = "fn go(n: u8) -> u8 {\n    let m = n;\n    m + n\n}\nfn main() { go(1); }\n";
  const state = await parsed("a.rs", rust);
  const line = (text: string, s = state, all = rust) => { const k = known(s, nameAt(s, all.indexOf(text))!); return k.how === "here" ? s.doc.lineAt(k.at).number : k.how; };
  expect([line("m + n"), line("n\n}"), line("go(1)")]).toEqual([2, 1, 1]);
  const used = await parsed("b.rs", "use crate::work::copy::Standing;\nuse super::{lock, Whole};\nfn a(s: Standing) { lock(); }\n");
  const of = (text: string) => { const all = used.doc.toString(); return known(used, nameAt(used, all.lastIndexOf(text))!); };
  expect([of("lock()"), known(used, nameAt(used, 24)!)]).toEqual([{ how: "elsewhere", from: "super" }, { how: "elsewhere", from: "copy" }]);
  const python = "def go(n):\n    return n\n\ngo(1)\n";
  expect(line("go(1)", await parsed("a.py", python), python)).toBe(1);
});

it("takes a name whole, and what is not a name for none", () => {
  const state = stateOf("a.css", "$имя_1 x-y 42 ");
  expect(nameAt(state, 2)?.text).toBe("$имя_1");
  expect(nameAt(state, 8)?.text).toBe("x");
  expect(nameAt(state, 8, "a.css")?.text).toBe("x-y");
  expect(nameAt(state, 12)).toBeNull();
  expect(nameAt(state, 14)).toBeNull();
});

it("knows every language it names", async () => {
  const names = ["a.ts", "a.tsx", "a.mjs", "a.rs", "a.css", "a.scss", "a.html", "a.json", "a.MD", "a.py", "a.java", "a.go", "a.cpp", "a.yml", "a.sql", "a.kt", "a.cs", "a.scala", "a.dart", "a.m", "a.swift",
    "a.rb", "a.lua", "a.sh", "a.toml", ".env.local", "x/Dockerfile", "Cargo.lock", "a.diff"];
  for (const name of names) expect(await languageOf(name)?.(), name).toBeTruthy();
  for (const none of ["LICENSE", "a.xyz", "constructor", "__proto__"]) expect(languageOf(none), none).toBeNull();
});
