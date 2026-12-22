/** Where a task or a chat begins. Which of the two is chosen before the first word,
 *  because it decides what the agent may do. */
import { useEffect, useState } from "react";
import { Composer } from "./Composer";
import { addToDraft } from "./drafts";
import type { Start } from "./deck";
import { trackersOf, type Issue, type Session, type Workspace } from "./model";
import { Button, Choice, Icon } from "./parts";

const LAST = "cowork.workspace";
const KIND = "cowork.new";

type Kind = "task" | "chat";

const SAY: Record<Kind, [title: string, what: string]> = {
  task: ["What needs doing?", "The agent works in a copy of its own, and asks before anything leaves it."],
  chat: ["What do you want to talk about?", "The agent can read the code and look things up. It changes nothing."],
};

export function New({ workspaces, workspace, chat, joining, canTask, start, join, issues, settle }: {
  workspaces: Workspace[];
  /** The one it was asked for in, if any. */
  workspace: string | null;
  /** The chat a task is to come out of. */
  chat?: Session;
  /** The task another agent is to join. */
  joining?: Session;
  canTask: boolean;
  start: (what: Start, text: string, files: string[]) => Promise<unknown>;
  join?: (task: string, text: string, files: string[]) => Promise<unknown>;
  /** The open issues in a workspace's tracker. */
  issues?: (workspaceId: string) => Promise<Issue[]>;
  /** Go to the page of a workspace that has something to be settled. */
  settle?: (workspaceId: string) => void;
}) {
  // One that came from another machine has no folder here until it is given one.
  const here = workspaces.filter((w) => w.path);
  const [chosen, choose] = useState(() => workspace ?? localStorage.getItem(LAST) ?? "");
  const [last, setKind] = useState(() => (localStorage.getItem(KIND) === "chat" ? "chat" : "task"));
  const kind: Kind = canTask && here.length > 0 ? (last as Kind) : "chat";
  const id = here.some((w) => w.id === chosen) ? chosen : kind === "task" ? here[0].id : "";
  const at = here.find((w) => w.id === id);
  const several = kind === "task" && !!at && trackersOf(at).length > 1;
  const open = useIssues(kind === "task" && !chat && !joining && !several ? id : "", issues);
  const [issue, pick] = useState("");
  const from = open.find((i) => i.id === issue);
  const draft = chat ? `task:${chat.id}` : from ? `issue:${id}:${from.id}` : "new";
  useState(() => { if (chat) addToDraft(draft, "Do what we agreed.", true); });

  if (joining?.task && join) {
    const id = joining.task.id;
    return (
      <div className="blank new">
        <h2>Another agent on this task</h2>
        <p>It works beside “{joining.title}” in a copy of its own. What it commits is brought into the task's branch whenever an agent stops, and if both changed the same lines, it is asked to settle that.</p>
        <Composer id={`join:${id}`} placeholder="What should it do?" send={(text, files) => join(id, text, files)} />
      </div>
    );
  }
  if (chat) {
    return (
      <div className="blank new">
        <h2>Make this chat a task</h2>
        <p>An agent that may change files goes on from “{chat.title}”, and is told what was said there. {SAY.task[1]}</p>
        <Composer id={draft} placeholder="What needs doing?" send={(text, files) => start({ kind: "task", chat: chat.id }, text, files)} />
      </div>
    );
  }
  const [title, what] = SAY[kind];
  return (
    <div className="blank new">
      <h2>{title}</h2>
      <p>{what}</p>
      <Composer key={draft} id={draft} placeholder={kind === "task" ? "Describe the task" : "Write a message"}
        send={(text, files) => start(kind === "task" ? { kind, workspaceId: id, issue: from?.id } : { kind, workspaceId: id || null }, text, files)}>
        <div className="about">
          {canTask && here.length > 0 && (
            <Choice label="Begin" hidden value={kind} options={[["task", "Task"], ["chat", "Chat"]]}
              onChange={(to) => { setKind(to); localStorage.setItem(KIND, to); }} />
          )}
          <label>
            {kind === "task" ? "in" : "about"}
            <span className="pick">
              <select value={id} onChange={(e) => { choose(e.target.value); pick(""); localStorage.setItem(LAST, e.target.value); }}>
                {here.map((w) => <option key={w.id} value={w.id}>{w.name}</option>)}
                {kind === "chat" && <option value="">nothing in particular</option>}
              </select>
              <Icon name="chevron" />
            </span>
          </label>
          {kind === "task" && open.length > 0 && (
            <label>
              from
              <span className="pick">
                <select value={from?.id ?? ""} aria-label="Issue" onChange={(e) => {
                  const to = e.target.value;
                  if (to) addToDraft(`issue:${id}:${to}`, "Do what the issue asks.", true);
                  pick(to);
                }}>
                  <option value="">no issue</option>
                  {open.map((i) => <option key={i.id} value={i.id}>{issueName(i)} {i.title}</option>)}
                </select>
                <Icon name="chevron" />
              </span>
            </label>
          )}
        </div>
      </Composer>
      {several && settle && (
        <p className="unsettled">
          {at.name} has more than one tracker on record, so none is used.
          <Button look="edged" onClick={() => settle(id)}>Choose one</Button>
        </p>
      )}
    </div>
  );
}

/** `#12` where an issue has a number, else its id as it is. */
export const issueName = (i: Issue) => (i.url && /^\d+$/.test(i.id) ? `#${i.id}` : i.id);

/** A workspace's open issues; none while they are read, and none where there is no tracker to read. */
function useIssues(workspaceId: string, read?: (workspaceId: string) => Promise<Issue[]>): Issue[] {
  const [got, set] = useState<{ of: string; issues: Issue[] }>({ of: "", issues: [] });
  useEffect(() => {
    if (!workspaceId || !read) return;
    let gone = false;
    read(workspaceId).then((issues) => { if (!gone) set({ of: workspaceId, issues }); }, () => { if (!gone) set({ of: workspaceId, issues: [] }); });
    return () => { gone = true; };
  }, [workspaceId, read]);
  return got.of === workspaceId ? got.issues : [];
}
