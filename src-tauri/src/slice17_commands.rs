//! Tauri main-window commands for Slice 17 chat trash (PRD §2.1, ADR-0001 §3.5).

use crate::commands::api;
use kinige_domain::{ApiError, ChatSummary, TrashedChat};
use kinige_store::{Now, Store};
use tauri::{AppHandle, Runtime, State};

type ApiResult<T> = Result<T, ApiError>;

/// Moves a custom chat to the 30-day trash (Inbox is protected).
#[tauri::command(async)]
pub fn delete_chat<R: Runtime>(
    app: AppHandle<R>,
    store: State<'_, Store>,
    id: String,
) -> ApiResult<()> {
    store.delete_chat(&id, &Now::system()).map_err(api)?;
    crate::tray::refresh(&app);
    Ok(())
}

/// Restores a custom chat from the trash.
#[tauri::command(async)]
pub fn restore_chat<R: Runtime>(
    app: AppHandle<R>,
    store: State<'_, Store>,
    id: String,
) -> ApiResult<ChatSummary> {
    let summary = store.restore_chat(&id, &Now::system()).map_err(api)?;
    crate::tray::refresh(&app);
    Ok(summary)
}

/// Lists custom chats currently in the trash.
#[tauri::command(async)]
pub fn list_trashed_chats(store: State<'_, Store>) -> ApiResult<Vec<TrashedChat>> {
    store.list_trashed_chats(&Now::system()).map_err(api)
}

/// Permanently deletes a trashed custom chat and all of its entries/attachments.
#[tauri::command(async)]
pub fn purge_chat<R: Runtime>(
    app: AppHandle<R>,
    store: State<'_, Store>,
    id: String,
) -> ApiResult<()> {
    store.purge_chat(&id, &Now::system()).map_err(api)?;
    crate::tray::refresh(&app);
    Ok(())
}
