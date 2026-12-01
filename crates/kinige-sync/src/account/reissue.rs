use super::pending::{self, SAVED};
use super::saved::corrupt;
use super::{AccountError, Accounts, SecretSlot, Session, blocking};
use crate::http::{ACCOUNT_CAP, HttpError};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use kinige_crypto::keys;
use kinige_crypto::secret::{Password, SecretBytes};
use kinige_crypto::words::Words;
use kinige_crypto::wrap::wrap_rc;
use kinige_crypto::{AccountId, Dek};
use kinige_domain::sync_ui::RecoveryKitStatus;
use serde::{Deserialize, Serialize};

#[cfg(test)]
mod tests;

pub(super) const REISSUE: u8 = 2;

impl Accounts {
    pub async fn reissue_status(&self) -> Result<RecoveryKitStatus, AccountError> {
        let _serial = self.mutation.lock().await;
        let Some(current) = self.load_session().await? else {
            return Ok(RecoveryKitStatus::None);
        };
        let Some(stored) = self.load(SecretSlot::PendingCredentials).await? else {
            return Ok(RecoveryKitStatus::None);
        };
        match check_account(self.http.endpoint(), &stored, &current) {
            Ok(prepared) if prepared.flags & SAVED != 0 => Ok(RecoveryKitStatus::Saved),
            Ok(_) => Ok(RecoveryKitStatus::Unsaved),
            Err(AccountError::Pending) => Ok(RecoveryKitStatus::None),
            Err(error) => Err(error),
        }
    }

    /// Verifies the current password, then prepares a new set of words for the same account key.
    pub async fn prepare_reissue(&self, password: Password) -> Result<SecretBytes, AccountError> {
        let mut memory = self.mutation.lock().await;
        if self.load(SecretSlot::PendingCredentials).await?.is_some() {
            return Err(AccountError::Pending);
        }
        let current = self
            .load_session()
            .await?
            .ok_or(AccountError::WrongAccount)?;
        let login = &current.login;
        let proof = self.prove(login, password, Some(current.profile)).await?;
        let current = self
            .login_with_proof(
                login.clone(),
                Some(&current),
                Some(&current.account_id),
                &proof,
            )
            .await?;
        self.save_session(&current).await?;
        let account = AccountId::parse(&current.account_id).ok_or_else(corrupt)?;
        let (request, words) =
            blocking(move || prepare(account, &current.dek, &proof.auth)).await?;
        let stored = pending::pack(
            REISSUE,
            self.http.endpoint(),
            &current.account_id,
            current.credential_version,
            request.as_slice(),
        )?;
        self.persist(SecretSlot::PendingCredentials, stored).await?;
        let shown = SecretBytes::new(words.phrase().as_bytes().to_vec());
        memory.shown = Some(words);
        Ok(shown)
    }

    pub async fn save_reissued_words(
        &self,
        save: impl FnOnce(&str) -> Result<bool, AccountError> + Send + 'static,
    ) -> Result<bool, AccountError> {
        let memory = self.mutation.lock().await;
        let (current, stored) = self.reissue_context().await?;
        let prepared = bound(self.http.endpoint(), &stored, &current)?;
        let written = pending::save_words(memory.shown.as_ref(), save).await?;
        if written {
            self.persist(
                SecretSlot::PendingCredentials,
                pending::with_flags(&stored, prepared.flags | SAVED)?,
            )
            .await?;
        }
        Ok(written)
    }

    /// A retry after an interrupted response reuses the saved recovery wrapping and verifier.
    pub async fn submit_reissue(&self) -> Result<(), AccountError> {
        let mut memory = self.mutation.lock().await;
        let (current, stored) = self.reissue_context().await?;
        let prepared = bound(self.http.endpoint(), &stored, &current)?;
        if prepared.flags & SAVED == 0 {
            return Err(AccountError::SaveRequired);
        }
        let _: serde::de::IgnoredAny = self
            .http
            .json_bytes(
                &["words", "reissue"],
                Some(&current.token),
                prepared.request.to_vec(),
                ACCOUNT_CAP,
            )
            .await?;
        self.forget(SecretSlot::PendingCredentials).await?;
        memory.shown = None;
        Ok(())
    }

    pub async fn cancel_unsaved_reissue(&self) -> Result<(), AccountError> {
        let mut memory = self.mutation.lock().await;
        let (current, stored) = self.reissue_context().await?;
        if check_account(self.http.endpoint(), &stored, &current)?.flags & SAVED != 0 {
            return Err(AccountError::Pending);
        }
        self.forget(SecretSlot::PendingCredentials).await?;
        memory.shown = None;
        Ok(())
    }

    /// If another password change superseded the prepared proof, checks whether the PDF still works.
    pub async fn settle_reissue_after_password_change(&self) -> Result<bool, AccountError> {
        let mut memory = self.mutation.lock().await;
        let (current, stored) = self.reissue_context().await?;
        let prepared = check_account(self.http.endpoint(), &stored, &current)?;
        if prepared.flags & SAVED == 0 || prepared.version == current.credential_version {
            return Err(AccountError::Pending);
        }
        let request: Wire<'_> = serde_json::from_slice(prepared.request).map_err(|_| corrupt())?;
        #[derive(Deserialize)]
        struct Fetch {
            account_id: String,
            wrap_rc: String,
        }
        let observed: Result<Fetch, _> = self
            .http
            .json(
                &["recovery", "fetch"],
                None,
                &serde_json::json!({
                    "login": current.login,
                    "rc_auth_key": request.new_rc_auth_key,
                }),
                ACCOUNT_CAP,
            )
            .await;
        let valid = match observed {
            Ok(reply)
                if reply.account_id == current.account_id && reply.wrap_rc == request.wrap_rc =>
            {
                true
            }
            Ok(_) => return Err(HttpError::BadResponse.into()),
            Err(HttpError::Auth) => false,
            Err(error) => return Err(error.into()),
        };
        self.forget(SecretSlot::PendingCredentials).await?;
        memory.shown = None;
        Ok(valid)
    }

    async fn reissue_context(&self) -> Result<(Session, SecretBytes), AccountError> {
        let current = self
            .load_session()
            .await?
            .ok_or(AccountError::WrongAccount)?;
        let stored = self
            .load(SecretSlot::PendingCredentials)
            .await?
            .ok_or(AccountError::NoPending)?;
        Ok((current, stored))
    }
}

pub(super) fn check_account<'a>(
    endpoint: &str,
    stored: &'a SecretBytes,
    session: &Session,
) -> Result<pending::Pending<'a>, AccountError> {
    pending::unpack(REISSUE, endpoint, &session.account_id, stored, SAVED)
}

fn bound<'a>(
    endpoint: &str,
    stored: &'a SecretBytes,
    session: &Session,
) -> Result<pending::Pending<'a>, AccountError> {
    let prepared = check_account(endpoint, stored, session)?;
    if prepared.version != session.credential_version {
        return Err(AccountError::CredentialsChanged);
    }
    Ok(prepared)
}

fn prepare(
    account: AccountId,
    dek: &Dek,
    auth: &kinige_crypto::secret::AuthKey,
) -> Result<(SecretBytes, Words), AccountError> {
    let words = Words::generate()?;
    let recovery = words.rc_root()?;
    let auth = SecretBytes::new(URL_SAFE_NO_PAD.encode(auth.as_bytes()).into_bytes());
    let rc = SecretBytes::new(
        URL_SAFE_NO_PAD
            .encode(keys::rc_auth_key(&recovery)?.as_bytes())
            .into_bytes(),
    );
    let payload = Wire {
        auth_key: std::str::from_utf8(auth.as_slice()).map_err(|_| corrupt())?,
        new_rc_auth_key: std::str::from_utf8(rc.as_slice()).map_err(|_| corrupt())?,
        wrap_rc: &URL_SAFE_NO_PAD.encode(wrap_rc(dek, &keys::rc_kek(&recovery)?, &account)?),
    };
    let request = SecretBytes::new(serde_json::to_vec(&payload).map_err(|_| corrupt())?);
    Ok((request, words))
}

#[derive(Deserialize, Serialize)]
struct Wire<'a> {
    auth_key: &'a str,
    new_rc_auth_key: &'a str,
    wrap_rc: &'a str,
}
