/** The open pull requests of every project, whoever opened them, and one of them read
 *  through and merged. */
import { useEffect, useMemo, useState, useSyncExternalStore } from "react";
import type { Place } from "./App";
import type { Deck } from "./deck";
import { addToDraft } from "./drafts";
import type { Reach } from "./github";
import { messageOf } from "./host";
import { Described } from "./Described";
import { Link } from "./Markdown";
import { ago, type Session, type Workspace } from "./model";
import { Button, Choice, Icon, Mark } from "./parts";
import { askAbout, cannot, linesOf, MANY, ordered, stands, statusOf, taskOf, type MergeOptions, type OpenPull, type PullDiff, type PullFile, type PullText, type Way } from "./pulls";

interface Props {
  deck: Deck;
  /** `null` until it is known. */
  reach: Reach | null;
  workspace?: string;
  number?: number;
  workspaces: Workspace[];
  sessions: Session[];
  now: number;
  go: (to: Place) => void;
}

/** A robot goes by the name of its app. */
const by = (p: OpenPull) => p.author.replace(/^app\//, "");

export function PullsPage(props: Props) {
  const { deck: { pulls }, reach, workspaces } = props;
  useSyncExternalStore(pulls.watch, pulls.read);
  const hosted = workspaces.filter((w) => reach?.code.some((c) => c.workspace === w.id));
  const ids = hosted.map((w) => w.id).join("\n");
  useEffect(() => { if (ids) pulls.look(ids.split("\n")); }, [pulls, ids]);
  const at = hosted.find((w) => w.id === props.workspace);
  if (at && props.number) return <One {...props} at={at} number={props.number} />;
  return <All {...props} hosted={hosted} />;
}

function All({ deck: { pulls }, reach, hosted, sessions, now, go }: Props & { hosted: Workspace[] }) {
  const state = pulls.read();
  const total = hosted.reduce((n, w) => n + (state[w.id]?.pulls?.length ?? 0), 0);
  const read = hosted.every((w) => state[w.id]);
  return (
    <div className="page scroll automations pulls">
      <header className="automations-head"><h2 className="title">Pull requests</h2></header>
      {!reach ? null : !reach.found ? <p className="memory-none">GitHub is reached with its own tool, gh, which is not on this machine. <Link to="https://cli.github.com">Install it</Link> and run <code>gh auth login</code> in a terminal.</p>
        : !hosted.length ? <p className="memory-none">None of the projects here comes from a GitHub that gh is signed in to. Run <code>gh auth login</code> in a terminal if one should.</p>
        : read && !total && hosted.every((w) => !state[w.id].problem) ? <p className="memory-none">No pull request is open. A task offers one when its work is ready.</p>
        : hosted.map((w) => {
          const of = state[w.id];
          if (of && !of.problem && !of.pulls?.length) return null;
          return (
            <section key={w.id} className="group" aria-label={w.name}>
              <h3><span className="cut">{w.name}</span>{of?.pulls && <span className="dim">{of.pulls.length}</span>}</h3>
              {of?.problem && <p className="bad pulls-why" role="alert">{of.problem}</p>}
              {!of ? <p className="memory-lack"><Mark status="working" label={false} /><span className="dim">Asking GitHub</span></p> : !!of.pulls?.length && (
                <ul className="sheet">
                  {ordered(of.pulls).map((p) => (
                    <li key={p.number}>
                      <button type="button" className="line" onClick={() => go({ at: "pulls", workspace: w.id, number: p.number })}>
                        <Mark status={statusOf(p)} label={false} />
                        <span className="automations-what">
                          <span className="name cut" title={p.title}>{p.title}</span>
                          <span className="dim cut">{[`#${p.number}`, taskOf(p, sessions) ? "from a task here" : p.author && `by ${by(p)}`, stands(p)].filter(Boolean).join(" · ")}</span>
                        </span>
                        <span className="automations-when">{ago(Date.parse(p.updatedAt), now)}</span>
                      </button>
                    </li>
                  ))}
                </ul>
              )}
              {of?.pulls && of.pulls.length >= MANY && <p className="dim">These are the {MANY} newest. There may be more.</p>}
            </section>
          );
        })}
    </div>
  );
}

function One({ deck: { pulls }, at, number, sessions, now, go }: Props & { at: Workspace; number: number }) {
  const of = pulls.read()[at.id];
  const listed = of?.pulls?.find((p) => p.number === number);
  // It stays on the screen once it is merged or closed.
  const [kept, keep] = useState<OpenPull | null>(null);
  const [over, end] = useState<"Merged" | "Closed" | null>(null);
  useEffect(() => { if (listed) keep(listed); }, [listed]);
  const p = listed ?? kept;
  const head = p?.headRefOid;
  const [text, tell] = useState<PullText | null>(null);
  const [diff, show] = useState<PullDiff | null>(null);
  const [problem, say] = useState<string | null>(null);
  const [asking, ask] = useState<"merge" | "close" | null>(null);
  useEffect(() => {
    if (!head) return;
    let left = false;
    const failed = (why: unknown) => { if (!left) say(messageOf(why)); };
    pulls.text(at.id, number).then((t) => { if (!left) tell(t); }, failed);
    pulls.diff(at.id, number).then((d) => { if (!left) show(d); }, failed);
    return () => { left = true; };
  }, [pulls, at.id, number, head]);
  const back = <Button className="square back" aria-label="All pull requests" title="All pull requests" onClick={() => go({ at: "pulls" })}><Icon name="left" /></Button>;
  if (!p) {
    return (
      <div className="page scroll automations pulls">
        <header className="automations-head">{back}<h2 className="title">Pull request #{number}</h2></header>
        {of && <p className={of.problem ? "bad pulls-why" : "memory-none"} role="status">{of.problem ?? `It is not open any more in ${at.name}.`}</p>}
      </div>
    );
  }
  const task = taskOf(p, sessions);
  const not = cannot(p);
  const gone = over ?? (listed ? null : "Not open any more");
  return (
    <div className="page scroll automations pulls">
      <header className="automations-head">
        {back}
        <h2 className="title cut" title={p.title}>{p.title}</h2>
        {task && <Button onClick={() => go({ at: "session", id: task.id })}>Open its task</Button>}
        <Button title="In a session, whose agent reads it" onClick={() => { addToDraft("new", askAbout(p)); go({ at: "new", workspace: at.id }); }}>Ask about it</Button>
        {!gone && <Button look="edged" aria-expanded={asking === "close"} onClick={() => ask(asking === "close" ? null : "close")}>Close</Button>}
        {!gone && <Button look="filled" disabled={!!not} title={not ?? undefined} aria-expanded={asking === "merge"} onClick={() => ask(asking === "merge" ? null : "merge")}>Merge</Button>}
      </header>
      <p className="memory-about dim">
        <Link to={p.url}>{at.name} #{p.number}</Link>{p.author && `, by ${by(p)}`}, <span className="mono pulls-branch">{p.headRefName}</span> into <span className="mono pulls-branch">{p.baseRefName}</span>, {ago(Date.parse(p.updatedAt), now)}
      </p>
      <p className="pulls-stands" role="status">
        <Mark status={gone === "Merged" ? "done" : gone ? "ended" : statusOf(p)} label={false} />
        <span>{gone ?? ((p.isDraft ? [stands(p)] : [stands(p), not]).filter(Boolean).map((s) => s![0].toUpperCase() + s!.slice(1)).join(". ").replace(/\.?$/, ".") || "Ready to be merged.")}</span>
      </p>
      {asking === "merge" && !gone && <Merge pulls={pulls} at={at} p={p} close={() => ask(null)} done={() => { ask(null); end("Merged"); }} />}
      {asking === "close" && !gone && <Close pulls={pulls} at={at} p={p} close={() => ask(null)} done={() => { ask(null); end("Closed"); }} />}
      {problem && <p className="bad pulls-why" role="alert">{problem}</p>}
      {text && (text.body.trim() ? <article className="memory-text"><Described text={text.body} /></article> : <p className="dim memory-text">It says nothing about itself.</p>)}
      {diff && <Files diff={diff} pulls={pulls} at={at.id} number={number} url={p.url} />}
    </div>
  );
}

const WAYS: Record<Way, string> = { merge: "Merge commit", squash: "Squash", rebase: "Rebase" };

function Merge({ pulls, at, p, close, done }: { pulls: Deck["pulls"]; at: Workspace; p: OpenPull; close: () => void; done: () => void }) {
  const [options, set] = useState<MergeOptions | null>(null);
  const [way, choose] = useState<Way>("merge");
  const [clear, setClear] = useState(true);
  const [busy, work] = useState(false);
  const [problem, say] = useState<string | null>(null);
  // What was looked at when this was opened is what is merged.
  const [seen] = useState(p);
  useEffect(() => {
    let left = false;
    pulls.ways(at.id).then((o) => { if (!left) { set(o); choose(o.strategies.includes(o.default) ? o.default : o.strategies[0]); } }, (why) => { if (!left) say(messageOf(why)); });
    return () => { left = true; };
  }, [pulls, at.id]);
  // A branch of somebody else's repository is not this one's to delete.
  const ours = !p.isCrossRepository && !options?.repoDeletesBranch;
  const merge = () => {
    work(true);
    say(null);
    pulls.merge(at.id, seen, way, ours && clear).then(done, (why) => { say(messageOf(why)); work(false); });
  };
  return (
    <div className="pulls-ask" role="group" aria-label="Merge it">
      {options && (options.strategies.length ? <>
        {options.strategies.length > 1 && <Choice label="How" hidden value={way} options={options.strategies.map((w) => [w, WAYS[w]] as const)} onChange={choose} />}
        {ours && <label className="pulls-clear"><input type="checkbox" checked={clear} onChange={(e) => setClear(e.target.checked)} />Delete its branch on GitHub</label>}
        {options.repoDeletesBranch && <span className="dim">GitHub deletes its branch by itself.</span>}
      </> : <span>This repository allows no way to merge.</span>)}
      <div className="actions">
        <Button look="filled" disabled={busy || !options?.strategies.length} onClick={merge}>{busy ? "Merging" : `Merge #${p.number} into ${p.baseRefName}`}</Button>
        <Button look="edged" disabled={busy} onClick={close}>Not now</Button>
        {p.checks.kind === "failed" && <span className="bad">Its checks failed.</span>}
      </div>
      {seen.headRefOid !== p.headRefOid && <p className="bad" role="alert">Something was pushed since you opened this. Look at it, then press Merge above again.</p>}
      {problem && <p className="bad" role="alert">{problem}</p>}
    </div>
  );
}

function Close({ pulls, at, p, close, done }: { pulls: Deck["pulls"]; at: Workspace; p: OpenPull; close: () => void; done: () => void }) {
  const [busy, work] = useState(false);
  const [problem, say] = useState<string | null>(null);
  return (
    <div className="pulls-ask" role="group" aria-label="Close it">
      <span>Closing leaves it unmerged and keeps its branch. It can be opened again on GitHub.</span>
      <div className="actions">
        <Button look="edged" className="danger" disabled={busy} onClick={() => { work(true); say(null); pulls.close(at.id, p).then(done, (why) => { say(messageOf(why)); work(false); }); }}>Close #{p.number}</Button>
        <Button look="edged" disabled={busy} onClick={close}>Keep it open</Button>
      </div>
      {problem && <p className="bad" role="alert">{problem}</p>}
    </div>
  );
}

/** Open to begin with: files a person reads at a glance, until there are too many. */
const SHORT = 300;
const OPEN = 8;
const HOW: Record<string, string> = { added: "new", removed: "deleted", renamed: "renamed", copied: "copied" };

function Files({ diff, pulls, at, number, url }: { diff: PullDiff; pulls: Deck["pulls"]; at: string; number: number; url: string }) {
  const { files, totalFiles } = diff;
  const [plus, minus] = [files.reduce((n, f) => n + f.additions, 0), files.reduce((n, f) => n + f.deletions, 0)];
  return (
    <section className="group" aria-label="What it changes">
      <h3><span>{totalFiles === 1 ? "1 file" : `${totalFiles} files`}</span><span className="dim">+{plus} −{minus}</span></h3>
      <ul className="pulls-files">
        {files.map((f, i) => <File key={`${diff.headRefOid} ${i}`} file={f} begin={i < OPEN && f.additions + f.deletions <= SHORT && f.status !== "removed"} whole={() => pulls.file(at, number, i)} />)}
      </ul>
      {files.length < totalFiles && <p className="dim memory-took">These are the first {files.length}. The rest is <Link to={`${url}/files`}>on GitHub</Link>.</p>}
    </section>
  );
}

function File({ file, begin, whole }: { file: PullFile; begin: boolean; whole: () => Promise<PullFile> }) {
  const [open, setOpen] = useState(begin);
  const [more, set] = useState<PullFile | null>(null);
  const [problem, say] = useState<string | null>(null);
  const [busy, work] = useState(false);
  const f = more ?? file;
  const hunks = useMemo(() => (open ? linesOf(f) : []), [open, f]);
  const slash = f.path.lastIndexOf("/") + 1;
  const fetch = () => {
    work(true);
    say(null);
    whole().then(set, (why) => say(messageOf(why))).finally(() => work(false));
  };
  const lack = f.omitted?.kind === "tooLargeUpstream" || (more && f.omitted) ? "GitHub does not show the lines of this file."
    : f.omitted?.kind === "tooLargeLocal" ? `It has ${f.omitted.lines.toLocaleString("en")} lines.` : f.omitted ? "GitHub left out the lines of this file." : null;
  return (
    <li className="sheet file">
      <div className="head">
        <button type="button" className="line" aria-expanded={open} onClick={() => setOpen(!open)}>
          <Icon name="chevron" />
          <span className="name cut" title={f.previousPath ? `${f.previousPath} → ${f.path}` : f.path}><span className="dim">{f.path.slice(0, slash)}</span>{f.path.slice(slash)}</span>
          {HOW[f.status] && <span className="dim">{HOW[f.status]}</span>}
          <span className="size"><span className="plus">+{f.additions}</span> <span className="minus">−{f.deletions}</span></span>
        </button>
      </div>
      {open && (lack ? (
        <p className="none pulls-lack">
          <span className="dim">{lack}</span>
          {!more && f.omitted?.kind !== "tooLargeUpstream" && <Button look="edged" disabled={busy} onClick={fetch}>Show them</Button>}
          <Link to={f.blobUrl}>On GitHub</Link>
          {problem && <span className="bad" role="alert">{problem}</span>}
        </p>
      ) : !hunks.length ? <p className="dim none">{f.previousPath ? `It was ${f.previousPath}.` : "There are no lines to show."}</p> : (
        <div className="lines">
          {hunks.map((h, i) => (
            <div key={i} className="hunk">
              {(i > 0 || h.within) && <p className="within mono cut">{h.within || "…"}</p>}
              {h.lines.map((l) => (
                <div key={`${l.before}:${l.after}`} className={`codeline ${l.kind}`}>
                  <span className="num" aria-hidden="true">{l.before}</span><span className="num" aria-hidden="true">{l.after}</span>
                  <span className="code">{l.text}</span>
                </div>
              ))}
            </div>
          ))}
        </div>
      ))}
    </li>
  );
}
