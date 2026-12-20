//! The single-instance guard as the app applies it. The claim itself, and why it
//! is a lock in the config directory, is `cowork_core::instance`.
//!
//! # Where this runs
//!
//! As a Tauri plugin rather than in `setup`. Plugins are initialised in
//! `Builder::build`, and the windows declared in `tauri.conf.json` are created
//! later, when the event loop reports ready — `RuntimeRunEvent::Ready`, in
//! `tauri::app`. So a second launch that exits from here never puts a window on
//! screen, and never reaches `run_journal::sweep_and_compact`, which would
//! otherwise close the *live* instance's open runs on its way past.

use crate::windows;
use cowork_core::instance::{self, Held};
use tauri::{AppHandle, Manager, Runtime};

/// The main window, because it is the one that stands for the app. `unminimize`
/// first, because a window in the dock is shown and focused without ever coming
/// back out on its own.
fn come_forward<R: Runtime>(app: &AppHandle<R>) {
    let Some(win) = app.get_webview_window(windows::MAIN) else { return };
    let _ = win.unminimize();
    let _ = win.show();
    let _ = win.set_focus();
}

/// The guard, as the first plugin the app registers.
///
/// **It fails open**: see `instance::hold`.
pub fn plugin() -> tauri::plugin::TauriPlugin<tauri::Wry> {
    tauri::plugin::Builder::new("single-instance")
        .setup(|app, _api| {
            let Ok(dir) = app.path().app_config_dir() else {
                eprintln!("warning: no config directory, so nothing stops a second instance");
                return Ok(());
            };
            match instance::hold(&dir) {
                Ok(Held::Ours) => {
                    let app = app.clone();
                    instance::on_focus(move || come_forward(&app));
                }
                Ok(Held::Theirs) => {
                    let who = instance::ask_to_focus(&dir).map(|pid| format!(" (pid {pid})")).unwrap_or_default();
                    eprintln!(
                        "cowork-deck is already running for {}{who}; \
                         asking that window to come forward instead of starting a second app.",
                        dir.display()
                    );
                    // Nothing has been built yet — no window, no journal, no
                    // sync loop — so there is nothing to unwind, and the lock
                    // this process never took is not its to release.
                    std::process::exit(0);
                }
                Err(e) => {
                    eprintln!("warning: could not claim {} ({e}); starting anyway", dir.display());
                }
            }
            Ok(())
        })
        .build()
}
