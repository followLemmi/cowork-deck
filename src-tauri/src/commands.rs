//! # `#[tauri::command(async)]` is not decoration — read this before adding one
//!
//! A bare `#[tauri::command]` on a **synchronous** function runs on the thread
//! that received the IPC message, which is the main thread — and on Linux the
//! main thread is the one running the GTK loop that paints the WebView. So a
//! command that spawns `gh` and waits for the network does not merely take a
//! while: it freezes the window for its whole duration. Nothing the frontend does
//! can help, because the frontend cannot repaint. That is what
//! `tauri-macros`' `ExecutionContext::Blocking` (its default) means, and the
//! generated wrapper calls the function inline to prove it.
//!
//! `(async)` on a function that is still `fn` selects the macro's
//! `sync_threadpool` kind: the same synchronous body, run inside a task on the
//! async runtime instead of on the main thread. No signature change, no `.await`,
//! no `Send` gymnastics with `State` — the locks in this file are all taken and
//! released around the blocking calls rather than held across them (see
//! `gh_invocation`), which is what makes concurrent commands safe here.
//!
//! **Every command that spawns a process or touches the network carries it.**
//! That is all of `gh_*`, `pr_*`, `issue_*`, `git_status`, `git_changes` and
//! `worktree_files` here, and the whole
//! of `tasks_cmd`, whose file board reads a directory that may be on a network
//! mount. The three deliberate exceptions, which stay on the main thread:
//!
//! - the store and settings commands (`list_workspaces`, `save_*`, `load_layout`,
//!   …) — a small JSON file in the app's own directory, and running them in
//!   arrival order is worth more than the microseconds;
//! - the session commands (`start_session`, `write_session`, `resize_session`,
//!   `close_session`) — **ordering is the feature**: a `write` that overtook its
//!   `start`, or two writes that swapped, is lost or misdirected keyboard input.
//!   They stay here because the blocking work was *moved off* them rather than
//!   because they never had any: `start_session` used to resolve `claude`'s
//!   location and the workspace's `gh` token inline, which is up to ten seconds
//!   of frozen window on a launch. Both are now resolved by
//!   `prepare_workspace`, which carries `(async)`, and `start_session` reads
//!   what it left behind (`session_auth`). A cache miss still resolves inline,
//!   so the freeze is a rare fallback rather than the normal path — and adding
//!   any *new* blocking call to these four puts it straight back;
//!   `quit_confirmed` and `quit_cancelled` sit here for the same ordering
//!   reason, and do no IO at all;
//! - `host_platform` — one `/etc/os-release` read. (`claude_available` used to
//!   sit here as "one `which`", but discovery now probes install dirs and may
//!   run the user's login shell, so it carries `(async)` like everything else
//!   that shells out.)
//!
//! Adding a command that shells out and forgetting `(async)` reintroduces a
//! frozen window, and it will not look like this file's fault from the frontend.

use crate::core::auth::SessionAuth;
use crate::core::launch::{which_claude, LaunchRequest, ShellStart};
use crate::core::sessions::CaptureOnClose;
use crate::core::worktrees::WorktreeAdded;
use crate::core::github::IssueTotalsView;
use crate::core::Core;
use crate::gh;
use crate::model::{
    ConfigFile, ConfigPaths, GitChange, GitChanges, GitStatus, SessionEntry, SessionTokens, Skill,
    TokenUsage, UiState, UiStatePatch, Workspace,
};
use serde::Serialize;
use tauri::ipc::{Channel, Response};
use tauri::{AppHandle, Manager, State};

/// What the commands are given: the core, and what belongs to the windows over it.
///
/// Dereferences to the core, so a command reaches it as `state.pty` or
/// `state.store()`. #276 moves the bodies that do so into `Core`, slice by slice.
pub struct AppState {
    pub core: std::sync::Arc<Core>,
    /// Whether the person has already been asked about live work on the way out.
    /// Set when the app refuses to quit and clears it again only when the answer
    /// comes back — so a second quit gesture goes through even if the window
    /// never answers, and the app can never become unquittable. See the exit
    /// handler in `main.rs`.
    pub quit_asked: std::sync::atomic::AtomicBool,
    /// Which windows have attached their listeners, and how to wait for one.
    ///
    /// The same problem `scheduler_ready` above solves for `schedule://fire`,
    /// with more than one thing to wait for: an emit to a webview that holds no
    /// listener for that event is a silent no-op at both ends, so a window that
    /// has not announced itself is not spoken to. See `windows::WindowReady`.
    pub windows_ready: std::sync::Arc<crate::windows::WindowReady>,
}

impl std::ops::Deref for AppState {
    type Target = Core;
    fn deref(&self) -> &Core {
        &self.core
    }
}

#[tauri::command]
pub fn list_workspaces(state: State<AppState>) -> Result<Vec<Workspace>, String> {
    state.core.workspaces()
}
#[tauri::command]
pub fn save_workspace(state: State<AppState>, ws: Workspace) -> Result<Vec<Workspace>, String> {
    state.core.save_workspace(ws)
}
#[tauri::command]
pub fn remove_workspace(state: State<AppState>, id: String) -> Result<Vec<Workspace>, String> {
    state.core.remove_workspace(&id)
}
#[tauri::command]
pub fn list_skills(state: State<AppState>) -> Vec<Skill> {
    state.core.skills()
}
#[tauri::command]
pub fn save_skill(state: State<AppState>, sk: Skill) -> Result<Vec<Skill>, String> {
    state.core.save_skill(sk)
}
#[tauri::command]
pub fn remove_skill(state: State<AppState>, id: String) -> Result<Vec<Skill>, String> {
    state.core.remove_skill(&id)
}

/// Runtime schedule state for the UI. The backend owns this file; without a
/// way to read it the frontend could only guess whether a schedule had ever
/// run, and "last run" had nowhere to come from.
#[derive(Serialize)]
pub struct ScheduleView {
    #[serde(flatten)]
    run: crate::model::ScheduleRun,
    /// Next firing time, computed by the side that actually fires. The
    /// frontend had its own copy of this arithmetic; two implementations of
    /// the same rule drift apart silently, with nothing to compare them by.
    #[serde(rename = "nextRunMs")]
    next_run_ms: Option<i64>,
}

#[tauri::command]
pub fn load_schedule_state(
    state: State<AppState>,
) -> std::collections::HashMap<String, ScheduleView> {
    let store = state.store();
    let runs = store.schedule_state();
    let skills = store.skills();
    let now = chrono::Local::now().naive_local();
    runs.into_iter()
        .map(|(id, run)| {
            let next = skills
                .iter()
                .find(|s| s.id == id)
                .and_then(|s| s.schedule.as_ref())
                .filter(|sch| sch.enabled)
                .map(|sch| crate::scheduler::to_epoch_ms(
                    crate::scheduler::next_occurrence(&sch.preset, now),
                ));
            (id, ScheduleView { run, next_run_ms: next })
        })
        .collect()
}

/// Report what a `schedule://fire` actually produced. The loop records only
/// that it made an attempt; this is what lets `lastRun` mean "a session really
/// started" instead of "an event was emitted into the void".
///
/// An ack that no longer matches the pending attempt is dropped silently —
/// see `scheduler::apply_ack`.
#[tauri::command]
pub fn schedule_ack(
    state: State<AppState>,
    skill_id: String,
    occurrence_ms: i64,
    outcome: String,
    // The workspace the fire resolved to, when it resolved to one. A
    // `skipped-overlap` happened somewhere, and the history screen is
    // workspace-scoped; `no-workspace` has none by definition and says so.
    workspace_id: Option<String>,
) -> Result<(), String> {
    // The gate here is `schedule_state.json`, which stays what it always was — a
    // gate, not a log: it is read and written every tick and must remember
    // attempts that launched nothing, and deriving "did we already fire" by
    // scanning the journal would be both slower and semantically wrong.
    {
        let store = state.store();
        let mut st = store.schedule_state();
        let Some(updated) = crate::scheduler::apply_ack(st.get(&skill_id), occurrence_ms, &outcome)
        else {
            return Ok(());
        };
        st.insert(skill_id.clone(), updated);
        store.save_schedule_state(&st).map_err(|e| e.to_string())?;
    }
    // A fire that launched nothing gets a record of its own — but only once the
    // ack has been accepted. An ack `apply_ack` drops as stale or replayed is not
    // an event that happened twice, and a journal that disagreed with the gate
    // would report the same failed occurrence again on every retry.
    if outcome != "launched" {
        crate::run_journal::failed_to_launch(&skill_id, workspace_id.as_deref(), &outcome);
    }
    Ok(())
}

/// The run journal, newest first, optionally narrowed.
///
/// Both filters are applied here rather than in the frontend so that the screen
/// and the sidebar's state dot ask the same question of the same code. Records
/// with **no** `workspaceId` pass every workspace filter: an unpinned scenario
/// whose scheduled fire never resolved a folder belongs to no workspace, and
/// hiding it everywhere would hide precisely the failure worth seeing — the same
/// rule the deck already applies to orphaned tiles.
#[tauri::command(async)]
pub fn list_runs(
    state: State<AppState>,
    workspace_id: Option<String>,
    skill_id: Option<String>,
) -> Vec<crate::runs::RunRecord> {
    let runs = { state.store().runs() };
    crate::runs::scoped(runs, workspace_id.as_deref(), skill_id.as_deref())
}

/// Erase one scenario's history, within the workspace scope the screen was
/// showing. The only erasure there is — see `Store::delete_skill_history`, which
/// also refuses while one of those runs is still open.
#[tauri::command(async)]
pub fn delete_skill_history(
    state: State<AppState>,
    skill_id: String,
    workspace_id: Option<String>,
) -> Result<(), String> {
    let store = state.store();
    store
        .delete_skill_history(&skill_id, workspace_id.as_deref())
        .map_err(|e| e.to_string())
}

/// The argv that shows `path` in the platform's file manager, selected.
///
/// **Reveal only.** Not `open <path>`, which would hand a `.jsonl` to whatever
/// is registered for it — the point is to show somebody where the file is, not
/// to launch something with it. Linux has no standard "select this file", so it
/// gets the containing folder, which is the honest approximation rather than a
/// silently different action.
///
/// Argv, never a shell string: the path comes off a record and may hold spaces,
/// quotes or a newline, and there is no interpreter here for any of them to
/// mean anything to.
///
/// Windows is the exception that proves it. Explorer parses its own command
/// line rather than taking the argv the OS handed it, and it does not recognise
/// `/select` once Rust's quoting rules have wrapped the switch and the path
/// together — which is what happens the moment the path holds a space, as
/// `C:\Users\John Smith\…` does. The form it accepts is `/select,"<path>"`, so
/// the quotes are placed here and the argument goes through `raw_arg` in
/// `reveal_path`, unquoted again by nobody. A Windows path cannot itself contain
/// a `"`, so there is nothing inside for the quoting to get wrong.
pub fn reveal_argv(path: &std::path::Path) -> (String, Vec<String>) {
    let p = path.to_string_lossy().to_string();
    if cfg!(target_os = "macos") {
        ("open".into(), vec!["-R".into(), p])
    } else if cfg!(windows) {
        ("explorer".into(), vec![format!("/select,\"{p}\"")])
    } else {
        let dir = path.parent().map(|d| d.to_string_lossy().to_string()).unwrap_or(p);
        ("xdg-open".into(), vec![dir])
    }
}

/// Show a run's transcript in the file manager.
///
/// Claude Code owns those files' lifetime and they legitimately disappear, so a
/// missing one is an ordinary answer rather than a fault — and it is refused
/// here as well as being disabled in the UI, because the file can go between
/// the render and the click.
///
/// The helper is waited on, on a thread of its own. `Child`'s `Drop` does not
/// reap, and this screen invites one press per row: fifty reveals would
/// otherwise mean fifty `<defunct>` children holding PID slots for as long as
/// the app runs. Waiting on a thread rather than inline because `open`,
/// `explorer` and `xdg-open` all return immediately in the ordinary case and
/// this must not become the one that does not. Their stdio is discarded too —
/// `xdg-open`'s diagnostics belong nowhere near the app's own output.
#[tauri::command(async)]
pub fn reveal_path(state: State<'_, AppState>, path: String) -> Result<(), String> {
    // Checked before the file test, so a path outside every root reports the
    // refusal rather than reporting on a file's existence — a "no longer there"
    // for a path that was never openable would answer a question nobody asked.
    // The three roots are a workspace and its worktrees, this app's own config
    // directory, and Claude Code's project directory; see `reachable`.
    if !revealable_roots(&state).contains(&path) {
        return Err("That file is not one this app has anything to do with.".into());
    }
    reveal_file(&path)
}

fn reveal_file(path: &str) -> Result<(), String> {
    let p = std::path::PathBuf::from(path);
    if !p.is_file() {
        return Err("The transcript is no longer there.".into());
    }
    let (program, args) = reveal_argv(&p);
    let mut cmd = std::process::Command::new(&program);
    // See `reveal_argv`: Explorer re-parses its own command line, so its one
    // argument is already quoted and must reach it untouched.
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        for a in &args {
            cmd.raw_arg(a);
        }
    }
    #[cfg(not(windows))]
    cmd.args(&args);
    let child = cmd
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|e| format!("Could not open the file manager ({program}): {e}"))?;
    std::thread::spawn(move || {
        let mut child = child;
        let _ = child.wait();
    });
    Ok(())
}

/// The frontend calls this once, after its `schedule://fire` listener is
/// attached, to release the scheduler loop's first tick.
#[tauri::command]
pub fn scheduler_ready(state: State<AppState>) {
    state.scheduler_ready.notify_one();
}

#[derive(Debug, Clone, Serialize)]
pub struct HostPlatform {
    /// "macos" | "windows" | "linux"
    pub os: String,
    /// The distribution's `ID` from `/etc/os-release`; `None` on macOS and Windows.
    pub distro: Option<String>,
    /// Whether this platform lets the app say where a window goes.
    ///
    /// False on Wayland, where `set_position` returns `Ok` and silently does
    /// nothing. The tear-out gesture is built on putting the new window under
    /// the cursor, so it is not offered where that cannot work — the plain
    /// trigger does the same job and reads as the way to do it, rather than as
    /// the fallback beside a gesture that looks broken.
    #[serde(rename = "placesWindows")]
    pub places_windows: bool,
}

/// Read `ID=` out of `/etc/os-release`. The value may legitimately be quoted.
pub fn parse_os_release_id(contents: &str) -> Option<String> {
    contents.lines().find_map(|l| {
        l.strip_prefix("ID=")
            .map(|v| v.trim().trim_matches('"').to_string())
            .filter(|v| !v.is_empty())
    })
}

/// Report facts about the OS, and nothing more. The install command's text is
/// composed on the front end, so the whole platform matrix is covered by one set
/// of tests rather than two in two languages.
#[tauri::command]
pub fn host_platform() -> HostPlatform {
    let os = if cfg!(target_os = "macos") {
        "macos"
    } else if cfg!(target_os = "windows") {
        "windows"
    } else {
        "linux"
    };
    let distro = if os == "linux" {
        std::fs::read_to_string("/etc/os-release").ok().as_deref().and_then(parse_os_release_id)
    } else {
        None
    };
    // Whether this platform lets an app say where a window goes.
    //
    // `set_position` compiles and returns `Ok` on Wayland and silently does
    // nothing: the compositor owns placement. The tear-out gesture is built on
    // putting the new window under the cursor, so on Wayland it cannot work at
    // all — and a gesture that half-works is worse than one that is not offered,
    // because the plain trigger is right there and reads as broken beside it.
    //
    // Named for the capability rather than the display server, because that is
    // what the caller needs to know and it stays true if another platform ever
    // makes the same choice.
    let places_windows = !(os == "linux"
        && std::env::var("XDG_SESSION_TYPE")
            .map(|t| t.eq_ignore_ascii_case("wayland"))
            .unwrap_or(false));
    HostPlatform { os: os.to_string(), distro, places_windows }
}

#[tauri::command(async)]
pub fn gh_status() -> gh::GhStatus {
    gh::status()
}

#[tauri::command(async)]
pub fn claude_available() -> bool {
    which_claude().is_some()
}

#[tauri::command(async)]
pub fn pr_file_patch(
    state: State<AppState>,
    workspace_id: String,
    number: u64,
    file_index: usize,
) -> Result<crate::gh_pr::DiffFile, String> {
    state.core.pr_file_patch(workspace_id, number, file_index)
}

#[tauri::command(async)]
pub fn issue_totals(
    state: State<AppState>,
    workspace_id: String,
) -> Result<IssueTotalsView, String> {
    state.core.issue_totals(workspace_id)
}

#[tauri::command(async)]
pub fn pr_list(
    state: State<AppState>,
    workspace_id: String,
) -> Result<Vec<crate::gh_pr::PullRequest>, String> {
    state.core.pr_list(workspace_id)
}

#[tauri::command(async)]
pub fn pr_detail(
    state: State<AppState>,
    workspace_id: String,
    number: u64,
) -> Result<crate::gh_pr::PrDetail, String> {
    state.core.pr_detail(workspace_id, number)
}

#[tauri::command(async)]
pub fn pr_diff(
    state: State<AppState>,
    workspace_id: String,
    number: u64,
) -> Result<crate::gh_pr::PrDiff, String> {
    state.core.pr_diff(workspace_id, number)
}

#[tauri::command(async)]
pub fn pr_merge_options(
    state: State<AppState>,
    workspace_id: String,
) -> Result<crate::gh_pr::MergeOptions, String> {
    state.core.pr_merge_options(workspace_id)
}

#[tauri::command(async)]
pub fn pr_merge(
    state: State<AppState>,
    workspace_id: String,
    number: u64,
    strategy: String,
    head_oid: String,
    delete_branch: bool,
) -> Result<(), String> {
    state.core.pr_merge(workspace_id, number, strategy, head_oid, delete_branch)
}

#[tauri::command(async)]
pub fn pr_close(state: State<AppState>, workspace_id: String, number: u64) -> Result<(), String> {
    state.core.pr_close(workspace_id, number)
}

#[tauri::command(async)]
pub fn pr_reopen(state: State<AppState>, workspace_id: String, number: u64) -> Result<(), String> {
    state.core.pr_reopen(workspace_id, number)
}

#[tauri::command(async)]
pub fn pr_worktree_path(
    state: State<AppState>,
    workspace_id: String,
    number: u64,
    branch: String,
) -> Result<Option<String>, String> {
    state.core.pr_worktree_path(workspace_id, number, branch)
}

#[tauri::command(async)]
pub fn pr_worktree_add(
    state: State<AppState>,
    workspace_id: String,
    number: u64,
    branch: String,
    cross_repository: bool,
) -> Result<WorktreeAdded, String> {
    state.core.pr_worktree_add(workspace_id, number, branch, cross_repository)
}

#[tauri::command(async)]
pub fn pr_worktree_remove(
    state: State<AppState>,
    workspace_id: String,
    number: u64,
    branch: String,
) -> Result<(), String> {
    state.core.pr_worktree_remove(workspace_id, number, branch)
}

#[tauri::command(async)]
pub fn issue_worktree_add(
    state: State<AppState>,
    workspace_id: String,
    number: u64,
    title: String,
) -> Result<String, String> {
    state.core.issue_worktree_add(workspace_id, number, title)
}

#[tauri::command(async)]
pub fn issue_worktree_path(
    state: State<AppState>,
    workspace_id: String,
    number: u64,
    title: String,
) -> Result<Option<String>, String> {
    state.core.issue_worktree_path(workspace_id, number, title)
}

#[tauri::command(async)]
pub fn issue_worktree_remove(
    state: State<AppState>,
    workspace_id: String,
    number: u64,
    title: String,
) -> Result<(), String> {
    state.core.issue_worktree_remove(workspace_id, number, title)
}


/// A window's output channel as the core sees it: somewhere to put bytes.
///
/// A per-session `Channel` rather than a broadcast `app.emit`, and the
/// difference is not tidiness. `emit` builds a JS source string with the
/// payload embedded as a JSON literal and runs it through
/// `WKWebView.evaluateJavaScript` — which meant every chunk of terminal
/// output was base64'd (+33%), pasted into JavaScript source, parsed by the
/// JS parser, `atob`'d, and walked a byte at a time by a `Uint8Array.from`
/// callback, all on the one thread that also has to deliver keystrokes.
///
/// A channel carrying `Response::new(bytes)` sends `InvokeResponseBody::Raw`,
/// which Tauri hands over the custom protocol as binary once a message
/// clears 1KB (`tauri::ipc::channel::MAX_RAW_DIRECT_EXECUTE_THRESHOLD`) —
/// no base64, no JS parse of the payload, no per-byte callback. Ordering is
/// preserved by the index the JS `Channel` reorders on, so the byte stream
/// stays intact across a glyph split by a batch boundary.
fn into_sink(channel: Channel<Response>) -> impl Fn(Vec<u8>) + Send + Sync + 'static {
    move |bytes| {
        let _ = channel.send(Response::new(bytes));
    }
}

#[tauri::command(async)]
pub fn prepare_workspace(state: State<AppState>, workspace_id: String) -> SessionAuth {
    state.core.prepare_workspace(&workspace_id)
}

// `window` in the commands below is supplied by the runtime rather than passed by
// the caller, so a webview cannot act as another window by naming its label.

#[tauri::command]
pub fn start_session(
    window: tauri::WebviewWindow, state: State<AppState>, req: LaunchRequest, sink: Channel<Response>,
) -> Result<SessionAuth, String> {
    state.core.start_session(window.label(), req, into_sink(sink))
}

#[allow(clippy::too_many_arguments)]
#[tauri::command]
pub fn start_command_session(
    window: tauri::WebviewWindow, state: State<AppState>,
    session: String, cwd: String, command: String, cols: u16, rows: u16, sink: Channel<Response>,
) -> Result<(), String> {
    state.core.start_command_session(window.label(), session, cwd, command, cols, rows, into_sink(sink))
}

#[allow(clippy::too_many_arguments)]
#[tauri::command]
pub fn start_shell_session(
    window: tauri::WebviewWindow, state: State<AppState>,
    session: String, cwd: String, workspace_id: Option<String>, cols: u16, rows: u16,
    sink: Channel<Response>,
) -> Result<ShellStart, String> {
    state.core.start_shell_session(window.label(), session, cwd, workspace_id, cols, rows, into_sink(sink))
}

#[tauri::command]
pub fn write_session(
    window: tauri::WebviewWindow, state: State<AppState>, session: String, data: String,
) -> Result<(), String> {
    state.core.write_session(window.label(), &session, &data)
}

#[tauri::command]
pub fn resize_session(
    window: tauri::WebviewWindow, state: State<AppState>, session: String, cols: u16, rows: u16,
) -> Result<(), String> {
    state.core.resize_session(window.label(), &session, cols, rows)
}

#[tauri::command(async)]
pub async fn claim_session(
    window: tauri::WebviewWindow, state: State<'_, AppState>, session: String, sink: Channel<Response>,
) -> Result<(), String> {
    state.core.claim_session(window.label(), session, into_sink(sink))
}

#[tauri::command]
pub fn close_session(state: State<AppState>, session: String, capture: Option<CaptureOnClose>) {
    state.core.close_session(&session, capture)
}

#[tauri::command(async)]
pub fn session_jobs(state: State<AppState>, session: String) -> usize {
    state.core.session_jobs(&session)
}

#[tauri::command(async)]
pub fn session_cwds(
    state: State<'_, AppState>, sessions: Vec<String>,
) -> std::collections::HashMap<String, String> {
    state.core.session_cwds(sessions)
}

#[tauri::command]
pub fn load_layout(window: tauri::WebviewWindow, state: State<AppState>) -> Vec<SessionEntry> {
    state.core.layout(window.label())
}

#[tauri::command]
pub fn save_layout(
    window: tauri::WebviewWindow, state: State<AppState>, sessions: Vec<SessionEntry>,
) -> Result<(), String> {
    state.core.save_layout(window.label(), sessions)
}

#[tauri::command]
pub fn load_terminals(state: State<AppState>) -> crate::model::TerminalLayout {
    state.core.terminals()
}

#[tauri::command]
pub fn save_terminals(state: State<AppState>, layout: crate::model::TerminalLayout) -> Result<(), String> {
    state.core.save_terminals(&layout)
}

/// Quit, having been told to go ahead.
///
/// The counterpart to the refusal in `main.rs`: the app asked about the live
/// work it was about to destroy, the person said yes, and this is the yes. It
/// goes through `AppHandle::exit`, so the teardown still happens in the one
/// place that does it — `RunEvent::Exit` — rather than being duplicated here.
#[tauri::command]
pub fn quit_confirmed(app: AppHandle, state: State<AppState>) {
    state.quit_asked.store(true, std::sync::atomic::Ordering::SeqCst);
    app.exit(0);
}

/// The person said no. Disarming the flag is what makes the *next* quit ask
/// again instead of going straight through.
#[tauri::command]
pub fn quit_cancelled(state: State<AppState>) {
    state.quit_asked.store(false, std::sync::atomic::Ordering::SeqCst);
}

/// A window saying that it has attached its listeners.
///
/// The label comes from the runtime rather than a parameter, for the reason
/// `load_layout` below takes a `WebviewWindow`: a window that could name another
/// would be able to unblock a hand-off that has not happened.
///
/// Synchronous, and cheap enough to stay that way: one lock, one insert into a
/// set of at most a handful of labels, and a wake of whoever is waiting. Making
/// it async would also make it race the window it is announcing.
#[tauri::command]
pub fn window_ready(window: tauri::WebviewWindow, state: State<AppState>) {
    state.windows_ready.mark(window.label());
}

/// How long a new window has to say it is listening before the attempt is
/// called a failure.
///
/// Generous, because what is being waited for is a webview booting on a machine
/// that may be busy compiling; short enough that a page which will never boot is
/// reported rather than left spinning. The cost of being wrong in either
/// direction is one dialog, not a lost session.
const WINDOW_READY_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(15);

/// Open the window pinned to `workspace_id`, or raise it if it is already up.
///
/// Built here rather than in the webview. `core:webview:default` does not include
/// `allow-create-webview-window`, and granting window-spawning to a webview that
/// renders untrusted agent output buys less than it costs — the label scheme and
/// the window cap belong on this side anyway. `WebviewUrl::App` is same-origin,
/// exactly as the main window is, so the CSP is not a factor.
///
/// Returns only once the new window has announced itself, so a caller holding the
/// label may address it at once. A window that never announces itself is closed
/// and the failure reported: an inert window that renders and answers nothing is
/// the exact outcome the handshake exists to prevent, and leaving one on screen
/// would hide the cause rather than show it.
#[tauri::command(async)]
pub async fn open_workspace_window(
    app: AppHandle,
    state: State<'_, AppState>,
    workspace_id: String,
    // `at` is where to put it, in physical screen coordinates, and `drag` hands
    // the window straight to the OS's own move so the person keeps dragging what
    // is now an ordinary window. Both are set by the tear-out gesture and absent
    // for the plain trigger, which lets the window state plugin restore the
    // window wherever it was last left. `drag` is only meaningful with `at`.
    at: Option<(f64, f64)>,
    drag: Option<bool>,
) -> Result<String, String> {
    let label = crate::windows::workspace_label(&workspace_id);

    // The id arrives from the webview and is about to become a window label —
    // the thing every capability match, every emit target and every ownership
    // check is keyed on. One that does not survive the round trip would mint a
    // label naming a different workspace, or none at all; an empty id mints the
    // bare prefix, which parses back to nothing.
    if crate::windows::workspace_id_of(&label) != Some(workspace_id.as_str()) {
        return Err("that is not a workspace id a window can be opened for".to_string());
    }

    // Already open: raise it. Tauri refuses a second window with the same label,
    // and a person who asks twice means "show me that one".
    //
    // Before the store is consulted, deliberately. Raising needs no title and no
    // record — the window is on screen, whatever the store now says — and this
    // is the path that recovers the case nothing else can, a window that died
    // without announcing it. Refusing to raise something visible on the strength
    // of a file read would trade that recovery for nothing.
    if let Some(existing) = app.get_webview_window(&label) {
        let _ = existing.unminimize();
        let _ = existing.show();
        let _ = existing.set_focus();
        return Ok(label);
    }

    // The workspace has to still be there, and this is the only place that can
    // say so before a window exists. A window's label is minted from the id and
    // is then immutable, so a window opened for an id the store does not have is
    // pinned to nothing for as long as it lives: its sessions collect under
    // "Other" and it has no workspace row, which means no way to start a session
    // in it (#369).
    //
    // Reachable from an ordinary click. A window's copy of the list can be older
    // than the store — a pull that folded or deleted a record leaves the main
    // window drawing a row for it — and pressing that row lands here. Refusing
    // is what turns a silently broken window into a sentence, and the caller
    // re-reads its list when it hears this.
    let title = {
        // Scoped: the guard must not be held across the await below.
        let store = state.store();
        store.workspaces().into_iter().find(|w| w.id == workspace_id).map(|w| w.name)
    }
    .ok_or_else(|| "that workspace is no longer in the store".to_string())?;

    // A label is reusable — the same workspace pulled out, returned, and pulled
    // out again — and the readiness of the window that has gone is not this
    // one's. Cleared here as well as on `Destroyed` because only one of the two
    // is guaranteed to have run by now.
    state.windows_ready.forget(&label);

    let window = tauri::WebviewWindowBuilder::new(
        &app,
        &label,
        tauri::WebviewUrl::App("workspace.html".into()),
    )
    .title(title)
    .inner_size(1100.0, 760.0)
    // Hidden, then shown once the geometry is settled. The window-state plugin
    // restores size and position after the window exists, so a visible window
    // appears at the default position and visibly jumps to the remembered one.
    // The plugin's own `show()` is not in play: `StateFlags::VISIBLE` is cleared
    // in `main.rs`, which is what keeps it from focus-stealing.
    .visible(false)
    .build()
    .map_err(|e| format!("could not create the window for this workspace: {e}"))?;

    fit_to_display(&window);
    if let Some((x, y)) = at {
        // Offset so the cursor lands near the top-left of the new window rather
        // than at its centre: what the person is dragging should appear under
        // their hand, the way a torn-off tab does.
        let _ = window.set_position(tauri::PhysicalPosition::new(x - 60.0, y - 12.0));
        // After the placement, or the clamp would measure against the display the
        // window was built on rather than the one it was dropped on.
        fit_to_display(&window);
    }
    window
        .show()
        .map_err(|e| format!("the window for this workspace could not be shown: {e}"))?;
    if drag.unwrap_or(false) {
        // The OS takes over from here: the compositor's own move, so the window
        // follows the cursor natively and snapping and edge behaviour are the
        // platform's. Best effort — a window that did not pick up the drag is
        // still open, in the right place, holding the workspace.
        let _ = window.start_dragging();
    }

    if !state.windows_ready.wait_for(&label, WINDOW_READY_TIMEOUT).await {
        let _ = window.close();
        return Err("the window for this workspace did not finish loading".to_string());
    }
    Ok(label)
}

/// Cut a restored size down to the display the window actually landed on.
///
/// The window-state plugin applies a remembered position only when a monitor
/// intersects it, but applies a remembered **size** unconditionally — so a window
/// last sized on a 4K display reopens 3840px wide on a laptop, most of it and its
/// close button past the edge of the screen.
///
/// Best effort throughout: every step here can fail on a machine whose display
/// configuration is changing underneath it, and none of those failures is worth
/// refusing to open a window over. A window of the wrong size is recoverable by
/// dragging it; one that did not open is not.
fn fit_to_display(window: &tauri::WebviewWindow) {
    let Ok(Some(monitor)) = window.current_monitor() else { return };
    let Ok(size) = window.outer_size() else { return };
    let area = monitor.work_area().size;
    let (w, h) = crate::windows::clamp_to_work_area(
        (size.width, size.height),
        (area.width, area.height),
    );
    if (w, h) != (size.width, size.height) {
        let _ = window.set_size(tauri::PhysicalSize::new(w, h));
    }
}

#[tauri::command]
pub fn load_ui_state(state: State<AppState>) -> UiState {
    state.core.ui_state()
}

#[tauri::command]
pub fn save_ui_state(state: State<AppState>, ui: UiStatePatch) -> Result<(), String> {
    state.core.save_ui_state(&ui)
}

/// How long the whole snapshot may take.
///
/// Generous, and it can be: this is never on the paint tick. The registry's TTL
/// keeps it to once every five minutes per provider, and the frontend draws the
/// block from the previous answer while this one is in flight. The number is set
/// by the slowest thing inside it — a whole `claude` process, measured at about
/// four seconds — with room for a machine under load.
const USAGE_DEADLINE: std::time::Duration = std::time::Duration::from_secs(20);

/// What every connected AI has left, and where each number came from.
///
/// `force` is "read again", and the moment a limit banner goes past on a PTY:
/// the two cases where a cached "you are fine" is a lie.
///
/// A blocking body behind `command(async)`, which is how `config_paths` next
/// door does it: every provider in here may start a process and read files, and
/// Tauri runs an `(async)`-marked synchronous command on its thread pool. An
/// `async fn` would put that work on the runtime's own threads and every other
/// command behind it.
#[tauri::command(async)]
pub fn usage_snapshot(state: State<AppState>, force: bool) -> Vec<crate::usage::model::AiUsage> {
    let now = chrono::Utc::now().timestamp_millis();
    state.usage.snapshot(now, force, USAGE_DEADLINE)
}

/// Forget the refusals this app watched happen, for one provider.
///
/// The escape hatch the observed source needs: a parser can be wrong, and an app
/// insisting the budget is spent while sessions are plainly running would be
/// worse than one that never said so. Reached from the dialog, and it clears the
/// cache too so the next read is not the same stale answer.
#[tauri::command(async)]
pub fn usage_clear_observed(state: State<AppState>, provider: String) {
    crate::usage::observed::clear(&provider);
    state.usage.invalidate(&provider);
}

/// The directories a path from the frontend may name, derived from the store and
/// from where the live sessions say they are.
///
/// `worktrees` for the three `git -C` commands, whose argument is always a
/// session's working directory; `revealable` for `reveal_path`, which is also
/// asked about a note in the config directory and a transcript under Claude
/// Code's own. See `reachable` for why this is derived rather than recorded, and
/// for what it does and does not narrow.
///
/// **Every live session's own directory is a root too**, and that is what makes
/// #508 possible rather than merely visible: a display that follows its session
/// has to be able to read the folder that session is in, and a session need not
/// be in a workspace or in a worktree beside one. It stays derived — the paths
/// come from `session_dirs`, which reads what the hooks reported and what the
/// process table says, so there is no list to keep in step and nothing the
/// webview can add to it. The webview can *name* such a path; only a running
/// process can make one exist, and it stops being a root when that session
/// closes (`close_session`).
fn git_roots(state: &Core) -> crate::reachable::Roots {
    let store = state.store();
    let workspaces = store.workspaces();
    let mut roots = crate::reachable::Roots::worktrees(workspaces.iter().map(|w| w.path.as_str()));
    roots.add(state.session_dirs());
    roots
}

fn revealable_roots(state: &Core) -> crate::reachable::Roots {
    let store = state.store();
    let workspaces = store.workspaces();
    let mut roots = crate::reachable::Roots::revealable(
        workspaces.iter().map(|w| w.path.as_str()),
        &store.dir,
    );
    roots.add(state.session_dirs());
    roots
}

#[tauri::command(async)]
pub fn git_status(state: State<'_, AppState>, cwd: String) -> GitStatus {
    // A path outside every workspace answers the way an unreadable one does —
    // the frontend already draws nothing for a branchless status, and a refusal
    // it had to render would be a message about a path nobody typed.
    if !git_roots(&state).contains(&cwd) {
        return GitStatus { branch: None, dirty: false };
    }
    git_status_in(&cwd)
}

/// `git_status` with the reachability check already made.
///
/// Split out so the tests can reach it: the check needs `State<AppState>`, which
/// a unit test cannot build, and a body only reachable through a Tauri command is
/// a body with no tests. The same split is below for the other three.
fn git_status_in(cwd: &str) -> GitStatus {
    use std::process::Command;
    let branch = Command::new("git")
        .arg("-C").arg(cwd)
        .args(["rev-parse", "--abbrev-ref", "HEAD"])
        .output().ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .filter(|s| !s.is_empty() && s != "HEAD");
    let dirty = branch.is_some()
        && Command::new("git")
            .arg("-C").arg(cwd)
            .args(["status", "--porcelain"])
            .output().ok()
            .map(|o| !o.stdout.is_empty())
            .unwrap_or(false);
    GitStatus { branch, dirty }
}

/// Every file this app writes for itself, by name, in the directory it writes them
/// to.
///
/// Named rather than listed off the disk with `read_dir`, and that is the whole
/// design: `read_dir` answers "what is there", and the question a person opening
/// Settings has is "what does this app keep about me" — which includes the file
/// that does not exist yet because they have never saved a scenario. A directory
/// listing would quietly leave that one out.
const CONFIG_FILES: [&str; 8] = [
    "workspaces.json",
    "skills.json",
    "sessions.json",
    "terminals.json",
    "ui_state.json",
    "schedule_state.json",
    "runs.jsonl",
    "usage_state.json",
];

/// Split from the command so it can be tested against a real directory: the rule
/// with something to get wrong is "a missing file is reported, not dropped".
fn config_files(dir: &std::path::Path) -> Vec<ConfigFile> {
    CONFIG_FILES
        .iter()
        .map(|name| ConfigFile {
            name: (*name).to_string(),
            exists: dir.join(name).exists(),
        })
        .collect()
}

#[tauri::command(async)]
pub fn config_paths(state: State<AppState>) -> ConfigPaths {
    // The lock is taken and released around the reads rather than held across
    // them, which is the rule the note at the top of this file states.
    let dir = { state.store().dir.clone() };
    ConfigPaths {
        dir: dir.to_string_lossy().to_string(),
        files: config_files(&dir),
    }
}

/// The files in a session's own checkout, as git sees them.
///
/// `git ls-files` rather than a directory walk, and that is the whole design: the
/// question a worktree raises is "what is MINE here", and `--exclude-standard`
/// answers it with the repository's own ignore rules instead of a list of ignore
/// patterns we would have to keep in step with them. `node_modules` and `target`
/// are absent because the repository says they are, not because this code knows
/// their names.
///
/// Tracked and untracked-but-not-ignored, which is the same pair a person sees in
/// `git status`. Paths are relative to `cwd` and separated by `\n`; a path with a
/// newline in it comes back quoted by git and is left that way rather than
/// silently splitting into two files that do not exist.
#[tauri::command(async)]
pub fn worktree_files(state: State<'_, AppState>, cwd: String) -> Vec<String> {
    if !git_roots(&state).contains(&cwd) {
        return Vec::new();
    }
    worktree_files_in(&cwd)
}

fn worktree_files_in(cwd: &str) -> Vec<String> {
    use std::process::Command;
    let out = Command::new("git")
        .arg("-C").arg(cwd)
        .args(["ls-files", "--cached", "--others", "--exclude-standard"])
        .output().ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).to_string())
        .unwrap_or_default();
    let mut files: Vec<String> = out.lines().filter(|l| !l.is_empty()).map(str::to_string).collect();
    files.sort();
    files.dedup();
    files
}

/// What this checkout has changed, file by file, with the branch it is on.
///
/// Two reads folded into one answer, because they are two halves of one question
/// and a caller asking twice would paint half of it: `--porcelain` says WHICH
/// files and how, `--numstat` says how much. A file appears once, with zeroes when
/// git has nothing to diff it against.
#[tauri::command(async)]
pub fn git_changes(state: State<'_, AppState>, cwd: String) -> GitChanges {
    if !git_roots(&state).contains(&cwd) {
        return GitChanges { branch: None, files: Vec::new() };
    }
    git_changes_in(&cwd)
}

fn git_changes_in(cwd: &str) -> GitChanges {
    use std::process::Command;
    let git = |args: &[&str]| {
        Command::new("git")
            .arg("-C").arg(cwd)
            .args(args)
            .output().ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).to_string())
            .unwrap_or_default()
    };
    let branch = git(&["rev-parse", "--abbrev-ref", "HEAD"]).trim().to_string();
    GitChanges {
        branch: Some(branch).filter(|b| !b.is_empty() && b != "HEAD"),
        files: merge_changes(&git(&["status", "--porcelain"]), &git(&["diff", "--numstat", "HEAD"])),
    }
}

/// Fold `git status --porcelain` and `git diff --numstat HEAD` into one list.
///
/// Split out from the command because it is the part with rules in it, and rules
/// are what tests can hold: the mark is the WORKTREE's letter when there is one
/// and the index's otherwise (a file staged and then edited again is `M` either
/// way, but one staged and untouched since reads `M` only in the index column); a
/// rename's path is the destination, since that is the file that exists now; and a
/// binary file's `-` in numstat is a zero rather than a parse failure.
fn merge_changes(porcelain: &str, numstat: &str) -> Vec<GitChange> {
    let mut sizes: std::collections::HashMap<&str, (u32, u32)> = std::collections::HashMap::new();
    for line in numstat.lines() {
        let mut parts = line.split('\t');
        let added = parts.next().unwrap_or("-");
        let removed = parts.next().unwrap_or("-");
        let Some(path) = parts.next() else { continue };
        sizes.insert(
            path,
            (added.parse().unwrap_or(0), removed.parse().unwrap_or(0)),
        );
    }
    let mut files = Vec::new();
    for line in porcelain.lines() {
        if line.len() < 4 { continue }
        let (status, rest) = line.split_at(2);
        let index = status.as_bytes()[0] as char;
        let work = status.as_bytes()[1] as char;
        let mark = if work != ' ' { work } else { index };
        // `R  old -> new`: the destination is the file that exists now, and the one
        // a person clicking the row wants opened.
        let path = rest.trim_start();
        let path = path.rsplit(" -> ").next().unwrap_or(path);
        let (added, removed) = sizes.get(path).copied().unwrap_or((0, 0));
        files.push(GitChange {
            mark: mark.to_string(),
            path: path.to_string(),
            added,
            removed,
        });
    }
    files
}

/// Fold `message.usage.*` into `acc`, **once per API request**. Tolerant of
/// non-JSON lines and lines without usage (user messages, meta).
///
/// Usage belongs to a request, not to a line. A transcript writes one line per
/// content block of an assistant turn — a `thinking` block, a `text` block, one
/// per `tool_use` — and every one of them repeats the identical usage object:
///
/// ```text
/// id=msg_011Cdp96Yq… out=384 blocks=["thinking"]
/// id=msg_011Cdp96Yq… out=384 blocks=["text"]
/// id=msg_011Cdp96Yq… out=384 blocks=["tool_use"]
/// ```
///
/// Folding per line billed those 384 tokens three times. The inflation is not a
/// constant — it tracks how many tool calls a turn makes, so it grew precisely
/// on the sessions where the number mattered.
///
/// `seen` is threaded through by the caller so that a session's own transcript
/// and its subagents deduplicate against one shared set of ids.
///
/// Note `usage.iterations[]`, a newer field carrying per-iteration counts: today
/// it holds a single element mirroring the top level, which is the aggregate.
/// Adding it to the fields below would reintroduce this same bug under another
/// name.
pub fn fold_usage_lines(
    content: &str,
    seen: &mut std::collections::HashSet<String>,
    acc: &mut TokenUsage,
) {
    for line in content.lines() {
        let v: serde_json::Value = match serde_json::from_str(line) {
            Ok(v) => v,
            Err(_) => continue,
        };
        let usage = &v["message"]["usage"];
        if !usage.is_object() {
            continue;
        }
        // Every usage-bearing line carries `message.id`, and it maps one-to-one
        // onto `requestId` across every transcript on hand. A line without one
        // is a shape we have not seen, so count it rather than silently drop it.
        if let Some(id) = v["message"]["id"].as_str() {
            if !seen.insert(id.to_string()) {
                continue;
            }
        }
        acc.input += usage["input_tokens"].as_u64().unwrap_or(0);
        acc.output += usage["output_tokens"].as_u64().unwrap_or(0);
        acc.cache_creation += usage["cache_creation_input_tokens"].as_u64().unwrap_or(0);
        acc.cache_read += usage["cache_read_input_tokens"].as_u64().unwrap_or(0);
    }
}

/// How many tool calls this buffer holds, deduplicated by `tool_use.id` across
/// every buffer a session's read touches.
///
/// The number on the activity button, and the reason it rides here rather than
/// in a second command: the poll already reads and JSON-parses every line of
/// every open session's transcript, and walking the `content[]` of the assistant
/// lines it has already parsed is cheap beside that parse. The **breakdown** does
/// not ride the poll — `session_activity` is called when the panel opens.
///
/// Deliberately not shaped like `fold_usage_lines` next door, which dedupes by
/// `message.id` because a transcript writes one line per content block and every
/// one repeats the identical usage object. The repetition is in the usage, not
/// in the blocks: 1673 `tool_use` blocks across 27 measured files carried 1673
/// distinct ids. `seen` is threaded through anyway, so a session's own
/// transcript and its subagents deduplicate against one shared set.
pub fn fold_tool_calls(
    content: &str,
    seen: &mut std::collections::HashSet<String>,
) -> u32 {
    let mut calls = 0;
    for line in content.lines() {
        let v: serde_json::Value = match serde_json::from_str(line) {
            Ok(v) => v,
            Err(_) => continue,
        };
        // Measured: `message.content` is a string on some lines. Skip those the
        // way the usage fold skips a line without usage.
        let Some(blocks) = v["message"]["content"].as_array() else { continue };
        for b in blocks {
            if b["type"].as_str() != Some("tool_use") {
                continue;
            }
            match b["id"].as_str() {
                Some(id) => {
                    if seen.insert(id.to_string()) {
                        calls += 1;
                    }
                }
                // A block with no id is a shape we have not seen, so count it
                // rather than silently drop it — the rule the usage fold follows
                // for a line without `message.id`.
                None => calls += 1,
            }
        }
    }
    calls
}

/// Tokens resident in the context window: the prompt of the last request **plus
/// the response it produced**. This is the figure Claude Code prints for the
/// session, and it reproduces exactly — verified against a terminal reading
/// 83 682 for a last request of `input=2, cache_creation=124,
/// cache_read=82 021, output=1 535`.
///
/// The `output` term is the one that is easy to leave out: the window holds both
/// what was sent and what came back.
///
/// The reading goes stale between a final response and the next request — while
/// the user types, the real window grows and the transcript does not move. That
/// costs nothing against the terminal, which is stale in the same way from the
/// same source.
pub fn last_context(content: &str) -> Option<u64> {
    let mut ctx = None;
    for line in content.lines() {
        let v: serde_json::Value = match serde_json::from_str(line) {
            Ok(v) => v,
            Err(_) => continue,
        };
        let u = &v["message"]["usage"];
        if !u.is_object() {
            continue;
        }
        // Duplicate lines repeat one request's usage verbatim, so the last one
        // wins either way and needs no deduplication here.
        ctx = Some(
            u["input_tokens"].as_u64().unwrap_or(0)
                + u["cache_creation_input_tokens"].as_u64().unwrap_or(0)
                + u["cache_read_input_tokens"].as_u64().unwrap_or(0)
                + u["output_tokens"].as_u64().unwrap_or(0),
        );
    }
    ctx
}

/// The three names a transcript can carry, newest of each kind.
///
/// `custom` is what a person typed inside Claude Code, `ai` is what Claude Code
/// generated, `prompt` is the opening prompt echoed back. All three are already
/// sanitised; a field that sanitises to nothing is `None`, never `Some("")`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TranscriptTitle {
    /// `custom-title` / `customTitle` — renamed inside Claude Code.
    pub custom: Option<String>,
    /// `ai-title` / `aiTitle`.
    pub ai: Option<String>,
    /// `last-prompt` / `lastPrompt` — a primary path, not a corner: measured
    /// across 96 transcripts, 23% never get a title of either other kind.
    pub prompt: Option<String>,
}

/// Which of the three a displayed title came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum TitleSource {
    Custom,
    Ai,
    Prompt,
}

impl TranscriptTitle {
    /// The name to show, and where it came from: `custom` → `ai` → `prompt`.
    ///
    /// `custom` outranks `ai` because Claude Code stops emitting `ai-title` once a
    /// conversation is renamed inside it — for 13 of 96 measured transcripts
    /// `customTitle` is the only name on disk. The two never appear in one file, so
    /// the ordering is insurance, and it is the direction that respects a
    /// deliberate human rename.
    ///
    /// One place, so the "never an empty string" guarantee is testable once.
    pub fn resolved(&self) -> Option<(String, TitleSource)> {
        let (t, src) = match (&self.custom, &self.ai, &self.prompt) {
            (Some(t), _, _) => (t, TitleSource::Custom),
            (_, Some(t), _) => (t, TitleSource::Ai),
            (_, _, Some(t)) => (t, TitleSource::Prompt),
            _ => return None,
        };
        Some((t.clone(), src))
    }
}

/// Longest name we keep. The same string reaches `sessions.json`, a desktop
/// notification body and a confirmation sentence, so it is capped once here.
const TITLE_CAP: usize = 120;

/// Strip control characters, collapse whitespace runs, trim, and cap at
/// [`TITLE_CAP`] **characters**.
///
/// Chars, never bytes: 80% of real titles are Cyrillic and a byte cap splits a
/// character. A whitespace control character (a newline inside `lastPrompt`, say)
/// becomes a space rather than vanishing, so two words do not merge into one.
fn sanitise_title(raw: &str) -> Option<String> {
    let mut out = String::new();
    let mut kept = 0usize;
    let mut space = false;
    for ch in raw.chars() {
        if kept == TITLE_CAP {
            break;
        }
        if ch.is_whitespace() {
            // A leading run is dropped rather than remembered, which is the trim.
            space = kept > 0;
            continue;
        }
        if ch.is_control() {
            continue;
        }
        if space {
            out.push(' ');
            kept += 1;
            space = false;
            if kept == TITLE_CAP {
                break;
            }
        }
        out.push(ch);
        kept += 1;
    }
    // A separator can only be written before a character, so there is no trailing
    // one to trim — except when the cap fell exactly on it.
    let out = out.trim_end();
    if out.is_empty() { None } else { Some(out.to_string()) }
}

/// The newest title line of each kind, scanning **backwards**.
///
/// Backwards because each line is re-appended constantly — median 27 occurrences
/// per transcript, max 267 — so a parser taking the first hit reads a stale name;
/// and because `str::Lines` is a `DoubleEndedIterator`, so with a cheap `contains`
/// prefilter the walk stops at the first hit and costs 0.00 ms in the common case.
///
/// Not a tail read: one line in the corpus is 1,227,203 bytes, so a fixed window
/// off the end can contain no newline at all.
///
/// Tolerant of what a file read mid-flush contains — non-JSON lines, a truncated
/// last line, a title field of the wrong type.
pub fn last_title_lines(content: &str) -> TranscriptTitle {
    let mut t = TranscriptTitle::default();
    for line in content.lines().rev() {
        if t.custom.is_some() && t.ai.is_some() && t.prompt.is_some() {
            break;
        }
        if !(line.contains("Title") || line.contains("lastPrompt")) {
            continue;
        }
        let v: serde_json::Value = match serde_json::from_str(line) {
            Ok(v) => v,
            Err(_) => continue,
        };
        for (slot, field) in [
            (&mut t.custom, "customTitle"),
            (&mut t.ai, "aiTitle"),
            (&mut t.prompt, "lastPrompt"),
        ] {
            if slot.is_none() {
                *slot = v[field].as_str().and_then(sanitise_title);
            }
        }
    }
    t
}

/// Locate the transcript file `<session_id>.jsonl` under any project dir.
///
/// Scanning every project dir rather than deriving one from the workspace path
/// is load-bearing: a transcript moves. Entering a git worktree changes the
/// session's cwd, and Claude Code relocates the whole file to the project dir of
/// the new path.
fn find_transcript(session_id: &str) -> Option<std::path::PathBuf> {
    let home = std::env::var_os("HOME")?;
    let base = std::path::PathBuf::from(home).join(".claude/projects");
    let target = format!("{session_id}.jsonl");
    for entry in std::fs::read_dir(&base).ok()? {
        let dir = match entry { Ok(e) => e.path(), Err(_) => continue };
        let f = dir.join(&target);
        if f.is_file() {
            return Some(f);
        }
    }
    None
}

/// Subagent transcripts, which sit in a directory named after the session rather
/// than in the session's own file:
///
/// ```text
/// ~/.claude/projects/<slug>/
/// ├── 55dde7d8-….jsonl
/// └── 55dde7d8-…/subagents/
///     └── agent-aeafe71a469403fc0.jsonl
/// ```
///
/// Missing these hid up to two thirds of a session's spend — in one measured
/// case a single subagent outspent the entire main chain.
///
/// Do not go looking for `isSidechain` instead: it is present on every line of a
/// current transcript and false on all of them. Subagents were moved out to
/// their own files and that marker now finds nothing.
pub(crate) fn subagent_transcripts(transcript: &std::path::Path) -> Vec<std::path::PathBuf> {
    let dir = match (transcript.parent(), transcript.file_stem()) {
        (Some(parent), Some(stem)) => parent.join(stem).join("subagents"),
        _ => return Vec::new(),
    };
    // A session that delegated nothing has no such directory, which is ordinary
    // rather than an error.
    let entries = match std::fs::read_dir(&dir) {
        Ok(e) => e,
        Err(_) => return Vec::new(),
    };
    let mut out: Vec<std::path::PathBuf> = entries
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "jsonl"))
        .collect();
    out.sort();
    out
}

/// What one transcript and its subagents cost, off a buffer already in hand.
///
/// Subagents included, because leaving them out understated a session's spend by
/// up to two thirds — in one measured case a single subagent outspent the entire
/// main chain (#189). One unreadable subagent understates the bill rather than
/// discarding the main chain's figure with it, exactly as `snapshot_from_main`
/// treats the same case.
pub(crate) fn transcript_spend(main: &str, path: &std::path::Path) -> TokenUsage {
    let mut seen = std::collections::HashSet::new();
    let mut spend = TokenUsage::default();
    fold_usage_lines(main, &mut seen, &mut spend);
    for sub in subagent_transcripts(path) {
        if let Ok(content) = std::fs::read_to_string(&sub) {
            fold_usage_lines(&content, &mut seen, &mut spend);
        }
    }
    spend
}

/// Everything one poll tick wants to know about one session.
///
/// `SessionTokens` is wrapped rather than extended: it is the token reading and
/// nothing else, and hanging a name off it would make a measurement carry a
/// label. `tokens: None` keeps its own meaning — the reading is *unavailable*,
/// which is not the same as a session that has spent nothing, and it is why a
/// lost transcript hides the badge instead of drawing four zeroes.
#[derive(Debug, Clone, Default, Serialize)]
pub struct SessionSnapshot {
    pub tokens: Option<SessionTokens>,
    /// Never `Some("")` — see `sanitise_title`. The `null` is the contract.
    pub title: Option<String>,
    #[serde(rename = "titleSource")]
    pub title_source: Option<TitleSource>,
    /// Tool calls in this session's whole conversation, subagents included — the
    /// number the activity button carries, so the panel is worth opening before
    /// it is opened.
    ///
    /// `Option` for the reason `tokens` is: `None` is "there is nothing to read",
    /// and `Some(0)` is "the log is here and this session has made no calls".
    /// Those are two different sentences and one number cannot carry both — the
    /// distinction this whole feature is drawn around.
    pub calls: Option<u32>,
    /// The conversation this session is in now, when a hook has reported one
    /// other than the id the deck launched it with — i.e. after a `/clear`.
    ///
    /// Read off `crate::resume_ids` rather than out of the transcript, and it
    /// rides this batch because the tick is what the frontend already has: the
    /// deck persists it into its layout entry, which is the only copy that
    /// survives a restart and so the only thing auto-restore can resume by
    /// (#199). `None` is a session still in its launch conversation.
    #[serde(rename = "resumeId")]
    pub resume_id: Option<String>,
}

/// One read, one pass, both results — for every requested session at once.
///
/// Batched rather than per-session because the title and the token counts come
/// from the same bytes: a titles-only command beside `session_tokens` would take
/// the tick from N invokes to N+1 and parse every transcript twice.
///
/// **Every requested id gets an entry**, including ids with no transcript, whose
/// entry carries `tokens: null` and no title. `tsconfig.json` has `strict: true`
/// but not `noUncheckedIndexedAccess`, so a dropped key is typed as present on
/// the TS side and becomes a runtime `undefined` with no compile error at the
/// call site. A missing transcript is not an error.
#[tauri::command(async)]
pub async fn session_snapshots(
    session_ids: Vec<String>,
) -> std::collections::HashMap<String, SessionSnapshot> {
    // spawn_blocking per session, then join: the worst case is roughly max-of-N
    // rather than sum-of-N, and the reads are file I/O on a runtime that already
    // carries `rt-multi-thread`.
    let jobs: Vec<_> = session_ids
        .into_iter()
        .map(|id| {
            tokio::task::spawn_blocking(move || {
                let mut snap = read_session_snapshot(&id);
                // Set here rather than inside `read_session_snapshot`, which
                // returns an empty snapshot the moment there is no transcript to
                // read — and a session that was cleared thirty seconds ago is
                // exactly one whose new transcript may not be on disk yet.
                snap.resume_id = crate::resume_ids::get(&id);
                (id, snap)
            })
        })
        .collect();
    let mut out = std::collections::HashMap::new();
    for job in jobs {
        if let Ok((id, snap)) = job.await {
            out.insert(id, snap);
        }
    }
    out
}

/// The blocking half of [`session_snapshots`]: locate the transcript, read it
/// once, and take every answer off that one buffer. A transcript that is missing
/// or unreadable is an empty snapshot — no reading, no title.
fn read_session_snapshot(session_id: &str) -> SessionSnapshot {
    let path = match current_transcript(session_id) {
        Some(p) => p,
        None => return SessionSnapshot::default(),
    };
    let main = match std::fs::read_to_string(&path) {
        Ok(c) => c,
        Err(_) => return SessionSnapshot::default(),
    };
    snapshot_from_main(&main, &subagent_transcripts(&path))
}

/// Which file to read for a deck session: what Claude Code last reported through
/// a hook, else the launch id's own filename.
///
/// The reported path is what makes `/clear` survivable — clearing mints a new
/// session id and a new transcript, so the launch id stops naming the
/// conversation the person is in. The filename scan stays as the fallback, and
/// is still the answer for the whole of a restored tile's life until its first
/// hook arrives.
///
/// The reported path is checked rather than trusted: it is a path from another
/// program, and a transcript can be deleted between the hook and the tick.
pub(crate) fn current_transcript(session_id: &str) -> Option<std::path::PathBuf> {
    if let Some(reported) = crate::transcripts::get(session_id) {
        let path = std::path::PathBuf::from(reported);
        if path.is_file() {
            return Some(path);
        }
    }
    find_transcript(session_id)
}

/// Every answer off the main transcript's one buffer, plus whatever the
/// subagents spent. `seen` is threaded across all of them so one shared set of
/// request ids deduplicates the lot.
fn snapshot_from_main(main: &str, subagents: &[std::path::PathBuf]) -> SessionSnapshot {
    let (title, title_source) = match last_title_lines(main).resolved() {
        Some((t, src)) => (Some(t), Some(src)),
        None => (None, None),
    };
    let mut seen = std::collections::HashSet::new();
    let mut spend = TokenUsage::default();
    // Two sets, because the two folds deduplicate on different ids — see the
    // note on `fold_tool_calls`.
    let mut seen_calls = std::collections::HashSet::new();
    fold_usage_lines(main, &mut seen, &mut spend);
    let mut calls = fold_tool_calls(main, &mut seen_calls);
    let mut counted = 0;
    for sub in subagents {
        // One unreadable subagent understates the bill; it should not discard
        // the main chain's figure along with it.
        if let Ok(content) = std::fs::read_to_string(sub) {
            fold_usage_lines(&content, &mut seen, &mut spend);
            calls += fold_tool_calls(&content, &mut seen_calls);
            counted += 1;
        }
    }
    SessionSnapshot {
        tokens: Some(SessionTokens { context: last_context(main), spend, subagents: counted }),
        title,
        title_source,
        calls: Some(calls),
        // Not a fact about the transcript, and this function only reads one.
        // `session_snapshots` fills it from `resume_ids` after this returns —
        // which is also what gets it onto the snapshot of a session whose new
        // transcript is not on disk yet.
        resume_id: None,
    }
}

#[cfg(test)]
mod config_path_tests {
    use super::{config_files, CONFIG_FILES};

    /// A file that has never been written is reported as absent rather than left
    /// out of the list. The list is what this app keeps ABOUT you, and a person
    /// looking for a file they have not created yet needs to be told it is not
    /// there — not shown a shorter list.
    #[test]
    fn reports_a_missing_file_rather_than_dropping_it() {
        let dir = std::env::temp_dir().join(format!("cowork-cfg-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("ui_state.json"), "{}").unwrap();

        let files = config_files(&dir);
        assert_eq!(files.len(), CONFIG_FILES.len());
        assert!(files.iter().find(|f| f.name == "ui_state.json").unwrap().exists);
        assert!(!files.iter().find(|f| f.name == "skills.json").unwrap().exists);

        std::fs::remove_dir_all(&dir).ok();
    }

    /// Every name is a plain JSON or JSONL file, which is the promise the window
    /// makes when it lists them: a person can read, diff and back one up without
    /// this app's help.
    #[test]
    fn every_file_is_plain_text() {
        for name in CONFIG_FILES {
            assert!(
                name.ends_with(".json") || name.ends_with(".jsonl"),
                "{name} is neither JSON nor JSONL",
            );
        }
    }
}

#[cfg(test)]
mod change_tests {
    use super::merge_changes;

    /// The mark is the worktree's letter when there is one. A file staged and then
    /// edited again reads `MM`, and what a person is looking at is the second M.
    #[test]
    fn takes_the_worktree_letter_when_there_is_one() {
        let files = merge_changes("MM src/app.ts\n", "4\t2\tsrc/app.ts\n");
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].mark, "M");
        assert_eq!(files[0].path, "src/app.ts");
        assert_eq!((files[0].added, files[0].removed), (4, 2));
    }

    /// And the index's when the worktree column is blank — a file staged and not
    /// touched since is a change, and one this would otherwise mark with a space.
    #[test]
    fn falls_back_to_the_index_letter() {
        let files = merge_changes("A  tests/new.test.ts\n", "12\t0\ttests/new.test.ts\n");
        assert_eq!(files[0].mark, "A");
        assert_eq!(files[0].added, 12);
    }

    /// An untracked file has no counts, and 0/0 is the honest answer: `git diff`
    /// has nothing to compare it against, so its length is a number git never
    /// states. It is still a change, and it is still listed.
    #[test]
    fn lists_an_untracked_file_with_no_counts() {
        let files = merge_changes("?? notes.md\n", "");
        assert_eq!(files[0].mark, "?");
        assert_eq!(files[0].path, "notes.md");
        assert_eq!((files[0].added, files[0].removed), (0, 0));
    }

    /// A rename's path is the destination: that is the file that exists now, and
    /// the one a row leads to.
    #[test]
    fn a_rename_reports_where_the_file_went() {
        let files = merge_changes("R  src/old.ts -> src/new.ts\n", "0\t0\tsrc/new.ts\n");
        assert_eq!(files[0].mark, "R");
        assert_eq!(files[0].path, "src/new.ts");
    }

    /// numstat writes `-` for a binary file. Not a parse failure — a zero, beside
    /// the mark that says it changed.
    #[test]
    fn a_binary_file_counts_as_zero_rather_than_failing() {
        let files = merge_changes(" M docs/images/deck.png\n", "-\t-\tdocs/images/deck.png\n");
        assert_eq!(files[0].mark, "M");
        assert_eq!((files[0].added, files[0].removed), (0, 0));
    }

    /// A clean checkout is an empty list, not an error and not a fabricated row.
    #[test]
    fn a_clean_checkout_has_no_files() {
        assert!(merge_changes("", "").is_empty());
    }

    /// numstat carries a path that porcelain does not — a staged deletion whose
    /// entry has already been committed away, say — and the list follows
    /// porcelain: it is the one that says what the working tree looks like now.
    #[test]
    fn numstat_alone_does_not_invent_a_row() {
        assert!(merge_changes("", "3\t1\tsrc/ghost.ts\n").is_empty());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Reveal, never "open with". `open <path>` would hand a `.jsonl` to
    /// whatever is registered for it; the point is to show somebody where the
    /// file is. Argv rather than a shell string, so a path holding a space, a
    /// quote or a newline is one argument and means nothing to any interpreter.
    #[test]
    fn revealing_selects_the_file_rather_than_opening_it() {
        let path = std::path::Path::new("/home/u/.claude/projects/-p/a b'c.jsonl");
        let (program, args) = reveal_argv(path);
        if cfg!(target_os = "macos") {
            assert_eq!(program, "open");
            assert_eq!(args[0], "-R");
            assert_eq!(args[1], "/home/u/.claude/projects/-p/a b'c.jsonl");
        } else if cfg!(windows) {
            assert_eq!(program, "explorer");
            // The path is quoted and the switch is not: Explorer re-parses its
            // own command line and stops recognising `/select` once Rust's
            // quoting has wrapped the two together, which is what happens the
            // moment the path holds a space. `reveal_path` passes this through
            // `raw_arg` so nothing quotes it a second time.
            assert_eq!(args.len(), 1, "{args:?}");
            assert!(args[0].starts_with("/select,\""), "{args:?}");
            assert!(args[0].ends_with('"'), "{args:?}");
        } else {
            // No standard "select this file" on Linux, so the containing folder
            // is the honest approximation rather than a silently different
            // action on some other file.
            assert_eq!(program, "xdg-open");
            assert_eq!(args[0], "/home/u/.claude/projects/-p");
        }
    }

    /// Claude Code owns those files and they legitimately disappear. The UI
    /// disables the control where it can tell in advance; this covers the file
    /// going between the render and the click.
    #[test]
    fn revealing_a_file_that_is_gone_refuses_rather_than_spawning_anything() {
        let err = reveal_file("/nowhere/at/all/missing.jsonl")
            .expect_err("a missing transcript must not reach the file manager");
        assert!(err.contains("no longer there"), "{err}");
    }

    /// A turn as a transcript actually writes it: one line per content block,
    /// each repeating the same `message.usage`. The old fixture had two lines
    /// with no `message.id` and no repeats — a shape that does not occur — which
    /// is why it went on passing while every figure in the app was 2-3x high.
    /// `fold_usage_lines` over a single transcript. Production reads a session's
    /// own file and its subagents into one accumulator, so this shape exists only
    /// to let the tests below state one transcript's total.
    fn sum_usage_lines(content: &str) -> TokenUsage {
        let mut acc = TokenUsage::default();
        fold_usage_lines(content, &mut std::collections::HashSet::new(), &mut acc);
        acc
    }

    fn turn(id: &str, input: u64, output: u64, cc: u64, cr: u64, blocks: &[&str]) -> String {
        blocks
            .iter()
            .map(|b| {
                format!(
                    r#"{{"type":"assistant","message":{{"id":"{id}","content":[{{"type":"{b}"}}],"usage":{{"input_tokens":{input},"output_tokens":{output},"cache_creation_input_tokens":{cc},"cache_read_input_tokens":{cr}}}}}}}"#
                )
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn sum_usage_lines_counts_a_turn_once_however_many_blocks_it_wrote() {
        let content = [
            r#"{"type":"user","message":{"role":"user","content":"hi"}}"#.to_string(),
            turn("msg_a", 10, 5, 100, 200, &["thinking", "text", "tool_use", "tool_use"]),
            "not json at all".to_string(),
            turn("msg_b", 3, 7, 0, 50, &["thinking", "tool_use"]),
        ]
        .join("\n");

        let u = sum_usage_lines(&content);
        assert_eq!(u.input, 13, "two requests, not six lines");
        assert_eq!(u.output, 12);
        assert_eq!(u.cache_creation, 100);
        assert_eq!(u.cache_read, 250);
    }

    #[test]
    fn a_line_without_a_message_id_is_counted_rather_than_dropped() {
        let content = concat!(
            r#"{"type":"assistant","message":{"usage":{"input_tokens":10,"output_tokens":5,"cache_creation_input_tokens":0,"cache_read_input_tokens":0}}}"#, "\n",
            r#"{"type":"assistant","message":{"usage":{"input_tokens":3,"output_tokens":7,"cache_creation_input_tokens":0,"cache_read_input_tokens":0}}}"#, "\n",
        );
        let u = sum_usage_lines(content);
        assert_eq!(u.input, 13, "an unfamiliar shape is not silently discarded");
        assert_eq!(u.output, 12);
    }

    #[test]
    fn one_shared_seen_set_dedupes_across_transcripts() {
        // Subagents fold into the same accumulator as the main chain. Were an id
        // to appear in both, it must still be billed once.
        let mut seen = std::collections::HashSet::new();
        let mut acc = TokenUsage::default();
        fold_usage_lines(&turn("msg_a", 1, 2, 3, 4, &["text"]), &mut seen, &mut acc);
        fold_usage_lines(&turn("msg_a", 1, 2, 3, 4, &["text"]), &mut seen, &mut acc);
        fold_usage_lines(&turn("msg_b", 1, 2, 3, 4, &["text"]), &mut seen, &mut acc);
        assert_eq!(acc.output, 4, "two distinct requests");
    }

    #[test]
    fn sum_usage_lines_empty_is_zero() {
        assert_eq!(sum_usage_lines(""), TokenUsage::default());
    }

    /// A title line is re-appended constantly — median 27 occurrences per
    /// transcript, max 267 — so taking the first hit reads a stale name.
    #[test]
    fn last_title_lines_takes_the_newest_ai_title() {
        let content = concat!(
            r#"{"type":"ai-title","aiTitle":"first name"}"#, "\n",
            r#"{"type":"assistant","message":{"usage":{"input_tokens":1}}}"#, "\n",
            r#"{"type":"ai-title","aiTitle":"second name"}"#, "\n",
        );
        assert_eq!(last_title_lines(content).ai.as_deref(), Some("second name"));
    }

    #[test]
    fn a_custom_title_outranks_an_ai_title() {
        let content = concat!(
            r#"{"type":"custom-title","customTitle":"what the person called it"}"#, "\n",
            r#"{"type":"ai-title","aiTitle":"what the model called it"}"#, "\n",
        );
        let t = last_title_lines(content);
        assert_eq!(t.custom.as_deref(), Some("what the person called it"));
        assert_eq!(t.ai.as_deref(), Some("what the model called it"));
        assert_eq!(
            t.resolved(),
            Some(("what the person called it".to_string(), TitleSource::Custom)),
            "a deliberate human rename wins, even though the two never coexist in practice",
        );
    }

    #[test]
    fn the_last_prompt_is_only_a_fallback() {
        let prompt_only = r#"{"type":"last-prompt","lastPrompt":"put the report together"}"#;
        assert_eq!(
            last_title_lines(prompt_only).resolved(),
            Some(("put the report together".to_string(), TitleSource::Prompt)),
            "23% of sessions never get a title of another kind — this is a primary path",
        );
        let with_ai = format!("{prompt_only}\n{}\n", r#"{"type":"ai-title","aiTitle":"a name"}"#);
        assert_eq!(
            last_title_lines(&with_ai).resolved(),
            Some(("a name".to_string(), TitleSource::Ai)),
        );
    }

    #[test]
    fn a_transcript_with_no_title_lines_yields_nothing() {
        let content = concat!(
            r#"{"type":"user","message":{"role":"user","content":"hi"}}"#, "\n",
            r#"{"type":"assistant","message":{"usage":{"input_tokens":10}}}"#, "\n",
        );
        assert_eq!(last_title_lines(content), TranscriptTitle::default());
        assert_eq!(last_title_lines(content).resolved(), None);
    }

    #[test]
    fn a_title_that_sanitises_to_nothing_is_none_not_empty() {
        let content = concat!(
            r#"{"type":"ai-title","aiTitle":"   "}"#, "\n",
            r#"{"type":"custom-title","customTitle":""}"#, "\n",
        );
        let t = last_title_lines(content);
        assert_eq!(t.ai, None, "whitespace only is absent, not an empty name");
        assert_eq!(t.custom, None);
        assert_eq!(t.resolved(), None);
    }

    #[test]
    fn non_json_lines_are_skipped() {
        let content = concat!(
            r#"{"type":"ai-title","aiTitle":"a name"}"#, "\n",
            "not json at all, but it does mention aiTitle", "\n",
        );
        assert_eq!(last_title_lines(content).ai.as_deref(), Some("a name"));
    }

    /// The file is read while Claude Code is writing it, so the last line can be
    /// half a line.
    #[test]
    fn a_truncated_last_line_does_not_hide_the_previous_title() {
        let content = concat!(
            r#"{"type":"ai-title","aiTitle":"a name"}"#, "\n",
            r#"{"type":"ai-title","aiTi"#,
        );
        assert_eq!(last_title_lines(content).ai.as_deref(), Some("a name"));
    }

    #[test]
    fn an_oversized_title_is_capped_on_a_char_boundary() {
        let long: String = "я".repeat(300);
        let content = format!(r#"{{"type":"ai-title","aiTitle":"{long}"}}"#);
        let name = last_title_lines(&content).ai.expect("a name");
        assert_eq!(name.chars().count(), 120, "chars, never bytes");
        assert!(name.len() > 120, "the cap is not a byte cap — Cyrillic is two bytes a char");
        assert!(std::str::from_utf8(name.as_bytes()).is_ok(), "still valid UTF-8");
    }

    #[test]
    fn control_characters_and_newlines_are_stripped_from_a_title() {
        // A `lastPrompt` carries whatever the person typed, newlines included; a
        // BEL can reach a title through terminal output pasted into a prompt.
        let content = r#"{"type":"last-prompt","lastPrompt":"first line\nsecond\tline\u0007"}"#;
        let name = last_title_lines(content).prompt.expect("a name");
        assert_eq!(name, "first line second line", "one line, whitespace runs collapsed");
        assert!(!name.chars().any(char::is_control), "no control character survives");
    }

    /// A single fixture, both facts. A future split back into two reads — one for
    /// the tokens, one for the title — fails here.
    #[test]
    fn usage_and_title_come_from_one_pass_over_one_buffer() {
        let content = [
            turn("msg_one", 10, 5, 0, 0, &["text"]),
            r#"{"type":"ai-title","aiTitle":"the sales report"}"#.to_string(),
        ]
        .join("\n");
        let snap = snapshot_from_main(&content, &[]);
        let tokens = snap.tokens.expect("a reading");
        assert_eq!(tokens.spend.input, 10);
        assert_eq!(tokens.spend.output, 5);
        assert_eq!(snap.title.as_deref(), Some("the sales report"));
        assert_eq!(snap.title_source, Some(TitleSource::Ai));
    }

    /// `tsconfig.json` has `strict: true` but not `noUncheckedIndexedAccess`, so a
    /// dropped key is typed as present on the TS side and becomes a runtime
    /// `undefined` with no compile error at the call site.
    #[tokio::test]
    async fn every_requested_session_gets_an_entry() {
        let ids: Vec<String> = ["no-such-a", "no-such-b", "no-such-c"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let out = session_snapshots(ids.clone()).await;
        assert_eq!(out.len(), 3);
        for id in &ids {
            assert!(out.contains_key(id), "{id} was dropped from the batch");
        }
    }

    /// The whole point of the reported path: after `/clear` the launch id names
    /// a file that will never grow again, and the tile has to follow the
    /// conversation the person is actually in.
    #[test]
    fn a_reported_transcript_wins_over_the_launch_id_filename() {
        let dir = tempfile::tempdir().expect("a temp dir");
        let cleared = dir.path().join("after-clear.jsonl");
        std::fs::write(
            &cleared,
            [
                turn("msg_after_clear", 7, 0, 0, 0, &["text"]),
                r#"{"type":"ai-title","aiTitle":"The topic after clearing"}"#.to_string(),
            ]
            .join("\n"),
        )
        .expect("write");

        let session = "sess-cleared-fixture";
        crate::transcripts::record(session, cleared.to_str().expect("utf-8 path"));
        assert_eq!(current_transcript(session).as_deref(), Some(cleared.as_path()));

        let snap = read_session_snapshot(session);
        assert_eq!(snap.title.as_deref(), Some("The topic after clearing"));
        assert_eq!(snap.tokens.expect("a reading").spend.input, 7);
        crate::transcripts::forget(session);
    }

    /// A path from another program, and a transcript can be deleted between the
    /// hook and the tick — so it is checked, not trusted.
    #[test]
    fn a_reported_path_that_no_longer_exists_falls_back_to_the_scan() {
        let session = "sess-vanished-fixture";
        crate::transcripts::record(session, "/nowhere/at/all/gone.jsonl");
        // No transcript under HOME for this id either, so the fallback finds
        // nothing — the point is that it does not read the dead path.
        assert_eq!(current_transcript(session), None);
        assert_eq!(read_session_snapshot(session).title, None);
        crate::transcripts::forget(session);
    }

    #[test]
    fn a_session_nobody_reported_still_resolves_by_its_launch_id() {
        // A restored tile, before its first hook: the filename scan is the only
        // answer there is, and it must still be reached.
        assert_eq!(current_transcript("sess-never-reported-fixture"), None);
    }

    #[tokio::test]
    async fn a_missing_transcript_is_not_an_error() {
        let out = session_snapshots(vec!["no-transcript-anywhere".to_string()]).await;
        let snap = out.get("no-transcript-anywhere").expect("an entry");
        // An entry, and an empty one: `tokens: None` says the reading is
        // unavailable, which a tile draws as no badge rather than as four zeroes.
        assert!(snap.tokens.is_none(), "unavailable, not zero");
        assert_eq!(snap.title, None);
        assert_eq!(snap.title_source, None);
    }

    #[test]
    fn a_title_field_of_the_wrong_type_is_ignored() {
        let content = concat!(
            r#"{"type":"ai-title","aiTitle":"a name"}"#, "\n",
            r#"{"type":"ai-title","aiTitle":{"text":"an object"}}"#, "\n",
            r#"{"type":"custom-title","customTitle":42}"#, "\n",
        );
        let t = last_title_lines(content);
        assert_eq!(t.ai.as_deref(), Some("a name"), "the wrong type is skipped, not fatal");
        assert_eq!(t.custom, None);
    }

    /// The exact arithmetic behind a terminal reading of 83 682, from the last
    /// request of a real session. The `output` term is the one a reimplementation
    /// tends to drop.
    #[test]
    fn last_context_is_the_prompt_sent_plus_the_response_returned() {
        let content = [
            turn("msg_earlier", 1, 998, 691, 80_333, &["thinking", "text"]),
            turn("msg_last", 2, 1535, 124, 82_021, &["thinking", "tool_use", "tool_use"]),
        ]
        .join("\n");
        assert_eq!(last_context(&content), Some(83_682));
    }

    /// The layout the app has to walk: a session's own file, and its subagents
    /// in a directory named after it rather than beside it.
    /// A tool call is counted once per id, and a line the fold does not
    /// understand costs nothing.
    #[test]
    fn tool_calls_are_counted_once_per_id_across_a_sessions_buffers() {
        let mut seen = std::collections::HashSet::new();
        let main = concat!(
            r#"{"type":"assistant","message":{"content":[{"type":"tool_use","id":"t1","name":"Bash"}]}}"#, "\n",
            r#"{"type":"assistant","message":{"content":[{"type":"tool_use","id":"t1","name":"Bash"}]}}"#, "\n",
            r#"{"type":"assistant","message":{"content":[{"type":"tool_use","id":"t2","name":"Read"}]}}"#, "\n",
            r#"{"type":"user","message":{"content":"a sentence, not an array"}}"#, "\n",
            "not json at all", "\n",
        );
        assert_eq!(fold_tool_calls(main, &mut seen), 2);

        // A subagent's own calls add to the same total against the same set.
        let sub = concat!(
            r#"{"type":"assistant","message":{"content":[{"type":"tool_use","id":"t3","name":"Grep"}]}}"#, "\n",
        );
        assert_eq!(fold_tool_calls(sub, &mut seen), 1);
    }

    /// `None` is not zero. A snapshot with no transcript says nothing about
    /// calls; one off an empty transcript says there have been none.
    #[test]
    fn no_transcript_leaves_the_call_count_unsaid_rather_than_at_zero() {
        assert_eq!(SessionSnapshot::default().calls, None);
        assert_eq!(snapshot_from_main("", &[]).calls, Some(0));
    }

    #[test]
    fn subagent_transcripts_are_found_in_the_directory_named_after_the_session() {
        let root = tempfile::tempdir().unwrap();
        let slug = root.path().join("-Users-someone-project");
        let subs = slug.join("55dde7d8").join("subagents");
        std::fs::create_dir_all(&subs).unwrap();
        let transcript = slug.join("55dde7d8.jsonl");
        std::fs::write(&transcript, "").unwrap();
        std::fs::write(subs.join("agent-bbb.jsonl"), "").unwrap();
        std::fs::write(subs.join("agent-aaa.jsonl"), "").unwrap();
        // Not a transcript; the app should not try to parse it.
        std::fs::write(subs.join("notes.txt"), "").unwrap();

        let found = subagent_transcripts(&transcript);
        let names: Vec<String> =
            found.iter().map(|p| p.file_name().unwrap().to_string_lossy().into()).collect();
        assert_eq!(names, ["agent-aaa.jsonl", "agent-bbb.jsonl"], "sorted, .jsonl only");
    }

    #[test]
    fn a_session_that_delegated_nothing_has_no_subagents_directory_and_that_is_fine() {
        let root = tempfile::tempdir().unwrap();
        let transcript = root.path().join("55dde7d8.jsonl");
        std::fs::write(&transcript, "").unwrap();
        assert!(subagent_transcripts(&transcript).is_empty());
    }

    #[test]
    fn last_context_is_absent_before_the_first_request() {
        assert_eq!(last_context(""), None);
        assert_eq!(
            last_context(r#"{"type":"user","message":{"role":"user","content":"hi"}}"#),
            None,
            "a session that has yet to ask anything has no window to report",
        );
    }

    #[test]
    fn git_status_reports_branch_and_dirty() {
        use std::process::Command;
        let dir = std::env::temp_dir().join(format!("cowork-git-{}-{:?}", std::process::id(), std::time::SystemTime::now()));
        std::fs::create_dir_all(&dir).unwrap();
        let cwd = dir.to_str().unwrap();
        let run = |args: &[&str]| { Command::new("git").arg("-C").arg(cwd).args(args).output().unwrap(); };
        run(&["init"]);
        run(&["config", "user.email", "t@t"]);
        run(&["config", "user.name", "t"]);
        std::fs::write(dir.join("a.txt"), "hi").unwrap();
        run(&["add", "."]);
        run(&["commit", "-m", "init"]);

        let clean = git_status_in(cwd);
        assert!(clean.branch.is_some(), "committed repo must report a branch");
        assert!(!clean.dirty, "just-committed repo is clean");

        std::fs::write(dir.join("b.txt"), "new").unwrap(); // untracked → dirty
        let dirty = git_status_in(cwd);
        assert!(dirty.dirty, "untracked file makes it dirty");

        let non_repo = git_status_in(std::env::temp_dir().to_str().unwrap());
        // temp_dir itself is not a repo (usually); branch None. Tolerate either but dirty must be false when branch is None.
        if non_repo.branch.is_none() { assert!(!non_repo.dirty); }
    }

    #[test]
    fn linux_distro_id_is_taken_from_os_release() {
        let sample = "NAME=\"Ubuntu\"\nID=ubuntu\nID_LIKE=debian\nVERSION_ID=\"24.04\"\n";
        assert_eq!(parse_os_release_id(sample).as_deref(), Some("ubuntu"));
        assert_eq!(parse_os_release_id("ID=fedora\n").as_deref(), Some("fedora"));
        assert_eq!(parse_os_release_id("ID=\"opensuse-tumbleweed\"\n").as_deref(), Some("opensuse-tumbleweed"));
        assert_eq!(parse_os_release_id("NAME=\"Weird\"\n"), None);
        assert_eq!(parse_os_release_id(""), None);
        // `ID_LIKE` must not win: `strip_prefix("ID=")` does not match it.
        assert_eq!(parse_os_release_id("ID_LIKE=debian\nID=pop\n").as_deref(), Some("pop"));
    }

    /// Which commands are allowed to run on the thread that paints the window.
    ///
    /// Not a style list — a list of things fast enough that arrival order is worth
    /// more than the microseconds, plus the four session commands where arrival
    /// order *is* the feature. The reasoning is at the top of this file.
    /// `session_tokens` used to sit here as "one file read". Its successor
    /// `session_snapshots` opens a transcript *and* every subagent transcript
    /// beside it — fifty of them on a delegation-heavy session — for every open
    /// session at once, so it carries `(async)` like everything else that does
    /// real I/O.
    const MAIN_THREAD_COMMANDS: [&str; 16] = [
        // One lock, one insert, one wake. It also must not be async: a window
        // announcing itself cannot be allowed to race the window it announces.
        "window_ready",
        "list_workspaces",
        "save_workspace",
        "remove_workspace",
        "list_skills",
        "save_skill",
        "remove_skill",
        "load_schedule_state",
        "schedule_ack",
        "scheduler_ready",
        "load_layout",
        "save_layout",
        "load_terminals",
        "save_terminals",
        "load_ui_state",
        "save_ui_state",
    ];
    /// The same, for the four that must not be reordered — kept apart from the list
    /// above because these are the ones where moving a command off the main thread
    /// would be a *correctness* bug rather than merely unnecessary.
    const ORDERED_COMMANDS: [&str; 9] = [
        "start_session",
        "start_command_session",
        "write_session",
        "resize_session",
        "close_session",
        // Two flag writes and an `exit`. On the main thread because the answer
        // to "may I quit" must not overtake the question.
        "start_shell_session",
        "quit_confirmed",
        "quit_cancelled",
        "host_platform",
    ];

    /// A synchronous `#[tauri::command]` runs on the main thread, and on Linux that
    /// is the thread painting the WebView — so one that shells out freezes the
    /// window for as long as it takes. Every such command carries `(async)`; this is
    /// what makes "every" true rather than aspirational, because the failure is
    /// invisible in a unit test and looks like a frontend problem in the app.
    ///
    /// Written as an allow-list rather than a scan for `Command::new`: the blocking
    /// call is usually three helpers deep, and a check that followed it there would
    /// pass the moment somebody added a fourth. Adding a command now forces a
    /// decision — carry the attribute, or say here why it need not.
    #[test]
    fn every_command_that_can_block_runs_off_the_main_thread() {
        let files = [
            include_str!("commands.rs"),
            include_str!("tasks_cmd.rs"),
        ];
        let mut on_main = Vec::new();
        for src in files {
            for (i, line) in src.lines().enumerate() {
                if line.trim() != "#[tauri::command]" {
                    continue;
                }
                // The declaration is the next line; `pub fn name(`.
                let next = src.lines().nth(i + 1).unwrap_or("");
                let name = next
                    .trim()
                    .strip_prefix("pub fn ")
                    .and_then(|r| r.split('(').next())
                    .unwrap_or(next.trim());
                on_main.push(name.to_string());
            }
        }
        let allowed: Vec<&str> =
            MAIN_THREAD_COMMANDS.iter().chain(ORDERED_COMMANDS.iter()).copied().collect();
        let unexpected: Vec<&String> =
            on_main.iter().filter(|n| !allowed.contains(&n.as_str())).collect();
        assert!(
            unexpected.is_empty(),
            "these commands are synchronous, so they run on the thread that paints the \
             window: {unexpected:?}. Either add `(async)` — see the note at the top of \
             commands.rs — or add the name to MAIN_THREAD_COMMANDS with a reason.",
        );
        // The other direction: an allow-list nothing matches has stopped guarding
        // anything, which is how a rename turns this test green and useless.
        for name in allowed {
            assert!(
                on_main.iter().any(|n| n == name),
                "{name} is on the main-thread allow-list but is no longer a synchronous \
                 command — was it renamed, removed, or given `(async)`?",
            );
        }
    }
}
