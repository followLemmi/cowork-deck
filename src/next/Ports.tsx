/** The ports that something the deck started listens on, on another machine, and
 *  each opened in this machine's browser with one press (#574). This machine's own
 *  are on `localhost` already, so the line is only for another. */
import { useEffect, useState } from "react";
import type { Host } from "./host";
import { messageOf } from "./host";
import { Icon } from "./parts";

/** A port as the daemon lists it. */
export interface Listening {
  port: number;
  program: string;
  /** Where it runs, which says whose it is. */
  dir: string | null;
}

/** How often the list is asked for again while it is shown. */
const EVERY = 4000;

/** What is open here, by the port there, kept with the connection rather than the
 *  line: looking at another machine for a while ends no forward. */
const opened = new WeakMap<Host, Map<number, number>>();

export function Ports({ host }: { host: Host }) {
  const [ports, setPorts] = useState<Listening[]>([]);
  const [open, setOpen] = useState<ReadonlyMap<number, number>>(() => new Map(opened.get(host)));
  const [busy, setBusy] = useState<number | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  useEffect(() => {
    let live = true;
    const look = () => host.call<Listening[]>("list_ports").then((found) => { if (live) setPorts(found); }, () => {});
    void look();
    const timer = setInterval(() => void look(), EVERY);
    return () => {
      live = false;
      clearInterval(timer);
    };
  }, [host]);

  const keep = (next: Map<number, number>) => {
    opened.set(host, next);
    setOpen(next);
  };
  const go = async (port: number) => {
    setProblem(null);
    let local = open.get(port);
    if (local === undefined) {
      setBusy(port);
      try {
        local = await host.forward(port);
      } catch (why) {
        setProblem(messageOf(why));
        return;
      } finally {
        setBusy(null);
      }
      keep(new Map(open).set(port, local));
    }
    host.open(`http://localhost:${local}/`);
  };
  const stop = (port: number) => {
    const next = new Map(open);
    next.delete(port);
    keep(next);
    void host.unforward(port);
  };

  // One that is open stays in the line after its program stopped listening.
  const shown = [...ports, ...[...open.keys()].filter((p) => !ports.some((l) => l.port === p)).map((port) => ({ port, program: "", dir: null }))];
  if (shown.length === 0) return null;
  return (
    <div className="ports" role="group" aria-label="Ports">
      {shown.map((p) => {
        const local = open.get(p.port);
        const where = p.dir ? `, in ${p.dir}` : "";
        return (
          <span key={p.port} className={`port${local !== undefined ? " open" : ""}`}>
            <button type="button" className="go" disabled={busy === p.port}
              title={local !== undefined ? `Open localhost:${local} in the browser` : `Open in this machine's browser: ${p.program || "port"} ${p.port}${where}`}
              onClick={() => void go(p.port)}>
              <span className="num">{p.port}</span>
              {local !== undefined && local !== p.port && <span className="dim">→ {local}</span>}
              {p.program && <span className="cut dim">{p.program}</span>}
              <Icon name="out" />
            </button>
            {local !== undefined && (
              <button type="button" className="stop" aria-label={`Stop opening ${p.port} here`} title="Stop opening it here" onClick={() => stop(p.port)}>
                <Icon name="close" />
              </button>
            )}
          </span>
        );
      })}
      {problem && <p className="bad" role="alert">{problem}</p>}
    </div>
  );
}
