/** The connection as the app makes it. The other half is `src-tauri/src/next.rs`. */
import { Channel, invoke } from "@tauri-apps/api/core";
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
};
