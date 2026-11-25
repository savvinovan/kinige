//! Private records for the platform secret vault. Neither the durable payload nor its decoded keys implement `Debug`.

use super::{AccountError, OfflineSession, SavedAccount, Session, VaultError, login_id};
use crate::Token;
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use kinige_crypto::secret::{DekKey, SecretBytes};
use kinige_crypto::{AccountId, Dek, Profile};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
struct StoredSession<'a> {
    version: u8,
    endpoint: &'a str,
    id: &'a str,
    login: &'a str,
    profile: u8,
    credential_version: u64,
    key_id: u32,
    dek: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    token: Option<&'a str>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    deleted: bool,
}

pub(super) fn pack_session(endpoint: &str, session: &Session) -> Result<SecretBytes, AccountError> {
    pack(endpoint, session, Some(session.token.as_base64()), false)
}

pub(super) fn pack_inactive(
    endpoint: &str,
    session: &Session,
    deleted: bool,
) -> Result<SecretBytes, AccountError> {
    pack(endpoint, session, None, deleted)
}

fn pack(
    endpoint: &str,
    session: &Session,
    token: Option<&str>,
    deleted: bool,
) -> Result<SecretBytes, AccountError> {
    let encoded = SecretBytes::new(
        URL_SAFE_NO_PAD
            .encode(session.dek.key().as_bytes())
            .into_bytes(),
    );
    let stored = StoredSession {
        version: 1,
        endpoint,
        id: &session.account_id,
        login: &session.login,
        profile: session.profile.number(),
        credential_version: session.credential_version,
        key_id: session.dek.key_id(),
        dek: std::str::from_utf8(encoded.as_slice()).map_err(|_| corrupt())?,
        token,
        deleted,
    };
    let serialized = serde_json::to_vec(&stored).map_err(|_| corrupt())?;
    Ok(SecretBytes::new(serialized))
}

pub(super) fn unpack_account(
    endpoint: &str,
    bytes: &SecretBytes,
) -> Result<SavedAccount, AccountError> {
    let saved: StoredSession<'_> =
        serde_json::from_slice(bytes.as_slice()).map_err(|_| corrupt())?;
    if saved.version != 1
        || saved.credential_version == 0
        || saved.key_id == 0
        || AccountId::parse(saved.id).is_none()
        || !login_id(saved.login).is_ok_and(|login| login == saved.login)
        || saved.dek.len() != 43
        || (saved.deleted && saved.token.is_some())
    {
        return Err(corrupt());
    }
    if saved.endpoint != endpoint {
        return Err(AccountError::WrongEndpoint);
    }
    let key = SecretBytes::new(URL_SAFE_NO_PAD.decode(saved.dek).map_err(|_| corrupt())?);
    let key = DekKey::from_slice(key.as_slice()).ok_or_else(corrupt)?;
    let dek = Dek::new(saved.key_id, key)?;
    let profile = Profile::from_number(saved.profile)?;
    let Some(token) = saved.token else {
        return Ok(SavedAccount::Offline(OfflineSession {
            account_id: saved.id.to_string(),
            login: saved.login.to_string(),
            profile,
            dek,
            deleted: saved.deleted,
        }));
    };
    Ok(SavedAccount::Active(Session {
        account_id: saved.id.to_string(),
        login: saved.login.to_string(),
        profile,
        credential_version: saved.credential_version,
        dek,
        token: Token::from_base64(token).map_err(|_| corrupt())?,
    }))
}

pub(super) fn endpoint(bytes: &SecretBytes) -> Result<&str, AccountError> {
    let saved: StoredSession<'_> =
        serde_json::from_slice(bytes.as_slice()).map_err(|_| corrupt())?;
    Ok(saved.endpoint)
}

pub(super) fn corrupt() -> AccountError {
    VaultError::Corrupt.into()
}
