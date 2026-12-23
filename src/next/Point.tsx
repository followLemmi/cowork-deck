/** Pointing at a part of a page: what is under the mouse is outlined, a press takes it,
 *  a drag takes an area, and what is said about it goes to a session. */
import { useContext, useEffect, useRef, useState, type FormEvent, type PointerEvent } from "react";
import type { Place } from "./App";
import { upload } from "./attach";
import type { Browser, View } from "./browser";
import type { Deck } from "./deck";
import { addToDraft, attach } from "./drafts";
import { messageOf } from "./host";
import { messageAbout, pictureOf, type Box, type Part } from "./point";
import type { Session, Workspace } from "./model";
import { Button, Icon } from "./parts";
import { Others } from "./Started";

/** Who can be told of a page of this project, the newest first. */
const listeners = (all: Session[], workspace: string) =>
  all.filter((s) => s.kind === "chat" && !s.review && s.workspace?.id === workspace).sort((a, b) => b.startedMs - a.startedMs);

const boxOf = (a: { x: number; y: number }, b: { x: number; y: number }): Box =>
  ({ x: Math.min(a.x, b.x), y: Math.min(a.y, b.y), w: Math.abs(a.x - b.x), h: Math.abs(a.y - b.y) });

export function Pointing({ view, deck, browser, workspace, go, told }: {
  view: View; deck: Deck; browser: Browser; workspace: Workspace;
  go: (to: Place) => void;
  /** It was sent to this session. */
  told: (to: Session) => void;
}) {
  const { pointed, part } = view.read();
  const layer = useRef<HTMLDivElement>(null);
  const [from, press] = useState<{ x: number; y: number } | null>(null);
  const [area, draw] = useState<Box | null>(null);
  useEffect(() => {
    const el = layer.current!;
    el.focus({ preventScroll: true });
    const wheel = (e: WheelEvent) => { e.preventDefault(); if (!view.read().part) view.wheel(e); };
    el.addEventListener("wheel", wheel, { passive: false });
    return () => el.removeEventListener("wheel", wheel);
  }, [view]);
  const at = (e: PointerEvent) => { const r = layer.current!.getBoundingClientRect(); return { x: Math.round(e.clientX - r.left), y: Math.round(e.clientY - r.top) }; };
  const box = area ?? pointed;
  const over = () => { draw(null); view.aim(true); };
  return (
    <div ref={layer} className="web-point" tabIndex={-1} data-taken={part ? "" : undefined} aria-label="Point at a part of the page"
      onKeyDown={(e) => { if (e.key === "Escape") { e.stopPropagation(); if (part) over(); else view.aim(false); } }}>
      <div className="web-aim" onContextMenu={(e) => e.preventDefault()}
        onPointerDown={(e) => {
          if (e.button || part) return;
          try { e.currentTarget.setPointerCapture(e.pointerId); } catch { /* it was let go of already */ }
          press(at(e));
        }}
        onPointerMove={(e) => {
          if (part) return;
          const to = at(e);
          if (!from) return view.pointAt(to.x, to.y);
          const drawn = boxOf(from, to);
          // A hand is not quite still while it presses.
          if (area || drawn.w > 5 || drawn.h > 5) draw(drawn);
        }}
        onPointerUp={(e) => {
          if (!from) return;
          press(null);
          view.take(area && area.w > 5 && area.h > 5 ? area : { ...at(e), w: 0, h: 0 });
        }} />
      {box && <div className="web-mark" style={{ left: box.x, top: box.y, width: box.w, height: box.h }}>{!area && !part && pointed?.name && <span data-in={box.y < 24 || undefined}>{pointed.name}</span>}</div>}
      {!part && !box && <p className="web-hint" role="status">Press what you mean, or draw around it</p>}
      {part && <About part={part} low={!box || box.y + box.h / 2 < (layer.current?.clientHeight ?? 0) / 2} deck={deck} browser={browser} workspace={workspace} cancel={over}
        told={(to) => { view.aim(false); told(to); }} fresh={(text, picture) => {
          attach("new", deck.host, [picture]);
          addToDraft("new", text);
          view.aim(false);
          go({ at: "new", workspace: workspace.id });
        }} />}
    </div>
  );
}

function About({ part, low, deck, browser, workspace, cancel, told, fresh }: {
  part: Part;
  /** It is out of the way below. */
  low: boolean;
  deck: Deck; browser: Browser; workspace: Workspace;
  cancel: () => void;
  told: (to: Session) => void;
  fresh: (text: string, picture: File) => void;
}) {
  const { sessions } = useContext(Others);
  const all = listeners(sessions, workspace.id);
  const [chosen, choose] = useState(browser.about);
  const to = chosen === "" ? null : all.find((s) => s.id === chosen) ?? all[0] ?? null;
  const [words, write] = useState("");
  const [sending, setSending] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const send = async (e?: FormEvent) => {
    e?.preventDefault();
    if (sending || !words.trim()) return;
    const [text, picture] = [messageAbout(part, words), pictureOf(part)];
    if (!to) return fresh(text, picture);
    setSending(true);
    setProblem(null);
    try {
      const there = await upload(deck.host, picture, () => true);
      await deck.say(to.id, text, [there.id]);
      browser.about = to.id;
      told(to);
    } catch (why) {
      setProblem(messageOf(why));
      setSending(false);
    }
  };
  return (
    <form className="web-ask web-about" data-low={low || undefined} role="dialog" aria-label="Say what about it" onSubmit={send}>
      <div className="web-part">
        <img src={`data:image/png;base64,${part.picture}`} alt="" />
        <span className="what"><span className="name cut">{part.area ? "An area" : part.name || part.tag}</span><span className="dim cut" title={part.selector}>{part.made?.names?.[0] ? `${part.made.names[0]} · ` : ""}{part.selector}</span></span>
      </div>
      <textarea className="field" rows={2} autoFocus aria-label="What about it" placeholder="What about it?" value={words} onChange={(e) => write(e.target.value)}
        onKeyDown={(e) => { if (e.key === "Enter" && !e.shiftKey && !e.nativeEvent.isComposing) void send(e); }} />
      {problem && <p className="bad" role="alert">{problem}</p>}
      <div>
        <span className="web-to">
          <select aria-label="To" value={to?.id ?? ""} onChange={(e) => choose(e.target.value)}>
            {all.map((s) => <option key={s.id} value={s.id}>{s.title}{s.agent ? `, agent ${s.agent}` : ""}</option>)}
            <option value="">Something new</option>
          </select>
          <Icon name="chevron" />
        </span>
        <Button type="button" look="edged" onClick={cancel}>Cancel</Button>
        <Button type="submit" look="filled" disabled={sending || !words.trim()}>{to ? "Send" : "Go on"}</Button>
      </div>
    </form>
  );
}
