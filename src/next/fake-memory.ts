/** An invented memory, for `fake-host.ts`. `is`: `none` has no search model yet. */
import type { Hit, IndexState, Job, Kept, Room } from "./memory";

const TOTAL = 479_000_000;

export function fakeMemory(empty: boolean, is: string | null, tell: (event: string, data: unknown) => void): Record<string, (p: Record<string, unknown>) => unknown> {
  const now = new Date();
  const day = (back: number) => new Date(now.getTime() - back * 86_400_000).toISOString().slice(0, 10);
  const files = new Map<string, { markdown: string; mtime: number }>();
  const note = (project: string, back: number, title: string, tldr: string, rest = "") => {
    const d = day(back);
    files.set(`${project}/Sessions/${d.slice(0, 7)}/${d.slice(8)}-${title.toLowerCase().replace(/[^a-z]+/g, "-")}.md`, {
      markdown: `---\ndate: ${d}\nworkspace: ${project}\ntags:\n  - session\nsaved: capture\n---\n\n# ${d} — ${title}\n\n## TL;DR\n${tldr}\n${rest}`, mtime: now.getTime() / 1000 - back * 86_400,
    });
  };
  if (!empty) {
    note("billing-api", 1, "Settling a refund once", "A refund could be settled twice when the bank answered late. `settle()` now takes the ledger row's lock first.", "\n## Decisions\n- The lock is on the ledger row and not on the refund, because a payout reads the same row.\n- Tried again three times, then a person is asked.\n\n## Next steps\n- Tell support where they see the tries.\n");
    note("billing-api", 4, "Why the nightly report was empty", "The report ran before the import had ended. It waits for the import now.");
    note("relay", 2, "The order of imported notes", "Notes keep the order of the file they came from, by a number of their own.");
    note("relay", 9, "Reconnecting after sleep", "The socket is thought dead after 20 s without an answer. Sleep was mistaken for a slow network.");
    note("relay", 15, "Moving to the new parser", "The old parser is gone. Two of its quirks are kept for files from before.");
    note("relay", 21, "A slow first start", "The index was built twice. The second time is gone, and the start takes 2 s.");
    note("relay", 30, "What the logs may say", "Nothing of what people write goes into a log.");
    note("relay", 38, "Trying another queue", "Tried and left: it loses what is in flight when it restarts.");
    note("relay", 44, "Names of the settings", "Every setting is named after what it changes.");
    files.set("relay/Facts.md", { mtime: now.getTime() / 1000 - 90_000, markdown: `- ${day(38)} [superseded ${day(9)}] The socket is thought dead after 60 s\n- ${day(9)} [active] The socket is thought dead after 20 s\n- ${day(30)} [active] Logs hold nothing of what people write\n- ${day(15)} [active] Files from before May are read with two quirks of the old parser\n` });
    files.set(`Diaries/reviewer/${day(1).slice(0, 7)}.md`, { mtime: now.getTime() / 1000 - 80_000, markdown: `# ${day(1).slice(0, 7)} — reviewer\n\n- ${day(12)} | relay | medium | tests | A test slept for a second and failed on a slow machine. | Wait for what is to happen, not for a time.\n- ${day(1)} | billing-api | high | locking | Two rows were locked in a different order in two places. | Write the order down once, and take locks by it.\n` });
  }
  const jobs: Job[] = empty ? [] : [
    ...[1, 2, 3].map((n): Job => ({ jobId: `done${n}`, workspaceId: "relay", sessionName: "x", sessionId: "x", state: "done", lastError: null, cost: { inputTokens: 5200 + n * 310, outputTokens: 420, usd: 0.007 } })),
    { jobId: "bad", workspaceId: "harbor", sessionName: "Faster container starts", sessionId: "x", state: "failed", lastError: "Claude Code said: you have hit your limit", cost: null },
  ];
  const rooms: Room[] = [
    { name: "architect", description: "Decisions that turned out wrong, or right for a reason worth remembering." },
    { name: "reviewer", description: "What reviews keep finding: mistakes somebody had to point out." },
  ];
  const model: IndexState["model"] = { state: is === "none" ? "absent" : is === "partial" ? "partial" : "present", have: is === "partial" ? 183_000_000 : 0, total: TOTAL };
  const changed = () => tell("memory://changed", null);
  const list = (): Kept[] => [...files].map(([file, { markdown, mtime }]): Kept => {
    const at = file.split("/");
    const diary = at[0] === "Diaries";
    return {
      file, scope: at[0], room: diary ? at[1] : null, kind: diary ? "diary" : at[1] === "Facts.md" ? "facts" : "session", size: markdown.length, mtime,
      when: diary ? at[2].slice(0, 7) : at[2] ? `${at[2]}-${at[3].slice(0, 2)}` : "", title: /^# (.*)$/m.exec(markdown)?.[1] ?? "Facts",
    };
  }).sort((a, b) => b.mtime - a.mtime);
  const put = (file: string, markdown: string) => { files.set(file, { markdown, mtime: Date.now() / 1000 }); changed(); };
  const read = (file: string) => files.get(file)?.markdown;
  return {
    memory_notes: list,
    memory_jobs: () => jobs.map((j) => ({ ...j })),
    memory_status: (): IndexState => ({ state: empty ? "absent" : "ready", files: files.size, chunks: files.size * 3, model: { ...model } }),
    memory_warm: () => true,
    memory_read_note: ({ file }) => {
      const markdown = read(String(file));
      if (markdown === undefined) throw { code: "failed", message: "that note is not there" };
      return { path: file, markdown };
    },
    memory_save_note: ({ file, markdown }) => { put(String(file), String(markdown)); return null; },
    memory_search: ({ query }) => new Promise<Hit[]>((done) => setTimeout(() => done(list().filter((n) => n.kind !== "facts").slice(0, /nothing/.test(String(query)) ? 0 : 3).map((n, i) => ({
      file: n.file, scope: n.scope, room: n.room, date: n.when, score: 0.8 - i / 10, text: files.get(n.file)!.markdown.replace(/^---[\s\S]*?---\n+# .*\n/, ""),
    }))), 500)),
    memory_download_model: () => {
      let got = model.have;
      const step = () => {
        got = Math.min(TOTAL, got + TOTAL / 8);
        tell("memory://model", { phase: "fetching", got, total: TOTAL });
        if (got < TOTAL) return void setTimeout(step, 400);
        tell("memory://model", { phase: "verifying", got, total: TOTAL });
        setTimeout(() => { model.state = "present"; tell("memory://model", { phase: "ready", got, total: TOTAL }); }, 700);
      };
      setTimeout(step, 300);
      return true;
    },
    memory_retry_job: ({ jobId }) => {
      const job = jobs.find((j) => j.jobId === jobId)!;
      job.state = "running";
      changed();
      return true;
    },
    memory_write_note: ({ workspaceId, title, tldr, body }) => {
      note(String(workspaceId), 0, String(title), String(tldr), body ? `\n## Notes\n${body}\n` : "");
      changed();
      return [...files.keys()].pop();
    },
    memory_add_fact: ({ workspaceId, fact }) => { put(`${workspaceId}/Facts.md`, `${read(`${workspaceId}/Facts.md`) ?? ""}- ${day(0)} [active] ${fact}\n`); return null; },
    memory_supersede_fact: ({ workspaceId, old, replacement }) => {
      const was = read(`${workspaceId}/Facts.md`) ?? "";
      const line = was.split("\n").find((l) => l.endsWith(`[active] ${old}`));
      if (line) put(`${workspaceId}/Facts.md`, was.replace(line, `${line.replace("[active]", `[superseded ${day(0)}]`)}\n- ${day(0)} [active] ${replacement}`));
      return !!line;
    },
    memory_add_lesson: ({ room, workspace, severity, category, what, avoid }) => {
      const file = `Diaries/${room}/${day(0).slice(0, 7)}.md`;
      put(file, `${read(file) ?? `# ${day(0).slice(0, 7)} — ${room}\n\n`}- ${day(0)} | ${workspace} | ${severity} | ${category} | ${what} | ${avoid}\n`);
      return null;
    },
    memory_rooms: () => rooms.map((r) => ({ ...r })),
    memory_save_room: ({ name, description }) => {
      const known = rooms.find((r) => r.name === name);
      if (known) known.description = String(description); else rooms.push({ name: String(name), description: String(description) });
      return name;
    },
    memory_rename_room: ({ from, to }) => { rooms.find((r) => r.name === from)!.name = String(to); return to; },
    memory_retire_room: ({ name }) => { rooms.splice(rooms.findIndex((r) => r.name === name), 1); return true; },
  };
}
