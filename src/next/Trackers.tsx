/** The trackers a person looks at, and the way to connect them. What a project's agents
 *  may reach is another matter, and is in the settings of the project. */
import { useState } from "react";
import type { Deck } from "./deck";
import type { Reach } from "./github";
import { Connect, useJira } from "./Jira";
import { Link } from "./Markdown";
import type { JiraAccount } from "./model";
import { Button, Icon } from "./parts";

const USE = () => {};

export function Trackers({ deck, reach, look, changed, leave }: {
  deck: Deck;
  reach: Reach | null;
  /** Ask again what `gh` is signed in with. */
  look: () => Promise<unknown>;
  /** There is another account of Jira, or one less. */
  changed: () => void;
  /** Back to the work, where there is any. */
  leave?: () => void;
}) {
  return (
    <section className="jira-issue scroll trackers" aria-label="Trackers" onKeyDown={(e) => { if (e.key === "Escape" && !(e.target as Element).closest("form")) leave?.(); }}>
      {leave && <header><Button className="back" onClick={leave}><Icon name="chevron" />Back</Button></header>}
      <h2 className="title">{leave ? "Trackers" : "Connect a tracker"}</h2>
      <p className="dim">See the work you have in Jira and on GitHub in one place, and start sessions from it.</p>
      <TrackerAccounts deck={deck} reach={reach} look={look} changed={changed} />
    </section>
  );
}

/** Who is signed in where, and the ways to change that. */
export function TrackerAccounts({ deck, reach, look, changed }: { deck: Deck; reach: Reach | null; look: () => Promise<unknown>; changed: () => void }) {
  const jira = useJira(deck, true, "", USE, changed);
  const [sure, ask] = useState<string | null>(null);
  const [busy, wait] = useState(false);
  const again = async () => { wait(true); await look().catch(() => {}); wait(false); };
  const one = (a: JiraAccount) => (
    <li key={a.id}>
      <span className="what"><strong>{a.site}</strong><span className="dim">{a.email}. Its token is in {a.held === "keychain" ? "the system's keychain" : "a file only you can read, because this machine has no keychain"}.</span></span>
      {sure === a.id ? (
        <span className="row-of" role="alertdialog" aria-label={`Disconnect ${a.email}`}>
          <span className="dim">Every project here that uses it loses its tracker.</span>
          <Button look="edged" autoFocus onClick={() => { ask(null); void jira.disconnect(a.id); }}>Disconnect</Button>
          <Button onClick={() => ask(null)}>Keep it</Button>
        </span>
      ) : (
        <span className="row-of">
          <Button onClick={() => jira.begin({ site: a.site, email: a.email, token: "", of: a.id })}>New token</Button>
          <Button onClick={() => ask(a.id)}>Disconnect</Button>
        </span>
      )}
    </li>
  );
  return (
    <>
      <section aria-label="GitHub">
        <h3>GitHub</h3>
        {!reach ? <p className="dim" role="status">Asking gh who is signed in.</p>
          : reach.accounts.length ? <ul className="sheet">{reach.accounts.map((a) => <li key={a.id}><span className="what"><strong>{a.name}</strong><span className="dim">Signed in with gh on {a.site}.</span></span></li>)}</ul>
          : reach.found ? <p>Nobody is signed in with gh, GitHub's own tool. Run <code>gh auth login</code> in a terminal, and look again.</p>
          : <p>GitHub is reached with its own tool, gh, which is not on this machine. <Link to="https://cli.github.com">Install it</Link>, run <code>gh auth login</code> in a terminal, and look again.</p>}
        {reach && <Button className="start" look={reach.accounts.length ? "plain" : "edged"} disabled={busy} onClick={() => void again()}>{busy ? "Looking" : "Look again"}</Button>}
      </section>
      <section aria-label="Jira">
        <h3>Jira</h3>
        {!!jira.accounts?.length && <ul className="sheet">{jira.accounts.map(one)}</ul>}
        {jira.connecting ? <form className="tracker-part" onSubmit={(e) => { e.preventDefault(); void jira.connect(); }}><Connect jira={jira} /></form>
          : jira.accounts ? <Button className="start" onClick={() => jira.begin({ site: "", email: "", token: "" })}><Icon name="plus" />Connect another site</Button>
          : jira.problem ? null : <p className="dim" role="status">Reading the accounts.</p>}
        {jira.problem && !jira.connecting && <p className="bad" role="alert">{jira.problem}</p>}
      </section>
    </>
  );
}
