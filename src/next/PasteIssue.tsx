/** An issue's key or address, pasted anywhere but in a field, opens the issue. */
import { useEffect, useRef } from "react";
import { namedIn } from "./jira-filter";

export function PasteIssue({ open }: { open: (issue: { key: string; site?: string }) => void }) {
  const into = useRef<HTMLTextAreaElement>(null);
  const was = useRef<HTMLElement | null>(null);
  useEffect(() => {
    // A page is not told what is pasted unless something of it can take it.
    const press = (e: KeyboardEvent) => {
      if (e.code !== "KeyV" || !(e.ctrlKey || e.metaKey) || e.shiftKey || e.altKey) return;
      const on = document.activeElement as HTMLElement | null;
      if (on?.closest("input, textarea, select, [contenteditable]")) return;
      was.current = on;
      into.current?.focus({ preventScroll: true });
    };
    window.addEventListener("keydown", press);
    return () => window.removeEventListener("keydown", press);
  }, []);
  return (
    <textarea ref={into} className="catch" tabIndex={-1} aria-hidden="true" value="" readOnly={false} onChange={() => {}}
      onPaste={(e) => {
        e.preventDefault();
        was.current?.focus({ preventScroll: true });
        const named = namedIn(e.clipboardData.getData("text/plain"));
        if (named) open(named);
      }}
      onKeyUp={(e) => { if (document.activeElement === e.currentTarget) { e.currentTarget.blur(); was.current?.focus({ preventScroll: true }); } }} />
  );
}
