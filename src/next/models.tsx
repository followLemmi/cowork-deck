/** The models a person chooses from by name, and the choosing of one. */
import { useContext, useSyncExternalStore } from "react";
import { FilesOf } from "./attach";
import type { Host } from "./host";
import { Icon } from "./parts";

/** `id` stays while versions come and go: the latest of its kind. */
export interface Model { id: string; name: string }

/** Until the machine has said which versions these are, and where it is too old to. */
const NAMES: Model[] = [["opus", "Opus"], ["fable", "Fable"], ["sonnet", "Sonnet"], ["haiku", "Haiku"]].map(([id, name]) => ({ id, name }));
const AS_SET = "As Claude Code is set";
/** How long an answer is good for. The machine knows when its Claude Code was updated, so
 *  this only keeps the lists of one page from each asking. */
const FRESH = 10_000;

/** What each machine has said, for every list that is shown of it. */
class Known {
  models = NAMES;
  private at = 0;
  private watchers = new Set<() => void>();
  constructor(private readonly host: Host) {}
  readonly read = () => this.models;
  readonly watch = (tell: () => void) => {
    this.watchers.add(tell);
    if (Date.now() - this.at > FRESH) {
      this.at = Date.now();
      this.host.call<Model[]>("list_models").then((models) => {
        if (!models.length) return;
        this.models = models;
        for (const tell of this.watchers) tell();
      }, () => { this.at = 0; });
    }
    return () => { this.watchers.delete(tell); };
  };
}
const known = new WeakMap<Host, Known>();
const nothing = { read: () => NAMES, watch: () => () => {} };

function useModels(): Model[] {
  const host = useContext(FilesOf);
  if (host && !known.has(host)) known.set(host, new Known(host));
  const { watch, read } = (host && known.get(host)) ?? nothing;
  return useSyncExternalStore(watch, read);
}

/** `title` says more of the one it is, where there is more to say. `inLine` is for one among
 *  words: the name is written like them, and the picking lies over it. */
export function ModelPick({ label, value, onChange, title, inLine }: { label: string; value: string; onChange: (model: string) => void; title?: string; inLine?: boolean }) {
  const models = useModels();
  const name = models.find((m) => m.id === value)?.name ?? (value || AS_SET);
  return (
    <span className="pick">
      {inLine && <span aria-hidden="true">{name}</span>}
      <select aria-label={label} value={value} title={title} onChange={(e) => onChange(e.target.value)}>
        {value && !models.some((m) => m.id === value) && <option value={value}>{value}</option>}
        {models.map((m) => <option key={m.id} value={m.id}>{m.name}</option>)}
        <option value="">{AS_SET}</option>
      </select>
      <Icon name="chevron" />
    </span>
  );
}
