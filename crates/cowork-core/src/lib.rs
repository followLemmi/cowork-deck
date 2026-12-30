//! The deck without its window: sessions, tasks, GitHub, schedules, memory and
//! the files they live in.
//!
//! Two programs are built on this crate. The app in `src-tauri` puts windows over
//! it, and `cowork-deckd` serves the same [`core::Core`] to clients, on a machine
//! that may have no display. So nothing here may depend on Tauri or on
//! a window system, and the manifest is what enforces that.
//!
//! The helper a session is given, `cowork_report`, lives here too, because a session
//! needs it wherever it runs.

pub mod activity;
pub mod appimage;
pub mod boot;
#[cfg(unix)]
pub mod browser;
#[cfg(unix)]
pub mod conversation;
pub mod core;
#[cfg(unix)]
pub mod daemon;
pub mod events;
pub mod gh;
pub mod gh_pr;
pub mod hearing;
pub mod helpers;
pub mod hooks;
pub mod hub;
pub mod instance;
pub mod jira;
pub mod keep;
pub mod listener;
pub mod lists;
pub mod memory;
pub mod model;
pub mod moved;
pub mod ownership;
#[cfg(unix)]
pub mod peer;
pub mod ports;
pub mod procs;
pub mod pty;
pub mod run_journal;
pub mod runs;
pub mod scheduler;
pub mod servers;
pub mod store;
pub mod sync;
pub mod tasks;
#[cfg(unix)]
mod tty;
#[cfg(unix)]
pub mod update;
pub mod usage;
pub mod which;
pub mod wire;
#[cfg(unix)]
pub mod work;

/// The app's own description of itself: the one place its release and its identifier
/// are written down.
fn about() -> &'static serde_json::Value {
    static ABOUT: std::sync::OnceLock<serde_json::Value> = std::sync::OnceLock::new();
    ABOUT.get_or_init(|| {
        serde_json::from_str(include_str!("../../../src-tauri/tauri.conf.json")).expect("tauri.conf.json is JSON")
    })
}

/// The release this was built from.
pub fn version() -> &'static str {
    about()["version"].as_str().expect("tauri.conf.json has a version")
}

/// Where the app keeps everything, worked out as Tauri works it out, for a program
/// that has no Tauri to ask. `None` without a home directory.
pub fn config_dir() -> Option<std::path::PathBuf> {
    own_dir("XDG_CONFIG_HOME", ".config")
}

/// Where the window's web engine keeps what it stores. On macOS that is the same folder.
pub fn data_dir() -> Option<std::path::PathBuf> {
    own_dir("XDG_DATA_HOME", ".local/share")
}

fn own_dir(named: &str, usual: &str) -> Option<std::path::PathBuf> {
    let set = |name: &str| std::env::var_os(name).map(std::path::PathBuf::from).filter(|p| p.is_absolute());
    let base = if cfg!(target_os = "macos") {
        set("HOME")?.join("Library/Application Support")
    } else {
        set(named).or_else(|| Some(set("HOME")?.join(usual)))?
    };
    Some(base.join(about()["identifier"].as_str().expect("tauri.conf.json has an identifier")))
}
