use super::{ApiResult, DesktopAccount, DesktopSync, account_error, local};
use kinige_crypto::secret::Password;
use kinige_domain::sync_ui::{SyncStatus, SyncView};
use kinige_domain::{ApiError, ErrorCode};
use kinige_store::Store;
use kinige_sync::{AccountError, OfflineSession, SavedAccount, claim_device_identity};
use tauri::{AppHandle, Manager, Runtime};

#[tauri::command]
pub(crate) async fn sync_sign_out<R: Runtime>(app: AppHandle<R>) -> ApiResult<SyncView> {
    end_session(app, None).await
}

#[tauri::command]
pub(crate) async fn sync_delete_account<R: Runtime>(
    app: AppHandle<R>,
    password: String,
) -> ApiResult<SyncView> {
    let password = Password::new(password.into_bytes());
    if password.is_empty() || password.len() > 4096 {
        return Err(ErrorCode::SyncLoginRefused.into());
    }
    end_session(app, Some(password)).await
}

async fn end_session<R: Runtime>(
    app: AppHandle<R>,
    delete: Option<Password>,
) -> ApiResult<SyncView> {
    let device = app.state::<DesktopSync>();
    let mut runtime = device.runtime.lock().await;
    let active = runtime
        .account
        .clone()
        .ok_or_else(|| ApiError::from(ErrorCode::SyncLoginRefused))?;
    if let Some(password) = delete {
        active
            .accounts
            .delete_remote_account(password)
            .await
            .map_err(account_error)?;
    } else {
        active.accounts.log_out().await.map_err(account_error)?;
    }
    if let Some(worker) = runtime.worker.take() {
        worker.abort();
        let _ = worker.await;
    }
    let Some(SavedAccount::Offline(session)) = active
        .accounts
        .current_account()
        .await
        .map_err(account_error)?
    else {
        return Err(ErrorCode::Internal.into());
    };
    let store = app.state::<Store>().inner().clone();
    let view = offline_journal(store, &active, session).await?;
    device.replace_view(&app, view.clone());
    Ok(view)
}

pub(super) async fn offline_journal(
    store: Store,
    active: &DesktopAccount,
    session: OfflineSession,
) -> ApiResult<SyncView> {
    let status = if session.deleted {
        local(move || store.retire_deleted_sync(&session.account_id)).await?;
        SyncStatus::Deleted
    } else {
        claim_device_identity(active.vault.clone(), store.clone())
            .await
            .map_err(|error| account_error(AccountError::Vault(error)))?;
        local(move || store.install_sync_key(&session.account_id, session.dek)).await?;
        SyncStatus::LoginRequired
    };
    Ok(SyncView {
        status,
        login: Some(session.login),
        server: Some(active.http.endpoint().to_string()),
        file_credentials: active.vault.using_file_fallback(),
    })
}
