/** What is selected in a conversation goes into the next message as a quote (#736). */
import { useEffect, useRef, useState, type ReactNode, type RefObject } from "react";
import { flushSync } from "react-dom";
import { quote } from "./drafts";
import { Button } from "./parts";

interface Chosen { text: string; top: number; left: number }

/** How long the button stays once nothing is selected: a finger on it may end that first. */
const STAYS = 250;

/** What the button and the field for the message take at the bottom. */
const ROOM = 140;

/** What is selected inside `feed`, and where it ends. */
function chosenIn(feed: HTMLElement | null): Chosen | null {
  const s = getSelection();
  if (!feed || !s || s.isCollapsed || !feed.contains(s.anchorNode) || !feed.contains(s.focusNode)) return null;
  const text = s.toString().trim();
  if (!text) return null;
  const box = s.getRangeAt(0).getBoundingClientRect();
  // Above it where the field for the message begins.
  const low = box.bottom + 12 + ROOM > innerHeight && box.top > ROOM;
  return { text, top: low ? box.top - 50 : box.bottom + 12, left: (box.left + box.right) / 2 };
}

/** Under what is selected, since a phone has its own buttons above it. */
export function QuoteThis({ feed, id, write }: { feed: RefObject<HTMLElement | null>; id: string; write: () => void }) {
  const [chosen, setChosen] = useState<Chosen | null>(null);
  const timer = useRef(0);
  useEffect(() => {
    const look = () => {
      clearTimeout(timer.current);
      const now = chosenIn(feed.current);
      if (now) setChosen(now);
      else timer.current = window.setTimeout(() => setChosen(null), STAYS);
    };
    document.addEventListener("selectionchange", look);
    // It moves with the text.
    addEventListener("scroll", look, true);
    return () => { clearTimeout(timer.current); document.removeEventListener("selectionchange", look); removeEventListener("scroll", look, true); };
  }, [feed]);
  if (!chosen) return null;
  const put = () => {
    flushSync(() => { quote(id, chosen.text); setChosen(null); });
    getSelection()?.removeAllRanges();
    write();
  };
  return (
    <div className="quote-this" style={{ top: `clamp(70px, ${chosen.top}px, 100dvh - 140px)`, left: `clamp(60px, ${chosen.left}px, 100vw - 60px)` }}>
      <Button onPointerDown={(e) => e.preventDefault()} onClick={put}>Quote</Button>
    </div>
  );
}

/** What a person said, with what they quoted set apart. */
export function Words({ text }: { text: string }): ReactNode {
  if (!/^>/m.test(text)) return text;
  const parts: { quoted: boolean; lines: string[] }[] = [];
  for (const line of text.split("\n")) {
    const quoted = /^>/.test(line);
    if (parts[parts.length - 1]?.quoted !== quoted) parts.push({ quoted, lines: [] });
    parts[parts.length - 1].lines.push(quoted ? line.replace(/^> ?/, "") : line);
  }
  return parts.map((p, i) => {
    const words = p.lines.join("\n");
    return p.quoted ? <blockquote key={i}>{words}</blockquote> : words.trim() && <span key={i}>{words.trim()}</span>;
  });
}
