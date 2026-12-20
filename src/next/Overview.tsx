/** Every session by what it needs, the ones that wait for a person first. */
import { ago, byStatus, STATUS_WORD, type Session } from "./model";
import { Icon, Mark } from "./parts";

export function Overview({ sessions, hasWorkspaces, now, select }: {
  sessions: Session[];
  hasWorkspaces: boolean;
  now: number;
  select: (id: string) => void;
}) {
  if (sessions.length === 0) {
    return (
      <div className="blank">
        <h2>Nothing is running</h2>
        <p>{hasWorkspaces ? "A session appears here as soon as one starts." : "There are no workspaces yet."}</p>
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
                <button type="button" className="line" onClick={() => select(s.id)}>
                  <Mark status={status} label={false} />
                  <span className="name cut">{s.title}</span>
                  {s.scheduled && <span className="dim" title="Started by its schedule"><Icon name="clock" /></span>}
                  <span className="place cut" title={s.cwd}>{s.workspace?.name ?? s.cwd}</span>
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
