//! Main-window commands for slice 14 feed power features: atomic batch delete/restore/move,
//! version history listing, date jump lookup, and weighted random entry lookup.

use crate::commands::api;
use kinige_domain::{
    ApiError, ForestTarget, MessageRevisionView, MessageView, SmartViewKind, SmartViewPage,
};
use kinige_store::{Now, Store};
use tauri::{AppHandle, Runtime, State};

type ApiResult<T> = Result<T, ApiError>;

/// Moves a batch of selected entries to the trash in one transaction.
#[tauri::command(async)]
pub fn delete_messages<R: Runtime>(
    app: AppHandle<R>,
    store: State<'_, Store>,
    ids: Vec<String>,
) -> ApiResult<u32> {
    let changed = store.delete_messages(&ids, &Now::system()).map_err(api)?;
    crate::tray::refresh(&app);
    Ok(changed)
}

/// Restores a batch of trashed entries in one transaction (undo for batch delete).
#[tauri::command(async)]
pub fn restore_messages<R: Runtime>(
    app: AppHandle<R>,
    store: State<'_, Store>,
    ids: Vec<String>,
) -> ApiResult<u32> {
    let restored = store.restore_messages(&ids, &Now::system()).map_err(api)?;
    crate::tray::refresh(&app);
    Ok(restored)
}

/// Moves a batch of selected live entries to another chat in one transaction.
#[tauri::command(async)]
pub fn move_messages<R: Runtime>(
    app: AppHandle<R>,
    store: State<'_, Store>,
    ids: Vec<String>,
    chat_id: String,
) -> ApiResult<u32> {
    let moved = store
        .move_messages(&ids, &chat_id, &Now::system())
        .map_err(api)?;
    crate::tray::refresh(&app);
    Ok(moved)
}

/// Lists saved past versions (`edit` and `conflict` text snapshots) of one entry, newest first.
#[tauri::command(async)]
pub fn list_message_revisions(
    store: State<'_, Store>,
    id: String,
) -> ApiResult<Vec<MessageRevisionView>> {
    store.list_message_revisions(&id).map_err(api)
}

/// Finds the first live entry on `date` in `chat_id` (or the nearest earlier/later day).
#[tauri::command(async)]
pub fn get_date_jump_target(
    store: State<'_, Store>,
    chat_id: String,
    date: String,
) -> ApiResult<Option<ForestTarget>> {
    store.date_jump_target(&chat_id, &date).map_err(api)
}

/// Picks a weighted random live entry (3x weight for favorites and photo entries).
#[tauri::command(async)]
pub fn get_random_entry(
    store: State<'_, Store>,
    chat_id: Option<String>,
) -> ApiResult<Option<ForestTarget>> {
    store.random_entry(chat_id.as_deref()).map_err(api)
}

/// Lists cross-chat smart view entries (favorites or tasks) plus live sidebar counts (slice 15).
#[tauri::command(async)]
pub fn list_smart_entries(
    store: State<'_, Store>,
    kind: SmartViewKind,
    limit: Option<u32>,
) -> ApiResult<SmartViewPage> {
    store
        .list_smart_entries(kind, limit.unwrap_or(100))
        .map_err(api)
}

/// Lists live pinned entries in `chat_id`, newest-pinned first (slice 15).
#[tauri::command(async)]
pub fn list_pinned_messages(
    store: State<'_, Store>,
    chat_id: String,
) -> ApiResult<Vec<MessageView>> {
    store.list_pinned_messages(&chat_id).map_err(api)
}

/// Records that the user returned to `date` so its forest tree grows undergrowth (PRD §2.3, slice 15).
#[tauri::command(async)]
pub fn record_forest_reread(store: State<'_, Store>, date: String) -> ApiResult<()> {
    store.record_forest_reread(&date).map_err(api)
}
