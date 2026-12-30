import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { defineConfig } from "vite";

const { version } = JSON.parse(readFileSync(new URL("../src-tauri/tauri.conf.json", import.meta.url), "utf8")) as { version: string };
export default defineConfig({
  root: fileURLToPath(new URL(".", import.meta.url)),
  base: "./",
  define: { VERSION: JSON.stringify(version), BUILD: JSON.stringify(new Date().toISOString().slice(0, 16).replace("T", " ")) },
  build: { target: "safari17", outDir: "dist", emptyOutDir: true },
});
