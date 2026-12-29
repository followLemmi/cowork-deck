/** Dictating, as it is in a composer: a button, and a line above what is written while
 *  something goes on. */
import { useContext, useEffect, useRef, useSyncExternalStore, type KeyboardEvent, type RefObject } from "react";
import { FilesOf } from "./attach";
import { clock, DictationIn, putIn, type Dictating } from "./dictation";
import { draftOf, write } from "./drafts";
import { Button, Icon, Mark, touch } from "./parts";
import type { CommandsOf } from "./Slash";

const OFF: Dictating = { draft: null, at: "off", hearing: null, problem: null };
const nothing = () => () => {};
const mb = (bytes: number) => `${Math.round(bytes / 1_000_000)} MB`;
const MAC = /Mac/.test(navigator.platform);

export function useDictation(id: string, area: RefObject<HTMLTextAreaElement | null>, of?: CommandsOf) {
  const it = useContext(DictationIn);
  const there = useContext(FilesOf);
  const now = useSyncExternalStore(it?.watch ?? nothing, it?.read ?? (() => OFF));
  const mine = now.draft === id;
  const { at, hearing } = mine ? now : OFF;
  // Left for another page, nobody is there to say it is enough.
  useEffect(() => () => { if (it?.read().draft === id) it.drop(); }, [it, id]);

  const start = () => {
    const box = area.current!;
    // Where the caret is, or after everything where nobody has been in it.
    const last = document.activeElement === box ? [box.selectionStart, box.selectionEnd] : [Infinity, Infinity];
    void it!.start(id, there, of, (words) => {
      const { text } = draftOf(id);
      const put = putIn(text, Math.min(last[0], text.length), Math.min(last[1], text.length), words);
      write(id, put.text);
      requestAnimationFrame(() => { if (touch()) return; area.current?.focus(); area.current?.setSelectionRange(put.at, put.at); });
    });
    // On a phone that would bring the keyboard up, which dictating is instead of.
    if (!touch()) box.focus();
  };
  const toggle = () => { if (at === "hears") it!.end(); else if (at === "asks") it!.drop(); else start(); };
  // With whatever in focus, since a hand on the mouse is what dictating saves.
  const hot = useRef(toggle);
  hot.current = toggle;
  useEffect(() => {
    if (!it) return;
    const press = (e: globalThis.KeyboardEvent) => {
      if (e.code !== "KeyD" || !e.shiftKey || !(MAC ? e.metaKey : e.ctrlKey) || e.altKey || e.repeat) return;
      e.preventDefault();
      hot.current();
    };
    window.addEventListener("keydown", press);
    return () => window.removeEventListener("keydown", press);
  }, [it]);

  const busy = at === "hears" || at === "writes" || at === "opening";
  const level = hearing?.recording?.level ?? 0;
  return {
    busy,
    problem: mine ? now.problem : null,
    /** Whether the key was for it. */
    key(e: KeyboardEvent): boolean {
      if (at !== "hears" || (e.key !== "Enter" && e.key !== "Escape") || e.nativeEvent.isComposing) return false;
      e.preventDefault();
      e.stopPropagation();
      if (e.key === "Enter") it!.end(); else it!.drop();
      return true;
    },
    button: it && (
      <Button className={`square dictate ${at}`} style={{ "--level": level } as object} aria-pressed={at === "hears"} disabled={at === "writes" || at === "opening"}
        aria-label={at === "hears" ? "Write it down" : "Dictate"} title={at === "hears" ? "Write it down (Enter)" : `Dictate (${MAC ? "⇧⌘D" : "Ctrl+Shift+D"})`} onClick={toggle}>
        <Icon name={at === "hears" ? "tick" : "mic"} />
      </Button>
    ),
    line: at === "hears" ? (
      <div className="hearing" role="status">
        <Voice level={level} beat={hearing} />
        <span className="time" aria-hidden="true">{clock(hearing?.recording?.seconds ?? 0)}</span>
        <span className="in-words">Listening</span>
        <Button onClick={it!.drop} title="Throw it away (Esc)">Cancel</Button>
      </div>
    ) : at === "writes" ? (
      <div className="hearing" role="status"><Mark status="working" label={false} /><span className="dim">Writing it down</span></div>
    ) : at === "asks" && hearing ? (
      <div className="hearing asks" role="status">
        {hearing.fetching ? <>
          <Mark status="working" label={false} />
          <span className="dim">{hearing.fetching.total ? `Downloading, ${mb(hearing.fetching.got)} of ${mb(hearing.fetching.total)}` : "Downloading"}</span>
          {hearing.fetching.total > 0 && <progress aria-label="Download of the speech model" max={hearing.fetching.total} value={hearing.fetching.got} />}
          <Button onClick={it!.drop} title="It goes on downloading">Hide</Button>
        </> : <>
          <span className={hearing.problem ? "bad" : "dim"}>{hearing.problem ?? `To write down what you say the deck needs a speech model for Russian and English. It is ${mb(hearing.model?.total ?? 0)}, downloaded once. ${there?.phone ? "It runs on your computer. What you say goes there encrypted, and nowhere else." : "It runs on this computer, and no sound leaves it."}`}</span>
          <Button look="edged" onClick={() => void it!.fetch()}>{hearing.problem ? "Try again" : hearing.model?.state === "partial" ? "Finish the download" : "Download it"}</Button>
          <Button onClick={it!.drop}>Not now</Button>
        </>}
      </div>
    ) : null,
  };
}

const BARS = 28;

/** How loud it was, the last on the right. That it moves is how one sees one is heard. */
function Voice({ level, beat }: { level: number; beat: unknown }) {
  const past = useRef<{ beat: unknown; bars: number[] }>({ beat: null, bars: Array<number>(BARS).fill(0) });
  if (past.current.beat !== beat) past.current = { beat, bars: [...past.current.bars.slice(1), level] };
  return <span className="voice" aria-hidden="true">{past.current.bars.map((b, i) => <i key={i} style={{ transform: `scaleY(${Math.max(0.09, b)})` }} />)}</span>;
}
