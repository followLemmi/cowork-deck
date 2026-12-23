/** A Jira Cloud project as a project's tracker: the account it is reached by, which
 *  is connected here with an API token, the project, and what narrows it. */
import { useEffect, useRef, useState } from "react";
import type { Deck } from "./deck";
import { useMachine } from "./elsewhere";
import { messageOf } from "./host";
import { Link } from "./Markdown";
import type { JiraAccount, JiraProject, Tracker } from "./model";
import { Button } from "./parts";

const TOKENS = "https://id.atlassian.com/manage-profile/security/api-tokens";
/** As many as the core gives at once. Past that they are looked for by name. */
const OFFERED = 50;

export interface JiraDraft {
  account: string;
  site: string;
  project: string;
  filter: string;
}

export const NO_JIRA: JiraDraft = { account: "", site: "", project: "", filter: "" };

/** `null` where it is one this version cannot read. */
export function jiraDraftOf(t: Tracker): JiraDraft | null {
  if (!t.account || !t.project) return null;
  return { account: t.account, site: t.site ?? "", project: t.project, filter: t.filter ?? "" };
}

export function jiraOf({ account, site, project, filter }: JiraDraft): Tracker {
  return { type: "jira", account, site, project, ...(filter.trim() && { filter: filter.trim() }) };
}

interface Connecting {
  site: string;
  email: string;
  token: string;
  /** The account that is to get a new token, and not a new account. */
  of?: string;
}

/** The accounts, and one that is being connected. Read once Jira is chosen. */
export function useJira(deck: Deck, on: boolean, account: string, use: (a: JiraAccount | null) => void, changed?: () => void) {
  const [accounts, setAccounts] = useState<JiraAccount[] | null>(null);
  const [connecting, setConnecting] = useState<Connecting | null>(null);
  const [problem, say] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    if (!on || accounts) return;
    let left = false;
    deck.jiraAccounts().then((all) => {
      if (left) return;
      setAccounts(all);
      if (!all.length) setConnecting({ site: "", email: "", token: "" });
      else if (!account) use(all[0]);
    }, (why) => { if (!left) say(messageOf(why)); });
    return () => { left = true; };
  }, [deck, on]);

  const connect = async () => {
    const { site, email, token } = connecting!;
    setBusy(true);
    say(null);
    try {
      const made = await deck.connectJira(site, email, token);
      setAccounts(await deck.jiraAccounts());
      setConnecting(null);
      changed?.();
      if (made.id !== account) use(made);
    } catch (why) {
      say(messageOf(why));
    } finally {
      setBusy(false);
    }
  };
  const disconnect = async (id: string) => {
    say(null);
    try {
      await deck.removeJiraAccount(id);
      const all = await deck.jiraAccounts();
      setAccounts(all);
      setConnecting(all.length ? null : { site: "", email: "", token: "" });
      changed?.();
      use(all[0] ?? null);
    } catch (why) {
      say(messageOf(why));
    }
  };
  return { accounts, connecting, problem, busy, connect, disconnect, begin: (c: Connecting | null) => { say(null); setConnecting(c); } };
}

export type Jira = ReturnType<typeof useJira>;

export function Connect({ jira }: { jira: Jira }) {
  const machine = useMachine();
  const c = jira.connecting!;
  const change = (to: Partial<Connecting>) => jira.begin({ ...c, ...to });
  return (
    <div className="jira-connect">
      <p className="dim">
        {c.of ? "A new token takes the place of the one that is kept." : "Jira Cloud is reached with an API token of your Atlassian account."}
        {" "}<Link to={TOKENS}>Make a token</Link>, without scopes, and paste it here. It is kept on {machine}, in the system's keychain where there is one, and no agent is given it.
      </p>
      {!c.of && (
        <>
          <label className="entry">
            <span className="name">Site</span>
            <input className="mono" value={c.site} placeholder="acme.atlassian.net" spellCheck={false} autoComplete="off" onChange={(e) => change({ site: e.target.value })} />
          </label>
          <label className="entry">
            <span className="name">Email</span>
            <input type="email" value={c.email} placeholder="you@acme.com" spellCheck={false} autoComplete="off" onChange={(e) => change({ email: e.target.value })} />
          </label>
        </>
      )}
      <label className="entry">
        <span className="name">API token</span>
        <input className="mono" type="password" value={c.token} spellCheck={false} autoComplete="off" onChange={(e) => change({ token: e.target.value })} />
      </label>
      {jira.problem && <p className="bad" role="alert">{jira.problem}</p>}
      <div className="actions">
        <Button look="filled" type="submit" disabled={jira.busy || !c.site.trim() || !c.email.trim() || !c.token.trim()}>{jira.busy ? "Connecting" : "Connect"}</Button>
        {!!jira.accounts?.length && <Button disabled={jira.busy} onClick={() => jira.begin(null)}>Cancel</Button>}
      </div>
    </div>
  );
}

/** The projects of an account, and the way to those past the first page. */
function Projects({ deck, account, value, change }: { deck: Deck; account: string; value: string; change: (key: string) => void }) {
  const [found, setFound] = useState<JiraProject[] | null>(null);
  const [problem, say] = useState<string | null>(null);
  const [query, look] = useState("");
  const many = useRef(false);

  useEffect(() => {
    let left = false;
    const ask = setTimeout(() => {
      deck.jiraProjects(account, query).then((all) => {
        if (left) return;
        if (!query) many.current = all.length >= OFFERED;
        say(null);
        setFound(all);
      }, (why) => { if (!left) say(messageOf(why)); });
    }, query ? 300 : 0);
    return () => { left = true; clearTimeout(ask); };
  }, [deck, account, query]);

  if (problem) return <p className="bad" role="alert">{problem}</p>;
  const all = found ?? [];
  return (
    <div className="entry">
      <label className="name" htmlFor="jira-project">Project</label>
      <span className="jira-project">
        {many.current && <input className="field" aria-label="Find a project" placeholder="Find by name or key" value={query} onChange={(e) => look(e.target.value)} />}
        <select id="jira-project" value={value} disabled={!found} onChange={(e) => change(e.target.value)}>
          {!value && <option value="">{found ? (all.length ? "Choose one" : "None that you may see") : "Reading them"}</option>}
          {value && !all.some((p) => p.key === value) && <option value={value}>{value}</option>}
          {all.map((p) => <option key={p.key} value={p.key}>{p.name} ({p.key})</option>)}
        </select>
      </span>
    </div>
  );
}

export function JiraFields({ deck, jira, draft, change, use }: {
  deck: Deck; jira: Jira; draft: JiraDraft; change: (to: Partial<JiraDraft>) => void; use: (a: JiraAccount | null) => void;
}) {
  const [sure, ask] = useState(false);
  const machine = useMachine();
  if (jira.connecting) return <Connect jira={jira} />;
  if (!jira.accounts) return jira.problem ? <p className="bad" role="alert">{jira.problem}</p> : <p className="dim">Reading the accounts.</p>;
  const account = jira.accounts.find((a) => a.id === draft.account);
  return (
    <div className="jira-fields">
      <div className="entry">
        <label className="name" htmlFor="jira-account">Account</label>
        <select id="jira-account" value={draft.account} onChange={(e) => {
          if (e.target.value === "+") jira.begin({ site: "", email: "", token: "" });
          else use(jira.accounts!.find((a) => a.id === e.target.value) ?? null);
        }}>
          {!account && <option value={draft.account}>One that is not connected on {machine}</option>}
          {jira.accounts.map((a) => <option key={a.id} value={a.id}>{a.email} on {a.site}</option>)}
          <option value="+">Connect another…</option>
        </select>
      </div>
      {account && !sure && (
        <p className="dim jira-account">
          Its token is in {account.held === "keychain" ? "the system's keychain" : "a file only you can read, because this machine has no keychain"}.
          <Button onClick={() => jira.begin({ site: account.site, email: account.email, token: "", of: account.id })}>New token</Button>
          <Button onClick={() => ask(true)}>Disconnect</Button>
        </p>
      )}
      {account && sure && (
        <p className="jira-account" role="alertdialog" aria-label={`Disconnect ${account.email}`}>
          Every project on {machine} that uses it loses its tracker until it is connected again. The token itself stays valid until you revoke it at Atlassian.
          <Button look="edged" onClick={() => { ask(false); void jira.disconnect(account.id); }}>Disconnect</Button>
          <Button onClick={() => ask(false)}>Keep it</Button>
        </p>
      )}
      {jira.problem && <p className="bad" role="alert">{jira.problem}</p>}
      {account && <Projects key={account.id} deck={deck} account={account.id} value={draft.project} change={(project) => change({ project })} />}
      {account && (
        <label className="entry">
          <span className="name">Filter</span>
          <span className="jira-project">
            <input className="mono" aria-label="Filter in JQL" value={draft.filter} placeholder="component = web" spellCheck={false} autoComplete="off" onChange={(e) => change({ filter: e.target.value })} />
            <span className="dim">A condition in JQL, where one project in Jira holds the work of several here. Agents see nothing outside it.</span>
          </span>
        </label>
      )}
    </div>
  );
}
