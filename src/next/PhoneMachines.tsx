/** The machines a phone is paired with, and pairing another. A phone has no machine of
 *  its own, so what it lists is kept on it (ADR-0034). */
import { useState, useSyncExternalStore } from "react";
import { messageOf, type PhoneSide } from "./host";
import { Button } from "./parts";

/** `ticket`: the code the page was opened with, from the picture on a machine. */
export function PhoneMachines({ phone, ticket, choose, paired }: { phone: PhoneSide; ticket?: string; choose?: (machine: string) => void; paired?: () => void }) {
  const machines = useSyncExternalStore(phone.watch, phone.machines);
  const [code, setCode] = useState("");
  const [given, setGiven] = useState(ticket ?? "");
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const [sure, setSure] = useState<string | null>(null);
  const act = (what: () => Promise<unknown>) => {
    setBusy(true);
    setProblem(null);
    return what().catch((why) => {
      setProblem(messageOf(why));
      // It is good once, and not for long.
      setGiven("");
    }).finally(() => setBusy(false));
  };
  const pair = (ticket: string) => void act(async () => { await phone.pair(ticket); setCode(""); paired?.(); });
  return (
    <div className="machines">
      {problem && <p className="bad" role="alert">{problem}</p>}
      {machines.length > 0 && (
        <section aria-label="Paired">
          <ul className="list">
            {machines.map((m) => (
              <li key={m.id}>
                <span className="name">{m.name}</span>
                <span className="dim">since {new Date(m.pairedMs).toLocaleDateString(undefined, { day: "numeric", month: "short" })}</span>
                {sure === m.id ? <Button look="edged" className="danger" disabled={busy} onClick={() => void act(() => phone.forget(m.id))}>Forget it on this phone</Button> : <>
                  {choose && <Button look="edged" onClick={() => choose(m.id)}>Show</Button>}
                  <Button look="edged" onClick={() => setSure(m.id)}>Forget</Button>
                </>}
              </li>
            ))}
          </ul>
        </section>
      )}
      <section aria-label="Pair">
        {given ? <>
          <p>This phone will be able to do on the computer all that you can there: talk to agents, run commands, read and change files.</p>
          <Button look="filled" disabled={busy} onClick={() => pair(given)}>{busy ? "Pairing" : "Pair with the computer"}</Button>
        </> : (
          <form className="pair" onSubmit={(e) => { e.preventDefault(); pair(code); }}>
            <label htmlFor="ticket">{machines.length ? "Pair one more. " : ""}On the computer, open Machines and press “Pair a phone”. Paste here the code from there.</label>
            <div className="row-of">
              <input id="ticket" className="mono" spellCheck={false} autoComplete="off" autoCapitalize="off" autoCorrect="off" placeholder="Code" value={code} onChange={(e) => setCode(e.target.value)} />
              <Button look="filled" type="submit" disabled={busy || !code.trim()}>{busy ? "Pairing" : "Pair"}</Button>
            </div>
          </form>
        )}
      </section>
    </div>
  );
}
