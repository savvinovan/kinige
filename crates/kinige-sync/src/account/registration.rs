//! Registration's save gate and durable idempotent request (ADR-0001 §8.3 and appendix §A.5).

mod collision;

use super::pending::{SAVED, save_words, with_flags};
use super::saved::corrupt;
use super::{AccountError, Accounts, SecretSlot, Session, blocking, login_id, take_token};
use crate::http::{ACCOUNT_CAP, HttpError, Rejection};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use kinige_crypto::keys;
use kinige_crypto::secret::{DekKey, KEY_LEN, Password, SecretBytes};
use kinige_crypto::words::Words;
use kinige_crypto::wrap::{wrap_pw, wrap_rc};
use kinige_crypto::{AccountId, Dek, Profile};
use kinige_domain::sync_credentials::PendingCredentialStage;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

// Vault data: version, flags, endpoint length, raw DEK, endpoint and original request JSON.
pub(super) const FIXED: usize = 4 + KEY_LEN;
pub(super) const REGISTRATION: u8 = 1;
const MAX_ENDPOINT: usize = 4096;
const LOGIN_TAKEN: u8 = 2;
const ACCOUNT_ID_TAKEN: u8 = 4;

impl Accounts {
    /// Saves the registration request before returning the 24-word phrase for display. The password is used only in memory.
    pub async fn prepare_registration(
        &self,
        login: &str,
        password: Password,
    ) -> Result<SecretBytes, AccountError> {
        let mut words = self.mutation.lock().await;
        if self.load(SecretSlot::PendingCredentials).await?.is_some() {
            return Err(AccountError::Pending);
        }
        if self.load_account().await?.is_some() {
            return Err(AccountError::WrongAccount);
        }
        let login = login_id(login)?;
        let endpoint = self.http.endpoint().to_string();
        let (stored, phrase) = blocking(move || prepare(&endpoint, &login, &password)).await?;
        self.persist(SecretSlot::PendingCredentials, stored).await?;
        let shown = SecretBytes::new(phrase.phrase().as_bytes().to_vec());
        words.shown = Some(phrase);
        Ok(shown)
    }

    /// The desktop calls its PDF or print implementation. Cancellation leaves the durable save gate closed.
    pub async fn save_registration_words(
        &self,
        save: impl FnOnce(&str) -> Result<bool, AccountError> + Send + 'static,
    ) -> Result<bool, AccountError> {
        let memory = self.mutation.lock().await;
        let stored = self
            .load(SecretSlot::PendingCredentials)
            .await?
            .ok_or(AccountError::NoPending)?;
        let registration = decode(self.http.endpoint(), &stored)?;
        let written = save_words(memory.shown.as_ref(), save).await?;
        if written {
            self.persist(
                SecretSlot::PendingCredentials,
                with_flags(&stored, registration.flags | SAVED)?,
            )
            .await?;
        }
        Ok(written)
    }

    /// Sends the original prepared request after the save gate. If the response is lost, the next attempt sends those same bytes.
    pub async fn submit_registration(&self) -> Result<Session, AccountError> {
        let mut words = self.mutation.lock().await;
        let stored = self
            .load(SecretSlot::PendingCredentials)
            .await?
            .ok_or(AccountError::NoPending)?;
        let registration = decode(self.http.endpoint(), &stored)?;
        if !registration.saved {
            return Err(AccountError::SaveRequired);
        }
        #[derive(Deserialize)]
        struct Reply {
            token: String,
        }
        let receipt: Reply = match self
            .http
            .json_bytes(
                &["register"],
                None,
                registration.request.to_vec(),
                ACCOUNT_CAP,
            )
            .await
        {
            Ok(receipt) => receipt,
            Err(error @ HttpError::Rejected(Rejection::LoginTaken)) => {
                self.persist(
                    SecretSlot::PendingCredentials,
                    with_flags(&stored, registration.flags | LOGIN_TAKEN)?,
                )
                .await?;
                return Err(error.into());
            }
            Err(error @ HttpError::Rejected(Rejection::AccountIdTaken)) => {
                self.persist(
                    SecretSlot::PendingCredentials,
                    with_flags(&stored, registration.flags | ACCOUNT_ID_TAKEN)?,
                )
                .await?;
                return Err(error.into());
            }
            Err(error) => return Err(error.into()),
        };
        let metadata: WireRegistration<'_> =
            serde_json::from_slice(registration.request).map_err(|_| corrupt())?;
        let session = Session {
            account_id: metadata.account_id.to_string(),
            login: metadata.login.to_string(),
            profile: Profile::from_number(metadata.profile)?,
            credential_version: 1,
            dek: Dek::new(metadata.key_id, registration.key)?,
            token: take_token(receipt.token)?,
        };
        self.save_session(&session).await?;
        self.forget(SecretSlot::PendingCredentials).await?;
        words.shown = None;
        Ok(session)
    }

    /// Leaves a saved or potentially submitted registration available for retry after a restart.
    pub async fn cancel_unsaved_registration(&self) -> Result<(), AccountError> {
        let mut words = self.mutation.lock().await;
        if let Some(stored) = self.load(SecretSlot::PendingCredentials).await? {
            if decode(self.http.endpoint(), &stored)?.saved {
                return Err(AccountError::Pending);
            }
            self.forget(SecretSlot::PendingCredentials).await?;
        }
        words.shown = None;
        Ok(())
    }

    /// Discards a prepared registration that the server definitively rejected (`login_taken` or `account_id_taken`).
    pub async fn discard_rejected_registration(&self) -> Result<(), AccountError> {
        let mut words = self.mutation.lock().await;
        let stored = self
            .load(SecretSlot::PendingCredentials)
            .await?
            .ok_or(AccountError::NoPending)?;
        let registration = decode(self.http.endpoint(), &stored)?;
        if registration.flags & (LOGIN_TAKEN | ACCOUNT_ID_TAKEN) == 0 {
            return Err(AccountError::Pending);
        }
        self.forget(SecretSlot::PendingCredentials).await?;
        words.shown = None;
        Ok(())
    }

    /// After a definitive login clash, changes only the login. The recovery kit and both wrappings still apply.
    pub async fn rename_prepared_registration(&self, login: &str) -> Result<(), AccountError> {
        let _serial = self.mutation.lock().await;
        let login = login_id(login)?;
        let stored = self
            .load(SecretSlot::PendingCredentials)
            .await?
            .ok_or(AccountError::NoPending)?;
        let registration = decode(self.http.endpoint(), &stored)?;
        if registration.flags & LOGIN_TAKEN == 0 {
            return Err(AccountError::Pending);
        }
        let mut request: WireRegistration<'_> =
            serde_json::from_slice(registration.request).map_err(|_| corrupt())?;
        request.login = &login;
        let request = SecretBytes::new(serde_json::to_vec(&request).map_err(|_| corrupt())?);
        let replacement = pack(
            self.http.endpoint(),
            request.as_slice(),
            &registration.key,
            registration.flags & !LOGIN_TAKEN,
        )?;
        self.persist(SecretSlot::PendingCredentials, replacement)
            .await
    }
}

fn prepare(
    endpoint: &str,
    login: &str,
    password: &Password,
) -> Result<(SecretBytes, Words), AccountError> {
    if endpoint.len() > MAX_ENDPOINT {
        return Err(HttpError::InvalidBase.into());
    }
    let account = Uuid::new_v4();
    let id = AccountId::from_bytes(*account.as_bytes());
    let dek = Dek::generate(1)?;
    let phrase = Words::generate()?;
    let recovery = phrase.rc_root()?;
    let profile = Profile::DEFAULT;
    let salt = keys::new_password_salt();
    let root = keys::derive_pw_root(password, &salt, profile)?;
    let auth = SecretBytes::new(
        URL_SAFE_NO_PAD
            .encode(keys::pw_auth_key(&root)?.as_bytes())
            .into_bytes(),
    );
    let recovery_auth = SecretBytes::new(
        URL_SAFE_NO_PAD
            .encode(keys::rc_auth_key(&recovery)?.as_bytes())
            .into_bytes(),
    );
    let package = WireRegistration {
        account_id: &account.to_string(),
        login,
        salt: &URL_SAFE_NO_PAD.encode(salt),
        profile: profile.number(),
        auth_key: std::str::from_utf8(auth.as_slice()).map_err(|_| corrupt())?,
        rc_auth_key: std::str::from_utf8(recovery_auth.as_slice()).map_err(|_| corrupt())?,
        wrap_pw: &URL_SAFE_NO_PAD.encode(wrap_pw(
            &dek,
            &keys::pw_kek(&root)?,
            &id,
            &salt,
            profile,
        )?),
        wrap_rc: &URL_SAFE_NO_PAD.encode(wrap_rc(&dek, &keys::rc_kek(&recovery)?, &id)?),
        key_id: dek.key_id(),
    };
    let request = SecretBytes::new(serde_json::to_vec(&package).map_err(|_| corrupt())?);
    Ok((pack(endpoint, request.as_slice(), dek.key(), 0)?, phrase))
}

fn pack(
    endpoint: &str,
    request: &[u8],
    key: &DekKey,
    flags: u8,
) -> Result<SecretBytes, AccountError> {
    let size = u16::try_from(endpoint.len()).map_err(|_| HttpError::InvalidBase)?;
    let mut record = Vec::with_capacity(FIXED + endpoint.len() + request.len());
    record.extend([REGISTRATION, flags]);
    record.extend(size.to_be_bytes());
    record.extend(key.as_bytes());
    record.extend(endpoint.as_bytes());
    record.extend(request);
    Ok(SecretBytes::new(record))
}

struct Prepared<'a> {
    saved: bool,
    flags: u8,
    key: DekKey,
    request: &'a [u8],
}

#[derive(Deserialize, Serialize)]
struct WireRegistration<'a> {
    account_id: &'a str,
    login: &'a str,
    profile: u8,
    key_id: u32,
    salt: &'a str,
    auth_key: &'a str,
    rc_auth_key: &'a str,
    wrap_pw: &'a str,
    wrap_rc: &'a str,
}

fn decode<'a>(endpoint: &str, stored: &'a SecretBytes) -> Result<Prepared<'a>, AccountError> {
    let raw = stored.as_slice();
    let layout = raw.first_chunk::<4>().ok_or_else(corrupt)?;
    let &[version, flags, high, low] = layout;
    let length = usize::from(u16::from_be_bytes([high, low]));
    if version != REGISTRATION
        || flags & !(SAVED | LOGIN_TAKEN | ACCOUNT_ID_TAKEN) != 0
        || length > MAX_ENDPOINT
    {
        return Err(corrupt());
    }
    let key = raw
        .get(4..FIXED)
        .and_then(DekKey::from_slice)
        .ok_or_else(corrupt)?;
    let original = raw.get(FIXED..FIXED + length).ok_or_else(corrupt)?;
    if original != endpoint.as_bytes() {
        return Err(AccountError::WrongEndpoint);
    }
    let request = raw
        .get(FIXED + length..)
        .filter(|request| request.len() <= ACCOUNT_CAP)
        .ok_or_else(corrupt)?;
    let metadata: WireRegistration<'_> = serde_json::from_slice(request).map_err(|_| corrupt())?;
    if AccountId::parse(metadata.account_id).is_none()
        || metadata.key_id != 1
        || !login_id(metadata.login).is_ok_and(|login| login == metadata.login)
    {
        return Err(corrupt());
    }
    Profile::from_number(metadata.profile)?;
    Ok(Prepared {
        saved: flags & SAVED != 0,
        flags,
        key,
        request,
    })
}

pub(super) fn describe(
    endpoint: &str,
    stored: &SecretBytes,
) -> Result<(PendingCredentialStage, String), AccountError> {
    let registration = decode(endpoint, stored)?;
    let data: WireRegistration<'_> =
        serde_json::from_slice(registration.request).map_err(|_| corrupt())?;
    let stage = if registration.flags & LOGIN_TAKEN != 0 {
        PendingCredentialStage::RegisterLoginTaken
    } else if registration.flags & ACCOUNT_ID_TAKEN != 0 {
        PendingCredentialStage::RegisterIdTaken
    } else if registration.saved {
        PendingCredentialStage::RegisterSaved
    } else {
        PendingCredentialStage::RegisterUnsaved
    };
    Ok((stage, data.login.to_string()))
}

#[cfg(test)]
mod tests;
