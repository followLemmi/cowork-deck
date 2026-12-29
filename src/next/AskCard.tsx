/** Something the agent may not go on without, answered where it is asked. */
import { useState, type FormEvent } from "react";
import { COMMENT, CREATE, MOVE, PART, subject, toolName } from "./blocks";
import type { Ask, Question, Reply } from "./chat";
import { messageOf } from "./host";
import { Markdown } from "./Markdown";
import { Button, Mark } from "./parts";
import { BudgetCard, MessagesCard, PlanCard } from "./Started";

interface Props {
  ask: Ask;
  cwd: string;
  answer: (reply: Reply) => Promise<unknown>;
}

/** Sends a reply once. After that the card goes away by itself, or says why not. */
function useReply(answer: Props["answer"]) {
  const [sending, setSending] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const reply = (r: Reply) => {
    setSending(true);
    setProblem(null);
    answer(r).catch((why) => {
      setProblem(messageOf(why));
      setSending(false);
    });
  };
  return { sending, problem: problem && <p className="bad" role="alert">{problem}</p>, reply };
}

const By = ({ ask }: { ask: Ask }) => ask.by && <p className="dim">Asked by the subagent “{ask.by}”.</p>;

function Questions({ ask, answer }: Props) {
  const questions = (ask.input.questions ?? []) as Question[];
  const [chosen, choose] = useState<string[][]>(() => questions.map(() => []));
  const [own, setOwn] = useState<string[]>(() => questions.map(() => ""));
  const { sending, problem, reply } = useReply(answer);

  const toggle = (q: number, label: string) => choose((all) => all.map((picked, i) => {
    if (i !== q) return picked;
    if (!questions[q].multiSelect) return [label];
    return picked.includes(label) ? picked.filter((l) => l !== label) : [...picked, label];
  }));
  const write = (q: number, text: string) => setOwn((all) => all.map((was, i) => (i === q ? text : was)));
  // What was written goes before what was picked, unless both may stand.
  const answers = questions.map((q, i) => {
    const mine = own[i].trim();
    return (q.multiSelect ? [...chosen[i], mine] : [mine || chosen[i][0]]).filter(Boolean).join(", ");
  });
  const submit = (e: FormEvent) => {
    e.preventDefault();
    reply({ allow: true, answers: Object.fromEntries(questions.map((q, i) => [q.question, answers[i]])) });
  };
  return (
    <form className="ask sheet" onSubmit={submit}>
      <By ask={ask} />
      {questions.map((q, i) => (
        <fieldset key={i}>
          <legend><Mark status="needsYou" label={false} />{q.question}</legend>
          {q.options?.map((o) => (
            <label key={o.label} className="option">
              <input type={q.multiSelect ? "checkbox" : "radio"} name={`${ask.id}-${i}`}
                checked={chosen[i].includes(o.label) && (!!q.multiSelect || !own[i].trim())}
                onChange={() => { toggle(i, o.label); if (!q.multiSelect) write(i, ""); }} />
              <span><b>{o.label}</b>{o.description && <span className="dim">{o.description}</span>}</span>
            </label>
          ))}
          <input type="text" className="field" aria-label={`Another answer to: ${q.question}`} placeholder="Or write another answer"
            value={own[i]} onChange={(e) => write(i, e.target.value)} />
        </fieldset>
      ))}
      {problem}
      <div className="go">
        <Button type="submit" look="filled" disabled={sending || answers.some((a) => !a)}>Answer</Button>
        <Button disabled={sending} onClick={() => reply({ allow: false, message: "The person did not want to answer this. Go on without it." })}>Skip</Button>
      </div>
    </form>
  );
}

function Permission({ ask, cwd, answer }: Props) {
  const [why, setWhy] = useState("");
  const { sending, problem, reply } = useReply(answer);
  const { command } = ask.input;
  // What is allowed there holds for the site and not for one step.
  const browser = ask.tool.startsWith("mcp__cowork__browser_");
  return (
    <form className="ask sheet" onSubmit={(e) => { e.preventDefault(); if (why.trim()) reply({ allow: false, message: why }); }}>
      <h3><Mark status="needsYou" label={false} />{browser ? "Let it use the browser?" : command ? "Run this command?" : `Use ${toolName(ask.tool)}?`}</h3>
      <By ask={ask} />
      {ask.reason && <p className="dim">{ask.reason}</p>}
      <pre tabIndex={0}>{command ? String(command) : subject(ask.input, cwd) || JSON.stringify(ask.input, null, 2)}</pre>
      <input type="text" className="field" aria-label="Why not" placeholder="If not, say why. The agent reads this"
        value={why} onChange={(e) => setWhy(e.target.value)} />
      {problem}
      <div className="go">
        <Button look="filled" disabled={sending} onClick={() => reply({ allow: true })}>{browser ? "Let it" : "Allow once"}</Button>
        {ask.canAlways && <Button look="edged" disabled={sending} onClick={() => reply({ allow: true, always: true })}>Allow in this session</Button>}
        <Button disabled={sending} onClick={() => reply({ allow: false, message: why })}>Don't allow</Button>
      </div>
    </form>
  );
}

/** An issue to be filed as it would read, or one to be put into another state. */
function IssueChange({ ask, answer }: Props) {
  const [why, setWhy] = useState("");
  const { sending, problem, reply } = useReply(answer);
  const { id, title, body, state } = ask.input as { id?: string; title?: string; body?: string; state?: string };
  const [question, yes, no] = ask.tool === COMMENT ? ["Write this comment?", "Write it", "Don't write"]
    : ask.tool === MOVE ? [`Move this issue to ${state}?`, "Move it", "Don't move"] : ["File this issue?", "File it", "Don't file"];
  return (
    <form className="ask sheet" onSubmit={(e) => { e.preventDefault(); if (why.trim()) reply({ allow: false, message: why }); }}>
      <h3><Mark status="needsYou" label={false} />{question}</h3>
      <By ask={ask} />
      <div className="issue-text" tabIndex={0}>
        <p className="name">{title || id}</p>
        {body?.trim() && <Markdown text={body} />}
      </div>
      {ask.reason && <p className="dim">{ask.reason}</p>}
      <input type="text" className="field" aria-label="Why not" placeholder="If not, say why. The agent reads this"
        value={why} onChange={(e) => setWhy(e.target.value)} />
      {problem}
      <div className="go">
        <Button look="filled" disabled={sending} onClick={() => reply({ allow: true })}>{yes}</Button>
        <Button disabled={sending} onClick={() => reply({ allow: false, message: why })}>{no}</Button>
      </div>
    </form>
  );
}

function About({ ask, answer }: Props) {
  const Card = { plan: PlanCard, budget: BudgetCard, messages: MessagesCard }[ask.about!];
  return <Card ask={ask} {...useReply(answer)} />;
}

export function AskCard(props: Props) {
  if (props.ask.about) return <About {...props} />;
  if ([CREATE, MOVE, COMMENT, PART].includes(props.ask.tool)) return <IssueChange {...props} />;
  return props.ask.tool === "AskUserQuestion" ? <Questions {...props} /> : <Permission {...props} />;
}
