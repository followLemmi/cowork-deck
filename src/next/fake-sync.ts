/** A sync with nothing behind it. `?sync` begins with it on, a question and a machine;
 *  otherwise it is off. */
import type { Workspace } from "./model";
import type { Shared } from "./sync";

const KEY = "KQ4R-7NBT-W2EM-XJ5D-6HVA-P3GC-ZLS2";
const CODE = "M7TD-QX4K-2RNB-VE6J-HW3P-A5GC-YLF7";

export function fakeSync(on: boolean, projects: Workspace[], tell: (event: string) => void): Record<string, (p: Record<string, unknown>) => unknown> {
  const now = Date.now();
  const failed = (message: string) => ({ code: "failed", message });
  const me = { id: "m1", name: "workstation", addedMs: now - 9 * 86_400_000, me: true };
  const off: Shared = { server: true, on: false, machines: [], every: false, shared: [], away: [], alike: [], doneMs: null, problem: null, odd: [] };
  const none = { relay: { at: "default", url: null as string | null }, sync: { at: "default", url: null as string | null } };
  let servers = none;
  let state: Shared = on ? {
    ...off, on: true, every: true, machines: [me, { id: "m2", name: "travel-laptop", addedMs: now - 5 * 86_400_000, me: false }],
    shared: projects.map((w) => w.id).filter((id) => id !== "relay"), away: [{ id: "recipes", name: "recipes" }], doneMs: now - 40_000,
    alike: [{ came: "r2", cameName: "relay-server", mine: "relay", mineName: "relay", repo: "git@github.com:acme/relay.git" }],
  } : off;
  const set = (more: Partial<Shared>) => { state = { ...state, ...more }; tell("vault://changed"); return null; };
  const begin = (every: unknown) => set({ ...off, on: true, every: !!every, machines: [me], shared: every ? projects.map((w) => w.id) : [], doneMs: Date.now() });
  return {
    read_vault: () => state,
    read_servers: () => servers,
    save_servers: ({ line }) => {
      if (line !== null && !String(line).trim().startsWith("cowork-servers:")) throw failed("This is not a line of `npm run servers`. It begins with cowork-servers:");
      servers = line === null ? none : { relay: { at: "own", url: "https://relay.example" }, sync: { at: "own", url: "https://sync.example" } };
      return { now: true };
    },
    make_vault: ({ every }) => { begin(every); return KEY; },
    join_vault: ({ code, every }) => {
      if (String(code).replace(/\W/g, "").toUpperCase() !== CODE.replace(/-/g, "")) throw failed("This code is not open any more, or was never given. Ask for a new one.");
      begin(every);
      return set({ machines: [me, { id: "m2", name: "travel-laptop", addedMs: Date.now(), me: false }] });
    },
    leave_vault: () => set(off),
    erase_vault: () => set(off),
    sync_vault: () => { set({ doneMs: Date.now() }); return state; },
    invite_to_vault: () => CODE,
    renew_vault_key: () => KEY,
    add_to_vault: ({ machine }) => set({ machines: [...state.machines, { id: String(machine), name: "build-server", addedMs: Date.now(), me: false }] }),
    remove_from_vault: ({ machine }) => set({ machines: state.machines.filter((m) => m.id !== machine) }),
    share_project: ({ workspaceId, travels }) => workspaceId
      ? set({ shared: travels ? [...state.shared, String(workspaceId)] : state.shared.filter((id) => id !== workspaceId) })
      : set({ every: !!travels, ...(travels ? { shared: projects.map((w) => w.id).filter((id) => !state.alike.some((q) => q.mine === id)) } : {}) }),
    bring_project: ({ workspaceId }) => {
      const back = state.away.find((w) => w.id === workspaceId)!;
      projects.push({ id: back.id, name: back.name, color: "#7fb7be", path: "" });
      tell("workspaces://changed");
      return set({ away: state.away.filter((w) => w !== back), shared: [...state.shared, back.id] });
    },
    answer_alike: ({ came, mine }) => set({ alike: state.alike.filter((q) => q.came !== came), shared: [...state.shared, String(mine)] }),
  };
}
