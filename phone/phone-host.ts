/** The interface's `Host` on a phone. The first machine it was paired with is in the
 *  place of "this machine", as a phone has no daemon; the rest are the others. */
import type { Host, PhoneSide } from "../src/next/host";
import type { Machine as Listed } from "../src/next/Machines";
import { PhoneEar } from "./ear";
import * as keep from "./kept";
import { Net, within, type Link } from "./net";
import * as told from "./told";

/** The link, once it is loaded. */
export interface Phones {
  open(key: Uint8Array, relay: string, token: string): Promise<Link>;
}

/** What a window or `cowork-deckd invite` shows, as it is or as the link of the picture. */
export function parse(text: string): { id: string; code: string; relay: string; token: string } {
  const [, id, code, token, relay] = /^(?:https?:\/\/\S*#)?([0-9a-z]{40,}):([^:\s]+)(?::([^@\s]*)@(\S+))?$/i.exec(decodeURIComponent(text.trim())) ?? [];
  if (!id) throw new Error("This is not a code for pairing. On the computer, open Machines and press “Pair a phone”.");
  // A machine that names no relay is on the public ones.
  return relay ? { id, code, token, relay } : { id, code, token: "", relay: "public" };
}

declare const BUILD: string;

export class PhoneHosts implements PhoneSide {
  readonly build = typeof BUILD === "undefined" ? "by hand" : BUILD;
  private readonly net: Net;
  private readonly hosts = new Map<string, Host>();
  private readonly watchers = new Set<() => void>();
  constructor(private kept: keep.Kept, private readonly phones: Phones, version: string, private readonly name: string, private readonly begin = () => location.reload()) {
    this.net = new Net((relay, token) => phones.open(this.kept.key, relay, token), version, (m) => {
      void told.address(this.kept).then((to) => to && m.call("save_push", to)).catch(() => {});
      void m.call<{ id: string; name: string }>("this_device").then((now) => this.named(now), () => {});
    });
  }

  readonly machines = (): Listed[] => this.kept.machines;
  readonly watch = (tell: () => void) => { this.watchers.add(tell); return () => this.watchers.delete(tell); };
  readonly wake = () => this.net.wake();

  private async keep(change: Partial<keep.Kept>): Promise<void> {
    const first = this.kept.machines[0]?.id;
    this.kept = { ...this.kept, ...change };
    await keep.save(this.kept);
    // Everything stands on the first one.
    if (this.kept.machines[0]?.id !== first) this.begin();
    else for (const tell of this.watchers) tell();
  }

  /** A machine can be given another name long after it was paired. */
  private async named({ id, name }: { id: string; name: string }): Promise<void> {
    if (name && this.kept.machines.some((m) => m.id === id && m.name !== name))
      await this.keep({ machines: this.kept.machines.map((m) => (m.id === id ? { ...m, name } : m)) });
  }

  readonly pair = async (ticket: string): Promise<Listed> => {
    const { id, code, relay, token } = parse(ticket);
    const name = await within(20_000, this.net.pair({ id, code, relay, token }, this.name)).catch((why) => { throw why instanceof Error ? why : new Error(String(why)); });
    const now = { id, name, relay, token, pairedMs: Date.now() };
    const at = this.kept.machines.findIndex((m) => m.id === id);
    await this.keep({ machines: at < 0 ? [...this.kept.machines, now] : this.kept.machines.map((m, i) => (i === at ? now : m)) });
    return now;
  };

  readonly forget = async (id: string): Promise<void> => {
    await this.hosts.get(id)?.call("forget_push").catch(() => {});
    await this.keep({ machines: this.kept.machines.filter((m) => m.id !== id) });
  };

  readonly ear = (there: Host) => new PhoneEar(there);

  readonly told = () => told.state(this.kept);
  readonly tell = async (on: boolean): Promise<void> => {
    if (on) {
      const sender = this.kept.sender ?? await told.newSender();
      if (!this.kept.sender) await this.keep({ sender });
      await told.begin(sender);
      const to = await told.address(this.kept);
      if (to) await Promise.all(this.net.connected().map((m) => m.call("save_push", to)));
    } else {
      // One that is not reached now finds the address gone.
      await Promise.all(this.net.connected().map((m) => m.call("forget_push").catch(() => {})));
      await told.end();
    }
  };

  private readonly seekers = new Set<(machine: string, session: string) => void>();
  private sought: [string, string] | null = null;
  /** A notification was pressed. */
  readonly seek = (machine: string, session: string): void => {
    if (!this.kept.machines.some((m) => m.id === machine)) return;
    if (!this.seekers.size) this.sought = [machine, session];
    for (const go of this.seekers) go(machine, session);
  };
  readonly wanted = (go: (machine: string, session: string) => void) => {
    this.seekers.add(go);
    if (this.sought) go(...this.sought);
    this.sought = null;
    return () => this.seekers.delete(go);
  };

  readonly hostFor = (machine: string | null): Host => {
    const at = machine === null ? this.kept.machines[0] : this.kept.machines.find((m) => m.id === machine);
    const known = at && this.hosts.get(at.id);
    if (known) return known;
    const line = at && this.net.to(at);
    const host: Host = {
      phone: this,
      mockup: "./mockup",
      // `Machine` waits itself.
      pause: 0,
      attach: (heard) => line?.attach(heard) ?? Promise.reject({ kind: "notPaired", message: "This phone is not paired with it." }),
      call: async <T,>(method: string, params?: Record<string, unknown>): Promise<T> => {
        // What a daemon tells only the machine it is on.
        switch (method) {
          case "this_device": return { id: at?.id, name: this.kept.machines.find((m) => m.id === at?.id)?.name } as T;
          case "list_hosts": return this.machines().filter((m) => m.id !== at?.id) as T;
          case "list_devices": return [] as T;
        }
        if (!line) throw { code: "closed", message: "There is no connection." };
        return line.call<T>(method, params);
      },
      open: (url) => void window.open(url, "_blank", "noopener"),
      zoom: () => {},
      badge: (n) => { void (navigator as { setAppBadge?: (n: number) => Promise<void> }).setAppBadge?.(n).catch(() => {}); },
      // While the page is looked at, what is new is on it; while it is not, it sleeps.
      notify: async () => false,
      forward: async () => { throw new Error("It is open only on that machine, and a phone cannot reach its ports."); },
      unforward: async () => {},
      editors: async () => [],
      edit: async () => {},
    };
    if (at) this.hosts.set(at.id, host);
    return host;
  };
}
