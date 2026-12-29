/** The models a person chooses from by name, and the choosing of one. */
import { Icon } from "./parts";

const MODELS = [["fable", "Fable"], ["opus", "Opus"], ["sonnet", "Sonnet"], ["haiku", "Haiku"], ["", "As Claude Code is set"]] as const;

/** `title` says more of the one it is, where there is more to say. `inLine` is for one among
 *  words: the name is written like them, and the picking lies over it. */
export function ModelPick({ label, value, onChange, title, inLine }: { label: string; value: string; onChange: (model: string) => void; title?: string; inLine?: boolean }) {
  return (
    <span className="pick">
      {inLine && <span aria-hidden="true">{MODELS.find(([m]) => m === value)?.[1] ?? value}</span>}
      <select aria-label={label} value={value} title={title} onChange={(e) => onChange(e.target.value)}>
        {!MODELS.some(([m]) => m === value) && <option value={value}>{value}</option>}
        {MODELS.map(([m, called]) => <option key={m} value={m}>{called}</option>)}
      </select>
      <Icon name="chevron" />
    </span>
  );
}
