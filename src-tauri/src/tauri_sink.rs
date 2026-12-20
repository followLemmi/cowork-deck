//! The only file that emits.
//!
//! Two halves. The first is how the core's events reach today's windows: an
//! app-wide emit, under the names the frontend has always listened for. The
//! second is what the shell says to its own windows, which the core knows
//! nothing about: a daemon has no tray and no window to lose.
//!
//! An emit that fails is dropped. It fails when there is no webview left to
//! tell, and there is nothing to do about that but carry on.

use cowork_core::events::{
    names, EventSink, ExitPayload, FirePayload, OwnerPayload, RunsChanged, StatePayload, TasksChanged,
};
use cowork_core::memory::ModelDownload;
use cowork_core::pty::LiveWork;
use cowork_core::sync::job::SyncState;
use crate::windows;
use serde::Serialize;
use tauri::{AppHandle, Emitter, Runtime};

pub struct TauriSink(AppHandle);

impl TauriSink {
    pub fn new(app: AppHandle) -> TauriSink {
        TauriSink(app)
    }

    fn all<P: Serialize + Clone>(&self, name: &str, payload: P) {
        let _ = self.0.emit(name, payload);
    }
}

impl EventSink for TauriSink {
    fn session_state(&self, e: StatePayload) { self.all(names::SESSION_STATE, e) }
    fn session_exit(&self, e: ExitPayload) { self.all(names::SESSION_EXIT, e) }
    fn session_owner(&self, e: OwnerPayload) { self.all(names::SESSION_OWNER, e) }
    fn usage_changed(&self) { self.all(names::USAGE_CHANGED, ()) }
    fn tasks_changed(&self, e: TasksChanged) { self.all(names::TASKS_CHANGED, e) }
    fn runs_changed(&self, e: RunsChanged) { self.all(names::RUNS_CHANGED, e) }
    fn schedule_fire(&self, e: FirePayload) { self.all(names::SCHEDULE_FIRE, e) }
    fn schedule_broken(&self, why: String) { self.all(names::SCHEDULE_BROKEN, why) }
    fn memory_changed(&self) { self.all(names::MEMORY_CHANGED, ()) }
    fn memory_model(&self, e: ModelDownload) { self.all(names::MEMORY_MODEL, e) }
    fn sync_state(&self, e: SyncState) { self.all(names::SYNC_STATE, e) }
    fn workspaces_changed(&self) { self.all(names::WORKSPACES_CHANGED, ()) }
    fn quit_blocked(&self, work: Vec<LiveWork>) { self.all(names::QUIT_BLOCKED, work) }
}

/* --- What the shell tells its own windows --------------------------------- */

/// What `window://gone` carries: the window that has just been destroyed.
///
/// The main window keeps a picture of what every other window holds, and draws a
/// detached workspace's row and its sessions from it. Nothing told it when a
/// window went away, so that picture outlived the window: the row stayed marked
/// as being elsewhere, could not be selected, and clicking it emitted into a
/// label nothing answers to — a workspace that had been brought back was
/// unreachable until the app restarted.
#[derive(Clone, Serialize)]
struct WindowGonePayload {
    label: String,
}

pub fn window_gone<R: Runtime>(app: &AppHandle<R>, label: &str) {
    let _ = app.emit("window://gone", WindowGonePayload { label: label.to_string() });
}

/// Ask the deck for a fresh report for the tray panel.
#[cfg(not(target_os = "linux"))]
pub fn tray_ask<R: Runtime>(app: &AppHandle<R>) {
    let _ = app.emit_to(windows::MAIN, "tray://ask", ());
}

/// What a click on a row is reported as. The menu's half of the routing — the
/// panel window emits `tray://action` for itself, in the webview.
#[cfg(target_os = "linux")]
#[derive(Clone, Serialize)]
struct TrayAction {
    action: String,
}

/// Hand the deck a row somebody chose in the tray menu.
#[cfg(target_os = "linux")]
pub fn tray_action<R: Runtime>(app: &AppHandle<R>, action: &str) {
    let _ = app.emit_to(windows::MAIN, "tray://action", TrayAction { action: action.to_string() });
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    /// `emit` in one file is what keeps the core able to speak to something other
    /// than a webview, and nothing in the compiler says so: the handle is one
    /// `use` away in any module. Scans the directory rather than a list of names,
    /// so a file added later is covered without anybody remembering to add it.
    #[test]
    fn only_the_sink_emits() {
        fn walk(dir: &Path, found: &mut Vec<String>) {
            for entry in std::fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    walk(&path, found);
                } else if path.extension().is_some_and(|e| e == "rs")
                    && path.file_name().is_some_and(|n| n != "tauri_sink.rs")
                {
                    let src = std::fs::read_to_string(&path).unwrap();
                    for (i, line) in src.lines().enumerate() {
                        let code = line.trim_start();
                        if !code.starts_with("//")
                            && [".emit(", ".emit_to(", ".emit_filter(", "Emitter"].iter().any(|p| code.contains(p))
                        {
                            found.push(format!("{}:{} — {code}", path.display(), i + 1));
                        }
                    }
                }
            }
        }
        let mut found = Vec::new();
        walk(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut found);
        assert!(
            found.is_empty(),
            "these emit to a webview directly: {found:#?}. The core reports through \
             `EventSink`; what is the shell's own goes in `tauri_sink`.",
        );
    }
}
