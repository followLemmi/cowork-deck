/** An issue before it is one: in which project, of which type, and all that type asks for. */
import { useEffect, useMemo, useRef, useState } from "react";
import type { Deck } from "./deck";
import { FieldRows, missing } from "./FieldInput";
import { messageOf } from "./host";
import { givenOf, isEmpty, kept, sortedFields, type FieldValue, type IssueType, type JiraField } from "./jira-fields";
import { isHub, shortKey, trackerOf } from "./github";
import type { JiraAccount, JiraProject } from "./model";
import { Button, Icon } from "./parts";

const LAST = "cowork.jira.made";
/** As many projects as are given at once. Past that they are looked for by name. */
const OFFERED = 50;
/** The type that was made last in each project, and the project. */
interface Last { project?: string; types?: Record<string, string> }
function lastOf(): Last {
  try {
    return JSON.parse(localStorage.getItem(LAST) ?? "{}") as Last;
  } catch {
    return {};
  }
}

/** What it begins with. */
export interface Seed {
  /** None where every project is looked at. */
  project?: string;
  /** What that is called. */
  name?: string;
  parent?: { key: string; title: string; kind: string };
  sprint?: { id: number; name: string } | null;
}

export function JiraNew({ deck, account, seed, close, made }: {
  deck: Deck;
  account: JiraAccount;
  seed: Seed;
  close: () => void;
  made: (key: string, astray?: string) => void;
}) {
  const last = useRef(lastOf());
  const [project, go] = useState(seed.project ?? last.current.project ?? "");
  const tracker = trackerOf(account.id);
  const [offered, offer] = useState<JiraProject[]>([]);
  /** There are more than are given at once, so they are looked for by name. */
  const [many, count] = useState(false);
  const [named, name] = useState("");
  const [types, setTypes] = useState<IssueType[] | null>(null);
  const [type, choose] = useState("");
  const [form, setForm] = useState<JiraField[] | null>(null);
  const [values, fill] = useState<Record<string, FieldValue>>({});
  const [touched, touch] = useState(false);
  const [more, unfold] = useState(false);
  const [busy, setBusy] = useState(false);
  const [problem, say] = useState<string | null>(null);
  const was = useRef<JiraField[]>([]);

  useEffect(() => {
    let left = false;
    const words = named.trim();
    const wait = setTimeout(() => {
      deck.jiraProjects(account.id, words).then((all) => { if (!left) { offer(all); if (!words) count(all.length >= OFFERED || isHub(account.id)); } }, () => {});
    }, words ? 300 : 0);
    return () => { left = true; clearTimeout(wait); };
  }, [deck, account.id, named]);

  useEffect(() => {
    setTypes(null);
    setForm(null);
    choose("");
    say(null);
    if (!project) return;
    let left = false;
    deck.jiraTypes(account.id, project).then((all) => {
      if (left) return;
      // A part is a level below what it is a part of, where that is known.
      const above = seed.parent && all.find((t) => t.name === seed.parent!.kind)?.level;
      const parts = above === undefined ? [] : all.filter((t) => t.level === above - 1);
      const some = parts.length ? parts : all.filter((t) => (seed.parent ? above === undefined || t.level <= above : !t.subtask));
      setTypes(some);
      const before = last.current.types?.[project];
      choose((some.find((t) => t.name === before) ?? some.find((t) => t.name.toLowerCase() === "task") ?? some[0])?.id ?? "");
      if (!some.length) say("You may not create issues in this project.");
    }, (why) => { if (!left) say(messageOf(why)); });
    return () => { left = true; };
  }, [deck, account.id, project, seed.parent]);

  useEffect(() => {
    if (!type) return;
    let left = false;
    say(null);
    deck.jiraForm(account.id, project, type).then((all) => {
      if (left) return;
      setForm(all);
      fill((now) => {
        const next = kept(now, was.current, all);
        for (const f of all) if (!(f.id in next) && !isEmpty(f.value)) next[f.id] = f.value!;
        const up = all.find((f) => f.id === "parent") ?? all.find((f) => f.kind === "epic");
        if (seed.parent && up && !(up.id in next)) next[up.id] = { id: seed.parent.key, name: seed.parent.title };
        const run = all.find((f) => f.kind === "sprint");
        if (seed.sprint && run && project === seed.project && !(run.id in next)) next[run.id] = { id: String(seed.sprint.id), name: seed.sprint.name };
        return next;
      });
      was.current = all;
    }, (why) => { if (!left) say(messageOf(why)); });
    return () => { left = true; };
  }, [deck, account.id, project, type, seed]);

  const { main, more: rest } = useMemo(() => sortedFields(form ?? []), [form]);
  const set = (id: string, to: FieldValue) => { touch(true); fill((now) => ({ ...now, [id]: to })); };
  const make = async () => {
    const lacks = missing(form!, values);
    if (lacks) return say(`${tracker} wants this too: ${lacks}.`);
    setBusy(true);
    say(null);
    try {
      const given = form!.filter((f) => f.kind !== "other" && !isEmpty(values[f.id])).map((f) => givenOf(f, values[f.id]));
      // The form of a type may not have it, and it goes there all the same.
      const run = project === seed.project && !form!.some((f) => f.kind === "sprint") ? seed.sprint?.id : undefined;
      const { key, astray } = await deck.makeJira(account.id, project, type, given, run);
      localStorage.setItem(LAST, JSON.stringify({ project, types: { ...last.current.types, [project]: types!.find((t) => t.id === type)!.name } }));
      made(key, astray);
    } catch (why) {
      say(messageOf(why));
      setBusy(false);
    }
  };
  const whose = { deck, account, project, of: project };
  return (
    <section className="jira-issue scroll" aria-label="New issue" onKeyDown={(e) => { if (e.key === "Escape" && !touched) close(); }}>
      <header><Button className="back" onClick={close}><Icon name="chevron" />Back</Button></header>
      <h2 className="title">{seed.parent ? `New part of ${shortKey(seed.parent.key) || seed.parent.title}` : "New issue"}</h2>
      <form className="jira-new" onSubmit={(e) => { e.preventDefault(); if (form && !busy) void make(); }}>
        <div className="jira-where">
          {many && <input className="field" aria-label="Find the project" placeholder="Find a project" value={named} onChange={(e) => name(e.target.value)} />}
          <span className="jira-pick" data-set>
            <select aria-label="Project of the issue" value={project} disabled={busy} onChange={(e) => go(e.target.value)}>
              {!offered.some((p) => p.key === project) && <option value={project}>{(project === seed.project && seed.name) || project || "Choose a project"}</option>}
              {offered.map((p) => <option key={p.key} value={p.key}>{p.name}</option>)}
            </select>
            <Icon name="chevron" />
          </span>
          <span className="jira-pick" data-set>
            <select aria-label="Type of the issue" value={type} disabled={busy || !types?.length} onChange={(e) => choose(e.target.value)}>{types?.map((t) => <option key={t.id} value={t.id}>{t.name}</option>)}</select>
            <Icon name="chevron" />
          </span>
        </div>
        {!form && !problem && <p className="dim" role="status">{project ? `Asking ${tracker} what it takes.` : "Choose where it belongs."}</p>}
        {form && (
          <>
            <div className="jira-fields-of"><FieldRows whose={whose} fields={main} values={values} set={set} disabled={busy} /></div>
            {rest.length > 0 && <Button className="start" aria-expanded={more} onClick={() => unfold(!more)}>{more ? "Fewer fields" : `More fields (${rest.length})`}</Button>}
            {more && <div className="jira-fields-of"><FieldRows whose={whose} fields={rest} values={values} set={set} disabled={busy} /></div>}
          </>
        )}
        {problem && <p className="bad" role="alert">{problem}</p>}
        <Button look="filled" type="submit" disabled={busy || !form}>{busy ? "Creating" : "Create"}</Button>
      </form>
    </section>
  );
}
