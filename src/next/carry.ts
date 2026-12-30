/** Carrying one of several things to another place among them with the pointer. */
import type { PointerEvent as Pressed } from "react";

/** How far a press has to go before it is a drag. */
const SLIP = 4;

/** From a press on it until it is let go. It is put before the first whose middle is below the pointer,
 *  which is marked with `data-before`, or after the last, marked with `data-after`. Escape leaves it. */
export function carry(e: Pressed<HTMLElement>, of: {
  id: string;
  /** Those it is among, in order, each with the id `nameOf` gives. */
  rows: () => HTMLElement[];
  nameOf: (row: HTMLElement) => string | undefined;
  hold: (on: boolean) => void;
  /** `null` is after all of them. */
  place: (before: string | null) => void;
}): void {
  if (e.button !== 0) return;
  e.preventDefault();
  const from = e.clientY;
  let to: string | null | undefined;
  const mark = (on: string | null | undefined) => of.rows().forEach((r, n, a) => {
    r.toggleAttribute("data-before", on !== undefined && of.nameOf(r) === on);
    r.toggleAttribute("data-after", on === null && n === a.length - 1);
  });
  const move = (e: PointerEvent) => {
    if (to === undefined && Math.abs(e.clientY - from) < SLIP) return;
    of.hold(true);
    const next = of.rows().find((r) => { const box = r.getBoundingClientRect(); return of.nameOf(r) !== of.id && e.clientY < box.top + box.height / 2; });
    to = next ? of.nameOf(next) : null;
    mark(to);
  };
  const over = () => {
    for (const [type, f] of all) window.removeEventListener(type, f as EventListener, true);
    mark(undefined);
    of.hold(false);
  };
  const up = () => {
    const was = to;
    over();
    if (was === undefined) return;
    // What it was held by is not pressed as well.
    const quiet = (e: Event) => { e.stopPropagation(); e.preventDefault(); };
    window.addEventListener("click", quiet, true);
    setTimeout(() => window.removeEventListener("click", quiet, true));
    of.place(was);
  };
  const key = (e: KeyboardEvent) => { if (e.key === "Escape") { e.stopPropagation(); over(); } };
  const all = [["pointermove", move], ["pointerup", up], ["pointercancel", over], ["keydown", key]] as const;
  for (const [type, f] of all) window.addEventListener(type, f as EventListener, true);
}
