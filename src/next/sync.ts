/** The sync between this person's machines (ADR-0032), as the daemon of the machine that
 *  is looked at says it. */
import type { Deck } from "./deck";
import { messageOf } from "./host";

export interface SyncMachine { id: string; name: string; addedMs: number; me: boolean }
/** A project of another machine, `came`, and one here of the same repository. */
export interface Alike { came: string; cameName: string; mine: string; mineName: string; repo: string }
/** `Shown` in the core's `core/vault.rs`. */
export interface Shared {
  server: boolean;
  on: boolean;
  machines: SyncMachine[];
  /** Every project, and those to come. */
  every: boolean;
  shared: string[];
  away: { id: string; name: string }[];
  alike: Alike[];
  doneMs: number | null;
  problem: string | null;
  /** Files that stay here. */
  odd: string[];
}

export class Sync {
  private state: Shared | null = null;
  private watchers = new Set<() => void>();
  /** Counts readings, so that an older one does not take the place of a newer. */
  private asked = 0;

  constructor(private deck: Deck) {}

  /** `null` until it is read, and where the core has none. */
  readonly read = () => this.state;
  readonly watch = (tell: () => void): (() => void) => {
    this.watchers.add(tell);
    return () => this.watchers.delete(tell);
  };

  readonly load = async (): Promise<void> => {
    const turn = ++this.asked;
    let state: Shared | null;
    try {
      state = await this.deck.host.call<Shared>("read_vault");
    } catch (why) {
      // Without one the core is of before there was any, and nothing is said of it.
      state = this.state && { ...this.state, problem: messageOf(why) };
    }
    if (turn !== this.asked) return;
    this.state = state;
    for (const tell of this.watchers) tell();
  };

  /** Do something and read what came of it. */
  readonly act = async <T = null>(method: string, params?: Record<string, unknown>): Promise<T> => {
    const said = await this.deck.host.call<T>(method, params);
    await this.load();
    return said;
  };
}

/** What a person is to look at, in a few words, or nothing. */
export function wants(s: Shared | null): string | null {
  if (!s) return null;
  if (s.alike.length) return s.alike.length === 1 ? "Sync has a question" : `Sync has ${s.alike.length} questions`;
  return s.problem ? "Sync stopped" : null;
}

/** An address as a person says it. */
export const plainRepo = (url: string) => url.replace(/^(https?:\/\/|ssh:\/\/)?(git@)?/, "").replace(/\.git\/?$/, "").replace(":", "/");

export function ago(ms: number, now: number): string {
  const minutes = Math.floor((now - ms) / 60_000);
  if (minutes < 1) return "just now";
  if (minutes < 60) return `${minutes} min ago`;
  const hours = Math.floor(minutes / 60);
  return hours < 24 ? `${hours} h ago` : new Date(ms).toLocaleDateString("en", { day: "numeric", month: "short" });
}
