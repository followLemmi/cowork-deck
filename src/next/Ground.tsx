/** What a page of a machine stands on: the daemon it asks, whose files and links they are,
 *  and what is said while that machine is not to be had. */
import { useContext, useMemo, type ReactNode } from "react";
import type { Place } from "./App";
import { FilesOf } from "./attach";
import type { DeckState } from "./deck";
import { Elsewhere, usePages } from "./elsewhere";
import type { OnMachine } from "./everywhere";
import { Connecting, Failed, type To } from "./Link";
import { OpenLink } from "./Markdown";
import { wayTo, type Looking } from "./Machines";
import { farOf } from "./model";
import { Button, Mark } from "./parts";
import { Others } from "./Started";

/** What has to be said about the connection while everything else is in sight. */
export function Notice({ state, retry }: { state: DeckState; retry: () => void }) {
  const { link, problem } = state;
  const machine = useContext(Elsewhere);
  if (link.at === "lost") {
    return <p className="notice glass" role="status"><Mark status="working" label={false} />Connection {machine ? `to ${machine} ` : ""}lost. Connecting again.</p>;
  }
  if (problem) {
    return <p className="notice glass" role="alert"><Mark status="failed" label={false} />{problem}<Button look="edged" onClick={retry}>Try again</Button></p>;
  }
  if (link.at === "open" && link.core.outdated) {
    return <p className="notice glass" role="status">The background service{machine && ` on ${machine}`} still runs version {link.core.version}.</p>;
  }
  return null;
}

/** `elsewhere`: what the machine is called, if it is not the one the window is on. `to`: where
 *  else to go when it cannot be had. `said`: something is said already where this would. */
export function Ground({ of: { deck, state, sessions, machine }, elsewhere, go, looking, to, said, instead, children }: {
  of: OnMachine;
  elsewhere: string | null;
  go: (to: Place, on?: string | null) => void;
  looking?: Looking;
  to: To[];
  said: ReactNode;
  /** What else can be done when it cannot be had. */
  instead?: ReactNode;
  children: ReactNode;
}) {
  const { link, known } = state;
  const pages = usePages(deck.host, elsewhere);
  const others = useMemo(() => ({
    sessions,
    far: known ? farOf(known) : [],
    waiting: known?.far?.waiting ?? [],
    open: (id: string, on?: { id: string }) => {
      if (!on) return () => go({ at: "session", id }, machine);
      const there = looking && wayTo(looking.machines.read(), on.id);
      return there === undefined ? null : () => go({ at: "session", id }, there);
    },
  }), [sessions, known, looking, go, machine]);
  const retry = () => void deck.connect();
  const missing = link.at === "failed" ? <Failed why={link.why} retry={retry} to={to} machine={elsewhere}>{instead}</Failed>
    : known ? null
    : state.problem ? <Failed why={{ kind: "refused", message: state.problem }} retry={retry} to={to} machine={elsewhere} />
    : <Connecting to={to} />;
  return (
    <Elsewhere value={elsewhere}>
    <OpenLink value={pages.open}>
    <FilesOf value={deck.host}>
    <Others value={others}>
      {missing ?? children}
      {said ? null : pages.problem ? (
        <p className="notice glass" role="alert"><Mark status="failed" label={false} />{pages.problem}<Button look="edged" onClick={pages.close}>Close</Button></p>
      ) : !missing && <Notice state={state} retry={() => void deck.refresh()} />}
    </Others>
    </FilesOf>
    </OpenLink>
    </Elsewhere>
  );
}
