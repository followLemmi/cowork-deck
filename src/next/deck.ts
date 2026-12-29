/** What this window knows of the daemon, kept up to date, and the connection it
 *  comes by. React reads it through `useDeck`; nothing here needs React. */
import type { Attached } from "./attach";
import { Chat } from "./chat";
import type { Core, Heard, Host, NotAttached, Way } from "./host";
import { codeOf, messageOf } from "./host";
import { Shells } from "./shell";
import { BrowsersOf } from "./browser";
import { Automations } from "./automations";
import { Notes } from "./notes";
import { Sync } from "./sync";
import { Memory, type Fetching } from "./memory";
import { Pulls } from "./pulls";
import type { Agent, Working } from "./agents";
import type { Pool, Roles } from "./pool";
import type { Changes, Patch, Written } from "./changes";
import type { Declared, Listing, Names, Opened, Spots, Whose } from "./code";
import type { Board, Cards, JiraChange, JiraComment, JiraMove, JiraPerson, JiraRelation, JiraSpent, Laid, MadeIssue, OpenedIssue, Parts, Which } from "./jira-board";
import type { Chosen, Given, IssueType, JiraField } from "./jira-fields";
import type { Choice, Saved, Sieve } from "./jira-filter";
import type { Reach } from "./github";
import type { Exit, Far, Folder, Github, Goal, Heavy, Info, Issue, JiraAccount, JiraProject, Known, Limits, Listed, MachineState, Placed, Plan, Queue, Profile, ReadProfiles, ReadRules, Recipe, Reported, Review, Rules, RuntimeUsage, Standing, TalkOne, Task, Tracker, Usage, Workspace } from "./model";

export type Link =
  | { at: "connecting" }
  | { at: "open"; core: Core }
  /** It was open and is being made again. What was known stays on the screen. */
  | { at: "lost" }
  | { at: "failed"; why: NotAttached };

export interface DeckState {
  link: Link;
  /** `null` until the daemon has answered once. */
  known: Known | null;
  /** Why what is shown may be out of date although the connection is there. */
  problem: string | null;
  /** Which way the connection to another machine goes; `null` for this machine's,
   *  and until it is known. */
  way: Way | null;
}

/** How long a lost connection is left alone before it is made again. A daemon that
 *  a service manager restarts needs this moment: connecting sooner would find
 *  nobody, start one of our own, and leave the restarted one with nowhere to go. */
export const PAUSE = 2000;

/** What is to begin. A task can come out of a chat, and is then in its workspace. */
export type Start =
  | { kind: "chat"; workspaceId: string | null; /** What it is told of before the first word. */ issues?: { account: string; issue: string }[] }
  /** `jira`: the account the issue is read by, where it is not of the workspace's tracker. */
  | { kind: "task"; workspaceId: string; issue?: string; jira?: string }
  | { kind: "task"; chat: string };

/** `ways::Ways` in the core: the state an issue goes to at each stage, `null` to leave it. */
export interface Ways { started: string | null; review: string | null; done: string | null }

export class Deck {
  private state: DeckState = { link: { at: "connecting" }, known: null, problem: null, way: null };
  private watchers = new Set<() => void>();
  /** Counts connections, so that what is left of an old one is not listened to. */
  private round = 0;
  private reading = false;
  private again = false;
  private chats = new Map<string, Chat>();

  readonly shells: Shells;
  readonly browsers: BrowsersOf;
  readonly automations: Automations;
  readonly notes: Notes;
  readonly memory: Memory;
  readonly sync = new Sync(this);
  readonly pulls: Pulls;

  constructor(readonly host: Host) {
    this.shells = new Shells(host);
    this.browsers = new BrowsersOf(host);
    this.automations = new Automations(host);
    this.notes = new Notes(host);
    this.memory = new Memory(host);
    this.pulls = new Pulls(host);
  }

  readonly read = (): DeckState => this.state;

  readonly watch = (tell: () => void): (() => void) => {
    this.watchers.add(tell);
    return () => this.watchers.delete(tell);
  };

  /** The same one every time, so that going back to a chat finds it as it was left. */
  readonly chat = (session: string): Chat => {
    let chat = this.chats.get(session);
    if (!chat) this.chats.set(session, (chat = new Chat(this.host, session)));
    return chat;
  };

  /** Begin a chat or a task, and say which conversation it is. */
  readonly start = async (what: Start, text: string, files: string[] = []): Promise<string> => {
    const { kind, ...about } = what;
    const chat = await this.host.call<Listed>(kind === "task" ? "start_task" : "start_conversation", { ...about, text, files });
    if (kind === "task") await this.refresh();
    return this.begun(chat);
  };

  /** Run an automation, and say which conversation it is. `workspaceId` is for one of no project. */
  readonly runAutomation = async (id: string, workspaceId: string | null, values: Record<string, string>): Promise<string> => {
    const chat = await this.host.call<Listed>("run_automation", { id, workspaceId, values });
    if (chat.task) await this.refresh();
    return this.begun(chat);
  };

  /** Go on here with a conversation held on another computer, and say which one that is. */
  readonly goOn = async (session: string, text: string, files: string[] = []): Promise<string> =>
    this.begun(await this.host.call<Listed>("go_on", { session, text, files }));

  /** Begin a session, which hands out what it is given to agents of its own. */
  readonly beginSession = async (workspaceId: string | null, text: string, files: string[] = []): Promise<string> => {
    const chat = await this.host.call<Listed>("begin_session", { workspaceId, text, files });
    await this.refresh();
    return this.begun(chat);
  };

  /** Without an answer the person agrees with what was chosen. */
  readonly answerQuestion = (session: string, n: number, answer?: string) => this.after("answer_question", { session, n, answer });
  readonly acceptTask = (session: string, n: number) => this.after("accept_task", { session, n });

  /** Now rather than with the next reading, because it is about to be shown. */
  private begun(chat: Listed): string {
    const { known } = this.state;
    if (known && !known.chats?.some((c) => c.session === chat.session)) {
      this.set({ known: { ...known, chats: [...(known.chats ?? []), chat] } });
    }
    return chat.session;
  }

  /** Set another agent to work on a task, and say which conversation it is. */
  readonly addAgent = async (task: string, text: string, files: string[] = []): Promise<string> => {
    const chat = await this.host.call<Listed>("add_agent", { task, text, files });
    await this.refresh();
    return chat.session;
  };

  /** Make a goal of a chat's plan, with a task for each step and an issue for each
   *  in the tracker. Nothing starts. Says why some have no issue, if they have not. */
  readonly createPlan = async (chat: string, plan: Plan): Promise<{ goal: Goal; tasks: Task[]; note: string | null }> => {
    const made = await this.host.call<{ goal: Goal; tasks: Task[]; note: string | null }>("create_plan", { chat, plan });
    await this.refresh();
    return made;
  };

  /** Make one planned task out of a conversation, in its goal if it has one. Nothing starts. */
  readonly planTask = async (session: string, title: string, brief: string): Promise<{ task: Task; note: string | null }> => {
    const made = await this.host.call<{ task: Task; note: string | null }>("plan_task", { session, title, brief });
    await this.refresh();
    return made;
  };

  /** Change what the agents may take of the machine. */
  readonly saveLimits = async (limits: Limits): Promise<void> => {
    await this.host.call("save_limits", { limits });
    await this.refresh();
  };

  /** Pause a goal, so that its next task waits for the person, or let it go on. */
  readonly holdGoal = async (goal: string, held: boolean): Promise<void> => {
    await this.host.call("hold_goal", { goal, held });
    await this.refresh();
  };

  /** What issues say, as files for a message. In `workspaceId` is the code of their projects. */
  readonly attachIssues = (issues: { account: string; issue: string }[], workspaceId: string | null) => this.host.call<Attached[]>("attach_issues", { issues, workspaceId });

  /** Start the work of several issues, so many at once. The rest begin one after another. */
  readonly startParts = async (parts: { account: string; issue: string; workspaceId: string }[], atOnce: number, text?: string): Promise<{ queue: string; tasks: Task[] }> => {
    const made = await this.host.call<{ queue: string; tasks: Task[] }>("start_parts", { parts, atOnce, text: text || null });
    await this.refresh();
    return made;
  };

  /** Pause what was started together or let it go on, or change how many are at work at once. */
  readonly changeQueue = async (queue: string, to: { held?: boolean; atOnce?: number }): Promise<void> => {
    await this.host.call("change_queue", { queue, ...to });
    await this.refresh();
  };

  /** Begin a planned task, and say which conversation it is. Without `text` its agent starts from the brief. */
  readonly startPlanned = async (task: string, text?: string): Promise<string> => {
    const chat = await this.host.call<Listed>("start_planned", { task, text: text || null });
    await this.refresh();
    return chat.session;
  };

  readonly lookAtTask = (task: string) => this.host.call<Standing>("look_at_task", { task });
  readonly readChanges = (task: string) => this.host.call<Changes>("read_changes", { task });
  readonly readPatch = (task: string, path: string, was: string | null) => this.host.call<Patch>("read_patch", { task, path, was });
  readonly listFolder = (of: Whose, path: string) => this.host.call<Listing>("list_folder", { ...of, path });
  readonly findFiles = (of: Whose, sought: string) => this.host.call<Names>("find_files", { ...of, sought });
  readonly searchFiles = (of: Whose, sought: string, word = false) => this.host.call<Spots>("search_files", { ...of, sought, word });
  readonly findDefinition = (of: Whose, path: string, name: string) => this.host.call<Declared>("find_definition", { ...of, path, name });
  /** `was`: the mark of what is known of it, which is not sent again. */
  readonly readFile = (of: Whose, path: string, was: string | null) => this.host.call<Opened>("read_file", { ...of, path, was });
  /** `text` is what a person made of `from`. */
  readonly writeFile = (of: Whose, path: string, text: string, from: string) =>
    this.host.call<Written>("write_file", { ...of, path, text, from });
  /** Its copy is still there afterwards if something in it is not committed. */
  readonly finishTask = (task: string) => this.host.call<Standing>("finish_task", { task });
  /** With what is not committed only if that is `meant`. */
  readonly removeTask = (task: string, meant: boolean) => this.host.call("remove_task", { task, meant });

  /** Run its project's checks and reviews, and then offer the pull request. Goes on
   *  where it was held. */
  readonly preparePull = (task: string) => this.after("prepare_pull", { task });
  readonly holdReviews = (task: string) => this.after("hold_reviews", { task });
  /** `review` is its place in the round. */
  readonly skipReview = (task: string, review: number) => this.after("skip_review", { task, review });
  readonly dismissFinding = (task: string, finding: string) => this.after("dismiss_finding", { task, finding });
  private readonly after = async (method: string, params: Record<string, unknown>): Promise<void> => {
    await this.host.call(method, params);
    await this.refresh();
  };

  /** What is in a folder of the daemon's machine, or in home there. */
  readonly lookInFolder = (path: string) => this.host.call<Folder>("look_in_folder", { path });
  /** Make a folder, and say where it is. */
  readonly makeFolder = (within: string, name: string) => this.host.call<string>("make_folder", { within, name });
  /** Make a project of a folder, or give the folder to one that has none here. */
  readonly addProject = async (path: string, workspaceId?: string): Promise<Workspace> => {
    const made = await this.host.call<Workspace>("add_project", { path, workspaceId });
    await this.refresh();
    return made;
  };
  /** What a project is called, its colour, and the account it goes to GitHub as. */
  readonly describeProject = async (workspaceId: string, name: string, color: string, github: Github | null): Promise<Workspace> => {
    const now = await this.host.call<Workspace>("describe_project", { workspaceId, name, color, github });
    await this.refresh();
    return now;
  };
  /** Make a chat of a session the terminal window left, and say which. */
  readonly takeOlder = async (session: string): Promise<string> => {
    const made = await this.host.call<Listed>("take_older", { session });
    await this.refresh();
    return made.session;
  };
  /** A session, or a planned task by its own id. */
  readonly renameSession = (session: string, title: string) => this.after("rename_conversation", { session, title });
  /** Fetch a repository into a folder of its own in `within`, and make a project of it. */
  readonly cloneProject = async (url: string, within: string, workspaceId?: string, account?: string): Promise<Workspace> => {
    const made = await this.host.call<Workspace>("clone_project", { url, within, workspaceId, account });
    await this.refresh();
    return made;
  };
  /** Take a project off the list. Nothing on disk is touched. */
  readonly removeProject = async (workspaceId: string): Promise<void> => {
    await this.host.call("remove_project", { workspaceId });
    await this.refresh();
  };
  /** The open issues in a workspace's tracker. Asks the tracker, so it can be slow, and fails where none is set up. */
  readonly listIssues = (workspaceId: string) => this.host.call<Issue[]>("list_issues", { workspaceId });

  /** What a person saved, or a draft read from the project, which nothing runs. */
  readonly readRecipe = (workspaceId: string) => this.host.call<{ recipe: Recipe; saved: boolean }>("read_recipe", { workspaceId });
  /** `null` forgets it. */
  readonly saveRecipe = (workspaceId: string, recipe: Recipe | null) => this.host.call("save_recipe", { workspaceId, recipe });
  /** The Jira accounts connected on the machine. None of them says its token. */
  readonly jiraAccounts = (): Promise<JiraAccount[]> => this.host.call("list_jira_accounts");
  /** Connect one, or give one that is a new token. Fails with why Jira would not have it. */
  readonly connectJira = (site: string, email: string, token: string): Promise<JiraAccount> => this.host.call("connect_jira", { site, email, token });
  readonly removeJiraAccount = (id: string): Promise<void> => this.host.call("remove_jira_account", { id });
  readonly jiraProjects = (account: string, query: string): Promise<JiraProject[]> => this.host.call("list_jira_projects", { account, query });
  /** What the account may not do in a project it can read. */
  readonly checkJira = ({ account, site, project, filter }: Tracker): Promise<{ lacks: string[] }> =>
    this.host.call("check_jira", { scope: { account, site, project, filter } });
  readonly jiraBoards = (account: string, project: string): Promise<Board[]> => this.host.call("list_jira_boards", { account, project });
  readonly openJiraBoard = (account: string, board: number): Promise<Laid> => this.host.call("open_jira_board", { account, board });
  readonly jiraCards = (account: string, board: number, which: Which): Promise<Cards> => this.host.call("list_jira_cards", { account, board, ...which });
  /** The issues a query finds, which needs no board. */
  readonly jiraIssues = (account: string, jql: string): Promise<Cards> => this.host.call("list_jira_issues", { account, jql });
  /** All that the site's issues can be looked for by. */
  readonly jiraFields = (account: string): Promise<Sieve[]> => this.host.call("list_jira_fields", { account });
  readonly jiraChoices = (account: string, field: string, typed: string): Promise<Choice[]> => this.host.call("list_jira_choices", { account, field, typed });
  /** The filters this person keeps in Jira. */
  readonly jiraFilters = (account: string): Promise<Saved[]> => this.host.call("list_jira_filters", { account });
  /** The issues that name this one as their parent, in any project. */
  readonly jiraParts = (account: string, key: string): Promise<Cards> => this.host.call("list_jira_parts", { account, key });
  /** For up to a hundred issues, the parts of those that have any. */
  readonly countJiraParts = (account: string, keys: string[]): Promise<Record<string, Parts>> => this.host.call("count_jira_parts", { account, keys });
  /** Issues with these words, or the one with this key. In every project if none is named. */
  readonly findJira = (account: string, query: string, project?: string): Promise<Cards> => this.host.call("find_jira_issues", { account, query, project });
  readonly openJiraIssue = (account: string, key: string): Promise<OpenedIssue> => this.host.call("open_jira_issue", { account, key });
  /** Where an issue can go from the state it is in. */
  readonly jiraMoves = (account: string, key: string): Promise<JiraMove[]> => this.host.call("list_jira_moves", { account, key });
  readonly moveJira = (account: string, key: string, transition: string, fields: Given[] = []): Promise<void> => this.host.call("move_jira_issue", { account, key, transition, fields });
  readonly rankJira = (account: string, key: string, beside: { before?: string; after?: string }): Promise<void> => this.host.call("rank_jira_issue", { account, key, ...beside });
  readonly commentJira = (account: string, key: string, body: string): Promise<JiraComment> => this.host.call("comment_jira_issue", { account, key, body });
  /** A picture attached to an issue, as an address with all of it inside. */
  readonly jiraPicture = (account: string, id: string): Promise<string> => this.host.call("read_jira_picture", { account, id });
  /** Who can be given an issue; the first fifty whose name has `query` in it. */
  /** Somebody's picture, by where Jira says it is. */
  readonly jiraFace = (url: string): Promise<string> => this.host.call("read_jira_face", { url });
  readonly jiraPeople = (account: string, key: string, query: string): Promise<JiraPerson[]> => this.host.call("list_jira_people", { account, key, query });
  readonly assignJira = (account: string, key: string, person: string | null): Promise<void> => this.host.call("assign_jira_issue", { account, key, person });
  /** Anybody of the site, where `jiraPeople` are those an issue can be given to. */
  readonly findJiraPeople = (account: string, query: string): Promise<JiraPerson[]> => this.host.call("find_jira_people", { account, query });
  readonly jiraTypes = (account: string, project: string): Promise<IssueType[]> => this.host.call("list_jira_types", { account, project });
  readonly jiraSprints = (account: string, project: string): Promise<Chosen[]> => this.host.call("list_jira_sprints", { account, project });
  /** What is filled in for a new issue of a type. */
  readonly jiraForm = (account: string, project: string, type: string): Promise<JiraField[]> => this.host.call("read_jira_form", { account, project, type });
  /** What this account can change in an issue, with what stands there. */
  readonly jiraIssueFields = (account: string, key: string): Promise<JiraField[]> => this.host.call("read_jira_fields", { account, key });
  readonly editJira = (account: string, key: string, fields: Given[]): Promise<void> => this.host.call("edit_jira_issue", { account, key, fields });
  readonly makeJira = (account: string, project: string, type: string, fields: Given[], sprint?: number): Promise<MadeIssue> =>
    this.host.call("create_jira_issue", { account, project, type, fields, sprint });
  readonly jiraRelations = (account: string): Promise<JiraRelation[]> => this.host.call("list_jira_relations", { account });
  /** Say that `from` stands to `to` as the outward words have it. */
  readonly linkJira = (account: string, relation: string, from: string, to: string): Promise<void> => this.host.call("link_jira_issues", { account, relation, from, to });
  readonly unlinkJira = (account: string, link: string): Promise<void> => this.host.call("unlink_jira_issues", { account, link });
  /** `file` is the id of one that was carried to the machine. */
  readonly attachJira = (account: string, key: string, file: string): Promise<void> => this.host.call("attach_jira_file", { account, key, file });
  readonly detachJira = (account: string, file: string): Promise<void> => this.host.call("detach_jira_file", { account, file });
  readonly rewriteJiraComment = (account: string, key: string, comment: string, body: string): Promise<void> => this.host.call("rewrite_jira_comment", { account, key, comment, body });
  readonly removeJiraComment = (account: string, key: string, comment: string): Promise<void> => this.host.call("remove_jira_comment", { account, key, comment });
  readonly watchJira = (account: string, key: string, on: boolean): Promise<void> => this.host.call("watch_jira_issue", { account, key, on });
  readonly jiraChanges = (account: string, key: string): Promise<JiraChange[]> => this.host.call("list_jira_changes", { account, key });
  readonly jiraTime = (account: string, key: string): Promise<JiraSpent[]> => this.host.call("list_jira_time", { account, key });
  readonly logJiraTime = (account: string, key: string, time: string, note: string): Promise<void> => this.host.call("log_jira_time", { account, key, time, note });
  /** The accounts of GitHub, and which projects here are copies of what. */
  readonly reachGithub = (): Promise<Reach> => this.host.call("reach_github");
  /** The workspace that work from a Jira project was last begun in. */
  readonly jiraCode = (account: string, project: string): Promise<string | null> => this.host.call("read_jira_code", { account, project });
  /** The states of a project, and where its issues go by themselves if that was said. */
  readonly jiraStates = (account: string, project: string): Promise<{ states: string[]; ways: Ways | null }> => this.host.call("read_jira_states", { account, project });
  readonly saveJiraStates = (account: string, project: string, ways: Ways | null): Promise<void> => this.host.call("save_jira_states", { account, project, ways });
  /** Set the one tracker of a workspace, or none. Moves nothing. */
  readonly saveTracker = async (workspaceId: string, tracker: Tracker | null): Promise<void> => {
    await this.host.call("save_tracker", { workspaceId, tracker });
    await this.refresh();
  };
  /** Which model does what in a session. */
  readonly readRoles = () => this.host.call<Roles>("read_roles");
  readonly saveRoles = (roles: Roles) => this.host.call<Roles>("save_roles", { roles });
  readonly readRules = (workspaceId: string) => this.host.call<ReadRules>("read_rules", { workspaceId });
  readonly saveRules = (workspaceId: string, rules: Rules) => this.host.call<ReadRules>("save_rules", { workspaceId, rules });
  readonly readReviews = (workspaceId: string) => this.host.call<Review[]>("read_reviews", { workspaceId });
  readonly saveReviews = (workspaceId: string, reviews: Review[]) => this.host.call<Review[]>("save_reviews", { workspaceId, reviews });
  readonly readProfiles = () => this.host.call<ReadProfiles>("read_profiles", {});
  /** The last answer of `readUsage`, to show while the next is on its way. */
  usage: RuntimeUsage[] | null = null;
  /** What each runtime's own login has left. The daemon asks the runtimes themselves, a few
   *  minutes apart at most, so it takes seconds now and then. Not every AI it knows of is a runtime. */
  readonly readUsage = async (): Promise<RuntimeUsage[]> => {
    const [{ runtimes }, all] = await Promise.all([this.readProfiles(), this.host.call<Usage[]>("usage_snapshot", { force: false })]);
    return (this.usage = runtimes.map((runtime) => ({ runtime, usage: all.find((u) => u.provider === runtime.id) ?? null })));
  };
  /** The last answer of `readWorking`, to show while the next is on its way. */
  working: Working | null = null;
  readonly readWorking = async (): Promise<Working> => (this.working = await this.host.call<Working>("read_agents"));
  /** Say something to one, on whichever machine it is. */
  readonly tellAgent = ({ session, machine }: Agent, text: string) =>
    machine ? this.host.call("say_far", { session, text }) : this.host.call("send_message", { session, text, files: [], now: false });
  /** Send a person's words and files to a session. Its agent gets to them when it is done. */
  readonly say = (session: string, text: string, files: string[]) => this.host.call("send_message", { session, text, files, now: false });
  /** Stop one, and all it started if they are meant too. */
  readonly stopAgent = ({ session, machine }: Agent, below: boolean) => this.host.call(machine ? "stop_far" : "stop_conversation", { session, below });
  readonly saveProfile = (profile: Profile) => this.host.call<Profile>("save_profile", { profile });
  readonly removeProfile = (id: string) => this.host.call<ReadProfiles>("remove_profile", { id });
  /** `null` for the runtime's own settings. */
  readonly chooseProfile = (workspaceId: string, id: string | null) => this.host.call<ReadProfiles>("choose_profile", { workspaceId, id });

  private set(change: Partial<DeckState>): void {
    this.state = { ...this.state, ...change };
    for (const tell of this.watchers) tell();
  }

  readonly connect = async (): Promise<void> => {
    const round = ++this.round;
    if (this.state.link.at !== "lost") this.set({ link: { at: "connecting" } });
    // It can be gone before the call that made it has returned.
    let gone = false;
    try {
      const core = await this.host.attach((heard) => {
        if (round !== this.round) return;
        if (heard.kind === "closed") {
          gone = true;
          this.lost();
        } else if (heard.kind === "route") {
          this.set({ way: heard.way });
        } else if (heard.kind === "output" || heard.kind === "ended") {
          this.shells.hear(heard);
        } else {
          this.hear(heard);
        }
      });
      if (round !== this.round || gone) return;
      this.set({ link: { at: "open", core } });
      for (const chat of this.chats.values()) chat.restart();
      this.automations.changed();
      this.memory.changed();
      this.shells.restart();
      await this.refresh();
    } catch (why) {
      if (round !== this.round) return;
      const failed = notAttached(why);
      // Another machine that was there and is gone, asleep or off the network, is
      // waited for with what was known of it in sight.
      if (failed.kind === "unreachable" && this.state.link.at === "lost") this.lost();
      else this.set({ link: { at: "failed", why: failed } });
    }
  };

  private lost(): void {
    const round = ++this.round;
    this.set({ link: { at: "lost" } });
    setTimeout(() => {
      if (round === this.round) void this.connect();
    }, this.host.pause ?? PAUSE);
  }

  private hear(heard: Extract<Heard, { kind: "event" }>): void {
    switch (heard.event) {
      case "session://state": {
        const { session, state } = heard.data as { session: string; state: Reported };
        const { known } = this.state;
        const before = [...(known?.sessions ?? []), ...(known?.chats ?? [])].find((s) => s.session === session)?.state;
        this.patch(session, { state });
        // A turn that ended is when a conversation gets its title.
        if (before !== state) void this.refresh();
        break;
      }
      case "session://exit": {
        const exit = heard.data as Exit;
        this.patch(exit.session, { exit });
        void this.refresh();
        break;
      }
      case "browser://changed":
        this.browsers.changed((heard.data as { workspaceId: string }).workspaceId);
        break;
      case "runs://changed":
        this.automations.changed();
        break;
      case "vault://changed":
        void this.sync.load();
        break;
      case "memory://changed":
        this.notes.changed();
        this.memory.changed();
        break;
      case "memory://model":
        this.memory.fetched(heard.data as Fetching);
        break;
      case "sessions://changed":
      case "workspaces://changed":
        void this.refresh();
        break;
    }
  }

  private patch(session: string, change: Partial<Info>): void {
    const { known } = this.state;
    if (!known) return;
    const patched = <T extends { session: string }>(all: T[]) => all.map((s) => (s.session === session ? { ...s, ...change } : s));
    this.set({ known: { ...known, sessions: patched(known.sessions), chats: known.chats && patched(known.chats) } });
  }

  /** Read everything again. An answer may be older than an event that came while
   *  it was on its way, so a call during a reading makes one more follow it. */
  readonly refresh = async (): Promise<void> => {
    this.again = true;
    if (this.reading) return;
    this.reading = true;
    try {
      while (this.again && this.state.link.at === "open") {
        this.again = false;
        await this.readAll();
      }
    } finally {
      this.reading = false;
    }
  };

  private async readAll(): Promise<void> {
    const round = this.round;
    const { host } = this;
    const unlessOld = <T>(method: string) => host.call<T>(method).catch((why) => {
      if (codeOf(why) === "unknown-method") return null;
      throw why;
    });
    try {
      const [workspaces, { sessions }, placed, chats, talks, far, tasks, goals, queues, heavy, machine, pools] = await Promise.all([
        host.call<Workspace[]>("list_workspaces"),
        host.call<{ sessions: Info[] }>("list_sessions"),
        host.call<Placed[]>("load_layout"),
        unlessOld<Listed[]>("list_conversations"),
        unlessOld<TalkOne[]>("list_talks"),
        unlessOld<Far>("list_far"),
        unlessOld<Task[]>("list_tasks"),
        unlessOld<Goal[]>("list_goals"),
        unlessOld<Queue[]>("list_queues"),
        unlessOld<Heavy[]>("list_heavy"),
        unlessOld<MachineState>("read_machine"),
        unlessOld<Pool[]>("list_pools"),
      ]);
      if (round !== this.round) return;
      this.set({ known: { workspaces, sessions, placed, titles: this.state.known?.titles ?? {}, chats, talks, far, tasks, goals, queues, heavy, machine, pools }, problem: null });

      // After the rest, because this reads a whole transcript for each.
      const sessionIds = sessions.filter((s) => s.kind === "agent").map((s) => s.session);
      if (sessionIds.length === 0) return;
      const read = await host.call<Record<string, { title: string | null }>>("session_snapshots", { sessionIds });
      const { known } = this.state;
      if (round !== this.round || !known) return;
      const titles = Object.fromEntries(Object.entries(read).map(([id, s]) => [id, s.title]));
      this.set({ known: { ...known, titles } });
    } catch (why) {
      // A connection that closed says so itself, and that is being dealt with.
      if (round === this.round && this.state.link.at === "open") this.set({ problem: messageOf(why) });
    }
  }
}

function notAttached(why: unknown): NotAttached {
  const kind = typeof why === "object" && why !== null && "kind" in why ? (why as NotAttached).kind : "didNotStart";
  return { kind, message: messageOf(why) };
}
