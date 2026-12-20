/** Where a message is written. What is not sent yet stays, whatever is looked at in
 *  the meantime. */
import { useLayoutEffect, useRef, useState, type KeyboardEvent, type ReactNode } from "react";
import { messageOf } from "./host";
import { Button, Icon } from "./parts";

const drafts = new Map<string, string>();

/** Put `text` in front of what is being written for `id`, or only where there is
 *  nothing yet. */
export function addToDraft(id: string, text: string, ifEmpty = false): void {
  if (ifEmpty && drafts.get(id)) return;
  drafts.set(id, [text, drafts.get(id)].filter(Boolean).join("\n\n"));
}

export function Composer({ id, placeholder, send, stop, children }: {
  id: string;
  placeholder: string;
  send: (text: string) => Promise<unknown>;
  /** There is something to stop. */
  stop?: () => Promise<unknown>;
  children?: ReactNode;
}) {
  const [text, setText] = useState(() => drafts.get(id) ?? "");
  const [sending, setSending] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const area = useRef<HTMLTextAreaElement>(null);

  const write = (to: string) => {
    drafts.set(id, to);
    setText(to);
  };
  // As tall as what is in it, up to what the style allows.
  useLayoutEffect(() => {
    const { style } = area.current!;
    style.height = "auto";
    style.height = `${area.current!.scrollHeight}px`;
  }, [text]);

  const submit = async () => {
    if (sending || !text.trim()) return;
    setSending(true);
    setProblem(null);
    try {
      await send(text);
      // Only what was sent: more may have been written since.
      const left = drafts.get(id) ?? "";
      write(left.startsWith(text) ? left.slice(text.length).trimStart() : left);
    } catch (why) {
      setProblem(messageOf(why));
    } finally {
      setSending(false);
    }
  };
  const key = (e: KeyboardEvent) => {
    // Enter also ends a word in input methods that compose one.
    if (e.key !== "Enter" || e.shiftKey || e.nativeEvent.isComposing) return;
    e.preventDefault();
    void submit();
  };
  return (
    <div className="composer glass">
      {problem && <p className="bad" role="alert">{problem}</p>}
      {children}
      <div className="writing">
        <textarea ref={area} rows={1} autoFocus aria-label="Message" placeholder={placeholder} value={text}
          onChange={(e) => write(e.target.value)} onKeyDown={key} />
        {stop && <Button look="edged" className="square" aria-label="Stop" title="Stop" onClick={() => stop().catch((why) => setProblem(messageOf(why)))}><Icon name="stop" /></Button>}
        <Button look="filled" className="square" aria-label="Send" title="Send" disabled={sending || !text.trim()} onClick={() => void submit()}><Icon name="send" /></Button>
      </div>
    </div>
  );
}
