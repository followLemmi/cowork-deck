/** Invented shells: a prompt, an echo and a few commands. `sleep` goes on running,
 *  and `flood` prints more than anyone reads. */
import type { Heard } from "./host";
import type { Info } from "./model";

const PRINTS: Record<string, string> = {
  "": "",
  ls: "\x1b[34mdocs\x1b[0m  \x1b[34msrc\x1b[0m  \x1b[34mtests\x1b[0m  package.json  README.md\r\n",
  "npm test": "\x1b[2m> relay@1.8.0 test\x1b[0m\r\n\r\n \x1b[32m✓\x1b[0m tests/settle.test.ts \x1b[2m(12 tests)\x1b[0m\r\n \x1b[31m✗\x1b[0m tests/cart.test.ts \x1b[2m(3 tests)\x1b[0m\r\n   \x1b[33mexpected 0 to be null\x1b[0m\r\n\r\n Tests  \x1b[31m1 failed\x1b[0m, \x1b[32m14 passed\x1b[0m\r\n",
  "git status": "On branch \x1b[36mfix-refund-retry\x1b[0m\r\nnothing to commit, working tree clean\r\n",
  flood: `${"x".repeat(99)}\n`.repeat(30_000).replace(/\n/g, "\r\n"),
};

export function fakeShells(sessions: Info[], tell: (heard: Heard) => void): Record<string, (p: Record<string, unknown>) => unknown> {
  const all = new Map<string, { info: Info; printed: string; line: string; busy: boolean; sent: boolean }>();
  const send = (session: string, offset: number) => {
    const { printed } = all.get(session)!;
    for (let at = offset; at < printed.length; at += 32_768) {
      tell({ kind: "output", session, offset: at, data: btoa(printed.slice(at, at + 32_768)) });
    }
  };
  const print = (session: string, text: string) => {
    const it = all.get(session)!;
    const at = it.printed.length;
    it.printed += [...new TextEncoder().encode(text)].map((b) => String.fromCharCode(b)).join("");
    if (it.sent) send(session, at);
  };
  const prompt = (session: string) => {
    const { cwd } = all.get(session)!.info;
    print(session, `\x1b[32mdev\x1b[0m \x1b[34m${cwd.slice(cwd.lastIndexOf("/") + 1)}\x1b[0m $ `);
  };
  const close = (session: unknown) => {
    const it = all.get(String(session));
    if (!it) return;
    all.delete(it.info.session);
    sessions.splice(sessions.indexOf(it.info), 1);
    tell({ kind: "ended", session: it.info.session });
    tell({ kind: "event", event: "sessions://changed", data: null });
  };
  return {
    start_shell_session({ session, cwd, workspaceId }) {
      const info: Info = {
        session: String(session), kind: "shell", cwd: String(cwd), workspaceId: workspaceId as string | null,
        scheduledSkillId: null, startedMs: Date.now(), state: "idle", exit: null,
      };
      sessions.push(info);
      all.set(info.session, { info, printed: "", line: "", busy: false, sent: true });
      setTimeout(() => prompt(info.session), 50);
      tell({ kind: "event", event: "sessions://changed", data: null });
      return { auth: { account: null, degraded: null }, identity: null, program: "bash" };
    },
    attach_session({ session, offset }) {
      all.get(String(session))!.sent = true;
      send(String(session), Number(offset));
    },
    detach_session: ({ session }) => { all.get(String(session))!.sent = false; },
    claim_session: () => null,
    resize_session: () => null,
    write_session({ session, data }) {
      const id = String(session);
      const it = all.get(id);
      if (!it) throw { code: "no-session", message: "no-session" };
      for (const key of String(data)) {
        if (key === "\x03" || (key === "\r" && !it.busy)) {
          const line = it.line.trim();
          it.line = "";
          it.busy = key === "\r" && line.startsWith("sleep");
          print(id, key === "\r" ? "\r\n" : "^C\r\n");
          if (line === "exit" && key === "\r") return close(id);
          if (it.busy) continue;
          if (key === "\r") print(id, PRINTS[line] ?? `bash: ${line}: command not found\r\n`);
          prompt(id);
        } else if (key === "\x7f") {
          if (it.line) print(id, "\b \b");
          it.line = it.line.slice(0, -1);
        } else {
          it.line += key;
          print(id, key);
        }
      }
    },
    session_jobs: ({ session }) => Number(all.get(String(session))?.busy ?? false),
    close_session: ({ session }) => close(session),
  };
}
