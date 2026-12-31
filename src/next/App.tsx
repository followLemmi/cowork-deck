import { lazy, Suspense, useCallback, useEffect, useMemo, useRef, useState, useSyncExternalStore, type ReactNode } from "react";
import { AddProject } from "./AddProject";
import { AgentsPage } from "./Agents";
import { AutomationsPage } from "./AutomationsPage";
import { useNoStrayDrops } from "./drop-files";
import type { Deck } from "./deck";
import type { JiraCard } from "./jira-board";
import { NOWHERE, type OnMachine } from "./everywhere";
import { Ground, Notice } from "./Ground";
import { BrowserPage } from "./BrowserPage";
import { ChatPage } from "./ChatPage";
import type { To } from "./Link";
import { MachinePage, MachinesPage, type Looking } from "./Machines";
import { farOf, nextWanting, sessionsOf, talksOf, wentOn, wanting, STATUS_WORD, type JiraAccount, type Session } from "./model";
import type { Placed } from "./Pool";
import { NewSession } from "./NewSession";
import { Give } from "./Give";
import type { Several } from "./CodePick";
import { ResourcesPage } from "./Resources";
import { LimitsPage } from "./Limits";
import { Overview } from "./Overview";
import { RecipePage } from "./Recipe";
import { SettingsPage, useAppearance } from "./Settings";
import { wants } from "./sync";
import { SyncPage } from "./SyncPage";
import { TalkPage } from "./TalkPage";
import { Finder, useFinderKeys, type Found } from "./Finder";
import { PhoneMachines } from "./PhoneMachines";
import { Phone, useNarrow, type Way } from "./Phone";
import { Button, Icon, Mark } from "./parts";
import { PasteIssue } from "./PasteIssue";
import { issueIn } from "./github";
import { lookAtGithub, reachOf, useReaches } from "./reach";
import { WorkPage } from "./WorkPage";
import { FAVOURITES, idOf, Lists, ListsIn } from "./lists";
import { FinishedPlans, ListPage } from "./ListPage";
import { MemoryPage } from "./MemoryPage";
import { titleOf } from "./memory";
import { PullsPage } from "./PullsPage";
import { Badge, Sidebar } from "./Sidebar";
import { TabStrip } from "./TabStrip";
import { UpdateNotice, Updates, useUpdate } from "./update";
import { Aside, Away, mine, placeOn, useTabs, type Tab } from "./tabs";

/** The time, to the minute. */
function useNow(): number {
  const [now, setNow] = useState(Date.now);
  useEffect(() => {
    const timer = setInterval(() => setNow(Date.now()), 30_000);
    return () => clearInterval(timer);
  }, []);
  return now;
}

/** What is looked at. */
export type Place =
  | { at: "overview" }
  | { at: "agents" }
  | { at: "resources" }
  /** What the account behind a runtime has left, on one machine. */
  | { at: "limits"; runtime?: string }
  /** `id`: one of them, or `new`. `run`: it is about to be run. */
  | { at: "automations"; id?: string; run?: boolean }
  /** `file`: one of them, `new` or `rooms`. */
  | { at: "memory"; file?: string }
  /** `number`: one of them, in `workspace`. */
  | { at: "pulls"; workspace?: string; number?: number }
  /** `from`: the list it was opened from. `source`: where to look, if not where one was last. */
  | { at: "work"; issue?: string; site?: string; from?: string; source?: { account: string; project: string; name: string } }
  | { at: "list"; id: string; fresh?: boolean }
  | { at: "finished" }
  | { at: "session"; id: string }
  | { at: "new"; workspace: string | null; several?: Several }
  | { at: "recipe"; workspace: string }
  /** `from`: the session it was opened from, which is told what is pointed at. */
  | { at: "browser"; workspace: string; from?: string }
  /** The files of a project, or of a task's copy of it. */
  | { at: "code"; workspace: string; task?: string; path?: string; line?: number; on?: string }
  /** `workspace`: one that has no folder on this machine yet. */
  | { at: "add"; workspace?: string }
  | { at: "machines" }
  /** What holds for a machine, and the way to its pages. */
  | { at: "machine" }
  | { at: "sync" }
  /** Of the window, and of its machine where that is the only one; those of a project are `recipe`. */
  | { at: "settings" };

/** Give some issues to a session. None if there is nothing to choose from. */
export type SeveralOf = (cards: { account: string; card: JiraCard }[], chosen: boolean, of?: string) => { word: string; go: () => void } | null;

/** With the editor in it, which nothing else needs. */
const CodePage = lazy(() => import("./CodePage"));

const OVERVIEW: Place = { at: "overview" };

/** The pages that are of one machine at a time, and are asked for without saying which. */
const OF_ONE = ["agents", "resources", "limits", "automations", "memory", "pulls"];

/** `deck` is of the machine the window is on, and `looking` knows the others. */
export function App({ deck, looking, wanted, seen }: {
  deck: Deck;
  looking?: Looking;
  /** What was asked for from outside, each time anew. */
  wanted?: { place: Place; machine: string | null } | null;
  /** Told which session is on the screen, and the machine it is on. */
  seen?: (session: string | null, machine: string | null) => void;
}) {
  const state = useSyncExternalStore(deck.watch, deck.read);
  const { tabs, on: tabOn, tab, go: move, aside: beside, turn, close, tell } = useTabs("cowork.tabs.here");
  const home = looking?.home ?? null;
  const now = useNow();
  const narrow = useNarrow();
  useNoStrayDrops();
  useAppearance(deck.host);
  const update = useUpdate(deck.host, state.link.at === "open" ? state.link.core.version : null);
  const { link, known } = state;
  const { phone } = deck.host;
  const all = looking?.all ?? NOWHERE;
  const reached = useSyncExternalStore(all.watch, all.read);
  const machines = useMemo<OnMachine[]>(() => (reached.length ? reached : [{
    machine: home, name: "This machine", state, deck, workspaces: known?.workspaces ?? [], sessions: known ? sessionsOf(known) : [], talks: known ? talksOf(known) : [],
  }]), [reached, state, deck, home, known]);
  const many = machines.length > 1;
  const own = machines.find((m) => m.deck === deck) ?? machines[0];
  const { sessions } = own;
  const everySession = useMemo(() => (many ? machines.flatMap((m) => m.sessions) : sessions), [many, machines, sessions]);
  const apart = machines.filter((m) => m !== own);
  useReaches(machines);
  const reach = reachOf(deck);

  /** The session of a place, wherever it is held. */
  const at = (m: OnMachine, id: string) => m.sessions.find((s) => s.id === id) ?? m.talks.find((s) => s.id === id)
    ?? (m.state.known && [...m.sessions, ...m.talks].find((s) => s.id === wentOn(m.state.known!, id)));
  /** The one a place is on. A session is where it is found. */
  const machineOf = ({ place, on }: Pick<Tab, "place" | "on">): OnMachine | undefined => {
    if (mine(place)) return own;
    const said = on === undefined ? own : machines.find((m) => m.machine === on);
    if (place.at !== "session" || (said && at(said, place.id))) return said;
    return machines.find((m) => at(m, place.id)) ?? said;
  };
  const find_ = useRef(machineOf);
  find_.current = machineOf;
  const go = useCallback((to: Place, on?: string | null) => move(to, on === undefined ? find_.current({ place: to })?.machine : on), [move]);
  const aside = useCallback((to: Place) => beside(to, find_.current({ place: to })?.machine), [beside]);
  const looked = machineOf(tab);
  const place: Place = looked ? tab.place : { at: "overview" };
  const on = place.at === "session" ? place.id : null;
  const there = looked ?? own;

  /** To where a session is looked at already, if it is. */
  const show = (id: string, machine?: string | null) => {
    const open = tabs.find((t) => t.place.at === "session" && t.place.id === id);
    if (open) turn(open.id); else go({ at: "session", id }, machine);
  };
  useEffect(() => {
    if (!wanted) return;
    if (wanted.place.at === "session") show(wanted.place.id, wanted.machine); else go(wanted.place, wanted.machine);
  }, [wanted]);
  useEffect(() => { seen?.(on, there.machine); }, [seen, on, there.machine]);

  // A phone has no machine of its own, so each of them is called by its name.
  const nameOf = (m: OnMachine) => (m.machine !== null ? m.name : phone?.machines()[0]?.name ?? null);
  // Another machine that cannot be had leaves the way back open.
  const away = (m: OnMachine): To[] => (!looking ? [] : phone && m === own ? apart.map((o) => ({ name: `Show ${o.name}`, go: () => looking.begin(o.machine) }))
    : m !== own ? [{ name: "Back to the overview", go: () => go({ at: "overview" }) }] : []);

  // Asked again at every step, because one is connected in a project's settings.
  const [sites_, setJira] = useState<JiraAccount[]>([]);
  const jira = useMemo(() => [...sites_, ...(reach?.accounts ?? [])], [sites_, reach]);
  const connected = link.at === "open";
  useEffect(() => {
    if (!connected) return;
    let left = false;
    deck.jiraAccounts().then((all) => { if (!left) setJira(all); }, () => {});
    return () => { left = true; };
  }, [deck, connected, place]);
  const lists = useMemo(() => new Lists(deck), [deck]);
  const gathered = useSyncExternalStore(lists.watch, lists.read);
  const { all: actions } = useSyncExternalStore(deck.actions.watch, deck.actions.read);
  const synced = useSyncExternalStore(deck.sync.watch, deck.sync.read);
  useEffect(() => { if (connected) void deck.sync.load(); }, [deck, connected]);
  // A plan may have come from another computer.
  useEffect(() => { if (connected && synced?.on) void lists.refresh(); }, [lists, connected, synced]);
  const sites = JSON.stringify(jira.map((a) => [a.id, a.site]));
  useEffect(() => (connected && jira.length ? lists.begin(jira) : undefined), [lists, connected, sites]);
  useEffect(() => { if (connected && jira.length) void lists.begun(everySession); }, [lists, connected, sites, everySession]);

  const [finding, find] = useState(false);
  const [nobody, saidNobody] = useState(false);
  useEffect(() => {
    if (!nobody) return;
    const timer = setTimeout(() => saidNobody(false), 2500);
    return () => clearTimeout(timer);
  }, [nobody]);
  useFinderKeys(() => { if (known) find((was) => !was); }, () => {
    find(false);
    // Around all machines in the order they are listed.
    const to = nextWanting(everySession, on);
    saidNobody(!to);
    if (to) show(to.id);
  });

  const setJiraAgain = () => void deck.jiraAccounts().then(setJira, () => {});
  if (!known || link.at === "failed") {
    return <Ground of={own} elsewhere={nameOf(own)} go={go} looking={looking} to={away(own)} said={null} instead={phone && <PhoneMachines phone={phone} />}>{null}</Ground>;
  }
  // A session that was closed elsewhere leaves nothing to be on.
  const current = place.at === "session" ? at(there, place.id) ?? undefined : undefined;
  const projectOf = place.at === "recipe" || place.at === "browser" || place.at === "code" ? there.workspaces.find((w) => w.id === place.workspace) : undefined;
  // What is on a machine that is not there yet is waited for.
  const here = there.state.known && ((place.at === "session" && !current) || ((place.at === "recipe" || place.at === "browser" || place.at === "code") && !projectOf))
    || (place.at === "list" && (!jira.length || !gathered.lists?.some((l) => l.id === place.id))) || (place.at === "finished" && !gathered.lists) ? OVERVIEW : place;
  /** The one the page is of: the overview is everybody's. */
  const ground = here === OVERVIEW ? own : there;
  const goThere = (to: Place) => go(to, to.at === "session" ? undefined : ground.machine);
  const canChat = known.chats !== null;
  const canTask = known.tasks !== null;
  /** Those with a project from GitHub. */
  const pulled = machines.filter((m) => m.state.known && reachOf(m.deck)?.code.length);
  const abroad = apart.flatMap((m) => m.sessions.map((s) => ({ s, on: m.name, open: () => go({ at: "session", id: s.id }, m.machine) })));
  const work = canTask ? (account: string, card: JiraCard) => {
    const begun = everySession.find((s) => s.task?.issue?.url === card.url);
    return begun
      ? { word: "Open its task", go: () => go({ at: "session", id: begun.id }) }
      : { word: "To a session", go: () => go({ at: "new", workspace: null, several: { picks: [{ account, site: jira.find((a) => a.id === account)!.site, card }], chosen: true } }) };
  } : undefined;
  const several: SeveralOf | undefined = canTask ? (cards, chosen, of) => {
    const picks = cards.filter(({ card }) => !card.state.done && !everySession.some((s) => s.task?.issue?.url === card.url && s.status !== "done"))
      .map(({ account, card }) => ({ account, card, site: jira.find((a) => a.id === account)!.site }));
    if (picks.length < (chosen ? 1 : 2)) return null;
    return { word: "To a session", go: () => go({ at: "new", workspace: null, several: { picks, chosen, of } }) };
  } : undefined;
  const signOf = (t: Pick<Tab, "place" | "on" | "seen">): { name: string; sign: ReactNode } => {
    const { place: p, seen: now } = t;
    const m = machineOf(t);
    if (!m) return { name: "Overview", sign: <Icon name="overview" /> };
    const project = (id?: string | null) => m.workspaces.find((w) => w.id === id)?.name;
    switch (p.at) {
      case "session": {
        const s = at(m, p.id);
        return s ? { name: s.title, sign: <Mark status={s.status} /> } : !m.state.known ? { name: m.name, sign: <Icon name="machine" /> } : { name: "Overview", sign: <Icon name="overview" /> };
      }
      case "work": return { name: now?.name ?? p.source?.name ?? "Work", sign: <Icon name={now?.issue ? "issue" : "board"} /> };
      case "list": return { name: gathered.lists?.find((l) => l.id === p.id)?.name ?? "Overview", sign: <Icon name={p.id === FAVOURITES ? "star" : "checks"} /> };
      case "agents": return { name: "Agents", sign: <Icon name="tree" /> };
      case "resources": return { name: "Resources", sign: <Icon name="machine" /> };
      case "limits": return { name: "Limits", sign: <Icon name="clock" /> };
      case "automations": return { name: "Automations", sign: <Icon name="clock" /> };
      case "memory": return { name: p.file === "new" ? "Write it down" : p.file === "rooms" ? "Rooms for lessons" : (p.file && titleOf(p.file)) || "Memory", sign: <Icon name="memory" /> };
      case "pulls": return { name: p.number ? `${project(p.workspace) ?? "Pull request"} #${p.number}` : "Pull requests", sign: <Icon name="pull" /> };
      case "finished": return { name: "Finished plans", sign: <Icon name="tick" /> };
      case "new": return { name: p.several ? "To a session" : p.workspace ? `New session in ${project(p.workspace)}` : "New session", sign: <Icon name="plus" /> };
      case "recipe": return { name: `Settings of ${project(p.workspace) ?? "a project"}`, sign: <Icon name="recipe" /> };
      case "browser": return { name: `Browser of ${project(p.workspace) ?? "a project"}`, sign: <Icon name="globe" /> };
      case "code": return { name: p.path?.slice(p.path.lastIndexOf("/") + 1) ?? `Code of ${project(p.workspace) ?? "a project"}`, sign: <Icon name="file" /> };
      case "add": return { name: "Add a project", sign: <Icon name="folder" /> };
      case "settings": return { name: "Settings", sign: <Icon name="settings" /> };
      case "sync": return { name: "Sync", sign: <Icon name="again" /> };
      case "machine": return { name: m.name, sign: <Icon name="machine" /> };
      case "machines": return { name: "Machines", sign: <Icon name="machine" /> };
      default: return { name: "Overview", sign: <Icon name="overview" /> };
    }
  };
  /** Everything that has a name, for the finder. What needs the person is first, and then what was begun last. */
  const findable = (written: string): Found[] => {
    const needed = new Set(machines.flatMap((m) => wanting(m.sessions)).map((s) => s.id));
    const begun = machines.flatMap((m) => m.sessions.map((s) => ({ s, m })))
      .sort((a, b) => Number(needed.has(b.s.id)) - Number(needed.has(a.s.id)) || Number(a.s.status === "done") - Number(b.s.status === "done") || b.s.startedMs - a.s.startedMs);
    const page = (to: Place, words = "", first = true, m = own): Found => ({ id: `to ${m.machine ?? ""} ${JSON.stringify(to)}`, ...signOf(placeOn(to, m.machine)), words, first, go: () => go(to, m.machine) });
    const named = jira.length > 0 ? issueIn(written.trim()) : null;
    const others = farOf(known).filter((s) => !everySession.some((e) => e.id === s.id));
    return [
      ...(named ? [{ id: "issue", name: `Open ${named.key}`, about: named.site ?? "In your tracker", sign: <Icon name="issue" />, only: true, go: () => go({ at: "work", issue: named.key, site: named.site }) }] : []),
      ...begun.map(({ s, m }, n): Found => ({
        id: `s ${s.id}`, name: s.title, about: [needed.has(s.id) || s.status === "done" ? STATUS_WORD[s.status] : null, s.workspace?.name, m !== own && m.name].filter(Boolean).join(" · "),
        words: `${STATUS_WORD[s.status]} ${s.task?.issue?.id ?? ""} ${s.task?.copy.branch ?? ""}`, sign: <Mark status={s.status} />, first: needed.has(s.id) || (n < 8 && s.status !== "done"), go: () => show(s.id, m.machine),
      })),
      ...machines.flatMap((m) => [...m.talks].sort((a, b) => b.held!.lastMs - a.held!.lastMs).map((s): Found => ({
        id: `s ${s.id}`, name: s.title, about: [`On ${s.held!.machine}`, s.workspace?.name].filter(Boolean).join(" · "), words: STATUS_WORD[s.status], sign: <Mark status={s.status} />, go: () => show(s.id, m.machine),
      }))),
      ...others.flatMap((s): Found[] => {
        const m = machines.find((m) => m.machine === s.on?.id);
        return m ? [{ id: `f ${s.on?.id} ${s.id}`, name: s.title, about: s.on?.name, sign: <Mark status={s.status} />, go: () => go({ at: "session", id: s.id }, m.machine) }] : [];
      }),
      page({ at: "overview" }), ...(canChat ? [page({ at: "new", workspace: null }, "task chat"), page({ at: "agents" }), page({ at: "resources" }, "memory processes containers ports stop"), page({ at: "limits" }, "usage session week account plan tokens")] : []), page({ at: "work" }, "board issues jira github"),
      ...(canChat ? [page({ at: "automations" }, "scenarios schedule"), page({ at: "memory" }, "notes facts lessons")] : []),
      ...(pulled.length ? [page({ at: "pulls" }, "github pr", true, pulled[0])] : []),
      ...(jira.length ? [FAVOURITES, ...(gathered.lists ?? []).map((l) => l.id).filter((id) => id !== FAVOURITES)].filter((id) => gathered.lists?.some((l) => l.id === id)).map((id): Found => ({ ...page({ at: "list", id }, "plan", false), about: "Plan" })) : []),
      ...machines.flatMap((m) => {
        const [chats, tasks] = [!!m.state.known?.chats, !!m.state.known?.tasks];
        const about = m === own ? "Project" : `Project on ${m.name}`;
        return m.workspaces.filter((w) => w.path).flatMap((w): Found[] => [
          ...(chats ? [{ ...page({ at: "new", workspace: w.id }, "task chat project", false, m), about }] : []),
          { ...page({ at: "code", workspace: w.id }, "files project", false, m), name: `Code of ${w.name}`, about },
          ...((m === own && actions?.find((a) => a.workspaceId === w.id)?.actions) || []).map((a): Found => ({
            id: `a ${w.id} ${a.id}`, name: `Run ${a.name}`, about: w.name, words: `action command ${a.command}`, sign: <Icon name="play" />,
            // Refused while it runs already, and that is where it is to be seen.
            go: () => { void deck.actions.run(w.id, a.id).catch(() => {}); go({ at: "recipe", workspace: w.id }); },
          })),
          ...(tasks ? [{ ...page({ at: "recipe", workspace: w.id }, "recipe rules project", false, m), about }] : []),
          ...(chats && !phone ? [{ ...page({ at: "browser", workspace: w.id }, "web project", false, m), about }] : []),
        ]);
      }),
      ...(many ? machines.map((m): Found => ({ ...page({ at: "machine" }, "settings", false, m), about: "Machine" })) : []),
      page({ at: "add" }, "folder clone repository", false), ...(looking ? [page({ at: "machines" }, "remote pair", false)] : []), ...(synced?.on || synced?.server ? [page({ at: "sync" }, "computers cloud vault encrypted recovery", false)] : []), page({ at: "settings" }, "theme size notifications"),
    ];
  };
  /** Where else something can begin than on the machine whose page this is. */
  const elsewhere = many ? { here: there.name, others: machines.filter((m) => m !== there && m.state.known?.chats).map((m) => ({ name: m.name, workspaces: m.workspaces, go: (workspace: string) => go({ at: "new", workspace }, m.machine), add: () => go({ at: "add" }, m.machine) })) } : undefined;
  const placed: Placed[] = machines.flatMap((m) => m.sessions.map((session) => ({ session, deck: m.deck, on: many ? m.name : null, go: () => go({ at: "session", id: session.id }, m.machine) })));
  const page = (() => {
    const { deck, sessions, workspaces, state: { known } } = there;
    if (!known) return null;
    switch (here.at) {
      case "new": return here.several ? (
        <Give key={here.several.picks.map((p) => p.card.url).join(" ")} several={here.several} machines={machines} deck={own.deck}
          fresh={(workspace, machine) => go({ at: "new", workspace }, machine)} open={(id, machine) => go({ at: "session", id }, machine)} />
      ) : (
        <NewSession key={here.workspace} deck={deck} workspaces={workspaces} workspace={here.workspace} started={(id) => go({ at: "session", id }, there.machine)} machines={elsewhere} add={() => goThere({ at: "add" })} />
      );
      case "recipe": return projectOf && <RecipePage key={projectOf.id} deck={deck} workspace={projectOf} />;
      case "browser": return projectOf && <BrowserPage key={projectOf.id} deck={deck} workspace={projectOf} from={here.from} go={goThere} />;
      case "code": {
        const task = here.task ? sessions.find((s) => s.task?.id === here.task) : undefined;
        return projectOf && (
          <Suspense fallback={null}>
            <CodePage key={`${tabOn} ${here.task ?? projectOf.id}`} deck={deck} of={here.task ? { task: here.task } : { workspaceId: projectOf.id }} place={here} go={goThere}
              name={task?.title ?? projectOf.name} sub={task?.task ? `The task's copy, on ${task.task.copy.branch}` : projectOf.path} root={task?.task?.copy.path ?? projectOf.path}
              back={task && (() => goThere({ at: "session", id: task.id }))} />
          </Suspense>
        );
      }
      case "add": return (
        <AddProject key={here.workspace} deck={deck} known={workspaces.find((w) => w.id === here.workspace)}
          machine={nameOf(there) ?? undefined} machines={here.workspace ? undefined : elsewhere} accounts={reachOf(deck)?.accounts ?? []} near={workspaces}
          added={(w) => goThere({ at: "new", workspace: w.id })} />
      );
      case "agents": return <AgentsPage deck={deck} sessions={sessions} />;
      case "resources": return <ResourcesPage deck={deck} sessions={sessions} heavy={known.heavy ?? []} machine={known.machine} now={now} go={goThere} />;
      case "limits": return <LimitsPage key={there.machine} deck={deck} machine={many ? there.name : null} runtime={here.runtime} sessions={there.sessions} now={now} go={goThere} />;
      case "automations": return <AutomationsPage deck={deck} id={here.id} run={here.run} workspaces={workspaces} sessions={sessions} now={now} go={goThere} />;
      case "memory": return <MemoryPage key={`${tabOn} ${here.file ?? ""}`} deck={deck} file={here.file} workspaces={workspaces} now={now} go={goThere} />;
      case "pulls": return <PullsPage key={`${tabOn} ${here.workspace} ${here.number}`} deck={deck} reach={reachOf(deck)} workspace={here.workspace} number={here.number} workspaces={workspaces} sessions={sessions} now={now} go={goThere} />;
      case "work": return null;
      case "list": return <ListPage key={here.id} deck={deck} id={here.id} fresh={here.fresh} accounts={jira} sessions={everySession} now={now} go={go} work={work} several={several} />;
      case "finished": return <FinishedPlans go={go} />;
      case "machine": return looking ? <MachinePage of={there} own={there === own} looking={looking} go={goThere} pulls={pulled.includes(there)} /> : null;
      case "settings": return <SettingsPage deck={deck} reach={reach} lookAgain={() => lookAtGithub(deck)} changed={setJiraAgain} workspaces={workspaces.filter((w) => w.path)} machines={looking ? machines : undefined} own={own} keep={phone && looking ? (m) => looking.begin(m, true) : undefined} go={go} />;
      case "sync": return <SyncPage deck={deck} workspaces={workspaces} near={looking && !phone ? looking.machines.read().hosts : []} />;
      case "machines": return looking ? <MachinesPage looking={looking} go={go} /> : null;
      default: return current?.kind === "chat" ? <ChatPage key={current.id} deck={deck} session={current} canTask={known.tasks !== null} go={goThere} />
        : current?.kind === "elsewhere" ? <TalkPage key={current.id} deck={deck} session={current} now={now} go={goThere} />
        : narrow ? null : <Overview placed={placed} projects={own.workspaces} sessions={own.sessions} abroad={abroad} machine={own.state.known!.machine} deck={own.deck} canChat={canChat} now={now} go={go} />;
    }
  })();
  const said = nobody ? (
          <p className="notice glass" role="status">Nobody needs you now.</p>
        ) : gathered.done ? (
          <p className="notice glass" role="status">{gathered.done.said}<Button look="edged" onClick={gathered.done.undo}>Undo</Button></p>
        ) : gathered.problem && here.at !== "list" ? (
          <p className="notice glass" role="alert"><Mark status="failed" label={false} />{gathered.problem}<Button look="edged" onClick={lists.calm}>Close</Button></p>
        ) : update.version && here.at !== "session" && !update.put && state.link.at === "open" && !state.problem ? <UpdateNotice />
        : null;
  /** The machines a page that is of one at a time can be of. */
  const which = OF_ONE.includes(here.at) ? machines.filter((m) => m === there || (here.at === "pulls" ? pulled.includes(m) : m.state.known?.chats)) : [];
  const stage = <>
        {/* Work is kept as it was left, to come back to the same place. */}
        {tabs.filter((t) => t.work).map((t) => {
          const from = gathered.lists?.find((l) => l.id === t.work!.from);
          const away = t.id !== tabOn || here.at !== "work";
          return (
            <div key={t.id} className="kept" data-away={away || undefined}>
              <Away value={away}>
                <WorkPage deck={deck} accounts={jira} reach={reach} look={() => lookAtGithub(deck)} changed={setJiraAgain} now={now} asked={t.work} seen={(s) => tell(t.id, s)} work={work} several={several} from={from && { to: from.name, go: () => go({ at: "list", id: from.id }) }} />
              </Away>
            </div>
          );
        })}
        {which.length > 1 && (
          <div className="which" role="group" aria-label="Machine">
            {which.map((m) => <button key={m.machine ?? ""} type="button" aria-pressed={m === there} onClick={() => go({ at: here.at } as Place, m.machine)}>{m.name}</button>)}
          </div>
        )}
        <Ground key={ground.machine ?? ""} of={ground} elsewhere={nameOf(ground)} go={go} looking={looking} to={away(ground)} said={narrow || said}>{page}</Ground>
  </>;
  const notice = said ?? (narrow ? <Notice state={ground.state} retry={() => void ground.deck.refresh()} /> : null);
  const ways = (): [string, Way[]][] => {
    const way = (to: Place, name?: string, m = own): Way => { const of = signOf(placeOn(to, m.machine)); return { sign: of.sign, name: name ?? of.name, go: () => go(to, m.machine) }; };
    return [
      ["", [...(jira.length || canChat ? [way({ at: "work" })] : []), ...(pulled.length ? [way({ at: "pulls" }, undefined, pulled[0])] : []), ...(canChat ? [way({ at: "agents" }), way({ at: "resources" }), way({ at: "automations" }), way({ at: "memory" })] : [])]],
      ["Plans", jira.length ? (gathered.lists ?? []).map((l) => way({ at: "list", id: l.id })) : []],
      ...machines.map((m): [string, Way[]] => [many ? `Projects on ${m.name}` : "Projects", !m.state.known ? [] : [
        ...(m.state.known.tasks ? m.workspaces.filter((w) => w.path).map((w) => ({ ...way({ at: "recipe", workspace: w.id }, w.name, m), sign: <Badge of={w} among={m.workspaces} /> })) : []),
        { ...way({ at: "add" }, undefined, m), sign: <Icon name="plus" /> },
      ]]),
      ["Cowork", [...(many ? machines.map((m) => way({ at: "machine" }, `Settings of ${m.name}`, m)) : []), ...(looking ? [way({ at: "machines" })] : []), ...(synced?.on ? [way({ at: "sync" })] : []), way({ at: "settings" })]],
    ];
  };
  return (
    <ListsIn value={lists}>
    <Aside value={aside}>
    <Updates value={update}>
    {narrow ? (
      <Phone machines={machines} current={ground.machine} place={here} deck={deck} now={now} ways={ways()} canChat={canChat} go={go} find={() => find(true)} notice={notice}>
        {stage}
      </Phone>
    ) : (
    <div className="shell">
      {jira.length > 0 && <PasteIssue open={({ key, site }) => { if (!site || jira.some((a) => a.site === site)) go({ at: "work", issue: key, site }); }} />}
      <Sidebar machines={machines} own={own} grouped={!!looking} on={ground.machine} far={farOf(known)} canChat={canChat} synced={wants(synced)} listed={jira.length > 0} hosted={pulled[0]?.machine}
        place={current && here.at === "session" ? { at: "session", id: current.id } : here} go={go} find={() => find(true)} />
      <main className={`stage${tabs.length > 1 ? " tabbed" : ""}`}>
        {tabs.length > 1 && <TabStrip tabs={tabs} on={tabOn} look={signOf} turn={turn} close={close} />}
        <div className="on-stage" data-which={which.length > 1 || undefined}>
        {stage}
        </div>
        {notice}
      </main>
    </div>
    )}
    {finding && <Finder from={findable} close={() => find(false)} />}
    </Updates>
    </Aside>
    </ListsIn>
  );
}
