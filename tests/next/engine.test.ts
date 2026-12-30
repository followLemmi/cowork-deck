// @vitest-environment jsdom
import { afterEach, expect, it } from "vitest";
import { apply } from "../../src/next/appearance";

const root = document.documentElement;
afterEach(() => { delete (window as { OLD_ENGINE?: true }).OLD_ENGINE; delete root.dataset.engine; });

it("leaves out what an old engine is too slow for only where the window says it is one", () => {
  apply({ theme: "dark", glass: true, size: 1 });
  expect(root.dataset.engine).toBeUndefined();
  (window as { OLD_ENGINE?: true }).OLD_ENGINE = true;
  apply({ theme: "dark", glass: true, size: 1 });
  expect(root.dataset.engine).toBe("old");
});
