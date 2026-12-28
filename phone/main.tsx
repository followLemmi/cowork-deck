/** The page a phone opens (ADR-0034): the same interface over another `Host`. */
import { useState, useSyncExternalStore } from "react";
import { createRoot } from "react-dom/client";
import { apply, saved } from "../src/next/appearance";
import { Button } from "../src/next/parts";
import { PhoneMachines } from "../src/next/PhoneMachines";
import { Root } from "../src/next/Root";
import "../src/next/tokens.css";
import "../src/next/next.css";
import "../src/next/phone.css";
import init, { new_key, Phone as Link } from "./pkg/cowork_phone.js";
import * as kept from "./kept";
import { PhoneHosts } from "./phone-host";
import "./page.css";

declare const VERSION: string;
const { standalone } = navigator as { standalone?: boolean };
const iphone = standalone !== undefined;

/** The page as the picture on a machine opens it. Safari and a page on the home screen of
 *  an iPhone keep what they have apart, so it is paired where it will be used. */
function First({ hosts, ticket, done }: { hosts: PhoneHosts; ticket: string; done: () => void }) {
  const [here, stay] = useState(!iphone || standalone);
  const [copied, copy] = useState(false);
  return (
    <main className="first">
      <h1>Cowork</h1>
      {here ? <PhoneMachines phone={hosts} ticket={ticket} paired={done} /> : <>
        <h2>Put it on the home screen</h2>
        <ol>
          <li>Press Share, then “Add to Home Screen”.</li>
          <li>Open Cowork from there. The code comes along.</li>
        </ol>
        <p className="dim">Notifications work only from there, and Safari forgets a page that is not opened for a week.</p>
        {ticket && <>
          <h2>It is there already</h2>
          <p>Copy the code, and paste it in Cowork: More, then Machines.</p>
          <Button look="filled" onClick={() => void navigator.clipboard.writeText(ticket).then(() => copy(true))}>{copied ? "Copied" : "Copy the code"}</Button>
        </>}
        <button type="button" className="later" onClick={() => stay(true)}>Pair in Safari all the same</button>
      </>}
    </main>
  );
}

function Page({ hosts, ticket }: { hosts: PhoneHosts; ticket: string }) {
  const machines = useSyncExternalStore(hosts.watch, hosts.machines);
  // The home screen opens the page with the code it was put there with, each time.
  const [asked, ask] = useState(!!ticket && !standalone && !machines.some((m) => ticket.startsWith(m.id)));
  const done = () => { history.replaceState(null, "", "./"); ask(false); };
  return machines.length && !asked ? <Root hostFor={hosts.hostFor} /> : <First hosts={hosts} ticket={ticket} done={done} />;
}

/** `#see/<machine>/<session>`, from a notification that opened the page. */
function seen(hosts: PhoneHosts, hash: string): boolean {
  const [, machine, session] = /^#see\/([^/]+)\/(.+)$/.exec(hash) ?? [];
  if (session) hosts.seek(machine, decodeURIComponent(session));
  return !!session;
}

async function start(): Promise<void> {
  const worker = navigator.serviceWorker;
  void worker?.register("./sw.js").catch((why) => console.warn("no notifications", why));
  await init();
  let me = await kept.read();
  if (!me) await kept.save(me = { key: new_key(), machines: [] });
  void navigator.storage?.persist?.().catch(() => {});
  const hosts = new PhoneHosts(me, Link, VERSION, iphone ? "iPhone" : "Phone");
  const seeing = seen(hosts, location.hash);
  // A code that was used is no longer of any use.
  if (seeing || hosts.machines().some((m) => location.hash.startsWith(`#${m.id}`))) history.replaceState(null, "", "./");
  worker?.addEventListener("message", (e) => void seen(hosts, String(e.data)));
  document.addEventListener("visibilitychange", () => { if (document.visibilityState === "visible") void hosts.wake(); });
  addEventListener("online", () => void hosts.wake());
  createRoot(document.getElementById("root")!).render(<Page hosts={hosts} ticket={seeing ? "" : decodeURIComponent(location.hash.slice(1))} />);
}

apply(saved());
void start().catch((why) => {
  const p = document.body.appendChild(document.createElement("p"));
  p.className = "first bad";
  p.textContent = `Cowork did not start: ${why instanceof Error ? why.message : String(why)}`;
});
