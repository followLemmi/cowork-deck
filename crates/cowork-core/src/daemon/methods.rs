//! What a client may call, by name.
//!
//! The names and the parameters are those of the app's commands, so a frontend that
//! calls one calls the other. [`NOT_SERVED`] is what the app has and this does not,
//! and a test holds the two lists to the app's. What only the daemon has is in
//! [`OWN`].
//!
//! # `now` and `work`
//!
//! `now` runs in the order the calls were sent and holds up the connection while it
//! does, so it is for what is quick and for what must not swap: two saves of one
//! layout, two keys. `work` is everything that starts a process, touches the network
//! or reads more than a small file. It runs on a thread of its own, beside the rest.
//!
//! Starting a session is `work`, so a client waits for the answer before it types.

use super::sessions::{Info, Kind, Writer};
use super::Daemon;
use crate::conversation::model::{Reply, Words};
use crate::conversation::tasks::Whose;
use crate::core::launch::{which_claude, LaunchRequest};
use crate::core::sessions::CaptureOnClose;
use crate::core::{tracker, transcript};
use crate::events::EventSink;
use crate::ownership::MAIN;
use crate::wire::message::{Code, WireError};
use crate::wire::output::OutputLog;
use crate::wire::server::{Answer, Peer, Service};
use crate::{activity, gh, memory};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::sync::Arc;

/// The app's commands that stay the app's.
#[cfg(test)]
pub const NOT_SERVED: &[&str] = &[
    // Windows, the tray, and quitting them.
    "window_ready", "open_workspace_window", "quit_confirmed", "quit_cancelled",
    "tray_update", "tray_resize", "tray_activate",
    // Opens a file manager in front of whoever sits at the core's machine, which is
    // not where the client is.
    "reveal_path",
    // In the core's greeting.
    "host_platform",
    // The daemon launches what comes due and answers for it itself.
    "scheduler_ready", "schedule_ack",
    // Sync through a git repository is not carried over: #594 takes its place.
    "sync_summary", "sync_preflight", "sync_probe", "sync_create", "sync_connect",
    "sync_disconnect", "sync_now", "sync_questions", "sync_merge_workspaces",
    "sync_keep_distinct",
];

/// What the app has no command for.
#[cfg(test)]
pub const OWN: &[&str] = &[
    "make_way", "list_sessions", "attach_session", "detach_session",
    "list_conversations", "list_talks", "go_on", "list_far", "read_agents", "say_far", "stop_far", "read_conversation", "start_conversation", "send_message", "send_queued_message",
    "attach_file", "attach_issues", "read_attachment", "read_shown", "list_commands", "unqueue_message", "stop_conversation", "answer_conversation", "rename_conversation", "remove_conversation", "list_older", "take_older", "leave_older",
    "list_tasks", "start_task", "begin_session", "read_pool", "list_pools", "answer_question", "accept_task", "look_at_task", "read_changes", "read_patch", "read_file", "write_file", "list_folder", "find_files", "search_files", "find_definition", "finish_task", "note_of", "leave_note", "remove_task", "check_task", "add_agent",
    "prepare_pull", "hold_reviews", "skip_review", "dismiss_finding",
    "read_recipe", "save_recipe", "list_issues", "create_plan", "list_goals", "start_planned", "plan_task", "hold_goal", "start_parts", "list_queues", "change_queue", "list_heavy",
    "read_machine", "read_running", "stop_running", "save_limits", "read_roles", "save_roles", "read_rules", "save_rules", "read_reviews", "save_reviews", "save_tracker",
    "list_jira_accounts", "connect_jira", "remove_jira_account", "list_jira_projects", "check_jira",
    "list_jira_boards", "open_jira_board", "list_jira_cards", "list_jira_issues", "list_jira_fields", "list_jira_choices", "list_jira_filters", "list_jira_parts", "count_jira_parts", "find_jira_issues", "open_jira_issue", "list_jira_moves", "move_jira_issue",
    "rank_jira_issue", "comment_jira_issue", "read_jira_picture", "read_jira_face", "list_jira_people", "assign_jira_issue", "find_jira_people", "list_jira_types", "list_jira_sprints", "read_jira_form", "read_jira_fields", "edit_jira_issue",
    "create_jira_issue", "list_jira_relations", "link_jira_issues", "unlink_jira_issues", "detach_jira_file", "rewrite_jira_comment", "remove_jira_comment", "watch_jira_issue", "list_jira_changes", "list_jira_time", "log_jira_time", "attach_jira_file",
    "read_jira_code", "read_jira_states", "save_jira_states", "reach_github", "read_jira_issues", "read_jira_news",
    "read_lists", "make_list", "save_list", "remove_list", "put_in_list", "take_from_list", "place_in_list", "note_in_list", "saw_issues",
    "look_in_folder", "make_folder", "add_project", "clone_project", "describe_project", "remove_project",
    "read_notices", "save_notices", "i_am_here", "save_push", "forget_push",
    "read_vault", "make_vault", "join_vault", "leave_vault", "erase_vault", "sync_vault", "invite_to_vault", "add_to_vault", "renew_vault_key", "remove_from_vault", "share_project", "bring_project", "answer_alike",
    "read_profiles", "save_profile", "remove_profile", "choose_profile",
    "list_automations", "run_automation",
    "this_device", "list_devices", "pair_device", "let_device_in", "revoke_device",
    "list_hosts", "pair_with", "forget_host",
    "list_ssh_hosts", "look_over_ssh", "set_up_over_ssh", "remove_over_ssh", "list_ports",
    "read_browser", "get_browser", "add_tab", "close_tab", "look_at_tab", "rest_browser", "stop_agent_at_tab",
    "far_projects", "far_start", "far_message", "far_stop", "far_ask",
];

/// The daemon, as one client calls into it.
pub struct Attached {
    pub daemon: Arc<Daemon>,
    /// Which client. See [`Daemon::attend`].
    pub name: String,
    /// The key of the machine it is on, where that is not this one.
    pub device: Option<String>,
}

fn read<P: DeserializeOwned>(params: Value) -> Result<P, WireError> {
    serde_json::from_value(params).map_err(|e| WireError::new(Code::BadParams, e.to_string()))
}

fn answer<T: Serialize>(result: Result<T, impl Into<WireError>>) -> Result<Value, WireError> {
    let value = result.map_err(Into::into)?;
    serde_json::to_value(value).map_err(|e| WireError::new(Code::Failed, e.to_string()))
}

fn now<T: Serialize>(result: Result<T, impl Into<WireError>>) -> Answer {
    let answer = answer(result);
    Box::pin(async move { answer })
}

fn work<T: Serialize, E: Into<WireError>>(f: impl FnOnce() -> Result<T, E> + Send + 'static) -> Answer {
    Box::pin(async move {
        match tokio::task::spawn_blocking(move || answer(f())).await {
            Ok(answer) => answer,
            // It panicked, and the server says which method that was.
            Err(e) => std::panic::resume_unwind(e.into_panic()),
        }
    })
}

/// For a method that cannot fail.
fn ok<T>(value: T) -> Result<T, String> {
    Ok(value)
}

/// The table. Each line is a name, its parameters and the call.
macro_rules! table {
    ($core:ident; $( $how:ident $name:ident ( $($arg:ident : $ty:ty),* ) => $call:expr; )*) => {
        /// The names in the table.
        #[cfg(test)]
        pub const TABLE: &[&str] = &[$(stringify!($name)),*];

        fn from_table($core: Arc<crate::core::Core>, method: &str, params: Value) -> Result<Answer, WireError> {
            match method {
                $(stringify!($name) => {
                    #[derive(Deserialize)]
                    #[serde(rename_all = "camelCase")]
                    struct Params { $($arg: $ty),* }
                    let Params { $($arg),* } = read(params)?;
                    Ok(table!(@$how $call))
                })*
                _ => Err(WireError::new(Code::UnknownMethod, format!("there is no method `{method}`"))),
            }
        }
    };
    (@now $call:expr) => { now($call) };
    (@work $call:expr) => { work(move || $call) };
}

table! { core;
    now list_workspaces() => core.workspaces();
    now save_workspace(ws: crate::model::Workspace) => core.save_workspace(ws);
    now remove_workspace(id: String) => core.remove_workspace(&id);
    now list_skills() => ok(core.skills());
    now save_skill(sk: crate::model::Skill) => core.save_skill(sk);
    now remove_skill(id: String) => core.remove_skill(&id);
    now load_layout(window: Option<String>) => ok(core.layout(window.as_deref().unwrap_or(MAIN)));
    now save_layout(window: Option<String>, sessions: Vec<crate::model::SessionEntry>) =>
        core.save_layout(window.as_deref().unwrap_or(MAIN), sessions);
    now load_terminals() => ok(core.terminals());
    now save_terminals(layout: crate::model::TerminalLayout) => core.save_terminals(&layout);
    now load_ui_state() => ok(core.ui_state());
    now save_ui_state(ui: crate::model::UiStatePatch) => core.save_ui_state(&ui);
    now load_schedule_state() => ok(core.load_schedule_state());

    work list_runs(workspace_id: Option<String>, skill_id: Option<String>) =>
        ok(core.list_runs(workspace_id, skill_id));
    work delete_skill_history(skill_id: String, workspace_id: Option<String>) =>
        core.delete_skill_history(skill_id, workspace_id);

    work claude_available() => ok(which_claude().is_some());
    work prepare_workspace(workspace_id: String) => ok(core.prepare_workspace(&workspace_id));
    work session_jobs(session: String) => ok(core.session_jobs(&session));
    work session_cwds(sessions: Vec<String>) => ok(core.session_cwds(sessions));
    work usage_snapshot(force: bool) => ok(core.usage_snapshot(force));
    work usage_clear_observed(provider: String) => { core.usage_clear_observed(provider); ok(()) };

    work config_paths() => ok(core.config_paths());
    work git_status(cwd: String) => ok(core.git_status(cwd));
    work git_changes(cwd: String) => ok(core.git_changes(cwd));
    work worktree_files(cwd: String) => ok(core.worktree_files(cwd));

    work gh_status() => ok(gh::status());
    work pr_list(workspace_id: String) => core.pr_list(workspace_id);
    work pr_detail(workspace_id: String, number: u64) => core.pr_detail(workspace_id, number);
    work pr_diff(workspace_id: String, number: u64) => core.pr_diff(workspace_id, number);
    work pr_file_patch(workspace_id: String, number: u64, file_index: usize) =>
        core.pr_file_patch(workspace_id, number, file_index);
    work pr_merge_options(workspace_id: String) => core.pr_merge_options(workspace_id);
    work pr_merge(workspace_id: String, number: u64, strategy: String, head_oid: String, delete_branch: bool) =>
        core.pr_merge(workspace_id, number, strategy, head_oid, delete_branch);
    work pr_close(workspace_id: String, number: u64) => core.pr_close(workspace_id, number);
    work pr_reopen(workspace_id: String, number: u64) => core.pr_reopen(workspace_id, number);
    work pr_worktree_path(workspace_id: String, number: u64, branch: String) =>
        core.pr_worktree_path(workspace_id, number, branch);
    work pr_worktree_add(workspace_id: String, number: u64, branch: String, cross_repository: bool) =>
        core.pr_worktree_add(workspace_id, number, branch, cross_repository);
    work pr_worktree_remove(workspace_id: String, number: u64, branch: String) =>
        core.pr_worktree_remove(workspace_id, number, branch);
    work issue_totals(workspace_id: String) => core.issue_totals(workspace_id);
    work issue_worktree_add(workspace_id: String, number: u64, title: String) =>
        core.issue_worktree_add(workspace_id, number, title);
    work issue_worktree_path(workspace_id: String, number: u64, title: String) =>
        core.issue_worktree_path(workspace_id, number, title);
    work issue_worktree_remove(workspace_id: String, number: u64, title: String) =>
        core.issue_worktree_remove(workspace_id, number, title);

    work tasks_list(workspace_id: String, limit: Option<usize>) => core.tasks_list(workspace_id, limit);
    work tasks_create(workspace_id: String, draft: tracker::TaskDraftInput) => core.tasks_create(workspace_id, draft);
    work tasks_resolve(workspace_id: String, id: String) => core.tasks_resolve(workspace_id, id);
    work tasks_update(workspace_id: String, id: String, patch: crate::tasks::provider::TaskPatch) =>
        core.tasks_update(workspace_id, id, patch);
    work tasks_capabilities(workspace_id: String) => core.tasks_capabilities(workspace_id);
    work tasks_open_counts() => core.tasks_open_counts();
    work tasks_watch_sync() => core.tasks_watch_sync();
    work tasks_migration_status(workspace_id: String) => core.tasks_migration_status(workspace_id);
    work tasks_migrate(workspace_id: String) => core.tasks_migrate(workspace_id);
    work tasks_migration_dismiss(workspace_id: String) => core.tasks_migration_dismiss(workspace_id);
    work tracker_root_preview(workspace_name: String, picked_path: String) =>
        ok(tracker::tracker_root_preview(workspace_name, picked_path));
    work tracker_open_count(workspace_id: String) => core.tracker_open_count(workspace_id);
    work board_config_save(workspace_id: String, config: crate::tasks::board::BoardConfig) =>
        core.board_config_save(workspace_id, config);
    work board_step_rewrite(
        workspace_id: String, from: crate::tasks::board::StepId, to: crate::tasks::board::StepId,
        config: crate::tasks::board::BoardConfig
    ) => core.board_step_rewrite(workspace_id, from, to, config);
    work board_step_usage(workspace_id: String) => core.board_step_usage(workspace_id);

    work memory_jobs() => ok(memory::memory_jobs());
    work memory_retry_job(job_id: String) => memory::memory_retry_job(job_id);
    work memory_capture_offer(session: String, cli_kind: Option<String>) =>
        ok(memory::memory_capture_offer(session, cli_kind));
    work memory_status() => memory::memory_status();
    work memory_search(query: String, workspace_id: Option<String>, top: Option<usize>) =>
        memory::memory_search(query, workspace_id, top);
    work memory_read_note(file: String) => memory::memory_read_note(file);
    work memory_notes() => memory::memory_notes();
    work memory_facts(workspace_id: String) => memory::memory_facts(workspace_id);
    work memory_add_fact(workspace_id: String, fact: String) => memory::memory_add_fact(workspace_id, fact);
    work memory_supersede_fact(workspace_id: String, old: String, replacement: String) =>
        memory::memory_supersede_fact(workspace_id, old, replacement);
    work memory_add_lesson(
        room: String, workspace: String, severity: String, category: String, what: String, avoid: String
    ) => memory::memory_add_lesson(room, workspace, severity, category, what, avoid);
    work memory_write_note(workspace_id: String, title: String, tldr: String, body: String) =>
        memory::memory_write_note(workspace_id, title, tldr, body);
    work memory_save_note(file: String, markdown: String) => memory::memory_save_note(file, markdown);
    work memory_warm() => ok(memory::memory_warm());
    work memory_download_model() => ok(memory::memory_download_model());
    work memory_rooms() => ok(memory::memory_rooms());
    work memory_save_room(name: String, description: String) => memory::memory_save_room(name, description);
    work memory_retire_room(name: String) => memory::memory_retire_room(name);
    work memory_rename_room(from: String, to: String) => memory::memory_rename_room(from, to);
    work memory_forget_capture_answer() => memory::memory_forget_capture_answer();
}

/// The names [`Attached::call`] answers itself, because they need to know who asks
/// or are not a plain call.
#[cfg(test)]
pub const HERE: &[&str] = &[
    "make_way", "list_sessions", "attach_session", "detach_session",
    "start_session", "start_command_session", "start_shell_session",
    "write_session", "resize_session", "claim_session", "close_session",
    "session_activity", "session_snapshots",
    "list_conversations", "list_talks", "go_on", "list_far", "read_agents", "say_far", "stop_far", "read_conversation", "start_conversation", "send_message", "send_queued_message",
    "attach_file", "attach_issues", "read_attachment", "read_shown", "list_commands", "unqueue_message", "stop_conversation", "answer_conversation", "rename_conversation", "remove_conversation", "list_older", "take_older", "leave_older",
    "list_tasks", "start_task", "begin_session", "read_pool", "list_pools", "answer_question", "accept_task", "look_at_task", "read_changes", "read_patch", "read_file", "write_file", "list_folder", "find_files", "search_files", "find_definition", "finish_task", "note_of", "leave_note", "remove_task", "check_task", "add_agent",
    "prepare_pull", "hold_reviews", "skip_review", "dismiss_finding",
    "read_recipe", "save_recipe", "list_issues", "create_plan", "list_goals", "start_planned", "plan_task", "hold_goal", "start_parts", "list_queues", "change_queue", "list_heavy",
    "read_machine", "read_running", "stop_running", "save_limits", "read_roles", "save_roles", "read_rules", "save_rules", "read_reviews", "save_reviews", "save_tracker",
    "list_jira_accounts", "connect_jira", "remove_jira_account", "list_jira_projects", "check_jira",
    "list_jira_boards", "open_jira_board", "list_jira_cards", "list_jira_issues", "list_jira_fields", "list_jira_choices", "list_jira_filters", "list_jira_parts", "count_jira_parts", "find_jira_issues", "open_jira_issue", "list_jira_moves", "move_jira_issue",
    "rank_jira_issue", "comment_jira_issue", "read_jira_picture", "read_jira_face", "list_jira_people", "assign_jira_issue", "find_jira_people", "list_jira_types", "list_jira_sprints", "read_jira_form", "read_jira_fields", "edit_jira_issue",
    "create_jira_issue", "list_jira_relations", "link_jira_issues", "unlink_jira_issues", "detach_jira_file", "rewrite_jira_comment", "remove_jira_comment", "watch_jira_issue", "list_jira_changes", "list_jira_time", "log_jira_time", "attach_jira_file",
    "read_jira_code", "read_jira_states", "save_jira_states", "reach_github", "read_jira_issues", "read_jira_news",
    "read_lists", "make_list", "save_list", "remove_list", "put_in_list", "take_from_list", "place_in_list", "note_in_list", "saw_issues",
    "look_in_folder", "make_folder", "add_project", "clone_project", "describe_project", "remove_project",
    "read_notices", "save_notices", "i_am_here", "save_push", "forget_push",
    "read_vault", "make_vault", "join_vault", "leave_vault", "erase_vault", "sync_vault", "invite_to_vault", "add_to_vault", "renew_vault_key", "remove_from_vault", "share_project", "bring_project", "answer_alike",
    "read_profiles", "save_profile", "remove_profile", "choose_profile",
    "list_automations", "run_automation",
    "this_device", "list_devices", "pair_device", "let_device_in", "revoke_device",
    "list_hosts", "pair_with", "forget_host",
    "list_ssh_hosts", "look_over_ssh", "set_up_over_ssh", "remove_over_ssh", "list_ports",
    "read_browser", "get_browser", "add_tab", "close_tab", "look_at_tab", "rest_browser", "stop_agent_at_tab",
    "far_projects", "far_start", "far_message", "far_stop", "far_ask",
];

/// For a method that takes no parameters.
#[derive(Deserialize)]
struct Nothing {}

#[derive(Deserialize)]
struct One {
    session: String,
}

#[derive(Deserialize)]
struct OneTask {
    task: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct OneProject {
    workspace_id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct OneTab {
    workspace_id: String,
    tab: String,
    /// How many pixels the client's screen has to each of a page's.
    #[serde(default)]
    density: f64,
}

/// A message that waits in a conversation.
#[derive(Deserialize)]
struct Waiting {
    session: String,
    message: String,
}

/// A host in the person's SSH config, and the key they checked for it.
#[derive(Deserialize)]
struct OverSsh {
    host: String,
    #[serde(default)]
    key: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Many {
    session_ids: Vec<String>,
}

impl Service for Attached {
    fn call(&self, peer: &Peer, method: &str, params: Value) -> Answer {
        // No parameters may be said as none at all.
        let params = if params.is_null() { json!({}) } else { params };
        self.begin(peer, method, params).unwrap_or_else(|e| now(Err::<(), _>(e)))
    }
}

impl Attached {
    fn a_device(&self) -> Result<&str, WireError> {
        self.device.as_deref().ok_or_else(|| WireError::new(Code::Failed, "this is for a paired device to ask"))
    }

    fn at_the_machine(&self) -> Result<(), WireError> {
        match self.device {
            None => Ok(()),
            Some(_) => Err(WireError::new(Code::Failed, "who else gets in is decided at the machine itself")),
        }
    }

    fn begin(&self, peer: &Peer, method: &str, params: Value) -> Result<Answer, WireError> {
        let (daemon, name) = (self.daemon.clone(), self.name.clone());
        let (core, sessions) = (&self.daemon.core, &self.daemon.ear.sessions);
        // An account of GitHub is asked by the same names, and answers in the same shapes.
        if method.contains("_jira_") && params["account"].as_str().is_some_and(crate::hub::is_hub) && method != "read_jira_code" {
            let method = method.to_string();
            return Ok(work(move || {
                let hub = daemon.core.hub(params["account"].as_str().unwrap_or_default())?;
                crate::hub::answer(&hub, &method, &params)
            }));
        }
        Ok(match method {
            "make_way" => now(ok(self.daemon.make_way())),

            // `you` is the name this client goes by in `owner` and in `session://owner`.
            "list_sessions" => {
                let list: Vec<Value> = sessions.list().iter().map(|info| {
                    let mut v = json!(info);
                    v["owner"] = json!(core.session_owners.holder(&info.session));
                    v
                }).collect();
                now(ok(json!({ "you": name, "sessions": list })))
            }

            // From `offset` on, or from the oldest byte kept. A client that was away
            // says how far it had got.
            "attach_session" => {
                #[derive(Deserialize)]
                struct P { session: String, #[serde(default)] offset: u64 }
                let p: P = read(params)?;
                peer.attach(&p.session, sessions.log(&p.session)?, p.offset);
                now(ok(()))
            }
            "detach_session" => {
                peer.detach(&read::<One>(params)?.session);
                now(ok(()))
            }

            "start_session" => {
                #[derive(Deserialize)]
                struct P { req: LaunchRequest }
                let P { req } = read(params)?;
                let info = Info::new(&req.session, Kind::Agent, &req.cwd, req.workspace_id.as_deref());
                let replace = req.replace;
                self.start(peer, info, replace, move |sink| daemon.core.start_session(&name, req, sink))
            }
            "start_command_session" => {
                #[derive(Deserialize)]
                #[serde(rename_all = "camelCase")]
                struct P { session: String, cwd: String, workspace_id: Option<String>, command: String, cols: u16, rows: u16 }
                let p: P = read(params)?;
                let info = Info::new(&p.session, Kind::Command, &p.cwd, p.workspace_id.as_deref());
                self.start(peer, info, false, move |sink| {
                    daemon.core.start_command_session(&name, p.session, p.cwd, p.command, p.cols, p.rows, sink)
                })
            }
            "start_shell_session" => {
                #[derive(Deserialize)]
                #[serde(rename_all = "camelCase")]
                struct P { session: String, cwd: String, workspace_id: Option<String>, cols: u16, rows: u16 }
                let p: P = read(params)?;
                let info = Info::new(&p.session, Kind::Shell, &p.cwd, p.workspace_id.as_deref());
                self.start(peer, info, false, move |sink| {
                    daemon.core.start_shell_session(&name, p.session, p.cwd, p.workspace_id, p.cols, p.rows, sink)
                })
            }

            // Answered when the input has been taken, not when the process has read
            // it, which may be never. See `sessions::Input`.
            "write_session" => {
                #[derive(Deserialize)]
                struct P { session: String, data: String }
                let P { session, data } = read(params)?;
                core.session_owners.check(&session, &name).map_err(|r| r.as_str().to_string())?;
                now(sessions.input(&session)?.push(data.into_bytes(), move |bytes| {
                    daemon.core.pty.write(&session, bytes).map_err(|e| e.to_string())
                }))
            }
            "resize_session" => {
                #[derive(Deserialize)]
                struct P { session: String, cols: u16, rows: u16 }
                let p: P = read(params)?;
                now(core.resize_session(&name, &p.session, p.cols, p.rows))
            }
            "claim_session" => {
                let One { session } = read(params)?;
                sessions.log(&session)?;
                core.take_over(&name, session);
                now(ok(()))
            }
            "close_session" => {
                #[derive(Deserialize)]
                struct P { session: String, capture: Option<CaptureOnClose> }
                let p: P = read(params)?;
                work(move || {
                    daemon.close(&p.session, p.capture);
                    ok(())
                })
            }

            "session_activity" => {
                let ids = read::<Many>(params)?.session_ids;
                Box::pin(async move { answer(activity::session_activity(&daemon.core, ids).await) })
            }
            "session_snapshots" => {
                let ids = read::<Many>(params)?.session_ids;
                Box::pin(async move { answer(ok(transcript::session_snapshots(ids).await)) })
            }

            // See `conversation` for how a client follows one.
            "list_conversations" => now(ok(self.daemon.conversations.list())),
            // Those of the person's other machines, as the sync brings them.
            "list_talks" => work(move || ok(daemon.conversations.talks())),
            "go_on" => {
                #[derive(Deserialize)]
                struct P { session: String, #[serde(flatten)] words: Words }
                let p: P = read(params)?;
                work(move || daemon.conversations.go_on(&p.session, p.words))
            }
            // Those that sessions here started on other machines.
            "list_far" => now(ok(self.daemon.conversations.list_far())),
            // Everyone at work and everyone of a tree. See `conversation::agents`.
            "read_agents" => work(move || ok(daemon.conversations.agents())),
            // To one on another machine, by whoever is here.
            "say_far" => {
                #[derive(Deserialize)]
                struct P { session: String, text: String }
                let p: P = read(params)?;
                work(move || daemon.conversations.say_far(&p.session, &p.text))
            }
            "stop_far" => {
                #[derive(Deserialize)]
                struct P { session: String, #[serde(default)] below: bool }
                let p: P = read(params)?;
                work(move || daemon.conversations.to_far(&p.session, "stop_conversation", json!({ "session": p.session, "below": p.below })))
            }
            // And what the machine of one that started some here asks.
            "far_projects" | "far_start" | "far_message" | "far_stop" | "far_ask" => {
                read::<serde_json::Map<String, Value>>(params.clone())?;
                let id = self.device.clone().ok_or_else(|| WireError::new(Code::Failed, "this is for another machine to ask"))?;
                let name = daemon.peers()?.list().into_iter().find(|d| d.id == id).map(|d| d.name);
                let from = crate::conversation::far::Machine { id, name: name.unwrap_or_else(|| "another machine".into()) };
                let method = method.to_string();
                work(move || daemon.conversations.answer_far(from, &method, params))
            }
            "read_conversation" => {
                #[derive(Deserialize)]
                struct P { session: String, #[serde(default)] since: u64 }
                let p: P = read(params)?;
                match self.daemon.conversations.get(&p.session) {
                    Ok(conversation) => Box::pin(async move { answer(conversation.read(p.since).await) }),
                    Err(_) => Box::pin(async move { answer(daemon.conversations.read_talk(&p.session, p.since).await) }),
                }
            }
            "start_conversation" => {
                #[derive(Deserialize)]
                #[serde(rename_all = "camelCase")]
                struct P { workspace_id: Option<String>, #[serde(default)] issues: Vec<crate::conversation::queue::About>, #[serde(flatten)] words: Words }
                let p: P = read(params)?;
                if p.issues.is_empty() {
                    return Ok(now(self.daemon.conversations.start(p.workspace_id, p.words)));
                }
                // The issues it is about are read first.
                work(move || daemon.conversations.start_about(p.workspace_id, p.issues, p.words))
            }
            "send_message" => {
                #[derive(Deserialize)]
                struct P { session: String, #[serde(flatten)] words: Words, #[serde(default)] now: bool }
                let p: P = read(params)?;
                now(self.daemon.conversations.get(&p.session)?.send(p.words, p.now))
            }
            "send_queued_message" => {
                let p: Waiting = read(params)?;
                now(self.daemon.conversations.get(&p.session)?.send_queued(&p.message))
            }
            "unqueue_message" => {
                let p: Waiting = read(params)?;
                now(self.daemon.conversations.get(&p.session)?.unqueue(&p.message))
            }
            "attach_file" => {
                #[derive(Deserialize)]
                struct P { #[serde(default)] id: Option<String>, #[serde(default)] name: String, at: u64, data: String }
                let p: P = read(params)?;
                work(move || daemon.conversations.attach(p.id.as_deref(), &p.name, p.at, &p.data))
            }
            "attach_issues" => {
                #[derive(Deserialize)]
                #[serde(rename_all = "camelCase")]
                struct P { issues: Vec<crate::conversation::queue::About>, #[serde(default)] workspace_id: Option<String> }
                let p: P = read(params)?;
                work(move || daemon.conversations.attach_issues(p.issues, p.workspace_id.as_deref()))
            }
            "read_attachment" => {
                #[derive(Deserialize)]
                struct P { id: String, #[serde(default)] session: Option<String> }
                let p: P = read(params)?;
                work(move || daemon.conversations.picture(&p.id, p.session.as_deref()))
            }
            "read_shown" => {
                #[derive(Deserialize)]
                struct P { session: String, item: u64, path: String, #[serde(default)] at: u64 }
                let p: P = read(params)?;
                work(move || daemon.conversations.shown(&p.session, p.item, &p.path, p.at))
            }
            "list_commands" => {
                #[derive(Deserialize)]
                struct P { session: Option<String>, workspace: Option<String> }
                let p: P = read(params)?;
                now(ok(self.daemon.conversations.commands(p.session.as_deref(), p.workspace.as_deref())?))
            }
            "stop_conversation" => {
                #[derive(Deserialize)]
                struct P { session: String, #[serde(default)] below: bool }
                let p: P = read(params)?;
                self.daemon.conversations.stop_with(&p.session, p.below)?;
                now(ok(()))
            }
            "answer_conversation" => {
                #[derive(Deserialize)]
                struct P { session: String, ask: String, reply: Reply }
                let p: P = read(params)?;
                now(self.daemon.conversations.get(&p.session)?.answer(&p.ask, p.reply))
            }
            "rename_conversation" => {
                #[derive(Deserialize)]
                struct P { session: String, title: String }
                let p: P = read(params)?;
                work(move || daemon.conversations.rename(&p.session, &p.title))
            }
            "list_older" => work(move || Ok::<_, WireError>(daemon.conversations.older())),
            "take_older" => {
                let One { session } = read(params)?;
                work(move || daemon.conversations.take_older(&session))
            }
            "leave_older" => {
                let One { session } = read(params)?;
                work(move || daemon.conversations.leave_older(&session))
            }
            "remove_conversation" => {
                let One { session } = read(params)?;
                work(move || daemon.conversations.remove(&session))
            }

            "list_tasks" => now(ok(self.daemon.conversations.tasks())),
            "list_automations" => work(move || ok(daemon.automations())),
            "run_automation" => {
                #[derive(Deserialize)]
                #[serde(rename_all = "camelCase")]
                struct P { id: String, #[serde(default)] workspace_id: Option<String>, #[serde(default)] values: std::collections::HashMap<String, String> }
                let p: P = read(params)?;
                work(move || daemon.run_automation(&p.id, p.workspace_id, p.values))
            }
            "start_task" => {
                #[derive(Deserialize)]
                #[serde(rename_all = "camelCase")]
                struct P {
                    #[serde(default)] workspace_id: Option<String>,
                    #[serde(default)] chat: Option<String>,
                    #[serde(default)] issue: Option<String>,
                    #[serde(default)] jira: Option<String>,
                    #[serde(flatten)] words: Words,
                }
                let p: P = read(params)?;
                work(move || daemon.conversations.start_task_from(p.workspace_id, p.chat, p.issue, p.jira, p.words))
            }
            "begin_session" => {
                #[derive(Deserialize)]
                #[serde(rename_all = "camelCase")]
                struct P { #[serde(default)] workspace_id: Option<String>, #[serde(flatten)] words: Words }
                let p: P = read(params)?;
                work(move || daemon.conversations.start_session(p.workspace_id, p.words))
            }
            "read_pool" => {
                let One { session } = read(params)?;
                work(move || daemon.conversations.pool(&session))
            }
            "list_pools" => {
                read::<Nothing>(params)?;
                work(move || Ok::<_, WireError>(daemon.conversations.pools()))
            }
            "answer_question" => {
                #[derive(Deserialize)]
                struct P { session: String, n: u32, #[serde(default)] answer: Option<String> }
                let p: P = read(params)?;
                work(move || daemon.conversations.answer_question(&p.session, p.n, p.answer.as_deref()))
            }
            "accept_task" => {
                #[derive(Deserialize)]
                struct P { session: String, n: u32 }
                let p: P = read(params)?;
                work(move || daemon.conversations.accept_task(&p.session, p.n))
            }
            "look_at_task" => {
                let OneTask { task } = read(params)?;
                work(move || daemon.conversations.look_at_task(&task))
            }
            "read_changes" => {
                let OneTask { task } = read(params)?;
                work(move || daemon.conversations.changes_of(&task))
            }
            "read_file" => {
                #[derive(Deserialize)]
                struct P { #[serde(flatten)] of: Whose, path: String, #[serde(default)] was: Option<String> }
                let p: P = read(params)?;
                work(move || daemon.conversations.read_file(&p.of, &p.path, p.was.as_deref()))
            }
            "write_file" => {
                #[derive(Deserialize)]
                struct P { #[serde(flatten)] of: Whose, path: String, text: String, from: String }
                let p: P = read(params)?;
                work(move || daemon.conversations.write_file(&p.of, &p.path, &p.text, &p.from))
            }
            "list_folder" => {
                #[derive(Deserialize)]
                struct P { #[serde(flatten)] of: Whose, #[serde(default)] path: String }
                let p: P = read(params)?;
                work(move || daemon.conversations.list_folder(&p.of, &p.path))
            }
            "find_files" => {
                #[derive(Deserialize)]
                struct P { #[serde(flatten)] of: Whose, sought: String }
                let p: P = read(params)?;
                work(move || daemon.conversations.find_files(&p.of, &p.sought))
            }
            "search_files" => {
                #[derive(Deserialize)]
                struct P { #[serde(flatten)] of: Whose, sought: String, #[serde(default)] word: bool }
                let p: P = read(params)?;
                work(move || daemon.conversations.search_files(&p.of, &p.sought, p.word))
            }
            "find_definition" => {
                #[derive(Deserialize)]
                struct P { #[serde(flatten)] of: Whose, path: String, name: String }
                let p: P = read(params)?;
                work(move || daemon.conversations.find_definition(&p.of, &p.path, &p.name))
            }
            "read_patch" => {
                #[derive(Deserialize)]
                struct P { task: String, path: String, #[serde(default)] was: Option<String> }
                let p: P = read(params)?;
                work(move || daemon.conversations.patch_of(&p.task, &p.path, p.was.as_deref()))
            }
            "finish_task" => {
                let OneTask { task } = read(params)?;
                work(move || daemon.conversations.finish_task(&task))
            }
            "note_of" => {
                let One { session } = read(params)?;
                work(move || daemon.conversations.note_of(&session))
            }
            "leave_note" => {
                let One { session } = read(params)?;
                work(move || daemon.conversations.leave_note(&session))
            }
            "remove_task" => {
                #[derive(Deserialize)]
                struct P { task: String, #[serde(default)] meant: bool }
                let p: P = read(params)?;
                work(move || daemon.conversations.remove_task(&p.task, p.meant))
            }
            "add_agent" => {
                #[derive(Deserialize)]
                struct P { task: String, #[serde(flatten)] words: Words }
                let p: P = read(params)?;
                work(move || daemon.conversations.add_agent(&p.task, p.words))
            }
            "check_task" => {
                let OneTask { task } = read(params)?;
                work(move || daemon.conversations.check_task(&task))
            }
            "prepare_pull" => {
                let OneTask { task } = read(params)?;
                work(move || daemon.conversations.prepare_pull(&task))
            }
            "hold_reviews" => {
                let OneTask { task } = read(params)?;
                work(move || daemon.conversations.hold_reviews(&task))
            }
            "skip_review" => {
                #[derive(Deserialize)]
                struct P { task: String, review: usize }
                let p: P = read(params)?;
                work(move || daemon.conversations.skip_review(&p.task, p.review))
            }
            "dismiss_finding" => {
                #[derive(Deserialize)]
                struct P { task: String, finding: String }
                let p: P = read(params)?;
                work(move || daemon.conversations.dismiss_finding(&p.task, &p.finding))
            }
            "create_plan" => {
                #[derive(Deserialize)]
                struct P { chat: String, plan: crate::conversation::plan::Plan }
                let p: P = read(params)?;
                work(move || daemon.conversations.create_plan(&p.chat, p.plan))
            }
            "plan_task" => {
                #[derive(Deserialize)]
                struct P { session: String, title: String, #[serde(default)] brief: String }
                let p: P = read(params)?;
                work(move || daemon.conversations.plan_task(&p.session, crate::conversation::plan::Step { title: p.title, brief: p.brief, after: Vec::new() }))
            }
            "hold_goal" => {
                #[derive(Deserialize)]
                struct P { goal: String, held: bool }
                let p: P = read(params)?;
                work(move || daemon.conversations.hold_goal(&p.goal, p.held))
            }
            "list_heavy" => {
                read::<Nothing>(params)?;
                now(ok(self.daemon.conversations.heavy()))
            }
            "read_machine" => {
                read::<Nothing>(params)?;
                work(move || Ok::<_, WireError>(daemon.conversations.machine()))
            }
            // What every session runs here, and what it takes.
            "read_running" => {
                read::<Nothing>(params)?;
                work(move || daemon.conversations.running())
            }
            "stop_running" => {
                #[derive(Deserialize)]
                struct P { session: String, #[serde(default)] item: Option<String> }
                let p: P = read(params)?;
                work(move || daemon.conversations.stop_running(&p.session, p.item.as_deref()))
            }
            "read_roles" => now(ok(daemon.conversations.roles())),
            "save_roles" => {
                #[derive(Deserialize)]
                struct P { roles: crate::work::roles::Table }
                let p: P = read(params)?;
                work(move || daemon.conversations.save_roles(p.roles))
            }
            "save_limits" => {
                #[derive(Deserialize)]
                struct P { limits: crate::conversation::machine::Limits }
                let p: P = read(params)?;
                work(move || daemon.conversations.save_limits(p.limits))
            }
            "start_parts" => {
                #[derive(Deserialize)]
                #[serde(rename_all = "camelCase")]
                struct P { parts: Vec<crate::conversation::queue::Part>, at_once: usize, #[serde(default)] text: Option<String> }
                let p: P = read(params)?;
                work(move || daemon.conversations.start_parts(p.parts, p.at_once, p.text))
            }
            "change_queue" => {
                #[derive(Deserialize)]
                #[serde(rename_all = "camelCase")]
                struct P { queue: String, #[serde(default)] held: Option<bool>, #[serde(default)] at_once: Option<usize> }
                let p: P = read(params)?;
                work(move || daemon.conversations.change_queue(&p.queue, p.held, p.at_once))
            }
            "list_queues" => {
                read::<Nothing>(params)?;
                now(ok(self.daemon.conversations.queues()))
            }
            "list_goals" => {
                read::<Nothing>(params)?;
                now(ok(self.daemon.conversations.goals()))
            }
            "start_planned" => {
                #[derive(Deserialize)]
                struct P { task: String, #[serde(default)] text: Option<String> }
                let p: P = read(params)?;
                work(move || daemon.conversations.start_planned(&p.task, p.text))
            }
            "list_issues" => {
                #[derive(Deserialize)]
                #[serde(rename_all = "camelCase")]
                struct P { workspace_id: String }
                let p: P = read(params)?;
                work(move || daemon.conversations.issues(&p.workspace_id))
            }
            // What a person at this machine is told of, whichever machine it happens on.
            "read_notices" => {
                read::<Nothing>(params)?;
                now(ok(super::notices::read(&core.store().dir)))
            }
            "save_notices" => {
                let super::notices::Notices { level } = read(params)?;
                now(super::notices::save(&core.store().dir, level))
            }
            // Whether a person is at this client. One that never says so has nobody.
            "i_am_here" => {
                #[derive(Deserialize)]
                struct P { here: bool }
                let mut present = daemon.present();
                if read::<P>(params)?.here { present.insert(self.name.clone()) } else { present.remove(&self.name) };
                now(ok(()))
            }
            // Where this device is told of what wants a person while it sleeps.
            "save_push" => {
                let phone = read(params)?;
                now(daemon.phones.save(self.a_device()?, phone))
            }
            "forget_push" => {
                read::<Nothing>(params)?;
                now(daemon.phones.remove(self.a_device()?))
            }
            "look_in_folder" => {
                #[derive(Deserialize)]
                struct P { #[serde(default)] path: String }
                let p: P = read(params)?;
                work(move || daemon.core.look_in_folder(&p.path))
            }
            "make_folder" => {
                #[derive(Deserialize)]
                struct P { within: String, name: String }
                let p: P = read(params)?;
                work(move || daemon.core.make_folder(&p.within, &p.name))
            }
            // `workspace_id` where the project is known and only has no folder here.
            "add_project" => {
                #[derive(Deserialize)]
                #[serde(rename_all = "camelCase")]
                struct P { path: String, #[serde(default)] workspace_id: Option<String> }
                let p: P = read(params)?;
                work(move || daemon.core.add_project(&p.path, p.workspace_id.as_deref()).inspect(|_| daemon.ear.workspaces_changed()))
            }
            "clone_project" => {
                #[derive(Deserialize)]
                #[serde(rename_all = "camelCase")]
                struct P { url: String, within: String, #[serde(default)] workspace_id: Option<String>, #[serde(default)] account: Option<String> }
                let p: P = read(params)?;
                work(move || daemon.core.clone_project(&p.url, &p.within, p.workspace_id.as_deref(), p.account.as_deref()).inspect(|_| daemon.ear.workspaces_changed()))
            }
            "describe_project" => {
                #[derive(Deserialize)]
                #[serde(rename_all = "camelCase")]
                struct P { workspace_id: String, name: String, color: String, github: Option<crate::core::projects::Account> }
                let p: P = read(params)?;
                work(move || daemon.core.describe_project(&p.workspace_id, &p.name, &p.color, p.github).inspect(|_| daemon.ear.workspaces_changed()))
            }
            "remove_project" => {
                #[derive(Deserialize)]
                #[serde(rename_all = "camelCase")]
                struct P { workspace_id: String }
                let p: P = read(params)?;
                work(move || {
                    let open = daemon.conversations.tasks().iter().filter(|t| t.workspace_id == p.workspace_id && t.done_ms.is_none()).count();
                    if open > 0 {
                        return Err(format!("{open} of its tasks {} not done. Finish or delete them first.", if open == 1 { "is" } else { "are" }));
                    }
                    daemon.core.remove_workspace(&p.workspace_id)?;
                    tokio::runtime::Handle::current().block_on(daemon.browsers.forget(&p.workspace_id));
                    daemon.ear.workspaces_changed();
                    Ok(())
                })
            }
            // The sync between the person's machines. What lets another one in, or ends it
            // for all, is done at the machine itself.
            "read_vault" => {
                read::<Nothing>(params)?;
                work(move || daemon.core.read_vault())
            }
            "make_vault" => {
                self.at_the_machine()?;
                #[derive(Deserialize)]
                struct P { every: bool }
                let p: P = read(params)?;
                work(move || daemon.core.make_vault(p.every).inspect(|_| daemon.step_soon()))
            }
            "join_vault" => {
                #[derive(Deserialize)]
                struct P { code: String, every: bool }
                let p: P = read(params)?;
                work(move || daemon.core.join_vault(&p.code, p.every).inspect(|_| daemon.step_soon()))
            }
            "leave_vault" => {
                read::<Nothing>(params)?;
                work(move || daemon.core.leave_vault(false).inspect(|_| daemon.step_soon()))
            }
            "erase_vault" => {
                read::<Nothing>(params)?;
                self.at_the_machine()?;
                work(move || daemon.core.leave_vault(true).inspect(|_| daemon.step_soon()))
            }
            "sync_vault" => {
                read::<Nothing>(params)?;
                work(move || { daemon.step(true); daemon.core.read_vault() })
            }
            "invite_to_vault" | "renew_vault_key" => {
                read::<Nothing>(params)?;
                self.at_the_machine()?;
                let invite = method == "invite_to_vault";
                work(move || if invite { daemon.core.invite_to_vault() } else { daemon.core.renew_vault_key().inspect(|_| daemon.step_soon()) })
            }
            "add_to_vault" | "remove_from_vault" => {
                self.at_the_machine()?;
                #[derive(Deserialize)]
                struct P { machine: String }
                let P { machine } = read(params)?;
                let add = method == "add_to_vault";
                work(move || if add { daemon.add_to_vault(&machine) } else { daemon.core.remove_from_vault(&machine) }.inspect(|_| daemon.step_soon()))
            }
            "share_project" => {
                #[derive(Deserialize)]
                #[serde(rename_all = "camelCase")]
                struct P { #[serde(default)] workspace_id: Option<String>, travels: bool }
                let p: P = read(params)?;
                work(move || daemon.core.share_project(p.workspace_id.as_deref(), p.travels).inspect(|_| daemon.step_soon()))
            }
            "bring_project" => {
                let OneProject { workspace_id } = read(params)?;
                work(move || daemon.core.bring_project(&workspace_id).inspect(|_| daemon.step_soon()))
            }
            "answer_alike" => {
                #[derive(Deserialize)]
                struct P { came: String, mine: String, same: bool }
                let p: P = read(params)?;
                work(move || daemon.core.answer_alike(&p.came, &p.mine, p.same).inspect(|_| daemon.step_soon()))
            }
            // Who may connect is decided at the machine itself, never by one of the
            // devices it lets in.
            "this_device" => {
                read::<Nothing>(params)?;
                let peers = daemon.peers()?;
                now(ok(json!({ "id": peers.id().to_string(), "name": crate::peer::machine_name() })))
            }
            "list_devices" => {
                read::<Nothing>(params)?;
                self.at_the_machine()?;
                now(ok(daemon.peers()?.list()))
            }
            "pair_device" => {
                read::<Nothing>(params)?;
                self.at_the_machine()?;
                Box::pin(async move { answer(async { daemon.reach().await?; daemon.peers()?.invite() }.await) })
            }
            // Without a code, which is for the far end to prove that a person here
            // meant it. Asked over an ssh, that is known.
            "let_device_in" => {
                self.at_the_machine()?;
                #[derive(Deserialize)]
                struct P { id: String, name: String }
                let p: P = read(params)?;
                Box::pin(async move { answer(async { daemon.reach().await?; daemon.peers()?.let_in(&p.id, &p.name) }.await) })
            }
            "revoke_device" => {
                self.at_the_machine()?;
                #[derive(Deserialize)]
                struct P { id: String }
                let p: P = read(params)?;
                daemon.phones.remove(&p.id)?;
                now(daemon.peers()?.revoke(&p.id).map_err(|e| format!("could not change the paired devices ({e})")))
            }
            // The machines this one may reach. Kept here, as the daemon holds the
            // config directory, and connected to by the window itself.
            "list_hosts" => {
                read::<Nothing>(params)?;
                self.at_the_machine()?;
                now(ok(daemon.peers()?.hosts.list()))
            }
            "pair_with" => {
                self.at_the_machine()?;
                #[derive(Deserialize)]
                struct P { ticket: String }
                let ticket: crate::peer::Ticket = read::<P>(params)?.ticket.parse().map_err(|e: String| WireError::new(Code::BadParams, e))?;
                let peers = daemon.peers()?.clone();
                Box::pin(async move { answer(peers.pair_with(&ticket).await) })
            }
            "forget_host" => {
                self.at_the_machine()?;
                #[derive(Deserialize)]
                struct P { id: String }
                let p: P = read(params)?;
                now(daemon.peers()?.hosts.remove(&p.id).map_err(|e| format!("could not change the machines ({e})")))
            }
            // What something the deck started listens on, for a device to open here.
            "list_ports" => {
                read::<Nothing>(params)?;
                work(|| ok(crate::ports::listening()))
            }
            // A project's browser on this machine: see `browser`.
            "read_browser" | "rest_browser" => {
                let OneProject { workspace_id } = read(params)?;
                if method == "read_browser" {
                    // Looks for a program, which is a few files.
                    return Ok(work(move || daemon.browsers.state(&workspace_id)));
                }
                Box::pin(async move { answer(daemon.browsers.stop(&workspace_id).await) })
            }
            "get_browser" => {
                read::<Nothing>(params)?;
                now(self.daemon.browsers.get_program())
            }
            "add_tab" => {
                #[derive(Deserialize)]
                #[serde(rename_all = "camelCase")]
                struct P { workspace_id: String, #[serde(default)] url: String }
                let p: P = read(params)?;
                if !core.workspaces()?.iter().any(|w| w.id == p.workspace_id) {
                    return Err(WireError::new(Code::Failed, "There is no such project."));
                }
                now(self.daemon.browsers.add(&p.workspace_id, &p.url))
            }
            // The person takes an agent's hands off it.
            "stop_agent_at_tab" => {
                let OneTab { workspace_id, tab, .. } = read(params)?;
                self.daemon.browsers.stop_agent(&workspace_id, &tab);
                now(Ok::<(), String>(()))
            }
            "close_tab" => {
                let OneTab { workspace_id, tab, .. } = read(params)?;
                now(self.daemon.browsers.close(&workspace_id, &tab))
            }
            "look_at_tab" => {
                let OneTab { workspace_id, tab, density } = read(params)?;
                Box::pin(async move { answer(daemon.browsers.look(&workspace_id, &tab, density).await) })
            }
            // Another machine is set up from this one, by whoever is at it: with their
            // SSH config and keys, which the daemon reads as the same user.
            "list_ssh_hosts" => {
                read::<Nothing>(params)?;
                self.at_the_machine()?;
                let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
                now(ok(home.map(|h| crate::peer::ssh::hosts(&h)).unwrap_or_default()))
            }
            "look_over_ssh" => {
                self.at_the_machine()?;
                let p: OverSsh = read(params)?;
                Box::pin(async move { answer(crate::peer::ssh::look(&p.host).await) })
            }
            "set_up_over_ssh" => {
                self.at_the_machine()?;
                let p: OverSsh = read(params)?;
                let peers = daemon.peers()?.clone();
                Box::pin(async move { answer(crate::peer::ssh::set_up(&peers, &p.host, p.key.as_deref()).await) })
            }
            "remove_over_ssh" => {
                self.at_the_machine()?;
                #[derive(Deserialize)]
                struct P { id: String }
                let p: P = read(params)?;
                let peers = daemon.peers()?.clone();
                Box::pin(async move { answer(crate::peer::ssh::remove(&peers, &p.id).await) })
            }
            "read_rules" => {
                #[derive(Deserialize)]
                #[serde(rename_all = "camelCase")]
                struct P { workspace_id: String }
                let p: P = read(params)?;
                work(move || daemon.conversations.rules(&p.workspace_id))
            }
            "save_rules" => {
                #[derive(Deserialize)]
                #[serde(rename_all = "camelCase")]
                struct P { workspace_id: String, rules: crate::work::rules::Rules }
                let p: P = read(params)?;
                work(move || daemon.conversations.save_rules(&p.workspace_id, p.rules))
            }
            "read_reviews" => {
                #[derive(Deserialize)]
                #[serde(rename_all = "camelCase")]
                struct P { workspace_id: String }
                let p: P = read(params)?;
                work(move || daemon.conversations.reviews(&p.workspace_id))
            }
            "save_reviews" => {
                #[derive(Deserialize)]
                #[serde(rename_all = "camelCase")]
                struct P { workspace_id: String, reviews: Vec<crate::work::reviews::Review> }
                let p: P = read(params)?;
                work(move || daemon.conversations.save_reviews(&p.workspace_id, p.reviews))
            }
            "save_tracker" => {
                #[derive(Deserialize)]
                #[serde(rename_all = "camelCase")]
                struct P { workspace_id: String, tracker: Option<crate::model::TrackerProvider> }
                let p: P = read(params)?;
                work(move || daemon.core.save_tracker(&p.workspace_id, p.tracker).inspect(|_| daemon.ear.workspaces_changed()))
            }
            "read_jira_issues" => {
                #[derive(Deserialize)]
                struct P { account: String, keys: Vec<String> }
                let p: P = read(params)?;
                work(move || daemon.core.jira.these(&p.account, &p.keys))
            }
            "read_jira_news" => {
                #[derive(Deserialize)]
                struct P { account: String, key: String, since: String }
                let p: P = read(params)?;
                work(move || daemon.core.jira.news(&p.account, &p.key, &p.since))
            }
            "read_lists" => {
                read::<Nothing>(params)?;
                work(move || daemon.core.lists.read())
            }
            "make_list" => {
                #[derive(Deserialize)]
                struct P { name: String }
                let p: P = read(params)?;
                work(move || daemon.core.lists.make(&p.name))
            }
            "save_list" => {
                #[derive(Deserialize)]
                struct P { id: String, name: String, #[serde(default)] by: Option<chrono::NaiveDate>, #[serde(default)] finished: bool }
                let p: P = read(params)?;
                work(move || daemon.core.lists.save(&p.id, &p.name, p.by, p.finished))
            }
            "remove_list" => {
                #[derive(Deserialize)]
                struct P { id: String }
                let p: P = read(params)?;
                work(move || daemon.core.lists.remove(&p.id))
            }
            "put_in_list" => {
                #[derive(Deserialize)]
                struct P { list: String, items: Vec<crate::lists::Item>, #[serde(default)] before: Option<crate::lists::Which> }
                let p: P = read(params)?;
                work(move || daemon.core.lists.put(&p.list, p.items, p.before.as_ref()))
            }
            "take_from_list" => {
                #[derive(Deserialize)]
                struct P { list: String, item: crate::lists::Which }
                let p: P = read(params)?;
                work(move || daemon.core.lists.take(&p.list, &p.item))
            }
            "place_in_list" => {
                #[derive(Deserialize)]
                struct P { list: String, item: crate::lists::Which, #[serde(default)] before: Option<crate::lists::Which> }
                let p: P = read(params)?;
                work(move || daemon.core.lists.place(&p.list, &p.item, p.before.as_ref()))
            }
            "note_in_list" => {
                #[derive(Deserialize)]
                struct P { list: String, item: crate::lists::Which, note: String, #[serde(default)] remind: Option<chrono::NaiveDate> }
                let p: P = read(params)?;
                work(move || daemon.core.lists.note(&p.list, &p.item, &p.note, p.remind))
            }
            "saw_issues" => {
                #[derive(Deserialize)]
                struct Saw { #[serde(flatten)] which: crate::lists::Which, #[serde(flatten)] seen: crate::lists::Seen }
                #[derive(Deserialize)]
                struct P { issues: Vec<Saw> }
                let p: P = read(params)?;
                let all: Vec<_> = p.issues.into_iter().map(|s| (s.which, s.seen)).collect();
                work(move || daemon.core.lists.saw(&all))
            }
            "list_jira_accounts" => {
                read::<Nothing>(params)?;
                work(move || daemon.core.jira.list())
            }
            "connect_jira" => {
                #[derive(Deserialize)]
                struct P { site: String, email: String, token: crate::jira::keep::Token }
                let p: P = read(params)?;
                work(move || daemon.core.jira.connect(&p.site, &p.email, &p.token))
            }
            "remove_jira_account" => {
                #[derive(Deserialize)]
                struct P { id: String }
                let p: P = read(params)?;
                work(move || daemon.core.jira.remove(&p.id))
            }
            "list_jira_projects" => {
                #[derive(Deserialize)]
                struct P { account: String, #[serde(default)] query: String }
                let p: P = read(params)?;
                work(move || daemon.core.jira.projects(&p.account, &p.query))
            }
            "list_jira_boards" => {
                #[derive(Deserialize)]
                struct P { account: String, project: String }
                let p: P = read(params)?;
                work(move || daemon.core.jira.boards(&p.account, &p.project))
            }
            "open_jira_board" => {
                #[derive(Deserialize)]
                struct P { account: String, board: u64 }
                let p: P = read(params)?;
                work(move || daemon.core.jira.open_board(&p.account, p.board))
            }
            "list_jira_cards" => {
                #[derive(Deserialize)]
                struct P { account: String, board: u64, #[serde(flatten)] which: crate::jira::board::Which }
                let p: P = read(params)?;
                work(move || daemon.core.jira.board_cards(&p.account, p.board, &p.which))
            }
            "list_jira_issues" => {
                #[derive(Deserialize)]
                struct P { account: String, jql: String }
                let p: P = read(params)?;
                work(move || daemon.core.jira.issues(&p.account, &p.jql))
            }
            "list_jira_fields" => {
                #[derive(Deserialize)]
                struct P { account: String }
                let p: P = read(params)?;
                work(move || daemon.core.jira.sieves(&p.account))
            }
            "list_jira_choices" => {
                #[derive(Deserialize)]
                struct P { account: String, field: String, #[serde(default)] typed: String }
                let p: P = read(params)?;
                work(move || daemon.core.jira.choices(&p.account, &p.field, &p.typed))
            }
            "list_jira_filters" => {
                #[derive(Deserialize)]
                struct P { account: String }
                let p: P = read(params)?;
                work(move || daemon.core.jira.saved_filters(&p.account))
            }
            "list_jira_parts" => {
                #[derive(Deserialize)]
                struct P { account: String, key: String }
                let p: P = read(params)?;
                work(move || daemon.core.jira.parts(&p.account, &p.key))
            }
            "count_jira_parts" => {
                #[derive(Deserialize)]
                struct P { account: String, keys: Vec<String> }
                let p: P = read(params)?;
                work(move || daemon.core.jira.count_parts(&p.account, &p.keys))
            }
            "find_jira_issues" => {
                #[derive(Deserialize)]
                struct P { account: String, query: String, #[serde(default)] project: Option<String> }
                let p: P = read(params)?;
                work(move || daemon.core.jira.find(&p.account, &p.query, p.project.as_deref()))
            }
            "open_jira_issue" => {
                #[derive(Deserialize)]
                struct P { account: String, key: String }
                let p: P = read(params)?;
                work(move || daemon.core.jira.open_issue(&p.account, &p.key))
            }
            "list_jira_moves" => {
                #[derive(Deserialize)]
                struct P { account: String, key: String }
                let p: P = read(params)?;
                work(move || daemon.core.jira.issue_moves(&p.account, &p.key))
            }
            "move_jira_issue" => {
                #[derive(Deserialize)]
                struct P { account: String, key: String, transition: String, #[serde(default)] fields: Vec<crate::jira::fields::Given> }
                let p: P = read(params)?;
                work(move || daemon.core.jira.move_issue(&p.account, &p.key, &p.transition, &p.fields))
            }
            "rank_jira_issue" => {
                #[derive(Deserialize)]
                struct P { account: String, key: String, #[serde(default)] before: Option<String>, #[serde(default)] after: Option<String> }
                let p: P = read(params)?;
                work(move || daemon.core.jira.rank_issue(&p.account, &p.key, p.before.as_deref(), p.after.as_deref()))
            }
            "comment_jira_issue" => {
                #[derive(Deserialize)]
                struct P { account: String, key: String, body: String }
                let p: P = read(params)?;
                work(move || daemon.core.jira.comment(&p.account, &p.key, &p.body))
            }
            "read_jira_picture" => {
                #[derive(Deserialize)]
                struct P { account: String, id: String }
                let p: P = read(params)?;
                work(move || daemon.core.jira.picture(&p.account, &p.id))
            }
            "read_jira_face" => {
                #[derive(Deserialize)]
                struct P { url: String }
                let p: P = read(params)?;
                work(move || crate::jira::board::face(&p.url))
            }
            "list_jira_people" => {
                #[derive(Deserialize)]
                struct P { account: String, key: String, #[serde(default)] query: String }
                let p: P = read(params)?;
                work(move || daemon.core.jira.people(&p.account, &p.key, &p.query))
            }
            "assign_jira_issue" => {
                #[derive(Deserialize)]
                struct P { account: String, key: String, person: Option<String> }
                let p: P = read(params)?;
                work(move || daemon.core.jira.assign(&p.account, &p.key, p.person.as_deref()))
            }
            "find_jira_people" => {
                #[derive(Deserialize)]
                struct P { account: String, #[serde(default)] query: String }
                let p: P = read(params)?;
                work(move || daemon.core.jira.anyone(&p.account, &p.query))
            }
            "list_jira_types" => {
                #[derive(Deserialize)]
                struct P { account: String, project: String }
                let p: P = read(params)?;
                work(move || daemon.core.jira.types(&p.account, &p.project))
            }
            "list_jira_sprints" => {
                #[derive(Deserialize)]
                struct P { account: String, project: String }
                let p: P = read(params)?;
                work(move || daemon.core.jira.sprints(&p.account, &p.project))
            }
            "read_jira_form" => {
                #[derive(Deserialize)]
                struct P { account: String, project: String, r#type: String }
                let p: P = read(params)?;
                work(move || daemon.core.jira.fields_for(&p.account, &p.project, &p.r#type))
            }
            "read_jira_fields" => {
                #[derive(Deserialize)]
                struct P { account: String, key: String }
                let p: P = read(params)?;
                work(move || daemon.core.jira.issue_fields(&p.account, &p.key))
            }
            "edit_jira_issue" => {
                #[derive(Deserialize)]
                struct P { account: String, key: String, fields: Vec<crate::jira::fields::Given> }
                let p: P = read(params)?;
                work(move || daemon.core.jira.edit_issue(&p.account, &p.key, &p.fields))
            }
            "create_jira_issue" => {
                #[derive(Deserialize)]
                struct P { account: String, project: String, r#type: String, fields: Vec<crate::jira::fields::Given>, #[serde(default)] sprint: Option<u64> }
                let p: P = read(params)?;
                work(move || daemon.core.jira.make_issue(&p.account, &p.project, &p.r#type, &p.fields, p.sprint))
            }
            "list_jira_relations" => {
                #[derive(Deserialize)]
                struct P { account: String }
                let p: P = read(params)?;
                work(move || daemon.core.jira.relations(&p.account))
            }
            "link_jira_issues" => {
                #[derive(Deserialize)]
                struct P { account: String, relation: String, from: String, to: String }
                let p: P = read(params)?;
                work(move || daemon.core.jira.link(&p.account, &p.relation, &p.from, &p.to))
            }
            "unlink_jira_issues" => {
                #[derive(Deserialize)]
                struct P { account: String, link: String }
                let p: P = read(params)?;
                work(move || daemon.core.jira.unlink(&p.account, &p.link))
            }
            "detach_jira_file" => {
                #[derive(Deserialize)]
                struct P { account: String, file: String }
                let p: P = read(params)?;
                work(move || daemon.core.jira.detach(&p.account, &p.file))
            }
            "rewrite_jira_comment" => {
                #[derive(Deserialize)]
                struct P { account: String, key: String, comment: String, body: String }
                let p: P = read(params)?;
                work(move || daemon.core.jira.rewrite(&p.account, &p.key, &p.comment, &p.body))
            }
            "remove_jira_comment" => {
                #[derive(Deserialize)]
                struct P { account: String, key: String, comment: String }
                let p: P = read(params)?;
                work(move || daemon.core.jira.uncomment(&p.account, &p.key, &p.comment))
            }
            "watch_jira_issue" => {
                #[derive(Deserialize)]
                struct P { account: String, key: String, on: bool }
                let p: P = read(params)?;
                work(move || daemon.core.jira.watch(&p.account, &p.key, p.on))
            }
            "list_jira_changes" => {
                #[derive(Deserialize)]
                struct P { account: String, key: String }
                let p: P = read(params)?;
                work(move || daemon.core.jira.changes(&p.account, &p.key))
            }
            "list_jira_time" => {
                #[derive(Deserialize)]
                struct P { account: String, key: String }
                let p: P = read(params)?;
                work(move || daemon.core.jira.spent(&p.account, &p.key))
            }
            "log_jira_time" => {
                #[derive(Deserialize)]
                struct P { account: String, key: String, time: String, #[serde(default)] note: String }
                let p: P = read(params)?;
                work(move || daemon.core.jira.spend(&p.account, &p.key, &p.time, &p.note))
            }
            // One that `attach_file` has carried here.
            "attach_jira_file" => {
                #[derive(Deserialize)]
                struct P { account: String, key: String, file: String }
                let p: P = read(params)?;
                work(move || {
                    let (name, data) = daemon.conversations.take(&p.file).map_err(|e| e.message)?;
                    daemon.core.jira.attach(&p.account, &p.key, &name, &data)
                })
            }
            "read_jira_code" => {
                #[derive(Deserialize)]
                struct P { account: String, project: String }
                let p: P = read(params)?;
                work(move || daemon.core.code_of(&p.account, &p.project))
            }
            "read_jira_states" => {
                #[derive(Deserialize)]
                struct P { account: String, project: String }
                let p: P = read(params)?;
                work(move || daemon.core.jira.ways(&p.account, &p.project).map(|(states, ways)| json!({ "states": states, "ways": ways })))
            }
            "save_jira_states" => {
                #[derive(Deserialize)]
                struct P { account: String, project: String, ways: Option<crate::jira::ways::Ways> }
                let p: P = read(params)?;
                work(move || {
                    daemon.core.jira.save_ways(&p.account, &p.project, p.ways)?;
                    daemon.conversations.move_issues_soon();
                    Ok::<_, String>(())
                })
            }
            "reach_github" => {
                read::<Nothing>(params)?;
                work(move || Ok::<_, String>(daemon.core.reach_github()))
            }
            "check_jira" => {
                #[derive(Deserialize)]
                struct P { scope: crate::jira::Scope }
                let p: P = read(params)?;
                work(move || daemon.core.jira.check(&p.scope))
            }
            "read_profiles" => {
                read::<Nothing>(params)?;
                work(move || Ok::<_, WireError>(daemon.conversations.profiles()))
            }
            "save_profile" => {
                #[derive(Deserialize)]
                struct P { profile: crate::work::profiles::Profile }
                let p: P = read(params)?;
                work(move || daemon.conversations.save_profile(p.profile))
            }
            "remove_profile" => {
                #[derive(Deserialize)]
                struct P { id: String }
                let p: P = read(params)?;
                work(move || daemon.conversations.remove_profile(&p.id))
            }
            "choose_profile" => {
                #[derive(Deserialize)]
                #[serde(rename_all = "camelCase")]
                struct P { workspace_id: String, id: Option<String> }
                let p: P = read(params)?;
                work(move || daemon.conversations.choose_profile(&p.workspace_id, p.id.as_deref()))
            }
            "read_recipe" => {
                #[derive(Deserialize)]
                #[serde(rename_all = "camelCase")]
                struct P { workspace_id: String }
                let p: P = read(params)?;
                work(move || daemon.conversations.recipe(&p.workspace_id))
            }
            "save_recipe" => {
                #[derive(Deserialize)]
                #[serde(rename_all = "camelCase")]
                struct P { workspace_id: String, recipe: Option<crate::work::recipe::Recipe> }
                let p: P = read(params)?;
                work(move || daemon.conversations.save_recipe(&p.workspace_id, p.recipe))
            }

            _ => from_table(core.clone(), method, params)?,
        })
    }

    /// Start a session for this client: it may type, and it is sent the output.
    fn start<T: Serialize + 'static>(
        &self, peer: &Peer, info: Info, replace: bool,
        launch: impl FnOnce(Sink) -> Result<T, String> + Send + 'static,
    ) -> Answer {
        let (daemon, name, peer) = (self.daemon.clone(), self.name.clone(), peer.clone());
        work(move || {
            let session = info.session.clone();
            let (started, log) = daemon.start(info, replace, launch)?;
            peer.attach(&session, log, 0);
            // It left while this was starting, and what it held was let go of before
            // it held this.
            if !peer.is_open() {
                daemon.core.session_owners.release_window(&name);
            }
            Ok::<_, WireError>(started)
        })
    }
}

/// Where a session's output goes.
pub type Sink = Box<dyn Fn(Vec<u8>) + Send + Sync>;

impl Daemon {
    /// Start a session and list it.
    pub(super) fn start<T>(
        &self, info: Info, replace: bool, launch: impl FnOnce(Sink) -> Result<T, String>,
    ) -> Result<(T, Arc<OutputLog>), WireError> {
        let survived = |session: &str| self.core.pty.is_live(session);
        let (starting, to): (_, Writer) = self.ear.sessions.begin(info, replace, &survived)?;
        let started = launch(Box::new(move |bytes| to.write(&bytes)))?;
        let log = starting.done();
        self.ear.hub.sessions_changed();
        Ok((started, log))
    }

    /// End a session and take it off the list.
    pub(super) fn close(self: &Arc<Self>, session: &str, capture: Option<CaptureOnClose>) {
        self.core.close_session(session, capture);
        self.ear.sessions.remove(session);
        self.ear.hub.sessions_changed();
        self.close_left_shells();
    }
}
