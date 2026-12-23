import { useCallback, useContext, useEffect, useMemo, useState, useSyncExternalStore } from "react";
import { AddProject } from "./AddProject";
import { AgentsPage } from "./Agents";
import { Others } from "./Started";
import { FilesOf } from "./attach";
import { useNoStrayDrops } from "./drop-files";
import type { Deck, DeckState } from "./deck";
import type { JiraCard } from "./jira-board";
import { Elsewhere, usePages } from "./elsewhere";
import { ChatPage } from "./ChatPage";
import { Connecting, Failed } from "./Link";
import { MachineLine, MachinesPage, wayTo, type Looking } from "./Machines";
import { Ports } from "./Ports";
import { OpenLink } from "./Markdown";
import { farOf, sessionsOf, type JiraAccount, type Session } from "./model";
import { New, type Picked } from "./New";
import { Overview } from "./Overview";
import { RecipePage } from "./Recipe";
import { Button, Mark } from "./parts";
import { PasteIssue } from "./PasteIssue";
import { NO_REACH, type Reach } from "./github";
import { WorkPage } from "./WorkPage";
import { Lists, ListsIn } from "./lists";
import { FinishedPlans, ListPage } from "./ListPage";
import { PlanIn, type Planning } from "./Plan";
import { PlannedPage } from "./PlannedPage";
import { SessionPage } from "./SessionPage";
import { Sidebar } from "./Sidebar";

/** The time, to the minute. */
function useNow(): number {
  const [now, setNow] = useState(Date.now);
  useEffect(() => {
    const timer = setInterval(() => setNow(Date.now()), 30_000);
    return () => clearInterval(timer);
  }, []);
  return now;
}

/** What has to be said about the connection while everything else is in sight. */
function Notice({ state, retry }: { state: DeckState; retry: () => void }) {
  const { link, problem } = state;
  const machine = useContext(Elsewhere);
  if (link.at === "lost") {
    return <p className="notice glass" role="status"><Mark status="working" label={false} />Connection lost. Connecting again.</p>;
  }
  if (problem) {
    return <p className="notice glass" role="alert"><Mark status="failed" label={false} />{problem}<Button look="edged" onClick={retry}>Try again</Button></p>;
  }
  if (link.at === "open" && link.core.outdated) {
    return <p className="notice glass" role="status">The background service{machine && ` on ${machine}`} still runs version {link.core.version}.</p>;
  }
  return null;
}

/** What is looked at. */
export type Place =
  | { at: "overview" }
  | { at: "agents" }
  /** `from`: the list it was opened from. */
  | { at: "work"; issue?: string; site?: string; from?: string }
  | { at: "list"; id: string; fresh?: boolean }
  | { at: "finished" }
  | { at: "session"; id: string }
  | { at: "new"; workspace: string | null; chat?: Session; joining?: Session; jira?: Picked }
  | { at: "recipe"; workspace: string }
  /** `workspace`: one that has no folder on this machine yet. */
  | { at: "add"; workspace?: string }
  | { at: "machines" };

const OVERVIEW: Place = { at: "overview" };

/** `looking`: which machine this is, where there are others to look at. */
export function App({ deck, looking, wanted, seen }: {
  deck: Deck;
  looking?: Looking;
  /** A session asked for from outside, each time anew. */
  wanted?: { session: string } | null;
  /** Told which session is on the screen. */
  seen?: (session: string | null) => void;
}) {
  const state = useSyncExternalStore(deck.watch, deck.read);
  const [place, go] = useState<Place>(wanted ? { at: "session", id: wanted.session } : OVERVIEW);
  useEffect(() => { if (wanted) go({ at: "session", id: wanted.session }); }, [wanted]);
  const on = place.at === "session" ? place.id : null;
  useEffect(() => { seen?.(on); }, [seen, on]);
  const now = useNow();
  useNoStrayDrops();
  const { link, known } = state;
  const sessions = useMemo(() => (known ? sessionsOf(known) : []), [known]);
  // Another machine that cannot be had leaves the way back to this one open.
  const back = looking?.current ? () => looking.choose(null) : undefined;
  const elsewhere = looking?.current ? looking.machines.read().hosts.find((h) => h.id === looking.current)?.name ?? "the other machine" : null;
  const pages = usePages(deck.host, elsewhere);
  const others = useMemo(() => ({
    sessions,
    far: known ? farOf(known) : [],
    waiting: known?.far?.waiting ?? [],
    open: (id: string, on?: { id: string }) => {
      if (!on) return () => go({ at: "session", id });
      const to = looking && wayTo(looking.machines.read(), on.id);
      return to === undefined ? null : () => looking!.visit(to, id);
    },
  }), [sessions, known, looking]);

  // Asked again at every step, because one is connected in a project's settings.
  const [sites_, setJira] = useState<JiraAccount[]>([]);
  const [reach, setReach] = useState<Reach | null>(null);
  const jira = useMemo(() => [...sites_, ...(reach?.accounts ?? [])], [sites_, reach]);
  const connected = link.at === "open";
  useEffect(() => {
    if (!connected) return;
    let left = false;
    deck.jiraAccounts().then((all) => { if (!left) setJira(all); }, () => {});
    return () => { left = true; };
  }, [deck, connected, place]);
  // It takes `gh` a moment, and who is signed in there changes seldom.
  const lookAtGithub = useCallback(() => deck.reachGithub().catch(() => NO_REACH).then(setReach), [deck]);
  const paths = known?.workspaces.map((w) => w.path).join("\n");
  useEffect(() => { if (connected && paths !== undefined) void lookAtGithub(); }, [connected, lookAtGithub, paths]);

  const lists = useMemo(() => new Lists(deck), [deck]);
  const gathered = useSyncExternalStore(lists.watch, lists.read);
  const sites = JSON.stringify(jira.map((a) => [a.id, a.site]));
  useEffect(() => (connected && jira.length ? lists.begin(jira) : undefined), [lists, connected, sites]);
  useEffect(() => { if (connected && jira.length) void lists.begun(sessions); }, [lists, connected, sites, sessions]);

  if (link.at === "failed") return <Failed why={link.why} retry={() => void deck.connect()} back={back} machine={elsewhere} />;
  if (!known) {
    return state.problem
      ? <Failed why={{ kind: "refused", message: state.problem }} retry={() => void deck.connect()} back={back} machine={elsewhere} />
      : <Connecting back={back} />;
  }
  // A session that was closed elsewhere leaves nothing to be on.
  const current = place.at === "session" ? sessions.find((s) => s.id === place.id) : undefined;
  const recipeOf = place.at === "recipe" ? known.workspaces.find((w) => w.id === place.workspace) : undefined;
  const here = (place.at === "session" && !current) || (place.at === "recipe" && !recipeOf)
    || (place.at === "list" && (!jira.length || !gathered.lists?.some((l) => l.id === place.id))) || (place.at === "finished" && !gathered.lists) ? OVERVIEW : place;
  const canChat = known.chats !== null;
  const canTask = known.tasks !== null;
  const goals = known.goals ?? [];
  // A task is shown as its first agent's conversation, or as planned.
  const goTask = (task: string) => {
    const to = sessions.find((s) => s.task?.id === task && !s.agent);
    if (to) go({ at: "session", id: to.id });
  };
  // Any conversation in a workspace makes tasks; only a chat about nothing yet makes a plan.
  const planning: Planning | null = current?.kind === "chat" && current.workspace && known.goals !== null ? {
    session: current.id,
    goals,
    tasks: known.tasks ?? [],
    create: current.task ? undefined : (plan) => deck.createPlan(current.id, plan),
    file: (title, brief) => deck.planTask(current.id, title, brief),
    goal: (current.task ? goals.find((g) => g.id === current.task!.goal) : [...goals].reverse().find((g) => g.chat === current.id)) ?? null,
    openTask: goTask,
  } : null;
  const work = canTask ? (account: string, card: JiraCard) => {
    const begun = sessions.find((s) => s.task?.issue?.url === card.url && !s.agent);
    return begun
      ? { word: "Open its task", go: () => go({ at: "session", id: begun.id }) }
      : { word: "Start work", go: () => go({ at: "new", workspace: null, jira: { account, site: jira.find((a) => a.id === account)!.site, card } }) };
  } : undefined;
  const from = here.at === "work" ? gathered.lists?.find((l) => l.id === here.from) : undefined;
  return (
    <ListsIn value={lists}>
    <Elsewhere value={elsewhere}>
    <OpenLink value={pages.open}>
    <FilesOf value={deck.host}>
    <Others value={others}>
    <div className="shell">
      {jira.length > 0 && <PasteIssue open={({ key, site }) => { if (!site || jira.some((a) => a.site === site)) go({ at: "work", issue: key, site }); }} />}
      <Sidebar workspaces={known.workspaces} sessions={sessions} far={others.far} canChat={canChat} canTask={canTask} listed={jira.length > 0} place={here} go={go}
        machine={looking && <>
          <MachineLine looking={looking} way={state.way} go={() => go({ at: "machines" })} />
          {looking.current && <Ports host={deck.host} />}
        </>} />
      <main className="stage">
        {here.at === "new" ? (
          <New key={here.joining?.id ?? here.chat?.id ?? here.jira?.card.key ?? here.workspace} workspaces={known.workspaces} workspace={here.workspace} chat={here.chat}
            joining={here.joining} canTask={canTask}
            start={async (what, text, files) => go({ at: "session", id: await deck.start(what, text, files) })}
            join={async (task, text, files) => go({ at: "session", id: await deck.addAgent(task, text, files) })} issues={deck.listIssues} jira={here.jira} codeOf={deck.jiraCode} back={(issue, site) => go({ at: "work", issue, site })}
            settle={(workspace) => go({ at: "recipe", workspace })} />
        ) : here.at === "recipe" && recipeOf ? <RecipePage key={recipeOf.id} deck={deck} workspace={recipeOf} />
          : here.at === "add" ? (
            <AddProject key={here.workspace} deck={deck} known={known.workspaces.find((w) => w.id === here.workspace)}
              machine={elsewhere ?? undefined}
              added={(w) => go(canTask ? { at: "recipe", workspace: w.id } : { at: "new", workspace: w.id })} />
          )
          : here.at === "agents" ? <AgentsPage deck={deck} sessions={sessions} />
          : here.at === "work" ? (
            <WorkPage deck={deck} accounts={jira} reach={reach} look={lookAtGithub} changed={() => void deck.jiraAccounts().then(setJira, () => {})} now={now} asked={here} work={work} from={from && { to: from.name, go: () => go({ at: "list", id: from.id }) }} />
          )
          : here.at === "list" ? <ListPage key={here.id} deck={deck} id={here.id} fresh={here.fresh} accounts={jira} sessions={sessions} now={now} go={go} work={work} />
          : here.at === "finished" ? <FinishedPlans go={go} />
          : here.at === "machines" && looking ? <MachinesPage looking={looking} />
          : current?.kind === "chat" ? (
            <PlanIn.Provider value={planning}>
              <ChatPage key={current.id} deck={deck} session={current} canTask={canTask} go={go} />
            </PlanIn.Provider>
          )
          : current?.kind === "planned" ? (
            <PlannedPage key={current.id} deck={deck} session={current} sessions={sessions}
              goal={goals.find((g) => g.id === current.task?.goal) ?? null} goTask={goTask} started={(id) => go({ at: "session", id })} />
          )
          : current ? <SessionPage key={current.id} deck={deck} session={current} />
          : <Overview projects={known.workspaces.length} sessions={sessions} goals={goals} heavy={known.heavy ?? []} machine={known.machine} saveLimits={deck.saveLimits} deck={deck} canChat={canChat} now={now} go={go} goTask={goTask} />}
        {pages.problem ? (
          <p className="notice glass" role="alert"><Mark status="failed" label={false} />{pages.problem}<Button look="edged" onClick={pages.close}>Close</Button></p>
        ) : gathered.done ? (
          <p className="notice glass" role="status">{gathered.done.said}<Button look="edged" onClick={gathered.done.undo}>Undo</Button></p>
        ) : gathered.problem && here.at !== "list" ? (
          <p className="notice glass" role="alert"><Mark status="failed" label={false} />{gathered.problem}<Button look="edged" onClick={lists.calm}>Close</Button></p>
        ) : <Notice state={state} retry={() => void deck.refresh()} />}
      </main>
    </div>
    </Others>
    </FilesOf>
    </OpenLink>
    </Elsewhere>
    </ListsIn>
  );
}
