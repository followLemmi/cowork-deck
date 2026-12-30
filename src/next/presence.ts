/** Whether the person is at this window, for the machines it shows: one with nobody at any
 *  of its windows tells their phone instead (`daemon/push.rs`). A window that is open on
 *  a desk they have left says nothing of where they are. */
import type { Deck } from "./deck";

/** How long after the last touch somebody is still taken to be there. */
export const LEFT = 120_000;

/** Say it to each of `decks` as it changes, and to one that is connected anew. Returns the
 *  way to stop. */
export function attend(decks: Iterable<Deck>): () => void {
  const all = [...decks];
  let touched = Date.now();
  let here: boolean | null = null;
  const told = new Map<Deck, boolean>();
  const tell = () => {
    for (const deck of all) {
      const open = deck.read().link.at === "open";
      if (!open) told.delete(deck);
      else if (here !== null && told.get(deck) !== here) {
        told.set(deck, here);
        // One of an earlier release does not know of it.
        deck.host.call("i_am_here", { here }).catch(() => {});
      }
    }
  };
  const look = () => {
    here = document.visibilityState === "visible" && document.hasFocus() && Date.now() - touched < LEFT;
    tell();
  };
  const touch = () => { touched = Date.now(); if (!here) look(); };
  const TOUCHES = ["pointerdown", "pointermove", "keydown", "wheel", "focus"] as const;
  for (const kind of TOUCHES) window.addEventListener(kind, touch, { capture: true, passive: true });
  window.addEventListener("blur", look);
  document.addEventListener("visibilitychange", look);
  const timer = setInterval(look, 15_000);
  const stops = all.map((deck) => deck.watch(tell));
  look();
  return () => {
    for (const kind of TOUCHES) window.removeEventListener(kind, touch, true);
    window.removeEventListener("blur", look);
    document.removeEventListener("visibilitychange", look);
    clearInterval(timer);
    for (const stop of stops) stop();
  };
}
