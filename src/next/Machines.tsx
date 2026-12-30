/** The other machines: what holds for each, and which are paired with
 *  this one either way (ADR-0023). What is paired is always this machine's to say,
 *  so all of that is asked of this machine's daemon. */
import { useContext, useEffect, useState, useSyncExternalStore, type ComponentProps } from "react";
import type { Place } from "./App";
import { FilesOf } from "./attach";
import type { Everywhere, OnMachine } from "./everywhere";
import type { Host, Way } from "./host";
import { messageOf } from "./host";
import { Button, Icon } from "./parts";
import { Ports } from "./Ports";
import { Installed, OfMachine } from "./Settings";
import { PhoneMachines } from "./PhoneMachines";
import { qr } from "./qr";
import { AllVersions, VersionsPart } from "./Versions";

type Go = (to: Place, on?: string | null) => void;

/** A machine as the daemon lists it, either way round. */
export interface Machine {
  id: string;
  name: string;
  pairedMs: number;
  /** The SSH host it was set up through, by which it can be taken off again. */
  ssh?: string;
}

/** What ssh knows of a host before anything is done on it. */
export type Look = { kind: "known" } | { kind: "unknown"; key: string };

/** A machine set up over SSH, and what the person should know about it. */
export interface SetUp {
  machine: Machine;
  note: string | null;
}

interface Invitation {
  code: string;
  ticket: string;
  expiresInS: number;
}

export interface MachinesState {
  /** This machine, once its daemon has said. */
  me: { id: string; name: string } | null;
  /** The machines this one reaches. */
  hosts: Machine[];
  /** The machines that reach this one. */
  devices: Machine[];
  /** Why none of this can be done, as the daemon said. */
  unable: string | null;
}

/** What this machine's daemon knows of the others. */
export class Machines {
  private state: MachinesState = { me: null, hosts: [], devices: [], unable: null };
  private watchers = new Set<() => void>();

  constructor(private readonly host: Host) {}

  readonly read = (): MachinesState => this.state;
  readonly watch = (tell: () => void): (() => void) => {
    this.watchers.add(tell);
    return () => this.watchers.delete(tell);
  };

  readonly load = async (): Promise<void> => {
    try {
      const [me, hosts, devices] = await Promise.all([
        this.host.call<{ id: string; name: string }>("this_device"),
        this.host.call<Machine[]>("list_hosts"),
        this.host.call<Machine[]>("list_devices"),
      ]);
      this.set({ me, hosts, devices, unable: null });
    } catch (why) {
      this.set({ unable: messageOf(why) });
    }
  };

  /** What `there`, the machine `id`, calls itself now, and to it what this one does: a
   *  machine can be given another name long after it was paired. */
  readonly meet = async (id: string, there: Host): Promise<void> => {
    const { me, hosts } = this.state;
    // One of an earlier release does not know how to hear it.
    if (me) void there.call("call_me", { name: me.name }).catch(() => {});
    try {
      const { name } = await there.call<{ name: string }>("this_device");
      if (name === hosts.find((h) => h.id === id)?.name) return;
      await this.host.call("rename_host", { id, name });
      await this.load();
    } catch { /* The old name does no harm. */ }
  };

  /** Pair this machine with the one that showed `ticket`. */
  readonly pair = async (ticket: string): Promise<Machine> => {
    const host = await this.host.call<Machine>("pair_with", { ticket: ticket.trim() });
    await this.load();
    return host;
  };
  readonly forget = async (id: string): Promise<void> => {
    await this.host.call("forget_host", { id });
    await this.load();
  };
  /** The hosts in the SSH config of whoever is at this machine. */
  readonly sshHosts = () => this.host.call<string[]>("list_ssh_hosts");
  readonly look = (host: string) => this.host.call<Look>("look_over_ssh", { host });
  /** Put the daemon on `host`, keep it running there, and pair with it. `key` is
   *  the one a person checked, for a host ssh did not know. */
  readonly setUp = async (host: string, key: string | null): Promise<SetUp> => {
    const done = await this.host.call<SetUp>("set_up_over_ssh", { host, key });
    await this.load();
    return done;
  };
  /** Take the daemon off a machine set up over SSH, and forget it. */
  readonly remove = async (id: string): Promise<string> => {
    const said = await this.host.call<string>("remove_over_ssh", { id });
    await this.load();
    return said;
  };
  /** A code for one more machine to pair with this one by. */
  readonly invite = () => this.host.call<Invitation>("pair_device");
  /** Its open connections are closed at once. */
  readonly unpair = async (id: string): Promise<void> => {
    await this.host.call("revoke_device", { id });
    await this.load();
  };

  private set(change: Partial<MachinesState>): void {
    this.state = { ...this.state, ...change };
    for (const tell of this.watchers) tell();
  }
}

/** Which machine the window shows, and how to show another. */
export interface Looking {
  machines: Machines;
  /** The one in the place of "this machine": `null`, but on a phone it may be another. */
  home: string | null;
  /** Put another in that place, and `keep` it there from now on. */
  begin: (machine: string | null, keep?: boolean) => void;
  /** What goes on on all of them. */
  all: Everywhere;
}

/** How to show the machine of key `id`: `null` for this one, and nothing for one that
 *  this machine does not reach. */
export function wayTo({ me, hosts }: MachinesState, id: string): string | null | undefined {
  return id === me?.id ? null : hosts.find((h) => h.id === id)?.id;
}

export const WAYS: Record<Way, { name: string; means: string }> = {
  direct: { name: "direct", means: "Straight to the machine" },
  relayed: { name: "relayed", means: "Through a relay, which cannot read what passes" },
  ssh: { name: "SSH", means: "Over SSH, because neither a direct connection nor the relay got through. They are tried first each time it reconnects." },
};

const day = (ms: number) => new Date(ms).toLocaleDateString(undefined, { day: "numeric", month: "short", year: "numeric" });

/** The machines paired with this one, either way, and pairing another. */
export function MachinesPage({ looking, go }: { looking: Looking; go: Go }) {
  const phone = useContext(FilesOf)?.phone;
  if (!phone) return <Pairing looking={looking} go={go} />;
  return (
    <div className="page scroll">
      <h2 className="title">Machines</h2>
      <PhoneMachines phone={phone} choose={(id) => go({ at: "machine" }, wayTo(looking.machines.read(), id) ?? null)} />
    </div>
  );
}

/** What holds for a machine, and the way to the pages that are about it. */
export function MachinePage({ of, own, looking, pulls, go }: { of: OnMachine; own: boolean; looking: Looking; /** It has a project from GitHub. */ pulls: boolean; go: (to: Place) => void }) {
  const { deck, name, machine, workspaces, state: { known, way, link } } = of;
  const { hosts } = useSyncExternalStore(looking.machines.watch, looking.machines.read);
  const paired = hosts.find((h) => h.id === machine);
  const ways: [Place, string, ComponentProps<typeof Icon>["name"]][] = [
    ...(known?.chats ? [[{ at: "agents" }, "Agents", "tree"], [{ at: "resources" }, "Resources", "machine"], [{ at: "automations" }, "Automations", "clock"], [{ at: "memory" }, "Memory", "memory"]] as [Place, string, "tree"][] : []),
    ...(pulls ? [[{ at: "pulls" }, "Pull requests", "pull"]] as [Place, string, "pull"][] : []),
    [{ at: "add" }, "Add a project", "folder"],
  ];
  return (
    <div className="page scroll settings of-machine">
      <h2 className="title">{name}{machine && link.at === "open" && way && <span className={`route ${way}`} title={WAYS[way].means}>{WAYS[way].name}</span>}</h2>
      <nav className="machine-ways" aria-label={`Pages of ${name}`}>
        {ways.map(([to, word, sign]) => <Button key={word} look="edged" onClick={() => go(to)}><Icon name={sign} />{word}</Button>)}
      </nav>
      {!own && <Ports host={deck.host} />}
      <VersionsPart of={of} own={own} />
      <OfMachine deck={deck} workspaces={workspaces.filter((w) => w.path)} go={go} />
      <Installed deck={deck}>
        {!own && <div className="settings-row">
          <span className="settings-what"><span className="name">Pairing</span><span className="dim">{paired ? `Since ${day(paired.pairedMs)}. It can be taken off the list, or off that machine.` : "Which machines reach each other"}</span></span>
          <Button look="edged" onClick={() => go({ at: "machines" })}>Machines</Button>
        </div>}
      </Installed>
    </div>
  );
}

/** Where a phone finds the page. Its key and what it is paired with belong to this
 *  address, so it must not change. */
export const PHONE = "https://app.coworkdeck.dev/";

const seen = (el: HTMLElement | null) => el?.scrollIntoView?.({ block: "nearest" });

/** The ticket as a picture for a phone's camera. What follows `#` is not sent to
 *  whoever serves the page. */
function ForPhone({ invitation, copy, copied }: { invitation: Invitation; copy: (text: string) => void; copied: boolean }) {
  // `<id>:<code>:<token>@<relay>`, and only the first two on the public relays.
  const link = `${PHONE}#${invitation.ticket}`;
  const rows = qr(link);
  return (
    <div className="invitation" role="status" ref={seen}>
      <div className="picture">
        <svg viewBox={`-4 -4 ${rows.length + 8} ${rows.length + 8}`} role="img" aria-label="Code for a phone's camera" shapeRendering="crispEdges">
          <rect x="-4" y="-4" width="100%" height="100%" fill="#fff" />
          <path fill="#000" d={rows.flatMap((r, y) => r.flatMap((dark, x) => (dark ? [`M${x} ${y}h1v1h-1z`] : []))).join("")} />
        </svg>
        <div>
          <p>Point the phone's camera at it, open the page, and follow what it says.</p>
          <p>A phone that has Cowork already takes it as text, on its own Machines page.</p>
          <Button look="edged" onClick={() => copy(link)}>{copied ? "Copied" : "Copy"}</Button>
          <p>It is good once, for {Math.round(invitation.expiresInS / 60)} minutes.</p>
        </div>
      </div>
      <p className="warn">Whoever holds the phone can do here all that you can: run commands, and read and change files.</p>
    </div>
  );
}

function Pairing({ looking, go }: { looking: Looking; go: Go }) {
  const { machines } = looking;
  const { me, hosts, devices, unable } = useSyncExternalStore(machines.watch, machines.read);
  const every = useSyncExternalStore(looking.all.watch, looking.all.read);
  const [ticket, setTicket] = useState("");
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const [invitation, setInvitation] = useState<Invitation & { phone: boolean } | null>(null);
  const [sure, setSure] = useState<string | null>(null);
  const [copied, setCopied] = useState(false);
  const [note, setNote] = useState<string | null>(null);

  const act = async (what: () => Promise<unknown>) => {
    setBusy(true);
    setProblem(null);
    setNote(null);
    try {
      await what();
    } catch (why) {
      setProblem(messageOf(why));
    } finally {
      setBusy(false);
    }
  };
  const invite = (phone: boolean) => void act(async () => { setCopied(false); setInvitation({ ...(await machines.invite()), phone }); });
  // Who came in by it is on the list, and it is used up.
  useEffect(() => {
    if (!invitation) return;
    const timer = setInterval(() => void machines.load(), 3000);
    return () => clearInterval(timer);
  }, [invitation, machines]);
  const many = devices.length;
  useEffect(() => setInvitation(null), [many]);
  if (unable) {
    return (
      <div className="blank machines">
        <h2>Machines</h2>
        <p>This machine's background service cannot pair machines: {unable}</p>
      </div>
    );
  }
  const copy = (text: string) => {
    void navigator.clipboard?.writeText(text).then(() => setCopied(true), () => {});
  };
  return (
    <div className="page scroll machines">
      <h2 className="title">Machines</h2>
      <p className="lead">
        Machines reach each other by key, from any network, with no port opened. The connection goes straight between them where it can, and
        through a relay where it cannot; the relay forwards what it cannot read. A machine set up over SSH is reached that way when neither
        gets through.
      </p>
      {problem && <p className="bad" role="alert">{problem}</p>}
      {note && <p className="note" role="status">{note}</p>}

      {hosts.length > 0 && <AllVersions list={every} open={(machine) => go({ at: "machine" }, machine)} />}

      <section aria-labelledby="reaches">
        <h3 id="reaches">Machines this one reaches</h3>
        {hosts.length === 0 && <p className="aside">None yet.</p>}
        <ul className="list">
          {hosts.map((h) => (
            <li key={h.id}>
              <span className="name">{h.name}</span>
              <span className="mono dim" title={h.id}>{h.id.slice(0, 10)}</span>
              <span className="dim">since {day(h.pairedMs)}</span>
              <Button look="edged" onClick={() => go({ at: "machine" }, h.id)}>Open</Button>
              {h.ssh ? (
                sure === h.id ? (
                  <Button look="edged" className="danger" disabled={busy}
                    onClick={() => void act(async () => { setNote(await machines.remove(h.id)); setSure(null); })}>
                    Take cowork-deck off {h.ssh}
                  </Button>
                ) : (
                  <Button look="edged" disabled={busy} title={`Set up over SSH as ${h.ssh}`} onClick={() => setSure(h.id)}>Remove</Button>
                )
              ) : (
                <Button look="edged" disabled={busy} title="Only from this list: the machine still lets this one in until it is unpaired there"
                  onClick={() => void act(() => machines.forget(h.id))}>Forget</Button>
              )}
            </li>
          ))}
        </ul>
        <form className="pair" onSubmit={(e) => {
          e.preventDefault();
          void act(async () => {
            await machines.pair(ticket);
            setTicket("");
          });
        }}>
          <label htmlFor="ticket">Reach another machine. On it, choose “Let a machine in”, and paste here what it shows.</label>
          <div className="row-of">
            <input id="ticket" className="mono" spellCheck={false} autoComplete="off" placeholder="Ticket" value={ticket} onChange={(e) => setTicket(e.target.value)} />
            <Button look="filled" type="submit" disabled={busy || !ticket.trim()}>Pair</Button>
          </div>
        </form>
        <OverSsh machines={machines} busy={busy} act={act} said={setNote} />
      </section>

      <section aria-labelledby="reached">
        <h3 id="reached">Machines that reach {me ? me.name : "this one"}</h3>
        {devices.length === 0 && <p className="aside">None yet.</p>}
        <ul className="list">
          {devices.map((d) => (
            <li key={d.id}>
              <span className="name">{d.name}</span>
              <span className="mono dim" title={d.id}>{d.id.slice(0, 10)}</span>
              <span className="dim">since {day(d.pairedMs)}</span>
              {sure === d.id ? (
                <Button look="edged" className="danger" disabled={busy} onClick={() => void act(async () => { await machines.unpair(d.id); setSure(null); })}>
                  Unpair, and close what it has open
                </Button>
              ) : (
                <Button look="edged" onClick={() => setSure(d.id)}>Unpair</Button>
              )}
            </li>
          ))}
        </ul>
        {invitation?.phone ? <ForPhone invitation={invitation} copy={copy} copied={copied} /> : invitation ? (
          <div className="invitation" role="status">
            <p>On the other machine, paste this on its Machines page, or run <span className="mono">cowork-deckd pair</span> with it:</p>
            <div className="row-of">
              <code className="ticket">{invitation.ticket}</code>
              <Button look="edged" onClick={() => copy(invitation.ticket)}>{copied ? "Copied" : "Copy"}</Button>
            </div>
            <p>The code in it is <strong className="mono">{invitation.code}</strong>. It is good once, for {Math.round(invitation.expiresInS / 60)} minutes.</p>
            <p className="warn">A machine paired with it can do here all that you can: run commands, and read and change files. If one of them is your employer's, make sure they allow it.</p>
          </div>
        ) : (
          <div className="row-of">
            <Button look="edged" disabled={busy} onClick={() => invite(false)}>Let a machine in</Button>
            <Button look="edged" disabled={busy} onClick={() => invite(true)}>Pair a phone</Button>
          </div>
        )}
      </section>
    </div>
  );
}

/** Setting up a machine from the person's SSH config: its key checked first when
 *  ssh does not know it, then the daemon put there, started and paired with. */
function OverSsh({ machines, busy, act, said }: {
  machines: Machines;
  busy: boolean;
  act: (what: () => Promise<unknown>) => Promise<void>;
  said: (note: string) => void;
}) {
  const [hosts, setHosts] = useState<string[] | null>(null);
  const [host, setHost] = useState("");
  const [checking, setChecking] = useState<{ host: string; key: string } | null>(null);
  const [working, setWorking] = useState<string | null>(null);
  useEffect(() => {
    let live = true;
    machines.sshHosts().then((found) => {
      if (!live) return;
      setHosts(found);
      setHost((was) => was || found[0] || "");
    }, () => live && setHosts([]));
    return () => { live = false; };
  }, [machines]);

  const run = async (host: string, key: string | null) => {
    setChecking(null);
    setWorking(host);
    try {
      const done = await machines.setUp(host, key);
      said(done.note ? `${host} is set up and paired. ${done.note}` : `${host} is set up and paired.`);
    } finally {
      setWorking(null);
    }
  };
  const setUp = (host: string, key: string | null) => act(() => run(host, key));
  const start = () => act(async () => {
    const look = await machines.look(host);
    if (look.kind === "unknown") setChecking({ host, key: look.key });
    else await run(host, null);
  });

  if (hosts === null) return null;
  if (hosts.length === 0) {
    return <p className="aside">A host in your SSH config can be set up from here, with nothing to run on it yourself.</p>;
  }
  return (
    <div className="over-ssh">
      <label htmlFor="ssh-host">Or set up a machine you reach over SSH: cowork-deck is copied there, kept running, and paired with this one.</label>
      <div className="row-of">
        <span className="pick">
          <select id="ssh-host" value={host} disabled={busy || checking !== null} onChange={(e) => setHost(e.target.value)}>
            {hosts.map((h) => <option key={h} value={h}>{h}</option>)}
          </select>
          <Icon name="chevron" />
        </span>
        <Button look="filled" disabled={busy || !host || checking !== null} onClick={() => void start()}>Set up</Button>
      </div>
      {working && (
        <p className="aside" role="status">Setting up {working}: copying cowork-deck there, starting it, and pairing. This takes up to a minute.</p>
      )}
      {checking && (
        <div className="invitation" role="group" aria-label="Host key">
          <p>{checking.host} is not among your known hosts yet. It shows this key:</p>
          <code className="ticket">{checking.key}</code>
          <p className="warn">
            Check it with whoever runs {checking.host}, or there with <span className="mono">ssh-keygen -lf /etc/ssh/ssh_host_ed25519_key.pub</span>.
            Only this key is trusted.
          </p>
          <div className="row-of">
            <Button look="filled" disabled={busy} onClick={() => void setUp(checking.host, checking.key)}>It is the one, set it up</Button>
            <Button look="edged" disabled={busy} onClick={() => setChecking(null)}>Cancel</Button>
          </div>
        </div>
      )}
    </div>
  );
}
