/** Invented secrets of an invented project. What is written in one is dropped, as in the core. */
import type { Secret } from "./deck";

export function fakeSecrets(empty: boolean, workspace: string): Record<string, (params: Record<string, unknown>) => unknown> {
  const all = new Map<string, Secret[]>(empty ? [] : [[workspace, [
    { id: "1", name: "DATABASE_URL", folder: null, copy: null, held: "keychain", gone: false },
    { id: "2", name: "DATABASE_URL", folder: "/home/me/code/harbor-old-basket", copy: "Old basket", held: "keychain", gone: true },
    { id: "3", name: "PAYMENTS_TEST_KEY", folder: null, copy: null, held: "keychain", gone: false },
  ]]]);
  const of = (id: unknown) => all.get(String(id)) ?? [];
  return {
    list_secrets: ({ workspaceId }) => structuredClone(of(workspaceId)),
    set_secret: ({ workspaceId, name, folder, value }) => {
      if (String(value).trim().length < 4) throw { code: "failed", message: "A secret has at least 4 characters. A shorter one cannot be hidden in what a command prints." };
      const rest = of(workspaceId).filter((s) => s.name !== name || s.folder !== (folder ?? null));
      const copy = folder ? String(folder).split("/").pop()! : null;
      const mine: Secret = { id: crypto.randomUUID(), name: String(name), folder: (folder as string) ?? null, copy, held: "keychain", gone: false };
      all.set(String(workspaceId), [...rest, mine].sort((a, b) => a.name.localeCompare(b.name)));
      return null;
    },
    remove_secret: ({ workspaceId, id }) => { all.set(String(workspaceId), of(workspaceId).filter((s) => s.id !== id)); return null; },
  };
}
