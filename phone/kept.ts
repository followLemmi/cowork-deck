/** What a phone keeps: its key, the machines it is paired with, and what they sign its
 *  notifications with. It is of this address alone, and gone with the page. */
export interface Paired { id: string; name: string; relay: string; token: string; pairedMs: number }
export interface Kept {
  key: Uint8Array;
  machines: Paired[];
  /** A P-256 key pair in base64, made when notifications are first asked for. */
  sender?: { public: string; private: string };
}

const db = () => new Promise<IDBDatabase>((ok, no) => {
  const r = indexedDB.open("cowork", 1);
  r.onupgradeneeded = () => r.result.createObjectStore("kept");
  r.onsuccess = () => ok(r.result);
  r.onerror = () => no(r.error);
});
const asked = <T,>(r: IDBRequest<T>) => new Promise<T>((ok, no) => { r.onsuccess = () => ok(r.result); r.onerror = () => no(r.error); });

export const read = async (): Promise<Kept | undefined> => asked((await db()).transaction("kept").objectStore("kept").get("me"));
export const save = async (kept: Kept): Promise<void> => { await asked((await db()).transaction("kept", "readwrite").objectStore("kept").put(kept, "me")); };
