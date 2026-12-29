import { lazy, Suspense, useCallback, useContext, useEffect, useMemo, useState, useSyncExternalStore, type ReactNode } from "react";
import { AddProject } from "./AddProject";
import { AgentsPage } from "./Agents";
import { AutomationsPage } from "./AutomationsPage";
import { Others } from "./Started";
import { FilesOf } from "./attach";
import { useNoStrayDrops } from "./drop-files";
import type { Deck, DeckState } from "./deck";
import type { JiraCard } from "./jira-board";
import { Elsewhere, usePages } from "./elsewhere";
import { NOWHERE } from "./everywhere";
import { BrowserPage } from "./BrowserPage";
import { ChatPage } from "./ChatPage";
import { Connecting, Failed, type To } from "./Link";
import { MachineLine, MachinesPage, wayTo, type Looking } from "./Machines";
import { Ports } from "./Ports";
import { OpenLink } from "./Markdown";
import { farOf, nextWanting, sessionsOf, talksOf, wentOn, wanting, STATUS_WORD, type Goal, type JiraAccount, type Session } from "./model";
import type { Placed } from "./Pool";
import { NewSession } from "./NewSession";
import { New } from "./New";
import { Give } from "./Give";
import { StartSeveral, type Picked, type Several } from "./StartSeveral";
import { ResourcesPage } from "./Resources";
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
import { issueIn, NO_REACH, type Reach } from "./github";
import { WorkPage } from "./WorkPage";
import { FAVOURITES, idOf, Lists, ListsIn } from "./lists";
import { FinishedPlans, ListPage } from "./ListPage";
import { PlanIn, type Planning } from "./Plan";
import { PlannedPage } from "./PlannedPage";
import { MemoryPage } from "./MemoryPage";
import { titleOf } from "./memory";
import { PullsPage } from "./PullsPage";
import { SessionPage } from "./SessionPage";
import { Sidebar } from "./Sidebar";
import { TabStrip } from "./TabStrip";
import { Aside, Away, useTabs, type Tab } from "./tabs";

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
  | { at: "resources" }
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
  | { at: "new"; workspace: string | null; chat?: Session; joining?: Session; jira?: Picked; several?: Several; /** What a chat is to begin with, and where that is kept as a draft. */ ask?: { id: string; text: string } }
  | { at: "recipe"; workspace: string }
  /** `from`: the session it was opened from, which is told what is pointed at. */
  | { at: "browser"; workspace: string; from?: string }
  /** The files of a project, or of a task's copy of it. */
  | { at: "code"; workspace: string; task?: string; path?: string; line?: number; on?: string }
  /** `workspace`: one that has no folder on this machine yet. */
  | { at: "add"; workspace?: string }
  | { at: "machines" }
  | { at: "sync" }
  /** Of the window and the machine; those of a project are `recipe`. */
  | { at: "settings" };

/** Choose among some issues which to start together. None if there are not two to start. */
export type SeveralOf = (cards: { account: string; card: JiraCard }[], chosen: boolean, of?: string) => { word: string; go: () => void } | null;

/** With the editor in it, which nothing else needs. */
const CodePage = lazy(() => import("./CodePage"));

const OVERVIEW: Place = { at: "overview" };

/** `looking`: which machine this is, where there are others to look at. */
export function App({ deck, looking, wanted, seen }: {
  deck: Deck;
  looking?: Looking;
  /** What was asked for from outside, each time anew. */
  wanted?: { place: Place } | null;
  /** Told which session is on the screen. */
  seen?: (session: string | null) => void;
}) {
  const state = useSyncExternalStore(deck.watch, deck.read);
  const { tabs, on: tabOn, tab, go, aside, turn, close, tell } = useTabs(`cowork.tabs.${looking?.current ?? "here"}`, wanted?.place ?? null);
  const place = tab.place;
  useEffect(() => {
    if (!wanted) return;
    const to = wanted.place;
    const there = to.at === "session" && tabs.find((t) => t.place.at === "session" && t.place.id === to.id);
    if (there) turn(there.id); else go(to);
  }, [wanted]);
  const on = place.at === "session" ? place.id : null;
  useEffect(() => { seen?.(on); }, [seen, on]);
  const now = useNow();
  const narrow = useNarrow();
  useNoStrayDrops();
  useAppearance(deck.host);
  const { link, known } = state;
  const sessions = useMemo(() => (known ? sessionsOf(known) : []), [known]);
  const talks = useMemo(() => (known ? talksOf(known) : []), [known]);
  const all = looking?.all ?? NOWHERE;
  const machines = useSyncExternalStore(all.watch, all.read);
  const apart = machines.filter((m) => m.machine !== looking?.current);
  /** The sessions of the machines that are not looked at. */
  const abroad = apart.flatMap((m) => m.sessions.map((s) => ({ s, on: m.name, open: () => looking!.visit(m.machine, { at: "session", id: s.id }) })));
  /** The copies, but for those whose own machine is here as well. */
  const copies = machines.find((m) => m.machine === looking?.current)?.talks ?? talks;
  /** The session of a place, wherever it is held. */
  const at = (id: string) => sessions.find((s) => s.id === id) ?? talks.find((s) => s.id === id) ?? (known && [...sessions, ...talks].find((s) => s.id === wentOn(known, id)));
  const { phone } = deck.host;
  // A phone has no machine of its own, so each of them is called by its name.
  const elsewhere = looking?.current ? looking.machines.read().hosts.find((h) => h.id === looking.current)?.name ?? "the other machine" : phone?.machines()[0]?.name ?? null;
  // Another machine that cannot be had leaves the way back to this one open.
  const to: To[] = !looking ? [] : phone ? apart.map((m) => ({ name: `Show ${m.name}`, go: () => looking.choose(m.machine) }))
    : looking.current ? [{ name: "Back to this machine", go: () => looking.choose(null) }] : [];
  const pages = usePages(deck.host, elsewhere);
  const others = useMemo(() => ({
    sessions,
    far: known ? farOf(known) : [],
    waiting: known?.far?.waiting ?? [],
    open: (id: string, on?: { id: string }) => {
      if (!on) return () => go({ at: "session", id });
      const to = looking && wayTo(looking.machines.read(), on.id);
      return to === undefined ? null : () => looking!.visit(to, { at: "session", id });
    },
  }), [sessions, known, looking, go]);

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
  const synced = useSyncExternalStore(deck.sync.watch, deck.sync.read);
  useEffect(() => { if (connected) void deck.sync.load(); }, [deck, connected]);
  // A plan may have come from another computer.
  useEffect(() => { if (connected && synced?.on) void lists.refresh(); }, [lists, connected, synced]);
  const sites = JSON.stringify(jira.map((a) => [a.id, a.site]));
  useEffect(() => (connected && jira.length ? lists.begin(jira) : undefined), [lists, connected, sites]);
  useEffect(() => { if (connected && jira.length) void lists.begun(sessions); }, [lists, connected, sites, sessions]);

  // How far a goal of a tracker is, is asked until it is done there.
  const followed = JSON.stringify((known?.goals ?? []).filter((g) => {
    if (!g.item) return false;
    const card = gathered.cards[idOf(g.item)];
    return (card !== null && !card?.state.done) || sessions.some((s) => s.task?.goal === g.id && s.status !== "done");
  }).map((g) => ({ site: g.item!.site, key: g.item!.key })));
  useEffect(() => { if (connected && jira.length) lists.follow(JSON.parse(followed) as { site: string; key: string }[]); }, [lists, connected, sites, followed]);

  const [finding, find] = useState(false);
  const [nobody, saidNobody] = useState(false);
  useEffect(() => {
    if (!nobody) return;
    const timer = setTimeout(() => saidNobody(false), 2500);
    return () => clearTimeout(timer);
  }, [nobody]);
  /** To where a session is looked at already, if it is. */
  const show = (id: string) => {
    const there = tabs.find((t) => t.place.at === "session" && t.place.id === id);
    if (there) turn(there.id); else go({ at: "session", id });
  };
  useFinderKeys(() => { if (known) find((was) => !was); }, () => {
    find(false);
    // Around all machines in the order they are listed.
    const to = nextWanting(machines.length ? machines.flatMap((m) => m.sessions) : sessions, on);
    saidNobody(!to);
    const away = to && abroad.find((a) => a.s.id === to.id);
    if (away) away.open(); else if (to) show(to.id);
  });

  if (link.at === "failed") return <Failed why={link.why} retry={() => void deck.connect()} to={to} machine={elsewhere}>{phone && <PhoneMachines phone={phone} />}</Failed>;
  if (!known) {
    return state.problem
      ? <Failed why={{ kind: "refused", message: state.problem }} retry={() => void deck.connect()} to={to} machine={elsewhere} />
      : <Connecting to={to} />;
  }
  // A session that was closed elsewhere leaves nothing to be on.
  const current = place.at === "session" ? at(place.id) ?? undefined : undefined;
  const projectOf = place.at === "recipe" || place.at === "browser" || place.at === "code" ? known.workspaces.find((w) => w.id === place.workspace) : undefined;
  const here = (place.at === "session" && !current) || ((place.at === "recipe" || place.at === "browser" || place.at === "code") && !projectOf)
    || (place.at === "list" && (!jira.length || !gathered.lists?.some((l) => l.id === place.id))) || (place.at === "finished" && !gathered.lists) ? OVERVIEW : place;
  const canChat = known.chats !== null;
  const canTask = known.tasks !== null;
  const goals = (known.goals ?? []).map((g): Goal => {
    if (!g.item) return g;
    const [card, far] = [gathered.cards[idOf(g.item)], gathered.parts[idOf(g.item)]];
    return { ...g, title: card?.title ?? g.title, far, closable: !!card && !card.state.done && !!far?.total && far.done === far.total };
  });
  // A task is shown as its first agent's conversation, or as planned.
  const goTask = (task: string) => {
    const to = sessions.find((s) => s.task?.id === task && !s.agent);
    if (to) go({ at: "session", id: to.id });
  };
  /** A tracker's is shown there. One of a chat's plan is shown by what is next in it. */
  const openGoal = (g: Goal) => {
    if (g.item && jira.some((a) => a.site === g.item!.site)) return go({ at: "work", issue: g.item.key, site: g.item.site });
    const of = g.tasks.map((t) => sessions.find((s) => s.task?.id === t && !s.agent)).filter((s): s is Session => !!s);
    const next = of.find((s) => s.status !== "done") ?? of[0];
    if (next) go({ at: "session", id: next.id });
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
  // Where there are sessions with a pool, an issue goes to one of them.
  const given = !!known.pools;
  const work = canTask ? (account: string, card: JiraCard) => {
    const begun = sessions.find((s) => s.task?.issue?.url === card.url && !s.agent);
    return begun
      ? { word: "Open its task", go: () => go({ at: "session", id: begun.id }) }
      : given ? { word: "To a session", go: () => go({ at: "new", workspace: null, several: { picks: [{ account, site: jira.find((a) => a.id === account)!.site, card }], chosen: true } }) }
      : { word: "Start work", go: () => go({ at: "new", workspace: null, jira: { account, site: jira.find((a) => a.id === account)!.site, card } }) };
  } : undefined;
  const several: SeveralOf | undefined = canTask && known.queues ? (cards, chosen, of) => {
    const picks = cards.filter(({ card }) => !card.state.done && !sessions.some((s) => s.task?.issue?.url === card.url && s.status !== "done"))
      .map(({ account, card }) => ({ account, card, site: jira.find((a) => a.id === account)!.site }));
    if (picks.length < (given && chosen ? 1 : 2)) return null;
    return { word: given ? "To a session" : chosen ? "Start work" : "Start several", go: () => go({ at: "new", workspace: null, several: { picks, chosen, of } }) };
  } : undefined;
  const signOf = ({ place: p, seen: now }: Tab): { name: string; sign: ReactNode } => {
    const project = (id?: string | null) => known.workspaces.find((w) => w.id === id)?.name;
    switch (p.at) {
      case "session": {
        const s = at(p.id);
        return s ? { name: s.title, sign: <Mark status={s.status} /> } : { name: "Overview", sign: <Icon name="overview" /> };
      }
      case "work": return { name: now?.name ?? p.source?.name ?? "Work", sign: <Icon name={now?.issue ? "issue" : "board"} /> };
      case "list": return { name: gathered.lists?.find((l) => l.id === p.id)?.name ?? "Overview", sign: <Icon name={p.id === FAVOURITES ? "star" : "checks"} /> };
      case "agents": return { name: "Agents", sign: <Icon name="tree" /> };
      case "resources": return { name: "Resources", sign: <Icon name="machine" /> };
      case "automations": return { name: "Automations", sign: <Icon name="clock" /> };
      case "memory": return { name: p.file === "new" ? "Write it down" : p.file === "rooms" ? "Rooms for lessons" : (p.file && titleOf(p.file)) || "Memory", sign: <Icon name="memory" /> };
      case "pulls": return { name: p.number ? `${project(p.workspace) ?? "Pull request"} #${p.number}` : "Pull requests", sign: <Icon name="pull" /> };
      case "finished": return { name: "Finished plans", sign: <Icon name="tick" /> };
      case "new": return { name: p.several ? (given ? "To a session" : "Start several") : p.workspace ? `New in ${project(p.workspace)}` : "New", sign: <Icon name="plus" /> };
      case "recipe": return { name: `Settings of ${project(p.workspace) ?? "a project"}`, sign: <Icon name="recipe" /> };
      case "browser": return { name: `Browser of ${project(p.workspace) ?? "a project"}`, sign: <Icon name="globe" /> };
      case "code": return { name: p.path?.slice(p.path.lastIndexOf("/") + 1) ?? `Code of ${project(p.workspace) ?? "a project"}`, sign: <Icon name="file" /> };
      case "add": return { name: "Add a project", sign: <Icon name="folder" /> };
      case "settings": return { name: "Settings", sign: <Icon name="settings" /> };
      case "sync": return { name: "Sync", sign: <Icon name="again" /> };
      case "machines": return { name: "Machines", sign: <Icon name="machine" /> };
      default: return { name: "Overview", sign: <Icon name="overview" /> };
    }
  };
  /** Everything that has a name, for the finder. What needs the person is first, and then what was begun last. */
  const findable = (written: string): Found[] => {
    const needed = new Set(wanting(sessions).map((s) => s.id));
    const begun = [...sessions].sort((a, b) => Number(needed.has(b.id)) - Number(needed.has(a.id)) || Number(a.status === "done") - Number(b.status === "done") || b.startedMs - a.startedMs);
    const page = (to: Place, words = "", first = true): Found => ({ id: `to ${JSON.stringify(to)}`, ...signOf({ id: 0, place: to }), words, first, go: () => go(to) });
    const named = jira.length > 0 ? issueIn(written.trim()) : null;
    return [
      ...(named ? [{ id: "issue", name: `Open ${named.key}`, about: named.site ?? "In your tracker", sign: <Icon name="issue" />, only: true, go: () => go({ at: "work", issue: named.key, site: named.site }) }] : []),
      ...begun.map((s, n): Found => ({
        id: `s ${s.id}`, name: s.title, about: [needed.has(s.id) || s.status === "done" ? STATUS_WORD[s.status] : null, s.workspace?.name].filter(Boolean).join(" · "),
        words: `${STATUS_WORD[s.status]} ${s.task?.issue?.id ?? ""} ${s.task?.copy.branch ?? ""}`, sign: <Mark status={s.status} />, first: needed.has(s.id) || (n < 8 && s.status !== "done"), go: () => show(s.id),
      })),
      ...abroad.map(({ s, on, open }): Found => ({
        id: `s ${s.id}`, name: s.title, about: [STATUS_WORD[s.status], s.workspace?.name, on].filter(Boolean).join(" · "), words: s.task?.issue?.id,
        sign: <Mark status={s.status} />, first: !!wanting([s]).length, go: open,
      })),
      ...apart.flatMap((m) => m.workspaces.filter((w) => w.path && m.state.known?.chats).map((w): Found => ({
        id: `w ${m.machine} ${w.id}`, name: `New in ${w.name}`, about: `Project on ${m.name}`, words: "task chat session project", sign: <Icon name="plus" />, go: () => looking!.visit(m.machine, { at: "new", workspace: w.id }),
      }))),
      ...[...copies].sort((a, b) => b.held!.lastMs - a.held!.lastMs).map((s): Found => ({
        id: `s ${s.id}`, name: s.title, about: [`On ${s.held!.machine}`, s.workspace?.name].filter(Boolean).join(" · "), words: STATUS_WORD[s.status], sign: <Mark status={s.status} />, go: () => show(s.id),
      })),
      ...others.far.filter((s) => !abroad.some((a) => a.s.id === s.id)).flatMap((s): Found[] => { const to = others.open(s.id, s.on); return to ? [{ id: `f ${s.on?.id} ${s.id}`, name: s.title, about: s.on?.name, sign: <Mark status={s.status} />, go: to }] : []; }),
      page({ at: "overview" }), ...(canChat ? [page({ at: "new", workspace: null }, "task chat session"), page({ at: "agents" }), page({ at: "resources" }, "memory processes containers ports limits stop")] : []), page({ at: "work" }, "board issues jira github"),
      ...(canChat ? [page({ at: "automations" }, "scenarios schedule"), page({ at: "memory" }, "notes facts lessons")] : []),
      ...(reach?.code.length ? [page({ at: "pulls" }, "github pr")] : []),
      ...(jira.length ? [FAVOURITES, ...(gathered.lists ?? []).map((l) => l.id).filter((id) => id !== FAVOURITES)].filter((id) => gathered.lists?.some((l) => l.id === id)).map((id): Found => ({ ...page({ at: "list", id }, "plan", false), about: "Plan" })) : []),
      ...goals.map((g): Found => ({ id: `g ${g.id}`, name: g.title, about: "Goal", sign: <Icon name="goal" />, go: () => openGoal(g) })),
      ...known.workspaces.filter((w) => w.path).flatMap((w): Found[] => [
        ...(canChat ? [{ ...page({ at: "new", workspace: w.id }, "task chat session project", false), about: "Project" }] : []),
        { ...page({ at: "code", workspace: w.id }, "files project", false), name: `Code of ${w.name}`, about: "Project" },
        ...(canTask ? [{ ...page({ at: "recipe", workspace: w.id }, "recipe rules project", false), about: "Project" }] : []),
        ...(canChat && !phone ? [{ ...page({ at: "browser", workspace: w.id }, "web project", false), about: "Project" }] : []),
      ]),
      page({ at: "add" }, "folder clone repository", false), ...(looking ? [page({ at: "machines" }, "remote pair", false)] : []), ...(synced?.on || synced?.server ? [page({ at: "sync" }, "computers cloud vault encrypted recovery", false)] : []), page({ at: "settings" }, "theme size notifications"),
    ];
  };
  const many = machines.length > 1 ? { here: machines.find((m) => m.machine === looking!.current)?.name ?? "This machine", others: apart.filter((m) => m.state.known?.chats).map((m) => ({ name: m.name, workspaces: m.workspaces, go: (workspace: string) => looking!.visit(m.machine, { at: "new", workspace }), add: () => looking!.visit(m.machine, { at: "add" }) })) } : undefined;
  const placed: Placed[] = (machines.length ? machines : [{ machine: null, name: "", deck, sessions }]).flatMap((m) => m.sessions.map((session) => ({
    session, deck: m.deck, on: machines.length > 1 ? m.name : null,
    go: () => { const to: Place = { at: "session", id: session.id }; if (!machines.length || m.machine === looking?.current) go(to); else looking!.visit(m.machine, to); },
  })));
  const stage = <>
        {/* Work is kept as it was left, to come back to the same place. */}
        {tabs.filter((t) => t.work).map((t) => {
          const from = gathered.lists?.find((l) => l.id === t.work!.from);
          const away = t.id !== tabOn || here.at !== "work";
          return (
            <div key={t.id} className="kept" data-away={away || undefined}>
              <Away value={away}>
                <WorkPage deck={deck} accounts={jira} reach={reach} look={lookAtGithub} changed={() => void deck.jiraAccounts().then(setJira, () => {})} now={now} asked={t.work} seen={(s) => tell(t.id, s)} work={work} several={several} from={from && { to: from.name, go: () => go({ at: "list", id: from.id }) }} />
              </Away>
            </div>
          );
        })}
        {here.at === "new" && here.several && given ? (
          <Give key={here.several.picks.map((p) => p.card.url).join(" ")} several={here.several} workspaces={known.workspaces.filter((w) => w.path)} sessions={sessions} deck={deck}
            fresh={(workspace) => go({ at: "new", workspace })} open={(id) => go({ at: "session", id })} />
        ) : here.at === "new" && here.several ? (
          <StartSeveral key={here.several.picks.map((p) => p.card.url).join(" ")} several={here.several} workspaces={known.workspaces.filter((w) => w.path)} deck={deck} codeOf={deck.jiraCode}
            started={(task) => { const s = sessionsOf(deck.read().known!).find((s) => s.task?.id === task && !s.agent); go(s ? { at: "session", id: s.id } : OVERVIEW); }}
            talk={async (what, text) => go({ at: "session", id: await deck.start(what, text) })} />
        ) : here.at === "new" && known.pools && !here.ask && !here.joining && !here.chat && !here.jira ? (
          <NewSession key={here.workspace} deck={deck} workspaces={known.workspaces} workspace={here.workspace} started={(id) => go({ at: "session", id })} machines={many} add={() => go({ at: "add" })} />
        ) : here.at === "new" ? (
          <New ask={here.ask} key={here.ask?.id ?? here.joining?.id ?? here.chat?.id ?? here.jira?.card.key ?? here.workspace} workspaces={known.workspaces} workspace={here.workspace} chat={here.chat}
            joining={here.joining} deck={deck} canTask={canTask}
            start={async (what, text, files) => go({ at: "session", id: await deck.start(what, text, files) })}
            join={async (task, text, files) => go({ at: "session", id: await deck.addAgent(task, text, files) })} issues={deck.listIssues} jira={here.jira} codeOf={deck.jiraCode} back={(issue, site) => go({ at: "work", issue, site })}
            settle={(workspace) => go({ at: "recipe", workspace })}
            machines={many} />
        ) : here.at === "recipe" && projectOf ? <RecipePage key={projectOf.id} deck={deck} workspace={projectOf} />
          : here.at === "browser" && projectOf ? <BrowserPage key={projectOf.id} deck={deck} workspace={projectOf} from={here.from} go={go} />
          : here.at === "code" && projectOf ? (() => {
            const task = here.task ? sessions.find((s) => s.task?.id === here.task && !s.agent) : undefined;
            return (
              <Suspense fallback={null}>
                <CodePage key={`${tabOn} ${here.task ?? projectOf.id}`} deck={deck} of={here.task ? { task: here.task } : { workspaceId: projectOf.id }} place={here} go={go}
                  name={task?.title ?? projectOf.name} sub={task?.task ? `The task's copy, on ${task.task.copy.branch}` : projectOf.path} root={task?.task?.copy.path ?? projectOf.path}
                  back={task && (() => go({ at: "session", id: task.id }))} />
              </Suspense>
            );
          })()
          : here.at === "add" ? (
            <AddProject key={here.workspace} deck={deck} known={known.workspaces.find((w) => w.id === here.workspace)}
              machine={elsewhere ?? undefined} machines={here.workspace ? undefined : many} accounts={reach?.accounts ?? []} near={known.workspaces}
              added={(w) => go(known.pools ? { at: "new", workspace: w.id } : canTask ? { at: "recipe", workspace: w.id } : { at: "new", workspace: w.id })} />
          )
          : here.at === "agents" ? <AgentsPage deck={deck} sessions={sessions} />
          : here.at === "resources" ? <ResourcesPage deck={deck} sessions={sessions} heavy={known.heavy ?? []} machine={known.machine} now={now} go={go} />
          : here.at === "automations" ? <AutomationsPage deck={deck} id={here.id} run={here.run} workspaces={known.workspaces} sessions={sessions} now={now} go={go} />
          : here.at === "memory" ? <MemoryPage key={`${tabOn} ${here.file ?? ""}`} deck={deck} file={here.file} workspaces={known.workspaces} now={now} go={go} />
          : here.at === "pulls" ? <PullsPage key={`${tabOn} ${here.workspace} ${here.number}`} deck={deck} reach={reach} workspace={here.workspace} number={here.number} workspaces={known.workspaces} sessions={sessions} now={now} go={go} />
          : here.at === "work" ? null
          : here.at === "list" ? <ListPage key={here.id} deck={deck} id={here.id} fresh={here.fresh} accounts={jira} sessions={sessions} now={now} go={go} work={work} several={several} />
          : here.at === "finished" ? <FinishedPlans go={go} />
          : here.at === "settings" ? <SettingsPage deck={deck} reach={reach} lookAgain={lookAtGithub} changed={() => void deck.jiraAccounts().then(setJira, () => {})} workspaces={known.workspaces.filter((w) => w.path)} machines={!!looking} go={go} />
          : here.at === "sync" ? <SyncPage deck={deck} workspaces={known.workspaces} near={looking && !looking.current && !phone ? looking.machines.read().hosts : []} />
          : here.at === "machines" && looking ? <MachinesPage looking={looking} />
          : current?.kind === "chat" ? (
            <PlanIn.Provider value={planning}>
              <ChatPage key={current.id} deck={deck} session={current} canTask={canTask} go={go} />
            </PlanIn.Provider>
          )
          : current?.kind === "elsewhere" ? <TalkPage key={current.id} deck={deck} session={current} now={now} go={go} />
          : current?.kind === "planned" ? (
            <PlannedPage key={current.id} deck={deck} session={current} sessions={sessions}
              goal={goals.find((g) => g.id === current.task?.goal) ?? null} queue={known.queues?.find((q) => q.tasks.includes(current.task!.id)) ?? null} goTask={goTask} started={(id) => go({ at: "session", id })} />
          )
          : current ? <SessionPage key={current.id} deck={deck} session={current} go={go} />
          : narrow ? null : <Overview placed={placed} projects={known.workspaces} sessions={sessions} abroad={abroad} goals={goals} machine={known.machine} deck={deck} canChat={canChat} now={now} go={go} openGoal={openGoal} />}
  </>;
  const notice = nobody ? (
          <p className="notice glass" role="status">Nobody needs you now.</p>
        ) : pages.problem ? (
          <p className="notice glass" role="alert"><Mark status="failed" label={false} />{pages.problem}<Button look="edged" onClick={pages.close}>Close</Button></p>
        ) : gathered.done ? (
          <p className="notice glass" role="status">{gathered.done.said}<Button look="edged" onClick={gathered.done.undo}>Undo</Button></p>
        ) : gathered.problem && here.at !== "list" ? (
          <p className="notice glass" role="alert"><Mark status="failed" label={false} />{gathered.problem}<Button look="edged" onClick={lists.calm}>Close</Button></p>
        ) : <Notice state={state} retry={() => void deck.refresh()} />;
  const ways = (): [string, Way[]][] => {
    const way = (to: Place, name?: string): Way => { const of = signOf({ id: 0, place: to }); return { sign: of.sign, name: name ?? of.name, go: () => go(to) }; };
    return [
      ["", [...(jira.length || canChat ? [way({ at: "work" })] : []), ...(reach?.code.length ? [way({ at: "pulls" })] : []), ...(canChat ? [way({ at: "agents" }), way({ at: "resources" }), way({ at: "automations" }), way({ at: "memory" })] : [])]],
      ["Plans", jira.length ? (gathered.lists ?? []).map((l) => way({ at: "list", id: l.id })) : []],
      ["Goals", goals.map((g) => ({ name: g.title, sign: <Icon name="goal" />, go: () => openGoal(g) }))],
      ["Projects", [...(canTask ? known.workspaces.filter((w) => w.path).map((w) => ({ ...way({ at: "recipe", workspace: w.id }, w.name), sign: <Icon name="folder" /> })) : []), { ...way({ at: "add" }), sign: <Icon name="plus" /> }]],
      ["Cowork", [...(looking ? [way({ at: "machines" })] : []), ...(synced?.on || synced?.server ? [way({ at: "sync" })] : []), way({ at: "settings" })]],
    ];
  };
  return (
    <ListsIn value={lists}>
    <Aside value={aside}>
    <Elsewhere value={elsewhere}>
    <OpenLink value={pages.open}>
    <FilesOf value={deck.host}>
    <Others value={others}>
    {narrow ? (
      <Phone machines={machines.length ? machines : [{ machine: null, name: "This machine", state, deck, workspaces: known.workspaces, sessions, talks: copies, goals }]} current={looking?.current ?? null}
        place={here} deck={deck} now={now} ways={ways()} canChat={canChat} go={go} visit={(machine, to) => looking?.visit(machine, to)} find={() => find(true)} notice={notice}>
        {stage}
      </Phone>
    ) : (
    <div className="shell">
      {jira.length > 0 && <PasteIssue open={({ key, site }) => { if (!site || jira.some((a) => a.site === site)) go({ at: "work", issue: key, site }); }} />}
      <Sidebar goals={goals} openGoal={openGoal} workspaces={known.workspaces} sessions={sessions} talks={copies} all={machines} current={looking?.current} visit={looking?.visit} far={others.far} canChat={canChat} canTask={canTask} synced={wants(synced)} listed={jira.length > 0} hosted={!!reach?.code.length} place={current && here.at === "session" ? { at: "session", id: current.id } : here} go={go} find={() => find(true)}
        machine={looking && <>
          <MachineLine looking={looking} way={state.way} go={() => go({ at: "machines" })} />
          {looking.current && <Ports host={deck.host} />}
        </>} />
      <main className={`stage${tabs.length > 1 ? " tabbed" : ""}`}>
        {tabs.length > 1 && <TabStrip tabs={tabs} on={tabOn} look={signOf} turn={turn} close={close} />}
        <div className="on-stage">
        {stage}
        </div>
        {notice}
      </main>
    </div>
    )}
    {finding && <Finder from={findable} close={() => find(false)} />}
    </Others>
    </FilesOf>
    </OpenLink>
    </Elsewhere>
    </Aside>
    </ListsIn>
  );
}
