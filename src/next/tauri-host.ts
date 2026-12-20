/** The connection as the app makes it. The other half is `src-tauri/src/next.rs`. */
import { Channel, invoke } from "@tauri-apps/api/core";
import { openUrl } from "@tauri-apps/plugin-opener";
import type { Core, Heard, Host } from "./host";

export const tauriHost: Host = {
  attach(heard) {
    const channel = new Channel<Heard>();
    channel.onmessage = heard;
    return invoke<Core>("deck_attach", { heard: channel });
  },
  call(method, params = {}) {
    return invoke("deck_call", { method, params });
  },
  open(url) {
    // The browser comes to the front, or there is none to say it in.
    openUrl(url).catch((why) => console.warn("could not open", url, why));
  },
};
