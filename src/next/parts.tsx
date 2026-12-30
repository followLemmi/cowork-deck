/** The small pieces every screen is made of. */
import { useState, type ComponentProps, type CSSProperties, type ReactNode } from "react";
import { STATUS_WORD, type Status } from "./model";

const ICONS = {
  settings: <><path d="M2.500 5h6.200M11.800 5h1.700M2.500 11h1.700M7.300 11h6.200" /><circle cx="10.200" cy="5" r="1.600" /><circle cx="5.700" cy="11" r="1.600" /></>,
  search: <><circle cx="7" cy="7" r="4.200" /><path d="m10.200 10.200 3.300 3.300" /></>,
  overview: <><path d="M2.5 4h11M2.5 8h11M2.5 12h6.5" /></>,
  plus: <path d="M8 3.500v9M3.500 8h9" />,
  mic: <><rect x="6" y="2.200" width="4" height="7.300" rx="2" /><path d="M3.700 7.700a4.300 4.300 0 0 0 8.600 0M8 12v2" /></>,
  send: <path d="M8 13V3.500M4 7.500l4-4 4 4" />,
  play: <path d="M5.500 3.700v8.600l7-4.300z" />,
  stop: <rect x="4.500" y="4.500" width="7" height="7" rx="1.500" fill="currentColor" />,
  chevron: <path d="m6 4 4 4-4 4" />,
  bin: <path d="M3 4.500h10M6.500 4.500V3h3v1.500M4.500 4.500l.6 8.500h5.800l.6-8.500" />,
  branch: <><circle cx="4.500" cy="3.800" r="1.600" /><circle cx="4.500" cy="12.200" r="1.600" /><circle cx="11.500" cy="5.300" r="1.600" /><path d="M4.500 5.400v5.200M11.500 6.900c0 2.500-3 2.400-5 3.100" /></>,
  pull: <><circle cx="4.500" cy="3.800" r="1.600" /><circle cx="4.500" cy="12.200" r="1.600" /><circle cx="11.500" cy="12.200" r="1.600" /><path d="M4.500 5.400v5.200M11.500 10.600V6.300A2.300 2.300 0 0 0 9.200 4H7.500M9 2.300 7.300 4 9 5.700" /></>,
  tree: <><circle cx="4" cy="4" r="1.600" /><circle cx="12" cy="7.500" r="1.600" /><circle cx="12" cy="12.500" r="1.600" /><path d="M4 5.600v5.400a1.500 1.500 0 0 0 1.500 1.500h4.900M4 7.500h6.400" /></>,
  bubble: <path d="M2.500 4.500a1.500 1.500 0 0 1 1.500-1.500h8a1.500 1.500 0 0 1 1.500 1.500v5a1.500 1.500 0 0 1-1.500 1.500H7.500L4.500 13.500V11H4a1.500 1.500 0 0 1-1.500-1.500z" />,
  recipe: <><path d="M6.500 4.500h6.500M6.500 8h6.500M6.500 11.500h6.500" /><path d="m2.600 4.400.8.8 1.400-1.600M2.600 11.400l.8.8 1.400-1.600" /><circle cx="3.600" cy="8" r=".6" fill="currentColor" stroke="none" /></>,
  shell: <><rect x="2.500" y="3" width="11" height="10" rx="1.500" /><path d="m5 6.300 1.900 1.700L5 9.700M8.500 10h2.500" /></>,
  memory: <><path d="M4 2.500h7.500a1 1 0 0 1 1 1v9a1 1 0 0 1-1 1H4z" /><path d="M6.700 5.500h3.300M6.700 8h3.300M2.700 5h2.600M2.700 8h2.600M2.700 11h2.600" /></>,
  file: <><path d="M4 3.500A1.500 1.500 0 0 1 5.500 2h3.700L12.500 5.300v7.200a1.500 1.500 0 0 1-1.500 1.500H5.500A1.500 1.500 0 0 1 4 12.500z" /><path d="M9 2.200v3.300h3.300" /></>,
  folder: <path d="M2.500 5a1.500 1.500 0 0 1 1.500-1.500h2.300l1.500 1.700H12a1.500 1.500 0 0 1 1.500 1.500v4.300a1.500 1.500 0 0 1-1.500 1.500H4A1.500 1.500 0 0 1 2.500 11z" />,
  clock: <><circle cx="8" cy="8" r="5.5" /><path d="M8 5v3.200l2 1.3" /></>,
  machine: <><rect x="2.500" y="3" width="11" height="7.500" rx="1.200" /><path d="M6 13h4M8 10.500V13" /></>,
  out: <path d="M6.500 4h5.500v5.500M12 4l-7.500 7.500" />,
  more: <path d="M3.500 8v.01M8 8v.01M12.500 8v.01" strokeWidth="2.400" />,
  close: <path d="m5 5 6 6M11 5l-6 6" />,
  left: <path d="m10 4-4 4 4 4" />,
  again: <path d="M12.700 6.500A5 5 0 1 0 13 8.700M12.900 3.300v3.300H9.600" />,
  aim: <><path d="M6 13H4.500A1.500 1.500 0 0 1 3 11.500v-7A1.500 1.500 0 0 1 4.500 3h7A1.500 1.500 0 0 1 13 4.500V6" /><path d="m7.800 7.800 5.700 2-2.500 1.200-1.200 2.500z" /></>,
  globe: <><circle cx="8" cy="8" r="5.500" /><path d="M2.500 8h11M8 2.500c-4 3.700-4 7.300 0 11M8 2.500c4 3.700 4 7.300 0 11" /></>,
  up: <path d="M8 12.500v-9M4.500 7 8 3.500 11.500 7" />,
  down: <path d="M8 3.500v9M4.500 9 8 12.500 11.500 9" />,
  board: <><rect x="2.500" y="3" width="3" height="10" rx=".9" /><rect x="6.500" y="3" width="3" height="6.500" rx=".9" /><rect x="10.500" y="3" width="3" height="8" rx=".9" /></>,
  issue: <><circle cx="8" cy="8" r="5.500" /><circle cx="8" cy="8" r="1.100" /></>,
  star: <path d="m8 2.300 1.750 3.600 3.950.550-2.870 2.760.690 3.930L8 11.260l-3.520 1.880.690-3.930L2.300 6.450l3.950-.550z" />,
  checks: <path d="m2.500 4.500 1.200 1.200L6 3.300M2.500 11l1.200 1.200L6 9.800M8.500 4.700h5M8.500 11.200h5" />,
  pin: <path d="M6 2.500h4M6.700 2.500v4L4.500 9h7L9.300 6.500v-4M8 9v4.500" />,
  pencil: <path d="M3 13l.7-2.900 7-7a1.300 1.300 0 0 1 1.900 0l.3.3a1.300 1.300 0 0 1 0 1.900l-7 7zM9.500 4.300l2.200 2.200" />,
  tick: <path d="m3.500 8.500 3 3 6-7" />,
  grip: <path d="M6 4v.01M10 4v.01M6 8v.01M10 8v.01M6 12v.01M10 12v.01" strokeWidth="2" />,
  goal: <><circle cx="8" cy="8" r="5.500" /><circle cx="8" cy="8" r="2.500" /><circle cx="8" cy="8" r=".6" fill="currentColor" stroke="none" /></>,
};

/** Where a finger writes, the keyboard comes when it is asked for, and its return key
 *  begins a line. */
export const touch = () => window.matchMedia?.("(pointer: coarse)").matches ?? false;

export function Icon({ name }: { name: keyof typeof ICONS }) {
  return <svg className="icon" viewBox="0 0 16 16" aria-hidden="true">{ICONS[name]}</svg>;
}

/** A shape as well as a colour, because a colour alone is not seen by everyone. */
const MARKS: Record<Status, ReactNode> = {
  needsYou: <><circle cx="7" cy="7" r="5.5" /><path d="M7 4v3.500M7 9.900v.1" /></>,
  failed: <><circle cx="7" cy="7" r="5.5" /><path d="m5 5 4 4M9 5 5 9" /></>,
  working: null,
  finished: <path d="m2.5 7.5 3 3 6-7" />,
  inReview: <><circle cx="3.800" cy="3.300" r="1.600" /><circle cx="3.800" cy="10.700" r="1.600" /><circle cx="10.200" cy="10.700" r="1.600" /><path d="M3.800 4.900v4.200M10.200 9.100V6.300a2 2 0 0 0-2-2H6.800" /></>,
  idle: <circle cx="7" cy="7" r="2" />,
  planned: <circle cx="7" cy="7" r="5.5" strokeDasharray="2.4 2.4" />,
  ended: <path d="M3.5 7h7" />,
  done: <><circle cx="7" cy="7" r="5.5" /><path d="m4.600 7.200 1.700 1.700 3.200-3.600" /></>,
};

/** How long a light takes to go round. */
const ROUND = 1100;

/** The light is where it would be if it had always gone round, so that one that is drawn
 *  anew goes on from where the last one was. */
function Ring() {
  const [since] = useState(() => `${-Math.round(performance.now() % ROUND)}ms`);
  return <i className="ring" style={{ "--since": since } as CSSProperties} />;
}

export function Mark({ status, label = true }: { status: Status; label?: boolean }) {
  const named = label ? { role: "img", "aria-label": STATUS_WORD[status] } : { "aria-hidden": true };
  return <span className={`mark is-${status}`} {...named}>{status === "working" ? <Ring /> : <svg viewBox="0 0 14 14">{MARKS[status]}</svg>}</span>;
}

type ButtonProps = ComponentProps<"button"> & { look?: "plain" | "edged" | "filled" };

export function Button({ look = "plain", className = "", ...rest }: ButtonProps) {
  return <button type="button" className={`button ${look} ${className}`} {...rest} />;
}

/** One of a few, all in sight. */
export function Choice<T extends string>({ label, hidden, value, options, onChange }: {
  label: string;
  /** The label is for who does not see the options beside each other. */
  hidden?: boolean;
  value: T;
  options: readonly (readonly [T, string])[];
  onChange: (to: T) => void;
}) {
  return (
    <div className="choice">
      {!hidden && <span className="dim">{label}</span>}
      <div className="segments" role="group" aria-label={label}>
        {options.map(([option, text]) => (
          <button key={option} type="button" aria-pressed={option === value} onClick={() => onChange(option)}>{text}</button>
        ))}
      </div>
    </div>
  );
}
