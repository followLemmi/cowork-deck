import { expect, it } from "vitest";
import { messageOf } from "../../src/next/host";

const sources = import.meta.glob<string>("../../src/next/*.{ts,tsx}", { query: "?raw", import: "default", eager: true });

// ADR-0021. One import elsewhere, and the interface no longer runs in a browser.
it("leaves Tauri to one module", () => {
  const importing = Object.keys(sources).filter((file) => sources[file].includes("@tauri-apps/"));
  expect(importing).toEqual(["../../src/next/tauri-host.ts"]);
});

// #150: an account that stopped working is not a missing one.
it("says what GitHub's tool could not do in words", () => {
  const said = (message: string) => messageOf({ code: "failed", message });
  expect(said("could not list issues: no-account")).toMatch(/^gh is not signed in/);
  expect(said("gh: run gh auth login (no-auth)")).toMatch(/^GitHub no longer accepts/);
  expect(said("gh-not-found")).toMatch(/not on this machine/);
  expect(said("API rate limit exceeded")).toBe("API rate limit exceeded");
});
