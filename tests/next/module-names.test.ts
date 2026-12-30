import { expect, it } from "vitest";

/** macOS does not tell `Agents.tsx` from `agents.ts` when either is imported without its
 *  ending, and only the release is built there: 0.7.0 failed on three such pairs. */
it("gives no two modules names that differ only in capitals or the ending", () => {
  const names = Object.keys(import.meta.glob("../../{src,phone}/**/*.{ts,tsx,js,mjs}")).filter((f) => !/\/(node_modules|dist|pkg)\/|\.d\.ts$/.test(f));
  expect(names.length).toBeGreaterThan(50);
  const seen = new Map<string, string>();
  const alike = names.flatMap((file) => {
    const name = file.replace(/\.\w+$/, "").toLowerCase();
    const other = seen.get(name);
    seen.set(name, file);
    return other ? [[other, file]] : [];
  });
  expect(alike).toEqual([]);
});
