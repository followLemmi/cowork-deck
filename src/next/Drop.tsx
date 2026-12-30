import { useCallback, useEffect, useRef, useState, type ReactNode } from "react";
import { Icon } from "./parts";

/** A button with something under it, which goes when anything else is pressed. */
export function Drop({ look, label, open, set, children, edge, plain, disabled }: {
  look: ReactNode; label: string; open: boolean; set: (open: boolean) => void; children: ReactNode; edge?: boolean;
  /** It is read more often than it is changed, and looks like what it says. */
  plain?: boolean;
  disabled?: boolean;
}) {
  const all = useRef<HTMLSpanElement>(null);
  const button = useRef<HTMLButtonElement>(null);
  const [up, turn] = useState(false);
  // What closes it is what is chosen by then, not what was when it opened.
  const close = useRef(set);
  close.current = set;
  useEffect(() => {
    if (!open) return;
    const away = (e: PointerEvent) => { if (!all.current!.contains(e.target as Node)) close.current(false); };
    document.addEventListener("pointerdown", away);
    return () => document.removeEventListener("pointerdown", away);
  }, [open]);
  /** Upwards where there is no room below. */
  const menu = useCallback((el: HTMLDivElement | null) => {
    if (!el) return turn(false);
    const box = el.getBoundingClientRect();
    turn(box.bottom > window.innerHeight - 8 && button.current!.getBoundingClientRect().top > 340);
  }, []);
  return (
    <span className="unfolds" ref={all} onKeyDown={(e) => { if (open && e.key === "Escape") { e.stopPropagation(); set(false); button.current!.focus(); } }}>
      <button type="button" ref={button} className={plain ? "fact" : "jira-quick"} data-set={edge || undefined} aria-expanded={open} aria-label={label} disabled={disabled} onClick={() => set(!open)}>{look}<Icon name="chevron" /></button>
      {open && <div className="menu" ref={menu} data-up={up || undefined} role="dialog" aria-label={label}>{children}</div>}
    </span>
  );
}
