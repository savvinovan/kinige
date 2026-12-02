//! Main-window commands for slice 14 feed power features: atomic batch delete/restore/move,
//! version history listing, date jump lookup, and weighted random entry lookup.

use crate::commands::api;
use kinige_domain::{ApiError, ForestTarget, MessageRevisionView};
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
