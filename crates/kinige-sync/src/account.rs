//! Account credentials (ADR-0001 §§8.2–8.8). Persistence uses the desktop's secret vault; SQLite never receives these bytes.

mod password;
mod pending;
mod recovery;
mod recovery_pdf;
mod registration;
mod reissue;
mod saved;
mod session_end;
#[cfg(test)]
mod tests;
pub use recovery_pdf::save_recovery_pdf;
pub use session_end::{OfflineSession, SavedAccount};
#[cfg(test)]
pub(crate) use tests::MemoryVault;

use crate::http::{ACCOUNT_CAP, HttpError, SyncHttp, Token};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use kinige_crypto::ids::normalize_login;
use kinige_crypto::keys::{self, SALT_LEN};
use kinige_crypto::secret::{AuthKey, KekPw, Password, RcAuthKey, SecretBytes};
use kinige_crypto::words::Words;
use kinige_crypto::wrap::{WRAP_LEN, unwrap_pw};
use kinige_crypto::{AccountId, CryptoError, Dek, Profile};
use serde::Deserialize;
use std::fmt;
use std::sync::Arc;
use tokio::sync::Mutex;

#[derive(Debug, Clone, Copy, Eq, PartialEq, Hash)]
pub enum SecretSlot {
    Session,
    PendingCredentials,
    DeviceIdentity,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum VaultError {
    Unavailable,
    Denied,
    Unsupported,
    Corrupt,
}

/// One value per slot. A successful replacement must be durable before it returns.
pub trait SecretVault: Send + Sync + 'static {
    fn load(&self, slot: SecretSlot) -> Result<Option<SecretBytes>, VaultError>;
    fn replace(&self, slot: SecretSlot, bytes: &SecretBytes) -> Result<(), VaultError>;
    fn remove(&self, slot: SecretSlot) -> Result<(), VaultError>;
}

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum AccountError {
    InvalidLogin,
    Http(HttpError),
    Crypto(CryptoError),
    Vault(VaultError),
    Worker,
    Pending,
    NoPending,
    SaveRequired,
    RecoverySave,
    CredentialsChanged,
    ReenterRecoveryWords,
    Deleted,
    WrongAccount,
    WrongEndpoint,
}

impl fmt::Display for AccountError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Http(error) => write!(f, "{error}"),
            Self::Crypto(error) => write!(f, "{error}"),
            Self::Vault(_) => f.write_str("the secure credential store refused the operation"),
            Self::InvalidLogin => f.write_str("invalid sync login"),
            Self::Worker => f.write_str("credential worker interrupted"),
            Self::Pending => f.write_str("a credential operation is already prepared"),
            Self::NoPending => f.write_str("no prepared credential operation"),
            Self::SaveRequired => f.write_str("save the recovery words to continue"),
            Self::RecoverySave => f.write_str("could not save the recovery PDF"),
            Self::CredentialsChanged => f.write_str("the account credentials have changed"),
            Self::ReenterRecoveryWords => {
                f.write_str("enter the previous recovery words to continue")
            }
            Self::WrongAccount => f.write_str("the journal already uses another account"),
            Self::Deleted => f.write_str("the sync account has been deleted"),
            Self::WrongEndpoint => f.write_str("credentials belong to another sync server"),
        }
    }
}

impl std::error::Error for AccountError {}

impl From<HttpError> for AccountError {
    fn from(value: HttpError) -> Self {
        Self::Http(value)
    }
}

impl From<CryptoError> for AccountError {
    fn from(value: CryptoError) -> Self {
        Self::Crypto(value)
    }
}

impl From<VaultError> for AccountError {
    fn from(value: VaultError) -> Self {
        Self::Vault(value)
    }
}

/// A live account session. This type is never serialized to the frontend or formatted into logs.
pub struct Session {
    pub account_id: String,
    pub login: String,
    pub profile: Profile,
    pub credential_version: u64,
    pub dek: Dek,
    pub token: Token,
}

pub struct Accounts {
    http: SyncHttp,
    vault: Arc<dyn SecretVault>,
    // The displayed phrase and the old recovery proof stay in memory, serialized with vault mutations.
    mutation: Mutex<CredentialMemory>,
}

#[derive(Default)]
struct CredentialMemory {
    shown: Option<Words>,
    old_recovery: Option<RcAuthKey>,
}

impl Accounts {
    pub fn new(http: SyncHttp, vault: Arc<dyn SecretVault>) -> Self {
        Self {
            http,
            vault,
            mutation: Mutex::new(CredentialMemory::default()),
        }
    }

    pub async fn current_session(&self) -> Result<Option<Session>, AccountError> {
        let _serial = self.mutation.lock().await;
        self.load_session().await
    }

    pub async fn current_account(&self) -> Result<Option<SavedAccount>, AccountError> {
        let _serial = self.mutation.lock().await;
        self.load_account().await
    }

    /// Reopen the configured endpoint and session without sending credentials or making a network request.
    pub async fn resume(
        vault: Arc<dyn SecretVault>,
    ) -> Result<Option<(SyncHttp, Session)>, AccountError> {
        Ok(Self::resume_account(vault)
            .await?
            .and_then(|(http, saved)| saved.into_active().map(|session| (http, session))))
    }

    pub async fn resume_account(
        vault: Arc<dyn SecretVault>,
    ) -> Result<Option<(SyncHttp, SavedAccount)>, AccountError> {
        blocking(move || {
            let Some(bytes) = vault.load(SecretSlot::Session)? else {
                return Ok(None);
            };
            let endpoint = saved::endpoint(&bytes)?;
            let http = SyncHttp::new(endpoint)?;
            let session = saved::unpack_account(http.endpoint(), &bytes)?;
            Ok(Some((http, session)))
        })
        .await
    }

    /// Checks the server's untrusted profile before running the KDF, then durably saves the unwrapped account and session.
    pub async fn login(&self, login: &str, password: Password) -> Result<Session, AccountError> {
        self.login_for_account(login, password, None).await
    }

    pub async fn login_for_account(
        &self,
        login: &str,
        password: Password,
        expected_account: Option<&str>,
    ) -> Result<Session, AccountError> {
        let _serial = self.mutation.lock().await;
        let login = login_id(login)?;
        let saved = self.load_account().await?;
        let (previous, offline) = match &saved {
            Some(SavedAccount::Active(session)) => (Some(session), None),
            Some(SavedAccount::Offline(session)) => (None, Some(session)),
            None => (None, None),
        };
        if offline.is_some_and(|session| session.deleted) {
            return Err(AccountError::Deleted);
        }
        if saved.as_ref().is_some_and(|saved| saved.login() != login) {
            return Err(AccountError::WrongAccount);
        }
        if let Some(stored) = self.load(SecretSlot::PendingCredentials).await? {
            let previous = previous.ok_or(AccountError::Pending)?;
            reissue::check_account(self.http.endpoint(), &stored, previous)?;
        }
        let proof = self
            .prove(&login, password, saved.as_ref().map(SavedAccount::profile))
            .await?;
        let expected =
            expected_account.or_else(|| offline.map(|session| session.account_id.as_str()));
        let session = self
            .login_with_proof(login, previous, expected, &proof)
            .await?;
        if let Some(saved) = &saved {
            saved.verify_key(&session.account_id, &session.dek)?;
        }
        self.save_session(&session).await?;
        Ok(session)
    }

    async fn login_with_proof(
        &self,
        login: String,
        previous: Option<&Session>,
        expected_account: Option<&str>,
        proof: &PasswordProof,
    ) -> Result<Session, AccountError> {
        let replacing = previous.map(|session| session.token.as_base64());
        let reply: LoginReply = self
            .http
            .json(
                &["login"],
                None,
                &serde_json::json!({
                    "login": login,
                    "auth_key": URL_SAFE_NO_PAD.encode(proof.auth.as_bytes()),
                    "replaces": replacing,
                }),
                ACCOUNT_CAP,
            )
            .await?;
        let account = AccountId::parse(&reply.account_id).ok_or(HttpError::BadResponse)?;
        if expected_account.is_some_and(|expected| expected != reply.account_id) {
            return Err(AccountError::WrongAccount);
        }
        if reply.credential_version == 0
            || previous.is_some_and(|session| session.account_id != reply.account_id)
        {
            return Err(HttpError::BadResponse.into());
        }
        let wrapped = fixed::<WRAP_LEN>(&reply.wrap_pw)?;
        let dek = unwrap_pw(
            &wrapped,
            &proof.kek,
            &account,
            reply.key_id,
            &proof.salt,
            proof.profile,
        )?;
        if previous.is_some_and(|session| {
            session.dek.key_id() != dek.key_id() || !session.dek.key().ct_eq(dek.key())
        }) {
            return Err(AccountError::WrongAccount);
        }
        Ok(Session {
            account_id: reply.account_id,
            login,
            profile: proof.profile,
            credential_version: reply.credential_version,
            dek,
            token: take_token(reply.token)?,
        })
    }

    async fn prove(
        &self,
        login: &str,
        password: Password,
        seen: Option<Profile>,
    ) -> Result<PasswordProof, AccountError> {
        let params: LoginParams = self
            .http
            .json(
                &["login", "params"],
                None,
                &serde_json::json!({"login": login}),
                ACCOUNT_CAP,
            )
            .await?;
        let profile = Profile::from_server(params.profile, seen)?;
        let salt = fixed::<SALT_LEN>(&params.salt)?;
        blocking(move || {
            let root = keys::derive_pw_root(&password, &salt, profile)?;
            Ok(PasswordProof {
                auth: keys::pw_auth_key(&root)?,
                kek: keys::pw_kek(&root)?,
                salt,
                profile,
            })
        })
        .await
    }

    async fn load_session(&self) -> Result<Option<Session>, AccountError> {
        Ok(self
            .load_account()
            .await?
            .and_then(SavedAccount::into_active))
    }

    async fn load_account(&self) -> Result<Option<SavedAccount>, AccountError> {
        self.load(SecretSlot::Session)
            .await?
            .map(|bytes| saved::unpack_account(self.http.endpoint(), &bytes))
            .transpose()
    }

    async fn save_session(&self, session: &Session) -> Result<(), AccountError> {
        self.persist(
            SecretSlot::Session,
            saved::pack_session(self.http.endpoint(), session)?,
        )
        .await
    }

    async fn load(&self, slot: SecretSlot) -> Result<Option<SecretBytes>, AccountError> {
        let vault = Arc::clone(&self.vault);
        blocking(move || Ok(vault.load(slot)?)).await
    }

    async fn persist(&self, slot: SecretSlot, bytes: SecretBytes) -> Result<(), AccountError> {
        let vault = Arc::clone(&self.vault);
        blocking(move || Ok(vault.replace(slot, &bytes)?)).await
    }

    async fn forget(&self, slot: SecretSlot) -> Result<(), AccountError> {
        let vault = Arc::clone(&self.vault);
        blocking(move || Ok(vault.remove(slot)?)).await
    }
}

#[derive(Deserialize)]
struct LoginParams {
    salt: String,
    profile: u8,
}

struct PasswordProof {
    auth: AuthKey,
    kek: KekPw,
    salt: [u8; SALT_LEN],
    profile: Profile,
}

#[derive(Deserialize)]
struct LoginReply {
    account_id: String,
    key_id: u32,
    wrap_pw: String,
    token: String,
    #[serde(rename = "cred_version")]
    credential_version: u64,
}

pub(super) fn login_id(raw: &str) -> Result<String, AccountError> {
    normalize_login(raw)
        .filter(|login| login.len() <= 254)
        .ok_or(AccountError::InvalidLogin)
}

pub(super) fn fixed<const N: usize>(encoded: &str) -> Result<[u8; N], HttpError> {
    if encoded.len() > N.div_ceil(3) * 4 {
        return Err(HttpError::BadResponse);
    }
    URL_SAFE_NO_PAD
        .decode(encoded)
        .map_err(|_| HttpError::BadResponse)?
        .try_into()
        .map_err(|_| HttpError::BadResponse)
}

pub(super) fn take_token(raw: String) -> Result<Token, HttpError> {
    let raw = SecretBytes::new(raw.into_bytes());
    Token::from_base64(std::str::from_utf8(raw.as_slice()).map_err(|_| HttpError::BadResponse)?)
}

pub(super) async fn blocking<T: Send + 'static>(
    task: impl FnOnce() -> Result<T, AccountError> + Send + 'static,
) -> Result<T, AccountError> {
    tokio::task::spawn_blocking(task)
        .await
        .map_err(|_| AccountError::Worker)?
}
