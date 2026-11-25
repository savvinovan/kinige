//! Main-window credential flows. The vault and account client own all prepared requests.

use super::{
    ApiResult, DesktopAccount, DesktopSync, SyncRuntime, account_error, activated, local, vault,
};
use kinige_crypto::secret::{Password, SecretBytes};
use kinige_domain::sync_credentials::{
    CredentialAction as Action, CredentialOptions, CredentialResult as ResultView,
    PendingCredentialStage as Stage, PendingCredentialView,
};
use kinige_domain::{ApiError, ErrorCode};
use kinige_store::Store;
use kinige_sync::{AccountError, Accounts, HttpError, NativeVault, Session, SyncHttp};
use std::sync::Arc;
use tauri::{AppHandle, Manager, Runtime};

// Working desktop policy until the owner confirms the minimum. Proofs and persisted retries bypass it.
const MIN_NEW_PASSWORD_CHARS: u16 = 8;
const MAX_CREDENTIAL_BYTES: usize = 4096;

#[tauri::command]
pub(crate) async fn sync_credentials_status<R: Runtime>(
    app: AppHandle<R>,
) -> ApiResult<CredentialOptions> {
    let device = app.state::<DesktopSync>();
    let _runtime = device.runtime.lock().await;
    let store = get_store(&app)?;
    let pending = if setup_started(&store).await? {
        Accounts::pending_setup(vault(&app, &store)?)
            .await
            .map_err(account_error)?
            .map(|(_, view)| view)
    } else {
        None
    };
    Ok(CredentialOptions {
        min_password_chars: MIN_NEW_PASSWORD_CHARS,
        pending,
    })
}

#[tauri::command]
pub(crate) async fn sync_credentials_action<R: Runtime>(
    app: AppHandle<R>,
    action: Action,
) -> ApiResult<ResultView> {
    let device = app.state::<DesktopSync>();
    let mut runtime = device.runtime.lock().await;
    let store = get_store(&app)?;
    match action {
        Action::PrepareRegistration {
            server,
            login,
            password,
        } => {
            let password = new_password(password)?;
            check_login_size(&login)?;
            let (account, bound) = setup(&app, &runtime, &store, &server).await?;
            if bound.is_some() {
                return Err(ErrorCode::SyncWrongAccount.into());
            }
            let words = account
                .accounts
                .prepare_registration(&login, password)
                .await
                .map_err(account_error)?;
            runtime.account = Some(account);
            prepared(words)
        }
        Action::PrepareRecovery {
            server,
            login,
            old_words,
            password,
        } => {
            let password = new_password(password)?;
            let old_words = recovery_words(old_words)?;
            check_login_size(&login)?;
            let (account, bound) = setup(&app, &runtime, &store, &server).await?;
            let words = account
                .accounts
                .prepare_recovery(&login, old_words, password, bound.as_deref())
                .await
                .map_err(recovery_error)?;
            runtime.account = Some(account);
            prepared(words)
        }
        Action::ChangePassword {
            current_password,
            new_password: desired,
            revoke_others,
        } => {
            let desired = new_password(desired)?;
            let previous = password_proof(current_password)?;
            let account = runtime.account.clone().ok_or(ErrorCode::SyncLoginRefused)?;
            let session = account
                .accounts
                .change_password(previous, desired, revoke_others)
                .await
                .map_err(account_error)?;
            finish(&app, &device, &mut runtime, store, account, session).await
        }
        pending => {
            if !setup_started(&store).await? {
                return Err(ErrorCode::SyncCredentialPending.into());
            }
            let vault = vault(&app, &store)?;
            let Some((http, view)) = Accounts::pending_setup(vault.clone())
                .await
                .map_err(account_error)?
            else {
                return Err(ErrorCode::SyncCredentialPending.into());
            };
            let account = account_for(&runtime, http, vault);
            let session = match apply_pending(&app, &account.accounts, &view, pending).await? {
                PendingResult::Done(result) => return Ok(result),
                PendingResult::Session(session) => session,
            };
            finish(&app, &device, &mut runtime, store, account, session).await
        }
    }
}

fn get_store<R: Runtime>(app: &AppHandle<R>) -> ApiResult<Store> {
    app.try_state::<Store>()
        .map(|store| store.inner().clone())
        .ok_or_else(|| ErrorCode::Internal.into())
}

async fn setup_started(store: &Store) -> ApiResult<bool> {
    let journal = store.clone();
    local(move || journal.sync_account().map(|(started, _)| started)).await
}

async fn setup<R: Runtime>(
    app: &AppHandle<R>,
    runtime: &SyncRuntime,
    store: &Store,
    server: &str,
) -> ApiResult<(Arc<DesktopAccount>, Option<String>)> {
    let http = SyncHttp::new(server).map_err(|error| account_error(AccountError::Http(error)))?;
    let bound = local({
        let journal = store.clone();
        move || {
            let (_, account) = journal.sync_account()?;
            journal.mark_sync_setup_started()?;
            Ok(account)
        }
    })
    .await?;
    Ok((account_for(runtime, http, vault(app, store)?), bound))
}

fn account_for(
    runtime: &SyncRuntime,
    http: SyncHttp,
    vault: Arc<NativeVault>,
) -> Arc<DesktopAccount> {
    match &runtime.account {
        Some(account) if account.http.endpoint() == http.endpoint() => Arc::clone(account),
        _ => DesktopAccount::new(http, vault),
    }
}

async fn finish<R: Runtime>(
    app: &AppHandle<R>,
    device: &DesktopSync,
    runtime: &mut SyncRuntime,
    store: Store,
    account: Arc<DesktopAccount>,
    session: Session,
) -> ApiResult<ResultView> {
    let (runner, view) = activated(store, account.http.clone(), session, &account.vault).await?;
    runtime.account = Some(account);
    device.start_worker(&mut runtime.worker, app.clone(), runner, view.clone());
    Ok(ResultView::Finished { view })
}

enum PendingResult {
    Done(ResultView),
    Session(Session),
}

async fn apply_pending<R: Runtime>(
    app: &AppHandle<R>,
    accounts: &Accounts,
    view: &PendingCredentialView,
    action: Action,
) -> ApiResult<PendingResult> {
    let picker = app.clone();
    let save = move |words: &str| super::words::save_pdf(&picker, words);
    let session = match (view.stage, action) {
        (Stage::RegisterUnsaved, Action::SaveKit) => {
            let saved = accounts
                .save_registration_words(save)
                .await
                .map_err(account_error)?;
            return Ok(PendingResult::Done(ResultView::KitSave { saved }));
        }
        (Stage::RecoverUnsaved, Action::SaveKit) => {
            let saved = accounts
                .save_recovery_words(save)
                .await
                .map_err(account_error)?;
            return Ok(PendingResult::Done(ResultView::KitSave { saved }));
        }
        (Stage::RegisterUnsaved, Action::DiscardUnsavedKit) => {
            accounts
                .cancel_unsaved_registration()
                .await
                .map_err(account_error)?;
            return Ok(PendingResult::Done(ResultView::Updated));
        }
        (Stage::RecoverUnsaved, Action::DiscardUnsavedKit) => {
            accounts
                .cancel_unsaved_recovery()
                .await
                .map_err(account_error)?;
            return Ok(PendingResult::Done(ResultView::Updated));
        }
        (Stage::RegisterSaved, Action::ConfirmKit { old_words: None }) => {
            accounts.submit_registration().await
        }
        (Stage::RecoverSaved | Stage::RecoverSent, Action::ConfirmKit { old_words }) => {
            if let Some(words) = old_words {
                accounts
                    .reenter_old_recovery_words(recovery_words(words)?)
                    .await
                    .map_err(recovery_error)?;
            }
            accounts.submit_recovery().await
        }
        (Stage::RegisterLoginTaken, Action::RenameRegistration { login }) => {
            check_login_size(&login)?;
            accounts
                .rename_prepared_registration(&login)
                .await
                .map_err(account_error)?;
            return Ok(PendingResult::Done(ResultView::Updated));
        }
        (Stage::RegisterIdTaken, Action::ReplaceRegistrationId { password, words }) => {
            accounts
                .replace_taken_account_id(password_proof(password)?, recovery_words(words)?)
                .await
                .map_err(account_error)?;
            return Ok(PendingResult::Done(ResultView::Updated));
        }
        (Stage::ChangePassword, Action::SettlePasswordChange { password, previous }) => {
            let password = password_proof(password)?;
            if previous {
                accounts.abandon_unapplied_password_change(password).await
            } else {
                accounts.settle_password_change(password).await
            }
        }
        (Stage::RecoverSent, Action::SettleRecovery { password }) => {
            accounts.settle_recovery(password_proof(password)?).await
        }
        (Stage::RegisterUnsaved | Stage::RecoverUnsaved, Action::ConfirmKit { .. }) => {
            return Err(ErrorCode::SyncRecoverySaveRequired.into());
        }
        _ => return Err(ErrorCode::SyncCredentialPending.into()),
    }
    .map_err(account_error)?;
    Ok(PendingResult::Session(session))
}

fn prepared(words: SecretBytes) -> ApiResult<ResultView> {
    let phrase = String::from_utf8(words.as_slice().to_vec()).map_err(|_| ErrorCode::Internal)?;
    Ok(ResultView::Prepared { phrase })
}

fn new_password(raw: String) -> ApiResult<Password> {
    let password = Password::new(raw.into_bytes());
    let text =
        std::str::from_utf8(password.as_slice()).map_err(|_| ErrorCode::SyncNewPasswordLength)?;
    if password.len() <= MAX_CREDENTIAL_BYTES
        && text.chars().count() >= usize::from(MIN_NEW_PASSWORD_CHARS)
    {
        Ok(password)
    } else {
        Err(ErrorCode::SyncNewPasswordLength.into())
    }
}

fn password_proof(raw: String) -> ApiResult<Password> {
    let password = Password::new(raw.into_bytes());
    if password.is_empty() || password.len() > MAX_CREDENTIAL_BYTES {
        return Err(ErrorCode::SyncLoginRefused.into());
    }
    Ok(password)
}

fn recovery_words(raw: String) -> ApiResult<SecretBytes> {
    let words = SecretBytes::new(raw.into_bytes());
    if words.is_empty() || words.len() > MAX_CREDENTIAL_BYTES {
        return Err(ErrorCode::SyncRecoveryWordsInvalid.into());
    }
    Ok(words)
}

fn check_login_size(login: &str) -> ApiResult<()> {
    if login.len() > 254 {
        return Err(ErrorCode::SyncLoginRefused.into());
    }
    Ok(())
}

fn recovery_error(error: AccountError) -> ApiError {
    match error {
        AccountError::Http(HttpError::Auth) => ErrorCode::SyncRecoveryWordsInvalid.into(),
        _ => account_error(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_password_counts_unicode_and_keeps_spaces_and_bytes() {
        let exact: String = "  ж🪴中áå "
            .chars()
            .cycle()
            .take(usize::from(MIN_NEW_PASSWORD_CHARS))
            .collect();
        assert_eq!(
            new_password(exact.clone()).unwrap().as_slice(),
            exact.as_bytes()
        );
        assert!(new_password("🪴".repeat(usize::from(MIN_NEW_PASSWORD_CHARS - 1))).is_err());
        assert!(new_password("a".repeat(MAX_CREDENTIAL_BYTES + 1)).is_err());
        assert_eq!(password_proof("x".to_string()).unwrap().as_slice(), b"x");
    }
}
