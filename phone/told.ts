/** Notifications while the page sleeps: the phone's maker is asked for an address, and
 *  each machine is given it (`daemon/push.rs`). */
import type { Kept } from "./kept";

const b64 = (bytes: ArrayBuffer | Uint8Array) => btoa(String.fromCharCode(...new Uint8Array(bytes))).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
const unb64 = (text: string) => Uint8Array.from(atob(text.replace(/-/g, "+").replace(/_/g, "/")), (c) => c.charCodeAt(0));

export async function newSender(): Promise<NonNullable<Kept["sender"]>> {
  const { publicKey, privateKey } = await crypto.subtle.generateKey({ name: "ECDSA", namedCurve: "P-256" }, true, ["sign", "verify"]);
  return { public: b64(await crypto.subtle.exportKey("raw", publicKey)), private: (await crypto.subtle.exportKey("jwk", privateKey)).d! };
}

const manager = async () => (await navigator.serviceWorker.ready).pushManager;
const able = () => "serviceWorker" in navigator && "PushManager" in window && "Notification" in window;

/** What a machine needs to tell this phone, if it may be told. */
export async function address({ sender }: Kept): Promise<Record<string, string> | null> {
  if (!able() || !sender || Notification.permission !== "granted") return null;
  const to = (await (await manager()).getSubscription())?.toJSON();
  return to?.endpoint && to.keys ? { endpoint: to.endpoint, p256dh: to.keys.p256dh, auth: to.keys.auth, ...sender } : null;
}

export async function state(kept: Kept): Promise<"on" | "off" | "unable" | "refused"> {
  if (!able()) return "unable";
  if (Notification.permission === "denied") return "refused";
  return (await address(kept)) ? "on" : "off";
}

/** Called from a press, without which it is not asked for. */
export async function begin(sender: NonNullable<Kept["sender"]>): Promise<void> {
  if ((await Notification.requestPermission()) !== "granted") return;
  const push = await manager();
  // One that was made with another key is of no use.
  await (await push.getSubscription())?.unsubscribe();
  await push.subscribe({ userVisibleOnly: true, applicationServerKey: unb64(sender.public) });
}

export async function end(): Promise<void> {
  await (await (await manager()).getSubscription())?.unsubscribe();
}
