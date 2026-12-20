/** What is said while there is no connection, and when one could not be made. */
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
    title: "cowork-deck is already open",
    what: "The current app and this window cannot use the same sessions at once. Close the app and try again.",
  },
  didNotStart: {
    title: "The background service did not start",
    what: "Sessions run in it, so there is nothing to show without it.",
  },
};

export function Connecting() {
  return (
    <main className="blank" aria-busy="true">
      <p className="word is-working" role="status"><Mark status="working" label={false} />Connecting</p>
    </main>
  );
}

export function Failed({ why, retry }: { why: NotAttached; retry: () => void }) {
  const { title, what } = ADVICE[why.kind];
  return (
    <main className="blank" role="alert">
      <h1>{title}</h1>
      <p>{what}</p>
      {why.kind !== "inUse" && <p className="mono said">{why.message}</p>}
      <Button look="filled" onClick={retry}>Try again</Button>
    </main>
  );
}
