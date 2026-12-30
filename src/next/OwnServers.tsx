/** The relay and the sync server a person runs themselves, which one line sets up: a
 *  release has neither (`servers.rs` in the core). */
import { useCallback, useContext, useEffect, useState, type FormEvent } from "react";
import type { Deck } from "./deck";
import { useMachine } from "./elsewhere";
import { messageOf } from "./host";
import { Button } from "./parts";
import { OnPhone } from "./Phone";

interface One { at: "own" | "built" | "default"; url: string | null }
interface Servers { relay: One; sync: One }

export const HOW = "https://github.com/followLemmi/cowork-deck/blob/main/docs/own-servers.md";
const host = (url: string | null) => url?.replace(/^https?:\/\//, "").replace(/\/$/, "");

export function OwnServers({ deck }: { deck: Deck }) {
  const [now, set] = useState<Servers | null>(null);
  const [open, setOpen] = useState(false);
  const [line, write] = useState("");
  const [busy, setBusy] = useState(false);
  const [said, say] = useState<{ text: string; bad?: boolean } | null>(null);
  const here = useMachine() === "this machine";
  const phone = useContext(OnPhone);
  // An older background service has no such setting.
  const read = useCallback(() => deck.host.call<Servers>("read_servers").then(set, () => {}), [deck]);
  useEffect(() => { void read(); }, [read]);
  if (!now) return null;
  const own = now.relay.at === "own" || now.sync.at === "own";
  const save = async (line: string | null) => {
    setBusy(true);
    say(null);
    try {
      const done = await deck.host.call<{ now: boolean }>("save_servers", { line });
      write("");
      setOpen(false);
      say({ text: done.now ? "Saved. If the relay is another one now, pair your phone again." : "Saved. The relay is used once the background service starts again, which it cannot do while sessions are at work. Then pair your phone again." });
      // It may be starting again just now.
      await read();
      void deck.sync.load();
    } catch (why) {
      say({ text: messageOf(why), bad: true });
    } finally {
      setBusy(false);
    }
  };
  const submit = (e: FormEvent) => { e.preventDefault(); void save(line); };
  return (
    <section className="group own-servers" aria-label="Your own servers">
      <h3>Your own servers</h3>
      <p className="dim settings-lead">
        A phone, and computers that cannot reach each other directly, are connected through a relay. Sync between computers needs a server.
        You can run both yourself, free of charge. <a href={HOW} onClick={(e) => { e.preventDefault(); deck.host.open(HOW); }}>How to</a>
      </p>
      <div className="sheet">
        <div className="settings-row">
          <span className="settings-what"><span className="name">Relay</span><span className="dim">{now.relay.url ? host(now.relay.url) : "Public ones, run by the makers of iroh. They cannot read what passes, and promise no speed."}</span></span>
        </div>
        <div className="settings-row">
          <span className="settings-what"><span className="name">Sync</span><span className="dim">{now.sync.url ? host(now.sync.url) : "No server, so nothing is synced"}</span></span>
        </div>
        {here && !phone && (open ? (
          <form className="settings-row own-line" onSubmit={submit}>
            <input className="field mono" type="password" aria-label="Line of your servers" placeholder="cowork-servers:…" spellCheck={false} autoComplete="off" autoFocus value={line} onChange={(e) => write(e.target.value)} />
            <Button look="edged" onClick={() => { setOpen(false); write(""); say(null); }}>Cancel</Button>
            <Button type="submit" look="filled" disabled={busy || !line.trim()}>Use them</Button>
          </form>
        ) : (
          <div className="settings-row own-line">
            <span className="settings-what dim">{own ? "Set on this computer" : "Whoever set them up has a line to paste"}</span>
            {own && <Button look="edged" disabled={busy} onClick={() => void save(null)}>Stop using them</Button>}
            <Button look="edged" disabled={busy} onClick={() => { setOpen(true); say(null); }}>{own ? "Change" : "Add"}</Button>
          </div>
        ))}
      </div>
      {said && <p className={`settings-lead ${said.bad ? "bad" : "dim"}`} role={said.bad ? "alert" : "status"}>{said.text}</p>}
    </section>
  );
}
