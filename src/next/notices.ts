/** Telling a person outside the window that a session wants them. Only the client
 *  does it while one is attached; `daemon/notices.rs` has the rest of the rule. */
import { createContext } from "react";
import type { Deck } from "./deck";
import { farOf, sessionsOf, type Known, type Session, type Status } from "./model";

/** `Level` in the core: also what is finished, only what cannot go on, or nothing. */
export type Level = "all" | "needed" | "none";

/** The setting, for the menu that changes it. `null` where the daemon has none. */
export const NoticesIn = createContext<{ level: Level; choose: (to: Level) => void } | null>(null);

/** How long a session has to want somebody before that is told. An agent often goes
 *  on by itself, and a person at the window is often quicker. */
const PAUSE = 1500;

const WORD: Partial<Record<Status, string>> = { needsYou: "Needs your answer", failed: "Stopped with an error" };

/** What there is to say of a session that was `before` and is now this, if anything. */
export function news(before: Status | undefined, s: Session, level: Level, all: Session[] = []): string | null {
  if (level === "none" || before === s.status) return null;
  // What a review comes to is told of its task.
  if (s.review && s.status !== "needsYou") return null;
  // The session it works for looks at what became of it, and says what the person is to know.
  if (s.inPool && s.status !== "needsYou") return null;
  const word = WORD[s.status];
  if (word) return word;
  // A helper's end is its task's business, and a pull request that merges says so itself.
  const ended = before === "working" && !s.agent && (s.status === "finished" || s.status === "inReview");
  // What a session started for itself is for that one to hear of, while it is at it.
  if (ended && all.some((p) => p.id === s.parent && p.status === "working")) return null;
  return ended && level === "all" ? "Finished" : null;
}

/** Listen to a deck, and `say` what is new with the session it is about. `inSight`
 *  says whether the person is looking at one. Returns the way to stop. */
export function tellOf(deck: Deck, asked: { level: () => Level; elsewhere?: (machine: string) => boolean; inSight: (session: string) => boolean; say: (s: Session, what: string) => void }): () => void {
  // What was there first is not news, and is kept while the connection is lost.
  let before: Map<string, Status> | null = null;
  let last: Known | null = null;
  const waiting = new Map<string, ReturnType<typeof setTimeout>>();
  const all = () => (last ? [...sessionsOf(last), ...farOf(last)] : []);
  const statuses = () => new Map(all().map((s) => [s.id, s.status]));

  const look = () => {
    const { known } = deck.read();
    if (!known || known === last) return;
    last = known;
    const sessions = all();
    for (const s of before ? sessions : []) {
      const what = news(before!.get(s.id), s, asked.level(), sessions);
      if (before!.get(s.id) !== s.status) {
        clearTimeout(waiting.get(s.id));
        waiting.delete(s.id);
      }
      if (!what) continue;
      waiting.set(s.id, setTimeout(() => {
        waiting.delete(s.id);
        // Its title may have come meanwhile.
        const now = all().find((n) => n.id === s.id);
        if (now?.status === s.status && !asked.inSight(s.id) && !(s.on && asked.elsewhere?.(s.on.id))) asked.say(now, what);
      }, PAUSE));
    }
    before = statuses();
  };
  look();
  const stop = deck.watch(look);
  return () => {
    stop();
    for (const timer of waiting.values()) clearTimeout(timer);
  };
}
