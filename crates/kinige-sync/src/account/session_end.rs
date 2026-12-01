use super::password::{encode_proof, secret_str};
use super::{AccountError, Accounts, SecretSlot, Session, saved};
use crate::http::{ACCOUNT_CAP, HttpError};
use kinige_crypto::secret::Password;
use kinige_crypto::{Dek, Profile};
use serde::Serialize;

pub enum SavedAccount {
    Active(Session),
    Offline(OfflineSession),
}

/// A local account retains the journal key while any bearer token has been revoked.
pub struct OfflineSession {
    pub account_id: String,
    pub login: String,
    pub(super) profile: Profile,
    pub dek: Dek,
    pub deleted: bool,
}

impl SavedAccount {
    pub(super) fn into_active(self) -> Option<Session> {
        match self {
            Self::Active(session) => Some(session),
            Self::Offline(_) => None,
        }
    }

    pub(super) fn account_id(&self) -> &str {
        match self {
            Self::Active(session) => &session.account_id,
            Self::Offline(session) => &session.account_id,
        }
    }

    pub(super) fn login(&self) -> &str {
        match self {
            Self::Active(session) => &session.login,
            Self::Offline(session) => &session.login,
        }
    }

    pub(super) fn profile(&self) -> Profile {
        match self {
            Self::Active(session) => session.profile,
            Self::Offline(session) => session.profile,
        }
    }

    pub(super) fn verify_key(&self, account: &str, dek: &Dek) -> Result<(), AccountError> {
        let (stored_id, stored_key) = match self {
            Self::Active(session) => (&session.account_id, &session.dek),
            Self::Offline(session) => (&session.account_id, &session.dek),
        };
        if stored_id != account
            || stored_key.key_id() != dek.key_id()
            || !stored_key.key().ct_eq(dek.key())
        {
            return Err(AccountError::WrongAccount);
        }
        Ok(())
    }
}

impl Accounts {
    /// Ends this device's server session and keeps the journal available for local edits.
    pub async fn log_out(&self) -> Result<(), AccountError> {
        let _serial = self.mutation.lock().await;
        let Some(current) = self.load_session().await? else {
            return Ok(());
        };
        self.check_can_end().await?;
        let response: Result<serde::de::IgnoredAny, _> = self
            .http
            .json(&["logout"], Some(&current.token), &Empty {}, ACCOUNT_CAP)
            .await;
        if let Err(error) = response
            && error != HttpError::Auth
        {
            return Err(error.into());
        }
        self.keep_offline(&current, false).await
    }

    /// Records deletion locally only after the authenticated server acknowledgement.
    pub async fn delete_remote_account(&self, password: Password) -> Result<(), AccountError> {
        let _serial = self.mutation.lock().await;
        self.check_can_end().await?;
        let current = self
            .load_session()
            .await?
            .ok_or(AccountError::WrongAccount)?;
        let proof = self
            .prove(&current.login, password, Some(current.profile))
            .await?;
        let auth = encode_proof(proof.auth.as_bytes());
        let _: serde::de::IgnoredAny = self
            .http
            .json(
                &["account", "delete"],
                Some(&current.token),
                &Delete {
                    auth_key: secret_str(&auth)?,
                },
                ACCOUNT_CAP,
            )
            .await?;
        self.keep_offline(&current, true).await
    }

    async fn check_can_end(&self) -> Result<(), AccountError> {
        if self.load(SecretSlot::PendingCredentials).await?.is_some() {
            return Err(AccountError::Pending);
        }
        Ok(())
    }

    async fn keep_offline(&self, current: &Session, deleted: bool) -> Result<(), AccountError> {
        let bytes = saved::pack_inactive(self.http.endpoint(), current, deleted)?;
        self.persist(SecretSlot::Session, bytes).await
    }
}

#[derive(Serialize)]
struct Empty {}

#[derive(Serialize)]
struct Delete<'a> {
    auth_key: &'a str,
}

#[cfg(test)]
mod tests;
