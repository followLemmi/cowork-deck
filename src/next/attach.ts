/** Files that go with a message. They are carried to the machine the agent is on,
 *  because a path on this one says nothing to it. The other half is
 *  `conversation/files.rs` in the core. */
import { createContext } from "react";
import type { Host } from "./host";

/** `Attached` in the core. */
export interface Attached {
  id: string;
  name: string;
  path: string;
  size: number;
  /** A picture that can be shown. */
  image: boolean;
}

/** As the core has it. */
export const LIMIT = 50 * 2 ** 20;
/** Small enough that other calls get through between two of them. */
const PIECE = 2 ** 20;

/** The daemon that files go to and come from. */
export const FilesOf = createContext<Host | null>(null);
/** The conversation whose files are shown. */
export const Within = createContext<string | null>(null);

export const dataUrl = (blob: Blob): Promise<string> => new Promise((done, failed) => {
  const reader = new FileReader();
  reader.onload = () => done(String(reader.result));
  reader.onerror = () => failed(new Error("it cannot be read"));
  reader.readAsDataURL(blob);
});

/** Carry a file over. `part` is told how much of it is there, and says whether it is
 *  still wanted. */
export async function upload(host: Host, file: File, part: (done: number) => boolean): Promise<Attached> {
  let there: Attached | undefined;
  let at = 0;
  do {
    const piece = file.slice(at, at + PIECE);
    const url = await dataUrl(piece);
    const id: string | null = there?.id ?? null;
    there = await host.call<Attached>("attach_file", { id, name: file.name, at, data: url.slice(url.indexOf(",") + 1) });
    at += piece.size;
    if (!part(file.size ? at / file.size : 1)) throw new Error("it was taken out");
  } while (at < file.size);
  return there;
}

/** The words that are being shown, by their number in the conversation. */
export const Saying = createContext<number | null>(null);

export type Showable = "picture" | "video" | "page";
const SHOWABLE: Record<string, Showable> = {
  png: "picture", jpg: "picture", jpeg: "picture", gif: "picture", webp: "picture", svg: "picture",
  mp4: "video", m4v: "video", webm: "video", mov: "video", html: "page", htm: "page",
};

/** What a file an agent shows is, by its name. `files::shown` in the core has the same. */
export const showable = (path: string): Showable | null => (/^([a-z][a-z0-9+.-]+:|\/\/)/i.test(path) ? null : SHOWABLE[path.slice(path.lastIndexOf(".") + 1).toLowerCase()] ?? null);

/** What the words `item` of a session show, piece by piece. */
export async function shown(host: Host, session: string, item: number, path: string): Promise<Blob> {
  const pieces: Uint8Array<ArrayBuffer>[] = [];
  for (let at = 0; ;) {
    const { kind, size, data } = await host.call<{ kind: string; size: number; data: string }>("read_shown", { session, item, path, at });
    const piece = Uint8Array.from(atob(data), (c) => c.charCodeAt(0));
    pieces.push(piece);
    at += piece.length;
    if (at >= size || !piece.length) return new Blob(pieces, { type: kind });
  }
}

/** Pictures by the id of their file, the last looked at last. */
const pictures = new Map<string, Promise<string>>();
const KEPT = 40;

export function picture(host: Host, id: string, session: string | null): Promise<string> {
  const got = pictures.get(id) ?? host.call<string>("read_attachment", { id, session });
  remember(id, got);
  got.catch(() => pictures.delete(id));
  return got;
}

/** The same for what is shown, as an address of this page. */
export function shownAt(host: Host, session: string, item: number, path: string): Promise<string> {
  const key = `${session} ${item} ${path}`;
  const got = pictures.get(key) ?? shown(host, session, item, path).then((b) => URL.createObjectURL(b));
  remember(key, got);
  got.catch(() => pictures.delete(key));
  return got;
}

export function remember(id: string, url: Promise<string>): void {
  pictures.delete(id);
  pictures.set(id, url);
  if (pictures.size > KEPT) {
    const [oldest, url] = pictures.entries().next().value!;
    pictures.delete(oldest);
    // One that is still in sight stays there: it was loaded.
    void url.then((u) => { if (u.startsWith("blob:")) URL.revokeObjectURL(u); }, () => {});
  }
}

/** What was dropped or pasted, and the names of the folders in it. */
export function filesIn(data: DataTransfer): { files: File[]; folders: string[] } {
  const items = [...(data.items ?? [])].filter((i) => i.kind === "file");
  if (items.length === 0) return { files: [...data.files], folders: [] };
  const files: File[] = [], folders: string[] = [];
  for (const item of items) {
    const entry = item.webkitGetAsEntry?.();
    const file = item.getAsFile();
    if (entry?.isDirectory) folders.push(entry.name);
    else if (file) files.push(file);
  }
  return { files, folders };
}

export const sizeOf = (bytes: number) =>
  bytes < 1000 ? `${bytes} B` : bytes < 1_000_000 ? `${Math.round(bytes / 1000)} KB` : `${(bytes / 1_000_000).toFixed(1)} MB`;
