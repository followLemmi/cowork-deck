/** Where a message is written, and files are put into it: chosen, pasted, or dropped
 *  anywhere on the window. */
import { useContext, useEffect, useLayoutEffect, useRef, useState, useSyncExternalStore, type ClipboardEvent, type KeyboardEvent, type ReactNode } from "react";
import { filesIn, FilesOf, sizeOf } from "./attach";
import { useDictation } from "./Dictate";
import { useDrop } from "./drop-files";
import { arrived, attach, draftOf, sent, takeOut, watchDrafts, write, type DraftFile } from "./drafts";
import { Elsewhere, outOfReach, pathsIn } from "./elsewhere";
import { messageOf } from "./host";
import { Button, Icon } from "./parts";
import { useSlash, type CommandsOf } from "./Slash";

/** Where a finger writes, the keyboard comes when it is asked for, and its return key
 *  begins a line. */
const touch = () => window.matchMedia?.("(pointer: coarse)").matches ?? false;

function Chip({ file, out }: { file: DraftFile; out: () => void }) {
  const coming = file.part < 1 && !file.problem;
  return (
    <li className={`chip ${file.problem ? "bad" : ""}`} title={file.problem ?? file.name} aria-busy={coming}>
      {file.shown ? <img src={file.shown} alt="" /> : <Icon name="file" />}
      <span className="cut">{file.name}</span>
      <span className="dim">{file.problem ? "not attached" : coming ? `${Math.round(file.part * 100)}%` : sizeOf(file.size)}</span>
      <button type="button" aria-label={`Take out ${file.name}`} title="Take out" onClick={out}><Icon name="close" /></button>
    </li>
  );
}

export function Composer({ id, placeholder, send, stop, commands, children }: {
  id: string;
  placeholder: string;
  /** `files` are the ids of what is attached. */
  send: (text: string, files: string[]) => Promise<unknown>;
  /** There is something to stop. */
  stop?: () => Promise<unknown>;
  /** Whose commands are offered after a slash. */
  commands?: CommandsOf;
  children?: ReactNode;
}) {
  const host = useContext(FilesOf);
  const elsewhere = useContext(Elsewhere);
  const draft = useSyncExternalStore(watchDrafts, () => draftOf(id));
  const { text, files } = draft;
  const [sending, setSending] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const area = useRef<HTMLTextAreaElement>(null);
  const chooser = useRef<HTMLInputElement>(null);
  const slash = useSlash(commands, text, (words) => { write(id, words); area.current?.focus(); });
  const dictation = useDictation(id, area, commands);
  const nothing = !text.trim() && files.length === 0;

  const add = (from: { files: File[]; folders?: string[] }) => {
    if (!host) return;
    setProblem(attach(id, host, from.files, from.folders));
    area.current?.focus();
  };
  const over = useDrop(host && ((data) => add(filesIn(data))));
  const paste = (e: ClipboardEvent) => {
    const from = filesIn(e.clipboardData);
    const words = e.clipboardData.getData("text/plain");
    const paths = elsewhere && from.files.length === 0 ? pathsIn(e.clipboardData) : [];
    if (paths.length > 0) {
      e.preventDefault();
      setProblem(outOfReach(paths, elsewhere!, "Attach the file with +, or drop it here."));
      return;
    }
    // Text copied out of a document can come with a picture of itself, and a file
    // with its path as text.
    if (from.files.length === 0 || (words && !from.files.every((f) => words.includes(f.name)))) return;
    e.preventDefault();
    add(from);
  };
  // As tall as what is in it, up to what the style allows.
  useLayoutEffect(() => {
    const { style } = area.current!;
    style.height = "auto";
    style.height = `${area.current!.scrollHeight}px`;
  }, [text]);

  const submit = async () => {
    if (sending || nothing || dictation.busy) return;
    setSending(true);
    setProblem(null);
    try {
      await send(text, await arrived(id, host, files));
      sent(id, draft);
    } catch (why) {
      setProblem(messageOf(why));
    } finally {
      setSending(false);
    }
  };
  const key = (e: KeyboardEvent) => {
    if (dictation.key(e) || slash.key(e)) return;
    // Enter also ends a word in input methods that compose one.
    if (e.key !== "Enter" || touch() || e.shiftKey || e.nativeEvent.isComposing) return;
    e.preventDefault();
    void submit();
  };
  return (
    <div className={`composer glass ${over ? "is-over" : ""}`}>
      {(problem ?? dictation.problem) && <p className="bad" role="alert">{problem ?? dictation.problem}</p>}
      {children}
      {files.length > 0 && (
        <ul className="chips" aria-label="Files to send">
          {files.map((f) => <Chip key={f.key} file={f} out={() => takeOut(id, f.key)} />)}
        </ul>
      )}
      {slash.list}
      {dictation.line}
      <div className="writing">
        {host && <>
          <input ref={chooser} type="file" multiple hidden aria-label="Files" onChange={(e) => {
            add({ files: [...(e.target.files ?? [])] });
            // The same file may be chosen again.
            e.target.value = "";
          }} />
          <Button className="square" aria-label="Attach files" title="Attach files. They can be dropped or pasted too" onClick={() => chooser.current!.click()}><Icon name="plus" /></Button>
        </>}
        <textarea ref={area} rows={1} autoFocus={!touch()} aria-label="Message" placeholder={placeholder} value={text}
          onChange={(e) => write(id, e.target.value)} onKeyDown={key} onPaste={paste} {...slash.area} />
        {dictation.button}
        {stop && <Button look="edged" className="square" aria-label="Stop" title="Stop" onClick={() => stop().catch((why) => setProblem(messageOf(why)))}><Icon name="stop" /></Button>}
        <Button look="filled" className="square" aria-label="Send" title="Send" disabled={sending || nothing || dictation.busy} onClick={() => void submit()}><Icon name="send" /></Button>
      </div>
      {over && <p className="drop" role="status">Drop to attach</p>}
    </div>
  );
}
