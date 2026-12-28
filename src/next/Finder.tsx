/** To anything by its name: a session, a project, a plan, a page, or an issue by its key.
 *  Opened by Ctrl K (⌘K), or with Shift where what runs in a shell or a browser has that key. */
import { useEffect, useId, useRef, useState, type KeyboardEvent as Key, type ReactNode } from "react";
import { Icon } from "./parts";

const MAC = /^Mac/.test(navigator.platform);
export const FIND_KEY = MAC ? "⌘K" : "Ctrl K";
export const NEXT_KEY = MAC ? "⇧⌘]" : "Ctrl Shift ]";

export interface Found {
  id: string;
  name: string;
  /** What it is, or where. */
  about?: string;
  /** Other words it is found by. */
  words?: string;
  sign: ReactNode;
  /** It is worth showing before anything is written. */
  first?: boolean;
  /** Only once something is written that means it. */
  only?: boolean;
  go: () => void;
}

const MOST = 40;
const plain = (s: string) => s.toLocaleLowerCase().normalize("NFKD").replace(/\p{M}/gu, "");

/** Those that have every word that is written, the nearest first. */
export function found(all: Found[], written: string): Found[] {
  const words = plain(written).split(/\s+/).filter(Boolean);
  if (words.length === 0) return all.filter((f) => f.first && !f.only).slice(0, MOST);
  const whole = words.join(" ");
  const rank = (f: Found): number | null => {
    if (f.only) return 0;
    const name = plain(f.name);
    const text = `${name} ${plain(f.about ?? "")} ${plain(f.words ?? "")}`;
    if (!words.every((w) => text.includes(w))) return null;
    if (name.startsWith(whole)) return 1;
    const starts = name.split(/[^\p{L}\p{N}]+/u);
    if (words.every((w) => starts.some((s) => s.startsWith(w)))) return 2;
    return words.every((w) => name.includes(w)) ? 3 : 4;
  };
  return all.map((f, n) => ({ f, n, at: rank(f) })).filter((x): x is typeof x & { at: number } => x.at !== null)
    .sort((a, b) => a.at - b.at || a.n - b.n).slice(0, MOST).map((x) => x.f);
}

/** Calls `open` and `next` by their keys, wherever the person is. */
export function useFinderKeys(open: () => void, next: () => void): void {
  const now = useRef({ open, next });
  now.current = { open, next };
  useEffect(() => {
    const press = (e: KeyboardEvent) => {
      if (!(MAC ? e.metaKey && !e.ctrlKey : e.ctrlKey && !e.metaKey) || e.altKey) return;
      const own = !e.shiftKey && !!(e.target as Element | null)?.closest?.(".xterm, [data-own-keys]");
      const does = e.code === "KeyK" && !own ? now.current.open : e.code === "BracketRight" && e.shiftKey ? now.current.next : null;
      if (!does) return;
      e.preventDefault();
      e.stopPropagation();
      if (!e.repeat) does();
    };
    window.addEventListener("keydown", press, true);
    return () => window.removeEventListener("keydown", press, true);
  }, []);
}

export function Finder({ from, close }: { from: (written: string) => Found[]; close: () => void }) {
  const [written, write] = useState("");
  const [at, setAt] = useState(0);
  const box = useRef<HTMLDivElement>(null);
  const was = useRef(document.activeElement as HTMLElement | null);
  const id = useId();
  const all = found(from(written), written);
  const on = Math.min(at, all.length - 1);

  useEffect(() => { box.current?.querySelector('[aria-selected="true"]')?.scrollIntoView?.({ block: "nearest" }); }, [on, written]);
  const leave = () => { close(); was.current?.focus?.({ preventScroll: true }); };
  const keys = (e: Key) => {
    const step = { ArrowDown: 1, ArrowUp: -1 }[e.code];
    if (step && all.length) setAt((on + step + all.length) % all.length);
    else if (e.code === "Enter" || e.code === "NumpadEnter") {
      // As a click with the same keys held: with Ctrl it opens in a tab of its own.
      if (e.nativeEvent.isComposing) return;
      box.current?.querySelector('[aria-selected="true"]')?.dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true, ctrlKey: e.ctrlKey, metaKey: e.metaKey }));
    } else if (e.code === "Escape") leave();
    else if (e.code !== "Tab") return;
    e.preventDefault();
    e.stopPropagation();
  };
  return (
    <div className="finder-over" onMouseDown={(e) => { if (e.target === e.currentTarget) { e.preventDefault(); leave(); } }}>
      <div className="finder" role="dialog" aria-modal="true" aria-label="Go to" ref={box} onKeyDown={keys}>
        <input autoFocus role="combobox" aria-expanded="true" aria-controls={id} aria-activedescendant={all[on] && `${id}-${on}`} aria-label="Go to"
          placeholder="Go to a session, a project, a page" spellCheck={false} value={written} onChange={(e) => { write(e.target.value); setAt(0); }} />
        <ul id={id} role="listbox" aria-label="Found">
          {all.map((f, n) => (
            <li key={f.id} id={`${id}-${n}`} role="option" aria-selected={n === on} className="row"
              onMouseMove={() => setAt(n)} onMouseDown={(e) => e.preventDefault()} onClick={() => { close(); f.go(); }}>
              {f.sign}<span className="cut" title={f.name}>{f.name}</span>{f.about && <span className="about-it cut">{f.about}</span>}
            </li>
          ))}
        </ul>
        {!written && <p className="finder-keys dim"><kbd>{NEXT_KEY}</kbd> goes to the next session that needs you</p>}
        {all.length === 0 && written && <p className="dim">Nothing is called that.</p>}
      </div>
    </div>
  );
}

export function FindButton({ open }: { open: () => void }) {
  return <button type="button" className="button square" aria-label="Go to" title={`Go to (${FIND_KEY})`} onClick={open}><Icon name="search" /></button>;
}
