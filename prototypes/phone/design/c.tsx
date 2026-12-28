/** C: One hand. What needs the person lies nearest the thumb, as cards that are answered
 *  or put behind; everything else is above it, and one field below finds and begins. */
import { useEffect, useRef, useState } from "react";
import { Begin, Glass, Icon, Mark, Question, Round, Row, Sheet, Talk, Title, useAll, useLast, Where, type One } from "./shared";

function Line({ one, open }: { one: One; open: () => void }) {
  return <button type="button" className="now-line" onClick={open}><Mark status={one.s.status} /><span className="cut-2"><b className="cut">{one.s.title}</b><span className="says">{useLast(one)}</span></span></button>;
}

export function C() {
  const all = useAll();
  const [open, setOpen] = useState<string | null>(null);
  const [fresh, setFresh] = useState(false);
  const [sought, seek] = useState("");
  const [later, put] = useState<string[]>([]);
  const page = useRef<HTMLDivElement>(null);
  const one = all.find((o) => o.key === open);
  const wait = all.filter((o) => o.s.status === "needsYou").sort((x, y) => later.indexOf(x.key) - later.indexOf(y.key));
  const working = all.filter((o) => o.s.status === "working"), rest = all.filter((o) => !["working", "needsYou"].includes(o.s.status));
  const found = sought.trim() ? all.filter((o) => `${o.s.title} ${o.s.workspace?.name} ${o.machine}`.toLowerCase().includes(sought.trim().toLowerCase())) : null;
  const top = wait[0];
  const full = all.length > 0;
  // At the thumb's end until the person goes elsewhere, whatever grows meanwhile.
  const touched = useRef(false);
  useEffect(() => {
    touched.current = false;
    const down = () => { if (!touched.current) page.current?.scrollTo(0, page.current.scrollHeight); };
    down();
    const seen = new MutationObserver(down);
    seen.observe(page.current!, { childList: true, subtree: true, characterData: true });
    return () => seen.disconnect();
  }, [full, !!found]);
  return (
    <div className="v-c">
      <div className="p-page up" ref={page} onTouchMove={() => { touched.current = true; }} onWheel={() => { touched.current = true; }}>
        <div className="grow" />
        {found ? <div className="p-list">{found.map((o) => <Row key={o.key} one={o} open={() => setOpen(o.key)} />)}{!found.length && <p className="calm">Nothing is called that.</p>}</div> : <>
          <h2>Earlier</h2><div className="p-list">{[...rest].reverse().map((o) => <Row key={o.key} one={o} open={() => setOpen(o.key)} />)}</div>
          <h2>Working</h2><div className="p-list">{working.map((o) => <Line key={o.key} one={o} open={() => setOpen(o.key)} />)}</div>
          {top ? <section className="pile" data-more={Math.min(2, wait.length - 1)}>
            <div className="wants" key={top.key}>
              <button type="button" className="wants-head" onClick={() => setOpen(top.key)}><b>{top.s.title}</b><Where one={top} /></button>
              <Question one={top} />
              {wait.length > 1 && <button type="button" className="later" onClick={() => put([...later.filter((k) => k !== top.key), top.key])}>Later · {wait.length - 1} more</button>}
            </div>
          </section> : <p className="calm">Nothing waits for you.</p>}
        </>}
      </div>
      <nav className="one-bar">
        <Glass className="seek"><Icon name="search" /><input type="text" inputMode="search" aria-label="Find a session" placeholder="Find a session" value={sought} onChange={(e) => seek(e.target.value)} />{sought && <button type="button" aria-label="Clear" onClick={() => seek("")}><Icon name="close" /></button>}</Glass>
        <Round icon="plus" name="New" className="big" onClick={() => setFresh(true)} />
      </nav>
      {one && <Sheet key={one.key} close={() => setOpen(null)} title={<><Mark status={one.s.status} /><Title one={one} /></>}><Talk one={one} /></Sheet>}
      {fresh && <Sheet close={() => setFresh(false)} title={<b>New</b>}><Begin opened={(k) => { setFresh(false); setOpen(k); }} /></Sheet>}
    </div>
  );
}
