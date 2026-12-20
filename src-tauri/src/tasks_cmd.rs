//! The board and the tracker, as the window reaches them. The work is in
//! `core::tracker`, and so are the docs of what each of these does.
//!
//! Every one carries `(async)`: a file board reads a directory that may be on a
//! network mount. See the head of `commands.rs`.

use crate::commands::AppState;
use cowork_core::core::tracker::{
    self, BoardCapabilities, MigrationOffer, RewriteReport, StepUsage, TaskDraftInput,
    TrackerRootPreview,
};
use cowork_core::tasks::board::{BoardConfig, StepId};
use cowork_core::tasks::migrate::MigrationReport;
use cowork_core::tasks::model::Task;
use cowork_core::tasks::provider::TaskPatch;
use tauri::State;

#[tauri::command(async)]
pub fn tracker_root_preview(workspace_name: String, picked_path: String) -> TrackerRootPreview {
    tracker::tracker_root_preview(workspace_name, picked_path)
}

#[tauri::command(async)]
pub fn tasks_capabilities(
    state: State<AppState>,
    workspace_id: String,
) -> Result<Option<BoardCapabilities>, String> {
    state.core.tasks_capabilities(workspace_id)
}

#[tauri::command(async)]
pub fn tasks_list(
    state: State<AppState>,
    workspace_id: String,
    limit: Option<usize>,
) -> Result<Vec<Task>, String> {
    state.core.tasks_list(workspace_id, limit)
}

#[tauri::command(async)]
pub fn tasks_create(
    state: State<AppState>,
    workspace_id: String,
    draft: TaskDraftInput,
) -> Result<Task, String> {
    state.core.tasks_create(workspace_id, draft)
}

#[tauri::command(async)]
pub fn tasks_resolve(
    state: State<AppState>,
    workspace_id: String,
    id: String,
) -> Result<Task, String> {
    state.core.tasks_resolve(workspace_id, id)
}

#[tauri::command(async)]
pub fn tasks_update(
    state: State<AppState>,
    workspace_id: String,
    id: String,
    patch: TaskPatch,
) -> Result<Task, String> {
    state.core.tasks_update(workspace_id, id, patch)
}

#[tauri::command(async)]
pub fn tasks_open_counts(
    state: State<AppState>,
) -> Result<std::collections::HashMap<String, usize>, String> {
    state.core.tasks_open_counts()
}

#[tauri::command(async)]
pub fn tracker_open_count(
    state: State<AppState>,
    workspace_id: String,
) -> Result<Option<usize>, String> {
    state.core.tracker_open_count(workspace_id)
}

#[tauri::command(async)]
pub fn tasks_watch_sync(state: State<AppState>) -> Result<(), String> {
    state.core.tasks_watch_sync()
}

#[tauri::command(async)]
pub fn tasks_migration_status(
    state: State<AppState>,
    workspace_id: String,
) -> Result<Option<MigrationOffer>, String> {
    state.core.tasks_migration_status(workspace_id)
}

#[tauri::command(async)]
pub fn tasks_migrate(
    state: State<AppState>,
    workspace_id: String,
) -> Result<MigrationReport, String> {
    state.core.tasks_migrate(workspace_id)
}

#[tauri::command(async)]
pub fn tasks_migration_dismiss(state: State<AppState>, workspace_id: String) -> Result<(), String> {
    state.core.tasks_migration_dismiss(workspace_id)
}

#[tauri::command(async)]
pub fn board_config_save(
    state: State<AppState>,
    workspace_id: String,
    config: BoardConfig,
) -> Result<(), String> {
    state.core.board_config_save(workspace_id, config)
}

#[tauri::command(async)]
pub fn board_step_rewrite(
    state: State<AppState>,
    workspace_id: String,
    from: StepId,
    to: StepId,
    config: BoardConfig,
) -> Result<RewriteReport, String> {
    state.core.board_step_rewrite(workspace_id, from, to, config)
}

#[tauri::command(async)]
pub fn board_step_usage(
    state: State<AppState>,
    workspace_id: String,
) -> Result<Vec<StepUsage>, String> {
    state.core.board_step_usage(workspace_id)
}
