/** What is being written and was not sent yet, by where it is written. It stays,
 *  whatever is looked at in the meantime, and its files go on being carried over. */
import { dataUrl, LIMIT, remember, upload, type Attached } from "./attach";
import { messageOf, type Host } from "./host";

/** A file on its way, or there. */
export interface DraftFile {
  key: number;
  name: string;
  size: number;
  /** The picture, if it is one. */
  shown?: string;
  /** From 0 to 1. */
  part: number;
  problem?: string;
}

export interface Draft {
  text: string;
  files: DraftFile[];
}

/** Where a draft's file is from, and where it was carried. */
interface Carried {
  file?: File;
  host?: Host;
  there: Promise<Attached>;
}

const EMPTY: Draft = { text: "", files: [] };
/** What the core shows of a picture as well. */
const SHOWN = 5 * 2 ** 20;
const drafts = new Map<string, Draft>();
const carried = new Map<number, Carried>();
const watchers = new Set<() => void>();
let keys = 0;

export const watchDrafts = (tell: () => void) => {
  watchers.add(tell);
  return () => { watchers.delete(tell); };
};
export const draftOf = (id: string): Draft => drafts.get(id) ?? EMPTY;

function change(id: string, to: Partial<Draft>): void {
  drafts.set(id, { ...draftOf(id), ...to });
  for (const tell of watchers) tell();
}
const changeFile = (id: string, key: number, to: Partial<DraftFile>) =>
  change(id, { files: draftOf(id).files.map((f) => (f.key === key ? { ...f, ...to } : f)) });

export const write = (id: string, text: string) => change(id, { text });

/** Put `text` in front of what is being written for `id`, or only where there is
 *  nothing yet. `files` are ones the machine has already. */
export function addToDraft(id: string, text: string, ifEmpty = false, files: Attached[] = []): void {
  const now = draftOf(id);
  if (ifEmpty && now.text) return;
  const back = files.map((f): DraftFile => {
    const key = ++keys;
    carried.set(key, { there: Promise.resolve(f) });
    return { key, name: f.name, size: f.size, part: 1 };
  });
  change(id, { text: [text, now.text].filter(Boolean).join("\n\n"), files: [...back, ...now.files] });
}

/** What somebody said, to be answered under it. */
export function quote(id: string, text: string): void {
  const now = draftOf(id).text.trimEnd();
  const lines = text.split("\n").map((l) => `> ${l}`.trimEnd()).join("\n");
  change(id, { text: `${now}${now && "\n\n"}${lines}\n\n` });
}

/** Attach files, and say why some are not, if they are not. */
export function attach(id: string, host: Host, files: File[], folders: string[] = []): string | null {
  const large = files.filter((f) => f.size > LIMIT);
  for (const file of files) {
    if (file.size > LIMIT) continue;
    const key = ++keys;
    change(id, { files: [...draftOf(id).files, { key, name: file.name, size: file.size, part: 0 }] });
    carry(id, key, host, file);
    if (/^image\/(png|jpeg|gif|webp)$/.test(file.type) && file.size <= SHOWN) {
      dataUrl(file).then((shown) => changeFile(id, key, { shown }), () => {});
    }
  }
  const why = [
    ...folders.map((name) => `${name} is a folder. Only files can be attached.`),
    ...large.map((f) => `${f.name} is larger than ${LIMIT / 2 ** 20} MB.`),
  ];
  return why.join(" ") || null;
}

function carry(id: string, key: number, host: Host, file: File): Promise<Attached> {
  changeFile(id, key, { part: 0, problem: undefined });
  const there = upload(host, file, (part) => {
    changeFile(id, key, { part });
    return carried.has(key);
  });
  there.catch((why) => changeFile(id, key, { problem: messageOf(why) }));
  carried.set(key, { file, host, there });
  return there;
}

/** The ids of a draft's files, once all of them are there. What failed is tried
 *  again, and so is what went to a machine that is not the one looked at now. */
export async function arrived(id: string, host: Host | null, files: DraftFile[]): Promise<string[]> {
  const ids: string[] = [];
  for (const { key, name } of files) {
    const it = carried.get(key);
    // Taken out while the others were on their way.
    if (!it) continue;
    const failed = draftOf(id).files.find((f) => f.key === key)?.problem;
    const again = it.file && host && (failed || it.host !== host);
    try {
      ids.push((await (again ? carry(id, key, host, it.file!) : it.there)).id);
    } catch (why) {
      if (carried.has(key)) throw new Error(`${name} could not be attached: ${messageOf(why)}`);
    }
  }
  return ids;
}

export function takeOut(id: string, key: number): void {
  carried.delete(key);
  change(id, { files: draftOf(id).files.filter((f) => f.key !== key) });
}

/** Take away what was sent, and only that: more may have been written since. */
export function sent(id: string, { text, files }: Draft): void {
  for (const f of files) {
    const { shown } = draftOf(id).files.find((g) => g.key === f.key) ?? f;
    if (shown) void carried.get(f.key)?.there.then((a) => remember(a.id, Promise.resolve(shown)));
    carried.delete(f.key);
  }
  const now = draftOf(id);
  change(id, {
    text: now.text.startsWith(text) ? now.text.slice(text.length).trimStart() : now.text,
    files: now.files.filter((f) => !files.some((g) => g.key === f.key)),
  });
}
