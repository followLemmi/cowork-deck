/** What a session is called, at the head of its page, and where it is called something
 *  else: by a double click, F2, or the pencil that shows beside it. */
import { useEffect, useRef, useState } from "react";
import type { Deck } from "./deck";
import { messageOf } from "./host";
import type { Session } from "./model";
import { Button, Icon } from "./parts";

export function SessionName({ deck, session: s }: { deck: Deck; session: Session }) {
  const [draft, setDraft] = useState<string | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const field = useRef<HTMLInputElement>(null);
  // One on another machine is called something else there.
  const mine = !s.on;
  const writing = draft !== null;

  useEffect(() => { if (writing) field.current?.select(); }, [writing]);
  useEffect(() => {
    if (!mine) return;
    const press = (e: KeyboardEvent) => {
      if (e.code !== "F2" || e.ctrlKey || e.metaKey || e.altKey || e.shiftKey || e.defaultPrevented) return;
      e.preventDefault();
      setDraft((was) => was ?? s.title);
    };
    window.addEventListener("keydown", press);
    return () => window.removeEventListener("keydown", press);
  }, [mine, s.title]);

  const leave = () => { setDraft(null); setProblem(null); };
  const keep = () => {
    const title = draft?.trim();
    if (!title || title === s.title) return leave();
    deck.renameSession(s.id, title).then(leave, (why) => setProblem(messageOf(why)));
  };
  if (writing) {
    return (
      <form className="session-name is-open" onSubmit={(e) => { e.preventDefault(); keep(); }}>
        <input ref={field} autoFocus aria-label="Name of the session" aria-invalid={!!problem} title={problem ?? undefined} value={draft} maxLength={120} spellCheck={false}
          onChange={(e) => { setProblem(null); setDraft(e.target.value); }} onBlur={() => { if (!problem) keep(); }}
          onKeyDown={(e) => { if (e.code === "Escape") { e.stopPropagation(); leave(); } }} />
        {problem && <span className="bad cut" role="alert">{problem}</span>}
      </form>
    );
  }
  return (
    <div className="session-name">
      <h2 className="cut" title={s.title} onDoubleClick={mine ? () => setDraft(s.title) : undefined}>{s.title}</h2>
      {mine && <Button className="square" aria-label="Rename the session" title="Rename (F2)" onClick={() => setDraft(s.title)}><Icon name="pencil" /></Button>}
    </div>
  );
}
