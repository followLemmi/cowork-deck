/** The connection as the app makes it. The other half is `src-tauri/src/next.rs`. */
import { Channel, invoke } from "@tauri-apps/api/core";
import { openUrl } from "@tauri-apps/plugin-opener";
import type { Core, Heard, Host } from "./host";

/** To the daemon of `machine`, by its id, or of this machine. */
export function tauriHost(machine: string | null): Host {
  return {
    update: machine ? undefined : { check: () => invoke("deck_update"), install: () => invoke("deck_install") },
    mockup: "mockup://localhost/",
    attach(heard) {
      const channel = new Channel<Heard>();
      channel.onmessage = heard;
      return invoke<Core>("deck_attach", { machine, heard: channel });
    },
    call(method, params = {}) {
      return invoke("deck_call", { machine, method, params });
    },
    forward(port) {
      return invoke<number>("deck_forward", { machine, port });
    },
    unforward(port) {
      return invoke<void>("deck_unforward", { machine, port });
    },
    editors() {
      return invoke("deck_editors");
    },
    edit(editor, folder, path, line) {
      return invoke<void>("deck_edit", { editor, folder, path, line });
    },
    zoom(by) {
      invoke("deck_zoom", { by }).catch((why) => console.warn("could not zoom", why));
    },
    badge(count) {
      // Some desktops have no place for a number, and that is no reason to say so each time.
      invoke("deck_badge", { count }).catch(() => {});
    },
    notify(title, body) {
      return invoke<boolean>("deck_notify", { title, body }).catch(() => false);
    },
    open(url) {
      // The browser comes to the front, or there is none to say it in.
      openUrl(url).catch((why) => console.warn("could not open", url, why));
    },
  };
}
