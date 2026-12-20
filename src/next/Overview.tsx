/** Every session by what it needs, the ones that wait for a person first. */
import { ago, byStatus, STATUS_WORD, type Session } from "./model";
import type { Place } from "./App";
import { Button, Icon, Mark } from "./parts";

export function Overview({ sessions, canChat, now, go }: {
  sessions: Session[];
  canChat: boolean;
  now: number;
  go: (to: Place) => void;
}) {
  if (sessions.length === 0) {
    return (
      <div className="blank">
        <h2>Nothing is running</h2>
        <p>Everything that runs appears here, and what needs you comes first.</p>
        {canChat && <Button look="filled" onClick={() => go({ at: "new", workspace: null })}>New chat</Button>}
      </div>
    );
  }
  return (
    <div className="page scroll">
      <h2 className="title">Overview</h2>
      {byStatus(sessions).map(({ status, sessions }) => (
        <section key={status} className="group" aria-label={STATUS_WORD[status]}>
          <h3><span className={`word is-${status}`}>{STATUS_WORD[status]}</span><span className="dim">{sessions.length}</span></h3>
          <ul className="sheet">
            {sessions.map((s) => (
              <li key={s.id}>
                <button type="button" className="line" onClick={() => go({ at: "session", id: s.id })}>
                  <Mark status={status} label={false} />
                  <span className="name cut">{s.title}</span>
                  {s.scheduled && <span className="dim" title="Started by its schedule"><Icon name="clock" /></span>}
                  {/* The folder of a chat about nothing in particular is nobody's business. */}
                  <span className="place cut" title={s.cwd}>{s.workspace?.name ?? (s.kind === "chat" ? "" : s.cwd)}</span>
                  <span className="when">{ago(s.startedMs, now)}</span>
                </button>
              </li>
            ))}
          </ul>
        </section>
      ))}
    </div>
  );
}
