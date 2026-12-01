//! Native recovery kit dialog and the main window's narrow command surface.

use super::{ApiResult, DesktopSync, account_error, activated, set_status};
use kinige_crypto::secret::{Password, SecretBytes};
use kinige_domain::sync_ui::{RecoveryKitStatus, SyncStatus};
use kinige_domain::{ApiError, ErrorCode};
use kinige_store::Store;
use kinige_sync::{AccountError, HttpError, save_recovery_pdf};
use tauri::{AppHandle, Manager, Runtime};
use tauri_plugin_dialog::DialogExt;

#[tauri::command]
pub(crate) async fn sync_reissue_status<R: Runtime>(
    app: AppHandle<R>,
) -> ApiResult<RecoveryKitStatus> {
    let device = app.state::<DesktopSync>();
    let runtime = device.runtime.lock().await;
    let Some(active) = &runtime.account else {
        return Ok(RecoveryKitStatus::None);
    };
    active
        .accounts
        .reissue_status()
        .await
        .map_err(account_error)
}

#[tauri::command]
pub(crate) async fn sync_prepare_reissue<R: Runtime>(
    app: AppHandle<R>,
    password: String,
) -> ApiResult<String> {
    let password = Password::new(password.into_bytes());
    if password.is_empty() || password.len() > 4096 {
        return Err(ErrorCode::SyncLoginRefused.into());
    }
    let device = app.state::<DesktopSync>();
    let mut runtime = device.runtime.lock().await;
    let active = runtime.account.clone().ok_or_else(no_account)?;
    let prepared = active.accounts.prepare_reissue(password).await;
    // `prepare_reissue` rotates the bearer token on the server before writing `PendingCredentials`:
    // always restart the worker with the refreshed session so a vault error never leaves a revoked token live.
    if let Ok(Some(session)) = active.accounts.current_session().await
        && let Some(store) = app.try_state::<Store>()
        && let Ok((runner, view)) = activated(
            store.inner().clone(),
            active.http.clone(),
            session,
            &active.vault,
        )
        .await
    {
        device.start_worker(&mut runtime.worker, app.clone(), runner, view);
    }
    let words = prepared.map_err(account_error)?;
    String::from_utf8(words.as_slice().to_vec()).map_err(|_| ErrorCode::Internal.into())
}

#[tauri::command]
pub(crate) async fn sync_save_reissue<R: Runtime>(app: AppHandle<R>) -> ApiResult<bool> {
    let device = app.state::<DesktopSync>();
    let runtime = device.runtime.lock().await;
    let active = runtime.account.as_ref().ok_or_else(no_account)?;
    let picker = app.clone();
    active
        .accounts
        .save_reissued_words(move |words| save_pdf(&picker, words))
        .await
        .map_err(account_error)
}

#[tauri::command]
pub(crate) async fn sync_submit_reissue<R: Runtime>(app: AppHandle<R>) -> ApiResult<bool> {
    let device = app.state::<DesktopSync>();
    let mut runtime = device.runtime.lock().await;
    let active = runtime.account.as_ref().ok_or_else(no_account)?;
    let result = match active.accounts.submit_reissue().await {
        Ok(()) => Ok(true),
        Err(AccountError::CredentialsChanged) => {
            active.accounts.settle_reissue_after_password_change().await
        }
        Err(error) => Err(error),
    };
    if matches!(result, Err(AccountError::Http(HttpError::Auth))) {
        if let Some(previous) = runtime.worker.take() {
            previous.abort();
        }
        set_status(&app, &device.view, SyncStatus::LoginRequired);
    }
    result.map_err(account_error)
}

#[tauri::command]
pub(crate) async fn sync_cancel_reissue<R: Runtime>(app: AppHandle<R>) -> ApiResult<()> {
    let device = app.state::<DesktopSync>();
    let runtime = device.runtime.lock().await;
    let active = runtime.account.as_ref().ok_or_else(no_account)?;
    active
        .accounts
        .cancel_unsaved_reissue()
        .await
        .map_err(account_error)
}

pub(super) fn save_pdf<R: Runtime>(app: &AppHandle<R>, words: &str) -> Result<bool, AccountError> {
    // Called off the event loop by Accounts, and the file dialog handles the native UI thread.
    let mut dialog = app
        .dialog()
        .file()
        .set_file_name("Kinige recovery words.pdf")
        .add_filter("PDF", &["pdf"]);
    if let Some(parent) = app
        .get_webview_window(crate::settings_window::SETTINGS_LABEL)
        .or_else(|| app.get_webview_window(crate::capture::MAIN_LABEL))
    {
        dialog = dialog.set_parent(&parent);
    }
    let Some(chosen) = dialog.blocking_save_file() else {
        return Ok(false);
    };
    let destination = chosen.into_path().map_err(|_| AccountError::RecoverySave)?;
    save_recovery_pdf(&destination, &SecretBytes::new(words.as_bytes().to_vec()))?;
    Ok(true)
}

fn no_account() -> ApiError {
    ErrorCode::SyncLoginRefused.into()
}
