// `npm run servers`: a relay and a sync server of one's own, on one's own Cloudflare
// account, and the line that Settings takes. Run again it brings both up to date and
// prints the same line: the tokens are kept in `.token` beside each of them.
import { spawnSync } from "node:child_process";
import { randomBytes } from "node:crypto";
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const PARTS = [
  { key: "relay", dir: "relay", secret: "RELAY_TOKEN", what: "the relay" },
  { key: "sync", dir: "cloud", secret: "CLOUD_TOKEN", what: "the sync server" },
];

function run(cwd, command, args, { input, env } = {}) {
  const done = spawnSync(command, args, { cwd, env: { ...process.env, ...env }, input, stdio: [input === undefined ? "inherit" : "pipe", "inherit", "inherit"] });
  if (done.status !== 0) {
    console.error(`\n\`${command} ${args.join(" ")}\` in ${cwd} did not succeed. Nothing was printed for Settings; run this again once it is put right.`);
    process.exit(1);
  }
}

const said = {};
for (const { key, dir, secret, what } of PARTS) {
  const at = join(root, dir);
  console.log(`\n--- ${what} ---`);
  if (!existsSync(join(at, "node_modules"))) run(at, "npm", ["ci"]);
  const file = join(at, ".token");
  if (!existsSync(file)) writeFileSync(file, randomBytes(32).toString("hex"), { mode: 0o600 });
  const token = readFileSync(file, "utf8").trim();
  const tmp = mkdtempSync(join(tmpdir(), "cowork-servers-"));
  const told = join(tmp, "told");
  run(at, "npx", ["wrangler", "deploy"], { env: { WRANGLER_OUTPUT_FILE_PATH: told } });
  const deployed = readFileSync(told, "utf8").split("\n").filter(Boolean).map((l) => JSON.parse(l)).find((l) => l.type === "deploy");
  rmSync(tmp, { recursive: true });
  const url = deployed?.targets?.map(String).find((t) => t.startsWith("https://"));
  if (!url) {
    console.error(`Cloudflare gave ${what} no address. Give your account a workers.dev name in its dashboard, and run this again.`);
    process.exit(1);
  }
  run(at, "npx", ["wrangler", "secret", "put", secret], { input: token });
  writeFileSync(join(at, ".url"), url, { mode: 0o600 });
  said[key] = { url, token };
}

console.log(`
Done. In the app, open Settings, "Your own servers", and paste this line. Do so on each
of your computers, and pair your phone again. It opens the servers, though nothing that
is on them: pass it on as you would a password.

cowork-servers:${Buffer.from(JSON.stringify(said)).toString("base64url")}
`);
