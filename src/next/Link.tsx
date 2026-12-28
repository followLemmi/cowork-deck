/** What is said while there is no connection, and when one could not be made. */
import type { ReactNode } from "react";
import type { NotAttached } from "./host";
import { Button, Mark } from "./parts";

/** What to do about each. Under it goes what was actually said, except for `inUse`,
 *  which says no more than this does. */
const ADVICE: Record<NotAttached["kind"], { title: string; what: string }> = {
  version: {
    title: "The background service is of another version",
    what: "This window cannot talk to it, and its sessions go on without this window. When they are done, stop cowork-deckd and try again.",
  },
  refused: {
    title: "The background service did not answer properly",
    what: "Try again. If that does not help, stop cowork-deckd first.",
  },
  inUse: {
    title: "The old window is still open",
    what: "It and this window cannot use the same sessions at once. Close it and try again.",
  },
  didNotStart: {
    title: "The background service did not start",
    what: "Sessions run in it, so there is nothing to show without it.",
  },
  notPaired: {
    title: "The machine does not let this one in",
    what: "It was unpaired there. Pair this machine with it again on the Machines page.",
  },
  unreachable: {
    title: "The machine cannot be reached",
    what: "It may be asleep, off, or without a network. Its sessions go on where it is.",
  },
};

/** Another machine to look at meanwhile. */
export interface To { name: string; go: () => void }
const Ways = ({ to }: { to: To[] }) => <>{to.map(({ name, go }) => <Button key={name} look="edged" onClick={go}>{name}</Button>)}</>;

export function Connecting({ to }: { to: To[] }) {
  return (
    <main className="blank" aria-busy="true">
      <p className="word is-working" role="status"><Mark status="working" label={false} />Connecting</p>
      <Ways to={to} />
    </main>
  );
}

/** `machine` is another one's name, when that is what could not be connected to. `children`
 *  is what else can be done about it. */
export function Failed({ why, retry, to, machine, children }: { why: NotAttached; retry: () => void; to: To[]; machine?: string | null; children?: ReactNode }) {
  const { title, what } = ADVICE[why.kind];
  // Which of them to go to, where it is not the one in front of the person.
  const named = machine ? title.replace(/^The (machine|background service)/, (_, it) => (it === "machine" ? machine : `The background service on ${machine}`)) : title;
  return (
    <main className="blank" role="alert">
      <h1>{named}</h1>
      <p>{what}</p>
      {why.kind !== "inUse" && <p className="mono said">{why.message}</p>}
      <div className="row-of">
        <Button look="filled" onClick={retry}>Try again</Button>
        <Ways to={to} />
      </div>
      {children}
    </main>
  );
}
