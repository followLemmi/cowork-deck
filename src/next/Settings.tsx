/** What holds for the window and the whole machine. What holds for one project is in
 *  that project's own settings, which are reached from here as well. */
import { useCallback, useContext, useEffect, useId, useState, useSyncExternalStore, type ReactNode } from "react";
import type { Place } from "./App";
import { appearance, apply, look, onSystemChange, resolved, sizeBy, SIZES, watchAppearance } from "./appearance";
import { FilesOf } from "./attach";
import type { Deck } from "./deck";
import type { OnMachine } from "./everywhere";
import { useMachine } from "./elsewhere";
import type { Reach } from "./github";
import { ModelPick } from "./models";
import { messageOf, type Host, type PhoneSide } from "./host";
import type { Workspace } from "./model";
import { NoticesIn } from "./notices";
import { Button, Choice, Icon } from "./parts";
import type { Roles } from "./pool-model";
import { OwnServers } from "./OwnServers";
import { OnPhone } from "./Phone";
import { wants } from "./sync";
import { Updates } from "./update";
import { VersionsPart } from "./Versions";
import { TrackerAccounts } from "./Trackers";
import { Badge } from "./Sidebar";

const MAC = /^Mac/.test(navigator.platform);

/** Keep the window as it is chosen to look, and its size at hand: Ctrl with plus, minus
 *  and nought, by where the keys are. On a Mac it is Command, and Ctrl with minus goes
 *  back in the code. */
export function useAppearance(host: Host): void {
  const now = useSyncExternalStore(watchAppearance, appearance);
  useEffect(() => {
    apply(now);
    return onSystemChange(() => apply(now));
  }, [now]);
  useEffect(() => host.zoom(now.size), [host, now.size]);
  useEffect(() => {
    const press = (e: KeyboardEvent) => {
      if (!(MAC ? e.metaKey && !e.ctrlKey : e.ctrlKey && !e.metaKey) || e.altKey) return;
      const { size } = appearance();
      const to = e.code === "Equal" || e.code === "NumpadAdd" ? sizeBy(size, 1)
        : e.code === "Minus" || e.code === "NumpadSubtract" ? (e.shiftKey ? null : sizeBy(size, -1))
        : (e.code === "Digit0" || e.code === "Numpad0") && !e.shiftKey ? 1 : null;
      if (to === null) return;
      e.preventDefault();
      e.stopPropagation();
      look({ size: to });
    };
    window.addEventListener("keydown", press, true);
    return () => window.removeEventListener("keydown", press, true);
  }, []);
}

/** `ConfigPaths` in the core. */
interface Kept { dir: string; files: { name: string; exists: boolean }[] }

function Row({ name, about, children }: { name: string; about?: ReactNode; children: ReactNode }) {
  return (
    <div className="settings-row">
      <span className="settings-what"><span className="name">{name}</span>{about && <span className="dim">{about}</span>}</span>
      {children}
    </div>
  );
}

export function SettingsPage({ deck, reach, lookAgain, changed, workspaces, machines, own, keep, go }: {
  deck: Deck;
  reach: Reach | null;
  lookAgain: () => Promise<unknown>;
  /** There is another account of Jira, or one less. */
  changed: () => void;
  workspaces: Workspace[];
  /** All that are reached, where others can be paired from here. */
  machines?: OnMachine[];
  /** The one that the person's own things are on. */
  own?: OnMachine;
  /** Take them from another. For a phone, which has no machine of its own. */
  keep?: (machine: string | null) => void;
  go: (to: Place, on?: string | null) => void;
}) {
  // Where there are several, what holds for one is on its own page.
  const many = !!machines && machines.length > 1;
  return (
    <div className="page scroll settings">
      <h2 className="title">Settings</h2>
      <Looks />
      <Told />
      {many ? (
        <section className="group" aria-label="Machines">
          <h3>Machines</h3>
          <p className="dim settings-lead">Models, memory, projects and what else holds for one machine is set on its own page.</p>
          <ul className="sheet">
            {machines.map((m) => (
              <li key={m.machine ?? ""}>
                <button type="button" className="line" onClick={() => go({ at: "machine" }, m.machine)}>
                  <Icon name="machine" /><span className="name cut">{m.name}</span><span className="settings-to"><Icon name="chevron" /></span>
                </button>
              </li>
            ))}
          </ul>
        </section>
      ) : <OfMachine deck={deck} workspaces={workspaces} go={go} />}
      {many && keep && (
        <section className="group" aria-label="Your own things">
          <h3>Your own things</h3>
          <p className="dim settings-lead">Trackers, Favourites and plans are of one machine. This phone shows those of the one chosen here.</p>
          <ul className="sheet">
            {machines.map((m) => (
              <li key={m.machine ?? ""}>
                <button type="button" className="line" aria-pressed={m === own} onClick={() => keep(m.machine)}>
                  <Icon name="machine" /><span className="name cut">{m.name}</span>{m === own && <span className="settings-to dim">Shown here</span>}
                </button>
              </li>
            ))}
          </ul>
        </section>
      )}
      <section className="group trackers">
        <p className="dim settings-lead">{many ? `Connected once, ${keep ? `on ${own?.name}` : "here"}, and used for the projects of every machine: Work, Favourites and plans give an issue to a session on whichever of them has the code.` : "Connected once, and used for every project."}</p>
        <TrackerAccounts deck={deck} reach={reach} look={lookAgain} changed={changed} />
      </section>
      {!keep && <OwnServers deck={deck} />}
      <About deck={deck} machines={!!machines} apart={many && !!keep} go={go} />
      <Copies deck={deck} go={go} />
    </div>
  );
}

/** What holds for a machine and everything on it. */
export function OfMachine({ deck, workspaces, go }: { deck: Deck; workspaces: Workspace[]; go: (to: Place) => void }) {
  return (
    <>
      <Models deck={deck} />
      <Remembers deck={deck} />
      <Journal deck={deck} />
      {workspaces.length > 0 && (
        <section className="group" aria-label="Projects">
          <h3>Projects</h3>
          <p className="dim settings-lead">Who works on one and how, what they may do without asking, and its tracker.</p>
          <ul className="sheet">
            {workspaces.map((w) => (
              <li key={w.id}>
                <button type="button" className="line" onClick={() => go({ at: "recipe", workspace: w.id })}>
                  <Badge of={w} among={workspaces} /><span className="name cut">{w.name}</span><span className="settings-to"><Icon name="chevron" /></span>
                </button>
              </li>
            ))}
          </ul>
        </section>
      )}
    </>
  );
}

/** The sync is an addition for those who want it: machines that reach each other need none. */
function Copies({ deck, go }: { deck: Deck; go: (to: Place) => void }) {
  const sync = useSyncExternalStore(deck.sync.watch, deck.sync.read);
  if (!sync || sync.on || !sync.server) return null;
  return (
    <section className="group" aria-label="Copies on other computers">
      <h3>Copies on other computers</h3>
      <div className="sheet">
        <Row name="Sync" about="Only needed to read a project's conversations and memory while the computer they are on is off. Machines paired with this one work without it."><Button onClick={() => go({ at: "sync" })}>Look at it</Button></Row>
      </div>
    </section>
  );
}

function Looks() {
  const now = useSyncExternalStore(watchAppearance, appearance);
  const phone = useContext(OnPhone);
  const id = useId();
  return (
    <section className="group" aria-labelledby={id}>
      <h3 id={id}>Appearance</h3>
      <div className="sheet">
        <Row name="Theme">
          <Choice label="Theme" hidden value={now.theme} onChange={(theme) => look({ theme })} options={[["system", "System"], ["light", "Light"], ["dark", "Dark"]]} />
        </Row>
        <Row name="Surfaces">
          <Choice label="Surfaces" hidden value={resolved(now).glass ? "glass" : "solid"} onChange={(to) => look({ glass: to === "glass" })} options={[["glass", "Glass"], ["solid", "Solid"]]} />
        </Row>
        <Row name="Size" about={phone ? undefined : `Also with ${MAC ? "⌘" : "Ctrl"} and plus, minus or 0`}>
          <Choice label="Size" hidden value={String(now.size)} onChange={(to) => look({ size: Number(to) })} options={SIZES.map((s) => [String(s), `${Math.round(s * 100)}%`] as const)} />
        </Row>
      </div>
    </section>
  );
}

const DOES: [keyof Roles, string, string][] = [
  ["lead", "Leads a session", "Talks with you, splits the work, sees it through"],
  ["code", "Writes code", "Most tasks"],
  ["hard", "Hard tasks", "And those that failed twice"],
  ["review", "Reviews", "Money, sign-in, stored data and large changes"],
  ["gather", "Runs tests and looks things up", "Changes nothing that stays"],
];

function Models({ deck }: { deck: Deck }) {
  const [roles, set] = useState<Roles | null>(null);
  const [problem, say] = useState<string | null>(null);
  // An older background service has none.
  useEffect(() => { deck.readRoles().then(set, () => {}); }, [deck]);
  if (!roles) return null;
  const choose = (role: keyof Roles, model: string) => {
    say(null);
    set({ ...roles, [role]: model });
    deck.saveRoles({ ...roles, [role]: model }).then(set, (why) => { set(roles); say(messageOf(why)); });
  };
  return (
    <section className="group" aria-label="Models">
      <h3>Models</h3>
      <p className="dim settings-lead">Who does what in a session. A stronger model uses more of your limits. What leads one session can be chosen in it. A project whose profile names a model keeps to that one.</p>
      <div className="sheet">
        {DOES.map(([role, name, about]) => (
          <Row key={role} name={name} about={about}>
            <ModelPick label={name} value={roles[role]} onChange={(model) => choose(role, model)} />
          </Row>
        ))}
      </div>
      {problem && <p className="bad" role="alert">{problem}</p>}
    </section>
  );
}

function Told() {
  const notices = useContext(NoticesIn);
  const phone = useContext(FilesOf)?.phone;
  if (!notices && !phone) return null;
  return (
    <section className="group" aria-label="Notifications">
      <h3>Notifications</h3>
      <div className="sheet">
        {phone && <OnThisPhone phone={phone} />}
        {notices && (
          <Row name="Tell me" about={phone ? "While you are at none of your computers" : "While you look elsewhere"}>
            <Choice label="Notifications" hidden value={notices.level} onChange={notices.choose} options={[["all", "Everything"], ["needed", "When I am needed"], ["none", "Nothing"]]} />
          </Row>
        )}
      </div>
    </section>
  );
}

const TOLD = {
  on: "Also while Cowork is closed",
  off: "So that you hear of a question while Cowork is closed",
  unable: "This browser cannot. On an iPhone it works from the home screen: press Share, then “Add to Home Screen”.",
  refused: "They were refused for Cowork. Allow them in the phone's settings.",
};

function OnThisPhone({ phone }: { phone: PhoneSide }) {
  const [is, set] = useState<keyof typeof TOLD | null>(null);
  const [busy, setBusy] = useState(false);
  const [problem, say] = useState<string | null>(null);
  const ask = useCallback(() => phone.told().then(set, () => set("unable")), [phone]);
  useEffect(() => { void ask(); }, [ask]);
  if (!is) return null;
  const turn = () => {
    setBusy(true);
    say(null);
    void phone.tell(is !== "on").catch((why) => say(messageOf(why))).then(ask).then(() => setBusy(false));
  };
  return (
    <Row name="On this phone" about={problem ? <span className="bad" role="alert">{problem}</span> : TOLD[is]}>
      {(is === "on" || is === "off") && <Button look={is === "on" ? "edged" : "filled"} disabled={busy} onClick={turn}>{is === "on" ? "Turn off" : "Turn on"}</Button>}
    </Row>
  );
}

type Always = "ask" | "yes" | "no";

function Remembers({ deck }: { deck: Deck }) {
  const machine = useMachine();
  const [always, set] = useState<Always | null>(null);
  const [problem, say] = useState<string | null>(null);
  useEffect(() => {
    let left = false;
    deck.host.call<{ captureOnClose?: boolean | null }>("load_ui_state").then(({ captureOnClose: on }) => { if (!left) set(on == null ? "ask" : on ? "yes" : "no"); }, () => {});
    return () => { left = true; };
  }, [deck]);
  if (!always) return null;
  const choose = (to: Always) => {
    const was = always;
    set(to);
    say(null);
    (to === "ask" ? deck.notes.forget() : deck.notes.answer(to === "yes")).catch((why) => { set(was); say(messageOf(why)); });
  };
  return (
    <section className="group" aria-label="Memory">
      <h3>Memory</h3>
      <div className="sheet">
        <Row name="A note after every task" about={`Claude Code writes it on ${machine} with its cheap model, which counts towards your limits`}>
          <Choice label="A note after every task" hidden value={always} onChange={choose} options={[["ask", "Ask me"], ["yes", "Always"], ["no", "Never"]]} />
        </Row>
      </div>
      {problem && <p className="bad settings-lead" role="alert">{problem}</p>}
    </section>
  );
}

/** Whether what automations did is written down. */
function Journal({ deck }: { deck: Deck }) {
  const [on, set] = useState<boolean | null>(null);
  const [problem, say] = useState<string | null>(null);
  useEffect(() => {
    let left = false;
    deck.host.call<{ recordScenarioRuns?: boolean }>("load_ui_state").then((s) => { if (!left) set(s.recordScenarioRuns ?? true); }, () => {});
    return () => { left = true; };
  }, [deck]);
  if (on === null) return null;
  const choose = (to: boolean) => {
    set(to);
    say(null);
    deck.host.call("save_ui_state", { ui: { recordScenarioRuns: to } }).catch((why) => { set(on); say(messageOf(why)); });
  };
  return (
    <section className="group" aria-label="Automations">
      <h3>Automations</h3>
      <div className="sheet">
        <Row name="Keep a list of runs" about="When each ran and how it ended. Their sessions are kept either way">
          <Choice label="Keep a list of runs" hidden value={on ? "yes" : "no"} onChange={(to) => choose(to === "yes")} options={[["yes", "Keep"], ["no", "Do not"]]} />
        </Row>
      </div>
      {problem && <p className="bad settings-lead" role="alert">{problem}</p>}
    </section>
  );
}

const OLD = "Of an earlier release. It goes on for the sake of its sessions, and is replaced once they end.";

function About({ deck, machines, apart, go }: { deck: Deck; machines: boolean; /** What is of a machine is on its own page. */ apart: boolean; go: (to: Place) => void }) {
  const phone = useContext(FilesOf)?.phone;
  const update = useContext(Updates);
  const { link } = useSyncExternalStore(deck.watch, deck.read);
  const sync = useSyncExternalStore(deck.sync.watch, deck.sync.read);
  return (
    <section className="group" aria-label={apart ? "This phone" : "This installation"}>
      <h3>{apart ? "This phone" : "This installation"}</h3>
      <div className="sheet">
        {!apart && sync?.on && (
          <Row name="Sync" about={sync.problem ?? wants(sync) ?? `On, with ${sync.machines.length === 1 ? "no other computer yet" : sync.machines.filter((m) => !m.me).map((m) => m.name).join(", ")}`}>
            <Button look="edged" onClick={() => go({ at: "sync" })}>Open</Button>
          </Row>
        )}
        {machines && <Row name={apart ? "Paired machines" : "Other machines"} about={apart ? "Pair one more, or forget one" : "Work on another machine from here, or on this one from elsewhere"}><Button look="edged" onClick={() => go({ at: "machines" })}>Open</Button></Row>}
        {!apart && link.at === "open" && link.core.outdated && <p className="dim settings-lead">{OLD}</p>}
        {!apart && <VersionsPart of={{ machine: null, name: "this machine", deck }} own={!phone} bare />}
        {update.problem && <p className="settings-lead"><Button look="edged" onClick={update.page}>Get it by hand</Button></p>}
        {phone && <Row name="This page" about={`Made ${phone.build}. The page is ${window.innerWidth} by ${window.innerHeight}, ${Math.round(window.visualViewport?.height ?? 0)} in sight and ${document.querySelector(".phone")?.clientHeight} drawn, on a screen of ${window.screen.width} by ${window.screen.height}.`}>{null}</Row>}
        {!apart && <Where deck={deck} />}
      </div>
    </section>
  );
}

/** Which version runs on another machine, and where it keeps everything. */
export function Installed({ deck, children }: { deck: Deck; children?: ReactNode }) {
  const { link } = useSyncExternalStore(deck.watch, deck.read);
  return (
    <section className="group" aria-label="This installation">
      <h3>This installation</h3>
      <div className="sheet">
        {children}
        <Where deck={deck} />
      </div>
    </section>
  );
}

function Where({ deck }: { deck: Deck }) {
  const machine = useMachine();
  const [kept, set] = useState<Kept | null>(null);
  const [problem, say] = useState<string | null>(null);
  useEffect(() => {
    let left = false;
    deck.host.call<Kept>("config_paths").then((k) => { if (!left) set(k); }, () => {});
    return () => { left = true; };
  }, [deck]);
  if (!kept) return null;
  // A file is what can be pointed at in a file manager, and it opens the folder around it.
  const file = kept.files.find((f) => f.exists);
  const show = () => { say(null); deck.host.call("reveal_path", { path: `${kept.dir}/${file!.name}` }).catch((why) => say(messageOf(why))); };
  return (
    <Row name="Where everything is kept" about={problem ? <span className="bad" role="alert">{problem}</span> : <span className="mono">{kept.dir}</span>}>
      {file && machine === "this machine" && <Button look="edged" onClick={show}>Show</Button>}
    </Row>
  );
}
