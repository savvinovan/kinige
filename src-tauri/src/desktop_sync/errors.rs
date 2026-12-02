use kinige_domain::{ApiError, ErrorCode};
use kinige_sync::{AccountError, HttpError, Rejection, VaultError};

pub(super) fn account_error(error: AccountError) -> ApiError {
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
