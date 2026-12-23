/** One field of an issue, filled in. */
import { useEffect, useId, useState, type ReactNode } from "react";
import type { Deck } from "./deck";
import { Drop } from "./Drop";
import { Face } from "./Face";
import { messageOf } from "./host";
import { issueIn } from "./github";
import { isEmpty, localTime, sayField, type Chosen, type FieldValue, type JiraField } from "./jira-fields";
import { Button } from "./parts";

/** Whose fields these are, for what is looked for on the site. `of` is the issue, or
 *  the project of one that is not made yet. */
export interface Whose { deck: Deck; account: { id: string; name: string }; project: string; of: string }

export function FieldInput({ whose, field, value, change, settle, plain, said, disabled }: {
  whose: Whose;
  field: JiraField;
  value: FieldValue;
  change: (to: FieldValue) => void;
  /** Told what is there once the person is done with it. */
  settle?: (to: FieldValue) => void;
  plain?: boolean;
  /** What its button says in the place of what is there. */
  said?: string;
  disabled?: boolean;
}) {
  const { deck, account, project, of } = whose;
  const { kind, name } = field;
  const same = { label: name, plain, disabled };
  const one = (offer: Offer, faces?: boolean) => (
    <PickOne {...same} deck={deck} value={value as Chosen | null} said={said ?? sayField(kind, value)} offer={offer} faces={faces} clear={!field.required} set={(v) => { change(v); settle?.(v); }} />
  );
  const several = (value: Chosen[], offer: Offer, set: (to: Chosen[]) => FieldValue, more?: { faces?: boolean; anew?: boolean }) => (
    <PickMany {...same} {...more} deck={deck} value={value} offer={offer} set={(to) => change(set(to))} settle={(to) => settle?.(set(to))} />
  );
  const fixed: Offer = async (typed) => (field.options ?? []).filter((o) => o.name.toLowerCase().includes(typed.toLowerCase()));
  const issues: Offer = async (typed) => {
    const named = issueIn(typed);
    if (!typed) return [];
    const { cards } = await deck.findJira(account.id, named?.key ?? typed);
    return cards.filter((c) => c.key !== of).map((c) => ({ id: c.key, name: c.title }));
  };
  switch (kind) {
    case "one": return one(fixed);
    case "many": return several((value ?? []) as Chosen[], fixed, (to) => to);
    case "sprint": return one(async (typed) => (await deck.jiraSprints(account.id, project)).filter((s) => s.name.toLowerCase().includes(typed.toLowerCase())));
    case "person": return one(async (typed) => {
      const find = (q: string) => (field.id === "assignee" ? deck.jiraPeople(account.id, of, q) : deck.findJiraPeople(account.id, q));
      if (typed) return find(typed);
      // Oneself is whom it is given to most, and need not be among the first of many.
      const [me, all] = await Promise.all([find(account.name).catch(() => []), find("")]);
      const own = me.filter((p) => p.name === account.name).slice(0, 1);
      return [...own, ...all.filter((p) => p.id !== own[0]?.id)];
    }, true);
    case "people": return several((value ?? []) as Chosen[], (typed) => (field.id === "assignees" ? deck.jiraPeople(account.id, of, typed) : deck.findJiraPeople(account.id, typed)), (to) => to, { faces: true });
    case "labels": return several(((value ?? []) as string[]).map((l) => ({ id: l, name: l })), async (typed) => (await deck.jiraChoices(account.id, "labels", typed)).map((c) => ({ id: c.value, name: c.name })), (to) => to.map((c) => c.id), { anew: true });
    case "issue": case "epic": return one(issues);
    case "cascade": {
      const now = value as Chosen | null;
      const under = field.options?.find((o) => o.id === now?.id)?.under ?? [];
      return (
        <span className="row-of">
          {one(fixed)}
          {under.length > 0 && <PickOne {...same} label={`${name}, more exactly`} deck={deck} value={now!.child ?? null} said={now!.child?.name ?? ""} offer={async () => under} clear
            set={(child) => { const v = { ...now!, child: child ?? undefined }; change(v); settle?.(v); }} />}
        </span>
      );
    }
    case "other": return <span className="dim">Can only be filled in in Jira.</span>;
    case "text": return <textarea aria-label={name} rows={field.id === "description" ? 8 : 3} placeholder="Markdown works." disabled={disabled} value={(value as string | null) ?? ""} onChange={(e) => change(e.target.value || null)} onBlur={() => settle?.(value)} />;
    default: {
      const input = { number: "number", date: "date", time: "datetime-local" }[kind as string] ?? "text";
      const shown = value === null ? "" : kind === "time" ? localTime(value as string) : String(value);
      const take = (v: string): FieldValue => (!v ? null : kind === "number" ? Number(v) : kind === "time" ? new Date(v).toISOString() : v);
      return <input className="field" type={input} step={kind === "number" ? "any" : undefined} data-empty={value === null || undefined} aria-label={name} disabled={disabled} maxLength={kind === "line" ? 255 : undefined}
        placeholder={kind === "estimate" ? "For example, 3h 30m" : undefined} value={shown} onChange={(e) => change(take(e.target.value))} onBlur={() => settle?.(value)}
        onKeyDown={(e) => { if (settle && e.key === "Enter") { e.preventDefault(); e.currentTarget.blur(); } }} />;
    }
  }
}

type Offer = (typed: string) => Promise<Chosen[]>;

/** What there is to choose from, found by what is typed. */
function Offered({ deck, label, offer, top, row, faces, anew }: {
  deck: Deck; label: string; offer: Offer; top: Chosen[]; row: (c: Chosen, inside: ReactNode) => ReactNode; faces?: boolean; anew?: boolean;
}) {
  const [typed, type] = useState("");
  const [found, set] = useState<Chosen[] | null>(null);
  const [problem, say] = useState<string | null>(null);
  const words = typed.trim();
  useEffect(() => {
    let left = false;
    const wait = setTimeout(() => {
      offer(words).then((all) => { if (!left) { set(all); say(null); } }, (why) => { if (!left) { set([]); say(messageOf(why)); } });
    }, words ? 250 : 0);
    return () => { left = true; clearTimeout(wait); };
    // It is made anew each time this is drawn, and asks for the same.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [words]);
  const near = top.filter((c) => c.name.toLowerCase().includes(words.toLowerCase()));
  const all = [...new Map([...near, ...(found ?? [])].map((c) => [c.id, c])).values()];
  // A label of Jira's has no spaces in it.
  const fresh = anew && words && !/\s/.test(words) && !all.some((c) => c.id === words) ? { id: words, name: words } : null;
  return (
    <>
      <input className="field" autoFocus aria-label={`Find in ${label}`} placeholder="Find" value={typed} onChange={(e) => type(e.target.value)} onKeyDown={(e) => { if (e.key === "Enter") e.preventDefault(); }} />
      {problem && <p className="bad" role="alert">{problem}</p>}
      <ul className="choices scroll">
        {all.map((c) => <li key={c.id}>{row(c, <>{faces && <Face deck={deck} name={c.name} picture={c.picture} />}<span className="cut">{c.name}</span></>)}</li>)}
        {fresh && <li key="+">{row(fresh, <span className="cut">Add {fresh.name}</span>)}</li>}
        {!all.length && !fresh && !problem && <li className="dim">{!found ? "Looking." : words ? "Nothing by this name." : "Type a word, a key or a link."}</li>}
      </ul>
    </>
  );
}

const look = (said: string, faces: ReactNode, plain?: boolean) => <>{faces}<span className={said ? "cut" : "cut dim"}>{said || (plain ? "None" : "Choose")}</span></>;

function PickOne({ deck, label, value, said, offer, set, clear, faces, plain, disabled }: {
  deck: Deck; label: string; value: Chosen | null; said: string; offer: Offer; set: (to: Chosen | null) => void; clear?: boolean; faces?: boolean; plain?: boolean; disabled?: boolean;
}) {
  const [open, turn] = useState(false);
  return (
    <Drop label={label} plain={plain} disabled={disabled} open={open} set={turn} look={look(said, faces && value && <Face deck={deck} name={value.name} picture={value.picture} />, plain)}>
      <Offered deck={deck} label={label} offer={offer} top={value ? [value] : []} faces={faces}
        row={(c, inside) => <button type="button" aria-pressed={c.id === value?.id} title={c.name} onClick={() => { set(c); turn(false); }}>{inside}</button>} />
      <div className="ends">{clear && value && <Button onClick={() => { set(null); turn(false); }}>Clear</Button>}</div>
    </Drop>
  );
}

function PickMany({ deck, label, value, offer, set, settle, faces, anew, plain, disabled }: {
  deck: Deck; label: string; value: Chosen[]; offer: Offer; set: (to: Chosen[]) => void; settle: (to: Chosen[]) => void; faces?: boolean; anew?: boolean; plain?: boolean; disabled?: boolean;
}) {
  const [open, turn] = useState(false);
  const [top, keep] = useState(value);
  const on = (c: Chosen) => value.some((v) => v.id === c.id);
  return (
    <Drop label={label} plain={plain} disabled={disabled} open={open} look={look(value.map((c) => c.name).join(", "), null, plain)}
      set={(to) => { turn(to); if (to) keep(value); else settle(value); }}>
      <Offered deck={deck} label={label} offer={offer} top={[...top, ...value.filter((v) => !top.some((t) => t.id === v.id))]} faces={faces} anew={anew}
        row={(c, inside) => <label title={c.name}><input type="checkbox" checked={on(c)} onChange={() => set(on(c) ? value.filter((v) => v.id !== c.id) : [...value, c])} />{inside}</label>} />
    </Drop>
  );
}

/** Fields under each other, each with its name. */
export function FieldRows({ whose, fields, values, set, disabled }: {
  whose: Whose; fields: JiraField[]; values: Record<string, FieldValue>; set: (id: string, to: FieldValue) => void; disabled?: boolean;
}) {
  const id = useId();
  return (
    <>
      {fields.map((f) => (
        <div key={f.id} className="jira-field" data-wide={f.kind === "text" || f.id === "summary" || undefined}>
          <span id={id + f.id} aria-hidden="true">{f.name}{f.required && !f.preset && <span className="bad"> *</span>}</span>
          <FieldInput whose={whose} field={f} value={values[f.id] ?? null} change={(v) => set(f.id, v)} disabled={disabled} />
        </div>
      ))}
    </>
  );
}

/** Those that Jira will not go without and that are not filled in, in words. */
export const missing = (fields: JiraField[], values: Record<string, FieldValue>) =>
  fields.filter((f) => f.required && !f.preset && isEmpty(typeof values[f.id] === "string" ? (values[f.id] as string).trim() : values[f.id])).map((f) => f.name).join(", ");
