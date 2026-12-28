// @vitest-environment jsdom
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { Deck } from "../../src/next/deck";
import { attend, LEFT } from "../../src/next/presence";

let focused = true;
beforeEach(() => { vi.useFakeTimers(); focused = true; vi.spyOn(document, "hasFocus").mockImplementation(() => focused); });
afterEach(() => { vi.useRealTimers(); vi.restoreAllMocks(); });

function deck() {
  const said: boolean[] = [];
  const watchers = new Set<() => void>();
  let at = "open";
  return {
    said, turn: (to: string) => { at = to; for (const w of watchers) w(); },
    is: { read: () => ({ link: { at } }), watch: (w: () => void) => { watchers.add(w); return () => watchers.delete(w); }, host: { call: async (_: string, { here }: { here: boolean }) => void said.push(here) } } as unknown as Deck,
  };
}

it("says that a person is there, that they left it alone, and that they are back", () => {
  const d = deck();
  const stop = attend([d.is]);
  expect(d.said).toEqual([true]);
  vi.advanceTimersByTime(LEFT + 15_000);
  expect(d.said).toEqual([true, false]);
  window.dispatchEvent(new Event("pointerdown"));
  expect(d.said).toEqual([true, false, true]);
  focused = false;
  window.dispatchEvent(new Event("blur"));
  expect(d.said).toEqual([true, false, true, false]);
  stop();
  focused = true;
  window.dispatchEvent(new Event("pointerdown"));
  expect(d.said).toHaveLength(4);
});

it("says it again to a machine that is connected anew", () => {
  const d = deck();
  const stop = attend([d.is]);
  d.turn("lost");
  d.turn("open");
  d.turn("open");
  expect(d.said).toEqual([true, true]);
  stop();
});
