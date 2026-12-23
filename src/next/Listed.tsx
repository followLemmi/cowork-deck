/** The ways an issue gets into a list, for wherever one is seen. */
import { useState } from "react";
import { Drop } from "./Drop";
import type { JiraCard } from "./jira-board";
import { FAVOURITES, useLists, whereOf } from "./lists";
import { Button, Icon } from "./parts";

export function Star({ site, card, className = "" }: { site: string; card: JiraCard; className?: string }) {
  const lists = useLists();
  if (!lists) return null;
  const on = lists.all.has(FAVOURITES, whereOf(site, card));
  const word = on ? "Take out of Favourites" : "Add to Favourites";
  return (
    <button type="button" className={`starred ${className}`} aria-pressed={on} aria-label={`${word}: ${card.key}`} title={word} onClick={() => void lists.all.star(site, card)}>
      <Icon name="star" />
    </button>
  );
}

/** Which plans some issues are in, and a new one for them. */
export function ToPlan({ site, cards, after }: { site: string; cards: JiraCard[]; after?: () => void }) {
  const lists = useLists();
  const [open, set] = useState(false);
  const [name, call] = useState("");
  if (!lists) return null;
  const plans = lists.all.plans();
  const inside = (id: string) => cards.every((c) => lists.all.has(id, whereOf(site, c)));
  const within = cards.length === 1 ? plans.filter((p) => inside(p.id)) : [];
  const shut = () => { set(false); call(""); after?.(); };
  return (
    <Drop open={open} set={set} label="Plans it is in" edge={within.length > 0}
      look={<><Icon name="checks" /><span className="cut">{within.length === 1 ? `In ${within[0].name}` : within.length ? `In ${within.length} plans` : "Add to a plan"}</span></>}>
      {plans.length > 0 && (
        <div className="choices scroll">
          {plans.map((p) => (
            <button key={p.id} type="button" aria-pressed={inside(p.id)} onClick={() => {
              void (inside(p.id) ? lists.all.take(p.id, cards.map((c) => whereOf(site, c))) : lists.all.put(p.id, site, cards));
              shut();
            }}><Icon name={inside(p.id) ? "tick" : "checks"} /><span className="cut">{p.name}</span></button>
          ))}
        </div>
      )}
      <form className="listed-new" onSubmit={(e) => { e.preventDefault(); if (name.trim()) { void lists.all.make(name, site, cards); shut(); } }}>
        <input className="field" aria-label="A new plan" placeholder="A new plan" value={name} onChange={(e) => call(e.target.value)} />
        {name.trim() && <Button look="filled" type="submit">Make</Button>}
      </form>
    </Drop>
  );
}
