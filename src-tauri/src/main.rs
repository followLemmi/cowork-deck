#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod sync_cmd;
mod memory_cmd;
mod commands;
mod editors;
mod next;
mod tasks_cmd;
mod single_instance;
mod tauri_sink;
mod tray;
mod windows;
use cowork_core::{boot, events, resume_ids};

use commands::AppState;
use std::sync::atomic::{AtomicBool, Ordering};
use tauri::Manager;
use tauri_plugin_window_state::StateFlags;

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

/// What `tauri.conf.json` and the frontend come to. In one place because each use of
/// the macro puts another copy of the frontend into the binary.
fn context() -> tauri::Context {
    tauri::generate_context!()
}

fn main() {
    if next::wanted() {
        return next::run(context());
    }
    tauri::Builder::default()
        // First, and the ordering is the whole of it: plugins are initialised in
        // `Builder::build`, and the window declared in `tauri.conf.json` is
        // created later, when the event loop reports ready. A second launch
        // therefore exits from inside this call — before a window, before the
        // run journal is swept, before anything below has run at all (#361).
        .plugin(single_instance::plugin())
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
            let core = tauri::async_runtime::block_on(boot::start(dir, events));
            app.manage(AppState {
                core: core.clone(),
                quit_asked: AtomicBool::new(false),
                windows_ready: std::sync::Arc::new(windows::WindowReady::default()),
            });

            // Memory and configuration sync, if it has been switched on. A
            // detached thread and never awaited: the window opens and sessions
            // restore whether or not the network answers, which is the same rule
            // #35 set for memory generally — it stays off the launch path.
            sync_cmd::spawn(core);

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
            commands::session_activity,
            commands::scheduler_ready,
            commands::schedule_ack,
            commands::load_schedule_state,
            commands::list_runs,
            commands::delete_skill_history,
            commands::reveal_path,
            memory_cmd::memory_jobs,
            memory_cmd::memory_retry_job,
            memory_cmd::memory_capture_offer,
            memory_cmd::memory_status,
            memory_cmd::memory_search,
            memory_cmd::memory_read_note,
            memory_cmd::memory_notes,
            memory_cmd::memory_facts,
            memory_cmd::memory_add_fact,
            memory_cmd::memory_supersede_fact,
            memory_cmd::memory_add_lesson,
            memory_cmd::memory_write_note,
            memory_cmd::memory_save_note,
            memory_cmd::memory_warm,
            memory_cmd::memory_download_model,
            memory_cmd::memory_rooms,
            memory_cmd::memory_save_room,
            memory_cmd::memory_retire_room,
            memory_cmd::memory_rename_room,
            memory_cmd::memory_forget_capture_answer,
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
        .build(context())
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
