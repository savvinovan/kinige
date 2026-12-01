use super::{ApiResult, DesktopSync, local};
use kinige_domain::sync_ui::{ConflictPage, QuarantineCursor, QuarantineEntry};
use kinige_domain::{ApiError, ErrorCode};
use kinige_store::{Now, Store};
use tauri::{AppHandle, Manager, Runtime};

#[tauri::command]
pub(crate) async fn sync_list_quarantine<R: Runtime>(
    app: AppHandle<R>,
    after: Option<QuarantineCursor>,
) -> ApiResult<Vec<QuarantineEntry>> {
    let store = open_journal(&app)?;
    local(move || store.list_sync_quarantine(after.as_ref())).await
}

#[tauri::command]
pub(crate) async fn sync_restore_quarantine<R: Runtime>(
    app: AppHandle<R>,
    id: String,
) -> ApiResult<()> {
    let store = open_journal(&app)?;
    local(move || store.restore_sync_quarantine(&id, &Now::system())).await?;
    app.state::<DesktopSync>().wake.notify_one();
    crate::window_events::emit_window(
        &app,
        crate::capture::MAIN_LABEL,
        crate::capture::ENTRIES_CHANGED,
        serde_json::Value::Null,
    );
    Ok(())
}

#[tauri::command]
pub(crate) async fn sync_discard_quarantine<R: Runtime>(
    app: AppHandle<R>,
    id: String,
) -> ApiResult<()> {
    let store = open_journal(&app)?;
    local(move || store.discard_sync_quarantine(&id)).await
}

#[tauri::command]
pub(crate) async fn sync_list_conflicts<R: Runtime>(
    app: AppHandle<R>,
    id: String,
    after: Option<String>,
) -> ApiResult<ConflictPage> {
    let store = open_journal(&app)?;
    local(move || store.list_sync_conflicts(&id, after.as_deref())).await
}

fn open_journal<R: Runtime>(app: &AppHandle<R>) -> ApiResult<Store> {
    app.try_state::<Store>()
        .map(|store| store.inner().clone())
        .ok_or_else(|| ApiError::from(ErrorCode::Internal))
}
