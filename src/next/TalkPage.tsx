/** A conversation held on another computer, of which the sync brings a copy. It is read
 *  as it is, and writing in it goes on with it here. */
import { useLayoutEffect, useRef, useState, useSyncExternalStore } from "react";
import type { Place } from "./App";
import { Within } from "./attach";
import { Composer } from "./Composer";
import type { Deck } from "./deck";
import { Blocks } from "./Feed";
import { STATUS_WORD, type Session } from "./model";
import { Button, Icon, Mark } from "./parts";
import { ago } from "./sync";

/** How near the end counts as being at it. */
const NEAR = 80;

export function TalkPage({ deck, session: s, now, go }: { deck: Deck; session: Session; now: number; go: (to: Place) => void }) {
  const chat = deck.chat(s.id);
  const { head, items, problem } = useSyncExternalStore(chat.watch, chat.read);
  const { machine, lastMs, onTask } = s.held!;
  const page = useRef<HTMLDivElement>(null);
  const atEnd = useRef(true);
  const [behind, setBehind] = useState(false);
  const toEnd = () => { page.current!.scrollTop = page.current!.scrollHeight; };
  const scrolled = () => {
    const { scrollHeight, scrollTop, clientHeight } = page.current!;
    atEnd.current = scrollHeight - scrollTop - clientHeight < NEAR;
    setBehind(!atEnd.current);
  };
  useLayoutEffect(() => { if (atEnd.current && page.current) toEnd(); }, [items]);
  // Its project is known here and has no folder yet.
  const nowhere = s.workspace && !s.workspace.path ? s.workspace : null;
  const live = s.status === "working" || s.status === "needsYou";
  return (
    <div className="session chat">
      <header className="bar glass">
        <h2 className="cut" title={s.title}>{s.title}</h2>
        <span className="place cut">{s.workspace?.name}</span>
        <span className="word" title={`Something was last said in it ${ago(lastMs, now)}`}><Icon name="machine" /><span className="in-words">On {machine}</span></span>
        {live && <span className={`word is-${s.status}`} title={STATUS_WORD[s.status]}><Mark status={s.status} label={false} /><span className="in-words">{STATUS_WORD[s.status]}</span></span>}
      </header>
      <div className="page scroll" ref={page} onScroll={scrolled}>
        <div className="feed" role="log" aria-busy={!head && !problem}>
          <Within value={s.id}><Blocks items={items} cwd="" /></Within>
          {problem && <p className="failure" role="alert"><Mark status="failed" label={false} />{problem}</p>}
        </div>
        <div className="dock">
          {behind && <Button look="edged" className="latest" onClick={toEnd}>To the latest</Button>}
          {nowhere ? (
            <p className="aside" role="note">
              <span>To go on with it here, say where {nowhere.name} is on this computer.</span>
              <Button look="edged" onClick={() => go({ at: "add", workspace: nowhere.id })}>Choose its folder</Button>
            </p>
          ) : <>
            <Composer id={s.id} placeholder="Write to go on with it here" send={async (text, files) => go({ at: "session", id: await deck.goOn(s.id, text, files) })} />
            <p className="how dim">
              {live ? `The agent is still at it on ${machine}, and what you write begins from here. ` : ""}
              {onTask ? `It goes on as a chat. The changes it made are on ${machine}.` : `Last written ${ago(lastMs, now)} on ${machine}.`}
            </p>
          </>}
        </div>
      </div>
    </div>
  );
}
