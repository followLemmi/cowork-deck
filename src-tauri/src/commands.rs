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

use cowork_core::core::auth::SessionAuth;
use cowork_core::core::github::IssueTotalsView;
use cowork_core::core::launch::{which_claude, LaunchRequest, ShellStart};
use cowork_core::core::platform::{self, HostPlatform};
use cowork_core::core::schedule::ScheduleView;
use cowork_core::core::sessions::CaptureOnClose;
use cowork_core::core::transcript::{self, SessionSnapshot};
use cowork_core::core::worktrees::WorktreeAdded;
use cowork_core::core::Core;
use cowork_core::gh;
use cowork_core::model::{
    ConfigPaths, GitChanges, GitStatus, SessionEntry, Skill, UiState, UiStatePatch, Workspace,
};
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

#[tauri::command]
pub fn load_schedule_state(
    state: State<AppState>,
) -> std::collections::HashMap<String, ScheduleView> {
    state.core.load_schedule_state()
}

#[tauri::command]
pub fn schedule_ack(
    state: State<AppState>,
    skill_id: String,
    occurrence_ms: i64,
    outcome: String,
    workspace_id: Option<String>,
) -> Result<(), String> {
    state.core.schedule_ack(skill_id, occurrence_ms, outcome, workspace_id)
}

#[tauri::command(async)]
pub fn list_runs(
    state: State<AppState>,
    workspace_id: Option<String>,
    skill_id: Option<String>,
) -> Vec<cowork_core::runs::RunRecord> {
    state.core.list_runs(workspace_id, skill_id)
}

#[tauri::command(async)]
pub fn delete_skill_history(
    state: State<AppState>,
    skill_id: String,
    workspace_id: Option<String>,
) -> Result<(), String> {
    state.core.delete_skill_history(skill_id, workspace_id)
}


#[tauri::command(async)]
pub fn reveal_path(state: State<'_, AppState>, path: String) -> Result<(), String> {
    state.core.reveal_path(path)
}


#[tauri::command]
pub fn scheduler_ready(state: State<AppState>) {
    state.core.scheduler_ready()
}


#[tauri::command]
pub fn host_platform() -> HostPlatform {
    platform::host_platform()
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
) -> Result<cowork_core::gh_pr::DiffFile, String> {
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
) -> Result<Vec<cowork_core::gh_pr::PullRequest>, String> {
    state.core.pr_list(workspace_id)
}

#[tauri::command(async)]
pub fn pr_detail(
    state: State<AppState>,
    workspace_id: String,
    number: u64,
) -> Result<cowork_core::gh_pr::PrDetail, String> {
    state.core.pr_detail(workspace_id, number)
}

#[tauri::command(async)]
pub fn pr_diff(
    state: State<AppState>,
    workspace_id: String,
    number: u64,
) -> Result<cowork_core::gh_pr::PrDiff, String> {
    state.core.pr_diff(workspace_id, number)
}

#[tauri::command(async)]
pub fn pr_merge_options(
    state: State<AppState>,
    workspace_id: String,
) -> Result<cowork_core::gh_pr::MergeOptions, String> {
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
pub fn load_terminals(state: State<AppState>) -> cowork_core::model::TerminalLayout {
    state.core.terminals()
}

#[tauri::command]
pub fn save_terminals(state: State<AppState>, layout: cowork_core::model::TerminalLayout) -> Result<(), String> {
    state.core.save_terminals(&layout)
}

#[tauri::command(async)]
pub async fn session_activity(
    state: State<'_, AppState>, session_ids: Vec<String>,
) -> Result<std::collections::HashMap<String, cowork_core::activity::model::ActivityRoll>, String> {
    cowork_core::activity::session_activity(&state, session_ids).await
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

#[tauri::command(async)]
pub fn usage_snapshot(state: State<AppState>, force: bool) -> Vec<cowork_core::usage::model::AiUsage> {
    state.core.usage_snapshot(force)
}

#[tauri::command(async)]
pub fn usage_clear_observed(state: State<AppState>, provider: String) {
    state.core.usage_clear_observed(provider)
}


#[tauri::command(async)]
pub fn git_status(state: State<'_, AppState>, cwd: String) -> GitStatus {
    state.core.git_status(cwd)
}

#[tauri::command(async)]
pub fn config_paths(state: State<AppState>) -> ConfigPaths {
    state.core.config_paths()
}

#[tauri::command(async)]
pub fn worktree_files(state: State<'_, AppState>, cwd: String) -> Vec<String> {
    state.core.worktree_files(cwd)
}

#[tauri::command(async)]
pub fn git_changes(state: State<'_, AppState>, cwd: String) -> GitChanges {
    state.core.git_changes(cwd)
}


#[tauri::command(async)]
pub async fn session_snapshots(
    session_ids: Vec<String>,
) -> std::collections::HashMap<String, SessionSnapshot> {
    transcript::session_snapshots(session_ids).await
}


#[cfg(test)]
mod tests {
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
