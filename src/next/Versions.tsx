/** What each machine runs, the deck and the agents on it, and bringing that up to date
 *  from here (ADR-0040). Each machine looks up itself what is newest, and does the work. */
import { useCallback, useContext, useEffect, useRef, useState, useSyncExternalStore } from "react";
import type { Deck } from "./deck";
import { codeOf, messageOf } from "./host";
import { Button, Icon, Mark } from "./parts";
import { Updates, type Update } from "./update";

export interface OfAgent {
  id: string;
  name: string;
  /** `null` where it is not installed. */
  version: string | null;
  /** The newest one, if there is a newer one. */
  latest: string | null;
  busy: boolean;
  problem: string | null;
}

export interface Versions {
  deck: { version: string; latest: string | null; going: { to: string; stage: "downloading" | "waiting" | "starting" } | null; problem: string | null };
  agents: OfAgent[];
}

/** What a person runs once on a machine whose release cannot do it by itself yet. */
export const BY_HAND = "curl -fsSL https://raw.githubusercontent.com/followLemmi/cowork-deck/main/scripts/update-service.sh | sh";

type Known = { at: "old" } | { at: "failed"; why: string } | { at: "known"; said: Versions };

const GOING = 2000;
const goes = (k: Known | undefined) => k?.at === "known" && (k.said.deck.going !== null || k.said.agents.some((a) => a.busy));

export interface Machine { machine: string | null; name: string; deck: Deck }

/** What each of `list` says it has, asked anew while anything goes on there. */
function useVersions(list: Machine[]) {
  const [known, setKnown] = useState<Record<string, Known>>({});
  const now = useRef(list);
  now.current = list;
  const ask = useCallback(async (one: Machine, look = false) => {
    const key = one.machine ?? "";
    let is: Known;
    try {
      is = { at: "known", said: await one.deck.readVersions(look) };
    } catch (why) {
      // It stops for a moment when it is replaced, and says so by the connection.
      if (codeOf(why) === "closed") return;
      is = codeOf(why) === "unknown-method" ? { at: "old" } : { at: "failed", why: messageOf(why) };
    }
    setKnown((was) => ({ ...was, [key]: is }));
  }, []);
  // A machine is asked again when it is another release or has come back.
  const there = list.map(({ machine, deck }) => { const { link } = deck.read(); return `${machine ?? ""}=${link.at === "open" ? link.core.version : ""}`; }).join(" ");
  useEffect(() => { for (const one of now.current) if (one.deck.read().link.at === "open") void ask(one); }, [there, ask]);
  const going = list.filter(({ machine }) => goes(known[machine ?? ""])).map((m) => m.machine ?? "").join(" ");
  useEffect(() => {
    if (!going) return;
    const timer = setInterval(() => { for (const one of now.current) if (going.split(" ").includes(one.machine ?? "")) void ask(one); }, GOING);
    return () => clearInterval(timer);
  }, [going, ask]);
  return { known, ask };
}

function useLinks(list: Machine[]) {
  const watch = useCallback((tell: () => void) => { const all = list.map((m) => m.deck.watch(tell)); return () => all.forEach((stop) => stop()); }, [list.map((m) => m.machine).join(" ")]); // eslint-disable-line react-hooks/exhaustive-deps
  return useSyncExternalStore(watch, () => list.map((m) => m.deck.read().link.at).join(" "));
}

const STAGE = {
  downloading: "is being downloaded. Work goes on.",
  waiting: "is ready. It starts when no agent works and no terminal is open.",
  starting: "is starting.",
} as const;

/** What can be had newer on a machine, in words. `window`: a newer release of the app the
 *  person is looking at. */
const news = (said: Versions, app: string | null) => [
  ...((app ?? said.deck.latest) && !said.deck.going ? [`Cowork ${app ?? said.deck.latest}`] : []),
  ...said.agents.filter((a) => a.latest && !a.busy).map((a) => `${a.name} ${a.latest}`),
];

function Line({ name, version, children, about, bad }: { name: string; version: string; about?: string; bad?: string | null; children?: React.ReactNode }) {
  return (
    <div className="settings-row">
      <span className="settings-what">
        <span className="name">{name}</span>
        {about && <span className="dim" role="status">{about}</span>}
        {bad && <span className="bad" role="alert">{bad}</span>}
      </span>
      <span className="mono dim">{version}</span>
      {children}
    </div>
  );
}

/** The part of a machine's page. `own`: the machine the window is on, whose app updates
 *  itself and starts anew. */
export function VersionsPart({ of, own, bare }: { of: Machine; own: boolean; /** Without the heading, inside another group. */ bare?: boolean }) {
  useLinks([of]);
  const { known, ask } = useVersions([of]);
  const app = useContext(Updates);
  const [looking, setLooking] = useState(false);
  const [problem, say] = useState<string | null>(null);
  const is = known[of.machine ?? ""];
  const { link } = of.deck.read();
  const act = async (what: () => Promise<unknown>) => {
    say(null);
    try { await what(); } catch (why) { say(messageOf(why)); }
    await ask(of);
  };
  const look = async () => { setLooking(true); await ask(of, true); setLooking(false); };
  const rows = is?.at === "known" ? <Known of={of} own={own} said={is.said} app={app} act={act} />
    : link.at === "open" && <Line name="Cowork" version={link.core.version} about={is ? undefined : "Looking for newer versions"} bad={is?.at === "failed" ? is.why : null} />;
  const all = (
    <>
      {rows}
      {is?.at === "old" && <ByHand name={of.name} />}
      {problem && <p className="bad settings-lead" role="alert">{problem}</p>}
    </>
  );
  if (bare) return all;
  return (
    <section className="group" aria-label="Versions">
      <h3>Versions{is?.at === "known" && <Button onClick={() => void look()} disabled={looking}>{looking ? "Looking" : "Look again"}</Button>}</h3>
      <div className="sheet">{all}</div>
    </section>
  );
}

function Known({ of, own, said, app, act }: { of: Machine; own: boolean; said: Versions; app: Update; act: (what: () => Promise<unknown>) => Promise<void> }) {
  const { deck } = said;
  return (
    <>
      <Line name="Cowork" version={deck.version} about={deck.going ? `Version ${deck.going.to} ${STAGE[deck.going.stage]}` : undefined} bad={deck.problem ?? (own ? app.problem : null)}>
        {deck.going?.stage === "waiting" && <>
          <Button onClick={() => void act(() => of.deck.leaveUpdate())}>Not now</Button>
          <Button look="edged" title="What agents are doing at this moment is cut off. Their conversations stay." onClick={() => void act(() => of.deck.updateDeck(true))}>Start it at once</Button>
        </>}
        {deck.going && deck.going.stage !== "waiting" && <Mark status="working" label={false} />}
        {!deck.going && (own && app.version
          ? <Button look="edged" disabled={app.installing} onClick={app.install}>{app.installing ? "Installing" : `Install ${app.version}`}</Button>
          : deck.latest && <Button look="edged" onClick={() => void act(() => of.deck.updateDeck(false))}>Update to {deck.latest}</Button>)}
      </Line>
      {said.agents.map((a) => (
        <Line key={a.id} name={a.name} version={a.version ?? "Not installed"} about={a.busy ? "Being updated. Agents at work go on with the version they began with." : undefined} bad={a.problem}>
          {a.busy ? <Mark status="working" label={false} /> : a.latest && <Button look="edged" onClick={() => void act(() => of.deck.updateAgent(a.id))}>Update to {a.latest}</Button>}
        </Line>
      ))}
    </>
  );
}

function ByHand({ name }: { name: string }) {
  const [copied, setCopied] = useState(false);
  return (
    <div className="settings-lead by-hand">
      <p>The version on {name} cannot be updated from here yet. Run this there once, in a terminal. It ends what agents are doing at that moment, and their conversations stay.</p>
      <div className="row-of">
        <code className="ticket">{BY_HAND}</code>
        <Button look="edged" onClick={() => void navigator.clipboard?.writeText(BY_HAND).then(() => setCopied(true), () => {})}>{copied ? "Copied" : "Copy"}</Button>
      </div>
    </div>
  );
}

/** Every machine at once, on the page about them. */
export function AllVersions({ list, open }: { list: Machine[]; open: (machine: string | null) => void }) {
  useLinks(list);
  const { known, ask } = useVersions(list);
  const app = useContext(Updates);
  const [looking, setLooking] = useState(false);
  const [problems, setProblems] = useState<Record<string, string>>({});
  const of = list.map((m) => {
    const is = known[m.machine ?? ""];
    const own = m.machine === null;
    return { m, own, is, news: is?.at === "known" ? news(is.said, own ? app.version : null) : [] };
  });
  const some = of.filter((x) => x.news.length > 0);
  const update = async ({ m, own, is }: (typeof of)[number]) => {
    if (is?.at !== "known") return;
    const jobs = is.said.agents.filter((a) => a.latest && !a.busy).map((a) => m.deck.updateAgent(a.id));
    if (!(own && app.version) && is.said.deck.latest && !is.said.deck.going) jobs.push(m.deck.updateDeck(false));
    const failed = (await Promise.allSettled(jobs)).flatMap((r) => (r.status === "rejected" ? [messageOf(r.reason)] : []));
    setProblems((was) => ({ ...was, [m.machine ?? ""]: failed.join(" ") }));
    await ask(m);
  };
  // The app last, since the window closes for it.
  const every = async () => {
    await Promise.all(some.map(update));
    if (app.version && !app.installing) app.install();
  };
  const look = async () => { setLooking(true); await Promise.all(list.filter((m) => m.deck.read().link.at === "open").map((m) => ask(m, true))); setLooking(false); };
  return (
    <section aria-labelledby="versions">
      <h3 id="versions">Versions</h3>
      <ul className="list">
        {of.map(({ m, own, is, news }) => {
          const { link } = m.deck.read();
          const problem = problems[m.machine ?? ""] || (is?.at === "known" ? [is.said.deck.problem, ...is.said.agents.map((a) => a.problem)].find(Boolean) : null);
          const going = is?.at === "known" ? is.said.deck.going : null;
          const says = link.at !== "open" ? "Not connected"
            : !is ? "Looking"
            : is.at === "old" ? `Cowork ${link.core.version}, which is to be updated there once`
            : is.at === "failed" ? is.why
            : going ? `Cowork ${going.to} ${STAGE[going.stage]}`
            : is.said.agents.some((a) => a.busy) ? `${is.said.agents.filter((a) => a.busy).map((a) => a.name).join(" and ")} being updated`
            : news.length ? news.join(", ") : "Up to date";
          return (
            <li key={m.machine ?? ""}>
              {goes(is) ? <Mark status="working" label={false} /> : <Icon name="machine" />}<span className="name">{m.name}</span>
              <span className={problem ? "bad" : "dim"} role={problem ? "alert" : undefined}>{problem || says}</span>
              {news.length > 0 && !(own && app.version) && <Button look="edged" onClick={() => void update({ m, own, is, news })}>Update</Button>}
              <Button look="edged" onClick={() => open(m.machine)}>Open</Button>
            </li>
          );
        })}
      </ul>
      <div className="row-of">
        {some.length > 0 && <Button look="filled" disabled={app.installing} title={app.version ? "This window closes and opens again at the end" : undefined} onClick={() => void every()}>Update everything</Button>}
        <Button look="edged" disabled={looking} onClick={() => void look()}>{looking ? "Looking" : "Look again"}</Button>
      </div>
    </section>
  );
}
