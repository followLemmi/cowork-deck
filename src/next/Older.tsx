/** Sessions the terminal window left, each of which can go on here as a chat. */
import { useCallback, useEffect, useState } from "react";
import type { Deck } from "./deck";
import { messageOf } from "./host";
import { ago, type Workspace } from "./model";
import { Button, Icon } from "./parts";

/** `older::Older` in the core. */
export interface Older { session: string; title: string; workspaceId: string | null; cwd: string; atMs: number | null }

/** They, and the way to look again. None where the daemon knows of no such thing. */
export function useOlder(deck: Deck | undefined): readonly [Older[], () => void] {
  const [all, set] = useState<Older[]>([]);
  const [round, again] = useState(0);
  useEffect(() => {
    let left = false;
    deck?.host.call<Older[]>("list_older").then((all) => { if (!left) set(all); }, () => {});
    return () => { left = true; };
  }, [deck, round]);
  return [all, useCallback(() => again((n) => n + 1), [])];
}

export function OlderPart({ deck, older, again, workspaces, now, open }: {
  deck: Deck;
  older: Older[];
  again: () => void;
  workspaces: Workspace[];
  now: number;
  open: (session: string) => void;
}) {
  const [busy, setBusy] = useState<string | null>(null);
  const [problem, say] = useState<string | null>(null);
  if (older.length === 0) return null;
  const attempt = (session: string, does: () => Promise<unknown>) => {
    setBusy(session);
    say(null);
    does().catch((why) => say(messageOf(why))).finally(() => { setBusy(null); again(); });
  };
  return (
    <section className="group" aria-label="From the terminal window">
      <h3><span>From the terminal window</span><span className="dim">{older.length}</span></h3>
      <ul className="sheet">
        {older.map((o) => (
          <li key={o.session} className="older">
            <Icon name="shell" />
            <span className="name cut" title={o.title}>{o.title}</span>
            <span className="place cut" title={o.cwd}>{workspaces.find((w) => w.id === o.workspaceId)?.name ?? o.cwd}</span>
            <span className="when">{o.atMs !== null && ago(o.atMs, now)}</span>
            <Button look="edged" disabled={busy !== null} aria-label={`Go on with ${o.title}`} onClick={() => attempt(o.session, async () => open(await deck.takeOlder(o.session)))}>Go on here</Button>
            <Button className="square" disabled={busy !== null} aria-label={`Take ${o.title} off the list`} title="Take it off the list. Claude Code keeps the conversation" onClick={() => attempt(o.session, () => deck.host.call("leave_older", { session: o.session }))}><Icon name="close" /></Button>
          </li>
        ))}
      </ul>
      {problem ? <p className="bad older-about" role="alert">{problem}</p>
        : <p className="dim older-about">Each goes on as a chat, with what was said in it, and leaves the terminal window.</p>}
    </section>
  );
}
