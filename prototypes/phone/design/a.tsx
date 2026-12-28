/** A: Tabs. The way iOS does it. Two places and a "+" in a bar of glass that gets out of
 *  the way as one reads; a session comes in from the right and is swiped back. */
import { useRef, useState } from "react";
import { Begin, Glass, Icon, Question, Round, Row, Sheet, Talk, Title, useAll, useDrag, Where, Mark, DECKS, type One } from "./shared";

function Pushed({ one, close }: { one: One; close: () => void }) {
  const el = useRef<HTMLDivElement>(null);
  const drag = useDrag(el, "x", close);
  return (
    <div className="pushed" ref={el}>
      <i className="edge" onPointerDown={drag} />
      <div className="top-bar"><Round icon="left" name="Back" onClick={close} /><Glass className="title-pill"><Mark status={one.s.status} /><Title one={one} /></Glass></div>
      <Talk one={one} />
    </div>
  );
}

export function A() {
  const all = useAll();
  const [tab, setTab] = useState<"now" | "all">("now");
  const [open, setOpen] = useState<string | null>(null);
  const [fresh, setFresh] = useState(false);
  const [on, setOn] = useState<string | null>(null);
  const [small, setSmall] = useState(false);
  const last = useRef(0);
  const one = all.find((o) => o.key === open);
  const wait = all.filter((o) => o.s.status === "needsYou");
  const some = (st: string[]) => all.filter((o) => st.includes(o.s.status));
  const row = (o: One) => <Row key={o.key} one={o} open={() => setOpen(o.key)} />;
  const shown = all.filter((o) => !on || o.machine === on);
  const groups = [...new Set(shown.map((o) => `${o.machine} · ${o.s.workspace?.name ?? "No project"}`))];
  return (
    <div className="v-a">
      <div className="p-page" key={tab} onScroll={(e) => {
        const t = e.currentTarget.scrollTop;
        if (Math.abs(t - last.current) > 8) { setSmall(t > last.current && t > 40); last.current = t; }
      }}>
        {tab === "now" ? <>
          <h1>Now</h1>
          {wait.map((o) => <section key={o.key} className="wants"><button type="button" className="wants-head" onClick={() => setOpen(o.key)}><b>{o.s.title}</b><Where one={o} /></button><Question one={o} /></section>)}
          {!wait.length && <p className="calm">Nothing waits for you.</p>}
          {([["Working", ["working"]], ["Finished", ["finished", "inReview", "failed"]]] as const).map(([name, st]) => some([...st]).length > 0 && <section key={name}><h2>{name}</h2><div className="p-list">{some([...st]).map(row)}</div></section>)}
        </> : <>
          <h1>Sessions</h1>
          <div className="chips-row">{[null, ...DECKS.map((d) => d.name)].map((m) => <button key={m ?? ""} type="button" className="p-chip" aria-pressed={on === m} onClick={() => setOn(m)}>{m ?? "All machines"}</button>)}</div>
          {groups.map((g) => <section key={g}><h2>{g}</h2><div className="p-list">{shown.filter((o) => `${o.machine} · ${o.s.workspace?.name ?? "No project"}` === g).map(row)}</div></section>)}
        </>}
      </div>
      <nav className={`tab-bar ${small ? "small" : ""}`}>
        <Glass className="tabs"><i className="thumb-on" style={{ transform: `translateX(${tab === "now" ? 0 : 100}%)` }} />
          <button type="button" aria-pressed={tab === "now"} onClick={() => setTab("now")}><Icon name="overview" /><span>Now</span>{wait.length > 0 && <em>{wait.length}</em>}</button>
          <button type="button" aria-pressed={tab === "all"} onClick={() => setTab("all")}><Icon name="bubble" /><span>Sessions</span></button>
        </Glass>
        <Round icon="plus" name="New" className="big" onClick={() => setFresh(true)} />
      </nav>
      {one && <Pushed key={one.key} one={one} close={() => setOpen(null)} />}
      {fresh && <Sheet close={() => setFresh(false)} title={<b>New</b>}><Begin opened={(k) => { setFresh(false); setOpen(k); }} /></Sheet>}
    </div>
  );
}
