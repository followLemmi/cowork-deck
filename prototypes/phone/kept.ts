/** PROTOTYPE (#717). What the phone keeps: its key and the machines it is paired with. */
export interface Kept { key: Uint8Array; since: number; host?: { id: string; name: string; relay: string; token: string } }

const db = () => new Promise<IDBDatabase>((ok, no) => {
  const r = indexedDB.open("cowork-phone", 1);
  r.onupgradeneeded = () => r.result.createObjectStore("kept");
  r.onsuccess = () => ok(r.result);
  r.onerror = () => no(r.error);
});
const asked = <T,>(r: IDBRequest<T>) => new Promise<T>((ok, no) => { r.onsuccess = () => ok(r.result); r.onerror = () => no(r.error); });

export const read = async (): Promise<Kept | undefined> => asked((await db()).transaction("kept").objectStore("kept").get("me"));
export const save = async (kept: Kept): Promise<void> => { await asked((await db()).transaction("kept", "readwrite").objectStore("kept").put(kept, "me")); };
