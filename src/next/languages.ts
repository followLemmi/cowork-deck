/** What a file is written in, by its name. Each language is loaded when a file of it is
 *  first opened, so the rest cost nothing (ADR-0017). */
import { StreamLanguage, type LanguageSupport, type StreamParser } from "@codemirror/language";
import type { Extension } from "@codemirror/state";

type Load = () => Promise<Extension>;
const js = (config: { jsx?: boolean; typescript?: boolean }): Load => () => import("@codemirror/lang-javascript").then((m) => m.javascript(config));
const old = (load: () => Promise<StreamParser<unknown>>): Load => () => load().then((p) => StreamLanguage.define(p));
const support = (load: () => Promise<LanguageSupport>): Load => load;
const clike = (name: "kotlin" | "csharp" | "scala" | "dart" | "objectiveC") => old(() => import("@codemirror/legacy-modes/mode/clike").then((m) => m[name] as StreamParser<unknown>));

const css = support(() => import("@codemirror/lang-css").then((m) => m.css()));
const json = support(() => import("@codemirror/lang-json").then((m) => m.json()));
const yaml = support(() => import("@codemirror/lang-yaml").then((m) => m.yaml()));
const cpp = support(() => import("@codemirror/lang-cpp").then((m) => m.cpp()));
const html = support(() => import("@codemirror/lang-html").then((m) => m.html()));
const python = support(() => import("@codemirror/lang-python").then((m) => m.python()));
const shell = old(() => import("@codemirror/legacy-modes/mode/shell").then((m) => m.shell));
const toml = old(() => import("@codemirror/legacy-modes/mode/toml").then((m) => m.toml));
const ini = old(() => import("@codemirror/legacy-modes/mode/properties").then((m) => m.properties));
const ruby = old(() => import("@codemirror/legacy-modes/mode/ruby").then((m) => m.ruby));
const docker = old(() => import("@codemirror/legacy-modes/mode/dockerfile").then((m) => m.dockerFile));
const sass = old(() => import("@codemirror/legacy-modes/mode/css").then((m) => m.sCSS));

/** By how the name ends. */
const ENDS: [string, Load][] = [
  ["ts mts cts", js({ typescript: true })],
  ["tsx", js({ typescript: true, jsx: true })],
  ["js jsx mjs cjs", js({ jsx: true })],
  ["rs", support(() => import("@codemirror/lang-rust").then((m) => m.rust()))],
  ["css less", css],
  ["scss sass", sass],
  ["html htm vue svelte xml svg", html],
  ["json jsonc json5 webmanifest", json],
  ["md mdx markdown", support(() => import("@codemirror/lang-markdown").then((m) => m.markdown()))],
  ["py pyi", python],
  ["java groovy gradle", support(() => import("@codemirror/lang-java").then((m) => m.java()))],
  ["go", support(() => import("@codemirror/lang-go").then((m) => m.go()))],
  ["c h cc cpp cxx hh hpp", cpp],
  ["yaml yml", yaml],
  ["sql", support(() => import("@codemirror/lang-sql").then((m) => m.sql()))],
  ["kt kts", clike("kotlin")],
  ["cs", clike("csharp")],
  ["scala", clike("scala")],
  ["dart", clike("dart")],
  ["m mm", clike("objectiveC")],
  ["swift", old(() => import("@codemirror/legacy-modes/mode/swift").then((m) => m.swift))],
  ["rb rake gemspec", ruby],
  ["lua", old(() => import("@codemirror/legacy-modes/mode/lua").then((m) => m.lua))],
  ["sh bash zsh fish", shell],
  ["toml", toml],
  ["ini cfg conf properties env editorconfig gitconfig npmrc", ini],
  ["dockerfile", docker],
  ["diff patch", old(() => import("@codemirror/legacy-modes/mode/diff").then((m) => m.diff))],
];
/** By the whole name. */
const NAMES: Record<string, Load> = { __proto__: null as never, dockerfile: docker, "cargo.lock": toml, gemfile: ruby, rakefile: ruby, ".bashrc": shell, ".zshrc": shell, ".profile": shell };

export function languageOf(path: string): Load | null {
  const name = path.slice(path.lastIndexOf("/") + 1).toLowerCase();
  if (name in NAMES) return NAMES[name];
  if (name.startsWith(".env")) return ini;
  const end = name.slice(name.lastIndexOf(".") + 1);
  return ENDS.find(([ends]) => ends.split(" ").includes(end))?.[1] ?? null;
}
