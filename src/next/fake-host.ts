/** An invented daemon, for working on the interface in a browser and for tests.
 *
 *  `npm run dev`, then `/next.html`. `?fail=inUse` (or another kind of failure)
 *  shows that screen, `?empty` a deck with nothing in it, `?lose` a connection
 *  that breaks after a moment, `?busy` a run of twenty agents, `?old` a daemon of an earlier release. Another
 *  machine is `machine`: a server with one project, reached through a relay at
 *  first and then directly. */
import { fakeChats, HERE, SERVER } from "./fake-chats";
import { fakeSync } from "./fake-sync";
import { fakeShells } from "./fake-shell";
import type { Program, WebTab } from "./browser";
import type { Heard, Host, NotAttached } from "./host";
import { fakeAutomations } from "./fake-automations";
import { fakeMemory } from "./fake-memory";
import { fakePulls } from "./fake-pulls";
import { fakeGithub, HUB } from "./fake-github";
import { fakeJira } from "./fake-jira";
import type { Github, Info, JiraAccount, JiraProject, Listed, Placed, Reported, Tracker, Task, Workspace } from "./model";
import type { Machine } from "./Machines";

const MIN = 60_000;

const workspaces: Workspace[] = [
  ["relay", "#6ea0ff"], ["harbor", "#62c490"], ["atlas", "#f0b04a"], ["billing-api", "#c58af9"],
  ["design-system", "#f47c70"], ["infrastructure", "#7fb7be"], ["mobile-client", "#d7a98c"],
  ["handbook", "#9aa4b2"], ["data-pipeline", "#e58fb1"], ["playground", "#b5c26a"],
].map(([name, color]) => ({ id: name, name, color, path: `/home/dev/work/${name}` }));

// "harbor" is as an older version could leave it, and "infrastructure" as a newer one.
const TRACKERS: Record<string, Workspace["tracker"]> = {
  atlas: { providers: [{ type: "github" }] },
  harbor: { providers: [{ type: "github" }, { type: "fs", root: { kind: "path", path: "/home/dev/Documents" } }] },
  infrastructure: { providers: [{ type: "jira" }] },
};

const JIRA: JiraProject[] = [{ key: "BILL", name: "Billing" }, { key: "OPS", name: "Operations" }, { key: "SHOP", name: "Shop" }];

const started: [title: string, workspace: string | null, state: Reported, minutes: number][] = [
  ["Stop retrying settled refunds", "relay", "working", 18],
  ["Review the retry policy", "relay", "idle", 4],
  ["Show refund status to support", "harbor", "waitingInput", 26],
  ["Checkout page jumps on load", "harbor", "working", 3],
  ["Flaky timer in CI", "harbor", "ended", 64],
  ["Import the old notes", "atlas", "done", 47],
  ["Move invoices to the new ledger without losing the rounding rules we agreed on", "billing-api", "working", 190],
  ["Обновить токены темы", "design-system", "done", 75],
  ["Look through the logs", null, "idle", 1500],
];


const BUILD: Machine = { ...SERVER, pairedMs: Date.now() - 3 * 86_400_000 };

export function fakeHost(ask: URLSearchParams, machine: string | null = null): Host {
  if (machine) return otherMachine(machine === SERVER.id, ask.get("route") === "ssh");
  const now = Date.now();
  const sessions: Info[] = ask.has("empty") ? [] : started.map(([, workspaceId, state, minutes], i) => ({
    session: `s${i}`,
    kind: "agent",
    cwd: `/home/dev/work/${workspaceId ?? "tmp"}`,
    workspaceId,
    scheduledSkillId: i === 5 ? "import" : null,
    startedMs: now - minutes * MIN,
    state,
    exit: state === "ended" ? { session: `s${i}`, ok: false, code: 101, signal: null, unknown: false } : null,
  }));
  const placed: Placed[] = started.map(([name], i) => ({ sessionId: `s${i}`, name }));
  // Pairing, as far as the window sees it.
  let hosts: Machine[] = ask.has("empty") ? [] : [BUILD];
  let devices: Machine[] = ask.has("empty") ? [] : [{ id: "a1b2c3".padEnd(64, "0"), name: "travel-laptop", pairedMs: now - 20 * 86_400_000 }];
  let notices = "all";
  const machines: Record<string, (p: Record<string, unknown>) => unknown> = {
    this_device: () => HERE,
    config_paths: () => ({ dir: "/home/dev/.config/cowork-deck", files: [{ name: "skills.json", exists: false }, { name: "workspaces.json", exists: true }] }),
    reveal_path: () => null,
    list_hosts: () => hosts,
    read_notices: () => ({ level: notices }),
    save_notices: ({ level }) => ({ level: (notices = String(level)) }),
    list_devices: () => devices,
    pair_device: () => ({ code: "7PVX-YW9B", ticket: `${"d00d".padEnd(64, "f")}:7PVX-YW9B${ask.has("relay") ? ":key@https://relay.example" : ""}`, expiresInS: 600 }),
    revoke_device: ({ id }) => {
      const was = devices.some((d) => d.id === id);
      devices = devices.filter((d) => d.id !== id);
      return was;
    },
    pair_with: ({ ticket }) => {
      const [id, code] = String(ticket).trim().split(":");
      if (!/^[0-9a-f]{64}$/.test(id ?? "")) throw { code: "bad-params", message: "the first half of the ticket is not a machine's id" };
      if (code !== "7PVX-YW9B") throw { code: "failed", message: "that is not the code this machine showed" };
      const host = { id, name: "home-desktop", pairedMs: Date.now() };
      hosts = [...hosts.filter((h) => h.id !== id), host];
      return host;
    },
    list_ssh_hosts: () => (ask.has("empty") ? [] : ["gpu-box", "old-nas"]),
    look_over_ssh: ({ host }) => (host === "gpu-box" ? { kind: "unknown", key: "ssh-ed25519 SHA256:q8Yt3fakeKeyForTheGpuBox0000000000000000" } : { kind: "known" }),
    set_up_over_ssh: ({ host, key }) => {
      if (host === "old-nas") throw { code: "failed", message: "old-nas runs Linux on aarch64, and this machine Linux on x86_64. For now a machine is set up from one of its own kind." };
      if (!key) throw { code: "failed", message: `${host} is not known yet: its key has to be checked first.` };
      const machine = { id: "9b1d".padEnd(64, "0"), name: String(host), pairedMs: Date.now(), ssh: String(host) };
      hosts = [...hosts.filter((h) => h.id !== machine.id), machine];
      return { machine, note: null };
    },
    remove_over_ssh: ({ id }) => {
      const was = hosts.find((h) => h.id === id);
      hosts = hosts.filter((h) => h.id !== id);
      return `cowork-deckd is off ${was?.ssh ?? "it"}. What it kept is still in its config directory there.`;
    },
    forget_host: ({ id }) => {
      const was = hosts.some((h) => h.id === id);
      hosts = hosts.filter((h) => h.id !== id);
      return was;
    },
  };
  // "handbook" came from another machine.
  const projects: Workspace[] = ask.has("empty") ? [] : workspaces.map((w) => ({ ...w, path: w.id === "handbook" ? "" : w.path, tracker: TRACKERS[w.id] }));
  const answers: Record<string, unknown> = {
    list_workspaces: projects,
    list_sessions: { you: "client-1", sessions },
    load_layout: placed,
    session_snapshots: {},
  };
  let tell = (_: Heard) => {};
  const chats = fakeChats((event, data) => tell({ kind: "event", event, data }), ask.has("empty"), false, ask.has("busy"), ask.has("older"), ask.has("sync"), ask.has("pool"), ask.has("spent"));
  Object.assign(machines, fakeProjects(projects, (event) => tell({ kind: "event", event, data: null }), ask.has("jira")), fakeJira(ask.has("lists")));
  Object.assign(machines, fakeAutomations(ask.has("empty"), (a, workspaceId, text) => {
    const head = chats[a.works ? "start_task" : "start_conversation"]({ workspaceId, text }) as Listed;
    Object.assign(head, { title: a.name, automation: a.id });
    return head;
  }, (event) => tell({ kind: "event", event, data: null })));
  Object.assign(machines, fakeSync(ask.has("sync"), projects, (event) => tell({ kind: "event", event, data: null })));
  let goal = ask.has("goal");
  const hub = fakeGithub(ask.has("github"));
  machines.reach_github = hub.reach_github;
  const theirs = (chats.list_tasks({}) as Task[]).find((t) => t.pull?.state === "OPEN" && t.workspaceId === "relay")?.pull;
  Object.assign(machines, fakePulls(theirs ?? null));
  const memory = fakeMemory(ask.has("empty"), ask.get("memory"), (event, data) => tell({ kind: "event", event, data }));
  // The note of a task that is done here is told by the chats.
  const told = chats.memory_read_note;
  delete chats.memory_read_note;
  Object.assign(machines, memory, { memory_read_note: (p: Record<string, unknown>) => (p.file === "/notes/a.md" ? told(p) : memory.memory_read_note(p)) });
  Object.assign(machines, fakeShells(sessions, (heard) => tell(heard)));
  Object.assign(machines, fakeBrowser(ask.get("browser"), (event, data) => tell({ kind: "event", event, data })));
  let losing = ask.has("lose");
  return {
    async attach(heard: (heard: Heard) => void) {
      tell = heard;
      const fail = ask.get("fail") as NotAttached["kind"] | null;
      await new Promise((r) => setTimeout(r, 300));
      if (fail) throw { kind: fail, message: "What the daemon had to say about it." } satisfies NotAttached;
      if (losing) {
        losing = false;
        setTimeout(() => heard({ kind: "closed" }), 1500);
      }
      return { version: "0.6.0", outdated: ask.has("old") };
    },
    async call<T>(method: string, params: Record<string, unknown> = {}) {
      if (goal) {
        goal = false;
        // Parts of one item, in three projects.
        for (const [issue, workspaceId] of [["SHOP-12", "relay"], ["SHOP-15", "harbor"], ["SHOP-9", "atlas"]]) {
          await this.call("start_task", { issue, workspaceId, jira: "jira0", text: "Do it." });
          if (ask.get("goal") === "done") for (const transition of ["t3", "t6"]) await this.call("move_jira_issue", { account: "jira0", key: issue, transition }).catch(() => {});
        }
      }
      if (method === "start_task" && params.jira) {
        const work = params.jira === HUB ? (hub.asked.read_jira_issues({ keys: [params.issue] }) as Record<string, unknown>)[String(params.issue)] : machines.jira_work({ key: params.issue, workspaceId: params.workspaceId });
        const { key, title, url, parent } = work as { key: string; title: string; url: string; parent?: { key: string; title: string } };
        const up = parent && (parent.key.includes("/") ? `https://github.com/${parent.key.replace("#", "/issues/")}` : `https://acme.atlassian.net/browse/${parent.key}`);
        params = { ...params, card: { id: key, title, url }, item: parent && { ...parent, url: up } };
      }
      if (method === "start_parts") {
        const parts = params.parts as { account: string; issue: string; workspaceId: string }[];
        const cards = parts.map((p) => (p.account === HUB ? (hub.asked.read_jira_issues({ keys: [p.issue] }) as Record<string, unknown>)[p.issue] : machines.jira_work({ key: p.issue, workspaceId: p.workspaceId })) as { key: string; title: string; url: string; parent?: { key: string; title: string } });
        params = {
          ...params, cards: cards.map(({ key, title, url }) => ({ id: key, title, url })),
          items: cards.map(({ parent, url }) => parent && { ...parent, url: parent.key.includes("/") ? `https://github.com/${parent.key.replace("#", "/issues/")}` : `${new URL(url).origin}/browse/${parent.key}` }),
          blockers: parts.map((p) => (p.account === HUB ? [] : (machines.open_jira_issue({ key: p.issue }) as { links: { how: string; card: { key: string; title: string; state: { done: boolean } } }[] }).links)
            .filter((l) => l.how === "is blocked by" && !l.card.state.done).map((l) => ({ site: "acme.atlassian.net", key: l.card.key, title: l.card.title }))),
        };
      }
      if (params.account === HUB && method === "read_jira_code") return "relay" as T;
      if (params.account === HUB && method.includes("_jira_")) return structuredClone(hub.asked[method](params)) as T;
      if (method in chats) return structuredClone(await chats[method](params)) as T;
      if (method in machines) return structuredClone(await machines[method](params)) as T;
      if (!(method in answers)) throw { code: "unknown-method", message: `there is no method \`${method}\`` };
      return structuredClone(answers[method]) as T;
    },
    async forward(port) {
      return port;
    },
    async unforward() {},
    mockup: "/phone/public/mockup.html",
    async editors() {
      return [{ id: "code", name: "VS Code" }, { id: "zed", name: "Zed" }];
    },
    async edit(editor, folder, path, line) {
      console.info(`editor: ${editor} ${folder} ${path}:${line}`);
    },
    zoom(by) {
      document.documentElement.style.zoom = String(by);
    },
    badge() {},
    async notify(title, body) {
      console.info(`notification: ${title}. ${body}`);
      return false;
    },
    open(url) {
      window.open(url, "_blank", "noreferrer");
    },
  };
}

/** The tabs of a browser. There is no page behind one, so none is ever shown.
 *  `?browser=missing` is a machine without a Chrome. */
function fakeBrowser(is: string | null, tell: (event: string, data: unknown) => void): Record<string, (p: Record<string, unknown>) => unknown> {
  let program: Program = is === "missing" ? { is: "missing" } : { is: "ready" };
  const tabs = new Map<unknown, WebTab[]>();
  let made = 0;
  return {
    read_browser: ({ workspaceId }) => ({ program, tabs: tabs.get(workspaceId) ?? [], running: false }),
    add_tab: ({ workspaceId, url }) => {
      // `?browser=agent`: somebody is at it already.
      const tab: WebTab = { id: `tab${++made}`, url: `http://${url}`, title: "", ...(is === "agent" ? { agent: "s0" } : {}) };
      tabs.set(workspaceId, [...(tabs.get(workspaceId) ?? []), tab]);
      return tab;
    },
    close_tab: ({ workspaceId, tab }) => { tabs.set(workspaceId, tabs.get(workspaceId)!.filter((t) => t.id !== tab)); return null; },
    stop_agent_at_tab: ({ workspaceId, tab }) => { delete tabs.get(workspaceId)!.find((t) => t.id === tab)!.agent; return null; },
    look_at_tab: () => { throw { code: "failed", message: "An invented machine shows no pages." }; },
    list_ports: () => [{ port: 5432, program: "postgres", dir: null }, { port: 5173, program: "node", dir: "/home/dev/work/relay" }],
    get_browser: () => {
      const total = 180 * 1024 * 1024;
      [0.2, 0.6, 1].forEach((far, i) => setTimeout(() => {
        program = far < 1 ? { is: "downloading", done: total * far, total } : { is: "ready" };
        tell("browser://changed", { workspaceId: "" });
      }, 400 * (i + 1)));
      program = { is: "downloading", done: 0, total: 0 };
      return null;
    },
  };
}

/** A made-up disk with the projects on it, and the methods that look through it. */
function fakeProjects(workspaces: Workspace[], tell: (event: string) => void, connected: boolean): Record<string, (p: Record<string, unknown>) => unknown> {
  const jira: JiraAccount[] = connected ? [{ id: "jira0", site: "acme.atlassian.net", email: "dev@acme.com", name: "Dev", held: "keychain" }] : [];
  const HOME = "/home/dev";
  const repositories = new Set([...workspaces.map((w) => w.path), `${HOME}/work/ledger`]);
  const folders = new Set(["/", "/home", HOME, `${HOME}/Documents`, `${HOME}/Downloads`, `${HOME}/work`, `${HOME}/work/scratch`, `${HOME}/work/ledger/web`, ...repositories]);
  folders.delete("");
  const failed = (message: string) => ({ code: "failed", message });
  const up = (path: string) => path.slice(0, path.lastIndexOf("/")) || "/";
  const add = (path: string, id: unknown): Workspace => {
    const was = workspaces.find((w) => w.path === path);
    if (was) throw failed(`This folder is already the project ${was.name}.`);
    let made = workspaces.find((w) => w.id === id);
    if (made) made.path = path;
    else workspaces.push((made = { id: `p-${workspaces.length}`, name: path.slice(path.lastIndexOf("/") + 1), color: "#6ea0ff", path }));
    tell("workspaces://changed");
    return made;
  };
  return {
    look_in_folder: ({ path }) => {
      const at = (String(path).replace(/^~|^$/, HOME).replace(/(.)\/+$/, "$1"));
      if (!folders.has(at)) throw failed(`There is no folder ${path}.`);
      const above = [at];
      while (above[0] !== "/") above.unshift(up(above[0]));
      return {
        path: at, parent: at === "/" ? null : up(at),
        repository: above.find((a) => repositories.has(a)) ?? null,
        project: workspaces.find((w) => w.path === at)?.name ?? null,
        folders: [...folders].filter((f) => f !== "/" && up(f) === at).sort().map((f) => ({ name: f.slice(f.lastIndexOf("/") + 1), git: repositories.has(f) })),
        more: false,
      };
    },
    make_folder: ({ within, name }) => {
      const at = `${within}/${String(name).trim()}`;
      if (folders.has(at)) throw failed(`There is a ${name} here already.`);
      folders.add(at);
      return at;
    },
    add_project: ({ path, workspaceId }) => add(String(path), workspaceId),
    describe_project: ({ workspaceId, name, color, github }) => {
      const w = workspaces.find((w) => w.id === workspaceId)!;
      if (github && !(github as Github).gitName !== !(github as Github).gitEmail) throw failed("Commits need a name and an email address together.");
      Object.assign(w, { name, color, github });
      tell("workspaces://changed");
      return { ...w };
    },
    clone_project: ({ url, within, workspaceId }) => {
      const name = /[/:]([^/:]+?)(\.git)?$/.exec(String(url))?.[1];
      if (!name || !/^(https:|ssh:|git@)/.test(String(url))) throw failed("That is not the address of a repository. It begins with https:// or ssh://, or is like git@host:owner/name.");
      const at = `${within}/${name}`;
      folders.add(at);
      repositories.add(at);
      return add(at, workspaceId);
    },
    list_jira_accounts: () => [...jira],
    connect_jira: ({ site, email, token }) => {
      const host = String(site).replace(/^https:\/\//, "").replace(/\/.*/, "");
      if (!/^[\w-]+(\.atlassian\.net)?$/.test(host)) throw failed("Write the site as acme.atlassian.net. Only Jira Cloud can be connected, by its address at Atlassian.");
      const at = host.includes(".") ? host : `${host}.atlassian.net`;
      if (token === "wrong") throw failed(`${at} does not accept this email address and token. A token is copied whole, once, when it is made, and works only with the address of the account it was made in.`);
      const had = jira.find((a) => a.site === at && a.email === email);
      if (had) return had;
      const made: JiraAccount = { id: `jira${jira.length}`, site: at, email: String(email), name: "Dev", held: "keychain" };
      jira.push(made);
      return made;
    },
    remove_jira_account: ({ id }) => { jira.splice(jira.findIndex((a) => a.id === id), 1); return null; },
    list_jira_projects: ({ query }) => JIRA.filter((p) => `${p.key} ${p.name}`.toLowerCase().includes(String(query).toLowerCase())),
    check_jira: ({ scope }) => ({ scope, lacks: (scope as Tracker).project === "OPS" ? ["create issues", "move issues"] : [] }),
    save_tracker: ({ workspaceId, tracker }) => {
      const t = tracker as Tracker | null;
      if (t?.type === "github-repo" && !/^[\w-]+\/[\w.-]+$/.test(t.repo ?? "")) throw failed(`“${t.repo}” is not a repository. Write it as owner/name.`);
      if (t?.root?.kind === "path" && !folders.has(t.root.path)) throw failed(`there is no folder ${t.root.path}`);
      const of = workspaces.find((w) => w.id === workspaceId)!;
      of.tracker = t && { providers: [t] };
      tell("workspaces://changed");
      return of;
    },
    remove_project: ({ workspaceId }) => {
      if (workspaceId === "relay") throw failed("3 of its tasks are not done. Finish or delete them first.");
      workspaces.splice(workspaces.findIndex((w) => w.id === workspaceId), 1);
      tell("workspaces://changed");
      return null;
    },
  };
}

/** The server: one project and a session that one here started, through a relay and then direct,
 *  or over SSH with `?route=ssh`.
 *  Any other machine has unpaired this one. */
function otherMachine(lets: boolean, bySsh: boolean): Host {
  const chats = fakeChats(() => {}, true, lets);
  const answers: Record<string, unknown> = {
    list_workspaces: [{ id: "deploy", name: "deploy", color: "#7fb7be", path: "/srv/deploy" }],
    list_sessions: { you: "client-2", sessions: [] },
    load_layout: [],
    session_snapshots: {},
    list_ports: [
      { port: 5173, program: "node", dir: "/srv/deploy/.worktrees/preview-banner" },
      { port: 8080, program: "java", dir: "/srv/deploy" },
    ],
  };
  return {
    async attach(heard) {
      await new Promise((r) => setTimeout(r, 300));
      if (!lets) throw { kind: "notPaired", message: "this device is not paired with the machine" } satisfies NotAttached;
      setTimeout(() => heard({ kind: "route", way: bySsh ? "ssh" : "relayed" }), 0);
      if (!bySsh) setTimeout(() => heard({ kind: "route", way: "direct" }), 2000);
      return { version: "0.6.0", outdated: false };
    },
    async call<T>(method: string, params: Record<string, unknown> = {}) {
      if (method in chats) return structuredClone(await chats[method](params)) as T;
      if (method === "list_pools") throw { code: "unknown-method", message: "there is no method `list_pools`" };
      if (!(method in answers)) throw { code: "failed", message: "devices are paired and unpaired at the machine itself" };
      return structuredClone(answers[method]) as T;
    },
    async forward(port) {
      await new Promise((r) => setTimeout(r, 200));
      if (port === 8080) throw { code: "failed", message: "nothing answers on port 8080 there (Connection refused)" };
      // As though this machine had the port taken already.
      return port === 5173 ? 5174 : port;
    },
    async unforward() {},
    async editors() {
      return [{ id: "code", name: "VS Code" }, { id: "zed", name: "Zed" }];
    },
    async edit(editor, folder, path, line) {
      console.info(`editor: ${editor} ${folder} ${path}:${line}`);
    },
    zoom(by) {
      document.documentElement.style.zoom = String(by);
    },
    badge() {},
    async notify(title, body) {
      console.info(`notification: ${title}. ${body}`);
      return false;
    },
    open(url) {
      window.open(url, "_blank", "noreferrer");
    },
  };
}
