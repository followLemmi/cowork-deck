/** Which agent profile a project's agents start with, and the profiles themselves:
 *  a runtime, a model, an endpoint, how freely it works, and where its key is read
 *  from (ADR-0020). A profile never holds a key, and the core refuses one that does. */
import { useEffect, useState, useSyncExternalStore } from "react";
import { sayWhen } from "./automations";
import type { Deck } from "./deck";
import { useMachine } from "./elsewhere";
import { messageOf } from "./host";
import type { Profile, ReadProfiles, Workspace } from "./model";
import { Button, Choice, Icon } from "./parts";
import { profileUsage, useUsage } from "./Usage";

type KeyFrom = "own" | "variable" | "command";

/** A profile as it is being written: its variables as lines, and its key in parts. */
interface Draft {
  profile: Profile;
  env: string;
  key: KeyFrom;
  /** The variable the agent finds the key in. */
  variable: string;
  name: string;
  line: string;
}

const MODES = [["edits", "Works freely"], ["ask", "Asks before changes"]] as const;
const KEYS = [["own", "Its own login"], ["variable", "A variable"], ["command", "A command"]] as const;

function host(address: string): string {
  try { return new URL(address).host; } catch { return address; }
}

/** One line about a profile, for the list. */
function about(p: Profile, runtimes: ReadProfiles["runtimes"]): string {
  const runtime = runtimes.find((r) => r.id === p.runtime);
  const key = !p.credential ? "its own login"
    : p.credential.from.kind === "variable" ? `key from $${p.credential.from.name}`
    : "key from a command";
  return [runtime?.name ?? p.runtime, p.model ?? "its own model", p.endpoint && host(p.endpoint), p.permissions === "ask" && "asks before changes", key]
    .filter(Boolean).join(" · ");
}

function draftOf(p: Profile, key: string): Draft {
  const from = p.credential?.from;
  return {
    profile: p,
    env: p.env.map((v) => `${v.name}=${v.value}`).join("\n"),
    key: from?.kind ?? "own",
    variable: p.credential?.variable ?? key,
    name: from?.kind === "variable" ? from.name : "",
    line: from?.kind === "command" ? from.line : "",
  };
}

function profileOf(d: Draft): Profile {
  const env = d.env.split("\n").map((l) => l.trim()).filter(Boolean).map((l) => {
    const at = l.indexOf("=");
    return at < 0 ? { name: l, value: "" } : { name: l.slice(0, at).trim(), value: l.slice(at + 1).trim() };
  });
  const credential = d.key === "own" ? null : {
    variable: d.variable,
    from: d.key === "variable" ? { kind: "variable" as const, name: d.name } : { kind: "command" as const, line: d.line },
  };
  return { ...d.profile, endpoint: d.profile.endpoint || null, model: d.profile.model || null, env, credential };
}

export function AgentPart({ deck, workspace, changed }: { deck: Deck; workspace: Workspace; changed: () => void }) {
  const machine = useMachine();
  const [read, setRead] = useState<ReadProfiles | null>(null);
  const [draft, edit] = useState<Draft | null>(null);
  const [said, say] = useState<{ text: string; bad: boolean } | null>(null);
  const id = workspace.id;
  const usage = useUsage(deck);
  const { all: automations } = useSyncExternalStore(deck.automations.watch, deck.automations.read);
  /** What it is given to do by itself, and when next. */
  const does = (p: Profile) => (automations ?? []).filter((a) => a.profile === p.id)
    .map((a) => (a.schedule?.enabled && a.nextMs ? `${a.name}, next ${sayWhen(a.nextMs, Date.now())}` : a.name)).join(" · ");

  useEffect(() => {
    let left = false;
    deck.readProfiles().then(
      (read) => { if (!left) setRead(read); },
      (why) => { if (!left) say({ text: messageOf(why), bad: true }); },
    );
    return () => { left = true; };
  }, [deck]);

  if (!read) return said ? <p className="bad" role="alert">{said.text}</p> : null;
  const runtime = read.runtimes[0];
  const chosen = read.profiles.find((p) => p.id === read.defaults[id]) ?? null;
  const failed = (why: unknown) => say({ text: messageOf(why), bad: true });

  /** What is chosen, and what the project's rules make of it. */
  const chose = async (name: string, by: string, saved = "") => {
    const { rules, runtimes, endpoints } = await deck.readRules(id);
    const to = endpoints?.find(([to, all]) => all.includes(name) && !rules.endpoints?.includes(to))?.[0];
    const text = rules.runtimes.includes(by) && to ? `${name} is chosen, but this project's rules do not let its code go to ${to}. Allow it above, under Where its code may go.`
      : rules.runtimes.includes(by) ? `This project's next agents start with ${name}.`
      : `${name} is chosen, but this project's rules do not let ${runtimes.find(([r]) => r === by)?.[1] ?? by} work on it. Allow it above, under Who may work on it.`;
    say({ text: saved + text, bad: !rules.runtimes.includes(by) || !!to });
  };
  const choose = async (to: string | null) => {
    try {
      const read = await deck.chooseProfile(id, to);
      setRead(read);
      const p = read.profiles.find((p) => p.id === to);
      await chose(p ? p.name : `${runtime.name}'s own settings`, p?.runtime ?? runtime.id);
    } catch (why) {
      failed(why);
    }
  };

  const keyOf = (id: string) => read.runtimes.find((r) => r.id === id)?.key ?? runtime.key;
  const blank = (): Profile => ({
    id: "", name: "", runtime: runtime.id, endpoint: null, model: null, permissions: "edits", env: [], credential: null,
  });
  const change = (to: Partial<Draft>) => { say(null); edit({ ...draft!, ...to }); };
  const changeProfile = (to: Partial<Profile>) => change({ profile: { ...draft!.profile, ...to } });

  const changeRuntime = (to: string) => change({
    profile: { ...draft!.profile, runtime: to },
    // The last one's own variable is of no use to this one, and one a person wrote is theirs.
    variable: draft!.variable === keyOf(draft!.profile.runtime) ? keyOf(to) : draft!.variable,
  });

  const save = async () => {
    try {
      const saved = await deck.saveProfile(profileOf(draft!));
      // One made from a project that had none is what that project was after.
      const mine = !draft!.profile.id && !chosen;
      setRead(mine ? await deck.chooseProfile(id, saved.id) : await deck.readProfiles());
      changed();
      edit(null);
      if (mine || chosen?.id === saved.id) await chose(saved.name, saved.runtime, "Saved. ");
      else say({ text: "Saved. It holds from the next agent that starts.", bad: false });
    } catch (why) {
      failed(why);
    }
  };
  const remove = (p: Profile) => deck.removeProfile(p.id).then((read) => {
    changed();
    setRead(read);
    edit(null);
    say({ text: `${p.name} is removed. Projects that used it go back to ${runtime.name}'s own settings.`, bad: false });
  }, failed);

  const status = said && <span className={said.bad ? "bad" : "dim"} role={said.bad ? "alert" : "status"}>{said.text}</span>;
  const keyRuntime = read.runtimes.find((r) => r.id === draft?.profile.runtime) ?? runtime;

  return (
    <details className="agent-part folded" open={!!chosen || undefined}>
      <summary><Icon name="chevron" />Another account, server or runtime{chosen && <span className="dim">{chosen.name}</span>}</summary>
      <p className="lead">
        Usually Claude Code with its own login, and which model does what is in Settings. Which profile this project's agents start with. Profiles are kept on {machine} for all its projects, and hold
        no keys, only where a key is read from.
      </p>
      <ul className="sheet profiles" role="radiogroup" aria-label="This project's profile">
        <li className="profile">
          <label>
            <input type="radio" name={`profile-${id}`} checked={!chosen} onChange={() => void choose(null)} />
            <span className="what">
              <span className="name">{runtime.name}'s own settings</span>
              <span className="dim">Its own login, model and endpoint</span>
              <span className="dim">{profileUsage(null, runtime, usage)}</span>
            </span>
          </label>
        </li>
        {read.profiles.map((p) => (
          <li key={p.id} className="profile">
            <label>
              <input type="radio" name={`profile-${id}`} checked={chosen?.id === p.id} onChange={() => void choose(p.id)} />
              <span className="what">
                <span className="name">{p.name}</span>
                <span className="dim">{about(p, read.runtimes)}</span>
                <span className="dim">{profileUsage(p, read.runtimes.find((r) => r.id === p.runtime), usage)}</span>
                {does(p) && <span className="dim">Runs {does(p)}</span>}
              </span>
            </label>
            <Button look="plain" aria-label={`Change ${p.name}`} onClick={() => { say(null); edit(draftOf(p, keyOf(p.runtime))); }}>Change</Button>
          </li>
        ))}
      </ul>
      {!draft && (
        <div className="actions">
          <Button look="edged" onClick={() => { say(null); edit(draftOf(blank(), runtime.key)); }}>New profile</Button>
          {status}
        </div>
      )}
      {draft && (
        <form className="profile-form" aria-label={draft.profile.id ? `Change ${draft.profile.name}` : "New profile"}
          onSubmit={(e) => { e.preventDefault(); void save(); }}>
          <label className="entry">
            <span className="name">Name</span>
            <input value={draft.profile.name} placeholder="Work" onChange={(e) => changeProfile({ name: e.target.value })} />
          </label>
          {read.runtimes.length > 1 && (
            <label className="entry">
              <span className="name">Runtime</span>
              <select value={draft.profile.runtime} onChange={(e) => changeRuntime(e.target.value)}>
                {read.runtimes.map((r) => <option key={r.id} value={r.id}>{r.name}</option>)}
              </select>
            </label>
          )}
          <label className="entry">
            <span className="name">Model</span>
            <input className="mono" value={draft.profile.model ?? ""} placeholder={`${keyRuntime.name}'s own`} spellCheck={false}
              onChange={(e) => changeProfile({ model: e.target.value })} />
          </label>
          <label className="entry">
            <span className="name">Endpoint</span>
            <input className="mono" value={draft.profile.endpoint ?? ""} placeholder={`https://… or ${keyRuntime.name}'s own`} spellCheck={false}
              onChange={(e) => changeProfile({ endpoint: e.target.value })} />
          </label>
          <div className="entry">
            <span className="name">In a task</span>
            <Choice label="In a task" hidden value={draft.profile.permissions} options={MODES} onChange={(to) => changeProfile({ permissions: to })} />
            <span className="dim wide">
              {draft.profile.permissions === "ask"
                ? "You see every edit first, and every command that may change something. The project's checks run without asking."
                : "It edits and runs what it needs in the task's own copy. What reaches beyond the copy goes by the project's rules."}
            </span>
          </div>
          <div className="entry">
            <span className="name">Key</span>
            <Choice label="Key" hidden value={draft.key} options={KEYS} onChange={(to) => change({ key: to })} />
          </div>
          {draft.key === "variable" && (
            <label className="entry">
              <span className="name">Read from</span>
              <input className="mono" value={draft.name} placeholder="WORK_API_KEY" spellCheck={false} onChange={(e) => change({ name: e.target.value })} />
              <span className="dim wide">A variable in the background service's environment.</span>
            </label>
          )}
          {draft.key === "command" && (
            <label className="entry">
              <span className="name">Command</span>
              <input className="mono" value={draft.line} placeholder="secret-tool lookup service work-key" spellCheck={false}
                onChange={(e) => change({ line: e.target.value })} />
              <span className="dim wide">It prints the key. It runs with sh each time an agent starts, so a password manager's command works too.</span>
            </label>
          )}
          {draft.key !== "own" && (
            <label className="entry">
              <span className="name">Given as</span>
              <input className="mono" value={draft.variable} spellCheck={false} onChange={(e) => change({ variable: e.target.value })} />
              <span className="dim wide">The variable the agent finds the key in.</span>
            </label>
          )}
          <label className="entry">
            <span className="name">Variables</span>
            <textarea className="mono" rows={Math.max(2, draft.env.split("\n").length + 1)} value={draft.env} placeholder="HTTPS_PROXY=http://proxy:3128"
              spellCheck={false} onChange={(e) => change({ env: e.target.value })} />
            <span className="dim wide">One to a line, as NAME=value. Not for keys.</span>
          </label>
          <div className="actions">
            <Button look="filled" type="submit">{draft.profile.id ? "Save" : "Save the profile"}</Button>
            <Button look="edged" onClick={() => { say(null); edit(null); }}>Cancel</Button>
            {draft.profile.id && <Button look="plain" onClick={() => void remove(draft.profile)}>Remove it</Button>}
            {status}
          </div>
        </form>
      )}
    </details>
  );
}
