/** A move that Jira does not make until it is told something. */
import { useState } from "react";
import { FieldRows, missing, type Whose } from "./FieldInput";
import { givenOf, isEmpty, type FieldValue, type Given } from "./jira-fields";
import type { JiraMove } from "./jira-board";
import { Button } from "./parts";

export function MoveForm({ whose, way, busy, go, leave }: { whose: Whose; way: JiraMove; busy?: boolean; go: (given: Given[]) => void; leave: () => void }) {
  const needs = way.needs!;
  const [values, fill] = useState<Record<string, FieldValue>>({});
  const shut = needs.filter((f) => f.kind === "other").map((f) => f.name);
  return (
    <form className="jira-needs" role="alertdialog" aria-label={`${whose.of} to ${way.to.name}`} onKeyDown={(e) => { if (e.key === "Escape") { e.stopPropagation(); leave(); } }}
      onSubmit={(e) => { e.preventDefault(); if (!busy && !missing(needs, values)) go(needs.filter((f) => !isEmpty(values[f.id])).map((f) => givenOf(f, values[f.id]))); }}>
      <p>{shut.length ? `To move ${whose.of} to ${way.to.name}, Jira wants ${shut.join(", ")}, which can only be filled in there.` : `Before ${whose.of} goes to ${way.to.name}, Jira wants to know:`}</p>
      {!shut.length && <div className="jira-fields-of"><FieldRows whose={whose} fields={needs} values={values} set={(id, v) => fill((was) => ({ ...was, [id]: v }))} disabled={busy} /></div>}
      <div className="ends">
        <Button onClick={leave}>Leave it</Button>
        {!shut.length && <Button look="filled" type="submit" disabled={busy || !!missing(needs, values)}>Move</Button>}
      </div>
    </form>
  );
}
