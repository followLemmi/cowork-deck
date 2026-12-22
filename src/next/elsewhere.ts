/** What is on this computer and what is on the machine that is looked at (#293). A
 *  path or a `localhost` of the one means nothing on the other, so each of them is
 *  either carried over or said to be out of reach, and never passed on as it is. */
import { createContext, useCallback, useContext, useState } from "react";
import { messageOf, type Host } from "./host";

/** The name of the machine that is looked at, or `null` for this one. */
export const Elsewhere = createContext<string | null>(null);

/** How the machine that is looked at is called in a sentence. */
export const useMachine = (): string => useContext(Elsewhere) ?? "this machine";

/** The files of this computer that something copied or dropped names, by their paths. */
export function pathsIn(data: DataTransfer): string[] {
  const lines = (data.getData("text/uri-list") || data.getData("text/plain")).split(/\r?\n/).filter((l) => l && !l.startsWith("#"));
  if (lines.length === 0 || !lines.every((l) => /^file:\/\//i.test(l))) return [];
  try {
    const paths = lines.map((l) => decodeURIComponent(new URL(l).pathname));
    // A line break in a name would be Enter in a shell.
    // eslint-disable-next-line no-control-regex
    return paths.some((p) => /[\x00-\x1f\x7f]/.test(p)) ? [] : paths;
  } catch {
    return [];
  }
}

/** Why the paths of files on this computer were not put where something on `machine`
 *  would read them. `how` is the way to carry them over. */
export function outOfReach(paths: string[], machine: string, how: string): string {
  const names = paths.map((p) => p.split("/").filter(Boolean).pop() ?? p).join(", ");
  return `${names} ${paths.length === 1 ? "is" : "are"} on this computer, where ${machine} cannot read ${paths.length === 1 ? "it" : "them"}. ${how}`;
}

/** `url`, if it is a page that only the machine it was written on can open. */
export function localPage(url: string): URL | null {
  try {
    const page = new URL(url);
    return /^(localhost|.+\.localhost|127(\.\d+){3}|0\.0\.0\.0|\[::1?\])$/.test(page.hostname) ? page : null;
  } catch {
    return null;
  }
}

/** The ports of another machine that are open on this one: from the line of ports,
 *  and from a link somebody there wrote (#574). */
export class Forwards {
  private open: ReadonlyMap<number, number> = new Map();
  private watchers = new Set<() => void>();

  constructor(private readonly host: Host) {}

  readonly watch = (tell: () => void) => {
    this.watchers.add(tell);
    return () => { this.watchers.delete(tell); };
  };
  /** The port here, by the port there. */
  readonly read = () => this.open;

  private keep(change: (next: Map<number, number>) => void): void {
    const next = new Map(this.open);
    change(next);
    this.open = next;
    for (const tell of this.watchers) tell();
  }

  /** Open a page of that machine in this one's browser. */
  readonly page = async (page: URL): Promise<void> => {
    const port = Number(page.port) || (page.protocol === "https:" ? 443 : 80);
    // Asked each time: one that is open is given again, and one that ended with its
    // connection is made anew.
    const local = await this.host.forward(port);
    if (this.open.get(port) !== local) this.keep((next) => next.set(port, local));
    const here = new URL(page);
    // A name such as `shop.localhost` may be what the server tells its sites by.
    if (!here.hostname.endsWith(".localhost")) here.hostname = "localhost";
    here.port = String(local);
    this.host.open(here.href);
  };

  readonly stop = (port: number): void => {
    this.keep((next) => next.delete(port));
    void this.host.unforward(port);
  };
}

/** Kept with the connection rather than with what shows them: looking at another
 *  machine for a while ends no forward. */
const all = new WeakMap<Host, Forwards>();
export function forwardsOf(host: Host): Forwards {
  let found = all.get(host);
  if (!found) all.set(host, found = new Forwards(host));
  return found;
}

/** Opens the links of what `host` sends, where `elsewhere` is its name if it is another
 *  machine: an agent there says `localhost` and means its own. `problem` is why the
 *  last one was not opened. */
export function usePages(host: Host, elsewhere: string | null) {
  const [problem, setProblem] = useState<string | null>(null);
  const open = useCallback((url: string) => {
    setProblem(null);
    const page = elsewhere === null ? null : localPage(url);
    if (!page) return host.open(url);
    forwardsOf(host).page(page).catch((why) => setProblem(`${page.host} on ${elsewhere} could not be opened here: ${messageOf(why)}`));
  }, [host, elsewhere]);
  return { open, problem, close: () => setProblem(null) };
}
