use super::*;
use crate::account::fixed;
use kinige_crypto::keys::SALT_LEN;
use kinige_crypto::secret::{AuthKey, RcAuthKey};

impl Accounts {
    /// A definitive ID clash permits a new ID. The existing PDF and DEK stay valid.
    pub async fn replace_taken_account_id(
        &self,
        password: Password,
        pdf_words: SecretBytes,
    ) -> Result<(), AccountError> {
        let _serial = self.mutation.lock().await;
        let stored = self
            .load(SecretSlot::PendingCredentials)
            .await?
            .ok_or(AccountError::NoPending)?;
        let endpoint = self.http.endpoint().to_string();
        let updated = blocking(move || rebuild(&endpoint, &stored, &password, &pdf_words)).await?;
        self.persist(SecretSlot::PendingCredentials, updated).await
    }
}

fn rebuild(
    endpoint: &str,
    stored: &SecretBytes,
    password: &Password,
    pdf_words: &SecretBytes,
) -> Result<SecretBytes, AccountError> {
    let registration = decode(endpoint, stored)?;
    if registration.flags & ACCOUNT_ID_TAKEN == 0 {
        return Err(AccountError::Pending);
    }
    let mut request: WireRegistration<'_> =
        serde_json::from_slice(registration.request).map_err(|_| corrupt())?;
    let phrase =
        Words::parse(std::str::from_utf8(pdf_words.as_slice()).map_err(|_| HttpError::Auth)?)?;
    let recovery = phrase.rc_root()?;
    let expected_rc = RcAuthKey::from_bytes(fixed(request.rc_auth_key)?);
    if !keys::rc_auth_key(&recovery)?.ct_eq(&expected_rc) {
        return Err(HttpError::Auth.into());
    }
    let profile = Profile::from_number(request.profile)?;
    let salt = fixed::<SALT_LEN>(request.salt)?;
    let root = keys::derive_pw_root(password, &salt, profile)?;
    let expected_auth = AuthKey::from_bytes(fixed(request.auth_key)?);
    if !keys::pw_auth_key(&root)?.ct_eq(&expected_auth) {
        return Err(HttpError::Auth.into());
    }

    let fresh = Uuid::new_v4();
    let next = AccountId::from_bytes(*fresh.as_bytes());
    let id = fresh.to_string();
    let dek = Dek::new(request.key_id, registration.key)?;
    let wrap_password =
        URL_SAFE_NO_PAD.encode(wrap_pw(&dek, &keys::pw_kek(&root)?, &next, &salt, profile)?);
    let wrap_recovery = URL_SAFE_NO_PAD.encode(wrap_rc(&dek, &keys::rc_kek(&recovery)?, &next)?);
    request.account_id = &id;
    request.wrap_pw = &wrap_password;
    request.wrap_rc = &wrap_recovery;
    let bytes = SecretBytes::new(serde_json::to_vec(&request).map_err(|_| corrupt())?);
    pack(
        endpoint,
        bytes.as_slice(),
        dek.key(),
        registration.flags & !ACCOUNT_ID_TAKEN,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::account::tests::{MemoryVault, read_request, reply, reply_status};
    use crate::{SecretVault, SyncHttp};
    use kinige_crypto::wrap::{WRAP_LEN, unwrap_pw, unwrap_rc};
    use std::sync::Arc;
    use tokio::net::TcpListener;

    #[tokio::test]
    async fn a_definite_id_clash_rewraps_the_same_key_and_words_after_restart() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let endpoint = format!("http://{}", listener.local_addr().unwrap());
        let http = SyncHttp::with_base(&endpoint, false).unwrap();
        let vault = Arc::new(MemoryVault::default());
        let accounts = Accounts::new(http.clone(), vault.clone());
        let password = b"synthetic account collision password";
        let phrase = accounts
            .prepare_registration("fixture", Password::new(password.to_vec()))
            .await
            .unwrap();
        assert!(
            accounts
                .save_registration_words(|_| Ok(true))
                .await
                .unwrap()
        );
        assert_eq!(
            accounts
                .replace_taken_account_id(
                    Password::new(password.to_vec()),
                    SecretBytes::new(phrase.as_slice().to_vec())
                )
                .await,
            Err(AccountError::Pending)
        );
        let collision = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let before = read_request(&mut socket, "POST /v1/register HTTP/1.1\r\n").await;
            reply_status(
                &mut socket,
                "409 Conflict",
                r#"{"error":"account_id_taken"}"#,
            )
            .await;
            drop(socket);
            let (mut socket, _) = listener.accept().await.unwrap();
            let after = read_request(&mut socket, "POST /v1/register HTTP/1.1\r\n").await;
            reply(
                &mut socket,
                &serde_json::json!({"token":URL_SAFE_NO_PAD.encode([9;32])}).to_string(),
            )
            .await;
            (before, after)
        });
        assert!(matches!(
            accounts.submit_registration().await,
            Err(AccountError::Http(HttpError::Rejected(
                Rejection::AccountIdTaken
            )))
        ));
        drop(accounts);
        let restored = Accounts::new(http, vault.clone());
        let before = vault.load(SecretSlot::PendingCredentials).unwrap().unwrap();
        assert_eq!(
            restored
                .replace_taken_account_id(
                    Password::new(b"wrong password".to_vec()),
                    SecretBytes::new(phrase.as_slice().to_vec())
                )
                .await,
            Err(HttpError::Auth.into())
        );
        assert!(
            vault
                .load(SecretSlot::PendingCredentials)
                .unwrap()
                .unwrap()
                .as_slice()
                == before.as_slice()
        );
        restored
            .replace_taken_account_id(
                Password::new(password.to_vec()),
                SecretBytes::new(phrase.as_slice().to_vec()),
            )
            .await
            .unwrap();
        let session = restored.submit_registration().await.unwrap();
        let (previous, next) = collision.await.unwrap();
        let previous: WireRegistration<'_> = serde_json::from_slice(&previous).unwrap();
        let next: WireRegistration<'_> = serde_json::from_slice(&next).unwrap();
        assert_ne!(next.account_id, previous.account_id);
        assert_eq!(next.account_id, session.account_id);
        assert!(next.auth_key == previous.auth_key && next.rc_auth_key == previous.rc_auth_key);
        assert!(next.wrap_pw != previous.wrap_pw && next.wrap_rc != previous.wrap_rc);
        let words = Words::parse(std::str::from_utf8(phrase.as_slice()).unwrap()).unwrap();
        let salt = fixed(next.salt).unwrap();
        let profile = Profile::from_number(next.profile).unwrap();
        let root = keys::derive_pw_root(&Password::new(password.to_vec()), &salt, profile).unwrap();
        let id = AccountId::parse(next.account_id).unwrap();
        let from_password = unwrap_pw(
            &fixed::<WRAP_LEN>(next.wrap_pw).unwrap(),
            &keys::pw_kek(&root).unwrap(),
            &id,
            next.key_id,
            &salt,
            profile,
        )
        .unwrap();
        let from_words = unwrap_rc(
            &fixed::<WRAP_LEN>(next.wrap_rc).unwrap(),
            &keys::rc_kek(&words.rc_root().unwrap()).unwrap(),
            &id,
            next.key_id,
        )
        .unwrap();
        assert!(session.dek.key().ct_eq(from_password.key()));
        assert!(session.dek.key().ct_eq(from_words.key()));
        assert!(
            vault
                .load(SecretSlot::PendingCredentials)
                .unwrap()
                .is_none()
        );
    }

    #[tokio::test]
    async fn rejected_registration_can_be_discarded_while_unrejected_saved_cannot() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let endpoint = format!("http://{}", listener.local_addr().unwrap());
        let vault = Arc::new(MemoryVault::default());
        let accounts = Accounts::new(
            SyncHttp::with_base(&endpoint, false).unwrap(),
            vault.clone(),
        );
        accounts
            .prepare_registration(
                "taken@example.test",
                Password::new(b"synthetic pw".to_vec()),
            )
            .await
            .unwrap();
        assert!(
            accounts
                .save_registration_words(|_| Ok(true))
                .await
                .unwrap()
        );
        assert_eq!(
            accounts.discard_rejected_registration().await,
            Err(AccountError::Pending),
            "unrejected saved registration cannot be discarded"
        );
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            read_request(&mut socket, "POST /v1/register HTTP/1.1\r\n").await;
            reply_status(&mut socket, "409 Conflict", r#"{"error":"login_taken"}"#).await;
        });
        assert!(matches!(
            accounts.submit_registration().await,
            Err(AccountError::Http(HttpError::Rejected(
                Rejection::LoginTaken
            )))
        ));
        accounts.discard_rejected_registration().await.unwrap();
        assert!(
            vault
                .load(SecretSlot::PendingCredentials)
                .unwrap()
                .is_none()
        );
        server.await.unwrap();
    }
}
