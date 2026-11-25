use super::*;
use crate::account::tests::{MemoryVault, read_request, reply, reply_status, request_with_token};
use crate::account::{fixed, take_token};
use crate::{SecretVault, SyncHttp};
use kinige_crypto::wrap::{WRAP_LEN, unwrap_pw};
use std::sync::Arc;
use tokio::net::TcpListener;
use uuid::Uuid;

#[tokio::test]
async fn a_lost_password_change_recovers_by_logging_in_without_resending_the_change() {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let endpoint = format!("http://{}", listener.local_addr().unwrap());
    let http = SyncHttp::with_base(&endpoint, false).unwrap();
    let vault = Arc::new(MemoryVault::default());
    let accounts = Accounts::new(http.clone(), vault.clone());
    let old = b"synthetic prior password";
    let new = b"synthetic next password";
    let old_salt = [0x74; 16];
    let old_root =
        keys::derive_pw_root(&Password::new(old.to_vec()), &old_salt, Profile::P1).unwrap();
    let old_verifier = URL_SAFE_NO_PAD.encode(keys::pw_auth_key(&old_root).unwrap().as_bytes());
    let token = URL_SAFE_NO_PAD.encode([6; 32]);
    let next_token = URL_SAFE_NO_PAD.encode([7; 32]);
    let session = Session {
        account_id: Uuid::new_v4().to_string(),
        login: "fixture".into(),
        profile: Profile::P1,
        credential_version: 4,
        dek: Dek::generate(1).unwrap(),
        token: take_token(token.clone()).unwrap(),
    };
    accounts.save_session(&session).await.unwrap();
    let account = session.account_id.clone();
    let server_token = token.clone();
    let expect_next_token = next_token.clone();
    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        read_request(&mut socket, "POST /v1/login/params HTTP/1.1\r\n").await;
        reply(
            &mut socket,
            &serde_json::json!({"salt":URL_SAFE_NO_PAD.encode(old_salt),"profile":1}).to_string(),
        )
        .await;
        let (mut socket, _) = listener.accept().await.unwrap();
        let request = request_with_token(
            &mut socket,
            "POST /v1/password/change HTTP/1.1\r\n",
            Some(&server_token),
        )
        .await;
        let request: serde_json::Value = serde_json::from_slice(&request).unwrap();
        assert_eq!(request["expected_version"], 4);
        assert_eq!(request["revoke_others"], true);
        assert!(request["auth_key"] == old_verifier);
        let new_salt = request["new"]["salt"].as_str().unwrap();
        let wrapping = request["new"]["wrap_pw"].as_str().unwrap();
        let verifier = request["new"]["auth_key"].as_str().unwrap();
        assert_ne!(new_salt, URL_SAFE_NO_PAD.encode(old_salt));
        assert_eq!(request["new"]["profile"], 1);
        drop(socket);

        for successful in [false, true] {
            let (mut socket, _) = listener.accept().await.unwrap();
            read_request(&mut socket, "POST /v1/login/params HTTP/1.1\r\n").await;
            reply(
                &mut socket,
                &serde_json::json!({"salt":new_salt,"profile":1}).to_string(),
            )
            .await;
            let (mut socket, _) = listener.accept().await.unwrap();
            let attempt = read_request(&mut socket, "POST /v1/login HTTP/1.1\r\n").await;
            let attempt: serde_json::Value = serde_json::from_slice(&attempt).unwrap();
            assert!(attempt["replaces"] == server_token);
            assert_eq!(attempt["auth_key"] == verifier, successful);
            if successful {
                reply(
                    &mut socket,
                    &serde_json::json!({
                        "account_id":account,
                        "key_id":1,
                        "wrap_pw":wrapping,
                        "token":expect_next_token,
                        "cred_version":5
                    })
                    .to_string(),
                )
                .await;
            } else {
                reply_status(&mut socket, "401 Unauthorized", r#"{"error":"auth"}"#).await;
            }
        }
        (
            fixed::<SALT_LEN>(new_salt).unwrap(),
            fixed::<WRAP_LEN>(wrapping).unwrap(),
        )
    });

    assert!(matches!(
        accounts
            .change_password(
                Password::new(old.to_vec()),
                Password::new(new.to_vec()),
                true
            )
            .await,
        Err(AccountError::Http(HttpError::Offline))
    ));
    drop(accounts);
    let restarted = Accounts::new(http, vault.clone());
    assert!(matches!(
        restarted
            .change_password(
                Password::new(old.to_vec()),
                Password::new(new.to_vec()),
                true
            )
            .await,
        Err(AccountError::Pending)
    ));
    assert!(matches!(
        restarted
            .settle_password_change(Password::new(b"synthetic typo".to_vec()))
            .await,
        Err(AccountError::Http(HttpError::Auth))
    ));
    let record = vault.load(SecretSlot::PendingCredentials).unwrap().unwrap();
    let prepared = pending::unpack(
        CHANGE,
        restarted.http.endpoint(),
        &session.account_id,
        &record,
        0,
    )
    .unwrap();
    assert_eq!(prepared.request.len(), SALT_LEN + 1);
    assert!(
        restarted
            .current_session()
            .await
            .unwrap()
            .unwrap()
            .token
            .as_base64()
            == token
    );
    let updated = restarted
        .settle_password_change(Password::new(new.to_vec()))
        .await
        .unwrap();
    assert_eq!(updated.credential_version, 5);
    assert!(updated.token.as_base64() == next_token);
    assert!(updated.dek.key().ct_eq(session.dek.key()));
    assert!(
        vault
            .load(SecretSlot::PendingCredentials)
            .unwrap()
            .is_none()
    );
    let (new_salt, wrapping) = server.await.unwrap();
    let root = keys::derive_pw_root(&Password::new(new.to_vec()), &new_salt, Profile::P1).unwrap();
    let from_new = unwrap_pw(
        &wrapping,
        &keys::pw_kek(&root).unwrap(),
        &AccountId::parse(&session.account_id).unwrap(),
        1,
        &new_salt,
        Profile::P1,
    )
    .unwrap();
    assert!(from_new.key().ct_eq(session.dek.key()));
}
