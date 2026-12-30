import { createRoot } from "react-dom/client";
import { apply, saved } from "./appearance";
import type { Host } from "./host";
import { Root } from "./Root";
import "./tokens.css";
import "./next.css";
import "./phone.css";

/** In a browser there is no app to connect through. `npm run dev` then shows the
 *  interface over an invented daemon, and a release has none of that in it. */
async function hosts(): Promise<(machine: string | null) => Host> {
  if (import.meta.env.DEV && !("__TAURI_INTERNALS__" in window)) {
    const { fakeHost } = await import("./fake-host");
    const ask = new URLSearchParams(location.search);
    return (machine) => fakeHost(ask, machine);
  }
  return (await import("./tauri-host")).tauriHost;
}

async function start(): Promise<void> {
  createRoot(document.getElementById("root")!).render(<Root hostFor={await hosts()} />);
}

// Before the first frame, so that a light window does not open with a dark flash.
apply(saved());
void start();
