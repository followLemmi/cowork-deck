/** PROTOTYPE (#721), wipe me. Three layouts for a phone over invented machines:
 *  `?v=a`, `b` or `c`, or the switch at the edge. One is chosen, and none of this stays. */
import { useEffect, useState } from "react";
import { createRoot } from "react-dom/client";
import { apply, saved } from "../../../src/next/appearance";
import "../../../src/next/tokens.css";
import "../../../src/next/next.css";
import "./design.css";
import { A } from "./a";
import { B } from "./b";
import { C } from "./c";
import { DECKS } from "./shared";

const ALL = { a: A, b: B, c: C } as const;
type Which = keyof typeof ALL;

// iOS lays the keyboard over the page and moves the page up behind it.
const fit = () => {
  const v = visualViewport!;
  const { style, dataset } = document.documentElement;
  style.setProperty("--h", `${v.height}px`);
  style.setProperty("--top", `${v.offsetTop}px`);
  dataset.keys = innerHeight - v.height > 120 ? "up" : "";
};

function Design() {
  const [v, set] = useState<Which>(() => { const w = new URLSearchParams(location.search).get("v") ?? localStorage.getItem("v"); return w && w in ALL ? (w as Which) : "a"; });
  useEffect(() => { localStorage.setItem("v", v); }, [v]);
  const Now = ALL[v];
  return <div className="phone-app"><Now key={v} /><div className="which" role="group" aria-label="Layout">{(Object.keys(ALL) as Which[]).map((k) => <button key={k} type="button" aria-pressed={k === v} onClick={() => set(k)}>{k.toUpperCase()}</button>)}</div></div>;
}

apply(saved());
visualViewport?.addEventListener("resize", fit);
visualViewport?.addEventListener("scroll", fit);
fit();
for (const { deck } of DECKS) void deck.connect();
createRoot(document.getElementById("root")!).render(<Design />);
