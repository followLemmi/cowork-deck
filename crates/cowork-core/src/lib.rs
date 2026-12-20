//! The deck without its window: sessions, tasks, GitHub, schedules, memory and
//! the files they live in.
//!
//! Two programs are built on this crate. The app in `src-tauri` puts windows over
//! it, and `cowork-deckd` (#299) will serve the same [`core::Core`] to clients on
//! a machine that may have no display. So nothing here may depend on Tauri or on
//! a window system, and the manifest is what enforces that.
//!
//! The two command-line helpers a session is given, `cowork_report` and
//! `cowork_task`, live here too, because a session needs them wherever it runs.

pub mod activity;
pub mod core;
pub mod events;
pub mod gh;
pub mod gh_pr;
pub mod helpers;
pub mod hooks;
pub mod instance;
pub mod listener;
pub mod memory;
pub mod model;
pub mod ownership;
pub mod pty;
pub mod reachable;
pub mod resume_ids;
pub mod run_journal;
pub mod runs;
pub mod scheduler;
pub mod session_cwd;
pub mod store;
pub mod sync;
pub mod tasks;
pub mod transcripts;
pub mod usage;
pub mod which;
pub mod wire;
