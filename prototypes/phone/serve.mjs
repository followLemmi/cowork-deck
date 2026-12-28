// PROTOTYPE (#717). Serves dist with the headers it is deployed with.
import http from "node:http"; import fs from "node:fs"; import path from "node:path"; import { fileURLToPath } from "node:url";
const here = path.dirname(fileURLToPath(import.meta.url)), dist = path.join(here, "dist");
const headers = Object.fromEntries(fs.readFileSync(path.join(dist, "_headers"), "utf8").split("\n").filter((l) => l.startsWith("  ")).map((l) => l.trim().split(/: (.*)/s).slice(0, 2)));
const kinds = { ".html": "text/html", ".js": "text/javascript", ".css": "text/css", ".webmanifest": "application/manifest+json", ".png": "image/png", ".wasm": "application/wasm", ".woff2": "font/woff2" };
http.createServer(async (q, r) => {
  const { pathname } = new URL(q.url, "http://x");
  const file = path.join(dist, pathname === "/" ? "index.html" : path.normalize(decodeURIComponent(pathname)));
  if (!file.startsWith(dist + path.sep) || !fs.existsSync(file) || !fs.statSync(file).isFile()) return r.writeHead(404).end();
  r.writeHead(200, { ...headers, "content-type": kinds[path.extname(file)] ?? "application/octet-stream", "cache-control": "no-cache" });
  fs.createReadStream(file).pipe(r);
}).listen(+(process.argv[2] ?? 4680), process.argv[3] ?? "127.0.0.1");
