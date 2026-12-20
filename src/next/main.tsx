import { createRoot } from "react-dom/client";
import { App } from "./App";
import { apply, saved } from "./appearance";
import { Deck } from "./deck";
import type { Host } from "./host";
import "./tokens.css";
import "./next.css";

/** In a browser there is no app to connect through. `npm run dev` then shows the
 *  interface over an invented daemon, and a release has none of that in it. */
async function host(): Promise<Host> {
  if (import.meta.env.DEV && !("__TAURI_INTERNALS__" in window)) {
    return (await import("./fake-host")).fakeHost(new URLSearchParams(location.search));
  }
  return (await import("./tauri-host")).tauriHost;
}

async function start(): Promise<void> {
  const deck = new Deck(await host());
  createRoot(document.getElementById("root")!).render(<App deck={deck} />);
  await deck.connect();
}

// Before the first frame, so that a light window does not open with a dark flash.
apply(saved());
void start();
