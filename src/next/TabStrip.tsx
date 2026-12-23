/** What is open, above it. There is none while one thing is. */
import type { KeyboardEvent } from "react";
import type { ReactNode } from "react";
import { Icon } from "./parts";

export function TabStrip<Id extends string | number, T extends { id: Id }>({ label = "Open", tabs, on, look, turn, close }: {
  label?: string;
  tabs: T[];
  on: Id;
  /** What a tab is called, and its sign. */
  look: (tab: T) => { name: string; sign: ReactNode };
  turn: (id: Id) => void;
  close: (id: Id) => void;
}) {
  const walk = (e: KeyboardEvent<HTMLElement>, at: number) => {
    const all = e.currentTarget.closest("[role=tablist]")!;
    const to = { ArrowRight: at + 1, ArrowLeft: at - 1, Home: 0, End: tabs.length - 1 }[e.key];
    if (e.key === "Delete") close(tabs[at].id);
    else if (to === undefined || !tabs[to]) return;
    else turn(tabs[to].id);
    e.preventDefault();
    requestAnimationFrame(() => all.querySelector<HTMLElement>('[aria-selected="true"]')?.focus());
  };
  return (
    <div className="tab-strip" role="tablist" aria-label={label}>
      {tabs.map((t, at) => {
        const { name, sign } = look(t);
        return (
          <div key={t.id} className="tab-one" data-on={t.id === on || undefined} onMouseUp={(e) => { if (e.button === 1) close(t.id); }}>
            <button type="button" role="tab" aria-selected={t.id === on} tabIndex={t.id === on ? 0 : -1} title={name} onClick={() => turn(t.id)} onKeyDown={(e) => walk(e, at)}>
              {sign}<span className="cut">{name}</span>
            </button>
            <button type="button" className="tab-shut" tabIndex={-1} aria-label={`Close ${name}`} title="Close (Ctrl+W)" onClick={() => close(t.id)}><Icon name="close" /></button>
          </div>
        );
      })}
    </div>
  );
}
