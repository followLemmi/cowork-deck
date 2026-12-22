/** One file of a task's copy, edited by hand while its agent may be at work in the same
 *  one. The other half is `work::files` in the core, which puts both changes together
 *  where it can and writes nothing where it cannot. */
import { useEffect, useState, type KeyboardEvent } from "react";
import type { Deck } from "./deck";
import { messageOf } from "./host";
import { Button, Icon } from "./parts";

/** What is not saved yet stays, whatever is looked at in the meantime. By task, then by path. */
const drafts = new Map<string, Map<string, { text: string; from: string }>>();
export const unsaved = (task: string): string[] => [...(drafts.get(task)?.keys() ?? [])];

function keepDraft(task: string, path: string, draft: { text: string; from: string } | null) {
  const mine = drafts.get(task) ?? new Map();
  if (draft && draft.text !== draft.from) mine.set(path, draft);
  else mine.delete(path);
  drafts.set(task, mine);
}

export function EditFile({ deck, task, path, close }: { deck: Deck; task: string; path: string; close: () => void }) {
  const [draft, setDraft] = useState(() => drafts.get(task)?.get(path) ?? null);
  /** What is in the file, where it is not what this began with and both cannot be kept. */
  const [theirs, setTheirs] = useState<string | null>(null);
  const [said, say] = useState<{ text: string; bad: boolean } | null>(null);
  const [saving, setSaving] = useState(false);
  useEffect(() => {
    if (draft) return;
    let left = false;
    deck.readFile(task, path).then(
      (text) => { if (!left) setDraft({ text, from: text }); },
      (why) => { if (!left) say({ text: messageOf(why), bad: true }); },
    );
    return () => { left = true; };
    // Only once: from then on it is the person's.
  }, [deck, task, path]);

  const hold = (to: { text: string; from: string }) => { keepDraft(task, path, to); setDraft(to); };
  const changed = !!draft && draft.text !== draft.from;
  const save = async (over: string | null = null) => {
    if (!draft || saving || (!changed && over === null)) return;
    setSaving(true);
    say(null);
    try {
      const w = await deck.writeFile(task, path, draft.text, over ?? draft.from);
      if (w.saved) {
        hold({ text: w.text, from: w.text });
        setTheirs(null);
        say({ text: w.merged ? "Saved. It was changed meanwhile, in other lines, and that is in it too." : "Saved.", bad: false });
      } else {
        setTheirs(w.text);
      }
    } catch (why) {
      say({ text: messageOf(why), bad: true });
    } finally {
      setSaving(false);
    }
  };
  const key = (e: KeyboardEvent) => {
    // The key's place, since another layout has another letter on it.
    if (e.code !== "KeyS" || !(e.ctrlKey || e.metaKey) || e.shiftKey || e.altKey) return;
    e.preventDefault();
    void save();
  };
  const slash = path.lastIndexOf("/") + 1;
  return (
    <div className="page scroll changes" onKeyDown={key}>
      <section className="sheet file edit" aria-label={`Edit ${path}`}>
        <header className="head">
          <span className="name cut" title={path}><span className="dim">{path.slice(0, slash)}</span>{path.slice(slash)}</span>
          {said && <span className={said.bad ? "bad" : "dim"} role={said.bad ? "alert" : "status"}>{said.text}</span>}
          <Button look="filled" disabled={!changed || saving || theirs !== null} onClick={() => void save()}>Save</Button>
          {changed && <Button look="edged" disabled={saving} onClick={() => { keepDraft(task, path, null); close(); }}>Discard</Button>}
          <Button look="edged" title={changed ? "What is not saved is kept" : undefined} onClick={close}>Back</Button>
        </header>
        {theirs !== null && (
          <div className="both" role="alert">
            <p>This file was changed in the same lines since you opened it, probably by the agent. Yours is not saved.</p>
            <details>
              <summary><Icon name="chevron" />See what is in the file now</summary>
              <pre>{theirs}</pre>
            </details>
            <div className="go">
              <Button look="edged" onClick={() => { hold({ text: theirs, from: theirs }); setTheirs(null); }}>Take that and drop mine</Button>
              <Button look="edged" disabled={saving} onClick={() => void save(theirs)}>Save mine over it</Button>
            </div>
          </div>
        )}
        {draft && (
          <textarea className="mono" aria-label={path} autoFocus spellCheck={false} autoCapitalize="off" autoCorrect="off" wrap="off"
            readOnly={saving} value={draft.text} onChange={(e) => { say(null); hold({ ...draft, text: e.target.value }); }} />
        )}
      </section>
    </div>
  );
}

/** How many names are offered at once. */
const OFFERED = 8;

/** The names with every word of `sought` in them, those with it in the last part first. */
export function found(files: string[], sought: string): string[] {
  const words = sought.toLowerCase().split(/\s+/).filter(Boolean);
  if (words.length === 0) return [];
  const all = files.filter((f) => words.every((w) => f.toLowerCase().includes(w)));
  const near = (f: string) => (f.slice(f.lastIndexOf("/") + 1).toLowerCase().includes(words[words.length - 1]) ? 0 : 1);
  return all.map((f) => [near(f), f] as const).sort((a, b) => a[0] - b[0] || a[1].length - b[1].length).slice(0, OFFERED).map(([, f]) => f);
}

/** Opening a file the task has not changed, by a part of its name. */
export function OpenFile({ deck, task, open }: { deck: Deck; task: string; open: (path: string) => void }) {
  const [files, setFiles] = useState<string[] | null>(null);
  const [sought, seek] = useState<string | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  if (sought === null) {
    return <Button look="edged" onClick={() => {
      seek("");
      setProblem(null);
      deck.listFiles(task).then(setFiles, (why) => setProblem(messageOf(why)));
    }}>Open a file</Button>;
  }
  const names = found(files ?? [], sought);
  const key = (e: KeyboardEvent) => {
    if (e.key === "Escape") seek(null);
    if (e.key === "Enter" && !e.nativeEvent.isComposing && names[0]) { e.preventDefault(); open(names[0]); }
  };
  return (
    <div className="seek" onKeyDown={key}>
      <div className="go">
        <input className="field" autoFocus aria-label="File to open" placeholder="A part of its name" spellCheck={false} value={sought} onChange={(e) => seek(e.target.value)} />
        <Button look="edged" onClick={() => seek(null)}>Cancel</Button>
      </div>
      {problem ? <p className="bad" role="alert">{problem}</p>
        : sought.trim() && files && names.length === 0 ? <p className="dim">No file is called that.</p>
        : names.length > 0 && (
          <ul className="sheet">
            {names.map((n) => <li key={n}><button type="button" className="line" onClick={() => open(n)}><span className="name cut">{n}</span></button></li>)}
          </ul>
        )}
    </div>
  );
}
