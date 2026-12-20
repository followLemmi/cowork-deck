#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod activity;
mod model;
mod store;
mod sync;
mod sync_cmd;
mod gh;
mod gh_pr;
mod hooks;
mod instance;
mod listener;
mod memory;
mod pty;
mod commands;
mod events;
mod run_journal;
mod runs;
mod scheduler;
mod tasks_cmd;
mod resume_ids;
mod session_cwd;
mod transcripts;
mod tauri_sink;
mod tray;
mod usage;
mod which;
mod ownership;
mod reachable;
mod windows;
use cowork_deck::tasks;

use commands::AppState;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use tauri::Manager;
use tauri_plugin_window_state::StateFlags;

fn reporter_name() -> &'static str {
    if cfg!(windows) { "cowork_report.exe" } else { "cowork_report" }
}

/// Resolve the reporter binary path by probing an ordered list of candidate
/// locations, returning the first that exists. Order: next to the current exe
/// (bundled sidecar / release build), then the sibling `release` dir (so
/// `tauri dev`, whose exe lives in `target/debug`, still finds a staged
/// reporter). Falls back to the exe-adjacent path so bundled behavior is
/// unchanged when nothing is found.
fn resolve_reporter_path(exe_dir: &Path, name: &str, exists: impl Fn(&Path) -> bool) -> PathBuf {
    let candidates = [
        exe_dir.join(name),
        exe_dir.join("..").join("release").join(name),
    ];
    for c in &candidates {
        if exists(c) {
            return c.clone();
        }
    }
    candidates[0].clone()
}

fn reporter_path() -> String {
    let exe = std::env::current_exe().unwrap_or_default();
    let dir = exe.parent().map(|p| p.to_path_buf()).unwrap_or_default();
    resolve_reporter_path(&dir, reporter_name(), |p| p.exists())
        .to_string_lossy()
        .to_string()
}

fn task_bin_name() -> &'static str {
    if cfg!(windows) { "cowork_task.exe" } else { "cowork_task" }
}

fn task_bin_path() -> String {
    let exe = std::env::current_exe().unwrap_or_default();
    let dir = exe.parent().map(|p| p.to_path_buf()).unwrap_or_default();
    resolve_reporter_path(&dir, task_bin_name(), |p| p.exists())
        .to_string_lossy()
        .to_string()
}

/// Whether the app may go now, and the one place that decides it.
///
/// Returns true when there is nothing running inside any session. When there is,
/// the first attempt is refused and the deck is asked to put the question to the
/// person — the same discipline as the worktree guards in `commands.rs`, which
/// refuse rather than destroy when they cannot prove there is nothing to lose.
///
/// The flag is the escape hatch, and it is why this asks at most once per
/// unanswered question: if the window is wedged and never answers, a second
/// quit gesture goes straight through. An app that cannot be quit would be a
/// worse defect than the one this prevents. A cancelled quit disarms it
/// (`quit_cancelled`), so the next attempt asks again.
fn ready_to_quit(app: &tauri::AppHandle) -> bool {
    let state = match app.try_state::<AppState>() {
        Some(s) => s,
        None => return true,
    };
    let work = state.pty.live_work();
    if work.is_empty() {
        return true;
    }
    // Nobody left to ask. `app://quit-blocked` is a question the main window puts
    // to the person, so with that window gone the refusal below could never be
    // lifted: the app would be a running process with no interface, which is the
    // half of #349 that outlived the vanishing window. Losing the question is the
    // lesser harm, and every session dies at `RunEvent::Exit` either way.
    if app.get_webview_window(windows::MAIN).is_none() {
        return true;
    }
    if state.quit_asked.swap(true, Ordering::SeqCst) {
        return true;
    }
    state.events.quit_blocked(work);
    false
}

fn main() {
    tauri::Builder::default()
        // First, and the ordering is the whole of it: plugins are initialised in
        // `Builder::build`, and the window declared in `tauri.conf.json` is
        // created later, when the event loop reports ready. A second launch
        // therefore exits from inside this call — before a window, before the
        // run journal is swept, before anything below has run at all (#361).
        .plugin(instance::plugin())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_dialog::init())
        // Geometry survives a restart; visibility does not, and the flag saying
        // so is load-bearing rather than tidy. The plugin's restore runs
        // `show()` *and* `set_focus()` on every window it manages, including one
        // with no saved entry — so a window the app means to bring up hidden, or
        // to bring up behind whatever the person is working in, would arrive in
        // front of them holding the keyboard. Whether a window is up is the
        // app's answer to give; the plugin is here to remember where it was and
        // how big it was.
        //
        // The floating pill was what first made this necessary (#394 removed it),
        // but the rule is not about the pill: a workspace window restored by
        // `open_workspace_window` is shown deliberately, once, by the code that
        // opens it.
        .plugin(
            tauri_plugin_window_state::Builder::default()
                .with_state_flags(StateFlags::all() & !StateFlags::VISIBLE)
                // The tray panel is the one window whose position is not a
                // choice anybody made: it is placed under the status-area icon
                // every time it opens, and its height follows its content. A
                // remembered geometry would be applied at launch and then
                // overwritten on the first click, which is a restore that only
                // ever produces one wrong frame.
                .with_denylist(&[windows::TRAY])
                .build(),
        )
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init())
        // What carries an `https://` out of the webview and into the person's own
        // browser. Without it a link is inert: this window has no `_blank` target
        // to navigate to, so an anchor's click is dropped and nothing at all
        // happens (#252). The capability grants `open-url` only, scoped to
        // `http`/`https` — `open-path` would let a URL out of a pull request
        // description name a file to run.
        .plugin(tauri_plugin_opener::init())
        .setup(|app| {
            let handle = app.handle().clone();
            let events: events::Events =
                std::sync::Arc::new(tauri_sink::TauriSink::new(handle.clone()));

            // Config dir for the store. Everything below is rooted here — the
            // store, the journal, the memory corpus, the single-instance claim
            // — so there is nothing to degrade to and this is the one place a
            // failure is fatal. An error rather than a panic, though: `setup`
            // returns `Result`, and Tauri reports what comes out of it, where a
            // panic here gave a backtrace naming this line and nothing a person
            // could act on (#463).
            let dir = match app.path().app_config_dir() {
                Ok(d) => d,
                Err(e) => {
                    return Err(format!(
                        "cowork-deck cannot find a configuration directory to use, and \
                         everything it remembers lives in one: {e}. On Linux this is \
                         $XDG_CONFIG_HOME or ~/.config; on macOS ~/Library/Application \
                         Support.",
                    )
                    .into());
                }
            };
            let store = store::Store::new(dir.clone());

            // A scheduled scenario now runs only in the workspace it is pinned
            // to (#249). Schedules written before that rule may have no pin, so
            // they acquire the stored active workspace — the very one the old
            // fallback would have picked on this machine — before anything reads
            // `skills.json`: the scheduler's first catch-up tick is one of those
            // readers, and a schedule owed a run must not miss it over a pin the
            // migration was going to give it a moment later.
            scheduler::migrate_pins(&store);

            // Before the listener, and long before the frontend can launch
            // anything: a hook or a PTY exit arriving with the journal unwired
            // would be a run nobody recorded. `sweep_and_compact` then closes
            // whatever a crash left open — nothing has a live PTY behind it at
            // this point, so every record still `running` is one of those.
            run_journal::init(dir.clone(), events.clone());
            run_journal::sweep_and_compact();

            // Same reasoning one line up, for the same kind of fact: a limit
            // observed before the last quit has to be back before the first
            // snapshot is asked for, or the block opens saying "unknown" about
            // something the app already knew. Records whose reset has passed are
            // dropped on the way in.
            usage::observed::restore(dir.clone(), chrono::Utc::now().timestamp_millis());

            // And once more for the same reason, about the queue that carries
            // the memory of a closed session. `recover_wrapup_queue` puts back
            // whatever a crash left mid-job — sound only here, before the
            // frontend can close a tile, because nothing has a job in flight at
            // this point and so every `running` job on disk is one of those.
            memory::init(dir.clone(), events.clone());
            memory::recover_wrapup_queue();
            // And then drain it, on a thread of its own. Whatever was queued
            // before the last quit is summarised while the window opens rather
            // than before it — #35 is explicit that memory stays off the session
            // launch path, and a summary is worth none of that delay.
            memory::spawn_drain();
            // And bring the index up to date with whatever is already on disk —
            // notes this machine wrote before the last quit, and notes that
            // arrived from another machine through sync. Its own thread, guarded
            // against overlapping the drain's own reindex.
            memory::spawn_reindex();

            // Start the status listener on the tokio runtime Tauri provides.
            //
            // A bind that fails is not fatal, and used to be (#463): a firewall
            // or a security product that forbids a loopback listener took the
            // whole app down with `expect("listener bind")`, on a machine where
            // every terminal would have worked. Port 0 is the "no listener"
            // value, and it degrades along a path the app already has — the
            // reporter's `TcpStream::connect` to port 0 fails at once and it
            // exits quietly, exactly as it does when the app is not running, so
            // a tile's state label stays `idle` while the terminal under it is
            // unaffected. That is the graceful degradation the README
            // documents, reached by one more route.
            let listener_events = events.clone();
            let port = tauri::async_runtime::block_on(async move {
                listener::start_listener(move |session, state| {
                    commands::report_state(&*listener_events, session, state);
                })
                .await
            })
            .unwrap_or_else(|e| {
                eprintln!(
                    "warning: could not listen on 127.0.0.1 ({e}). Sessions will run, but \
                     nothing will report their state: every tile will read `idle`, \
                     notifications and the waiting count will stay empty, and a session \
                     will not be handed what memory has on its prompt.",
                );
                0
            });
            // And now the guard can say where to knock. Until this line the
            // claim on the config directory names a pid and nothing else, so a
            // second launch in the meantime exits without focusing anything —
            // which is a launch that quietly does nothing, not a second app.
            instance::publish_port(&dir, port);

            let scheduler_ready = std::sync::Arc::new(tokio::sync::Notify::new());
            // One flag, held by both the state and the Claude provider inside the
            // registry, so a settings change reaches the provider without
            // rebuilding it.
            let reported_flag = std::sync::Arc::new(AtomicBool::new(
                store.ui_state().usage_reported,
            ));
            app.manage(AppState {
                events: events.clone(),
                store: Mutex::new(store),
                pty: pty::PtyManager::new(),
                listener_port: port,
                reporter_path: reporter_path(),
                task_bin_path: task_bin_path(),
                scheduler_ready: scheduler_ready.clone(),
                watchers: std::sync::Arc::new(tasks::watch::TaskWatchers::new()),
                gh_tokens: Mutex::new(std::collections::HashMap::new()),
                gh_repos: Mutex::new(std::collections::HashMap::new()),
                session_envs: Mutex::new(std::collections::HashMap::new()),
                shells: Mutex::new(std::collections::HashSet::new()),
                quit_asked: AtomicBool::new(false),
                issue_open_counts: Mutex::new(std::collections::HashMap::new()),
                windows_ready: std::sync::Arc::new(windows::WindowReady::default()),
                session_owners: ownership::SessionOwners::default(),
                // On by default: it spends no quota and reads no credential (see
                // `usage::reported`). The person's own setting is applied a moment
                // later, once `ui_state.json` has been read — starting from the
                // stored value would mean reading that file twice.
                usage_reported: reported_flag.clone(),
                usage: std::sync::Arc::new(usage::registry(reported_flag)),
            });

            // Scheduled scenarios: the backend decides *when* and emits
            // `schedule://fire`; the frontend launches the session.
            tauri::async_runtime::spawn(async move {
                scheduler::run(events, dir, scheduler_ready).await;
            });

            // Memory and configuration sync, if it has been switched on. A
            // detached thread and never awaited: the window opens and sessions
            // restore whether or not the network answers, which is the same rule
            // #35 set for memory generally — it stays off the launch path.
            sync_cmd::spawn(handle.clone());

            // The status-area icon and the menu behind it. Put up here and never
            // taken down: the point of the surface is that it is there when the
            // window is not, and it survives a restart because it is built in
            // setup rather than by anything the frontend does.
            //
            // What the menu SAYS arrives later, from the deck, through
            // `tray::tray_update` — this file's job is only to exist. See
            // ADR-0013 for why the panel is a native menu and why its rows are
            // composed in the webview.
            if let Err(e) = tray::install(&handle) {
                eprintln!("error: failed to create the status-area icon ({e})");
            }

            Ok(())
        })
        .on_window_event(|window, event| {
            // The dock badge is a way of telling somebody who is not looking at
            // the deck. While they are looking, it has nothing to say — so focus
            // clears it, and a report arriving while the window is in front does
            // not put it back (`tray::badge_count`). Only the main window counts:
            // a workspace window is a place sessions live, not the deck.
            if let tauri::WindowEvent::Focused(focused) = event {
                if window.label() == windows::MAIN {
                    tray::set_focused(window.app_handle(), *focused);
                }
                // And the panel behind the status-area icon goes when it loses
                // the keyboard, which is the only way a window with no chrome
                // can be dismissed by clicking away from it. It is focusable for
                // exactly this reason — see `tray::build_panel`.
                if window.label() == windows::TRAY && !*focused {
                    tray::panel_blurred(window.app_handle());
                }
            }
            // `Destroyed`, not `CloseRequested`: the latter is preventable and
            // also fires while the runtime tears everything down at quit, so a
            // window that refused to close would be marked gone while it is
            // still listening. A label is reusable — the same workspace pulled
            // out twice — and the second window has its own listeners to attach,
            // so the first one's readiness must not be inherited.
            if let tauri::WindowEvent::Destroyed = event {
                if let Some(state) = window.try_state::<AppState>() {
                    state.windows_ready.forget(window.label());
                    // Ownership only. The sessions this window held are **not**
                    // ended — closing a window returns its workspace and never
                    // costs a session, so they become unowned here and wait to
                    // be re-homed (#245). Anything this window still sends is
                    // refused from this moment, which is the point.
                    state.session_owners.release_window(window.label());
                }
                // And tell the other windows, because none of them can see this
                // happen. `Destroyed` rather than `CloseRequested` for the same
                // reason the two clears above use it: the latter is preventable
                // and also fires while the runtime tears everything down at quit,
                // so a window that refused to close would be announced as gone
                // while it is still on screen and still listening.
                tauri_sink::window_gone(window.app_handle(), window.label());
                // And when the window that has gone is the main one, the app goes
                // with it. The runtime exits of its own accord only when the
                // *last* window is destroyed, and a workspace window pulled out
                // of the deck outlives the main one — so without this, closing
                // the deck left a process holding its sync loop, its schedulers
                // and its watchers behind a window pinned to one project, whose
                // sessions `CloseRequested` below has just killed. A relaunch
                // then stacked a second instance beside it rather than replacing
                // it (#349).
                //
                // #349's own reason was the floating pill, which was never
                // destroyed and so kept the count of live windows off zero for
                // ever. #394 removed the pill; this stays because workspace
                // windows do the same thing for as long as one is open, and
                // because "the deck closed" meaning "the app quit" is a decision
                // rather than a consequence of how many windows happen to be up.
                //
                // Whatever ended the window, and not only a close the person
                // asked for: a webview that died under the main window leaves
                // exactly the same orphan, and this is the one handler both paths
                // pass through. `CloseRequested` below already treats the main
                // window closing as the app quitting — it kills every session in
                // every workspace — so this is that decision carried out rather
                // than a new one.
                if window.label() == windows::MAIN {
                    window.app_handle().exit(0);
                }
            }
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                // The label check is load-bearing and its absence is invisible
                // from the frontend. `AppState` is app-level, so this handler
                // resolves the same PTY manager whichever window sent the event
                // — and the app has other windows: one per workspace pulled out
                // of the deck. Closing one of those returns its workspace and
                // must never cost a session, least of all a session in a
                // workspace it has nothing to do with (#245). Without the check,
                // its close button — or a Linux compositor's delete-event — would
                // kill every session in every workspace.
                if window.label() != windows::MAIN {
                    return;
                }
                if !ready_to_quit(window.app_handle()) {
                    api.prevent_close();
                    return;
                }
                if let Some(state) = window.try_state::<AppState>() {
                    state.pty.kill_all();
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::list_workspaces,
            commands::save_workspace,
            commands::remove_workspace,
            commands::list_skills,
            commands::save_skill,
            commands::remove_skill,
            commands::claude_available,
            commands::prepare_workspace,
            commands::quit_confirmed,
            commands::quit_cancelled,
            commands::start_session,
            commands::start_shell_session,
            commands::session_jobs,
            commands::load_terminals,
            commands::save_terminals,
            commands::write_session,
            commands::resize_session,
            commands::close_session,
            commands::window_ready,
            commands::claim_session,
            commands::open_workspace_window,
            commands::load_layout,
            commands::save_layout,
            commands::load_ui_state,
            commands::save_ui_state,
            commands::git_status,
            commands::git_changes,
            commands::worktree_files,
            commands::config_paths,
            commands::session_snapshots,
            commands::session_cwds,
            commands::usage_snapshot,
            commands::usage_clear_observed,
            activity::session_activity,
            commands::scheduler_ready,
            commands::schedule_ack,
            commands::load_schedule_state,
            commands::list_runs,
            commands::delete_skill_history,
            commands::reveal_path,
            memory::memory_jobs,
            memory::memory_retry_job,
            memory::memory_capture_offer,
            memory::memory_status,
            memory::memory_search,
            memory::memory_read_note,
            memory::memory_notes,
            memory::memory_facts,
            memory::memory_add_fact,
            memory::memory_supersede_fact,
            memory::memory_add_lesson,
            memory::memory_write_note,
            memory::memory_save_note,
            memory::memory_warm,
            memory::memory_download_model,
            memory::memory_rooms,
            memory::memory_save_room,
            memory::memory_retire_room,
            memory::memory_rename_room,
            memory::memory_forget_capture_answer,
            sync_cmd::sync_summary,
            sync_cmd::sync_preflight,
            sync_cmd::sync_probe,
            sync_cmd::sync_create,
            sync_cmd::sync_connect,
            sync_cmd::sync_disconnect,
            sync_cmd::sync_now,
            sync_cmd::sync_questions,
            sync_cmd::sync_merge_workspaces,
            sync_cmd::sync_keep_distinct,
            commands::start_command_session,
            commands::gh_status,
            commands::pr_list,
            commands::pr_detail,
            commands::pr_diff,
            commands::pr_file_patch,
            commands::pr_merge_options,
            commands::pr_merge,
            commands::pr_close,
            commands::pr_reopen,
            commands::pr_worktree_path,
            commands::pr_worktree_add,
            commands::pr_worktree_remove,
            commands::host_platform,
            commands::issue_totals,
            commands::issue_worktree_add,
            commands::issue_worktree_path,
            commands::issue_worktree_remove,
            tasks_cmd::tasks_list,
            tasks_cmd::tasks_create,
            tasks_cmd::tasks_resolve,
            tasks_cmd::tasks_update,
            tasks_cmd::tasks_capabilities,
            tasks_cmd::tasks_open_counts,
            tasks_cmd::tasks_watch_sync,
            tasks_cmd::tasks_migration_status,
            tasks_cmd::tasks_migrate,
            tasks_cmd::tasks_migration_dismiss,
            tasks_cmd::tracker_root_preview,
            tasks_cmd::tracker_open_count,
            tasks_cmd::board_config_save,
            tasks_cmd::board_step_rewrite,
            tasks_cmd::board_step_usage,
            tray::tray_update,
            tray::tray_resize,
            tray::tray_activate,
        ])
        .build(tauri::generate_context!())
        .expect("error while building cowork-deck")
        // The app-level exit events, which a webview `CloseRequested` is not.
        //
        // macOS Cmd+Q is `terminate:` and arrives here, not as a window close;
        // so does `app.exit`, and so does the updater's relaunch — which goes
        // through `request_restart` and would otherwise orphan the whole process
        // tree and then restore sessions alongside the survivors. Before this,
        // the only cleanup path in the app was one window's close request, so
        // every one of those gestures skipped it silently.
        .run(|app, event| match event {
            // `prevent_exit` is ignored for a restart, by design in Tauri: an
            // update that has already been installed must not be blockable. The
            // teardown below still runs for it.
            tauri::RunEvent::ExitRequested { api, .. } => {
                if !ready_to_quit(app) {
                    api.prevent_exit();
                }
            }
            tauri::RunEvent::Exit => {
                // Before the sessions, because this one talks to the desktop and
                // `kill_all` can take a moment. A launcher told a count over
                // D-Bus keeps showing it after the process is gone, which is the
                // worst version of a stale badge — see `tray::clear_badge`.
                tray::clear_badge(app);
                if let Some(state) = app.try_state::<AppState>() {
                    // Before the PTYs go, and this is the ordering that matters:
                    // which conversation each session is in is learned from a
                    // hook and kept in memory, and it reaches `sessions.json`
                    // through the deck's poll. A `/clear` and then a quit before
                    // the next tick left the file naming the conversation the
                    // person cleared away, which the next launch would then
                    // resume — #199, through the one gap the poll leaves. Not a
                    // five-second gap either, since #251: the chain is armed only
                    // while the window has focus, so a person who clears, tabs
                    // away and quits an hour later never ticked at all. A hard
                    // kill still loses it, as it loses every other unsaved thing.
                    if let Err(e) = state.store().update_resume_ids(&resume_ids::all()) {
                        eprintln!("warning: could not write the conversations to resume ({e})");
                    }
                    state.pty.kill_all();
                }
            }
            _ => {}
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn prefers_reporter_next_to_exe() {
        let dir = Path::new("/app");
        let got = resolve_reporter_path(dir, "cowork_report", |p| {
            p == Path::new("/app/cowork_report")
        });
        assert_eq!(got, Path::new("/app/cowork_report"));
    }

    #[test]
    fn falls_back_to_release_sibling_in_dev() {
        let dir = Path::new("/proj/target/debug");
        let release = dir.join("..").join("release").join("cowork_report");
        let got = resolve_reporter_path(dir, "cowork_report", |p| p == release);
        assert_eq!(got, release);
    }

    #[test]
    fn defaults_to_exe_dir_when_none_exist() {
        let dir = Path::new("/app");
        let got = resolve_reporter_path(dir, "cowork_report", |_| false);
        assert_eq!(got, Path::new("/app/cowork_report"));
    }

    #[test]
    fn task_bin_resolves_next_to_the_exe_like_the_reporter() {
        let dir = Path::new("/app");
        let got = resolve_reporter_path(dir, task_bin_name(), |p| p == Path::new("/app/cowork_task"));
        assert_eq!(got, Path::new("/app/cowork_task"));
    }
}
