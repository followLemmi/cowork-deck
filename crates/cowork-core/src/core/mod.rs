//! Everything the deck does that is not a window.
//!
//! [`Core`] can be built and driven with no Tauri in sight, which is what lets a
//! test reach it and what will let `cowork-deckd` serve it (ADR-0019, #299). It
//! tells the outside world things through [`Events`] and is told things by method
//! calls. A `#[tauri::command]` unwraps its state and makes one such call.
//!
//! This crate does not depend on Tauri, so the compiler holds that.

pub mod auth;
pub mod files;
pub mod github;
pub mod launch;
mod limits;
pub mod platform;
pub mod projects;
pub mod schedule;
pub mod sessions;
pub mod tracker;
pub mod transcript;
pub mod vault;
mod workspaces;
pub mod worktrees;

use crate::events::Events;
use crate::pty::PtyManager;
use crate::store::Store;
use auth::AuthOutcome;
use std::path::PathBuf;
use std::sync::Mutex;

pub struct Core {
    /// Whoever is watching. The core says what happened and never how it is
    /// carried — see `events`.
    pub events: Events,
    store: Mutex<Store>,
    pub pty: PtyManager,
    pub listener_port: u16,
    pub reporter_path: String,
    /// Absolute path to the `cowork_task` sidecar, handed to sessions via
    /// COWORK_TASK_BIN.
    pub task_bin_path: String,
    /// Signalled once by the frontend (`scheduler_ready`) after it attaches its
    /// `schedule://fire` listener, so the scheduler's first (catch-up) tick is
    /// not emitted into the void.
    pub scheduler_ready: std::sync::Arc<tokio::sync::Notify>,
    /// Live directory watchers for configured tracker roots. Rebuilt via
    /// `tasks_watch_sync` whenever the workspace set or its config changes.
    pub watchers: std::sync::Arc<crate::tasks::watch::TaskWatchers>,
    /// In-memory account tokens, keyed by (host, login). See `workspace_token`.
    gh_tokens: Mutex<std::collections::HashMap<(String, String), String>>,
    /// Who the workspaces bound to nobody are reached as, by id. As long-lived as
    /// `gh_repos`, and cleared with it.
    gh_accounts: Mutex<std::collections::HashMap<String, crate::model::WorkspaceGithub>>,
    /// Per-workspace repository facts: `owner/name` and the default branch, as
    /// `gh` resolved them from the workspace's folder. Resolved once per
    /// workspace per app run — the same lifetime and the same "in memory only,
    /// never persisted" rule as `gh_tokens` beside it — and cleared whenever a
    /// workspace is saved, since its folder may now be a different repository.
    gh_repos: Mutex<std::collections::HashMap<String, crate::tasks::gh_issues::RepoFacts>>,
    /// Identity environments resolved ahead of a launch, keyed by workspace id.
    /// Filled by `prepare_workspace` off the main thread and read by
    /// `start_session`, which must stay synchronous — see `session_auth` and the
    /// note at the top of `commands.rs`. Same lifetime and the same "in memory only,
    /// never persisted" rule as `gh_tokens`, whose token these entries carry;
    /// cleared whenever a workspace is saved, since the binding may have changed.
    session_envs: Mutex<std::collections::HashMap<String, AuthOutcome>>,
    /// Live shell ids, for the cap in `start_shell_session`. Pruned against the
    /// PTY manager on every open rather than maintained by every close: a set
    /// that had to be kept in step from three call sites is a set that goes
    /// stale, and the manager already knows the truth.
    shells: Mutex<std::collections::HashSet<String>>,
    /// The open-issue count each GitHub workspace's board last saw, for the
    /// sidebar badge. Written by `tasks_list`, read by `tasks_open_counts`, never
    /// a network call. A workspace whose board has not been opened this run is
    /// absent, and `WorkspacesPanel` already draws nothing for that.
    issue_open_counts: Mutex<std::collections::HashMap<String, usize>>,
    /// Which window may write to which session. Claimed where a session is
    /// spawned, cleared where one closes and where a window is destroyed, and
    /// checked before every write and resize. See `ownership::SessionOwners`
    /// for why the frontend cannot be the layer that decides this.
    pub session_owners: crate::ownership::SessionOwners,
    /// Whether the reported source of usage limits may be asked. Shared with the
    /// Claude provider inside `usage`, so `save_ui_state` can flip it without
    /// rebuilding the registry. See `UiState::usage_reported`.
    pub usage_reported: std::sync::Arc<std::sync::atomic::AtomicBool>,
    /// What each connected AI has left, with a TTL cache in front of it. An
    /// `Arc` because `usage_snapshot` hands it to a blocking task: the providers
    /// spawn subprocesses, and none of that may happen on the runtime's own
    /// threads.
    pub usage: std::sync::Arc<crate::usage::registry::Registry>,
    /// The Jira accounts connected on this machine.
    pub jira: crate::jira::Accounts,
    /// Issues the person gathered by hand.
    pub lists: crate::lists::Lists,
    /// What this machine shares with the person's others.
    vault: vault::Vault,
}

/// What the machine around the core decides, and the core only passes on to the
/// sessions it starts.
pub struct Host {
    /// Where the status listener answers, or 0 when it could not bind.
    pub listener_port: u16,
    pub reporter_path: String,
    pub task_bin_path: String,
}

impl Core {
    /// A core over the config directory `dir`, reporting to `events`.
    ///
    /// Starts nothing: no thread, no process, no listener. Whoever builds it
    /// decides what runs.
    pub fn new(dir: PathBuf, events: Events, host: Host) -> Core {
        // Not the system's own in a test, which is to leave nothing behind in it.
        #[cfg(not(test))]
        let keychain = Box::new(crate::jira::keep::System);
        #[cfg(test)]
        let keychain = Box::new(crate::jira::tests::Pocket::default());
        let jira = crate::jira::Accounts::open(&dir, keychain);
        let lists = crate::lists::Lists::open(&dir);
        let store = Store::new(dir);
        // One flag, held here and by the Claude provider inside the registry, so
        // a settings change reaches the provider without rebuilding it.
        let usage_reported = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(
            store.ui_state().usage_reported,
        ));
        Core {
            events,
            store: Mutex::new(store),
            pty: PtyManager::new(),
            listener_port: host.listener_port,
            reporter_path: host.reporter_path,
            task_bin_path: host.task_bin_path,
            scheduler_ready: Default::default(),
            watchers: std::sync::Arc::new(crate::tasks::watch::TaskWatchers::new()),
            gh_tokens: Default::default(),
            gh_accounts: Default::default(),
            gh_repos: Default::default(),
            session_envs: Default::default(),
            shells: Default::default(),
            issue_open_counts: Default::default(),
            session_owners: Default::default(),
            usage: std::sync::Arc::new(crate::usage::registry(usage_reported.clone())),
            usage_reported,
            jira,
            lists,
            vault: Default::default(),
        }
    }
}


/// Take one of `Core`'s locks, poisoned or not.
///
/// A poisoned mutex is one whose holder panicked while holding it. `lock()` then
/// returns `Err` **forever**, so `lock().unwrap()` converts a single panic inside
/// one command into a panic in every later command touching the same lock: the
/// app is dead from the first fault rather than degraded by it. The store lock is
/// the worst of them, because nearly every command takes it — a panic anywhere
/// under `save_workspace` and the deck stops answering, including the commands
/// that would let a person save their work and leave.
///
/// `PoisonError::into_inner` takes the guard anyway, and that is sound for these
/// six specifically. None of them guards an invariant-carrying structure that can
/// be observed mid-update: `Store` is a handle to a directory, re-reading and
/// atomically rewriting whole JSON files (see `store.rs`), and the five caches
/// beside it are maps whose worst reachable state is a stale or missing entry —
/// each one already has a miss path, because each is empty on launch. A torn
/// write is not observable through any of them, so carrying on with the data as
/// it stands is strictly better than refusing to serve it.
///
/// Three styles used to coexist for the store lock alone: `unwrap()` in nineteen
/// places, `map_err(|_| "store lock")` in six, `if let Ok` in four. The same fault
/// was therefore fatal, an error message, or silence depending on which command
/// met it first (#463).
fn taken<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// The six locks, each reached by a method that cannot panic. The fields are
/// private, so outside this module there is no other way in.
impl Core {
    /// The store: workspaces, skills, layouts, the journal, `ui_state`.
    pub fn store(&self) -> std::sync::MutexGuard<'_, Store> { taken(&self.store) }

    /// Account tokens, in memory only. See `workspace_token`.
    pub fn gh_tokens(&self) -> std::sync::MutexGuard<'_, std::collections::HashMap<(String, String), String>> {
        taken(&self.gh_tokens)
    }

    pub(crate) fn gh_accounts(&self) -> std::sync::MutexGuard<'_, std::collections::HashMap<String, crate::model::WorkspaceGithub>> {
        taken(&self.gh_accounts)
    }

    /// Per-workspace repository facts, as `gh` resolved them.
    pub fn gh_repos(&self) -> std::sync::MutexGuard<'_, std::collections::HashMap<String, crate::tasks::gh_issues::RepoFacts>> {
        taken(&self.gh_repos)
    }

    /// Identity environments resolved ahead of a launch. See `session_auth`.
    pub fn session_envs(&self) -> std::sync::MutexGuard<'_, std::collections::HashMap<String, AuthOutcome>> {
        taken(&self.session_envs)
    }

    /// Live shell ids, for the cap in `start_shell_session`.
    pub fn shells(&self) -> std::sync::MutexGuard<'_, std::collections::HashSet<String>> {
        taken(&self.shells)
    }

    /// The open-issue count each GitHub workspace's board last saw.
    pub fn issue_open_counts(&self) -> std::sync::MutexGuard<'_, std::collections::HashMap<String, usize>> {
        taken(&self.issue_open_counts)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::events::recording::Recorder;
    use std::path::Path;
    use std::sync::Arc;

    /// A core over an empty directory, and what it has been heard to say. The
    /// directory goes when the guard does.
    pub(crate) fn bare() -> (Core, Arc<Recorder>, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let heard = Arc::new(Recorder::default());
        let host = Host { listener_port: 0, reporter_path: String::new(), task_bin_path: String::new() };
        (Core::new(dir.path().to_path_buf(), heard.clone(), host), heard, dir)
    }

    /// Every source file under `core/`, as (name, contents).
    fn sources() -> Vec<(String, String)> {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/core");
        std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().path())
            .map(|p| (p.display().to_string(), std::fs::read_to_string(&p).unwrap()))
            .collect()
    }

    /// Lines of code that contain `pattern`, with comments and tests left out.
    fn lines_with(pattern: &str) -> Vec<String> {
        let mut found = Vec::new();
        for (name, src) in sources() {
            let src = src.split("#[cfg(test)]\nmod tests {").next().unwrap_or_default();
            for (i, line) in src.lines().enumerate() {
                let code = line.trim_start();
                if !code.starts_with("//") && code.contains(pattern) {
                    found.push(format!("{name}:{} — {code}", i + 1));
                }
            }
        }
        found
    }

    // The pattern below is spelled in two halves so that a scan of this file does
    // not find the test itself.

    /// One `lock().unwrap()` on the store turns a single panic into a dead app:
    /// a poisoned mutex returns `Err` forever, so every later call that touches
    /// the store panics too, including the ones that would let a person save and
    /// leave (#463). Outside `core/` the compiler forbids it, because the fields
    /// are private; a submodule sees them, so in here it is scanned for.
    #[test]
    fn a_lock_is_taken_in_one_place() {
        let found = lines_with(concat!(".lo", "ck()"));
        assert_eq!(found.len(), 1, "only `taken()` may lock: {found:#?}");
    }
}
