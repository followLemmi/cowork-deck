/** PROTOTYPE (#717). What happened and how long it took: on the page, and to the machine it is paired with, as a file, since the page is served by nobody who listens. */
export interface Said { at: number; what: string; ms?: number }
const lines: Said[] = [];
const watchers = new Set<() => void>();
let version = 0;
export const read = () => version;
export const all = () => lines;
export const watch = (w: () => void) => { watchers.add(w); return () => { watchers.delete(w); }; };
const unsent: Said[] = [];

let to: ((name: string, text: string) => Promise<unknown>) | undefined;
export const sendTo = (t: typeof to) => { to = t; };

async function send(): Promise<void> {
  if (!to || !unsent.length) return;
  const some = unsent.splice(0);
  try { await to("phone-log.jsonl", some.map((l) => JSON.stringify(l)).join("\n") + "\n"); } catch { unsent.unshift(...some); }
}
setInterval(() => void send(), 5000);

export function log(what: string, ms?: number): void {
  const said = { at: Date.now(), what, ...(ms === undefined ? {} : { ms: Math.round(ms) }) };
  lines.push(said);
  unsent.push(said);
  version++;
  for (const w of watchers) w();
}
