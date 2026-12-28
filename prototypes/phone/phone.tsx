/** PROTOTYPE (#717), wipe me. The same interface over another `Host`: is a phone's
 *  browser a client of the daemon, and what does it take to be a good one? */
import { useState, useSyncExternalStore } from "react";
import { createRoot } from "react-dom/client";
import { apply, saved } from "../../src/next/appearance";
import { Root } from "../../src/next/Root";
import type { Host } from "../../src/next/host";
import { new_key } from "./pkg/phone_link.js";
import * as kept from "./kept";
import * as logged from "./log";
import { give, load, pair, phoneHost } from "./phone-host";
import "../../src/next/tokens.css";
import "../../src/next/next.css";
import "./phone.css";

declare const VAPID: string;
const standalone = matchMedia("(display-mode: standalone)").matches || (navigator as { standalone?: boolean }).standalone === true;

const other: Host = {
  attach: () => Promise.reject({ kind: "notPaired", message: "This phone is not paired with it." }),
  call: () => Promise.reject({ code: "closed", message: "This phone is not paired with it." }),
} as unknown as Host;

async function push(host: Host): Promise<void> {
  try {
    const t = performance.now();
    const asked = await Notification.requestPermission();
    if (asked !== "granted") throw new Error(asked);
    const worker = await navigator.serviceWorker.ready;
    const sub = await worker.pushManager.subscribe({ userVisibleOnly: true, applicationServerKey: VAPID });
    await give(host, "phone-push.json", JSON.stringify(sub));
    logged.log(`push is on, by ${new URL(sub.endpoint).host}`, performance.now() - t);
  } catch (e) { logged.log(`no push: ${e}`); }
}

function Log({ host }: { host?: Host }) {
  useSyncExternalStore(logged.watch, logged.read);
  const [open, setOpen] = useState(false);
  return (
    <div className="phone-log">
      <button onClick={() => setOpen(!open)}>log</button>
      {open && <button onClick={() => void navigator.clipboard.writeText(logged.all().map((l) => JSON.stringify(l)).join("\n"))}>copy</button>}
      {host && open && "PushManager" in window && <button onClick={() => void push(host)}>notify me</button>}
      {open && <ol>{logged.all().slice(-60).reverse().map((l, n) => <li key={n}>{new Date(l.at).toLocaleTimeString()} {l.what}{l.ms !== undefined && ` · ${l.ms} ms`}</li>)}</ol>}
    </div>
  );
}

function Pairing({ me, done }: { me: kept.Kept; done: (k: kept.Kept) => void }) {
  const [ticket, setTicket] = useState(decodeURIComponent(location.hash.slice(1)));
  const [why, setWhy] = useState("");
  const [busy, setBusy] = useState(false);
  const go = async () => {
    setBusy(true); setWhy("");
    try {
      const now = { ...me, host: await pair(me.key, ticket, "Phone") };
      await kept.save(now);
      done(now);
    } catch (e) { setWhy(e instanceof Error ? e.message : String(e)); logged.log(`not paired: ${e}`); }
    setBusy(false);
  };
  return (
    <main className="phone-pair">
      <h1>Pair this phone</h1>
      {standalone
        ? <p>On the computer: a code for another machine. It is good for ten minutes.</p>
        : <p><b>First put it on the home screen:</b> Share, then “Add to Home Screen”, and open it from there. What Safari keeps, the app there does not see, so pair in it and not here.</p>}
      <textarea aria-label="Code" rows={5} value={ticket} autoCapitalize="off" autoCorrect="off" spellCheck={false} onChange={(e) => setTicket(e.target.value)} />
      <button className="button" disabled={busy || !ticket.trim()} onClick={() => void go()}>{busy ? "Pairing…" : "Pair"}</button>
      {why && <p role="alert">{why}</p>}
    </main>
  );
}

function Phone({ first }: { first: kept.Kept }) {
  const [me, setMe] = useState(first);
  const [host] = useState(() => new Map<string, Host>());
  const [list, setList] = useState(false);
  if (!me.host) return <><Pairing me={me} done={setMe} /><Log /></>;
  const { key, host: machine } = me;
  const hostFor = (id: string | null) => {
    if (id) return other;
    if (!host.has(machine.id)) host.set(machine.id, phoneHost({ key, host: machine }));
    return host.get(machine.id)!;
  };
  return (
    <div className={list ? "phone listing" : "phone"} onClick={(e) => { if (list && (e.target as Element).closest(".sidebar button:not(.fold), .sidebar a")) setList(false); }}>
      <Root hostFor={hostFor} />
      <button className="phone-list" aria-label="Sessions" onClick={() => setList(!list)}>☰</button>
      <Log host={hostFor(null)} />
    </div>
  );
}

async function start(): Promise<void> {
  void navigator.serviceWorker?.register("./sw.js").catch((e) => logged.log(`no service worker: ${e}`));
  await load();
  let me = await kept.read();
  if (!me) {
    me = { key: new_key(), since: Date.now() };
    await kept.save(me);
    logged.log("a new key was made");
  } else logged.log(`the key is ${Math.round((Date.now() - me.since) / 60000)} min old`);
  const lasting = await navigator.storage?.persist?.().catch(() => false);
  logged.log(`secure: ${isSecureContext}, home screen: ${standalone}, storage kept: ${lasting}, push: ${"PushManager" in window}, ${navigator.userAgent}`);
  createRoot(document.getElementById("root")!).render(<Phone first={me} />);
}

apply(saved());
void start().catch((e) => { logged.log(`did not start: ${e}`); document.body.append(String(e)); });
