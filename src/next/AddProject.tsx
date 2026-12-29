/** Making a project of a folder, on whichever machine is looked at. The system's own
 *  file dialog sees only the machine the window is on, so the daemon says what is in
 *  a folder and this draws it, the same way for every machine. */
import { useCallback, useEffect, useRef, useState } from "react";
import type { Deck } from "./deck";
import { codeOf, messageOf } from "./host";
import type { Folder, JiraAccount, JiraProject, Workspace } from "./model";
import type { Machines } from "./NewSession";
import { Button, Choice, Icon } from "./parts";

const within = (path: string, name: string) => `${path.replace(/\/$/, "")}/${name}`;
const last = (path: string) => path.slice(path.lastIndexOf("/") + 1) || path;

const WAYS = [["folder", "A folder"], ["hub", "From GitHub"]] as const;

/** Where most of the projects are, which is where another one belongs. */
function amongOthers(near: Workspace[]): string {
  const count = new Map<string, number>();
  for (const { path } of near) if (path) { const at = path.slice(0, path.lastIndexOf("/")); count.set(at, (count.get(at) ?? 0) + 1); }
  return [...count].sort((a, b) => b[1] - a[1])[0]?.[0] ?? "";
}

/** The repositories of the accounts `gh` is signed in as, those last pushed to first. */
function FromHub({ deck, accounts, into, busy, pick }: { deck: Deck; accounts: JiraAccount[]; into: string; busy: boolean; pick: (account: JiraAccount, repo: string) => void }) {
  const [typed, type] = useState("");
  const [found, tell] = useState<Record<string, JiraProject[] | string>>({});
  const words = typed.trim();
  useEffect(() => {
    let left = false;
    const wait = setTimeout(() => {
      for (const { id } of accounts) {
        deck.jiraProjects(id, words).then(
          (all) => { if (!left) tell((was) => ({ ...was, [id]: all })); },
          (why) => { if (!left) tell((was) => ({ ...was, [id]: messageOf(why) })); },
        );
      }
    }, words ? 300 : 0);
    return () => { left = true; clearTimeout(wait); };
  }, [deck, accounts, words]);
  return (
    <>
      <div className="row-of"><input type="search" className="field" aria-label="Find a repository" placeholder="Find a repository" spellCheck={false} autoComplete="off" value={typed} onChange={(e) => type(e.target.value)} /></div>
      {accounts.map((a) => {
        const all = found[a.id];
        return (
          <section key={a.id} aria-label={`Repositories of ${a.name}`}>
            {accounts.length > 1 && <h3 className="dim">{a.name}</h3>}
            {typeof all === "string" ? <p className="bad" role="alert">{all}</p> : (
              <ul className="sheet folders" aria-busy={!all}>
                {all?.map((r) => (
                  <li key={r.key}>
                    <button type="button" className="line" disabled={busy} onClick={() => pick(a, r.key)}><Icon name="branch" /><span className="name cut">{r.name}</span></button>
                  </li>
                ))}
                {!all && <li className="note dim">Looking.</li>}
                {all?.length === 0 && <li className="note dim">No repository like this.</li>}
              </ul>
            )}
          </section>
        );
      })}
      <p className="dim">The one you choose is fetched into <span className="mono">{into}</span> and becomes a project.</p>
    </>
  );
}

export function AddProject({ deck, known, machine, machines, accounts, near, added }: {
  deck: Deck;
  /** The others it can be on. */
  machines?: Machines;
  /** Those of GitHub its machine is signed in as. */
  accounts: JiraAccount[];
  /** The projects there are. */
  near: Workspace[];
  /** One that came from another machine, and has no folder on this one. */
  known?: Workspace;
  /** What the machine is called, where it is not this one. */
  machine?: string;
  added: (workspace: Workspace) => void;
}) {
  const [folder, setFolder] = useState<Folder | null>(null);
  const [path, setPath] = useState("");
  const [problem, setProblem] = useState<string | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const [way, choose] = useState<"folder" | "hub">("folder");
  const [asking, ask] = useState<"folder" | "repository" | null>(null);
  const [answer, setAnswer] = useState("");
  // Only what was asked for last is shown.
  const round = useRef(0);
  const first = useRef(near);

  const look = useCallback((to: string) => {
    const mine = ++round.current;
    deck.lookInFolder(to).then((found) => {
      if (mine !== round.current) return;
      setFolder(found);
      setPath(found.path);
      setProblem(null);
    }, (why) => {
      if (mine !== round.current) return;
      setProblem(codeOf(why) === "unknown-method" ? "The background service there is of an older release, and cannot add projects from here." : messageOf(why));
    });
  }, [deck]);
  useEffect(() => {
    look(amongOthers(first.current));
    return () => { round.current += 1; };
  }, [look]);

  const act = async (what: string, does: () => Promise<unknown>) => {
    setBusy(what);
    setProblem(null);
    try {
      await does();
    } catch (why) {
      setProblem(messageOf(why));
    } finally {
      setBusy(null);
    }
  };
  const add = (path: string) => act("Adding it.", async () => added(await deck.addProject(path, known?.id)));
  const go = (to: string) => { ask(null); look(to); };
  const start = (what: "folder" | "repository") => { setAnswer(""); setProblem(null); ask(what); };
  const submit = () => {
    if (!folder || !answer.trim()) return;
    if (asking === "folder") {
      void act("Making it.", async () => { const made = await deck.makeFolder(folder.path, answer); ask(null); look(made); });
    } else {
      void fetch(answer);
    }
  };

  const fetch = (url: string, account?: string) => act("Fetching it. A large repository takes a while.", async () => added(await deck.cloneProject(url, folder!.path, known?.id, account)));

  return (
    <div className="page scroll add-project">
      <h2 className="title">{known ? `A folder for ${known.name}` : "Add a project"}</h2>
      <p className="lead">
        {known ? `${known.name} came from another machine. Choose where its code is on ${machine ?? "this one"}.`
          : `A project is a folder with its code${machine ? ` on ${machine}` : ""}. Adding it changes nothing in it.`}
      </p>
      {machines && (
        <div className="choice"><span className="dim">On</span><div className="segments" role="group" aria-label="Machine">
          <button type="button" aria-pressed>{machines.here}</button>
          {machines.others.map((m) => <button key={m.name} type="button" aria-pressed={false} disabled={!!busy} onClick={m.add}>{m.name}</button>)}
        </div></div>
      )}
      {accounts.length > 0 && <Choice label="Where its code is" hidden value={way} options={WAYS} onChange={(to) => { setProblem(null); choose(to); }} />}
      {way === "hub" && folder ? <>
        <FromHub deck={deck} accounts={accounts} into={folder.path} busy={!!busy} pick={(a, repo) => void fetch(`https://${a.site}/${repo}.git`, a.id)} />
        {problem && <p className="bad" role="alert">{problem}</p>}
        {busy && <p className="dim" role="status">{busy}</p>}
      </> : <>
      <form className="row-of" onSubmit={(e) => { e.preventDefault(); go(path); }}>
        <Button className="square" aria-label="The folder it is in" title="The folder it is in" disabled={!folder?.parent || !!busy} onClick={() => go(folder!.parent!)}><Icon name="up" /></Button>
        <input className="field mono" aria-label="Folder" spellCheck={false} autoComplete="off" value={path} onChange={(e) => setPath(e.target.value)} />
        {folder && path !== folder.path && <Button look="edged" type="submit">Go</Button>}
      </form>
      {problem && <p className="bad" role="alert">{problem}</p>}
      {folder && (
        <>
          <ul className="sheet folders" aria-label="Folders in it">
            {folder.folders.map((f) => (
              <li key={f.name}>
                <button type="button" className="line" disabled={!!busy} onClick={() => go(within(folder.path, f.name))}>
                  <Icon name="folder" />
                  <span className="name cut">{f.name}</span>
                  {f.git && <span className="dim">repository</span>}
                </button>
              </li>
            ))}
            {folder.folders.length === 0 && <li className="note dim">No folders in it.</li>}
            {folder.more && <li className="note dim">There are more. Write the path of one that is not here.</li>}
          </ul>
          {asking ? (
            <form className="asked" onSubmit={(e) => { e.preventDefault(); submit(); }}>
              <label htmlFor="asked">
                {asking === "folder" ? `The new folder's name, in ${last(folder.path)}` : `The repository's address. It is fetched into ${last(folder.path)}, with what git on ${machine ?? "this machine"} signs in by.`}
              </label>
              <div className="row-of">
                <input id="asked" key={asking} className={`field ${asking === "repository" ? "mono" : ""}`} autoFocus spellCheck={false} autoComplete="off" disabled={!!busy}
                  placeholder={asking === "repository" ? "git@github.com:owner/name.git" : ""} value={answer} onChange={(e) => setAnswer(e.target.value)} />
                <Button look="filled" type="submit" disabled={!!busy || !answer.trim()}>{asking === "folder" ? "Make it" : "Fetch and add"}</Button>
                <Button look="edged" disabled={!!busy} onClick={() => ask(null)}>Cancel</Button>
              </div>
            </form>
          ) : (
            <div className="actions">
              <Button look={folder.repository ? "filled" : "edged"} disabled={!!busy || !!folder.project} onClick={() => void add(folder.path)}>{known ? "Use" : "Add"} {last(folder.path)}</Button>
              {!folder.repository && <Button look="edged" disabled={!!busy} onClick={() => start("repository")}>Fetch a repository here</Button>}
              <Button look="edged" disabled={!!busy} onClick={() => start("folder")}>New folder</Button>
            </div>
          )}
          <p className="dim" role="status">{busy ?? about(folder)}</p>
        </>
      )}
      </>}
    </div>
  );
}

function about({ path, project, repository }: Folder): string {
  if (project) return `This folder is already the project ${project}.`;
  if (!repository) return `${last(path)} is not a git repository. A session can work in it, but its agents need a repository with a commit for copies of their own.`;
  if (repository !== path) return `${last(path)} is a part of the repository ${last(repository)}. A task copies all of that, and works in this folder.`;
  return `${last(path)} is a git repository.`;
}
