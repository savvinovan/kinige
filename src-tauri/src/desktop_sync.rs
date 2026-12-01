//! Account activation and one supervised sync worker for the open journal.

pub(crate) mod credentials;
mod download;
pub(crate) mod quarantine;
pub(crate) mod session_end;
pub(crate) mod words;

use kinige_crypto::secret::Password;
use kinige_domain::sync_ui::{SyncStatus, SyncView};
use kinige_domain::{ApiError, ErrorCode};
use kinige_store::{Store, StoreError};
use kinige_sync::{
    AccountError, Accounts, HttpError, NativeVault, Rejection, SavedAccount, SecretVault, Session,
    SyncCycle, SyncError, SyncHttp, SyncRunner, VaultError, claim_device_identity,
};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;
use tauri::{AppHandle, Manager, Runtime, State};
use tokio::sync::{Mutex as AsyncMutex, Notify};
use tokio::task::JoinHandle;

type ApiResult<T> = Result<T, ApiError>;
const STATUS_CHANGED: &str = "sync-status-changed";

#[derive(Default)]
pub(crate) struct DesktopSync {
    runtime: AsyncMutex<SyncRuntime>,
    view: Arc<Mutex<SyncView>>,
    wake: Arc<Notify>,
}

#[derive(Default)]
struct SyncRuntime {
    worker: Option<JoinHandle<()>>,
    account: Option<Arc<DesktopAccount>>,
}

struct DesktopAccount {
    http: SyncHttp,
    vault: Arc<NativeVault>,
    accounts: Accounts,
}

impl DesktopAccount {
    fn new(http: SyncHttp, vault: Arc<NativeVault>) -> Arc<Self> {
        Arc::new(Self {
            accounts: Accounts::new(http.clone(), vault.clone()),
            http,
            vault,
        })
    }
}

impl DesktopSync {
    fn view(&self) -> SyncView {
        self.view
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn replace_view<R: Runtime>(&self, app: &AppHandle<R>, next: SyncView) {
        *self.view.lock().unwrap_or_else(PoisonError::into_inner) = next;
        emit_status_changed(app);
    }

    fn start_worker<R: Runtime>(
        &self,
        worker: &mut Option<JoinHandle<()>>,
        app: AppHandle<R>,
        runner: SyncRunner,
        next: SyncView,
    ) {
        if let Some(previous) = worker.take() {
            previous.abort();
        }
        self.replace_view(&app, next);
        let view = Arc::clone(&self.view);
        let wake = Arc::clone(&self.wake);
        *worker = Some(tokio::spawn(async move {
            tokio::select! {
                () = supervise(&app, &runner, &view, &wake) => {}
                () = download::fetch(&app, &runner, &view) => {}
            }
        }));
    }
}

pub(crate) fn start<R: Runtime>(app: &AppHandle<R>) {
    let app = app.clone();
    let store = app.state::<Store>().inner().clone();
    tauri::async_runtime::spawn(async move {
        let device = app.state::<DesktopSync>();
        let mut runtime = device.runtime.lock().await;
        if runtime.worker.is_some() || runtime.account.is_some() {
            return;
        }
        let Ok((true, account)) = local({
            let store = store.clone();
            move || store.sync_account()
        })
        .await
        else {
            return;
        };
        let result = resume(&app, store).await;
        match result {
            Ok(Some(saved)) => {
                runtime.account = Some(saved.account);
                if let Some(runner) = saved.runner {
                    device.start_worker(&mut runtime.worker, app.clone(), runner, saved.view);
                } else {
                    device.replace_view(&app, saved.view);
                }
            }
            Ok(None) if account.is_some() => {
                set_status(&app, &device.view, SyncStatus::LoginRequired)
            }
            Ok(None) => {}
            Err(_) => set_status(&app, &device.view, SyncStatus::Blocked),
        }
    });
}

#[tauri::command]
pub(crate) fn sync_status(sync: State<'_, DesktopSync>) -> SyncView {
    sync.view()
}

#[tauri::command]
pub(crate) fn sync_now<R: Runtime>(app: AppHandle<R>, sync: State<'_, DesktopSync>) {
    if sync.view().status == SyncStatus::Blocked && app.try_state::<Store>().is_some() {
        start(&app);
    } else {
        sync.wake.notify_one();
    }
}

#[tauri::command]
pub(crate) async fn sync_login<R: Runtime>(
    app: AppHandle<R>,
    server: String,
    login: String,
    password: String,
) -> ApiResult<SyncView> {
    let password = Password::new(password.into_bytes());
    let http = SyncHttp::new(&server).map_err(|error| account_error(AccountError::Http(error)))?;
    if password.is_empty() || password.len() > 4096 || login.len() > 254 {
        return Err(ErrorCode::SyncLoginRefused.into());
    }
    let store = app
        .try_state::<Store>()
        .ok_or_else(|| ApiError::from(ErrorCode::Internal))?
        .inner()
        .clone();
    let device = app.state::<DesktopSync>();
    let mut runtime = device.runtime.lock().await;
    let bound = local({
        let store = store.clone();
        move || {
            let (_, account) = store.sync_account()?;
            store.mark_sync_setup_started()?;
            Ok(account)
        }
    })
    .await?;
    let account = match &runtime.account {
        Some(active) if active.http.endpoint() == http.endpoint() => Arc::clone(active),
        _ => DesktopAccount::new(http.clone(), vault(&app, &store)?),
    };
    let session = account
        .accounts
        .login_for_account(&login, password, bound.as_deref())
        .await
        .map_err(account_error)?;
    let (runner, view) = activated(store, http, session, &account.vault).await?;
    runtime.account = Some(account);
    device.start_worker(&mut runtime.worker, app.clone(), runner, view.clone());
    Ok(view)
}

struct Resume {
    account: Arc<DesktopAccount>,
    runner: Option<SyncRunner>,
    view: SyncView,
}

async fn resume<R: Runtime>(app: &AppHandle<R>, store: Store) -> ApiResult<Option<Resume>> {
    let vault = vault(app, &store)?;
    let provider: Arc<dyn SecretVault> = vault.clone();
    let Some((http, saved)) = Accounts::resume_account(provider)
        .await
        .map_err(account_error)?
    else {
        return Ok(None);
    };
    let account = DesktopAccount::new(http.clone(), vault.clone());
    let (runner, view) = match saved {
        SavedAccount::Active(session) => {
            let (runner, view) = activated(store, http, session, &vault).await?;
            (Some(runner), view)
        }
        SavedAccount::Offline(session) => (
            None,
            session_end::offline_journal(store, &account, session).await?,
        ),
    };
    Ok(Some(Resume {
        runner,
        view,
        account,
    }))
}

async fn activated(
    store: Store,
    http: SyncHttp,
    session: Session,
    vault: &Arc<NativeVault>,
) -> ApiResult<(SyncRunner, SyncView)> {
    let bound = local({
        let store = store.clone();
        move || store.sync_account()
    })
    .await?
    .1;
    if bound.is_some_and(|account| account != session.account_id) {
        return Err(ErrorCode::SyncWrongAccount.into());
    }
    claim_device_identity(vault.clone(), store.clone())
        .await
        .map_err(|error| account_error(AccountError::Vault(error)))?;
    let view = SyncView {
        status: SyncStatus::Connecting,
        login: Some(session.login.clone()),
        server: Some(http.endpoint().to_string()),
        file_credentials: vault.using_file_fallback(),
    };
    let runner = SyncRunner::new(http, store, session)
        .await
        .map_err(|error| match error {
            SyncError::Store(code) => ApiError::from(code),
            _ => ErrorCode::Internal.into(),
        })?;
    Ok((runner, view))
}

fn vault<R: Runtime>(app: &AppHandle<R>, store: &Store) -> ApiResult<Arc<NativeVault>> {
    NativeVault::new(&app.config().identifier, store.data_dir())
        .map(Arc::new)
        .map_err(|error| account_error(AccountError::Vault(error)))
}

async fn local<T: Send + 'static>(
    call: impl FnOnce() -> Result<T, StoreError> + Send + 'static,
) -> ApiResult<T> {
    tokio::task::spawn_blocking(call)
        .await
        .map_err(|_| ApiError::from(ErrorCode::Internal))?
        .map_err(|error| ApiError::from(error.code()))
}

async fn supervise<R: Runtime>(
    app: &AppHandle<R>,
    runner: &SyncRunner,
    view: &Mutex<SyncView>,
    wake: &Notify,
) {
    loop {
        let outcome = runner.cycle().await;
        let enforce_delay = matches!(outcome, Err(SyncError::Http(HttpError::RateLimited(_))));
        let (status, delay) = match outcome {
            Ok(SyncCycle::Pulling) => (SyncStatus::Pulling, 250),
            Ok(SyncCycle::Preparing) => (SyncStatus::Preparing, 250),
            Ok(SyncCycle::Working) => (SyncStatus::Syncing, 250),
            Ok(SyncCycle::Current) => (SyncStatus::Current, 20_000),
            Ok(SyncCycle::ClockWarning) => (SyncStatus::ClockWarning, 20_000),
            Ok(SyncCycle::ClockBehind) => (SyncStatus::ClockBehind, 20_000),
            Err(SyncError::Http(HttpError::Auth)) => (SyncStatus::LoginRequired, 0),
            Err(SyncError::Http(HttpError::Offline | HttpError::Server)) => {
                (SyncStatus::Offline, 30_000)
            }
            Err(SyncError::Http(HttpError::RateLimited(wait))) => {
                let delay = wait.map_or(30, |wait| wait.as_secs().clamp(1, 86_400));
                (SyncStatus::Offline, delay * 1000)
            }
            Err(SyncError::Http(HttpError::Rejected(Rejection::Quota))) => {
                (SyncStatus::MediaQuota, 30_000)
            }
            Err(SyncError::Http(HttpError::Rejected(Rejection::Gone | Rejection::NotFound)))
            | Err(SyncError::Store(
                ErrorCode::AttachmentUnreadable | ErrorCode::AttachmentNotFound,
            )) => (SyncStatus::MediaUnavailable, 30_000),
            Err(SyncError::Http(HttpError::Rejected(Rejection::Busy))) => {
                (SyncStatus::Syncing, 5_000)
            }
            Err(SyncError::DeviceClock) => (SyncStatus::ClockSkew, 30_000),
            Err(SyncError::PleaseUpdate) => (SyncStatus::UpdateRequired, 0),
            Err(_) => (SyncStatus::Blocked, 0),
        };
        set_status(app, view, status);
        refresh_if_changed(app, runner);
        if delay == 0 {
            return;
        }
        let pause = tokio::time::sleep(Duration::from_millis(delay));
        if enforce_delay {
            pause.await;
        } else {
            tokio::select! {
                () = pause => {}
                () = wake.notified() => {}
            }
        }
    }
}

fn refresh_if_changed<R: Runtime>(app: &AppHandle<R>, runner: &SyncRunner) {
    if runner.take_journal_changed() {
        crate::window_events::emit_window(
            app,
            crate::capture::MAIN_LABEL,
            crate::capture::ENTRIES_CHANGED,
            serde_json::Value::Null,
        );
    }
}

fn set_status<R: Runtime>(app: &AppHandle<R>, view: &Mutex<SyncView>, status: SyncStatus) {
    let mut view = view.lock().unwrap_or_else(PoisonError::into_inner);
    if view.status != status {
        view.status = status;
        drop(view);
        emit_status_changed(app);
    }
}

fn emit_status_changed<R: Runtime>(app: &AppHandle<R>) {
    crate::window_events::emit_window(
        app,
        crate::capture::MAIN_LABEL,
        STATUS_CHANGED,
        serde_json::Value::Null,
    );
    crate::window_events::emit_window(
        app,
        crate::settings_window::SETTINGS_LABEL,
        STATUS_CHANGED,
        serde_json::Value::Null,
    );
}

fn account_error(error: AccountError) -> ApiError {
    match error {
        AccountError::InvalidLogin | AccountError::Http(HttpError::Auth) => {
            ErrorCode::SyncLoginRefused
        }
        AccountError::Http(HttpError::InvalidBase) => ErrorCode::SyncServerAddress,
        AccountError::Http(HttpError::Offline | HttpError::Server) => ErrorCode::SyncOffline,
        AccountError::Http(HttpError::RateLimited(_)) => ErrorCode::SyncRateLimited,
        AccountError::Http(HttpError::Rejected(Rejection::LoginTaken)) => {
            ErrorCode::SyncRegistrationLoginTaken
        }
        AccountError::Http(HttpError::Rejected(Rejection::AccountIdTaken)) => {
            ErrorCode::SyncRegistrationIdTaken
        }
        AccountError::WrongAccount | AccountError::WrongEndpoint => ErrorCode::SyncWrongAccount,
        AccountError::Deleted => ErrorCode::SyncWrongAccount,
        AccountError::Crypto(kinige_crypto::CryptoError::Profile(_)) => ErrorCode::SyncKdfProfile,
        AccountError::Http(HttpError::Rejected(Rejection::ProfileDowngrade)) => {
            ErrorCode::SyncKdfProfile
        }
        AccountError::Crypto(kinige_crypto::CryptoError::Words(_)) => {
            ErrorCode::SyncRecoveryWordsInvalid
        }
        AccountError::Pending | AccountError::NoPending => ErrorCode::SyncCredentialPending,
        AccountError::SaveRequired => ErrorCode::SyncRecoverySaveRequired,
        AccountError::RecoverySave => ErrorCode::SyncRecoverySaveFailed,
        AccountError::ReenterRecoveryWords => ErrorCode::SyncRecoveryWordsRequired,
        AccountError::CredentialsChanged => ErrorCode::SyncCredentialsChanged,
        AccountError::Http(HttpError::Rejected(
            Rejection::VersionConflict | Rejection::PackageMismatch,
        )) => ErrorCode::SyncCredentialsChanged,
        AccountError::Vault(VaultError::Denied) => ErrorCode::SecretStoreDenied,
        AccountError::Vault(VaultError::Unsupported) => ErrorCode::SecretStoreUnsupported,
        AccountError::Vault(_) => ErrorCode::SecretStoreUnavailable,
        _ => ErrorCode::Internal,
    }
    .into()
}
