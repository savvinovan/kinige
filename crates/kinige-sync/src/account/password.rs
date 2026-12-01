//! Credential-version compare-and-swap and login-based settlement (ADR-0001 §8.5).

use super::pending;
use super::saved::corrupt;
use super::{AccountError, Accounts, SavedAccount, SecretSlot, Session, blocking};
use crate::http::{ACCOUNT_CAP, HttpError, Rejection};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use kinige_crypto::keys::{self, SALT_LEN};
use kinige_crypto::secret::{Password, SecretBytes};
use kinige_crypto::wrap::wrap_pw;
use kinige_crypto::{AccountId, Dek, Profile};
use serde::{Deserialize, Serialize};

pub(super) const CHANGE: u8 = 3;

pub(super) fn is_pending_for(endpoint: &str, stored: &SecretBytes, saved: &SavedAccount) -> bool {
    pending::unpack(CHANGE, endpoint, saved.account_id(), stored, 0).is_ok()
}

impl Accounts {
    /// The caller collects the new password under the application's password policy.
    pub async fn change_password(
        &self,
        current_password: Password,
        new_password: Password,
        revoke_others: bool,
    ) -> Result<Session, AccountError> {
        let _serial = self.mutation.lock().await;
        if self.load(SecretSlot::PendingCredentials).await?.is_some() {
            return Err(AccountError::Pending);
        }
        let current = self
            .load_session()
            .await?
            .ok_or(AccountError::WrongAccount)?;
        let expected_version = current.credential_version;
        let next_version = expected_version
            .checked_add(1)
            .ok_or(HttpError::BadResponse)?;
        let proof = self
            .prove(&current.login, current_password, Some(current.profile))
            .await?;
        let profile = Profile::for_new_password(
            proof.profile.number(),
            Some(current.profile),
            Profile::DEFAULT,
        )?;
        let id = AccountId::parse(&current.account_id).ok_or_else(corrupt)?;
        let dek = current.dek.clone();
        let new = blocking(move || NewPassword::derive(&id, &dek, &new_password, profile)).await?;
        let marker = pending::pack(
            CHANGE,
            self.http.endpoint(),
            &current.account_id,
            expected_version,
            &new.marker(),
        )?;
        let auth = encode_proof(proof.auth.as_bytes());
        let request = Change {
            auth_key: secret_str(&auth)?,
            expected_version,
            new: new.wire()?,
            revoke_others,
        };
        let bytes = serde_json::to_vec(&request).map_err(|_| corrupt())?;
        self.persist(SecretSlot::PendingCredentials, marker).await?;

        let reply: ChangeReply = match self
            .http
            .json_bytes(
                &["password", "change"],
                Some(&current.token),
                bytes,
                ACCOUNT_CAP,
            )
            .await
        {
            Ok(reply) => reply,
            Err(
                error @ (HttpError::Auth
                | HttpError::Rejected(
                    Rejection::ProfileDowngrade | Rejection::VersionConflict,
                )),
            ) => {
                self.forget(SecretSlot::PendingCredentials).await?;
                return Err(error.into());
            }
            Err(error) => return Err(error.into()),
        };
        if reply.cred_version != next_version {
            return Err(HttpError::BadResponse.into());
        }
        let updated = Session {
            credential_version: reply.cred_version,
            profile,
            ..current
        };
        self.save_session(&updated).await?;
        self.forget(SecretSlot::PendingCredentials).await?;
        Ok(updated)
    }

    /// A login using the new password settles a lost reply. A typo or network error retains the marker.
    pub async fn settle_password_change(
        &self,
        reentered_password: Password,
    ) -> Result<Session, AccountError> {
        self.authenticate_password_change(reentered_password, true)
            .await
    }

    /// The previous password still authenticates. This clears the marker and lets the user start again.
    pub async fn abandon_unapplied_password_change(
        &self,
        previous_password: Password,
    ) -> Result<Session, AccountError> {
        self.authenticate_password_change(previous_password, false)
            .await
    }

    async fn authenticate_password_change(
        &self,
        password: Password,
        applied: bool,
    ) -> Result<Session, AccountError> {
        let _serial = self.mutation.lock().await;
        let saved = self
            .load_account()
            .await?
            .ok_or(AccountError::WrongAccount)?;
        let active = match &saved {
            SavedAccount::Active(session) => Some(session),
            SavedAccount::Offline(session) if !session.deleted => None,
            SavedAccount::Offline(_) => return Err(AccountError::Deleted),
        };
        let stored = self
            .load(SecretSlot::PendingCredentials)
            .await?
            .ok_or(AccountError::NoPending)?;
        let pending =
            pending::unpack(CHANGE, self.http.endpoint(), saved.account_id(), &stored, 0)?;
        let marker: &[u8; SALT_LEN + 1] = pending.request.try_into().map_err(|_| corrupt())?;
        let proof = self
            .prove(saved.login(), password, Some(saved.profile()))
            .await?;
        let same = marker[0] == proof.profile.number() && marker[1..] == proof.salt;
        if !applied && same {
            return Err(AccountError::CredentialsChanged);
        }
        let reply = self
            .login_with_proof(
                saved.login().to_string(),
                active,
                Some(saved.account_id()),
                &proof,
            )
            .await?;
        saved.verify_key(&reply.account_id, &reply.dek)?;
        let want = pending
            .version
            .checked_add(u64::from(applied))
            .ok_or_else(corrupt)?;
        // Either the expected outcome matched (`same == applied && version == want`), or another device
        // superseded the password (`applied && !same && version > pending.version`) and the user just proved it.
        let settled = if same == applied {
            reply.credential_version == want
        } else {
            applied && reply.credential_version > pending.version
        };
        if !settled {
            return Err(AccountError::CredentialsChanged);
        }
        self.save_session(&reply).await?;
        self.forget(SecretSlot::PendingCredentials).await?;
        Ok(reply)
    }
}

#[derive(Serialize)]
struct Change<'a> {
    auth_key: &'a str,
    expected_version: u64,
    new: WirePassword<'a>,
    revoke_others: bool,
}

#[derive(Deserialize)]
struct ChangeReply {
    cred_version: u64,
}

pub(super) struct NewPassword {
    pub(super) salt: [u8; SALT_LEN],
    pub(super) profile: Profile,
    verifier: SecretBytes,
    wrapping: String,
}

#[derive(Serialize, Deserialize)]
pub(super) struct WirePassword<'a> {
    pub(super) salt: String,
    pub(super) profile: u8,
    auth_key: &'a str,
    wrap_pw: &'a str,
}

impl NewPassword {
    pub(super) fn derive(
        account: &AccountId,
        dek: &Dek,
        password: &Password,
        profile: Profile,
    ) -> Result<Self, AccountError> {
        let salt = keys::new_password_salt();
        let root = keys::derive_pw_root(password, &salt, profile)?;
        let verifier = encode_proof(keys::pw_auth_key(&root)?.as_bytes());
        let wrapping = URL_SAFE_NO_PAD.encode(wrap_pw(
            dek,
            &keys::pw_kek(&root)?,
            account,
            &salt,
            profile,
        )?);
        Ok(Self {
            salt,
            profile,
            verifier,
            wrapping,
        })
    }

    pub(super) fn wire(&self) -> Result<WirePassword<'_>, AccountError> {
        Ok(WirePassword {
            salt: URL_SAFE_NO_PAD.encode(self.salt),
            profile: self.profile.number(),
            auth_key: secret_str(&self.verifier)?,
            wrap_pw: &self.wrapping,
        })
    }

    fn marker(&self) -> [u8; SALT_LEN + 1] {
        let mut bytes = [0; SALT_LEN + 1];
        bytes[0] = self.profile.number();
        bytes[1..].copy_from_slice(&self.salt);
        bytes
    }
}

pub(super) fn encode_proof(bytes: &[u8]) -> SecretBytes {
    SecretBytes::new(URL_SAFE_NO_PAD.encode(bytes).into_bytes())
}

pub(super) fn secret_str(bytes: &SecretBytes) -> Result<&str, AccountError> {
    std::str::from_utf8(bytes.as_slice()).map_err(|_| corrupt())
}

#[cfg(test)]
mod tests;
