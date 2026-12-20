/** The small pieces every screen is made of. */
import type { ComponentProps, ReactNode } from "react";
import { STATUS_WORD, type Status } from "./model";

const ICONS = {
  look: <><circle cx="8" cy="8" r="5.5" /><path d="M8 2.5v11a5.5 5.5 0 0 0 0-11z" fill="currentColor" stroke="none" /></>,
  overview: <><path d="M2.5 4h11M2.5 8h11M2.5 12h6.5" /></>,
  plus: <path d="M8 3.500v9M3.500 8h9" />,
  send: <path d="M8 13V3.500M4 7.500l4-4 4 4" />,
  stop: <rect x="4.500" y="4.500" width="7" height="7" rx="1.500" fill="currentColor" />,
  chevron: <path d="m6 4 4 4-4 4" />,
  bin: <path d="M3 4.500h10M6.500 4.500V3h3v1.500M4.500 4.500l.6 8.500h5.800l.6-8.500" />,
  clock: <><circle cx="8" cy="8" r="5.5" /><path d="M8 5v3.200l2 1.3" /></>,
};

export function Icon({ name }: { name: keyof typeof ICONS }) {
  return <svg className="icon" viewBox="0 0 16 16" aria-hidden="true">{ICONS[name]}</svg>;
}

/** A shape as well as a colour, because a colour alone is not seen by everyone. */
const MARKS: Record<Status, ReactNode> = {
  needsYou: <><circle cx="7" cy="7" r="5.5" /><path d="M7 4v3.500M7 9.900v.1" /></>,
  failed: <><circle cx="7" cy="7" r="5.5" /><path d="m5 5 4 4M9 5 5 9" /></>,
  working: <path d="M7 1.500A5.5 5.5 0 1 1 1.5 7" />,
  finished: <path d="m2.5 7.5 3 3 6-7" />,
  idle: <circle cx="7" cy="7" r="2" />,
  ended: <path d="M3.5 7h7" />,
};

export function Mark({ status, label = true }: { status: Status; label?: boolean }) {
  const named = label ? { role: "img", "aria-label": STATUS_WORD[status] } : { "aria-hidden": true };
  return <span className={`mark is-${status}`} {...named}><svg viewBox="0 0 14 14">{MARKS[status]}</svg></span>;
}

type ButtonProps = ComponentProps<"button"> & { look?: "plain" | "edged" | "filled" };

export function Button({ look = "plain", className = "", ...rest }: ButtonProps) {
  return <button type="button" className={`button ${look} ${className}`} {...rest} />;
}

/** One of a few, all in sight. */
export function Choice<T extends string>({ label, value, options, onChange }: {
  label: string;
  value: T;
  options: readonly (readonly [T, string])[];
  onChange: (to: T) => void;
}) {
  return (
    <div className="choice">
      <span className="dim">{label}</span>
      <div className="segments" role="group" aria-label={label}>
        {options.map(([option, text]) => (
          <button key={option} type="button" aria-pressed={option === value} onClick={() => onChange(option)}>{text}</button>
        ))}
      </div>
    </div>
  );
}
