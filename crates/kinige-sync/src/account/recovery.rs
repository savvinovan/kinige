//! Save-gated account recovery (ADR-0001 §8.6 and appendix §A.5).

use super::password::{NewPassword, WirePassword, encode_proof, secret_str};
use super::pending::{self, SAVED};
use super::saved::corrupt;
use super::{
    AccountError, Accounts, SavedAccount, SecretSlot, Session, blocking, fixed, login_id,
    take_token,
};
use crate::http::{ACCOUNT_CAP, HttpError, Rejection};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use kinige_crypto::keys;
use kinige_crypto::secret::{DekKey, KekRc, Password, RcAuthKey, SecretBytes};
use kinige_crypto::words::Words;
use kinige_crypto::wrap::{WRAP_LEN, unwrap_rc, wrap_rc};
use kinige_crypto::{AccountId, Dek, Profile};
use serde::{Deserialize, Serialize};

pub(super) const RECOVERY: u8 = 4;
pub(super) const SENT: u8 = 2;

impl Accounts {
    pub async fn prepare_recovery(
        &self,
        login: &str,
        old_words: SecretBytes,
        new_password: Password,
        expected_account: Option<&str>,
    ) -> Result<SecretBytes, AccountError> {
        let mut memory = self.mutation.lock().await;
        if self.load(SecretSlot::PendingCredentials).await?.is_some() {
            return Err(AccountError::Pending);
        }
        let current = self.load_account().await?;
        if matches!(&current, Some(SavedAccount::Offline(session)) if session.deleted) {
            return Err(AccountError::Deleted);
        }
        let login = login_id(login)?;
        if current
            .as_ref()
            .is_some_and(|session| session.login() != login)
        {
            return Err(AccountError::WrongAccount);
        }
        let (auth, kek) = recovery_proof(&old_words)?;
        let (reply, dek) = self.recovery_fetch(&login, &auth, &kek).await?;
        if expected_account.is_some_and(|expected| reply.account_id != expected) {
            return Err(AccountError::WrongAccount);
        }
        if let Some(session) = &current {
            session.verify_key(&reply.account_id, &dek)?;
        }
        let seen = current.as_ref().map(SavedAccount::profile);
        let profile = Profile::for_new_password(reply.profile, seen, Profile::DEFAULT)?;
        let endpoint = self.http.endpoint().to_string();
        let (record, words) =
            blocking(move || prepare(&endpoint, &reply, &login, &dek, &new_password, profile))
                .await?;
        self.persist(SecretSlot::PendingCredentials, record).await?;
        let shown = SecretBytes::new(words.phrase().as_bytes().to_vec());
        memory.shown = Some(words);
        memory.old_recovery = Some(auth);
        Ok(shown)
    }

    pub async fn save_recovery_words(
        &self,
        save: impl FnOnce(&str) -> Result<bool, AccountError> + Send + 'static,
    ) -> Result<bool, AccountError> {
        let memory = self.mutation.lock().await;
        let stored = self.recovery_record().await?;
        let (pending, _) = self.recovery_prepared(&stored)?;
        let written = pending::save_words(memory.shown.as_ref(), save).await?;
        if written {
            self.persist(
                SecretSlot::PendingCredentials,
                pending::with_flags(&stored, pending.flags | SAVED)?,
            )
            .await?;
        }
        Ok(written)
    }

    /// A canceled or interrupted save leaves the old credentials in force.
    pub async fn cancel_unsaved_recovery(&self) -> Result<(), AccountError> {
        let mut memory = self.mutation.lock().await;
        let stored = self.recovery_record().await?;
        let (pending, _) = self.recovery_prepared(&stored)?;
        if pending.flags & SAVED != 0 {
            return Err(AccountError::Pending);
        }
        self.forget(SecretSlot::PendingCredentials).await?;
        *memory = Default::default();
        Ok(())
    }

    /// Discards a prepared recovery that has never been sent to the server (whether saved or not).
    /// Preserves the guard on an already-sent recovery (`SENT`).
    pub async fn discard_unsent_recovery(&self) -> Result<(), AccountError> {
        let mut memory = self.mutation.lock().await;
        let stored = self.recovery_record().await?;
        let (pending, _) = self.recovery_prepared(&stored)?;
        if pending.flags & SENT != 0 {
            return Err(AccountError::Pending);
        }
        self.forget(SecretSlot::PendingCredentials).await?;
        *memory = Default::default();
        Ok(())
    }

    /// The old recovery verifier is never saved. After restart it is obtained from the old words again.
    pub async fn reenter_old_recovery_words(
        &self,
        old_words: SecretBytes,
    ) -> Result<(), AccountError> {
        let mut memory = self.mutation.lock().await;
        let stored = self.recovery_record().await?;
        let (pending, prepared) = self.recovery_prepared(&stored)?;
        if pending.flags & SAVED == 0 {
            return Err(AccountError::SaveRequired);
        }
        let (auth, kek) = recovery_proof(&old_words)?;
        // For an already-sent recovery, skip `/v1/recovery/fetch`: if the server already rotated the
        // recovery key, `/v1/recovery/fetch` returns 401 and would block idempotent replay of `POST /v1/recovery`.
        if pending.flags & SENT == 0 {
            let (reply, dek) = self.recovery_fetch(prepared.login, &auth, &kek).await?;
            let saved = prepared.dek(pending.version)?;
            if reply.account_id != pending.account
                || saved.key_id() != dek.key_id()
                || !saved.key().ct_eq(dek.key())
            {
                return Err(AccountError::WrongAccount);
            }
        }
        memory.old_recovery = Some(auth);
        Ok(())
    }

    pub async fn submit_recovery(&self) -> Result<Session, AccountError> {
        let mut memory = self.mutation.lock().await;
        let stored = self.recovery_record().await?;
        let (pending, prepared) = self.recovery_prepared(&stored)?;
        if pending.flags & SAVED == 0 {
            return Err(AccountError::SaveRequired);
        }
        let old = memory
            .old_recovery
            .as_ref()
            .ok_or(AccountError::ReenterRecoveryWords)?;
        let profile = Profile::from_number(prepared.new.profile)?;
        let dek = prepared.dek(pending.version)?;
        let old = encode_proof(old.as_bytes());
        let request = Request {
            login: prepared.login,
            old_rc_auth_key: secret_str(&old)?,
            new: &prepared.new,
            rc_auth_key: prepared.rc_auth_key,
            wrap_rc: prepared.wrap_rc,
        };
        let bytes = serde_json::to_vec(&request).map_err(|_| corrupt())?;
        if pending.flags & SENT == 0 {
            self.persist(
                SecretSlot::PendingCredentials,
                pending::with_flags(&stored, pending.flags | SENT)?,
            )
            .await?;
        }
        let reply: Receipt = match self
            .http
            .json_bytes(&["recovery"], None, bytes, ACCOUNT_CAP)
            .await
        {
            Ok(reply) => reply,
            Err(
                error @ (HttpError::Auth
                | HttpError::Rejected(
                    Rejection::ProfileDowngrade | Rejection::PackageMismatch,
                )),
            ) => {
                // Server checks `rc_hash == new_rc` before `old_rc` and profile checks, so these
                // rejections prove this prepared kit is not active on the server.
                self.forget(SecretSlot::PendingCredentials).await?;
                *memory = Default::default();
                return Err(error.into());
            }
            Err(error) => return Err(error.into()),
        };
        if reply.cred_version < 2 {
            return Err(HttpError::BadResponse.into());
        }
        let session = Session {
            account_id: pending.account.to_string(),
            login: prepared.login.to_string(),
            profile,
            credential_version: reply.cred_version,
            dek,
            token: take_token(reply.token)?,
        };
        self.save_session(&session).await?;
        self.forget(SecretSlot::PendingCredentials).await?;
        *memory = Default::default();
        Ok(session)
    }

    /// After an ambiguous response, a login against the prepared password salt confirms the saved kit.
    pub async fn settle_recovery(&self, new_password: Password) -> Result<Session, AccountError> {
        let mut memory = self.mutation.lock().await;
        let stored = self.recovery_record().await?;
        let (pending, prepared) = self.recovery_prepared(&stored)?;
        if pending.flags & SENT == 0 {
            return Err(AccountError::Pending);
        }
        let current = self.load_session().await?;
        let expected = Profile::from_number(prepared.new.profile)?;
        let seen = current
            .as_ref()
            .map(|session| session.profile.max(expected))
            .unwrap_or(expected);
        let proof = self.prove(prepared.login, new_password, Some(seen)).await?;
        if proof.profile != expected || proof.salt != fixed(&prepared.new.salt)? {
            return Err(AccountError::CredentialsChanged);
        }
        let session = self
            .login_with_proof(
                prepared.login.to_string(),
                current.as_ref(),
                Some(pending.account),
                &proof,
            )
            .await?;
        let dek = prepared.dek(pending.version)?;
        if session.credential_version < 2
            || session.dek.key_id() != dek.key_id()
            || !session.dek.key().ct_eq(dek.key())
        {
            return Err(HttpError::BadResponse.into());
        }
        self.save_session(&session).await?;
        self.forget(SecretSlot::PendingCredentials).await?;
        *memory = Default::default();
        Ok(session)
    }

    async fn recovery_record(&self) -> Result<SecretBytes, AccountError> {
        self.load(SecretSlot::PendingCredentials)
            .await?
            .ok_or(AccountError::NoPending)
    }

    fn recovery_prepared<'a>(
        &self,
        stored: &'a SecretBytes,
    ) -> Result<(pending::Pending<'a>, Prepared<'a>), AccountError> {
        let pending = pending::inspect(RECOVERY, self.http.endpoint(), stored, SAVED | SENT)?;
        let prepared: Prepared<'_> =
            serde_json::from_slice(pending.request).map_err(|_| corrupt())?;
        if !login_id(prepared.login).is_ok_and(|login| login == prepared.login) {
            return Err(corrupt());
        }
        Ok((pending, prepared))
    }

    async fn recovery_fetch(
        &self,
        login: &str,
        auth: &RcAuthKey,
        kek: &KekRc,
    ) -> Result<(Fetch, Dek), AccountError> {
        let auth = encode_proof(auth.as_bytes());
        let reply: Fetch = self
            .http
            .json(
                &["recovery", "fetch"],
                None,
                &FetchRequest {
                    login,
                    rc_auth_key: secret_str(&auth)?,
                },
                ACCOUNT_CAP,
            )
            .await?;
        let account = AccountId::parse(&reply.account_id).ok_or(HttpError::BadResponse)?;
        let dek = unwrap_rc(
            &fixed::<WRAP_LEN>(&reply.wrap_rc)?,
            kek,
            &account,
            reply.key_id,
        )?;
        Ok((reply, dek))
    }
}

fn prepare(
    endpoint: &str,
    reply: &Fetch,
    login: &str,
    dek: &Dek,
    password: &Password,
    profile: Profile,
) -> Result<(SecretBytes, Words), AccountError> {
    let account = AccountId::parse(&reply.account_id).ok_or(HttpError::BadResponse)?;
    let password = NewPassword::derive(&account, dek, password, profile)?;
    let words = Words::generate()?;
    let recovery = words.rc_root()?;
    let new_auth = encode_proof(keys::rc_auth_key(&recovery)?.as_bytes());
    let raw_dek = encode_proof(dek.key().as_bytes());
    let prepared = Prepared {
        login,
        dek: secret_str(&raw_dek)?,
        new: password.wire()?,
        rc_auth_key: secret_str(&new_auth)?,
        wrap_rc: &URL_SAFE_NO_PAD.encode(wrap_rc(dek, &keys::rc_kek(&recovery)?, &account)?),
    };
    let request = SecretBytes::new(serde_json::to_vec(&prepared).map_err(|_| corrupt())?);
    let packed = pending::pack(
        RECOVERY,
        endpoint,
        &reply.account_id,
        u64::from(reply.key_id),
        request.as_slice(),
    )?;
    Ok((packed, words))
}

fn recovery_proof(old_words: &SecretBytes) -> Result<(RcAuthKey, KekRc), AccountError> {
    let words =
        Words::parse(std::str::from_utf8(old_words.as_slice()).map_err(|_| HttpError::Auth)?)?;
    let recovery = words.rc_root()?;
    Ok((keys::rc_auth_key(&recovery)?, keys::rc_kek(&recovery)?))
}

#[derive(Serialize)]
struct FetchRequest<'a> {
    login: &'a str,
    rc_auth_key: &'a str,
}

pub(super) fn prepared_login(request: &[u8]) -> Result<String, AccountError> {
    let prepared: Prepared<'_> = serde_json::from_slice(request).map_err(|_| corrupt())?;
    login_id(prepared.login).and_then(|login| {
        if login == prepared.login {
            Ok(login)
        } else {
            Err(corrupt())
        }
    })
}

#[derive(Deserialize)]
struct Fetch {
    account_id: String,
    key_id: u32,
    profile: u8,
    wrap_rc: String,
}

#[derive(Deserialize, Serialize)]
struct Prepared<'a> {
    login: &'a str,
    dek: &'a str,
    new: WirePassword<'a>,
    rc_auth_key: &'a str,
    wrap_rc: &'a str,
}

impl Prepared<'_> {
    fn dek(&self, key_id: u64) -> Result<Dek, AccountError> {
        let key_id = u32::try_from(key_id).map_err(|_| corrupt())?;
        let key = SecretBytes::new(URL_SAFE_NO_PAD.decode(self.dek).map_err(|_| corrupt())?);
        let key = DekKey::from_slice(key.as_slice()).ok_or_else(corrupt)?;
        Ok(Dek::new(key_id, key)?)
    }
}

#[derive(Serialize)]
struct Request<'a> {
    login: &'a str,
    old_rc_auth_key: &'a str,
    new: &'a WirePassword<'a>,
    rc_auth_key: &'a str,
    wrap_rc: &'a str,
}

#[derive(Deserialize)]
struct Receipt {
    token: String,
    cred_version: u64,
}

#[cfg(test)]
mod tests;
