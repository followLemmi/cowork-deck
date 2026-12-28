import { fileURLToPath } from "node:url";
import fs from "node:fs";
import { defineConfig } from "vite";
export default defineConfig({
  root: fileURLToPath(new URL(".", import.meta.url)),
  base: "./",
  define: { VAPID: JSON.stringify(JSON.parse(fs.readFileSync(fileURLToPath(new URL(".vapid.json", import.meta.url)), "utf8")).public) },
  build: { target: "safari17", outDir: "dist", emptyOutDir: true, rollupOptions: { input: ["index.html", "design.html"].map((f) => fileURLToPath(new URL(f, import.meta.url))) } },
});
