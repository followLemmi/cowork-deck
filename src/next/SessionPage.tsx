/** A session that runs in a terminal, which is not shown here (ADR-0020). */
import { exitWords, STATUS_WORD, type Session } from "./model";
import { Mark } from "./parts";

const when = new Intl.DateTimeFormat(undefined, { dateStyle: "medium", timeStyle: "short" });

export function SessionPage({ session: s }: { session: Session }) {
  return (
    <div className="session">
      <header className="bar glass">
        <h2 className="cut" title={s.title}>{s.title}</h2>
        <span className={`word is-${s.status}`}><Mark status={s.status} label={false} />{STATUS_WORD[s.status]}</span>
      </header>
      <div className="page scroll">
        <dl className="sheet facts">
          <div><dt>Workspace</dt><dd>{s.workspace?.name ?? "None"}</dd></div>
          <div><dt>Folder</dt><dd className="mono">{s.cwd}</dd></div>
          <div><dt>Started</dt><dd>{when.format(s.startedMs)}{s.scheduled && ", by its schedule"}</dd></div>
          {s.exit && <div><dt>Ended</dt><dd>{exitWords(s.exit)}</dd></div>}
        </dl>
        <p className="dim note">It runs in a terminal, which this window does not show.</p>
      </div>
    </div>
  );
}
