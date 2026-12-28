/** The lines of a phone to its machines. A browser has only the relay, and a phone puts
 *  the page to sleep and lets go of the network without a word (#717). */
import type { Heard, NotAttached } from "../src/next/host";
import type { Paired } from "./kept";

/** What `crates/cowork-phone` gives. */
export interface Link {
  pair(host: string, code: string, name: string): Promise<string>;
  attach(host: string, version: string, heard: (said: string) => void): Promise<Line>;
  close(): Promise<void>;
}
export interface Line {
  core(): string;
  call(method: string, params: string): Promise<string>;
  close(): void;
}

export const within = <T,>(ms: number, p: Promise<T>): Promise<T> =>
  Promise.race([p, new Promise<T>((_, no) => setTimeout(() => no(new Error(`There was no answer in ${ms / 1000} seconds.`)), ms))]);

/** How long a machine has to answer: a new connection, and one that is there. */
const ANSWER = 6000;
const ALIVE = 1000;

function why(e: unknown): NotAttached {
  try {
    const said = JSON.parse(String(e)) as NotAttached;
    if (said.kind) return said;
  } catch { /* It is not from the link, then. */ }
  return { kind: "unreachable", message: e instanceof Error ? e.message : String(e) };
}

/** A phone on one relay, where there can be only one of it at a time. */
class OnRelay {
  private link: Promise<Link> | undefined;
  readonly lines = new Set<Machine>();
  constructor(private readonly begin: () => Promise<Link>) {}

  readonly get = (): Promise<Link> => {
    if (!this.link) {
      const link = this.link = this.begin();
      link.catch(() => { if (this.link === link) this.link = undefined; });
    }
    return this.link;
  };
  /** One whose connection to the relay died waits long before it tries again. A new one
   *  does not. */
  readonly renew = (old = this.link): void => {
    if (this.link === old) this.link = undefined;
    void old?.then((l) => l.close()).catch(() => {});
  };
}

export class Machine {
  private line: Line | undefined;
  private end: (() => void) | undefined;
  private failed = 0;
  private failedAt = 0;
  private hurry: (() => void) | undefined;
  constructor(private readonly at: Paired, private readonly relay: OnRelay, private readonly version: string, private readonly met: (m: Machine) => void) {}

  readonly attach = async (heard: (heard: Heard) => void): Promise<{ version: string; outdated: boolean }> => {
    this.end?.();
    // It is asked again as soon as it is lost, so the waiting is done here.
    const wait = Math.min(500 * this.failed, 5000) - (Date.now() - this.failedAt);
    if (this.failed && wait > 0) await new Promise<void>((ok) => { this.hurry = ok; setTimeout(ok, wait); });
    try {
      return await this.once(heard);
    } catch (e) {
      // A relay that was silent is tried by a new way before it is said.
      if ((e as NotAttached).kind !== "unreachable" || this.failed > 1) throw e;
      return await this.once(heard);
    }
  };

  private async once(heard: (heard: Heard) => void): Promise<{ version: string; outdated: boolean }> {
    let over = false;
    const end = () => {
      if (over) return;
      over = true;
      if (this.end === end) { this.line = this.end = undefined; this.relay.lines.delete(this); }
      line?.then((l) => l.close()).catch(() => {});
      heard({ kind: "closed" });
    };
    let line: Promise<Line> | undefined;
    const by = this.relay.get();
    try {
      const link = await within(ANSWER, by);
      line = link.attach(this.at.id, this.version, (said) => {
        const h = JSON.parse(said) as Heard;
        if (h.kind === "closed") end(); else if (!over) heard(h);
      });
      const got = await within(ANSWER, line);
      this.line = got;
      this.end = end;
      this.relay.lines.add(this);
      this.failed = 0;
      heard({ kind: "route", way: "relayed" });
      this.met(this);
      return { version: (JSON.parse(got.core()) as { version: string }).version, outdated: false };
    } catch (e) {
      over = true;
      line?.then((l) => l.close()).catch(() => {});
      this.failed++;
      this.failedAt = Date.now();
      const said = why(e);
      // Unless it serves another machine well.
      if (said.kind === "unreachable" && !this.relay.lines.size) this.relay.renew(by);
      throw said;
    }
  }

  readonly call = async <T,>(method: string, params: Record<string, unknown> = {}): Promise<T> => {
    if (!this.line) throw { code: "closed", message: "There is no connection." };
    const { ok, error } = JSON.parse(await this.line.call(method, JSON.stringify(params))) as { ok: T; error?: unknown };
    if (error) throw error;
    return ok;
  };

  /** Whether it still answers. */
  readonly alive = async (): Promise<boolean> => {
    try {
      const { error } = JSON.parse(await within(ALIVE, this.line!.call("this_device", "{}"))) as { error?: { code: string } };
      return error?.code !== "closed";
    } catch { return false; }
  };
  readonly drop = (): void => this.end?.();
  /** Do not wait any longer to try again. */
  readonly now = (): void => { this.failed = 0; this.hurry?.(); };
}

/** All of them. */
export class Net {
  private readonly relays = new Map<string, OnRelay>();
  private readonly all = new Set<Machine>();
  constructor(private readonly begin: (relay: string, token: string) => Promise<Link>, private readonly version: string, private readonly met: (m: Machine) => void = () => {}) {}

  private on(at: { relay: string; token: string }): OnRelay {
    const key = `${at.relay} ${at.token}`;
    const relay = this.relays.get(key) ?? new OnRelay(() => this.begin(at.relay, at.token));
    this.relays.set(key, relay);
    return relay;
  }
  readonly to = (at: Paired): Machine => {
    const machine = new Machine(at, this.on(at), this.version, this.met);
    this.all.add(machine);
    return machine;
  };
  /** Pair with the machine of a ticket, and what it calls itself. */
  readonly pair = async ({ id, code, ...at }: { id: string; code: string; relay: string; token: string }, name: string): Promise<string> =>
    (await within(ANSWER, this.on(at).get())).pair(id, code, name);

  /** The page is looked at again, or the network is back: each line is asked, and one that
   *  does not answer is made anew. */
  readonly wake = async (): Promise<void> => {
    for (const m of this.all) m.now();
    await Promise.all([...this.relays.values()].map(async (relay) => {
      const lines = [...relay.lines];
      const alive = await Promise.all(lines.map((m) => m.alive()));
      const dead = lines.filter((m, i) => !alive[i] && relay.lines.has(m));
      if (lines.length && dead.length === lines.length) relay.renew();
      for (const m of dead) m.drop();
    }));
  };

  readonly connected = (): Machine[] => [...this.relays.values()].flatMap((r) => [...r.lines]);
}
