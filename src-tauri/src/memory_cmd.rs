//! Memory, as the window reaches it. The work and the docs are in `memory`.

use cowork_core::memory::{self, corpus, queue, rooms, sidecar, CaptureOffer, Note};

#[tauri::command]
pub fn memory_capture_offer(session: String, cli_kind: Option<String>) -> CaptureOffer {
    memory::memory_capture_offer(session, cli_kind)
}

#[tauri::command]
pub fn memory_rooms() -> Vec<rooms::Room> {
    memory::memory_rooms()
}

#[tauri::command]
pub fn memory_save_room(name: String, description: String) -> Result<String, String> {
    memory::memory_save_room(name, description)
}

#[tauri::command]
pub fn memory_retire_room(name: String) -> Result<bool, String> {
    memory::memory_retire_room(name)
}

#[tauri::command]
pub fn memory_rename_room(from: String, to: String) -> Result<String, String> {
    memory::memory_rename_room(from, to)
}

#[tauri::command]
pub fn memory_forget_capture_answer() -> Result<(), String> {
    memory::memory_forget_capture_answer()
}

#[tauri::command]
pub fn memory_status() -> Result<sidecar::Status, String> {
    memory::memory_status()
}

#[tauri::command]
pub fn memory_search(
    query: String,
    workspace_id: Option<String>,
    top: Option<usize>,
) -> Result<Vec<sidecar::Hit>, String> {
    memory::memory_search(query, workspace_id, top)
}

#[tauri::command]
pub fn memory_warm() -> bool {
    memory::memory_warm()
}

#[tauri::command]
pub fn memory_notes() -> Result<Vec<corpus::Listed>, String> {
    memory::memory_notes()
}

#[tauri::command]
pub fn memory_facts(workspace_id: String) -> Result<Vec<corpus::Fact>, String> {
    memory::memory_facts(workspace_id)
}

#[tauri::command]
pub fn memory_add_fact(workspace_id: String, fact: String) -> Result<(), String> {
    memory::memory_add_fact(workspace_id, fact)
}

#[tauri::command]
pub fn memory_supersede_fact(
    workspace_id: String,
    old: String,
    replacement: String,
) -> Result<bool, String> {
    memory::memory_supersede_fact(workspace_id, old, replacement)
}

#[tauri::command]
pub fn memory_add_lesson(
    room: String,
    workspace: String,
    severity: String,
    category: String,
    what: String,
    avoid: String,
) -> Result<(), String> {
    memory::memory_add_lesson(room, workspace, severity, category, what, avoid)
}

#[tauri::command]
pub fn memory_write_note(
    workspace_id: String,
    title: String,
    tldr: String,
    body: String,
) -> Result<String, String> {
    memory::memory_write_note(workspace_id, title, tldr, body)
}

#[tauri::command]
pub fn memory_save_note(file: String, markdown: String) -> Result<(), String> {
    memory::memory_save_note(file, markdown)
}

#[tauri::command]
pub fn memory_read_note(file: String) -> Result<Note, String> {
    memory::memory_read_note(file)
}

#[tauri::command]
pub fn memory_download_model() -> bool {
    memory::memory_download_model()
}

#[tauri::command]
pub fn memory_retry_job(job_id: String) -> Result<bool, String> {
    memory::memory_retry_job(job_id)
}

#[tauri::command]
pub fn memory_jobs() -> Vec<queue::WrapupJob> {
    memory::memory_jobs()
}
