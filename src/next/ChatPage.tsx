/** A conversation with an agent, and the place to go on with it. */
import { useLayoutEffect, useRef, useState, useSyncExternalStore } from "react";
import { AskCard } from "./AskCard";
import type { Chat, Head } from "./chat";
import { addToDraft, Composer } from "./Composer";
import { Blocks, Doing } from "./Feed";
import { messageOf } from "./host";
import type { Session } from "./model";
import { STATUS_WORD } from "./model";
import { Button, Icon, Mark } from "./parts";

/** How near the end counts as being at it. */
const NEAR = 80;

function Waiting({ chat, head, edit }: { chat: Chat; head: Head; edit: (text: string) => void }) {
  const [problem, setProblem] = useState<string | null>(null);
  const attempt = (done: Promise<unknown>) => {
    setProblem(null);
    return done.then(() => true, (why) => { setProblem(messageOf(why)); return false; });
  };
  if (head.queue.length === 0) return null;
  return (
    <ul className="queue" aria-label="Messages that wait">
      {problem && <li className="bad" role="alert">{problem}</li>}
      {head.queue.map((q) => (
        <li key={q.id}>
          <span className="cut" title={q.text}>{q.text}</span>
          <Button onClick={() => void attempt(chat.unqueue(q.id)).then((done) => { if (done) edit(q.text); })}>Edit</Button>
          <Button title={head.busy ? "Interrupts the agent" : undefined} onClick={() => void attempt(chat.sendQueued(q.id))}>Send now</Button>
        </li>
      ))}
    </ul>
  );
}

/** Removing is for good, so it takes a second press. */
function Remove({ chat }: { chat: Chat }) {
  const [sure, setSure] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  if (!sure) return <Button className="square" aria-label="Delete this chat" title="Delete this chat" onClick={() => setSure(true)}><Icon name="bin" /></Button>;
  return (
    <span className="sure">
      <span role="alert">{problem ?? "Delete this chat for good?"}</span>
      <Button look="edged" autoFocus onClick={() => setSure(false)}>Keep</Button>
      <Button className="bad" onClick={() => void chat.remove().catch((why) => setProblem(messageOf(why)))}>Delete</Button>
    </span>
  );
}

export function ChatPage({ chat, session: s }: { chat: Chat; session: Session }) {
  const { head, items, problem } = useSyncExternalStore(chat.watch, chat.read);
  const page = useRef<HTMLDivElement>(null);
  const atEnd = useRef(true);
  const [behind, setBehind] = useState(false);
  // Another draft makes another composer, which is how text gets into one.
  const [draft, setDraft] = useState(0);

  const toEnd = () => { page.current!.scrollTop = page.current!.scrollHeight; };
  const scrolled = () => {
    const { scrollHeight, scrollTop, clientHeight } = page.current!;
    atEnd.current = scrollHeight - scrollTop - clientHeight < NEAR;
    setBehind(!atEnd.current);
  };
  // Whoever reads further up is left there.
  useLayoutEffect(() => { if (atEnd.current) toEnd(); }, [items, head]);

  const send = (text: string) => {
    atEnd.current = true;
    return chat.send(text);
  };
  const working = head && (head.busy || head.state === "working");
  return (
    <div className="session chat">
      <header className="bar glass">
        <h2 className="cut" title={s.title}>{s.title}</h2>
        <span className="place cut" title={s.cwd}>{s.workspace?.name}</span>
        <span className={`word is-${s.status}`}><Mark status={s.status} label={false} />{STATUS_WORD[s.status]}</span>
        <Remove chat={chat} />
      </header>
      <div className="page scroll" ref={page} onScroll={scrolled}>
        <div className="feed" role="log" aria-busy={head?.busy}>
          <Blocks items={items} cwd={s.cwd} />
          {head && <Doing head={head} />}
          {head?.asks.map((ask) => <AskCard key={ask.id} ask={ask} cwd={s.cwd} answer={(reply) => chat.answer(ask.id, reply)} />)}
          {problem && <p className="failure" role="alert"><Mark status="failed" label={false} />{problem}</p>}
        </div>
        <div className="dock">
          {behind && <Button look="edged" className="latest" onClick={toEnd}>To the latest</Button>}
          <Composer key={draft} id={chat.session} send={send} stop={working && !head.stopping ? chat.stop : undefined}
            placeholder={head?.busy ? "Write the next message. It waits for the agent" : "Reply"}>
            {head && <Waiting chat={chat} head={head} edit={(text) => { addToDraft(chat.session, text); setDraft((n) => n + 1); }} />}
          </Composer>
        </div>
      </div>
    </div>
  );
}
