//! Tauri commands for slice 16: full journal export/import (PRD §16), shared media panel,
//! tag explorer & bulk rename/merge, and opt-in link previews setting/cache.

use crate::commands::api;
use crate::link_preview::LinkPreviewCache;
use crate::settings_window::notify_changed;
use kinige_domain::{
    ApiError, ErrorCode, ExportImportMode, ExportImportReport, ExportInspectReport, ExportReport,
    SharedMediaKind, SharedMediaPage, TagRenameReport, TagSummary,
};
use kinige_store::{Now, Store};
use std::path::PathBuf;
use std::sync::{Mutex, PoisonError};
use tauri::{AppHandle, Runtime, State};
use tauri_plugin_dialog::DialogExt;

type ApiResult<T> = Result<T, ApiError>;

/// Holds the folder picked by the native Rust dialog during `inspect_journal_export` so the frontend
/// never passes arbitrary filesystem paths to `import_journal_export` (PRD §12.3).
#[derive(Default)]
pub struct ExportImportSession(Mutex<Option<PathBuf>>);

impl ExportImportSession {
    fn set(&self, path: PathBuf) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = Some(path);
    }

    fn peek(&self) -> Option<PathBuf> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn clear(&self) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }
}

/// Picks a destination folder via the native OS dialog and exports the full portable journal archive (PRD §16).
/// Returns `Ok(None)` if the user cancelled the folder picker.
#[tauri::command(async)]
pub fn export_journal<R: Runtime>(
    app: AppHandle<R>,
    store: State<'_, Store>,
) -> ApiResult<Option<ExportReport>> {
    let Some(picked) = app.dialog().file().blocking_pick_folder() else {
        return Ok(None);
    };
    let path = picked
        .into_path()
        .map_err(|_| ApiError::from(ErrorCode::FolderPickFailed))?;
    let report = store.export_journal(&path, &Now::system()).map_err(api)?;
    Ok(Some(report))
}

/// Picks a Kinige export folder via the native OS dialog, verifies all SHA-256 digests, and returns a preview.
/// Returns `Ok(None)` if the user cancelled the folder picker.
#[tauri::command(async)]
pub fn inspect_journal_export<R: Runtime>(
    app: AppHandle<R>,
    store: State<'_, Store>,
    session: State<'_, ExportImportSession>,
) -> ApiResult<Option<ExportInspectReport>> {
    let Some(picked) = app.dialog().file().blocking_pick_folder() else {
        return Ok(None);
    };
    let path = picked
        .into_path()
        .map_err(|_| ApiError::from(ErrorCode::FolderPickFailed))?;
    let report = store.inspect_journal_export(&path).map_err(api)?;
    session.set(path);
    Ok(Some(report))
}

/// Imports the previously inspected Kinige export folder in `restore`, `merge`, or `copy` mode (PRD §16).
/// Session stays valid on failure (e.g. `ExportRestoreNotEmpty`) so the user can switch mode and retry.
#[tauri::command(async)]
pub fn import_journal_export<R: Runtime>(
    app: AppHandle<R>,
    store: State<'_, Store>,
    session: State<'_, ExportImportSession>,
    mode: ExportImportMode,
) -> ApiResult<ExportImportReport> {
    let Some(path) = session.peek() else {
        return Err(ErrorCode::ImportSessionExpired.into());
    };
    let report = store
        .import_journal_export(&path, mode, &Now::system())
        .map_err(api)?;
    session.clear();
    crate::tray::refresh(&app);
    Ok(report)
}

/// Lists shared media, files, voice notes, or extracted links for one chat or all chats (slice 16).
#[tauri::command(async)]
pub fn list_shared_media(
    store: State<'_, Store>,
    chat_id: Option<String>,
    kind: SharedMediaKind,
    limit: Option<u32>,
) -> ApiResult<SharedMediaPage> {
    store
        .list_shared_media(chat_id.as_deref(), kind, limit.unwrap_or(100))
        .map_err(api)
}

/// Lists `#tags` and their live entry counts (optionally scoped to `chat_id`).
#[tauri::command(async)]
pub fn list_tags(store: State<'_, Store>, chat_id: Option<String>) -> ApiResult<Vec<TagSummary>> {
    store.list_tags(chat_id.as_deref()).map_err(api)
}

/// Renames / merges `#from_tag` to `#to_tag` across all live writable entries in one transaction.
#[tauri::command(async)]
pub fn rename_tag<R: Runtime>(
    app: AppHandle<R>,
    store: State<'_, Store>,
    from_tag: String,
    to_tag: String,
) -> ApiResult<TagRenameReport> {
    let report = store
        .rename_tag(&from_tag, &to_tag, &Now::system())
        .map_err(api)?;
    crate::tray::refresh(&app);
    Ok(report)
}

/// Turns opt-in client-side link previews on or off from the Settings window (PRD §2.3).
/// Turning off clears the local preview cache as well.
#[tauri::command(async)]
pub fn set_link_previews<R: Runtime>(
    app: AppHandle<R>,
    store: State<'_, Store>,
    cache: State<'_, LinkPreviewCache>,
    enabled: bool,
) -> ApiResult<()> {
    store.set_link_previews(enabled).map_err(api)?;
    if !enabled {
        cache.clear(store.data_dir());
    }
    notify_changed(&app);
    Ok(())
}

/// Clears the local cached link previews file (`<data_dir>/link-previews.json`) and notifies windows.
#[tauri::command(async)]
pub fn clear_link_preview_cache<R: Runtime>(
    app: AppHandle<R>,
    store: State<'_, Store>,
    cache: State<'_, LinkPreviewCache>,
) -> ApiResult<()> {
    cache.clear(store.data_dir());
    notify_changed(&app);
    Ok(())
}
