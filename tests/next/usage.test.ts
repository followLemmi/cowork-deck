import { expect, it } from "vitest";
import type { LimitWindow, Offered, Profile, RuntimeUsage, Usage } from "../../src/next/model";
import { profileUsage, reading, resets } from "../../src/next/Usage";

const codex: Offered = { id: "codex", name: "Codex", key: "OPENAI_API_KEY", elsewhere: ["CODEX_HOME"] };
const w = (more: Partial<LimitWindow> = {}): LimitWindow =>
  ({ id: "primary", label: "5-hour limit", usedFraction: 0.2, amount: null, resetsAt: null, state: "ok", source: "reported", note: null, ...more });
const all = (more: Partial<Usage> = {}): RuntimeUsage[] =>
  [{ runtime: codex, usage: { provider: "codex", plan: "plus", windows: [w()], credit: null, error: null, ...more } }];
const p = (more: Partial<Profile> = {}): Profile =>
  ({ id: "p", name: "P", runtime: "codex", endpoint: null, model: null, permissions: "edits", env: [], credential: null, ...more });

it("names the source of a number that is not the account's own", () => {
  expect(reading(w())).toBe("20% used");
  const amount = { used: 1_250_000, limit: null, unit: "tokens" };
  expect(reading(w({ usedFraction: null, amount, source: "observed", state: "unknown" }))).toBe("1.3M tokens used by this app only");
  expect(reading(w({ source: "estimated" }))).toBe("20% used, an estimate");
  expect(reading(w({ state: "exhausted", usedFraction: null }))).toBe("spent");
});

it("never makes a zero of what is not known", () => {
  const unknown = w({ usedFraction: null, state: "unknown", source: "unknown" });
  expect(reading(unknown)).toBeNull();
  expect(profileUsage(null, codex, all({ windows: [unknown] }))).toBe("Codex reports no limits");
  expect(profileUsage(null, codex, all({ windows: [unknown], error: "not signed in — run `codex login`" }))).toBe("Codex: not signed in — run `codex login`");
  expect(profileUsage(null, codex, null)).toBe("Reading its limits…");
  expect(profileUsage(null, codex, "failed")).toBe("Its limits could not be read");
  expect(profileUsage(null, codex, [{ runtime: codex, usage: null }])).toBe("Codex is not on this machine");
});

it("keeps paid credit apart from the limits", () => {
  expect(profileUsage(p(), codex, all({ credit: "12.5 credits left" }))).toBe("5-hour limit 20% used · Paid: 12.5 credits left");
});

it("does not show one account's limits for a profile that uses another", () => {
  const lines = [
    p({ credential: { variable: "OPENAI_API_KEY", from: { kind: "variable", name: "WORK_KEY" } } }),
    p({ endpoint: "https://llm.example.com" }),
    p({ env: [{ name: "CODEX_HOME", value: "/home/dev/.codex-work" }] }),
  ].map((x) => profileUsage(x, codex, all()));
  expect(lines).toEqual([
    "Paid by its key, for which Codex reports no limits",
    "Codex reports no limits for another endpoint",
    "CODEX_HOME takes it to another account, whose limits are not read here",
  ]);
});

it("says the day of a reset only when it is not today", () => {
  const now = new Date(2026, 5, 10, 9, 0).getTime();
  const day = (d: number) => resets(new Date(2026, 5, d, 16, 30).getTime(), now);
  expect(day(10)).toMatch(/30/);
  expect(day(12)).toContain(new Date(2026, 5, 12).toLocaleDateString(undefined, { weekday: "short" }));
  expect(day(28)).toBe(new Date(2026, 5, 28).toLocaleDateString(undefined, { day: "numeric", month: "short" }));
});
