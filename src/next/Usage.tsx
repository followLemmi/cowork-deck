/** What the login of each runtime has left, and how much of that is about a profile.
 *  A number says where it comes from unless it is the account's own (ADR-0009), and
 *  paid credit stands apart from the limits. */
import { useEffect, useState, useSyncExternalStore } from "react";
import type { Deck } from "./deck";
import type { LimitWindow, Offered, Profile, ReadProfiles, RuntimeUsage, Usage } from "./model";

/** The daemon asks the runtimes no more often than this either. */
const EVERY = 5 * 60_000;

const NOBODY = () => () => {};

/** `null` until it is known, and `failed` where the daemon does not say, as an older one does not. */
export function useUsage(deck: Deck | undefined): RuntimeUsage[] | null | "failed" {
  const watch = deck?.watch ?? NOBODY;
  const usage = useSyncExternalStore(watch, () => deck?.usage ?? null);
  const open = useSyncExternalStore(watch, () => deck?.read().link.at === "open");
  const [failed, fail] = useState(false);
  useEffect(() => {
    if (!deck || !open) return;
    let left = false;
    const read = () => deck.readUsage().then(() => { if (!left) fail(false); }, () => { if (!left) fail(true); });
    void read();
    const timer = setInterval(read, EVERY);
    return () => { left = true; clearInterval(timer); };
  }, [deck, open]);
  // What was known is still worth more than nothing.
  return usage ?? (failed ? "failed" : null);
}

/** The runtime that new sessions of a project run in, with what its login has left. `null`
 *  where nothing is known, or where the project's profile takes it to another account. */
export function usageOf(workspace: string, read: ReadProfiles | null, all: ReturnType<typeof useUsage>): { runtime: Offered; usage: Usage } | null {
  if (!read || !Array.isArray(all)) return null;
  const profile = read.profiles.find((p) => p.id === read.defaults[workspace]);
  const of = all.find((u) => u.runtime.id === (profile?.runtime ?? read.runtimes[0]?.id));
  if (!of?.usage || profile?.credential || profile?.endpoint || profile?.env.some((v) => of.runtime.elsewhere?.includes(v.name))) return null;
  return { runtime: of.runtime, usage: of.usage };
}

const count = (n: number) => new Intl.NumberFormat("en", { notation: "compact", maximumFractionDigits: 1 }).format(n);

/** How much of a window is used, with where that comes from if not from the account. `null` when nobody knows. */
export function reading(w: LimitWindow): string | null {
  const from = w.source === "observed" ? " by this app only" : w.source === "estimated" ? ", an estimate" : "";
  const spent = w.state === "exhausted" ? "spent" : null;
  if (w.usedFraction !== null) return spent ?? `${Math.round(w.usedFraction * 100)}% used${from}`;
  if (w.amount) return spent ?? `${count(w.amount.used)}${w.amount.limit === null ? "" : ` of ${count(w.amount.limit)}`} ${w.amount.unit} used${from}`;
  return spent;
}

/** When it is full again: a time today, with the weekday within a week, where it can only be
 *  the next one, and the date alone after that. */
export function resets(at: number, now: number): string {
  const d = new Date(at);
  const time = d.toLocaleTimeString(undefined, { hour: "numeric", minute: "2-digit" });
  const days = (at - now) / 86_400_000;
  if (new Date(now).toDateString() === d.toDateString()) return time;
  return days < 6 ? `${d.toLocaleDateString(undefined, { weekday: "short" })} ${time}`
    : d.toLocaleDateString(undefined, { day: "numeric", month: "short" });
}

export const known = (u: Usage) => u.windows.filter((w) => reading(w) !== null);

/** Why there is no number to show. */
export const silence = (name: string, u: Usage) =>
  u.error ? `${name}: ${u.error}` : u.windows.find((w) => w.note)?.note ?? `${name} reports no limits`;

/** One line about what a profile has left. `p` is `null` for the runtime's own settings. */
export function profileUsage(p: Profile | null, runtime: Offered | undefined, all: ReturnType<typeof useUsage>): string {
  const name = runtime?.name ?? p?.runtime ?? "";
  if (p?.credential) return `Paid by its key, for which ${name} reports no limits`;
  if (p?.endpoint) return `${name} reports no limits for another endpoint`;
  const moved = p?.env.find((v) => runtime?.elsewhere?.includes(v.name));
  if (moved) return `${moved.name} takes it to another account, whose limits are not read here`;
  if (all === "failed") return "Its limits could not be read";
  if (!all) return "Reading its limits…";
  const usage = all.find((u) => u.runtime.id === runtime?.id)?.usage;
  if (!usage) return `${name} is not on the machine`;
  const windows = known(usage).map((w) => `${w.label} ${reading(w)}`);
  if (windows.length === 0) windows.push(silence(name, usage));
  if (usage.credit) windows.push(`Paid: ${usage.credit}`);
  return windows.join(" · ");
}

/** From three quarters it is worth a look, from nine tenths a change of plan. */
export function level(w: LimitWindow): "" | "near" | "out" {
  const f = w.usedFraction ?? 0;
  return w.state === "exhausted" || f >= 0.9 ? "out" : w.state === "near" || f >= 0.75 ? "near" : "";
}

/** How much of a bar is filled. Without a share there is nothing to draw one of. */
export function shareOf(w: LimitWindow): number | null {
  return w.state === "exhausted" ? 1 : w.usedFraction === null ? null : Math.min(1, Math.max(0, w.usedFraction));
}

/** What tells one from another, where there is no room for its name: a model, or how long it is. */
export function shortName({ label }: LimitWindow): string {
  const of = /\((.+)\)$/.exec(label)?.[1];
  if (of && of.toLowerCase() !== "all models") return of;
  return /week/i.test(label) ? "Weekly" : /session/i.test(label) ? "Session" : label.replace(/ limit$/i, "");
}

function Window({ w, now }: { w: LimitWindow; now: number }) {
  const share = shareOf(w);
  return (
    <div className="window" title={w.note ?? undefined}>
      <span className="cut">{w.label}</span>
      {share !== null && (
        <span className={`progress ${level(w)}`} aria-hidden="true"><span style={{ width: `${share * 100}%` }} /></span>
      )}
      <span className={`share ${share === null ? "whole" : level(w)}`}>{reading(w)}</span>
      <span className="dim">{w.resetsAt !== null && `resets ${resets(w.resetsAt, now)}`}</span>
    </div>
  );
}

/** What is left on this machine, runtime by runtime. One that is not here is left out. */
export function UsagePart({ deck, now }: { deck: Deck; now: number }) {
  const all = useUsage(deck);
  if (!Array.isArray(all)) return null;
  const here = all.filter((u) => u.usage);
  if (here.length === 0) return null;
  return (
    <section className="group usage" aria-label="Usage">
      <h3><span>Usage</span></h3>
      <ul className="sheet">
        {here.map(({ runtime, usage }) => (
          <li key={runtime.id}>
            <div className="who">
              <span className="name">{runtime.name}</span>
              {usage!.plan && <span className="dim">{usage!.plan === "apiKey" ? "API key" : usage!.plan}</span>}
            </div>
            <div className="windows">
              {known(usage!).map((w) => <Window key={w.id} w={w} now={now} />)}
              {known(usage!).length === 0 && <p className="dim">{silence(runtime.name, usage!)}</p>}
              {usage!.credit && <p><span className="dim">Paid apart from the plan:</span> {usage!.credit}</p>}
            </div>
          </li>
        ))}
      </ul>
    </section>
  );
}
