/** What was said and done in a conversation. */
import { memo, useContext, type ReactNode } from "react";
import { Attachments } from "./Attachments";
import { Saying } from "./attach";
import { blocksOf, subject, summary, thousands, toolName, whole, type Block, type TrackedOne } from "./blocks";
import { DOING, type Head, Item, Of, Question } from "./chat";
import { waitingFor } from "./agents-model";
import { namesFile, OpenCode } from "./code";
import { useMachine } from "./elsewhere";
import { LetterText } from "./Letter";
import { Link, Markdown } from "./Markdown";
import { issueName, type Status } from "./model";
import { Button, Icon, Mark } from "./parts";
import { Words } from "./Quote";
import { From, Given, Sent, Started } from "./Started";

/** As `Status` has it, so that a shape means the same everywhere. */
const SHOWN: Record<Of<"tool">["progress"], Status> = { running: "working", done: "finished", failed: "failed" };

const json = (data: unknown) => JSON.stringify(data, null, 2);

const Step = memo(function Step({ step, cwd }: { step: Of<"tool">; cwd: string }) {
  const bad = step.progress === "failed";
  const open = useContext(OpenCode);
  const file = step.input?.file_path ?? step.input?.path;
  return (
    <li>
      <details>
        <summary>
          <Icon name="chevron" />
          <span className={bad ? "bad" : ""}>{toolName(step.tool)}</span>
          <span className="mono cut">{subject(step.input, cwd)}</span>
          {bad && <span className="bad">did not go through</span>}
          {open && typeof file === "string" && namesFile(file) && (
            <Button className="square step-file" aria-label={`Open ${file}`} title="Open the file" onClick={(e) => { e.preventDefault(); open(file); }}><Icon name="file" /></Button>
          )}
        </summary>
        <pre tabIndex={0}>{whole(step)}</pre>
      </details>
    </li>
  );
});

/** The same steps in a new list are the same steps. */
const alike = <T,>(a: T[], b: T[]) => a.length === b.length && a.every((x, i) => x === b[i]);

const Steps = memo(function Steps({ steps, cwd }: { steps: Of<"tool">[]; cwd: string }) {
  const bad = steps.filter((s) => s.progress === "failed").length;
  const running = steps.find((s) => s.progress === "running");
  return (
    <details className="steps">
      <summary>
        {running ? <Mark status="working" label={false} /> : <Icon name="chevron" />}
        <span className="cut">
          {running ? `${toolName(running.tool)}: ${subject(running.input, cwd) || "running"}` : summary(steps)}
          {!running && bad > 0 && <span className="bad">, {bad === steps.length ? "without success" : `${bad} without success`}</span>}
        </span>
      </summary>
      <ul>{steps.map((s) => <Step key={s.id} step={s} cwd={cwd} />)}</ul>
    </details>
  );
}, (a, b) => a.cwd === b.cwd && alike(a.steps, b.steps));

const Answered = memo(function Answered({ item }: { item: Of<"tool"> }) {
  const answers = (item.input?.answers ?? {}) as Record<string, string>;
  const questions = (Array.isArray(item.input?.questions) ? item.input.questions : []) as Question[];
  return (
    <dl className="answered">
      {questions.map((q, i) => (
        <div key={i}><dt>{q.question}</dt><dd>{answers[q.question] || <span className="dim">Not answered</span>}</dd></div>
      ))}
    </dl>
  );
});

const Subagent = memo(function Subagent({ item, inside, cwd }: { item: Of<"subagent">; inside: Item[]; cwd: string }) {
  const about = item.progress === "running"
    ? item.now ?? "Starting"
    : [item.agentType, item.tokens > 0 && `${thousands(item.tokens)} tokens`].filter(Boolean).join(", ");
  return (
    <details className="subagent sheet">
      <summary>
        <Mark status={SHOWN[item.progress]} />
        <span className="name cut">{item.title}</span>
        <span className="about cut">{about}</span>
        <Icon name="chevron" />
      </summary>
      <div className="inside">
        {inside.length > 0 ? <Blocks items={inside} cwd={cwd} parent={item.id} /> : <p className="dim">Nothing yet.</p>}
      </div>
    </details>
  );
}, (a, b) => a.cwd === b.cwd && a.item === b.item && alike(a.inside, b.inside));

/** An issue that was filed, moved or commented on, which a person may want to go to. */
function Tracked({ issue, state, said }: TrackedOne) {
  const name = [issue.id && issueName(issue), issue.title].filter(Boolean).join(" ");
  return (
    <p className="tracked">
      <Icon name="issue" />
      <span className="cut" title={issue.title}>{said ? "Commented on" : state ? "Moved" : "Filed"} {issue.url ? <Link to={issue.url}>{name}</Link> : issue.title}{state && ` to ${state}`}</span>
    </p>
  );
}

const Said = memo(function Said({ item }: { item: Extract<Block, { kind: "item" }>["item"] }): ReactNode {
  switch (item.kind) {
    case "person": return <>{!!item.files?.length && <Attachments files={item.files} />}{item.text && <div className={item.from ? "me theirs" : "me"}>{item.from ? <><From from={item.from} /><LetterText text={item.text} /></> : <Words text={item.text} />}</div>}</>;
    case "text": return <Saying value={item.id}><Markdown text={item.text} /></Saying>;
    case "note": return <p className="aside"><span>{item.text}</span></p>;
    case "failure": return <p className="failure"><Mark status="failed" />{item.text}</p>;
    case "other": return (
      <details className="steps">
        <summary><Icon name="chevron" /><span className="cut">Something this version does not know: {item.name}</span></summary>
        <pre tabIndex={0}>{json(item.data)}</pre>
      </details>
    );
  }
});

export function Blocks({ items, cwd, parent }: { items: Item[]; cwd: string; parent?: number }) {
  return blocksOf(items, parent).map((b) => {
    switch (b.kind) {
      case "item": return <Said key={b.id} item={b.item} />;
      case "steps": return <Steps key={b.id} steps={b.steps} cwd={cwd} />;
      case "started": return <Started key={b.id} started={b.started} />;
      case "given": return <Given key={b.id} given={b.given} />;
      case "sent": return <Sent key={b.id} sent={b.sent} />;
      case "tracked": return <Tracked key={b.id} {...b.tracked} />;
      case "answered": return <Answered key={b.id} item={b.item} />;
      case "subagent": return <Subagent key={b.id} item={b.item} inside={b.inside} cwd={cwd} />;
    }
  });
}


/** What goes on that nothing above shows. */
export function Doing({ head, waits }: { head: Head; /** What its pool waits for, when it says nothing itself. */ waits?: string | null }) {
  const machine = useMachine();
  const doing = DOING[head.activity ?? "thinking"];
  const text = head.stopping ? "Stopping"
    : head.asks.length > 0 ? null
    : head.busy ? (head.activity === "waiting" ? `${doing} ${machine}` : doing)
    : head.waitsFor !== undefined ? waitingFor(head.waitsFor)
    : head.state === "working" ? "Waiting for subagents" : waits ?? null;
  return text && <p className="doing"><Mark status="working" label={false} />{text}</p>;
}
