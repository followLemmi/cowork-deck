/** PROTOTYPE (#717). `Host` over iroh in the browser, through the relay. */
import init, { Phone, type Line } from "./pkg/phone_link.js";
import type { Heard, Host } from "../../src/next/host";
import type { Kept } from "./kept";
import { log, sendTo } from "./log";

const within = <T,>(ms: number, p: Promise<T>): Promise<T> =>
  Promise.race([p, new Promise<T>((_, no) => setTimeout(() => no(new Error(`no answer in ${ms} ms`)), ms))]);
const pause = (ms: number) => new Promise((ok) => setTimeout(ok, ms));

let ready: Promise<unknown> | undefined;
export const load = () => (ready ??= (async () => {
  const t = performance.now();
  await init();
  log("the module is loaded", performance.now() - t);
})());

export async function pair(key: Uint8Array, ticket: string, name: string): Promise<NonNullable<Kept["host"]>> {
  await load();
  const [id, code, ...rest] = ticket.trim().split(":");
  const [token, relay] = rest.join(":").split(/@(.*)/s);
  if (!code || !relay) throw new Error("This code has no relay in it, and a phone has no other way.");
  const phone = await Phone.open(key, relay, token);
  try {
    const t = performance.now();
    const called = await within(20_000, phone.pair(id, code, name));
    log("paired", performance.now() - t);
    return { id, name: called, relay, token };
  } finally { void phone.close(); }
}

export function phoneHost({ key, host }: { key: Uint8Array; host: NonNullable<Kept["host"]> }): Host {
  let phone: Phone | undefined;
  let line: Line | undefined;
  let lost: (() => void) | undefined;
  let hidden = 0;

  /** The network under it may be gone without a word, so it is asked. */
  const probe = async (why: string) => {
    if (!line) return;
    const t = performance.now();
    const mine = line;
    try {
      const said = JSON.parse(await within(1000, mine.call("this_device", "{}")));
      if (said.error) throw new Error(said.error.message);
      log(`${why}: the line is alive`, performance.now() - t);
    } catch (e) {
      log(`${why}: the line is dead (${e instanceof Error ? e.message : e})`, performance.now() - t);
      if (mine !== line) return;
      // Its endpoint may wait long before it tries the relay again; a new one does not.
      const old = phone;
      phone = undefined;
      lost?.();
      void old?.close();
    }
  };
  document.addEventListener("visibilitychange", () => {
    if (document.visibilityState === "hidden") { hidden = Date.now(); log("hidden"); return; }
    const gone = hidden ? Math.round((Date.now() - hidden) / 1000) : 0;
    log(`shown again after ${gone} s`);
    void probe("shown");
  });
  addEventListener("online", () => { log("online"); void probe("online"); });
  addEventListener("offline", () => log("offline"));

  const host_: Host = {
    pause: 0,
    async attach(heard) {
      await load();
      const t = performance.now();
      for (let turn = 1; ; turn++) {
        try {
          if (!phone) {
            phone = await Phone.open(key, host.relay, host.token);
            log("an endpoint is bound", performance.now() - t);
          }
          const now = performance.now();
          let over = false;
          const end = () => {
            if (over) return;
            over = true;
            line?.close();
            line = undefined;
            log("the line is closed");
            heard({ kind: "closed" });
          };
          const got = await within(6000, phone.attach(host.id, (said: string) => {
            const h = JSON.parse(said) as Heard;
            if (h.kind === "closed") end(); else if (!over) heard(h);
          }));
          line = got;
          lost = end;
          log(`connected, try ${turn}`, performance.now() - now);
          heard({ kind: "route", way: "relayed" });
          const core = JSON.parse(got.core()) as { version: string };
          return { version: core.version, outdated: false };
        } catch (e) {
          log(`not connected, try ${turn}: ${e instanceof Error ? e.message : e}`, performance.now() - t);
          // One that slept may hold a dead socket to the relay for long.
          const old = phone;
          phone = undefined;
          void old?.close();
          await pause(Math.min(500 * turn, 5000));
        }
      }
    },
    async call<T>(method: string, params: Record<string, unknown> = {}): Promise<T> {
      if (!line) throw { code: "closed", message: "Not connected." };
      const t = performance.now();
      const said = await line.call(method, JSON.stringify(params));
      const ms = performance.now() - t;
      if (ms > 1500) log(`${method} was slow`, ms);
      const { ok, error } = JSON.parse(said);
      if (error) throw error;
      return ok as T;
    },
    open: (url) => void window.open(url, "_blank", "noopener"),
    zoom: () => {},
    badge: (n) => { void (navigator as { setAppBadge?: (n: number) => Promise<void> }).setAppBadge?.(n).catch(() => {}); },
    notify: async () => false,
    forward: async () => { throw { code: "refused", message: "A phone cannot open ports." }; },
    unforward: async () => {},
    editors: async () => [],
    edit: async () => {},
  };
  sendTo((name, text) => give(host_, name, text));
  return host_;
}

/** Leave a file with the machine. */
export const give = (host: Host, name: string, text: string) =>
  host.call("attach_file", { id: null, name, at: 0, data: btoa(String.fromCharCode(...new TextEncoder().encode(text))) });
