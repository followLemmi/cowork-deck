import { useEffect, useState } from "react";
import type { Deck } from "./deck";
import { initials } from "./jira-board";

/** One person is on many cards, and their picture is fetched once. */
const kept = new WeakMap<Deck, Map<string, Promise<string>>>();

function pictureOf(deck: Deck, url: string): Promise<string> {
  let all = kept.get(deck);
  if (!all) kept.set(deck, (all = new Map()));
  let one = all.get(url);
  if (!one) all.set(url, (one = deck.jiraFace(url)));
  return one;
}

/** Who somebody is at a glance: their picture, or their initials until there is one. */
export function Face({ deck, name, picture, label }: { deck: Deck; name: string; picture?: string; label?: string }) {
  const [shown, show] = useState<{ of: string; url: string } | null>(null);
  useEffect(() => {
    if (!picture) return;
    let left = false;
    pictureOf(deck, picture).then((url) => { if (!left) show({ of: picture, url }); }, () => {});
    return () => { left = true; };
  }, [deck, picture]);
  const named = label ? { role: "img", "aria-label": label } : { "aria-hidden": true };
  return (
    <span className="face" title={name} {...named}>
      {shown && shown.of === picture ? <img src={shown.url} alt="" draggable={false} /> : initials(name)}
    </span>
  );
}
