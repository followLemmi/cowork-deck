import { expect, it } from "vitest";

const sources = import.meta.glob<string>("../../src/next/*.{ts,tsx}", { query: "?raw", import: "default", eager: true });

// ADR-0021. One import elsewhere, and the interface no longer runs in a browser.
it("leaves Tauri to one module", () => {
  const importing = Object.keys(sources).filter((file) => sources[file].includes("@tauri-apps/"));
  expect(importing).toEqual(["../../src/next/tauri-host.ts"]);
});
