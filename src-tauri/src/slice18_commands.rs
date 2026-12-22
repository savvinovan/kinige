//! Tauri main-window commands for Slice 18: Note Templates and Journal Statistics & Streaks.

use crate::commands::{api, get_language};
use kinige_domain::{ApiError, JournalStats, NoteTemplate};
use kinige_store::{Now, Store};
use tauri::State;

type ApiResult<T> = Result<T, ApiError>;

/// Computes live journal statistics, writing streaks, 30-day chart, weekday/hour distribution, top chats and top tags.
#[tauri::command(async)]
pub fn get_journal_stats(store: State<'_, Store>) -> ApiResult<JournalStats> {
    store.get_journal_stats(&Now::system()).map_err(api)
}

/// Lists local note templates (falls back to localized starter templates before the first edit or deletion).
#[tauri::command(async)]
pub fn list_note_templates(store: State<'_, Store>) -> ApiResult<Vec<NoteTemplate>> {
    store.list_note_templates(get_language()).map_err(api)
}

/// Creates or updates a local note template (validated, unique slug, capped at 50).
#[tauri::command(async)]
pub fn save_note_template(
    store: State<'_, Store>,
    template: NoteTemplate,
) -> ApiResult<NoteTemplate> {
    store
        .save_note_template(template, get_language())
        .map_err(api)
}

/// Deletes a local note template by id.
#[tauri::command(async)]
pub fn delete_note_template(store: State<'_, Store>, id: String) -> ApiResult<()> {
    store.delete_note_template(&id, get_language()).map_err(api)
}
