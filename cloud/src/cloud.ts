// The sync server (ADR-0032): vaults of sealed records, each one Durable Object with a
// database of its own. It cannot read what it keeps, and what it is asked is written
// down in crates/cowork-core/src/sync/cloud/wire.rs, whose tests run against it.
//
// Nothing is logged. It stores the records, which machines are in a vault as random ids
// with a hash of each one's token, and how many requests a vault made today.

import { DurableObject } from "cloudflare:workers";

interface Env {
  CLOUD_TOKEN?: string;
  VAULTS: DurableObjectNamespace<Vault>;
  DOORS: DurableObjectNamespace<Door>;
}

/** As many records as one answer holds, or as one request writes. */
const AT_ONCE = 100;
/** As much text as one answer holds, unless a single record is larger. */
const LOAD = 4_000_000;
/** A body: `wire::LOAD`, or one record of the largest file, and what is around it. */
const BODY = 3_500_000;
/** One sealed record, in base64. SQLite rows end at 2 MB here. */
const RECORD = 1_400_000;
const VAULT_BYTES = 200_000_000;
const MACHINES = 32;
/** A machine that asks once a minute makes 1,440. The plan has 100,000 for everything. */
const REQUESTS_A_DAY = 20_000;
const DAY = 86_400_000;

type Json = Record<string, unknown>;
/** An answer, or why there is none. `why` is for a person. */
type Answer = { ok: Json } | { status: number; error: "out" | "epoch" | "door" | "said"; why?: string };

const OUT: Answer = { status: 403, error: "out" };
const EPOCH: Answer = { status: 409, error: "epoch" };
const NO_DOOR: Answer = { status: 404, error: "door" };
const said = (why: string, status = 400): Answer => ({ status, error: "said", why });
const BAD = said("The sync server did not understand this. Update cowork-deck.");

const reply = (answer: Answer): Response =>
  "ok" in answer ? Response.json(answer.ok) : Response.json({ error: answer.error, why: answer.why ?? "" }, { status: answer.status });

const HEX32 = /^[0-9a-f]{32}$/;
const isId = (v: unknown): v is string => typeof v === "string" && HEX32.test(v);
const isKey = (v: unknown): v is string => typeof v === "string" && /^[0-9a-f]{64}$/.test(v);
const isSealed = (v: unknown, most = RECORD): v is string => typeof v === "string" && v.length > 0 && v.length <= most;
const isCount = (v: unknown): v is number => Number.isSafeInteger(v) && (v as number) >= 0;
const isMap = (v: unknown): v is Json => typeof v === "object" && v !== null && !Array.isArray(v);

async function hash(text: string): Promise<string> {
  const bytes = new Uint8Array(await crypto.subtle.digest("SHA-256", new TextEncoder().encode(text)));
  return Array.from(bytes, (b) => b.toString(16).padStart(2, "0")).join("");
}

/** The body as JSON, or nothing if it is too long or something else. */
async function read(request: Request): Promise<Json | undefined> {
  if (Number(request.headers.get("content-length") ?? 0) > BODY) return undefined;
  const text = await request.text();
  if (text.length > BODY) return undefined;
  try {
    const value: unknown = JSON.parse(text);
    return isMap(value) ? value : undefined;
  } catch {
    return undefined;
  }
}

export default {
  async fetch(request: Request, env: Env): Promise<Response> {
    const [, version, kind, id, op, more] = new URL(request.url).pathname.split("/");
    if (request.method !== "POST" || version !== "v1" || more !== undefined || !isId(id) || !op) return new Response("not found\n", { status: 404 });
    // Compared as hashes, so how long it takes says nothing of the token.
    const given = request.headers.get("x-cowork-token") ?? "";
    if (!env.CLOUD_TOKEN || (await hash(given)) !== (await hash(env.CLOUD_TOKEN))) return new Response("no\n", { status: 401 });
    if (kind === "door" && op === "knock") return reply(await env.DOORS.getByName(id).knock());
    if (kind !== "vault") return new Response("not found\n", { status: 404 });
    const token = request.headers.get("authorization")?.replace(/^Bearer /, "");
    const body = await read(request);
    if (!isKey(token) || !body) return reply(BAD);
    return reply(await env.VAULTS.getByName(id).ask(id, op, await hash(token), body));
  },
} satisfies ExportedHandler<Env>;

/** Where the keys of a vault wait, sealed for whoever has the secret this is named after. */
export class Door extends DurableObject<Env> {
  async knock(): Promise<Answer> {
    const left = await this.ctx.storage.get<{ sealed: string; until: number | null }>("left");
    return left && (left.until === null || left.until > Date.now()) ? { ok: { sealed: left.sealed } } : NO_DOOR;
  }

  /** One that another vault has stays that one's. Chance does not bring this about. */
  async leave(vault: string, sealed: string, until: number | null): Promise<void> {
    const there = await this.ctx.storage.get<{ vault: string }>("left");
    if (there && there.vault !== vault) return;
    await this.ctx.storage.put("left", { vault, sealed, until });
    if (until !== null) await this.ctx.storage.setAlarm(until);
  }

  async close(vault: string): Promise<void> {
    const there = await this.ctx.storage.get<{ vault: string }>("left");
    if (there?.vault === vault) await this.ctx.storage.deleteAll();
  }

  async alarm(): Promise<void> {
    await this.ctx.storage.deleteAll();
  }
}

interface DoorLeft {
  name: string;
  sealed: string;
  admission: string;
  /** When it closes, or never. */
  until: number | null;
}

type Row = { id: string; version: number; epoch: number; sealed: string; at: number };

export class Vault extends DurableObject<Env> {
  private readonly sql: SqlStorage;

  constructor(ctx: DurableObjectState, env: Env) {
    super(ctx, env);
    this.sql = ctx.storage.sql;
  }

  private tables(): void {
    this.sql.exec(`
      CREATE TABLE IF NOT EXISTS vault (one INTEGER PRIMARY KEY CHECK (one = 1), epoch INTEGER NOT NULL, writes INTEGER NOT NULL, bytes INTEGER NOT NULL, day INTEGER NOT NULL, asked INTEGER NOT NULL);
      CREATE TABLE IF NOT EXISTS machines (id TEXT PRIMARY KEY, token TEXT NOT NULL UNIQUE, keys TEXT);
      CREATE TABLE IF NOT EXISTS doors (name TEXT PRIMARY KEY, admission TEXT NOT NULL UNIQUE, until INTEGER, sealed TEXT);
      CREATE TABLE IF NOT EXISTS records (id TEXT PRIMARY KEY, version INTEGER NOT NULL, epoch INTEGER NOT NULL, sealed TEXT NOT NULL, at INTEGER NOT NULL UNIQUE);
    `);
  }

  private get exists(): boolean {
    return this.sql.exec("SELECT 1 FROM sqlite_master WHERE name = 'vault'").toArray().length > 0;
  }

  /** `token` is the hash of the machine's own. */
  async ask(vault: string, op: string, token: string, body: Json): Promise<Answer> {
    if (op === "create") return this.create(vault, token, body);
    if (!this.exists) return OUT;
    if (op === "join") return this.join(token, body);
    const me = this.sql.exec<{ id: string; keys: string | null }>("SELECT id, keys FROM machines WHERE token = ?", token).toArray()[0];
    if (!me) return OUT;
    await this.settle(vault);
    const { asked, epoch } = this.count();
    if (asked > REQUESTS_A_DAY) return said("This vault has asked the sync server too often today. It goes on tomorrow.", 429);
    switch (op) {
      case "changes":
        return this.changes(body, epoch);
      case "write":
        return this.write(body, epoch);
      case "door": {
        const door = await this.readDoor(body.door);
        if (!door) return BAD;
        await this.leaveDoor(vault, door);
        return { ok: {} };
      }
      case "rotate":
        return this.rotate(vault, body);
      case "keys":
        return me.keys === null ? OUT : { ok: { sealed: me.keys } };
      case "leave":
        this.sql.exec("DELETE FROM machines WHERE id = ?", me.id);
        return { ok: {} };
      case "erase": {
        const doors = this.sql.exec<{ name: string }>("SELECT name FROM doors").toArray();
        for (const { name } of doors) await this.env.DOORS.getByName(name).close(vault);
        await this.ctx.storage.deleteAll();
        return { ok: {} };
      }
      default:
        return BAD;
    }
  }

  private count(): { asked: number; epoch: number } {
    const day = Math.floor(Date.now() / DAY);
    return this.sql.exec<{ asked: number; epoch: number }>("UPDATE vault SET asked = CASE WHEN day = ? THEN asked + 1 ELSE 1 END, day = ? RETURNING asked, epoch", day, day).one();
  }

  private async readDoor(v: unknown): Promise<DoorLeft | undefined> {
    if (!isMap(v) || !isId(v.name) || !isSealed(v.sealed, 20_000) || !isKey(v.admission)) return undefined;
    const seconds = v.seconds ?? null;
    if (seconds !== null && (!isCount(seconds) || seconds > 86_400)) return undefined;
    return { name: v.name, sealed: v.sealed, admission: await hash(v.admission), until: seconds === null ? null : Date.now() + seconds * 1000 };
  }

  /** Open a door. One that stays takes the place of the one that did. */
  private async leaveDoor(vault: string, door: DoorLeft): Promise<void> {
    const closed = this.ctx.storage.transactionSync(() => {
      this.sql.exec("DELETE FROM doors WHERE until <= ?", Date.now());
      const before = door.until === null ? this.sql.exec<{ name: string }>("DELETE FROM doors WHERE until IS NULL RETURNING name").toArray() : [];
      this.putDoor(door);
      return before;
    });
    await this.settle(vault, closed.filter((d) => d.name !== door.name));
  }

  private putDoor(door: DoorLeft): void {
    this.sql.exec("INSERT OR REPLACE INTO doors VALUES (?, ?, ?, ?)", door.name, door.admission, door.until, door.sealed);
  }

  /** Bring what this vault says of its doors to the doors. What an error kept from them
   *  is brought with the next request, or the recovery key would open an old one. */
  private async settle(vault: string, closed: { name: string }[] = []): Promise<void> {
    for (const { name, sealed, until } of this.sql.exec<{ name: string; sealed: string; until: number | null }>("SELECT name, sealed, until FROM doors WHERE sealed IS NOT NULL").toArray()) {
      await this.env.DOORS.getByName(name).leave(vault, sealed, until);
      this.sql.exec("UPDATE doors SET sealed = NULL WHERE name = ? AND sealed = ?", name, sealed);
    }
    for (const { name } of closed) await this.env.DOORS.getByName(name).close(vault);
  }

  private async create(vault: string, token: string, body: Json): Promise<Answer> {
    const door = await this.readDoor(body.door);
    if (!isId(body.device) || !door || door.until !== null) return BAD;
    if (this.exists) return said("There is such a vault already.", 409);
    this.tables();
    this.sql.exec("INSERT INTO vault VALUES (1, 1, 0, 0, 0, 0)");
    this.sql.exec("INSERT INTO machines VALUES (?, ?, NULL)", body.device, token);
    await this.leaveDoor(vault, door);
    return { ok: {} };
  }

  private async join(token: string, body: Json): Promise<Answer> {
    if (!isId(body.device) || !isKey(body.admission)) return BAD;
    const admission = await hash(body.admission);
    const device = body.device;
    return this.ctx.storage.transactionSync((): Answer => {
      const door = this.sql.exec<{ until: number | null }>("SELECT until FROM doors WHERE admission = ?", admission).toArray()[0];
      if (!door || (door.until !== null && door.until <= Date.now())) return NO_DOOR;
      if (this.sql.exec<{ n: number }>("SELECT count(*) AS n FROM machines").one().n >= MACHINES) return said(`A vault is for ${MACHINES} machines at most. Remove one first.`);
      if (this.sql.exec("SELECT 1 FROM machines WHERE id = ? OR token = ?", device, token).toArray().length) return BAD;
      this.sql.exec("INSERT INTO machines VALUES (?, ?, NULL)", device, token);
      if (door.until !== null) this.sql.exec("DELETE FROM doors WHERE admission = ?", admission);
      return { ok: {} };
    });
  }

  private changes(body: Json, epoch: number): Answer {
    if (!isCount(body.since)) return BAD;
    const records: Omit<Row, "at">[] = [];
    let [cursor, load, more] = [body.since, 0, false];
    for (const { at, ...record } of this.sql.exec<Row>("SELECT * FROM records WHERE at > ? ORDER BY at LIMIT ?", body.since, AT_ONCE + 1)) {
      load += record.sealed.length;
      if (records.length === AT_ONCE || (records.length && load > LOAD)) {
        more = true;
        break;
      }
      records.push(record);
      cursor = at;
    }
    return { ok: { records, cursor, more, epoch } };
  }

  private write(body: Json, epoch: number): Answer {
    const records = body.records;
    if (!Array.isArray(records) || records.length > AT_ONCE) return BAD;
    for (const r of records) if (!isMap(r) || !isId(r.id) || !isCount(r.expected) || !isCount(r.epoch) || !isSealed(r.sealed)) return BAD;
    const writes = records as { id: string; expected: number; epoch: number; sealed: string }[];
    if (writes.some((w) => w.epoch !== epoch)) return EPOCH;
    return this.ctx.storage.transactionSync((): Answer => {
      let { writes: at, bytes } = this.sql.exec<{ writes: number; bytes: number }>("SELECT writes, bytes FROM vault").one();
      const grows = writes.reduce((n, w) => n + w.sealed.length, 0);
      if (bytes + grows > VAULT_BYTES) return said("The vault is full. Turn the sync off for a project that is large.", 413);
      const written = writes.map((w) => {
        const there = this.sql.exec<{ version: number; size: number }>("SELECT version, length(sealed) AS size FROM records WHERE id = ?", w.id).toArray()[0];
        if ((there?.version ?? 0) !== w.expected) return false;
        this.sql.exec("INSERT OR REPLACE INTO records VALUES (?, ?, ?, ?, ?)", w.id, w.expected + 1, w.epoch, w.sealed, ++at);
        bytes += w.sealed.length - (there?.size ?? 0);
        return true;
      });
      this.sql.exec("UPDATE vault SET writes = ?, bytes = ?", at, bytes);
      return { ok: { written } };
    });
  }

  /** The next key, for the machines that stay. Every other one is out, with every code. */
  private async rotate(vault: string, body: Json): Promise<Answer> {
    const door = await this.readDoor(body.door);
    if (!isMap(body.boxes) || !door || door.until !== null || !isCount(body.epoch)) return BAD;
    const boxes = Object.entries(body.boxes);
    if (!boxes.every(([id, sealed]) => isId(id) && isSealed(sealed, 20_000))) return BAD;
    const next = body.epoch;
    // Beside each other two of these could both find that they are next.
    const done = this.ctx.storage.transactionSync((): Answer | { doors: { name: string }[] } => {
      if (this.sql.exec<{ epoch: number }>("SELECT epoch FROM vault").one().epoch + 1 !== next) return EPOCH;
      this.sql.exec("UPDATE vault SET epoch = ?", next);
      this.sql.exec("UPDATE machines SET keys = NULL");
      for (const [id, sealed] of boxes) this.sql.exec("UPDATE machines SET keys = ? WHERE id = ?", sealed, id);
      this.sql.exec("DELETE FROM machines WHERE keys IS NULL");
      const doors = this.sql.exec<{ name: string }>("DELETE FROM doors RETURNING name").toArray();
      this.putDoor(door);
      return { doors };
    });
    if (!("doors" in done)) return done;
    await this.settle(vault, done.doors.filter((d) => d.name !== door.name));
    return { ok: {} };
  }
}
