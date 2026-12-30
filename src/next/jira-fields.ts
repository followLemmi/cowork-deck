/** The fields of an issue. Which there are, each site says for itself. */
import { timeOf } from "./jira-board";

export type FieldKind = "line" | "text" | "number" | "date" | "time" | "one" | "many" | "cascade" | "person" | "people" | "labels" | "issue" | "epic" | "sprint" | "estimate" | "other";
/** Something that is chosen. `id` is what Jira is told. */
export interface Chosen { id: string; name: string; child?: { id: string; name: string }; picture?: string }
export interface FieldOption { id: string; name: string; under?: FieldOption[] }
export type FieldValue = string | number | string[] | Chosen | Chosen[] | null;
export interface JiraField {
  id: string;
  name: string;
  kind: FieldKind;
  required: boolean;
  /** Jira puts something there by itself. */
  preset: boolean;
  options?: FieldOption[];
  value?: FieldValue;
  /** A text that would lose something if it was written here. */
  rough: boolean;
}
export interface IssueType { id: string; name: string; subtask: boolean; level: number }
export interface Given { id: string; kind: FieldKind; value: unknown }

export const isEmpty = (v: FieldValue | undefined) => v === null || v === undefined || v === "" || (Array.isArray(v) && !v.length);

/** A field as the core takes it. */
export function givenOf({ id, kind }: Pick<JiraField, "id" | "kind">, v: FieldValue): Given {
  const ids = () => ((v ?? []) as Chosen[]).map((c) => c.id);
  switch (kind) {
    case "many": case "people": return { id, kind, value: ids() };
    case "labels": return { id, kind, value: v ?? [] };
    case "one": case "person": case "issue": case "epic": case "sprint": return { id, kind, value: (v as Chosen | null)?.id ?? null };
    case "cascade": return { id, kind, value: v && { id: (v as Chosen).id, child: (v as Chosen).child?.id ?? null } };
    case "time": return { id, kind, value: v ? new Date(timeOf(v as string)).toISOString().replace("Z", "+0000") : null };
    default: return { id, kind, value: isEmpty(v) ? null : v };
  }
}

/** A moment as the clock here has it, for a field to take. */
export function localTime(at: string): string {
  const ms = timeOf(at);
  if (Number.isNaN(ms)) return "";
  const d = new Date(ms);
  return new Date(ms - d.getTimezoneOffset() * 60_000).toISOString().slice(0, 16);
}

/** What stands in it, in words. */
export function sayField(kind: FieldKind, v: FieldValue | undefined): string {
  if (isEmpty(v)) return "";
  switch (kind) {
    case "many": case "people": return (v as Chosen[]).map((c) => c.name).join(", ");
    case "labels": return (v as string[]).join(", ");
    case "one": case "person": case "sprint": return (v as Chosen).name;
    case "cascade": return [(v as Chosen).name, (v as Chosen).child?.name].filter(Boolean).join(", ");
    case "issue": case "epic": return [(v as Chosen).id, (v as Chosen).name].filter(Boolean).join(" ");
    case "time": return new Date(timeOf(v as string)).toLocaleString(undefined, { dateStyle: "medium", timeStyle: "short" });
    case "date": return new Date(`${v as string}T00:00`).toLocaleDateString(undefined, { dateStyle: "medium" });
    default: return String(v);
  }
}

const MAIN = ["summary", "description", "assignee", "parent", "priority", "labels"];
const isMain = (f: JiraField) => (f.required && !f.preset) || MAIN.includes(f.id) || f.kind === "sprint" || f.kind === "epic";

/** What is asked at once and what only of who wants to say more. What cannot be
 *  filled in here is in neither, unless Jira will not go without it. */
export function sortedFields(all: JiraField[]): { main: JiraField[]; more: JiraField[] } {
  const place = (f: JiraField) => { const at = MAIN.indexOf(f.id); return at < 0 ? (f.required ? 1.5 : MAIN.length) : at; };
  const known = all.filter((f) => f.kind !== "other" || (f.required && !f.preset));
  return {
    main: known.filter(isMain).sort((a, b) => place(a) - place(b)),
    more: known.filter((f) => !isMain(f)).sort((a, b) => Number(a.kind === "text") - Number(b.kind === "text") || a.name.localeCompare(b.name)),
  };
}

/** What was filled in for one type of issue, as far as another has it too. */
export function kept(values: Record<string, FieldValue>, from: JiraField[], to: JiraField[]): Record<string, FieldValue> {
  const fits = (v: FieldValue, options: FieldOption[] | undefined) =>
    (Array.isArray(v) ? (v as Chosen[]) : [v as Chosen]).every((c) => !c || options?.some((o) => o.id === c.id));
  return Object.fromEntries(Object.entries(values).filter(([id, v]) => {
    const [was, now] = [from, to].map((all) => all.find((f) => f.id === id));
    if (!now) return false;
    return (!was || was.kind === now.kind) && (!["one", "many", "cascade"].includes(now.kind) || fits(v, now.options));
  }));
}
