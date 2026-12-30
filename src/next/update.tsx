/** A newer release: found by looking now and then, and installed when the person says so. */
import { createContext, useCallback, useContext, useEffect, useState } from "react";
import { messageOf, type Host } from "./host";
import { Button, Mark } from "./parts";

const LATER = "cowork.update.later";
const EVERY = 12 * 60 * 60 * 1000;
const RELEASES = "https://github.com/followLemmi/cowork-deck/releases/latest";

export interface Update {
  /** Of the newer release, or null where there is none to be had. */
  version: string | null;
  installing: boolean;
  problem: string | null;
  /** The person does not want to hear of this one. */
  put: boolean;
  install(): void;
  later(): void;
  /** Its page, for installing it by hand. */
  page(): void;
}

const NONE: Update = { version: null, installing: false, problem: null, put: false, install() {}, later() {}, page() {} };
export const Updates = createContext<Update>(NONE);

const FOLLOWED = "cowork.update.followed";

/** `core`: the release of this machine's background service. */
export function useUpdate(host: Host, core: string | null): Update {
  const [newer, setNewer] = useState<{ version: string; alone: boolean } | null>(null);
  const version = newer?.version ?? null;
  const [installing, setInstalling] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const [later, setLater] = useState(() => localStorage.getItem(LATER));
  const { update } = host;
  useEffect(() => {
    setNewer(null);
    if (!update) return;
    let gone = false;
    // Being offline is no news, and it is looked again.
    const look = () => update.check().then((v) => { if (!gone) setNewer(v); }, (why) => console.warn("could not look for a newer release", why));
    void look();
    const timer = setInterval(look, EVERY);
    return () => { gone = true; clearInterval(timer); };
  }, [update, core]);
  const install = useCallback(() => {
    if (!update) return;
    setInstalling(true);
    setProblem(null);
    // The app starts anew when it is done, so only a failure comes back.
    update.install().catch((why) => { setProblem(messageOf(why)); setInstalling(false); });
  }, [update]);
  // The service was updated from another machine, and nobody is at this one: the window
  // follows by itself. Once, so that one that cannot does not try for ever.
  useEffect(() => {
    if (!newer?.alone || newer.version !== core || document.hasFocus() || localStorage.getItem(FOLLOWED) === core) return;
    localStorage.setItem(FOLLOWED, core);
    install();
  }, [newer, core, install]);
  return {
    version, installing, problem, put: version !== null && later === version, install,
    later: () => { if (version) localStorage.setItem(LATER, version); setLater(version); },
    page: () => host.open(RELEASES),
  };
}

/** Said over a page, until it is installed or put off. */
export function UpdateNotice() {
  const { version, installing, problem, install, later, page } = useContext(Updates);
  if (installing) return <p className="notice glass" role="status"><Mark status="working" label={false} />Installing version {version}. The window opens again by itself.</p>;
  if (problem) return <p className="notice glass" role="alert"><Mark status="failed" label={false} />Version {version} could not be installed: {problem}<Button look="edged" onClick={page}>Get it by hand</Button><Button onClick={later}>Later</Button></p>;
  return <p className="notice glass" role="status">Version {version} is out. Agents go on working while it is installed.<Button look="edged" onClick={install}>Install</Button><Button onClick={later}>Later</Button></p>;
}
