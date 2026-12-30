/** The files of a project, or of a task's copy of it: found, read, and changed a little.
 *  Whatever an agent does to an open file meanwhile is shown or kept, never lost. */
import { useCallback, useContext, useEffect, useRef, useState, type KeyboardEvent, type ReactNode } from "react";
import type { Place } from "./App";
import { changed, elsewhereIn, keep, keptOf, keyOf, unsaved, type Entry, type Kept, type Spot, type Whose } from "./code";
import type { Deck } from "./deck";
import * as editor from "./editor";
import { Elsewhere } from "./elsewhere";
import { messageOf, type Editor } from "./host";
import { Button, Icon } from "./parts";
import { OnPhone } from "./Phone";

const MAC = /^Mac/.test(navigator.platform);
/** How often to look whether somebody else changed the open file. */
const EVERY = 2000;
/** How long to wait for the next letter before looking for a name, and for a text. */
const SOON = { names: 90, text: 250 };

export type CodePlace = Extract<Place, { at: "code" }>;
/** `on`: the word of the line that is meant. */
type At = { path: string; line?: number; on?: string };
/** Lines that were found, and what they are. */
interface Found { head: string; name: string; places: Spot[]; more: boolean }

/** What was looked at in the side, by whose files they are. It is come back to. */
const folders = new Map<string, Set<string>>();

export default function CodePage({ deck, of, name, sub, root, back, place, go }: {
  deck: Deck; of: Whose;
  /** Whose files these are, in words. */
  name: string; sub: string;
  root: string;
  back?: () => void;
  place: CodePlace;
  go: (to: CodePlace) => void;
}) {
  const path = place.path ?? null;
  const [trail, setTrail] = useState<{ was: At[]; next: At[] }>({ was: [], next: [] });
  /** Where in the open file one is, for the way back. */
  const line = useRef(1);
  const [found, setFound] = useState<Found | null>(null);
  const [mode, setMode] = useState<"names" | "text">("names");
  const [sought, seek] = useState("");
  const page = useRef<HTMLDivElement>(null);
  // Each time anew, so that the same line can be gone to twice.
  const [target, aim] = useState<At | null>(path ? { path, line: place.line, on: place.on } : null);
  useEffect(() => { aim(path ? { path, line: place.line, on: place.on } : null); }, [path, place]);

  const show = useCallback((to: At) => go({ ...place, path: to.path, line: to.line, on: to.on }), [go, place]);
  const here = (): At[] => (path ? [{ path, line: line.current }] : []);
  const to = (at: At) => { setTrail((t) => ({ was: [...t.was, ...here()].slice(-60), next: [] })); show(at); };
  const step = (way: "was" | "next") => {
    const at = trail[way][trail[way].length - 1];
    if (!at) return;
    const rest = trail[way].slice(0, -1);
    setTrail(way === "was" ? { was: rest, next: [...trail.next, ...here()] } : { was: [...trail.was, ...here()], next: rest });
    show(at);
  };
  const look = (what: "names" | "text") => {
    setMode(what);
    setFound(null);
    requestAnimationFrame(() => { const i = page.current?.querySelector<HTMLInputElement>(".reader-seek input"); i?.focus(); i?.select(); });
  };
  const keys = (e: KeyboardEvent) => {
    const mod = (e.ctrlKey || e.metaKey) && !e.altKey;
    // On a Mac Alt with an arrow goes a word on, in any text.
    const way = MAC ? e.ctrlKey && !e.metaKey && !e.altKey && e.code === "Minus" && (e.shiftKey ? "next" : "was")
      : e.altKey && !e.ctrlKey && !e.metaKey && ({ ArrowLeft: "was", ArrowRight: "next" } as const)[e.code];
    if (mod && !e.shiftKey && e.code === "KeyP") look("names");
    else if (mod && e.shiftKey && e.code === "KeyF") look("text");
    else if (way) step(way);
    else return;
    e.preventDefault();
    e.stopPropagation();
  };
  const left = unsaved(of).filter((p) => p !== path);
  const [, again] = useState(0);
  const phone = useContext(OnPhone);
  return (
    <div className="reader" ref={page} onKeyDownCapture={keys}>
      {phone && target && <button type="button" hidden className="back" onClick={() => (trail.was.length ? step("was") : go({ ...place, path: undefined, line: undefined, on: undefined }))} />}
      <aside className="reader-side" aria-label="Files">
        <header>
          <h2 className="cut" title={name}>{back ? <button type="button" onClick={back} title="Back to the session"><Icon name="left" /><span className="cut">{name}</span></button> : name}</h2>
          <p className="dim cut" title={root}>{sub}</p>
        </header>
        <Seek deck={deck} of={of} mode={mode} setMode={(m) => { setMode(m); setFound(null); }} sought={sought} seek={(s) => { seek(s); setFound(null); }}
          found={found} drop={() => setFound(null)} open={to} on={path}>
          {left.length > 0 && (
            <section className="reader-left" aria-label="Not saved">
              <h3 className="dim">Not saved</h3>
              {left.map((p) => <FileRow key={p} path={p} open={() => to({ path: p })} />)}
            </section>
          )}
          <Tree deck={deck} of={of} on={path} open={(p) => to({ path: p })} />
        </Seek>
      </aside>
      {target ? (
        <OpenFile key={target.path} deck={deck} of={of} at={target} root={root} line={line} trail={trail} step={step} to={to} moved={show}
          told={setFound} saved={() => again((n) => n + 1)} />
      ) : (
        <div className="reader-none">
          <p>Choose a file, or press <kbd>Ctrl P</kbd> and type a part of its name.</p>
          <p className="dim">In a file, <kbd>F12</kbd> or a click with <kbd>Ctrl</kbd> goes to where a name is declared.</p>
        </div>
      )}
    </div>
  );
}

const last = (path: string) => path.slice(path.lastIndexOf("/") + 1);
const before = (path: string) => path.slice(0, Math.max(0, path.lastIndexOf("/")));

const FileRow = ({ path, open, on }: { path: string; open: () => void; on?: boolean }) => (
  <button type="button" className="reader-row found" title={path} aria-current={on || undefined} onClick={open}>
    <span className="cut">{last(path)}</span><span className="dim cut">{before(path)}</span>
  </button>
);

/** Up and down go through what is listed, from the field as well. */
function walk(e: KeyboardEvent<HTMLElement>) {
  if (e.key !== "ArrowDown" && e.key !== "ArrowUp") return;
  const all = [...e.currentTarget.querySelectorAll<HTMLElement>(".reader-seek input, .reader-row")];
  const to = all[all.indexOf(e.target as HTMLElement) + (e.key === "ArrowDown" ? 1 : -1)];
  if (!to || !all.includes(e.target as HTMLElement)) return;
  e.preventDefault();
  to.focus();
}

function Seek({ deck, of, mode, setMode, sought, seek, found, drop, open, on, children }: {
  deck: Deck; of: Whose; mode: "names" | "text"; setMode: (m: "names" | "text") => void;
  sought: string; seek: (s: string) => void;
  found: Found | null; drop: () => void;
  open: (at: At) => void; on: string | null; children: ReactNode;
}) {
  const [names, setNames] = useState<{ of: string; names: string[]; more: boolean } | null>(null);
  const [spots, setSpots] = useState<(Found & { of: string }) | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const asked = sought.trim();
  useEffect(() => {
    setProblem(null);
    if (!asked) { setNames(null); setSpots(null); return; }
    let left = false;
    const timer = setTimeout(() => {
      const failed = (why: unknown) => { if (!left) setProblem(messageOf(why)); };
      if (mode === "names") deck.findFiles(of, asked).then((n) => { if (!left) setNames({ of: asked, ...n }); }, failed);
      else deck.searchFiles(of, asked).then((s) => { if (!left) setSpots({ of: asked, head: "", name: asked, ...s }); }, failed);
    }, SOON[mode]);
    return () => { left = true; clearTimeout(timer); };
  }, [deck, keyOf(of), mode, asked]);
  const first = () => {
    if (mode === "names" && names?.names[0]) open({ path: names.names[0] });
    else if (mode === "text" && spots?.places[0]) open({ path: spots.places[0].path, line: spots.places[0].line, on: asked });
  };
  const enter = (e: KeyboardEvent) => {
    if (e.nativeEvent.isComposing) return;
    if (e.key === "Enter") { e.preventDefault(); first(); }
    if (e.key === "Escape" && (sought || found)) { e.preventDefault(); if (found) drop(); else seek(""); }
  };
  const list = useRef<HTMLDivElement>(null);
  // Each answer is read from its beginning.
  useEffect(() => { if (list.current && (found || asked)) list.current.scrollTop = 0; }, [found, asked, mode]);
  const listed = found ?? (asked && mode === "text" ? spots : null);
  return (
    <div className="reader-look" onKeyDown={walk}>
      <div className="reader-seek">
        <input className="field" type="search" aria-label={mode === "names" ? "Find a file" : "Find in files"} placeholder={mode === "names" ? "Find a file" : "Find in files"} spellCheck={false}
          title={mode === "names" ? "Ctrl+P" : "Ctrl+Shift+F"} value={sought} onChange={(e) => seek(e.target.value)} onKeyDown={enter} />
        <div className="segments" role="group" aria-label="What to look through">
          <button type="button" aria-pressed={mode === "names"} onClick={() => setMode("names")}>Names</button>
          <button type="button" aria-pressed={mode === "text"} onClick={() => setMode("text")}>Text</button>
        </div>
      </div>
      <div className="reader-list scroll" ref={list}>
        {problem && !found ? <p className="bad" role="alert">{problem}</p>
          : listed ? <Lines found={listed} drop={found ? drop : undefined} open={open} />
          : asked && mode === "names" ? names && (names.names.length === 0 ? <p className="dim">No file is called that.</p> : <>
            {names.names.map((n) => <FileRow key={n} path={n} on={n === on} open={() => open({ path: n })} />)}
            {names.more && <p className="dim">There are more. Type more of the name.</p>}
          </>)
          : asked ? null : children}
      </div>
    </div>
  );
}

/** `text` with the first `name` in it marked. */
function Marked({ text, name, word }: { text: string; name: string; word: boolean }) {
  const all = [...text.matchAll(new RegExp(name.replace(/[\\^$.*+?()[\]{}|/]/g, "\\$&"), text.includes(name) ? "gu" : "giu"))].map((m) => m.index);
  const part = (c?: string) => !!c && /[\p{L}\p{N}_]/u.test(c);
  const at = (word ? all.find((i) => !part(text[i - 1]) && !part(text[i + name.length])) : undefined) ?? all[0] ?? -1;
  // What stands before is cut, so that the name is in sight in a narrow column.
  const from = at > 24 ? at - 16 : 0;
  return at < 0 ? <>{text}</> : <>{from > 0 && "…"}{text.slice(from, at)}<mark>{text.slice(at, at + name.length)}</mark>{text.slice(at + name.length)}</>;
}

function Lines({ found: { head, name, places, more }, drop, open }: { found: Found; drop?: () => void; open: (at: At) => void }) {
  const files = [...new Set(places.map((p) => p.path))];
  const count = places.length === 0 ? "Nothing was found." : `${more ? "The first " : ""}${places.length} ${places.length === 1 ? "line" : "lines"} in ${files.length === 1 ? "1 file" : `${files.length} files`}`;
  return (
    <>
      <div className="reader-head">
        <p role="status">{head ? <>{head} <span className="mono">{name}</span></> : count}{head && places.length > 0 && <span className="dim"> {count}</span>}</p>
        {drop && <Button className="square" aria-label="Close what was found" onClick={drop}><Icon name="close" /></Button>}
      </div>
      {files.map((f) => (
        <section key={f} aria-label={f}>
          <h3 className="reader-file" title={f}><span className="cut">{last(f)}</span><span className="dim cut">{before(f)}</span></h3>
          {places.filter((p) => p.path === f).map((p) => (
            <button key={p.line} type="button" className="reader-row spot" title={p.text} onClick={() => open({ path: p.path, line: p.line, on: name })}>
              <span className="dim num">{p.line}</span><span className="mono cut"><Marked text={p.text} name={name} word={!!head} /></span>
            </button>
          ))}
        </section>
      ))}
    </>
  );
}

/** The folders, each read when it is opened. */
function Tree({ deck, of, on, open }: { deck: Deck; of: Whose; on: string | null; open: (path: string) => void }) {
  const key = keyOf(of);
  const [out, setOut] = useState<Set<string>>(() => folders.get(key) ?? new Set());
  const [read, setRead] = useState<Record<string, { entries: Entry[]; more: boolean } | string>>({});
  const list = useCallback((path: string) => {
    deck.listFolder(of, path).then((l) => setRead((r) => ({ ...r, [path]: l })), (why) => setRead((r) => ({ ...r, [path]: messageOf(why) })));
  }, [deck, key]);
  // The way to the open file is open.
  useEffect(() => {
    if (!on) return;
    const above = on.split("/").slice(0, -1).map((_, i, all) => all.slice(0, i + 1).join("/"));
    setOut((o) => (above.every((a) => o.has(a)) ? o : new Set([...o, ...above])));
  }, [on]);
  useEffect(() => { folders.set(key, out); for (const path of ["", ...out]) if (!(path in read)) list(path); }, [key, out, list]);
  // An agent makes files too, and one looks for them on coming back.
  useEffect(() => {
    const all = () => { for (const path of ["", ...out]) list(path); };
    window.addEventListener("focus", all);
    return () => window.removeEventListener("focus", all);
  }, [out, list]);
  const row = useRef<HTMLButtonElement>(null);
  const there = !!on && typeof read[before(on)] === "object";
  useEffect(() => { row.current?.scrollIntoView?.({ block: "nearest" }); }, [on, there]);
  const turn = (path: string) => setOut((o) => {
    const n = new Set(o);
    if (!n.delete(path)) { n.add(path); list(path); }
    return n;
  });
  const level = (path: string, depth: number): ReactNode => {
    const l = read[path];
    if (l === undefined) return null;
    const pad = { paddingLeft: 8 + depth * 13 };
    if (typeof l === "string") return <p className="bad" role="alert" style={pad}>{l}</p>;
    if (l.entries.length === 0) return <p className="dim" style={pad}>Empty</p>;
    return (
      <ul role={depth ? "group" : "tree"} aria-label={depth ? undefined : "Files"}>
        {l.entries.map((e) => {
          const at = path ? `${path}/${e.name}` : e.name;
          const isOut = e.folder && out.has(at);
          return (
            <li key={e.name} role="treeitem" aria-expanded={e.folder ? isOut : undefined} aria-selected={at === on}>
              <button type="button" ref={at === on ? row : undefined} className={`reader-row ${e.ignored ? "ignored" : ""}`} style={pad} aria-current={at === on || undefined}
                title={e.ignored ? `${e.name}, which git ignores` : undefined} onClick={() => (e.folder ? turn(at) : open(at))}>
                {e.folder ? <Icon name="chevron" /> : <span className="icon" />}<span className="cut">{e.name}</span>
              </button>
              {isOut && level(at, depth + 1)}
            </li>
          );
        })}
        {l.more && <li><p className="dim" style={pad}>There are more, which can be found by name.</p></li>}
      </ul>
    );
  };
  return level("", 0);
}

type Said = { text: string; bad?: boolean };

function OpenFile({ deck, of, at, root, line, trail, step, to, moved, told, saved }: {
  deck: Deck; of: Whose; at: At; root: string;
  line: { current: number };
  trail: { was: At[]; next: At[] };
  step: (way: "was" | "next") => void;
  to: (at: At) => void;
  /** It is this file that was meant. */
  moved: (at: At) => void;
  told: (found: Found | null) => void;
  saved: () => void;
}) {
  const { path } = at;
  const box = useRef<HTMLDivElement>(null);
  const view = useRef<editor.EditorView | null>(null);
  const kept = useRef<Kept | null>(keptOf(of, path) ?? null);
  const [, draw] = useState(0);
  const again = () => draw((n) => n + 1);
  const [said, say] = useState<Said | null>(null);
  const [saving, setSaving] = useState(false);
  /** Both changes are in the same lines, and one has to be chosen. */
  const [clash, setClash] = useState(false);
  const [name, setName] = useState<editor.Name | null>(null);
  const [pos, setPos] = useState({ line: 1, col: 1 });

  // What the editor calls is what is true when it does.
  const does = useRef<editor.Told>(null!);
  const now = (state: editor.EditorState) => {
    const k = kept.current!;
    const was = changed(k);
    k.state = state;
    const head = state.selection.main.head;
    const l = state.doc.lineAt(head);
    line.current = l.number;
    setPos({ line: l.number, col: head - l.from + 1 });
    const n = editor.nameAt(state, head, path);
    setName(n && editor.isName(state, n) ? n : null);
    if (changed(k) !== was) { say(null); saved(); }
    if (was && !changed(k)) { setClash(false); queueMicrotask(settle); }
  };
  /** What somebody else wrote goes in, once there is nothing here to lose by it. */
  const settle = () => {
    const k = kept.current;
    if (!k?.theirs || !view.current || changed(k)) return;
    k.from = k.theirs;
    k.theirs = null;
    editor.replaced(view.current, k.from.toString());
    again();
  };
  const save = async (over: editor.Text | null = null) => {
    const k = kept.current;
    if (!k || !view.current || saving || (!changed(k) && !over)) return;
    setSaving(true);
    say(null);
    editor.hold(view.current, true);
    try {
      const w = await deck.writeFile(of, path, k.state.doc.toString(), (over ?? k.from).toString());
      const text = editor.Text.of(w.text.split("\n"));
      if (w.saved) {
        [k.from, k.theirs] = [text, null];
        if (view.current) editor.replaced(view.current, w.text);
        setClash(false);
        say({ text: w.merged ? "Saved. It was changed meanwhile, in other lines, and that is in it too." : "Saved" });
      } else {
        k.theirs = text;
        setClash(true);
      }
    } catch (why) {
      say({ text: messageOf(why), bad: true });
    } finally {
      if (view.current) editor.hold(view.current, false);
      setSaving(false);
      saved();
    }
  };
  const discard = () => {
    const k = kept.current!;
    k.from = k.theirs ?? k.from;
    k.theirs = null;
    if (view.current) editor.replaced(view.current, k.from.toString());
    setClash(false);
    say(null);
    saved();
  };
  const uses = async (n: editor.Name) => {
    try {
      told({ head: "Where it is used:", name: n.text, ...(await deck.searchFiles(of, n.text, true)) });
    } catch (why) { say({ text: messageOf(why), bad: true }); }
  };
  const declared = async (n: editor.Name) => {
    const v = view.current!;
    const own = editor.known(v.state, n);
    if (own.how === "itself") return uses(n);
    if (own.how === "here") return to({ path, line: v.state.doc.lineAt(own.at).number, on: n.text });
    say(null);
    try {
      const { known, places, more } = await deck.findDefinition(of, path, n.text);
      const on = v.state.doc.lineAt(n.from).number;
      if (known && places.length === 1 && places[0].path === path && places[0].line === on) return uses(n);
      // What it is imported from says which of several is meant.
      const stem = own.from?.split("/").pop()?.replace(/\.\w+$/, "");
      const meant = stem ? places.filter((p) => new RegExp(`(^|/)${stem.replace(/[^\w-]/g, "\\$&")}(/index|/mod)?\\.\\w+$`).test(p.path)) : [];
      const one = places.length === 1 ? places[0] : meant.length === 1 ? meant[0] : null;
      if (known && one) return to({ path: one.path, line: one.line, on: n.text });
      if (places.length === 0) return say({ text: `Nothing here looks like a declaration of ${n.text}.` });
      const near = (p: Spot) => (p.path === path ? 0 : 1);
      told({ head: known ? "It may be one of these:" : "How this language declares is not known here. All places with", name: n.text, places: [...places].sort((a, b) => near(a) - near(b)), more });
    } catch (why) { say({ text: messageOf(why), bad: true }); }
  };
  does.current = { now, save: () => void save(), declared: (n) => void declared(n), uses: (n) => void uses(n) };

  const begin = (k: Kept) => {
    kept.current = k;
    keep(of, k);
    view.current = editor.show(box.current!, k.state, path, {
      now: (s) => does.current.now(s), save: () => does.current.save(), declared: (n) => does.current.declared(n), uses: (n) => does.current.uses(n),
    });
    k.state = view.current.state;
    view.current.scrollDOM.scrollTop = k.top;
    now(k.state);
    again();
  };
  useEffect(() => {
    let left = false;
    let timer: ReturnType<typeof setTimeout> | undefined;
    if (kept.current) begin(kept.current);
    const look = async () => {
      clearTimeout(timer);
      if (!document.hidden) {
        try {
          const o = await deck.readFile(of, path, kept.current?.mark ?? null);
          if (left) return;
          if (o.text !== null) {
            const text = editor.Text.of(o.text.split("\n"));
            const k = kept.current;
            if (!k) begin({ path, state: editor.stateOf(path, o.text), from: text, theirs: null, mark: o.mark, at: o.at, top: 0 });
            else {
              k.mark = o.mark;
              // Saved from here, or by somebody who wrote the same.
              if (text.eq(k.state.doc)) [k.from, k.theirs] = [text, null];
              else { k.theirs = text.eq(k.from) ? null : text; settle(); }
              again();
            }
          }
          say((s) => (s?.bad ? null : s));
        } catch (why) {
          if (left) return;
          const it = !kept.current && await elsewhereIn(deck, of, path).catch(() => null);
          if (left) return;
          if (it) return moved({ ...at, path: it });
          say({ text: messageOf(why), bad: true });
        }
      }
      if (!left) timer = setTimeout(look, EVERY);
    };
    void look();
    const back = () => { if (!document.hidden) void look(); };
    document.addEventListener("visibilitychange", back);
    return () => {
      left = true;
      clearTimeout(timer);
      document.removeEventListener("visibilitychange", back);
      const v = view.current;
      if (v && kept.current) { kept.current.top = v.scrollDOM.scrollTop; kept.current.state = v.state; }
      v?.destroy();
      view.current = null;
    };
  }, [deck, path]);
  // To the line that was asked for, as soon as there is a file to go in.
  const ready = !!view.current;
  useEffect(() => {
    if (!ready || !view.current) return;
    if (at.line) editor.lineAt(view.current, at.line, at.on);
    view.current.focus();
  }, [at, ready]);

  const k = kept.current;
  const dirty = !!k && changed(k);
  const news = dirty && !!k!.theirs && !clash;
  return (
    <section className="reader-open" aria-label={path}>
      <header>
        {(trail.was.length > 0 || trail.next.length > 0) && <span className="reader-steps">
          <Button className="square" aria-label="Back" title={MAC ? "Back (Ctrl+-)" : "Back (Alt+Left)"} disabled={trail.was.length === 0} onClick={() => step("was")}><Icon name="left" /></Button>
          <Button className="square" aria-label="Forward" title={MAC ? "Forward (Ctrl+Shift+-)" : "Forward (Alt+Right)"} disabled={trail.next.length === 0} onClick={() => step("next")}><Icon name="chevron" /></Button>
        </span>}
        <h2 className="cut" title={path}><span className="dim">{before(path)}{before(path) && "/"}</span>{last(path)}{dirty && <span className="reader-dot" role="img" aria-label="Not saved" title="Not saved" />}</h2>
        {said && <span className={`cut ${said.bad ? "bad" : "dim"}`} role={said.bad ? "alert" : "status"} title={said.text}>{said.text}</span>}
        {dirty && <Button look="edged" disabled={saving} onClick={discard}>Discard</Button>}
        {dirty && <Button look="filled" disabled={saving || clash} title="Ctrl+S" onClick={() => void save()}>Save</Button>}
        {k && <InEditor deck={deck} root={root} at={k.at} line={line} dirty={dirty} />}
      </header>
      {news && <p className="reader-news" role="status">It was changed meanwhile, probably by an agent. Saving puts both together.</p>}
      {clash && k?.theirs && (
        <div className="both" role="alert">
          <p>This file was changed in the same lines since you opened it, probably by an agent. Yours is not saved.</p>
          <details>
            <summary><Icon name="chevron" />See what is in the file now</summary>
            <pre>{k.theirs.toString()}</pre>
          </details>
          <div className="go">
            <Button look="edged" onClick={discard}>Take that and drop mine</Button>
            <Button look="edged" disabled={saving} onClick={() => void save(k.theirs)}>Save mine over it</Button>
          </div>
        </div>
      )}
      <div className="reader-text" ref={box} />
      {k && (
        <footer className="dim">
          {name ? <>
            <span className="mono cut">{name.text}</span>
            <button type="button" title="F12, or a click with Ctrl" onClick={() => does.current.declared(name)}>Declaration</button>
            <button type="button" title="Shift+F12" onClick={() => does.current.uses(name)}>Where it is used</button>
          </> : null}
          <span className="where">Line {pos.line}, column {pos.col}</span>
        </footer>
      )}
    </section>
  );
}

const CHOSEN = "cowork.editor";
let editors: Promise<Editor[]> | null = null;

/** The way out to a whole editor, for files of this machine. */
function InEditor({ deck, root, at, line, dirty }: { deck: Deck; root: string; at: string; line: { current: number }; dirty: boolean }) {
  const far = useContext(Elsewhere) !== null;
  const [all, setAll] = useState<Editor[]>([]);
  const [chosen, choose] = useState(() => localStorage.getItem(CHOSEN));
  const [problem, setProblem] = useState<string | null>(null);
  useEffect(() => {
    if (far) return;
    let left = false;
    (editors ??= deck.host.editors()).then((e) => { if (!left) setAll(e); }, () => { editors = null; });
    return () => { left = true; };
  }, [deck, far]);
  const one = all.find((e) => e.id === chosen) ?? all[0];
  if (far || !one) return null;
  const open = (e: Editor) => {
    setProblem(null);
    deck.host.edit(e.id, root, at, line.current).catch((why) => { editors = null; setProblem(messageOf(why)); });
  };
  return (
    <span className="reader-out">
      {problem && <span className="bad" role="alert">{problem}</span>}
      <Button look="edged" title={dirty ? "Without what is not saved here" : undefined} onClick={() => open(one)}><Icon name="out" />Open in {one.name}</Button>
      {all.length > 1 && (
        <select aria-label="Which editor" title="Which editor" value={one.id} onChange={(e) => {
          const to = all.find((x) => x.id === e.target.value)!;
          localStorage.setItem(CHOSEN, to.id);
          choose(to.id);
          open(to);
        }}>{all.map((e) => <option key={e.id} value={e.id}>{e.name}</option>)}</select>
      )}
    </span>
  );
}
