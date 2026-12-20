/** Where everything is: each workspace with the sessions in it. A row keeps its
 *  place whatever happens to the session; what needs a person is `Overview`'s. */
import type { KeyboardEvent } from "react";
import { Look } from "./Look";
import { waitingFor, type Session, type Workspace } from "./model";
import { Icon, Mark } from "./parts";

interface Props {
  workspaces: Workspace[];
  sessions: Session[];
  selected: string | null;
  select: (id: string | null) => void;
}

/** Arrows go from row to row, so that the list is not walked by Tab alone. */
function walk(e: KeyboardEvent<HTMLElement>): void {
  const step = { ArrowDown: 1, ArrowUp: -1 }[e.key];
  if (!step) return;
  const rows = [...e.currentTarget.querySelectorAll<HTMLElement>(".row")];
  const at = rows.indexOf(document.activeElement as HTMLElement);
  if (at < 0) return;
  e.preventDefault();
  rows[Math.min(rows.length - 1, Math.max(0, at + step))].focus();
}

export function Sidebar({ workspaces, sessions, selected, select }: Props) {
  const waiting = waitingFor(sessions);
  const elsewhere = sessions.filter((s) => !s.workspace);
  const row = (s: Session) => (
    <li key={s.id}>
      <button type="button" className="row" aria-current={s.id === selected || undefined} onClick={() => select(s.id)}>
        <Mark status={s.status} />
        <span className="cut" title={s.title}>{s.title}</span>
      </button>
    </li>
  );
  return (
    <aside className="sidebar glass">
      <header>
        <h1>Cowork</h1>
        <Look />
      </header>
      <nav aria-label="Sessions" onKeyDown={walk}>
        <button type="button" className="row" aria-current={selected === null || undefined} onClick={() => select(null)}>
          <Icon name="overview" />
          <span className="cut">Overview</span>
          {waiting > 0 && <span className="count" aria-label={`${waiting} need you`}>{waiting}</span>}
        </button>
        {workspaces.map((w) => {
          const here = sessions.filter((s) => s.workspace?.id === w.id);
          return (
            <section key={w.id} aria-label={w.name}>
              <h2 title={w.path} className={here.length ? "" : "empty"}>
                <span className="swatch" style={{ background: w.color }} />
                <span className="cut">{w.name}</span>
              </h2>
              {here.length > 0 && <ul>{here.map(row)}</ul>}
            </section>
          );
        })}
        {elsewhere.length > 0 && (
          <section aria-label="Without a workspace">
            <h2><span className="swatch none" /><span className="cut">Without a workspace</span></h2>
            <ul>{elsewhere.map(row)}</ul>
          </section>
        )}
      </nav>
    </aside>
  );
}
