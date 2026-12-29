/** Everything that is kept of what was done, across the projects: looked through, found by
 *  what it says, read, put right and added to by hand. */
import { useEffect, useMemo, useRef, useState, useSyncExternalStore, type FormEvent, type ReactNode } from "react";
import type { Place } from "./App";
import type { Deck } from "./deck";
import { messageOf } from "./host";
import { Markdown } from "./Markdown";
import { apart, bodyOf, dayOf, factsIn, hasSummary, lacks, lessonsIn, listed, nameOf, passage, progress, shelves, titleOf, took, type Hit, type Job, type Kept, type Room, type Shelf } from "./memory";
import type { Workspace } from "./model";
import { COST } from "./Note";
import { Button, Choice, Icon, Mark } from "./parts";

interface Props {
  deck: Deck;
  file?: string;
  workspaces: Workspace[];
  now: number;
  go: (to: Place) => void;
}

/** As many notes of a project as are shown before one asks for more. */
const SOME = 6;

export function MemoryPage(props: Props) {
  const { deck: { memory }, file } = props;
  // Here rather than on each page, so that going from a note to the list reads nothing again.
  useSyncExternalStore(memory.watch, memory.read);
  if (file === "new") return <New {...props} />;
  if (file === "rooms") return <Rooms {...props} />;
  if (file) return <One {...props} file={file} />;
  return <All {...props} />;
}

function Head({ title, go, children }: { title: string; go?: (to: Place) => void; children?: ReactNode }) {
  return (
    <header className="automations-head">
      {go && <Button className="square to-all" aria-label="All of the memory" title="All of the memory" onClick={() => go({ at: "memory" })}><Icon name="left" /></Button>}
      <h2 className="title cut" title={title}>{title}</h2>
      {children}
    </header>
  );
}

function All({ deck: { memory }, workspaces, now, go }: Props) {
  const { notes, jobs, index, fetching, problem } = memory.read();
  const [query, type] = useState("");
  const [found, set] = useState<{ query: string; hits: Hit[] | null; why?: string } | null>(null);
  const lack = lacks(index);
  const words = query.trim().toLowerCase();
  const sifted = useMemo(() => (notes ?? []).filter((n) => !words || nameOf(n).toLowerCase().includes(words)), [notes, words]);
  const groups = useMemo(() => shelves(sifted, workspaces), [sifted, workspaces]);
  if (!notes) return <div className="page scroll">{problem && <p className="bad" role="alert">{problem}</p>}</div>;

  const find = (e: FormEvent) => {
    e.preventDefault();
    const asked = query.trim();
    if (!asked || lack) return;
    set({ query: asked, hits: null });
    memory.find(asked).then((hits) => set((was) => (was?.query === asked ? { query: asked, hits } : was)),
      (why) => set((was) => (was?.query === asked ? { query: asked, hits: [], why: messageOf(why) } : was)));
  };
  const change = (to: string) => { type(to); if (!to.trim()) set(null); };
  const open = (n: Kept) => go({ at: "memory", file: n.file });
  const busy = fetching?.phase === "fetching" || fetching?.phase === "verifying";
  const owed = jobs.filter((j) => j.state !== "done").reverse();
  return (
    <div className="page scroll automations memory">
      <Head title="Memory">
        <Button onClick={() => go({ at: "memory", file: "rooms" })}>Rooms</Button>
        <Button look="edged" onClick={() => go({ at: "memory", file: "new" })}>Write it down</Button>
      </Head>
      {problem && <p className="bad" role="alert">{problem}</p>}
      {notes.length > 0 && (
        <form className="memory-seek" role="search" onSubmit={find}>
          <input className="field" type="search" aria-label="Search the memory" placeholder={lack ? "A word of a title" : "A word of a title, or a question"} value={query}
            onChange={(e) => change(e.target.value)} onFocus={() => { if (!lack) memory.warm(); }} />
          {!lack && <Button look="edged" type="submit" disabled={!words}>Search inside</Button>}
        </form>
      )}
      {(busy || fetching?.phase === "failed" || (lack && notes.length > 0)) && (
        <div className="memory-lack" role="status">
          {busy && <Mark status="working" label={false} />}
          <span className={fetching?.phase === "failed" ? "bad" : "dim"}>{busy || fetching?.phase === "failed" ? progress(fetching!) : lack!.why}</span>
          {busy && fetching!.total > 0 && <progress aria-label="Download of the search model" max={fetching!.total} value={fetching!.got} />}
          {!busy && lack?.fetch && <Button look="edged" onClick={() => void memory.fetch()}>{fetching?.phase === "failed" ? "Try again" : lack.fetch}</Button>}
        </div>
      )}
      {owed.length > 0 && <Owed jobs={owed} memory={memory} />}
      {found && <Found found={found} notes={notes} workspaces={workspaces} now={now} open={open} />}
      {!notes.length ? (
        <p className="memory-none">Nothing is written down yet. A finished task offers to leave a note here, of what was done and decided, and agents look here before they begin. You can write something down yourself, too.</p>
      ) : !sifted.length ? !found && (
        <p className="memory-none">No title has “{query.trim()}” in it.</p>
      ) : groups.map((g) => <Group key={g.id} shelf={g} whole={!!words} now={now} open={open} />)}
      {took(jobs) && <p className="dim memory-took">{took(jobs)}</p>}
    </div>
  );
}

function Row({ note, now, open, under, sub }: { note: Kept; now: number; open: (n: Kept) => void; under?: string; sub?: string }) {
  return (
    <li>
      <button type="button" className="line" onClick={() => open(note)}>
        <Icon name={note.kind === "facts" ? "pin" : note.kind === "diary" ? "star" : "file"} />
        <span className="automations-what">
          <span className="name cut" title={nameOf(note)}>{nameOf(note)}</span>
          {under && <span className="memory-passage">{under}</span>}
        </span>
        {sub && <span className="memory-of dim cut">{sub}</span>}
        <span className="automations-when">{dayOf(note.when, now)}</span>
      </button>
    </li>
  );
}

function Group({ shelf, whole, now, open }: { shelf: Shelf; whole: boolean; now: number; open: (n: Kept) => void }) {
  const [all, show] = useState(false);
  const shown = all || whole ? shelf.notes : shelf.notes.slice(0, SOME);
  return (
    <section className="group" aria-label={shelf.name}>
      <h3><span className="cut">{shelf.name}</span><span className="dim">{shelf.notes.length}</span></h3>
      <ul className="sheet">
        {shown.map((n) => <Row key={n.file} note={n} now={now} open={open} />)}
        {shown.length < shelf.notes.length && <li><button type="button" className="line dim" onClick={() => show(true)}>Show all {shelf.notes.length}</button></li>}
      </ul>
    </section>
  );
}

function Found({ found, notes, workspaces, now, open }: { found: { query: string; hits: Hit[] | null; why?: string }; notes: Kept[]; workspaces: Workspace[]; now: number; open: (n: Kept) => void }) {
  // A note can be found by more than one of its passages, and the first is the closest.
  const hits = found.hits?.filter((h, i, all) => all.findIndex((o) => o.file === h.file) === i);
  return (
    <section className="group" aria-label="Found inside">
      <h3><span className="cut">Closest to “{found.query}”</span></h3>
      {!hits ? <p className="memory-lack" role="status"><Mark status="working" label={false} /><span className="dim">Looking</span></p>
        : found.why ? <p className="bad" role="alert">{found.why}</p>
        : !hits.length ? <p className="dim">Nothing says anything like it.</p>
        : <ul className="sheet">{hits.map((h) => {
          const note = listed(h, notes);
          return <Row key={h.file} note={note} now={now} open={open} under={passage(h.text)} sub={note.kind === "diary" ? undefined : workspaces.find((w) => w.id === h.scope)?.name} />;
        })}</ul>}
    </section>
  );
}

/** Notes that are being written, and those that were not. */
function Owed({ jobs, memory }: { jobs: Job[]; memory: Deck["memory"] }) {
  const [problem, say] = useState<string | null>(null);
  return (
    <section className="group" aria-label="Not written yet">
      <h3><span>Not written yet</span><span className="dim">{jobs.length}</span></h3>
      <ul className="sheet">
        {jobs.map((j) => (
          <li key={j.jobId} className="memory-owed">
            <Mark status={j.state === "failed" ? "failed" : "working"} label={false} />
            <span className="automations-what">
              <span className="name cut">{j.sessionName ?? "A session"}</span>
              <span className="dim memory-why">{j.state === "failed" ? j.lastError ?? "It was not written." : j.state === "running" ? "Being written" : "Waits for its turn"}</span>
            </span>
            {j.state === "failed" && <Button look="edged" title={COST} aria-label={`Try again to write ${j.sessionName ?? "the note"}`} onClick={() => { say(null); memory.again(j.jobId).catch((why) => say(messageOf(why))); }}>Try again</Button>}
          </li>
        ))}
      </ul>
      {problem && <p className="bad" role="alert">{problem}</p>}
    </section>
  );
}

function One({ deck: { memory }, file, workspaces, now, go }: Props & { file: string }) {
  const { notes } = memory.read();
  const note = notes?.find((n) => n.file === file);
  const kind = note?.kind ?? (file.startsWith("Diaries/") ? "diary" : file.endsWith("/Facts.md") ? "facts" : "session");
  const [text, set] = useState<string | null>(null);
  const [draft, edit] = useState<string | null>(null);
  const [problem, say] = useState<string | null>(null);
  const stamp = note?.mtime;
  // One that is being edited is not changed under the person's hands.
  useEffect(() => {
    let left = false;
    memory.open(file).then((t) => { if (!left) { set(t); say(null); } }, (why) => { if (!left) say(messageOf(why)); });
    return () => { left = true; };
  }, [memory, file, stamp]);
  const [front, body] = apart(text ?? "");
  const project = workspaces.find((w) => w.id === file.split("/")[0]);
  const title = note ? nameOf(note) : titleOf(file);
  const about = [kind === "diary" ? "For every project" : project?.name ?? "A project that is gone", note && dayOf(note.when, now)].filter(Boolean).join(", ");
  const save = async () => {
    if (!hasSummary(draft!)) return say("Keep the heading “## TL;DR”. It is what a search reads first, and without it the note is not found.");
    try {
      await memory.save(file, front + draft!.trimEnd() + "\n");
      set(front + draft!.trimEnd() + "\n");
      edit(null);
      say(null);
      void memory.refresh();
    } catch (why) {
      say(messageOf(why));
    }
  };
  return (
    <div className="page scroll recipe automations memory">
      <Head title={title} go={go}>
        {text !== null && draft === null && (kind === "session" || kind === "other") && <Button look="edged" onClick={() => edit(body)}>Edit</Button>}
      </Head>
      <p className="dim memory-about">{about}</p>
      {problem && <p className="bad" role="alert">{problem}</p>}
      {text === null ? null : draft !== null ? (
        <form onSubmit={(e) => { e.preventDefault(); void save(); }}>
          <textarea className="mono memory-edit" aria-label="The note" autoFocus rows={Math.min(30, Math.max(12, draft.split("\n").length + 2))} value={draft} onChange={(e) => edit(e.target.value)} />
          <div className="actions">
            <Button look="filled" type="submit" disabled={draft === body}>Save</Button>
            <Button look="edged" onClick={() => { edit(null); say(null); }}>{draft === body ? "Close" : "Leave it as it was"}</Button>
          </div>
        </form>
      ) : kind === "facts" ? <Facts text={body} memory={memory} project={file.split("/")[0]} now={now} />
        : kind === "diary" ? <Lessons text={body} now={now} />
        : <article className="memory-text"><Markdown text={bodyOf(body)} /></article>}
    </div>
  );
}

function Facts({ text, memory, project, now }: { text: string; memory: Deck["memory"]; project: string; now: number }) {
  const { facts, rest } = factsIn(text);
  const [on, turn] = useState<string | null>(null);
  const [draft, type] = useState("");
  const [more, add] = useState("");
  const [problem, say] = useState<string | null>(null);
  const [stand, gone] = [facts.filter((f) => !f.until), facts.filter((f) => f.until)];
  const attempt = (done: Promise<unknown>, then: () => void) => {
    say(null);
    done.then(then, (why) => say(messageOf(why)));
  };
  return (
    <>
      <ul className="sheet memory-facts">
        {stand.map((f, i) => (
          <li key={`${f.text} ${i}`}>
            {on === f.text ? (
              <form className="memory-fact" onSubmit={(e) => { e.preventDefault(); attempt(memory.replaceFact(project, f.text, draft.trim()), () => turn(null)); }}>
                <input className="field" autoFocus aria-label="What is true now" value={draft} onChange={(e) => type(e.target.value)} />
                <Button look="filled" type="submit" disabled={!draft.trim() || draft.trim() === f.text}>Replace</Button>
                <Button onClick={() => turn(null)}>Cancel</Button>
              </form>
            ) : (
              <div className="memory-fact">
                <span>{f.text}</span>
                <span className="dim">{dayOf(f.date, now)}</span>
                <Button aria-label={`Replace: ${f.text}`} onClick={() => { turn(f.text); type(f.text); }}>Replace</Button>
              </div>
            )}
          </li>
        ))}
        <li>
          <form className="memory-fact" onSubmit={(e) => { e.preventDefault(); attempt(memory.addFact(project, more.trim()), () => add("")); }}>
            <input className="field" aria-label="Another fact" placeholder="Something that will still be true next month" value={more} onChange={(e) => add(e.target.value)} />
            <Button look="edged" type="submit" disabled={!more.trim()}>Add</Button>
          </form>
        </li>
      </ul>
      {problem && <p className="bad" role="alert">{problem}</p>}
      {rest && <article className="memory-text"><Markdown text={rest} /></article>}
      {gone.length > 0 && (
        <section className="group" aria-label="No longer true">
          <h3><span>No longer true</span><span className="dim">{gone.length}</span></h3>
          <ul className="sheet">
            {gone.map((f, i) => <li key={i} className="memory-fact"><span className="dim">{f.text}</span><span className="dim">until {dayOf(f.until!, now)}</span></li>)}
          </ul>
        </section>
      )}
    </>
  );
}

function Lessons({ text, now }: { text: string; now: number }) {
  const { lessons, rest } = lessonsIn(text);
  return (
    <>
      <ul className="sheet memory-facts">
        {lessons.map((l, i) => (
          <li key={i} className="memory-lesson">
            <p>{l.what}</p>
            {l.avoid && <p className="memory-avoid">{l.avoid}</p>}
            <p className="dim">{[l.project, l.category, l.severity === "high" ? "costly" : "", dayOf(l.date, now)].filter(Boolean).join(" · ")}</p>
          </li>
        ))}
      </ul>
      {rest && <article className="memory-text"><Markdown text={rest} /></article>}
    </>
  );
}

const KINDS = [["note", "Note"], ["fact", "Fact"], ["lesson", "Lesson"]] as const;
const ABOUT = {
  note: "What was done or decided, and why. It belongs to one project.",
  fact: "One thing that will still be true next month: a decision, a limit, where something is.",
  lesson: "A mistake worth not making again, in any project.",
};

function New({ deck: { memory }, workspaces, go }: Props) {
  const [kind, turn] = useState<"note" | "fact" | "lesson">("note");
  const [project, choose] = useState(workspaces[0]?.id ?? "");
  const [rooms, list] = useState<Room[] | null>(null);
  const [room, pick] = useState("");
  const [title, name] = useState("");
  const [tldr, sum] = useState("");
  const [more, add] = useState("");
  const [cost, weigh] = useState<"low" | "medium" | "high">("medium");
  const [problem, say] = useState<string | null>(null);
  const [busy, set] = useState(false);
  useEffect(() => {
    if (kind === "lesson" && !rooms) memory.rooms().then((all) => { list(all); pick(all[0]?.name ?? ""); }, (why) => say(messageOf(why)));
  }, [kind, rooms, memory]);
  const at = workspaces.find((w) => w.id === project);
  const ready = kind === "note" ? !!(project && title.trim() && tldr.trim()) : kind === "fact" ? !!(project && tldr.trim()) : !!(room && tldr.trim());
  const write = async (): Promise<string | undefined> => {
    if (kind === "note") return memory.write(project, title.trim(), tldr, more);
    if (kind === "fact") { await memory.addFact(project, tldr.trim()); return `${project}/Facts.md`; }
    await memory.addLesson(room, at?.name ?? "", cost, "by hand", tldr.trim(), more.trim());
    return undefined;
  };
  const save = () => {
    set(true);
    say(null);
    write().then((file) => go({ at: "memory", file }), (why) => { say(messageOf(why)); set(false); });
  };
  return (
    <div className="page scroll recipe automations memory">
      <Head title="Write it down" go={go} />
      <form onSubmit={(e) => { e.preventDefault(); if (ready && !busy) save(); }}>
        <div className="part">
          <Choice label="What it is" hidden value={kind} options={KINDS} onChange={(to) => { turn(to); say(null); }} />
          <span className="dim">{ABOUT[kind]}</span>
        </div>
        <label className="part">
          <span className="name">{kind === "lesson" ? "Where it was learned" : "Project"}</span>
          <span className="pick">
            <select value={project} onChange={(e) => choose(e.target.value)}>{workspaces.map((w) => <option key={w.id} value={w.id}>{w.name}</option>)}</select>
            <Icon name="chevron" />
          </span>
        </label>
        {kind === "lesson" && (rooms?.length === 0 ? <p className="dim">There is no room to put it in. <Button look="edged" onClick={() => go({ at: "memory", file: "rooms" })}>Make one</Button></p> : (
          <label className="part">
            <span className="name">Room</span>
            <span className="pick">
              <select value={room} onChange={(e) => pick(e.target.value)}>{rooms?.map((r) => <option key={r.name} value={r.name}>{r.name}</option>)}</select>
              <Icon name="chevron" />
            </span>
            <span className="dim">{rooms?.find((r) => r.name === room)?.description}</span>
          </label>
        ))}
        {kind === "note" && <label className="part"><span className="name">Title</span><input className="field" value={title} onChange={(e) => name(e.target.value)} /></label>}
        <label className="part">
          <span className="name">{kind === "note" ? "In short" : kind === "fact" ? "What is true" : "What happened"}</span>
          {kind === "note" && <span className="dim">A few lines. This is what a search reads first.</span>}
          {kind === "fact" ? <input className="field" value={tldr} onChange={(e) => sum(e.target.value.replace(/\n/g, " "))} /> : <textarea rows={kind === "note" ? 4 : 3} value={tldr} onChange={(e) => sum(e.target.value)} />}
        </label>
        {kind !== "fact" && <label className="part"><span className="name">{kind === "note" ? "The rest" : "How to avoid it"}</span><textarea rows={kind === "note" ? 9 : 3} value={more} onChange={(e) => add(e.target.value)} /></label>}
        {kind === "lesson" && <div className="part"><span className="name">What it cost</span><Choice label="What it cost" hidden value={cost} options={[["low", "Little"], ["medium", "Some"], ["high", "A lot"]]} onChange={weigh} /></div>}
        <div className="actions">
          <Button look="filled" type="submit" disabled={!ready || busy}>Save</Button>
          {problem && <span className="bad" role="alert">{problem}</span>}
        </div>
      </form>
    </div>
  );
}

function Rooms({ deck: { memory }, go }: Props) {
  const [rooms, set] = useState<Room[] | null>(null);
  const [on, turn] = useState<string | null>(null);
  const [problem, say] = useState<string | null>(null);
  const read = () => memory.rooms().then(set, (why) => say(messageOf(why)));
  useEffect(() => void read(), [memory]);
  const attempt = async (does: () => Promise<unknown>) => {
    say(null);
    try { await does(); turn(null); await read(); } catch (why) { say(messageOf(why)); }
  };
  return (
    <div className="page scroll recipe automations memory">
      <Head title="Rooms for lessons" go={go}>{on !== "" && <Button look="edged" onClick={() => turn("")}>New room</Button>}</Head>
      <p className="lead">A lesson goes to the room whose description fits it. Whoever writes a note is told of all of them.</p>
      {problem && <p className="bad" role="alert">{problem}</p>}
      <ul className="sheet memory-facts">
        {on === "" && <li><EditRoom room={{ name: "", description: "" }} save={(r) => void attempt(() => memory.saveRoom(r.name, r.description))} close={() => turn(null)} /></li>}
        {rooms?.map((r) => (
          <li key={r.name}>
            {on === r.name ? (
              <EditRoom room={r} close={() => turn(null)} remove={() => void attempt(() => memory.closeRoom(r.name))}
                save={(to) => void attempt(async () => memory.saveRoom(to.name === r.name ? r.name : await memory.renameRoom(r.name, to.name), to.description))} />
            ) : (
              <div className="memory-fact">
                <span className="automations-what"><span className="name">{r.name}</span><span className="dim memory-why">{r.description}</span></span>
                <Button aria-label={`Change ${r.name}`} onClick={() => turn(r.name)}>Change</Button>
              </div>
            )}
          </li>
        ))}
        {rooms?.length === 0 && on !== "" && <li className="memory-fact dim">There are none, so no lessons are kept.</li>}
      </ul>
    </div>
  );
}

function EditRoom({ room, save, close, remove }: { room: Room; save: (to: Room) => void; close: () => void; remove?: () => void }) {
  const [name, call] = useState(room.name);
  const [description, say] = useState(room.description);
  const [sure, ask] = useState(false);
  const first = useRef<HTMLInputElement>(null);
  useEffect(() => first.current?.focus(), []);
  return (
    <form className="memory-room" onSubmit={(e) => { e.preventDefault(); save({ name: name.trim(), description: description.trim() }); }}>
      <input ref={first} className="field" aria-label="Name" placeholder="Name" value={name} onChange={(e) => call(e.target.value)} />
      <textarea rows={2} aria-label="What belongs there" placeholder="What belongs there" value={description} onChange={(e) => say(e.target.value)} />
      <div className="actions">
        <Button look="filled" type="submit" disabled={!name.trim() || !description.trim() || (name.trim() === room.name && description.trim() === room.description)}>Save</Button>
        <Button look="edged" onClick={close}>Cancel</Button>
        {remove && (sure ? <Button look="edged" className="danger" onClick={remove}>Close {room.name}, keep its lessons</Button> : <Button onClick={() => ask(true)}>Close this room</Button>)}
      </div>
    </form>
  );
}
