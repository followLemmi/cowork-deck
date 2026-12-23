/** What is looked at on the Work page, and the way to everything else that could be. */
import { useEffect, useState } from "react";
import type { Deck } from "./deck";
import { Drop } from "./Drop";
import { isHub, trackerOf, type Code } from "./github";
import { messageOf } from "./host";
import type { JiraAccount } from "./model";
import { Button, Icon } from "./parts";
import { everyOf, same, type Kept, type Source } from "./sources";

/** As many of each account as are shown before anything is typed, and after. */
const FEW = 6;
const MORE = 12;

export function SourcePick({ deck, accounts, code, now, kept, choose, pin, trackers }: {
  deck: Deck;
  accounts: JiraAccount[];
  /** The repositories the projects here are copies of. */
  code: Code[];
  now: Source;
  kept: Kept;
  choose: (to: Source) => void;
  pin: (one: Source) => void;
  /** Go to where trackers are connected. */
  trackers: () => void;
}) {
  const [open, set] = useState(false);
  const pick = (to: Source) => { set(false); choose(to); };
  return (
    <Drop label="Source" open={open} set={set} look={<><Icon name={isHub(now.account) ? "branch" : "board"} /><span className="cut">{now.name}</span></>}>
      <Offer deck={deck} accounts={accounts} code={code} now={now} kept={kept} choose={pick} pin={pin} />
      <div className="ends"><Button onClick={() => { set(false); trackers(); }}>Trackers…</Button></div>
    </Drop>
  );
}

function Offer({ deck, accounts, code, now, kept, choose, pin }: Omit<Parameters<typeof SourcePick>[0], "trackers">) {
  const [typed, type] = useState("");
  /** By account: what it has by this name, or why that is not known. */
  const [found, tell] = useState<Record<string, Source[] | string>>({});
  const words = typed.trim();
  const who = accounts.map((a) => a.id).join(" ");
  useEffect(() => {
    let left = false;
    const wait = setTimeout(() => {
      for (const id of who.split(" ").filter(Boolean)) {
        deck.jiraProjects(id, words).then(
          (all) => { if (!left) tell((was) => ({ ...was, [id]: all.map((p) => ({ account: id, project: p.key, name: p.name })) })); },
          (why) => { if (!left) tell((was) => ({ ...was, [id]: messageOf(why) })); },
        );
      }
    }, words ? 300 : 0);
    return () => { left = true; clearTimeout(wait); };
  }, [deck, who, words]);

  const there = (s: Source) => accounts.some((a) => a.id === s.account);
  const near = (s: Source) => `${s.name} ${s.project}`.toLowerCase().includes(words.toLowerCase());
  const own = [...new Map(code.map((c) => [`${c.account} ${c.project}`, { account: c.account, project: c.project, name: c.project }])).values()];
  const shown: Source[] = [];
  /** Each is in the first place it belongs to and in no other. */
  const fresh = (all: Source[], most = Infinity) => {
    const some = all.filter((s) => there(s) && near(s) && !shown.some((o) => same(o, s))).slice(0, most);
    shown.push(...some);
    return some;
  };
  const groups: { name: string; all: Source[]; problem?: string; waits?: boolean }[] = [
    { name: "Pinned", all: fresh(kept.pinned) }, { name: "Of the projects here", all: fresh(own) }, { name: "Recent", all: fresh(kept.recent) },
    ...accounts.map((a) => {
      const got = found[a.id];
      const every = fresh([everyOf(a)]);
      const more = Array.isArray(got) ? fresh(got, words ? MORE : FEW) : [];
      return { name: `${trackerOf(a.id)} · ${isHub(a.id) ? a.name : a.site}`, all: [...every, ...more], problem: typeof got === "string" ? got : undefined, waits: !got };
    }),
  ];
  return (
    <>
      <input className="field" autoFocus aria-label="Find a project or a repository" placeholder="Find a project or a repository" value={typed} onChange={(e) => type(e.target.value)} />
      <div className="choices source-of scroll">
        {groups.filter((g) => g.all.length || g.problem || g.waits).map((g) => (
          <section key={g.name} aria-label={g.name}>
            <h4>{g.name}</h4>
            {g.all.map((s) => {
              const pinned = kept.pinned.some((p) => same(p, s));
              return (
                <div key={`${s.account} ${s.project}`}>
                  <button type="button" aria-pressed={same(s, now)} title={s.name} onClick={() => choose(s)}><Icon name={isHub(s.account) ? "branch" : "board"} /><span className="cut">{s.name}</span></button>
                  <Button className={`square pinned-${pinned}`} aria-pressed={pinned} aria-label={pinned ? `Unpin ${s.name}` : `Pin ${s.name}`} title={pinned ? "Unpin" : "Keep it at the top"} onClick={() => pin(s)}><Icon name="pin" /></Button>
                </div>
              );
            })}
            {g.problem && <p className="bad" role="alert">{g.problem}</p>}
            {g.waits && <p className="dim">Looking.</p>}
          </section>
        ))}
        {!!words && !groups.some((g) => g.all.length || g.problem || g.waits) && <p className="dim">Nothing by this name.</p>}
      </div>
    </>
  );
}
