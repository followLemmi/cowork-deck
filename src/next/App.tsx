import { useEffect, useMemo, useState, useSyncExternalStore } from "react";
import type { Deck, DeckState } from "./deck";
import { Connecting, Failed } from "./Link";
import { sessionsOf } from "./model";
import { Overview } from "./Overview";
import { Button, Mark } from "./parts";
import { SessionPage } from "./SessionPage";
import { Sidebar } from "./Sidebar";

/** The time, to the minute. */
function useNow(): number {
  const [now, setNow] = useState(Date.now);
  useEffect(() => {
    const timer = setInterval(() => setNow(Date.now()), 30_000);
    return () => clearInterval(timer);
  }, []);
  return now;
}

/** What has to be said about the connection while everything else is in sight. */
function Notice({ state, retry }: { state: DeckState; retry: () => void }) {
  const { link, problem } = state;
  if (link.at === "lost") {
    return <p className="notice glass" role="status"><Mark status="working" label={false} />Connection lost. Connecting again.</p>;
  }
  if (problem) {
    return <p className="notice glass" role="alert"><Mark status="failed" label={false} />{problem}<Button look="edged" onClick={retry}>Try again</Button></p>;
  }
  if (link.at === "open" && link.core.outdated) {
    return <p className="notice glass" role="status">The background service still runs version {link.core.version}.</p>;
  }
  return null;
}

export function App({ deck }: { deck: Deck }) {
  const state = useSyncExternalStore(deck.watch, deck.read);
  const [selected, select] = useState<string | null>(null);
  const now = useNow();
  const { link, known } = state;
  const sessions = useMemo(() => (known ? sessionsOf(known) : []), [known]);

  if (link.at === "failed") return <Failed why={link.why} retry={() => void deck.connect()} />;
  if (!known) {
    return state.problem
      ? <Failed why={{ kind: "refused", message: state.problem }} retry={() => void deck.connect()} />
      : <Connecting />;
  }
  // A session that was closed elsewhere leaves nothing to be on.
  const current = sessions.find((s) => s.id === selected);
  return (
    <div className="shell">
      <Sidebar workspaces={known.workspaces} sessions={sessions} selected={current?.id ?? null} select={select} />
      <main className="stage">
        {current
          ? <SessionPage key={current.id} session={current} />
          : <Overview sessions={sessions} hasWorkspaces={known.workspaces.length > 0} now={now} select={select} />}
        <Notice state={state} retry={() => void deck.refresh()} />
      </main>
    </div>
  );
}
