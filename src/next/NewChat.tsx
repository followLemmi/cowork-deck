/** Where a chat begins. */
import { useState } from "react";
import { Composer } from "./Composer";
import type { Workspace } from "./model";
import { Icon } from "./parts";

const LAST = "cowork.workspace";

export function NewChat({ workspaces, workspace, start }: {
  workspaces: Workspace[];
  /** The one it was asked for in, if any. */
  workspace: string | null;
  start: (workspaceId: string | null, text: string) => Promise<unknown>;
}) {
  // One that came from another machine has no folder here until it is given one.
  const here = workspaces.filter((w) => w.path);
  const [chosen, choose] = useState(() => workspace ?? localStorage.getItem(LAST) ?? "");
  const id = here.some((w) => w.id === chosen) ? chosen : "";
  return (
    <div className="blank new">
      <h2>What do you want to talk about?</h2>
      <p>The agent can read the code and look things up. It changes nothing.</p>
      <Composer id="new" placeholder="Write a message" send={(text) => start(id || null, text)}>
        <label className="about">
          About
          <span className="pick">
            <select value={id} onChange={(e) => { choose(e.target.value); localStorage.setItem(LAST, e.target.value); }}>
              {here.map((w) => <option key={w.id} value={w.id}>{w.name}</option>)}
              <option value="">Nothing in particular</option>
            </select>
            <Icon name="chevron" />
          </span>
        </label>
      </Composer>
    </div>
  );
}
