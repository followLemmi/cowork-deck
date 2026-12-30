/** What can be written after a slash, offered while it is (#736). */
import { useContext, useEffect, useId, useState, type KeyboardEvent } from "react";
import { FilesOf } from "./attach";
import type { Host } from "./host";

export interface Command { name: string; about: string; takes?: string }

/** The session it is written in, or the project where one is to begin. */
export type CommandsOf = { session: string } | { workspace: string | null };

/** Those with `typed` in them, and first the ones that begin with it. A plugin's are
 *  known by what comes after its name too. */
export function matching(all: Command[], typed: string): Command[] {
  const want = typed.toLowerCase();
  const rank = ({ name }: Command) => {
    const n = name.toLowerCase();
    return n.startsWith(want) ? 0 : n.slice(n.indexOf(":") + 1).startsWith(want) ? 1 : n.includes(want) ? 2 : 3;
  };
  return all.map((c) => [rank(c), c] as const).filter(([r]) => r < 3).sort(([a], [b]) => a - b).map(([, c]) => c);
}

export function useSlash(of: CommandsOf | undefined, text: string, put: (text: string) => void) {
  const host = useContext(FilesOf);
  const id = useId();
  const [known, setKnown] = useState<{ host: Host; key: string; all: Command[] } | null>(null);
  const [at, setAt] = useState(0);
  const [left, leave] = useState<string | null>(null);
  const typed = of ? /^\/(\S*)$/.exec(text)?.[1] : undefined;
  const writing = typed !== undefined;
  const key = JSON.stringify(of ?? null);
  // Each time, since the project may have got more meanwhile. A daemon that is older has none.
  useEffect(() => {
    if (!host || !writing) return;
    let gone = false;
    host.call<Command[]>("list_commands", JSON.parse(key)).then((all) => { if (!gone) setKnown({ host, key, all }); }, () => {});
    return () => { gone = true; };
  }, [host, key, writing]);
  useEffect(() => { setAt(0); if (!writing) leave(null); }, [typed, writing]);
  const found = writing && left === null && known?.host === host && known?.key === key ? matching(known!.all, typed) : [];
  const now = Math.min(at, found.length - 1);
  const choose = (c: Command) => put(`/${c.name} `);
  return {
    /** Whether the key was for the list. */
    key(e: KeyboardEvent): boolean {
      if (found.length === 0 || e.nativeEvent.isComposing) return false;
      const step = { ArrowDown: 1, ArrowUp: -1 }[e.key];
      if (step) setAt((now + step + found.length) % found.length);
      // Written out in full it is sent as any message is.
      else if (e.key === "Tab" && !e.shiftKey || e.key === "Enter" && !e.shiftKey && found[now].name !== typed) choose(found[now]);
      else if (e.key === "Escape") leave(typed!);
      else return false;
      e.preventDefault();
      e.stopPropagation();
      return true;
    },
    area: found.length > 0 ? { "aria-controls": id, "aria-activedescendant": `${id}-${now}`, "aria-autocomplete": "list" as const } : {},
    list: found.length > 0 && (
      <ul className="slash" role="listbox" id={id} aria-label="Commands">
        {found.map((c, i) => (
          <li key={c.name} id={`${id}-${i}`} role="option" aria-selected={i === now} ref={i === now ? (li) => li?.scrollIntoView?.({ block: "nearest" }) : undefined}
            // It is written on in the field, which keeps the keyboard up on a phone.
            onMouseDown={(e) => e.preventDefault()} onClick={() => choose(c)}>
            <span><b>/{c.name}</b>{c.takes && <span className="dim"> {c.takes}</span>}</span>
            <span className="dim cut">{c.about}</span>
          </li>
        ))}
      </ul>
    ),
  };
}
