/** Where a task or a chat begins. Which of the two is chosen before the first word,
 *  because it decides what the agent may do. */
import { useEffect, useState } from "react";
import { Composer } from "./Composer";
import { addToDraft } from "./drafts";
import type { Deck, Start } from "./deck";
import { Moves } from "./Moves";
import { isHub, longKey } from "./github";
import { CodePick, DO_IT, useCode, type Picked } from "./StartSeveral";
import { trackersOf, type Issue, type Session, type Workspace } from "./model";
import { Button, Choice, Icon } from "./parts";

const LAST = "cowork.workspace";
const KIND = "cowork.new";

type Kind = "task" | "chat";

const SAY: Record<Kind, [title: string, what: string]> = {
  task: ["What needs doing?", "The agent works in a copy of its own, and asks before anything leaves it."],
  chat: ["What do you want to talk about?", "The agent can read the code and look things up. It changes nothing."],
};

/** Several machines: what this one is called, and the projects of the others. */
export interface Machines { here: string; others: { name: string; workspaces: Workspace[]; go: (workspace: string) => void; add: () => void }[] }

export function New({ workspaces, workspace, chat, joining, jira, ask, deck, canTask, start, join, issues, settle, codeOf, back, machines }: {
  workspaces: Workspace[];
  /** The one it was asked for in, if any. */
  workspace: string | null;
  /** The chat a task is to come out of. */
  chat?: Session;
  /** The task another agent is to join. */
  joining?: Session;
  deck?: Deck;
  /** The issue a task is to be the work of. */
  jira?: Picked;
  /** What a chat is to begin with. */
  ask?: { id: string; text: string };
  canTask: boolean;
  start: (what: Start, text: string, files: string[]) => Promise<unknown>;
  join?: (task: string, text: string, files: string[]) => Promise<unknown>;
  /** The open issues in a workspace's tracker. */
  issues?: (workspaceId: string) => Promise<Issue[]>;
  /** Go to the page of a workspace that has something to be settled. */
  settle?: (workspaceId: string) => void;
  /** The workspace that work from a Jira project was last begun in. */
  codeOf?: (account: string, project: string) => Promise<string | null>;
  /** Back to an issue on the Work page. */
  back?: (key: string, site: string) => void;
  /** Where there are several: what this one is called, and the projects of the others. */
  machines?: Machines;
}) {
  // One that came from another machine has no folder here until it is given one.
  const here = workspaces.filter((w) => w.path);
  const [chosen, choose] = useState(() => workspace ?? localStorage.getItem(LAST) ?? "");
  const [last, setKind] = useState(() => (ask || localStorage.getItem(KIND) === "chat" ? "chat" : "task"));
  const kind: Kind = canTask && here.length > 0 ? (last as Kind) : "chat";
  const id = here.some((w) => w.id === chosen) ? chosen : kind === "task" ? here[0].id : "";
  const at = here.find((w) => w.id === id);
  const several = kind === "task" && !!at && trackersOf(at).length > 1;
  const open = useIssues(kind === "task" && !chat && !joining && !several ? id : "", issues);
  const [issue, pick] = useState("");
  const from = open.find((i) => i.id === issue);
  const draft = chat ? `task:${chat.id}` : from ? `issue:${id}:${from.id}` : ask?.id ?? "new";
  useState(() => { if (chat) addToDraft(draft, "Do what we agreed.", true); else if (ask) addToDraft(draft, ask.text, true); });

  if (jira) return <FromJira deck={deck} jira={jira} workspaces={here} start={start} codeOf={codeOf} back={back} />;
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
              <select value={id} onChange={(e) => {
                // It begins where the project is. What was written goes along.
                const [, there, of] = /^(\d+) (.+)$/.exec(e.target.value) ?? [];
                if (there) return machines!.others[Number(there)].go(of);
                choose(e.target.value); pick(""); localStorage.setItem(LAST, e.target.value); }}>
                {machines ? <optgroup label={machines.here}>{here.map((w) => <option key={w.id} value={w.id}>{w.name}</option>)}</optgroup>
                  : here.map((w) => <option key={w.id} value={w.id}>{w.name}</option>)}
                {kind === "chat" && <option value="">nothing in particular</option>}
                {machines?.others.map((m, n) => (
                  <optgroup key={n} label={m.name}>{m.workspaces.filter((w) => w.path).map((w) => <option key={w.id} value={`${n} ${w.id}`}>{w.name}</option>)}</optgroup>
                ))}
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
                  if (to) addToDraft(`issue:${id}:${to}`, DO_IT, true);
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

/** Which code an issue is about is known where one project here is bound to its project
 *  in Jira. Else it is asked once, and remembered when the work begins. */
function FromJira({ deck, jira, jira: { account, site, card }, workspaces, start, codeOf, back }: {
  deck?: Deck;
  jira: Picked;
  workspaces: Workspace[];
  start: (what: Start, text: string, files: string[]) => Promise<unknown>;
  codeOf?: (account: string, project: string) => Promise<string | null>;
  back?: (key: string, site: string) => void;
}) {
  const code = useCode([jira], workspaces, codeOf);
  const id = code.of(jira);
  const [kind, setKind] = useState<Kind>("task");
  const draft = `jira:${card.url}`;
  useState(() => addToDraft(draft, DO_IT, true));
  return (
    <div className="blank new">
      <h2>{card.title}</h2>
      <p>{longKey(card.key)}. {SAY[kind][1]}</p>
      <div className="about">
        <Choice label="Begin" hidden value={kind} options={[["task", "Work"], ["chat", "Talk first"]]} onChange={setKind} />
        <label>
          {id ? "in" : `Which project has the code of ${card.project}?`}
          <CodePick label="Project" value={id} workspaces={workspaces} change={(to) => code.choose(jira, to)} />
        </label>
        {back && <Button onClick={() => back(card.key, site)}>Back to the issue</Button>}
      </div>
      {kind === "chat" ? <Composer key="talk" id={`talk:${card.url}`} placeholder="What do you want to talk about?" send={(text, files) => start({ kind, workspaceId: id || null, issues: [{ account, issue: card.key }] }, text, files)} />
        : id ? <Composer key="work" id={draft} placeholder="Describe the task" send={(text, files) => start({ kind, workspaceId: id, issue: card.key, jira: account }, text, files)} />
        : <p className="dim">It is asked once. The next issue of {card.project} starts in the same project.</p>}
      {deck && kind === "task" && !isHub(account) && <Moves deck={deck} account={account} project={card.project} />}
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
