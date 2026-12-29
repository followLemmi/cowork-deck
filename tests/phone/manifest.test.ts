import { expect, it } from "vitest";
import manifest from "../../phone/public/manifest.webmanifest?raw";

/** With one, an iPhone opens it from the home screen in place of the address the page was
 *  added at, and the code for pairing that is in it is lost. */
it("has no address of its own to start at", () => {
  expect(JSON.parse(manifest)).not.toHaveProperty("start_url");
});
