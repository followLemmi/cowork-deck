/** B: Pages. The way Safari does it. A session is a page and the whole screen; a swipe
 *  goes to the next one, and all of them are seen at once from the bar below. */
import { useEffect, useRef, useState } from "react";
import { Begin, Glass, Icon, Round, Sheet, Talk, useAll, useLast, Where, Mark, type One } from "./shared";

function Card({ one, open, here }: { one: One; open: () => void; here: boolean }) {
  return (
    <button type="button" className={`page-card is-${one.s.status}`} aria-current={here || undefined} onClick={open}>
      <span className="card-head"><Mark status={one.s.status} /><b>{one.s.title}</b></span>
      <span className="card-text">{useLast(one)}</span>
      <Where one={one} />
    </button>
  );
}

export function B() {
  const all = useAll();
  // The order of when it was opened, so that nothing moves under the finger.
  const order = useRef<string[]>([]);
  for (const o of all) if (!order.current.includes(o.key)) order.current.push(o.key);
  const pages = order.current.map((k) => all.find((o) => o.key === k)).filter((o): o is One => !!o);
  const [at, setAt] = useState(0);
  const [seeing, see] = useState(false);
  const [fresh, setFresh] = useState(false);
  const [next, goNext] = useState<string | null>(null);
  const strip = useRef<HTMLDivElement>(null);
  const to = (i: number, smooth = true) => strip.current?.scrollTo({ left: i * strip.current.clientWidth, behavior: smooth ? "smooth" : "instant" });
  useEffect(() => {
    const i = next ? pages.findIndex((p) => p.key === next) : -1;
    if (i >= 0) { goNext(null); to(i, false); setAt(i); }
  });
  const one = pages[Math.min(at, pages.length - 1)];
  const wait = pages.filter((p) => p.s.status === "needsYou");
  const swipe = useRef<{ x: number; y: number } | null>(null);
  if (!one) return null;
  const nextWaiting = wait.find((w) => w.key !== one.key);
  return (
    <div className={`v-b ${seeing ? "seeing" : ""}`}>
      <div className="strip" ref={strip} onScroll={(e) => setAt(Math.round(e.currentTarget.scrollLeft / e.currentTarget.clientWidth))}>
        {pages.map((p, i) => <div className="one-page" key={p.key}>{Math.abs(i - at) <= 1 && <Talk one={p} pad={<header className="page-name"><h1>{p.s.title}</h1><Where one={p} /></header>} />}</div>)}
      </div>
      <nav className="page-bar">
        <Round icon="board" name="All sessions" onClick={() => see(true)} />
        <Glass className="address" onPointerDown={(e) => { swipe.current = { x: e.clientX, y: e.clientY }; }} onPointerUp={(e) => {
          const from = swipe.current; if (!from) return;
          const dx = e.clientX - from.x, dy = e.clientY - from.y;
          if (dy < -30) see(true); else if (Math.abs(dx) > 30) to(Math.max(0, Math.min(pages.length - 1, at + (dx < 0 ? 1 : -1)))); else see(true);
        }}><Mark status={one.s.status} /><b className="cut" key={one.key}>{one.s.title}</b><span className="dim">{at + 1}/{pages.length}</span></Glass>
        {nextWaiting ? <Glass className="round-one wants-you"><button type="button" aria-label={`${wait.length} need you`} onClick={() => to(pages.indexOf(nextWaiting))}>{wait.length}</button></Glass> : <Round icon="plus" name="New" onClick={() => setFresh(true)} />}
      </nav>
      {seeing && <div className="all-pages">
        <div className="p-page"><h1>{pages.length} sessions</h1><div className="page-grid">{all.map((o) => <Card key={o.key} one={o} here={o.key === one.key} open={() => { see(false); goNext(o.key); }} />)}</div></div>
        <nav className="page-bar"><Round icon="plus" name="New" className="big" onClick={() => setFresh(true)} /><span /><Glass className="done"><button type="button" onClick={() => see(false)}>Done</button></Glass></nav>
      </div>}
      {fresh && <Sheet close={() => setFresh(false)} title={<b>New</b>}><Begin opened={(k) => { setFresh(false); see(false); goNext(k); }} /></Sheet>}
      <Icon name="tick" />
    </div>
  );
}
