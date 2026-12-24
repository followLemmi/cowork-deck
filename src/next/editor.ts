/** The editor itself: CodeMirror as this app has it (ADR-0017), and what the tree it
 *  parses for its colours knows of names (ADR-0018). Nothing here knows of the daemon. */
import { completeAnyWord, autocompletion, completionKeymap } from "@codemirror/autocomplete";
import { defaultKeymap, history, historyKeymap, indentLess, indentMore, isolateHistory } from "@codemirror/commands";
import { bracketMatching, ensureSyntaxTree, indentOnInput, syntaxHighlighting, syntaxTree } from "@codemirror/language";
import { highlightSelectionMatches, search, searchKeymap } from "@codemirror/search";
import { Compartment, EditorState, StateEffect, StateField, Text, Transaction, type ChangeSpec, type Extension } from "@codemirror/state";
import { Decoration, drawSelection, EditorView, highlightActiveLine, highlightActiveLineGutter, highlightSpecialChars, keymap, lineNumbers, type DecorationSet } from "@codemirror/view";
import { classHighlighter, getStyleTags, tags, type Tag } from "@lezer/highlight";
import { between } from "./code";
import { languageOf } from "./languages";

type Node = ReturnType<typeof syntaxTree>["topNode"];
export interface Name { text: string; from: number; to: number }

/** What the page is told. It may be another page by the time a kept state is shown again. */
export interface Told {
  /** The text or what is selected is another. */
  now(state: EditorState): void;
  save(): void;
  declared(name: Name): void;
  uses(name: Name): void;
}

/** The name at `at`, or null. */
export function nameAt(state: EditorState, at: number, path = ""): Name | null {
  const line = state.doc.lineAt(at);
  const letters = /\.(css|scss|sass|less)$/i.test(path) ? /[\p{L}\p{N}_$-]+/gu : /[\p{L}\p{N}_$]+/gu;
  for (const m of line.text.matchAll(letters)) {
    const from = line.from + m.index;
    if (from <= at && at <= from + m[0].length) return /^[\p{N}-]*$/u.test(m[0]) || /^\p{N}/u.test(m[0]) ? null : { text: m[0], from, to: from + m[0].length };
  }
  return null;
}

/** Whether it can be declared somewhere: a word of the language cannot. */
export function isName(state: EditorState, name: Name): boolean {
  const style = getStyleTags(syntaxTree(state).resolveInner(name.from, 1));
  return !style?.tags.some((t) => [tags.keyword, tags.comment, tags.bool, tags.null, tags.self].some((k) => t.set.includes(k)));
}

const base = (t: Tag) => (t as unknown as { base: Tag | null }).base;
/** The language marks a name where it is declared, with this modifier among others. */
const declares = (t: Tag) => t.set.some((s) => { const b = base(s); return b !== null && tags.definition(b) === s; });
const isDeclared = (n: Node) => !!getStyleTags(n)?.tags.some(declares);
const isProperty = (n: Node) => !!getStyleTags(n)?.tags.some((t) => t.set.includes(tags.propertyName));
const SCOPE = /Block|Script|Program|File|Body|Function|Arrow|Method|Closure|Lambda|^For|Class/;

/** A long file is parsed no longer than this for one answer. */
const PATIENCE = 300;
const treeOf = (state: EditorState) => ensureSyntaxTree(state, state.doc.length, PATIENCE) ?? syntaxTree(state);

export type Known =
  /** It is declared at `at` in this file. */
  | { how: "here"; at: number }
  /** This is where it is declared. */
  | { how: "itself" }
  /** Not in this file, as far as its tree shows. `from`: what it is imported from. */
  | { how: "elsewhere"; from?: string };

/** Where the name is declared, as far as the file's own tree says. */
export function known(state: EditorState, name: Name): Known {
  const tree = treeOf(state);
  const own = tree.resolveInner(name.from, 1);
  const taken = importOf(own);
  if (taken) return { how: "elsewhere", from: sourceOf(state, taken, own.from) };
  if (isDeclared(own)) return { how: "itself" };
  // Whose property it is, no tree knows.
  if (isProperty(own)) return { how: "elsewhere" };
  let best: { at: number; size: number } | null = null;
  let from: string | undefined;
  tree.iterate({
    enter(ref) {
      if (ref.to < ref.from + name.text.length) return false;
      if (ref.to - ref.from !== name.text.length || state.sliceDoc(ref.from, ref.to) !== name.text) return;
      const n = ref.node;
      if (n.firstChild || !isDeclared(n) || isProperty(n)) return;
      const line = importOf(n);
      if (line) {
        from = sourceOf(state, line, n.from);
        return;
      }
      // Its parent is what declares it, so what it is known in is around that.
      let scope = n.parent?.parent ?? null;
      while (scope && scope.parent && !SCOPE.test(scope.name)) scope = scope.parent;
      const [start, end] = scope ? [scope.from, scope.to] : [0, state.doc.length];
      if (name.from < start || name.from > end) return;
      if (!best || end - start < best.size) best = { at: n.from, size: end - start };
    },
  });
  return best ? { how: "here", at: (best as { at: number }).at } : { how: "elsewhere", from };
}

/** The file or module that `line` takes the name at `at` from. */
function sourceOf(state: EditorState, line: Node, at: number): string | undefined {
  const quoted = /["']([^"']+)["']/.exec(state.sliceDoc(line.from, line.to))?.[1];
  // `use crate::work::{copy::Standing}` and `from work.copy import Standing`.
  return quoted ?? /(\w+)::(?:\{[^{}]*)?$/.exec(state.sliceDoc(line.from, at))?.[1] ?? /^from\s+[\w.]*?(\w+)\s+import\b/.exec(state.sliceDoc(line.from, line.to))?.[1];
}

function importOf(n: Node): Node | null {
  let whole: Node | null = null;
  for (let p: Node | null = n; p; p = p.parent) if (/^(Import|Use)/.test(p.name)) whole = p;
  return whole;
}

/** The line under the name while Ctrl is held over it. */
const point = StateEffect.define<{ from: number; to: number } | null>();
const pointed = StateField.define<DecorationSet>({
  create: () => Decoration.none,
  update(now, tr) {
    let to = tr.docChanged ? Decoration.none : now;
    for (const e of tr.effects) if (e.is(point)) to = e.value ? Decoration.set([Decoration.mark({ class: "cm-goes" }).range(e.value.from, e.value.to)]) : Decoration.none;
    return to;
  },
  provide: (f) => EditorView.decorations.from(f),
});

const language = new Compartment();
const fixed = new Compartment();
const teller = new Compartment();

/** What of an editor is of the page it is on. */
function telling(path: string, told: Told): Extension {
  const at = (view: EditorView) => nameAt(view.state, view.state.selection.main.head, path);
  const over = (view: EditorView, e: MouseEvent) => {
    const at = view.posAtCoords({ x: e.clientX, y: e.clientY });
    const name = at === null ? null : nameAt(view.state, at, path);
    return name && isName(view.state, name) ? name : null;
  };
  const aim = (view: EditorView, name: Name | null) => {
    if (name || view.state.field(pointed).size) view.dispatch({ effects: point.of(name) });
  };
  const key = (what: (name: Name) => void) => (view: EditorView) => { const n = at(view); if (n && isName(view.state, n)) what(n); return true; };
  return [
    keymap.of([{ key: "F12", run: key(told.declared), shift: key(told.uses), preventDefault: true }]),
    EditorView.updateListener.of((u) => { if (u.docChanged || u.selectionSet || u.transactions.some((t) => t.reconfigured)) told.now(u.state); }),
    EditorView.domEventHandlers({
      keydown(e) {
        // The key's place, since another layout has another letter on it.
        if (e.code !== "KeyS" || !(e.ctrlKey || e.metaKey) || e.shiftKey || e.altKey) return false;
        e.preventDefault();
        told.save();
        return true;
      },
      mousedown(e, view) {
        if (e.button !== 0 || !(e.ctrlKey || e.metaKey)) return false;
        const name = over(view, e);
        if (!name) return false;
        e.preventDefault();
        aim(view, null);
        view.dispatch({ selection: { anchor: name.from } });
        told.declared(name);
        return true;
      },
      mousemove(e, view) { aim(view, e.ctrlKey || e.metaKey ? over(view, e) : null); },
      mouseleave(_, view) { aim(view, null); },
      keyup(e, view) { if (e.key === "Control" || e.key === "Meta") aim(view, null); },
    }),
  ];
}

/** By the key's place as well, where a layout has other letters. */
const byPlace = Object.fromEntries(["f", "z", "y", "a", "g"].map((l) => [`Key${l.toUpperCase()}`, l]));

export function stateOf(path: string, text: string): EditorState {
  return EditorState.create({
    doc: text,
    extensions: [
      teller.of([]), language.of([]), fixed.of([]),
      lineNumbers(), highlightActiveLineGutter(), highlightActiveLine(), highlightSpecialChars(), history(), drawSelection(),
      indentOnInput(), bracketMatching(), highlightSelectionMatches({ minSelectionLength: 2 }), search({ top: true }), pointed,
      // Asked for with Ctrl+Space, and only what is in this file (ADR-0018).
      autocompletion({ activateOnTyping: false, override: [completeAnyWord], icons: false }),
      syntaxHighlighting(classHighlighter),
      EditorView.contentAttributes.of({ "aria-label": path, spellcheck: "false", autocorrect: "off", autocapitalize: "off" }),
      EditorState.tabSize.of(4),
      /\.(md|mdx|markdown|txt)$/i.test(path) ? EditorView.lineWrapping : [],
      // Tab leaves the text only after Escape, as CodeMirror has it.
      keymap.of([...completionKeymap, ...searchKeymap, { key: "Tab", run: tabbed, shift: indentLess }, ...historyKeymap, ...defaultKeymap]),
    ],
  });
}

function tabbed(view: EditorView): boolean {
  const { state } = view;
  if (state.selection.ranges.some((r) => !r.empty)) return indentMore(view);
  // As the lines of this file begin.
  const tab = /^\t/m.test(state.sliceDoc(0, 20_000));
  const [, two] = /^( +)\S/m.exec(state.sliceDoc(0, 20_000)) ?? [];
  view.dispatch(state.replaceSelection(tab ? "\t" : " ".repeat(Math.min(4, two?.length || 4))), { userEvent: "input" });
  return true;
}

/** Show a file in `parent`, until the returned view is destroyed. */
export function show(parent: HTMLElement, state: EditorState, path: string, told: Told): EditorView {
  const view = new EditorView({ parent, state });
  view.dispatch({ effects: teller.reconfigure(telling(path, told)) });
  view.dom.addEventListener("keydown", (e) => {
    // CodeMirror goes by the letter, which another layout has elsewhere.
    const letter = byPlace[e.code];
    if (!letter || !(e.ctrlKey || e.metaKey) || e.altKey || !/[^\x00-\x7f]/.test(e.key)) return;
    e.preventDefault();
    e.stopPropagation();
    e.target!.dispatchEvent(new KeyboardEvent("keydown", { key: letter, code: e.code, keyCode: letter.toUpperCase().charCodeAt(0), ctrlKey: e.ctrlKey, metaKey: e.metaKey, shiftKey: e.shiftKey, bubbles: true, cancelable: true } as KeyboardEventInit));
  }, true);
  if (language.get(state) instanceof Array) {
    // Until it is here the text is plain.
    void languageOf(path)?.().then((l) => { if (view.dom.isConnected) view.dispatch({ effects: language.reconfigure(l) }); }, () => {});
  }
  return view;
}

/** Make the text `now`, by what is different only, so that whoever reads stays where they are. */
export function replaced(view: EditorView, now: string): void {
  const change = between(view.state.doc.toString(), now);
  if (change) view.dispatch({ changes: change as ChangeSpec, annotations: [Transaction.addToHistory.of(false), isolateHistory.of("full")] });
}

/** Nothing can be typed while it is being saved. */
export const hold = (view: EditorView, on: boolean) => view.dispatch({ effects: fixed.reconfigure(on ? EditorState.readOnly.of(true) : []) });

/** To a line, at the word `on` of it if that is there. */
export function lineAt(view: EditorView, line: number, on?: string): void {
  const at = view.state.doc.line(Math.max(1, Math.min(line, view.state.doc.lines)));
  const word = on ? [...at.text.matchAll(/[\p{L}\p{N}_$-]+/gu)].find((m) => m[0] === on)?.index ?? at.text.toLowerCase().indexOf(on.toLowerCase()) : -1;
  jump(view, at.from + (word >= 0 ? word : /^\s*/.exec(at.text)![0].length));
}

export function jump(view: EditorView, at: number): void {
  view.dispatch({ selection: { anchor: at }, effects: EditorView.scrollIntoView(at, { y: "center" }) });
}

export { EditorState, Text };
export type { EditorView };
