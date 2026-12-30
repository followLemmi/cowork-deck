/** Everyone who is working, as a tree of who started whom, and what they say to each
 *  other: a page of its own, and beside a session that is one of them. */
import { useContext, useEffect, useRef, useState, type KeyboardEvent, type ReactNode } from "react";
import { atWork, flat, modelName, runsOf, span, stepOf, treesOf, type Letter, type Node, type Working } from "./agents-model";
import { AgentsMap } from "./AgentsMap";
import type { Deck } from "./deck";
import { useMachine } from "./elsewhere";
import { codeOf, messageOf } from "./host";
import { LetterText } from "./Letter";
import { ago, STATUS_WORD, tokens, type Session } from "./model";
import { Button, Choice, Icon, Mark } from "./parts";
import { OnPhone } from "./Phone";
import { Others, StopWhich } from "./Started";

/** How often it is asked while somebody looks. Each step of an agent changes it, and an
 *  event for every one of them would go to everyone who does not. */
const EVERY = 2000;

export function useWorking(deck: Deck): { all: Working | null; problem: string | null; again: () => void } {
  const [all, set] = useState(deck.working);
  const [problem, setProblem] = useState<string | null>(null);
  const [turn, setTurn] = useState(0);
  useEffect(() => {
    let left = false;
    let timer: ReturnType<typeof setTimeout>;
    const look = async () => {
      if (!document.hidden && deck.read().link.at === "open") {
        try {
          const all = await deck.readWorking();
          if (left) return;
          set(all);
          setProblem(null);
        } catch (why) {
          if (left) return;
          if (codeOf(why) === "unknown-method") return setProblem("The background service is of an earlier version, which does not show this.");
          // What was seen stays in sight while it is asked again.
          setProblem(messageOf(why));
        }
      }
      timer = setTimeout(look, EVERY);
    };
    void look();
    return () => { left = true; clearTimeout(timer); };
  }, [deck, turn]);
  return { all, problem, again: () => setTurn((n) => n + 1) };
}

/** What runs one, and where. */
function by({ agent, sub }: Node, short: boolean): string {
  if (sub) return sub.agentType;
  // On a phone there is room for the one that says more.
  return [(!short || !agent.model) && agent.runtime, agent.model && modelName(agent.model), agent.machine?.name].filter(Boolean).join(" · ");
}

const focusOn = (within: HTMLElement, id: string) => [...within.querySelectorAll<HTMLElement>("[role=treeitem]")].find((r) => r.dataset.id === id)?.focus();

/** The rows of a tree, walked with the arrows as one thing. `at` is the row that is
 *  chosen; `act` is what Enter does, and a click too where there is no choosing. */
function Tree({ roots, label, at, choose, act }: {
  roots: Node[];
  label: string;
  at: string | null;
  choose?: (id: string) => void;
  act: (n: Node) => void;
}) {
  const [shut, setShut] = useState<ReadonlySet<string>>(new Set());
  const [on, setOn] = useState<string | null>(null);
  const rows = flat(roots, shut);
  const tree = useRef<HTMLDivElement>(null);
  const has = (id: string | null) => rows.some((r) => r.node.id === id);
  const stop = [choose ? at : on, at].find(has) ?? rows[0]?.node.id;
  const to = (id: string) => {
    setOn(id);
    choose?.(id);
    if (tree.current) focusOn(tree.current, id);
  };
  const fold = (id: string, away: boolean) => setShut((was) => {
    const now = new Set(was);
    if (away) now.add(id); else now.delete(id);
    return now;
  });
  const walk = (e: KeyboardEvent) => {
    const i = rows.findIndex((r) => r.node.id === stop);
    if (i < 0 || e.ctrlKey || e.metaKey || e.altKey) return;
    const { node, depth } = rows[i];
    const open = node.under.length > 0 && !shut.has(node.id);
    const next: Record<string, () => void> = {
      ArrowDown: () => { if (rows[i + 1]) to(rows[i + 1].node.id); },
      ArrowUp: () => { if (rows[i - 1]) to(rows[i - 1].node.id); },
      Home: () => to(rows[0].node.id),
      End: () => to(rows[rows.length - 1].node.id),
      ArrowRight: () => { if (open) to(rows[i + 1].node.id); else fold(node.id, false); },
      ArrowLeft: () => {
        if (open) return fold(node.id, true);
        const above = rows.slice(0, i).reverse().find((r) => r.depth < depth);
        if (above) to(above.node.id);
      },
      Enter: () => act(node),
      " ": () => act(node),
    };
    if (!next[e.key]) return;
    e.preventDefault();
    next[e.key]();
  };
  const phone = useContext(OnPhone);
  return (
    <div role="tree" aria-label={label} className="agents sheet" ref={tree} onKeyDown={walk}>
      {rows.map(({ node, depth }) => {
        const folded = shut.has(node.id) && node.under.length > 0;
        const below = folded ? flat(node.under).map((r) => r.node) : [];
        const needs = below.filter((n) => n.status === "needsYou").length;
        const spent = node.sub ? node.sub.tokens : node.agent.spent;
        return (
          <div key={node.id} role="treeitem" data-id={node.id} className="node" tabIndex={node.id === stop ? 0 : -1}
            aria-level={depth + 1} aria-selected={node.id === at} aria-expanded={node.under.length > 0 ? !folded : undefined}
            onClick={() => { to(node.id); if (!choose) act(node); }} onDoubleClick={choose && (() => act(node))}>
            {depth > 0 && <span className="guides" style={{ width: depth * 18 }} />}
            <span className={`twist ${folded ? "" : "open"}`} onClick={node.under.length > 0 ? (e) => { e.stopPropagation(); fold(node.id, !folded); } : undefined}>
              {node.under.length > 0 && <Icon name="chevron" />}
            </span>
            <Mark status={node.agent.away ? "ended" : node.status} />
            <span className="both-lines">
              <span className="one"><span className="name cut" title={node.title}>{node.title}</span>{!node.sub && node.agent.workedMs >= 1000 && <span className="when">{span(node.agent.workedMs)}</span>}</span>
              <span className="two">
                {folded
                  ? <span className={`cut ${needs ? "needs" : ""}`}>{below.length} below{needs > 0 && `, ${needs} need${needs === 1 ? "s" : ""} you`}</span>
                  : <span className={`cut step ${node.status === "needsYou" ? "needs" : ""}`}>{stepOf(node) ?? STATUS_WORD[node.status]}</span>}
                <span className="by cut">{by(node, phone)}</span>
                {spent > 0 && <span className="used">{tokens(spent)}</span>}
              </span>
            </span>
          </div>
        );
      })}
    </div>
  );
}

/** What was written between them, the last first. `of`: only what one of them wrote or
 *  was sent. */
export function Letters({ all, of, now }: { all: Letter[]; of?: string; now: number }) {
  const { sessions, far } = useContext(Others);
  const name = (id: string, was: string) => [...sessions, ...far].find((s) => s.id === id)?.title ?? was;
  const some = all.filter((m) => !of || m.from === of || m.to === of).reverse();
  if (some.length === 0) return null;
  return (
    <section className="letters" aria-label="Messages between agents">
      <h3>Messages between agents<span className="dim">{some.length}</span></h3>
      <ol>
        {some.map((m) => (
          <li key={m.id}>
            <p className="who">
              <span className="cut" title={name(m.from, m.fromTitle)}>{m.from === of ? "It" : name(m.from, m.fromTitle)}</span>
              <span aria-label="to">→</span>
              <span className="cut" title={name(m.to, m.toTitle)}>{m.to === of ? "it" : name(m.to, m.toTitle)}</span>
              <span className="when">{ago(m.atMs, now)}</span>
            </p>
            <LetterText text={m.text} />
          </li>
        ))}
      </ol>
    </section>
  );
}

/** Say something to one without leaving the others. */
function Tell({ deck, node }: { deck: Deck; node: Node }) {
  const [text, setText] = useState("");
  const [said, say] = useState<{ text: string; bad?: boolean } | null>(null);
  const [sending, setSending] = useState(false);
  const send = async () => {
    if (!text.trim() || sending) return;
    setSending(true);
    try {
      await deck.tellAgent(node.agent, text.trim());
      setText("");
      say({ text: atWork(node) ? "Sent. It reads this when it is done with what it is at." : "Sent." });
    } catch (why) {
      say({ text: messageOf(why), bad: true });
    } finally {
      setSending(false);
    }
  };
  return (
    <form className="tell-one" onSubmit={(e) => { e.preventDefault(); void send(); }}>
      <div className="writing">
        <textarea rows={2} aria-label={`Message to ${node.title}`} placeholder="Tell it something" value={text}
          onChange={(e) => { setText(e.target.value); say(null); }}
          onKeyDown={(e) => { if (e.key === "Enter" && !e.shiftKey && !e.nativeEvent.isComposing) { e.preventDefault(); void send(); } }} />
        <Button type="submit" look="filled" className="square" aria-label="Send" title="Send" disabled={!text.trim() || sending}><Icon name="send" /></Button>
      </div>
      {said && <p className={said.bad ? "bad" : "dim"} role={said.bad ? "alert" : "status"}>{said.text}</p>}
    </form>
  );
}

function Fact({ name, children }: { name: string; children: ReactNode }) {
  return children ? <div><dt>{name}</dt><dd>{children}</dd></div> : null;
}

/** The one that is chosen, and what can be done with it. */
function Details({ deck, node, all, parent, open, again }: {
  deck: Deck;
  node: Node;
  all: Letter[];
  parent: string | null;
  open: (() => void) | null;
  again: () => void;
}) {
  const { agent, sub, status } = node;
  const machine = useMachine();
  const [stopping, askStop] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const others = flat(node.under).map((r) => r.node).filter((n) => !n.sub && atWork(n));
  const stop = async (below: boolean) => { await deck.stopAgent(agent, below); again(); };
  const root = agent.parent === null;
  const spent = sub ? sub.tokens : agent.spent;
  const together = sub ? 0 : flat([node]).filter((r) => !r.node.sub).reduce((n, r) => n + r.node.agent.spent, 0);
  const step = stepOf(node);
  return (
    <div className="chosen">
      <h3>{node.title}</h3>
      <p className={`word is-${status}`}><Mark status={status} label={false} />{STATUS_WORD[status]}</p>
      {step && <p className="step">{step}</p>}
      <dl>
        {sub ? <Fact name="Subagent of">{agent.title}</Fact> : <Fact name="Agent">{agent.runtime}</Fact>}
        <Fact name={sub ? "Kind" : "Model"}>{sub ? sub.agentType : agent.model && modelName(agent.model)}</Fact>
        <Fact name="Machine">{agent.machine?.name ?? machine.charAt(0).toUpperCase() + machine.slice(1)}</Fact>
        <Fact name="Project">{agent.project && (agent.task ? `${agent.project}, on its own branch` : agent.project)}</Fact>
        {!sub && <Fact name="Started by">{parent ?? "You"}</Fact>}
        {!sub && <Fact name="Worked">{agent.workedMs >= 1000 && span(agent.workedMs)}</Fact>}
        <Fact name="Tokens">{[spent > 0 && tokens(spent), together > spent && `${tokens(together)} with those below`].filter(Boolean).join(", ")}</Fact>
      </dl>
      <div className="go">
        <Button look={status === "needsYou" ? "filled" : "edged"} disabled={!open} onClick={open ?? undefined}>{status === "needsYou" && !sub ? "Open and answer" : sub ? "Open its session" : "Open"}</Button>
        {!sub && (atWork(node) || others.length > 0) && (
          <Button look="edged" onClick={() => {
            setProblem(null);
            if (others.length > 0) askStop(true); else stop(false).catch((why) => setProblem(messageOf(why)));
          }}>{root && others.length > 0 ? "Stop all" : "Stop"}</Button>
        )}
      </div>
      {stopping && others.length > 0 && <StopWhich others={others} stop={stop} close={() => askStop(false)} />}
      {problem && <p className="bad" role="alert">{problem}</p>}
      {!open && <p className="dim">This window is not connected to {agent.machine?.name}. Pair it under Machines to open this.</p>}
      {!sub && !agent.away && <Tell key={node.id} deck={deck} node={node} />}
      {!sub && <Letters all={all} of={root ? undefined : agent.session} now={Date.now()} />}
    </div>
  );
}

const LOOK = "cowork-agents-look";
type Look = "list" | "map";

/** As a list or as a map, whichever it was the last time. */
function useLook(): [Look, (to: Look) => void] {
  const [look, set] = useState<Look>(() => { try { return localStorage.getItem(LOOK) === "map" ? "map" : "list"; } catch { return "list"; } });
  return [look, (to) => {
    set(to);
    try { localStorage.setItem(LOOK, to); } catch { /* It is forgotten with the window. */ }
  }];
}

export function AgentsPage({ deck, sessions }: { deck: Deck; sessions: Session[] }) {
  const { all, problem, again } = useWorking(deck);
  const { open } = useContext(Others);
  const [at, choose] = useState<string | null>(null);
  const [past, showPast] = useState(false);
  const page = useRef<HTMLDivElement>(null);
  const phone = useContext(OnPhone);
  const [look, setLook] = useLook();
  if (!all) {
    return <div className="blank">{problem ? <><h2>The agents cannot be shown</h2><p>{problem}</p></> : <p role="status">Looking who is at work</p>}</div>;
  }
  const roots = treesOf(all.agents, sessions);
  const { now, earlier } = runsOf(roots);
  if (now.length + earlier.length === 0) {
    return <div className="blank"><h2>Nobody is working</h2><p>Every agent at work appears here, with those it started and what they say to each other.</p></div>;
  }
  const working = flat(now).map((r) => r.node);
  const needs = working.filter((n) => n.status === "needsYou");
  const shown = [...working, ...(past ? flat(earlier).map((r) => r.node) : [])];
  // There is no room beside the tree on a phone, and a map wants all there is: one is
  // shown once it is chosen.
  const asked = phone || look === "map";
  const node = shown.find((n) => n.id === at) ?? (asked ? undefined : needs[0] ?? shown[0]);
  const root = node && roots.find((r) => flat([r]).some((x) => x.node.id === node.id));
  const way = (n: Node) => open(n.agent.session, n.agent.machine ?? undefined);
  const next = () => {
    const i = needs.findIndex((n) => n.id === node?.id);
    const { id } = needs[(i + 1) % needs.length];
    choose(id);
    if (page.current) focusOn(page.current, id);
  };
  // A subagent is part of its session's work, and its tokens are among that one's.
  const those = working.filter((n) => !n.sub);
  const spent = those.reduce((sum, n) => sum + n.agent.spent, 0);
  const Shape = look === "map" ? AgentsMap : Tree;
  const tree = (roots: Node[], label: string) => <Shape roots={roots} label={label} at={node?.id ?? null} choose={choose} act={(n) => way(n)?.()} />;
  return (
    <div className={`agents-page ${node ? "" : "alone"}`} ref={page}>
      <div className="scroll whole">
        <header>
          <h2 className="title">Agents</h2>
          <p className="dim">{now.length === 0 ? "Nobody is working" : [
            `${those.length} agent${those.length === 1 ? "" : "s"}`,
            `${those.filter((n) => n.status === "working").length} working`,
            spent > 0 && `${tokens(spent)} tokens`,
          ].filter(Boolean).join(" · ")}</p>
          {needs.length > 0 && <Button look="filled" onClick={next}>{needs.length === 1 ? "1 needs you" : `${needs.length} need you`}</Button>}
          <Choice label="Show them as" hidden value={look} options={[["list", "List"], ["map", "Map"]]} onChange={setLook} />
        </header>
        {problem && <p className="bad" role="alert">{problem}</p>}
        {now.length > 0 && tree(now, "Agents at work")}
        {earlier.length > 0 && (
          <section className="past">
            <button type="button" aria-expanded={past} onClick={() => showPast(!past)}><Icon name="chevron" />Earlier<span className="dim">{earlier.length}</span></button>
            {past && tree(earlier, "Earlier")}
          </section>
        )}
      </div>
      {node && root && (
        <aside className="scroll" aria-label="The chosen agent">
          {asked && <Button className="shut" onClick={() => choose(null)}>Done</Button>}
          <Details key={node.id} deck={deck} node={node} again={again} open={way(node)}
            parent={node.agent.parent && (all.agents.find((a) => a.session === node.agent.parent)?.title ?? parentOf(sessions, node.agent.session))}
            all={all.messages.filter((m) => flat([root]).some((r) => r.node.id === m.from || r.node.id === m.to))} />
        </aside>
      )}
    </div>
  );
}

/** What is said of one that started another and is not here. */
function parentOf(sessions: Session[], id: string): string {
  const on = sessions.find((s) => s.id === id)?.parentOn;
  return on ? `A session on ${on.name}` : "A session that is gone";
}

const SHOWN = "cowork-agents-beside";

const WORK = "cowork-work-beside";

/** Whether the tree is beside the sessions of one, or what a session gave out beside that.
 *  Kept, as it is a way to work. */
export function useBeside(work = false): [boolean, (on: boolean) => void] {
  const key = work ? WORK : SHOWN;
  const [on, set] = useState(() => { try { return (localStorage.getItem(key) ?? (work ? "yes" : "no")) === "yes"; } catch { return work; } });
  return [on, (on) => {
    set(on);
    try { localStorage.setItem(key, on ? "yes" : "no"); } catch { /* It is forgotten with the window. */ }
  }];
}

/** The tree a session is of, beside it. */
export function Beside({ deck, session }: { deck: Deck; session: string }) {
  const { all, problem } = useWorking(deck);
  const { sessions, open } = useContext(Others);
  const root = all && treesOf(all.agents, sessions).find((r) => flat([r]).some((x) => x.node.id === session));
  return (
    <aside className="beside scroll" aria-label="Agents of this run">
      {root ? <>
        <Tree roots={[root]} label="Agents of this run" at={session} act={(n) => { if (n.agent.session !== session) open(n.agent.session, n.agent.machine ?? undefined)?.(); }} />
        <Letters all={all.messages.filter((m) => flat([root]).some((r) => r.node.id === m.from || r.node.id === m.to))} now={Date.now()} />
      </> : <p className="dim" role="status">{problem ?? (all ? "It works alone now." : "Looking who is at work")}</p>}
    </aside>
  );
}
