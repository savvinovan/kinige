use super::*;
use crate::account::tests::{MemoryVault, read_request, reply, reply_status, request_with_token};
use crate::account::{fixed, take_token};
use crate::{HttpError, SecretVault, SyncHttp};
use kinige_crypto::Profile;
use kinige_crypto::wrap::{WRAP_LEN, unwrap_rc, wrap_pw};
use std::sync::Arc;
use std::time::Duration;
use tokio::net::TcpListener;
use uuid::Uuid;

#[tokio::test]
async fn save_gate_and_lost_reissue_reply_preserve_the_new_wrapping_across_restart() {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let endpoint = format!("http://{}", listener.local_addr().unwrap());
    let vault = Arc::new(MemoryVault::default());
    let http = SyncHttp::with_base(&endpoint, false).unwrap();
    let accounts = Accounts::new(http.clone(), vault.clone());
    let password = b"synthetic reissue password";
    let id = Uuid::new_v4();
    let account_id = AccountId::from_bytes(*id.as_bytes());
    let dek = Dek::generate(1).unwrap();
    let salt = [0x45; 16];
    let root = keys::derive_pw_root(&Password::new(password.to_vec()), &salt, Profile::P1).unwrap();
    let proof = URL_SAFE_NO_PAD.encode(keys::pw_auth_key(&root).unwrap().as_bytes());
    let wrapped = wrap_pw(
        &dek,
        &keys::pw_kek(&root).unwrap(),
        &account_id,
        &salt,
        Profile::P1,
    )
    .unwrap();
    let old_token = URL_SAFE_NO_PAD.encode([5; 32]);
    let live_token = URL_SAFE_NO_PAD.encode([6; 32]);
    let initial = Session {
        account_id: id.to_string(),
        login: "fixture".into(),
        profile: Profile::P1,
        credential_version: 5,
        dek,
        token: take_token(old_token.clone()).unwrap(),
    };
    accounts.save_session(&initial).await.unwrap();

    let verify_token = live_token.clone();
    let authenticate = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        read_request(&mut socket, "POST /v1/login/params HTTP/1.1\r\n").await;
        reply(
            &mut socket,
            &serde_json::json!({"profile":1,"salt":URL_SAFE_NO_PAD.encode(salt)}).to_string(),
        )
        .await;
        let (mut socket, _) = listener.accept().await.unwrap();
        let login = read_request(&mut socket, "POST /v1/login HTTP/1.1\r\n").await;
        let login: serde_json::Value = serde_json::from_slice(&login).unwrap();
        assert!(login["auth_key"] == proof);
        assert!(login["replaces"] == old_token);
        reply(
            &mut socket,
            &serde_json::json!({
                "account_id":id.to_string(),
                "key_id":1,
                "wrap_pw":URL_SAFE_NO_PAD.encode(wrapped),
                "token":verify_token,
                "cred_version":5,
            })
            .to_string(),
        )
        .await;
        listener
    });
    let phrase = accounts
        .prepare_reissue(Password::new(password.to_vec()))
        .await
        .unwrap();
    let listener = authenticate.await.unwrap();
    let stored = vault.load(SecretSlot::PendingCredentials).unwrap().unwrap();
    assert!(
        !stored
            .as_slice()
            .windows(phrase.len())
            .any(|bytes| bytes == phrase.as_slice())
    );
    assert!(!accounts.save_reissued_words(|_| Ok(false)).await.unwrap());
    assert_eq!(
        accounts.submit_reissue().await,
        Err(AccountError::SaveRequired)
    );
    assert!(
        tokio::time::timeout(Duration::from_millis(30), listener.accept())
            .await
            .is_err()
    );
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("reissued-words.pdf");
    assert!(
        accounts
            .save_reissued_words(move |words| {
                crate::save_recovery_pdf(&path, &SecretBytes::new(words.as_bytes().to_vec()))?;
                Ok(true)
            })
            .await
            .unwrap()
    );
    assert_eq!(
        accounts.cancel_unsaved_reissue().await,
        Err(AccountError::Pending)
    );

    let exchange = tokio::spawn(async move {
        let (mut first, _) = listener.accept().await.unwrap();
        let request = request_with_token(
            &mut first,
            "POST /v1/words/reissue HTTP/1.1\r\n",
            Some(&live_token),
        )
        .await;
        drop(first);
        let (mut second, _) = listener.accept().await.unwrap();
        let retried = request_with_token(
            &mut second,
            "POST /v1/words/reissue HTTP/1.1\r\n",
            Some(&live_token),
        )
        .await;
        assert!(request == retried);
        reply(&mut second, "{}").await;
        request
    });
    assert_eq!(
        accounts.submit_reissue().await,
        Err(AccountError::Http(HttpError::Offline))
    );
    drop(accounts);
    let restarted = Accounts::new(http, vault.clone());
    restarted.submit_reissue().await.unwrap();
    let request: serde_json::Value = serde_json::from_slice(&exchange.await.unwrap()).unwrap();
    let words = Words::parse(std::str::from_utf8(phrase.as_slice()).unwrap()).unwrap();
    let root = words.rc_root().unwrap();
    let expected_auth = URL_SAFE_NO_PAD.encode(keys::rc_auth_key(&root).unwrap().as_bytes());
    assert!(request["new_rc_auth_key"] == expected_auth);
    let wrap = fixed::<WRAP_LEN>(request["wrap_rc"].as_str().unwrap()).unwrap();
    let from_words = unwrap_rc(&wrap, &keys::rc_kek(&root).unwrap(), &account_id, 1).unwrap();
    assert!(from_words.key().ct_eq(initial.dek.key()));
    assert!(
        vault
            .load(SecretSlot::PendingCredentials)
            .unwrap()
            .is_none()
    );
    assert_eq!(
        restarted
            .current_session()
            .await
            .unwrap()
            .unwrap()
            .credential_version,
        5
    );
}

#[tokio::test]
async fn after_a_password_change_settlement_only_checks_the_saved_words() {
    for accepted in [true, false] {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let endpoint = format!("http://{}", listener.local_addr().unwrap());
        let vault = Arc::new(MemoryVault::default());
        let accounts = Accounts::new(
            SyncHttp::with_base(&endpoint, false).unwrap(),
            vault.clone(),
        );
        let session = Session {
            account_id: Uuid::new_v4().to_string(),
            login: "fixture".into(),
            profile: Profile::P1,
            credential_version: 3,
            dek: Dek::generate(1).unwrap(),
            token: take_token(URL_SAFE_NO_PAD.encode([6; 32])).unwrap(),
        };
        accounts.save_session(&session).await.unwrap();
        let request = br#"{"auth_key":"fixture old verifier","new_rc_auth_key":"fixture new recovery verifier","wrap_rc":"fixture wrap"}"#;
        let package = pending::pack(
            REISSUE,
            accounts.http.endpoint(),
            &session.account_id,
            2,
            request,
        )
        .unwrap();
        accounts
            .persist(
                SecretSlot::PendingCredentials,
                pending::with_flags(&package, SAVED).unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            accounts.submit_reissue().await,
            Err(AccountError::CredentialsChanged)
        );
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let request = read_request(&mut socket, "POST /v1/recovery/fetch HTTP/1.1\r\n").await;
            assert_eq!(
                serde_json::from_slice::<serde_json::Value>(&request).unwrap(),
                serde_json::json!({"login":"fixture","rc_auth_key":"fixture new recovery verifier"})
            );
            if accepted {
                let answer =
                    serde_json::json!({"account_id":session.account_id,"wrap_rc":"fixture wrap"});
                reply(&mut socket, &answer.to_string()).await;
            } else {
                reply_status(&mut socket, "401 Unauthorized", r#"{"error":"auth"}"#).await;
            }
        });
        assert_eq!(
            accounts
                .settle_reissue_after_password_change()
                .await
                .unwrap(),
            accepted
        );
        assert!(
            vault
                .load(SecretSlot::PendingCredentials)
                .unwrap()
                .is_none()
        );
        server.await.unwrap();
    }
}
