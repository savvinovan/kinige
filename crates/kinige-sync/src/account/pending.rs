use super::saved::corrupt;
use super::{
    AccountError, Accounts, SecretSlot, SecretVault, blocking, password, recovery, registration,
    reissue,
};
use crate::http::{HttpError, SyncHttp};
use kinige_crypto::AccountId;
use kinige_crypto::secret::SecretBytes;
use kinige_crypto::words::Words;
use kinige_domain::sync_credentials::{PendingCredentialStage as Stage, PendingCredentialView};
use std::sync::Arc;

pub(super) const SAVED: u8 = 1;
const ACCOUNT_FIXED: usize = 48;

impl Accounts {
    /// Recover the endpoint and bounded, non-secret UI state without contacting the server.
    pub async fn pending_setup(
        vault: Arc<dyn SecretVault>,
    ) -> Result<Option<(SyncHttp, PendingCredentialView)>, AccountError> {
        blocking(move || {
            let Some(stored) = vault.load(SecretSlot::PendingCredentials)? else {
                return Ok(None);
            };
            let view = describe(&stored)?;
            let http = SyncHttp::new(&view.server)?;
            if http.endpoint() != view.server {
                return Err(corrupt());
            }
            Ok(Some((http, view)))
        })
        .await
    }
}

fn describe(stored: &SecretBytes) -> Result<PendingCredentialView, AccountError> {
    let raw = stored.as_slice();
    let &[kind, _, high, low] = raw.first_chunk::<4>().ok_or_else(corrupt)?;
    let start = if kind == registration::REGISTRATION {
        registration::FIXED
    } else {
        ACCOUNT_FIXED
    };
    let length = usize::from(u16::from_be_bytes([high, low]));
    let server = raw
        .get(start..start + length)
        .and_then(|server| std::str::from_utf8(server).ok())
        .ok_or_else(corrupt)?;
    let (stage, login) = match kind {
        registration::REGISTRATION => {
            let (stage, login) = registration::describe(server, stored)?;
            (stage, Some(login))
        }
        recovery::RECOVERY => {
            let pending = inspect(kind, server, stored, SAVED | recovery::SENT)?;
            let stage = if pending.flags & recovery::SENT != 0 {
                Stage::RecoverSent
            } else if pending.flags & SAVED != 0 {
                Stage::RecoverSaved
            } else {
                Stage::RecoverUnsaved
            };
            (stage, Some(recovery::prepared_login(pending.request)?))
        }
        password::CHANGE => {
            inspect(kind, server, stored, 0)?;
            (Stage::ChangePassword, None)
        }
        reissue::REISSUE => {
            inspect(kind, server, stored, SAVED)?;
            (Stage::Reissue, None)
        }
        _ => return Err(corrupt()),
    };
    Ok(PendingCredentialView {
        stage,
        server: server.to_string(),
        login,
    })
}

pub(super) fn with_flags(stored: &SecretBytes, flags: u8) -> Result<SecretBytes, AccountError> {
    let mut bytes = stored.as_slice().to_vec();
    *bytes.get_mut(1).ok_or_else(corrupt)? = flags;
    Ok(SecretBytes::new(bytes))
}

pub(super) async fn save_words(
    words: Option<&Words>,
    save: impl FnOnce(&str) -> Result<bool, AccountError> + Send + 'static,
) -> Result<bool, AccountError> {
    let words = words.ok_or(AccountError::SaveRequired)?;
    let phrase = SecretBytes::new(words.phrase().as_bytes().to_vec());
    blocking(move || save(std::str::from_utf8(phrase.as_slice()).map_err(|_| corrupt())?)).await
}

/// Envelope for prepared operations on an existing account. Wire bytes are appended unchanged.
pub(super) fn pack(
    kind: u8,
    endpoint: &str,
    account: &str,
    version: u64,
    request: &[u8],
) -> Result<SecretBytes, AccountError> {
    let size = u16::try_from(endpoint.len()).map_err(|_| HttpError::InvalidBase)?;
    if account.len() != 36 || version == 0 {
        return Err(corrupt());
    }
    let mut bytes = Vec::with_capacity(ACCOUNT_FIXED + endpoint.len() + request.len());
    bytes.extend([kind, 0]);
    bytes.extend(size.to_be_bytes());
    bytes.extend(version.to_be_bytes());
    bytes.extend(account.as_bytes());
    bytes.extend(endpoint.as_bytes());
    bytes.extend(request);
    Ok(SecretBytes::new(bytes))
}

pub(super) struct Pending<'a> {
    pub(super) account: &'a str,
    pub(super) flags: u8,
    pub(super) version: u64,
    pub(super) request: &'a [u8],
}

pub(super) fn unpack<'a>(
    kind: u8,
    endpoint: &str,
    account: &str,
    stored: &'a SecretBytes,
    allowed_flags: u8,
) -> Result<Pending<'a>, AccountError> {
    let prepared = inspect(kind, endpoint, stored, allowed_flags)?;
    if prepared.account != account {
        return Err(AccountError::WrongAccount);
    }
    Ok(prepared)
}

pub(super) fn inspect<'a>(
    kind: u8,
    endpoint: &str,
    stored: &'a SecretBytes,
    allowed_flags: u8,
) -> Result<Pending<'a>, AccountError> {
    let bytes = stored.as_slice();
    let &[actual, flags, high, low] = bytes.first_chunk::<4>().ok_or_else(corrupt)?;
    if actual != kind {
        return Err(AccountError::Pending);
    }
    let version = u64::from_be_bytes(
        bytes
            .get(4..12)
            .and_then(|bytes| bytes.try_into().ok())
            .ok_or_else(corrupt)?,
    );
    if flags & !allowed_flags != 0
        || version == 0
        || (kind == recovery::RECOVERY && flags & recovery::SENT != 0 && flags & SAVED == 0)
    {
        return Err(corrupt());
    }
    let account = bytes
        .get(12..ACCOUNT_FIXED)
        .and_then(|bytes| std::str::from_utf8(bytes).ok())
        .filter(|id| AccountId::parse(id).is_some())
        .ok_or_else(corrupt)?;
    let end = ACCOUNT_FIXED + usize::from(u16::from_be_bytes([high, low]));
    if bytes.get(ACCOUNT_FIXED..end) != Some(endpoint.as_bytes()) {
        return Err(AccountError::WrongEndpoint);
    }
    let request = bytes
        .get(end..)
        .filter(|bytes| !bytes.is_empty())
        .ok_or_else(corrupt)?;
    Ok(Pending {
        account,
        flags,
        version,
        request,
    })
}
