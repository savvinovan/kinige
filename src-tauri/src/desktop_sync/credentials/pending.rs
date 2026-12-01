//! Pending credential action dispatch for main-window credential flows.

use super::{
    Action, ApiResult, ResultView, Stage, account_error, check_login_size, check_password_proof,
    check_recovery_words, recovery_error,
};
use kinige_crypto::secret::{Password, SecretBytes};
use kinige_domain::ErrorCode;
use kinige_domain::sync_credentials::PendingCredentialView;
use kinige_sync::{Accounts, Session};
use tauri::{AppHandle, Runtime};

pub(super) enum PendingResult {
    Done(ResultView),
    Session(Session),
}

pub(super) enum PendingAction {
    SaveKit,
    DiscardUnsavedKit,
    DiscardPendingKit,
    ConfirmKit {
        old_words: Option<SecretBytes>,
    },
    RenameRegistration {
        login: String,
    },
    ReplaceRegistrationId {
        password: Password,
        words: SecretBytes,
    },
    SettlePasswordChange {
        password: Password,
        previous: bool,
    },
    SettleRecovery {
        password: Password,
    },
    Other,
}

pub(super) fn protect_pending(action: Action) -> PendingAction {
    match action {
        Action::SaveKit => PendingAction::SaveKit,
        Action::DiscardUnsavedKit => PendingAction::DiscardUnsavedKit,
        Action::DiscardPendingKit => PendingAction::DiscardPendingKit,
        Action::ConfirmKit { old_words } => PendingAction::ConfirmKit {
            old_words: old_words.map(|w| SecretBytes::new(w.into_bytes())),
        },
        Action::RenameRegistration { login } => PendingAction::RenameRegistration { login },
        Action::ReplaceRegistrationId { password, words } => PendingAction::ReplaceRegistrationId {
            password: Password::new(password.into_bytes()),
            words: SecretBytes::new(words.into_bytes()),
        },
        Action::SettlePasswordChange { password, previous } => {
            PendingAction::SettlePasswordChange {
                password: Password::new(password.into_bytes()),
                previous,
            }
        }
        Action::SettleRecovery { password } => PendingAction::SettleRecovery {
            password: Password::new(password.into_bytes()),
        },
        _ => PendingAction::Other,
    }
}

pub(super) async fn apply_pending<R: Runtime>(
    app: &AppHandle<R>,
    accounts: &Accounts,
    view: &PendingCredentialView,
    action: PendingAction,
) -> ApiResult<PendingResult> {
    let picker = app.clone();
    let save = move |words: &str| crate::desktop_sync::words::save_pdf(&picker, words);
    let session = match (view.stage, action) {
        (Stage::RegisterUnsaved, PendingAction::SaveKit) => {
            let saved = accounts
                .save_registration_words(save)
                .await
                .map_err(account_error)?;
            return Ok(PendingResult::Done(ResultView::KitSave { saved }));
        }
        (Stage::RecoverUnsaved, PendingAction::SaveKit) => {
            let saved = accounts
                .save_recovery_words(save)
                .await
                .map_err(account_error)?;
            return Ok(PendingResult::Done(ResultView::KitSave { saved }));
        }
        (Stage::RegisterUnsaved, PendingAction::DiscardUnsavedKit) => {
            accounts
                .cancel_unsaved_registration()
                .await
                .map_err(account_error)?;
            return Ok(PendingResult::Done(ResultView::Updated));
        }
        (Stage::RecoverUnsaved, PendingAction::DiscardUnsavedKit) => {
            accounts
                .cancel_unsaved_recovery()
                .await
                .map_err(account_error)?;
            return Ok(PendingResult::Done(ResultView::Updated));
        }
        (Stage::RecoverSaved, PendingAction::DiscardPendingKit) => {
            accounts
                .discard_unsent_recovery()
                .await
                .map_err(account_error)?;
            return Ok(PendingResult::Done(ResultView::Updated));
        }
        (Stage::RegisterLoginTaken | Stage::RegisterIdTaken, PendingAction::DiscardPendingKit) => {
            accounts
                .discard_rejected_registration()
                .await
                .map_err(account_error)?;
            return Ok(PendingResult::Done(ResultView::Updated));
        }
        (Stage::RegisterSaved, PendingAction::ConfirmKit { old_words: None }) => {
            accounts.submit_registration().await
        }
        (Stage::RecoverSaved | Stage::RecoverSent, PendingAction::ConfirmKit { old_words }) => {
            if let Some(words) = old_words {
                accounts
                    .reenter_old_recovery_words(check_recovery_words(words)?)
                    .await
                    .map_err(recovery_error)?;
            }
            accounts.submit_recovery().await
        }
        (Stage::RegisterLoginTaken, PendingAction::RenameRegistration { login }) => {
            check_login_size(&login)?;
            accounts
                .rename_prepared_registration(&login)
                .await
                .map_err(account_error)?;
            return Ok(PendingResult::Done(ResultView::Updated));
        }
        (Stage::RegisterIdTaken, PendingAction::ReplaceRegistrationId { password, words }) => {
            accounts
                .replace_taken_account_id(
                    check_password_proof(password)?,
                    check_recovery_words(words)?,
                )
                .await
                .map_err(account_error)?;
            return Ok(PendingResult::Done(ResultView::Updated));
        }
        (Stage::ChangePassword, PendingAction::SettlePasswordChange { password, previous }) => {
            let password = check_password_proof(password)?;
            if previous {
                accounts.abandon_unapplied_password_change(password).await
            } else {
                accounts.settle_password_change(password).await
            }
        }
        (Stage::RecoverSent, PendingAction::SettleRecovery { password }) => {
            accounts
                .settle_recovery(check_password_proof(password)?)
                .await
        }
        (Stage::RegisterUnsaved | Stage::RecoverUnsaved, PendingAction::ConfirmKit { .. }) => {
            return Err(ErrorCode::SyncRecoverySaveRequired.into());
        }
        _ => return Err(ErrorCode::SyncCredentialPending.into()),
    }
    .map_err(account_error)?;
    Ok(PendingResult::Session(session))
}
