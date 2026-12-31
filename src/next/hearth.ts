/** Which machine a person's own things are taken from on a phone: the trackers, the
 *  favourites and the plans (ADR-0039). A phone has no machine of its own, and whichever
 *  answers first may have none of them. */
import type { Deck } from "./deck";
import type { List } from "./lists";

const KEY = "cowork.hearth";
/** How long the one it was last time is waited for before another stands in for it. */
const WAIT = 2500;

/** Whether there is anything of the person's own on it. */
async function hasThings(deck: Deck): Promise<boolean> {
  const [accounts, lists] = await Promise.all([
    deck.jiraAccounts().catch(() => []),
    deck.host.call<List[]>("read_lists").catch((): List[] => []),
  ]);
  return accounts.length > 0 || lists.some((l) => l.items.length > 0);
}

export class Hearth {
  private decks: ReadonlyMap<string | null, Deck> = new Map();
  private stops: (() => void)[] = [];
  private readonly asked = new Map<Deck, boolean | null>();
  private at: string | null = null;
  private waited = false;
  /** The person said so, for as long as the page is open. */
  private said = false;

  /** `idOf` is the lasting name of a machine: the first in the list is `null`, and may be
   *  another one tomorrow. */
  constructor(private readonly idOf: (machine: string | null) => string | undefined, private readonly tell: (machine: string | null) => void) {}

  /** Follow these from now on, until what is returned is called. */
  follow(decks: ReadonlyMap<string | null, Deck>): () => void {
    this.decks = decks;
    this.stops = [...decks.values()].map((d) => d.watch(this.look));
    const timer = setTimeout(() => { this.waited = true; this.look(); }, WAIT);
    this.look();
    return () => { clearTimeout(timer); for (const stop of this.stops) stop(); };
  }

  /** `keep`: also from now on, and not only because the usual one is off. */
  choose(machine: string | null, keep: boolean): void {
    this.said = true;
    if (keep) this.remember(machine);
    this.go(machine);
  }

  private remember(machine: string | null): void {
    const id = this.idOf(machine);
    if (id) localStorage.setItem(KEY, id);
  }

  private go(machine: string | null): void {
    if (machine === this.at) return;
    this.at = machine;
    this.tell(machine);
  }

  private readonly look = (): void => {
    if (this.said) return;
    const on = [...this.decks].filter(([, d]) => d.read().known);
    const usual = localStorage.getItem(KEY);
    const it = usual === null ? undefined : [...this.decks].find(([m]) => this.idOf(m) === usual);
    if (it?.[1].read().known) return this.go(it[0]);
    const now = this.decks.get(this.at);
    if (!now?.read().known && on.length && (this.waited || (it?.[1] ?? now)?.read().link.at === "failed")) this.go(on[0][0]);
    // One that is only off keeps its place, and one that was forgotten does not.
    if (it) return;
    if (usual !== null) {
      if (!this.waited) return;
      localStorage.removeItem(KEY);
    }
    for (const [machine, deck] of on) {
      if (this.asked.has(deck)) continue;
      this.asked.set(deck, null);
      void hasThings(deck).then((has) => {
        this.asked.set(deck, has);
        if (!has || this.said || localStorage.getItem(KEY) !== null) return;
        this.remember(machine);
        this.go(machine);
      });
    }
  };
}
