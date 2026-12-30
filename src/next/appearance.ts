/** How this window looks. The choice is this screen's and not the daemon's, so it is
 *  kept in the window. */

export type Theme = "system" | "light" | "dark";

export interface Appearance {
  theme: Theme;
  /** `null` follows the system. */
  glass: boolean | null;
  /** How large everything is drawn, one of {@link SIZES}. */
  size: number;
}

export const SIZES = [0.9, 1, 1.1, 1.25, 1.5] as const;

const KEY = "cowork.appearance";
const DARK = "(prefers-color-scheme: dark)";
const SOLID = "(prefers-reduced-transparency: reduce)";

const prefers = (query: string): boolean => window.matchMedia?.(query).matches ?? false;

export function saved(): Appearance {
  try {
    const { theme, glass, size } = JSON.parse(localStorage.getItem(KEY) ?? "{}") as Partial<Appearance>;
    return {
      theme: theme === "light" || theme === "dark" ? theme : "system",
      glass: typeof glass === "boolean" ? glass : null,
      size: SIZES.find((s) => s === size) ?? 1,
    };
  } catch {
    return { theme: "system", glass: null, size: 1 };
  }
}

/** The next size up or down, or the same at the end. */
export const sizeBy = (size: number, by: 1 | -1): number =>
  SIZES[Math.max(0, Math.min(SIZES.length - 1, SIZES.indexOf(size as 1) + by))];

const watchers = new Set<() => void>();
let chosen: { raw: string | null; is: Appearance } | null = null;

/** The same object until something else is chosen. */
export function appearance(): Appearance {
  let raw: string | null = null;
  try { raw = localStorage.getItem(KEY); } catch { return chosen?.is ?? saved(); }
  if (!chosen || chosen.raw !== raw) chosen = { raw, is: saved() };
  return chosen.is;
}
export const watchAppearance = (tell: () => void): (() => void) => {
  watchers.add(tell);
  return () => { watchers.delete(tell); };
};

export function look(change: Partial<Appearance>): void {
  const to = { ...appearance(), ...change };
  try {
    localStorage.setItem(KEY, JSON.stringify(to));
  } catch {
    // It holds until the window closes.
    chosen = { raw: null, is: to };
  }
  for (const tell of watchers) tell();
}

/** What the two choices come to here and now. */
export function resolved({ theme, glass }: Appearance): { theme: "light" | "dark"; glass: boolean } {
  return {
    theme: theme === "system" ? (prefers(DARK) ? "dark" : "light") : theme,
    glass: glass ?? !prefers(SOLID),
  };
}

/** Whether the engine can blur what is behind an element and nothing else. The one of
 *  the app on Linux cannot: see `.glass` in `next.css`. */
export const blurs = (agent: string): boolean => !/Linux/.test(agent) || /Chrom|Firefox/.test(agent);

export function apply(appearance: Appearance): void {
  const { theme, glass } = resolved(appearance);
  document.documentElement.dataset.theme = theme;
  document.documentElement.dataset.glass = glass ? "on" : "off";
  if ("OLD_ENGINE" in window) document.documentElement.dataset.engine = "old";
  document.documentElement.dataset.blur = blurs(navigator.userAgent) ? "on" : "off";
}

/** Call back when the system changes its mind. */
export function onSystemChange(tell: () => void): () => void {
  const queries = [DARK, SOLID].map((q) => window.matchMedia?.(q)).filter(Boolean);
  for (const q of queries) q.addEventListener("change", tell);
  return () => { for (const q of queries) q.removeEventListener("change", tell); };
}
