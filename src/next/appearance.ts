/** Light or dark, and whether glass is glass. The choice is this screen's and not
 *  the daemon's, so it is kept in the window. */

export type Theme = "system" | "light" | "dark";

export interface Appearance {
  theme: Theme;
  /** `null` follows the system. */
  glass: boolean | null;
}

const KEY = "cowork.appearance";
const DARK = "(prefers-color-scheme: dark)";
const SOLID = "(prefers-reduced-transparency: reduce)";

const prefers = (query: string): boolean => window.matchMedia?.(query).matches ?? false;

export function saved(): Appearance {
  try {
    const { theme, glass } = JSON.parse(localStorage.getItem(KEY) ?? "{}") as Partial<Appearance>;
    return {
      theme: theme === "light" || theme === "dark" ? theme : "system",
      glass: typeof glass === "boolean" ? glass : null,
    };
  } catch {
    return { theme: "system", glass: null };
  }
}

export function save(to: Appearance): void {
  try {
    localStorage.setItem(KEY, JSON.stringify(to));
  } catch {
    // It holds until the window closes.
  }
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
  document.documentElement.dataset.blur = blurs(navigator.userAgent) ? "on" : "off";
}

/** Call back when the system changes its mind. */
export function onSystemChange(tell: () => void): () => void {
  const queries = [DARK, SOLID].map((q) => window.matchMedia?.(q)).filter(Boolean);
  for (const q of queries) q.addEventListener("change", tell);
  return () => { for (const q of queries) q.removeEventListener("change", tell); };
}
