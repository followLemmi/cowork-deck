/** Two letters for each of some projects, no two the same while there are enough. */
export function shortNames(all: { id: string; name: string }[]): Map<string, string> {
  const taken = new Set<string>();
  return new Map(all.map(({ id, name }) => {
    // At a hump of `payMethods` a word begins as well.
    const words = name.replace(/(\p{Ll})(\p{Lu})/gu, "$1 $2").split(/[^\p{L}\p{N}]+/u).filter(Boolean).map((w) => [...w.toUpperCase()]);
    const [first = [], ...rest] = words;
    const one = first[0] ?? "?";
    const second = [...rest.map((w) => w[0]), ...first.slice(1), ...rest.flatMap((w) => w.slice(1)), ..."23456789"];
    const short = second.map((l) => one + l).find((s) => !taken.has(s)) ?? one;
    taken.add(short);
    return [id, short];
  }));
}
