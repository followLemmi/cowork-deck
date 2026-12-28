/** Notes in a project's memory: one of a task that is done, or of a chat that goes. */
import type { Host } from "./host";

/** `notes::NoteOf` in the core. */
export interface NoteOf {
  /** Why there can be none here. */
  not: string | null;
  /** What the person said of a note after every task, if they were asked yet. */
  always: boolean | null;
  /** Something was said that no note has told. */
  fresh: boolean;
  /** The last one that was asked for. `path` is `null` when there was nothing worth one. */
  last: { job: string; state: "queued" | "running" | "done" | "failed"; path: string | null; error: string | null } | null;
}

export class Notes {
  private watchers = new Set<() => void>();
  constructor(private readonly host: Host) {}

  readonly watch = (tell: () => void): (() => void) => {
    this.watchers.add(tell);
    return () => this.watchers.delete(tell);
  };
  /** The daemon wrote one, or is at one. */
  readonly changed = (): void => this.watchers.forEach((tell) => tell());

  /** Of the task the session works on, or of the chat it is. */
  readonly of = (session: string) => this.host.call<NoteOf>("note_of", { session });
  readonly leave = (session: string) => this.host.call<NoteOf>("leave_note", { session });
  /** Whether every task that is done leaves one from here on. */
  readonly answer = async (always: boolean): Promise<void> => {
    await this.host.call("save_ui_state", { ui: { captureOnClose: always } });
    this.changed();
  };
  /** Ask after each task again. */
  readonly forget = async (): Promise<void> => {
    await this.host.call("memory_forget_capture_answer");
    this.changed();
  };
  readonly again = (job: string) => this.host.call<boolean>("memory_retry_job", { jobId: job });
  /** The note without its front matter, and as a person has it by now. */
  readonly read = async (path: string): Promise<string> => {
    const { markdown } = await this.host.call<{ markdown: string }>("memory_read_note", { file: path });
    return markdown.replace(/^---\n[\s\S]*?\n---\n/, "").trim();
  };
}
