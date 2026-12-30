/** An invented microphone, for `fake-host.ts`. `is`: `none` has no model yet, `unable` no
 *  recorder, `deaf` hears nothing. */
import type { Hearing } from "./dictation";

const TOTAL = 252_558_256;

export function fakeDictation(is: string | null): Record<string, (p: Record<string, unknown>) => unknown> {
  let whole = is !== "none";
  let got: number | null = null;
  let since: number | null = null;
  return {
    read_dictation: (): Hearing => {
      if (got !== null && (got += 17_000_000) >= TOTAL) { got = null; whole = true; }
      return {
        unable: is === "unable" ? "Dictating needs a recorder: pw-record, parec or arecord, and none of them is installed." : null,
        model: { state: whole ? "present" : "absent", have: whole ? TOTAL : 0, total: TOTAL },
        fetching: got === null ? null : { got, total: TOTAL },
        problem: null,
        recording: since === null ? null : { seconds: Math.floor((Date.now() - since) / 1000), level: Math.abs(Math.sin(Date.now() / 170) * Math.sin(Date.now() / 410)), ended: false },
      };
    },
    fetch_dictation: () => { got = 0; return null; },
    start_dictation: () => { since = Date.now(); return null; },
    drop_dictation: () => { since = null; return null; },
    end_dictation: () => {
      since = null;
      if (is === "deaf") throw { code: "failed", message: "No words were heard in it." };
      return "Сделай rebase ветки feature/login на dev и открой pull request.";
    },
    list_words: () => ["dev", "feature/login"],
  };
}
