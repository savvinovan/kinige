use super::*;
use crate::account::take_token;
use crate::account::tests::{MemoryVault, read_request, reply, reply_status, request_with_token};
use crate::{SecretVault, SyncHttp};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use kinige_crypto::keys;
use std::sync::Arc;
use std::time::Duration;
use tokio::net::TcpListener;
use uuid::Uuid;

#[tokio::test]
async fn logout_keeps_the_offline_key_and_drops_only_the_revoked_token() {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let endpoint = format!("http://{}", listener.local_addr().unwrap());
    let http = SyncHttp::with_base(&endpoint, false).unwrap();
    let vault = Arc::new(MemoryVault::default());
    let accounts = Accounts::new(http.clone(), vault.clone());
    let session = fixture();
    accounts.save_session(&session).await.unwrap();
    let token = session.token.as_base64().to_string();
    let server = tokio::spawn(async move {
        for status in ["500 Internal Server Error", "401 Unauthorized"] {
            let (mut socket, _) = listener.accept().await.unwrap();
            let body =
                request_with_token(&mut socket, "POST /v1/logout HTTP/1.1\r\n", Some(&token)).await;
            assert_eq!(body, b"{}");
            reply_status(&mut socket, status, "{}").await;
        }
        assert!(
            tokio::time::timeout(Duration::from_millis(25), listener.accept())
                .await
                .is_err()
        );
    });
    assert_eq!(accounts.log_out().await, Err(HttpError::Server.into()));
    assert!(accounts.current_session().await.unwrap().is_some());
    accounts.log_out().await.unwrap();
    drop(accounts);
    let restarted = Accounts::new(http, vault.clone());
    assert!(restarted.current_session().await.unwrap().is_none());
    restarted.log_out().await.unwrap();
    let bytes = vault.load(SecretSlot::Session).unwrap().unwrap();
    assert!(
        !bytes
            .as_slice()
            .windows(session.token.as_base64().len())
            .any(|part| part == session.token.as_base64().as_bytes())
    );
    let SavedAccount::Offline(offline) = restarted.load_account().await.unwrap().unwrap() else {
        panic!("expected offline journal");
    };
    assert!(!offline.deleted);
    assert!(offline.dek.key().ct_eq(session.dek.key()));
    assert_eq!(offline.profile, session.profile);
    server.await.unwrap();
}

#[tokio::test]
async fn deletion_preserves_the_local_key_and_only_records_a_successful_server_receipt() {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let endpoint = format!("http://{}", listener.local_addr().unwrap());
    let http = SyncHttp::with_base(&endpoint, false).unwrap();
    let vault = Arc::new(MemoryVault::default());
    let accounts = Accounts::new(http.clone(), vault.clone());
    let session = fixture();
    accounts.save_session(&session).await.unwrap();
    let password = b"synthetic deletion confirmation";
    let salt = [0x12; 16];
    let root = keys::derive_pw_root(&Password::new(password.to_vec()), &salt, Profile::P1).unwrap();
    let auth = URL_SAFE_NO_PAD.encode(keys::pw_auth_key(&root).unwrap().as_bytes());
    let token = session.token.as_base64().to_string();
    let server = tokio::spawn(async move {
        for correct in [false, true] {
            let (mut socket, _) = listener.accept().await.unwrap();
            read_request(&mut socket, "POST /v1/login/params HTTP/1.1\r\n").await;
            reply(
                &mut socket,
                &serde_json::json!({"salt":URL_SAFE_NO_PAD.encode(salt),"profile":1}).to_string(),
            )
            .await;
            let (mut socket, _) = listener.accept().await.unwrap();
            let request = request_with_token(
                &mut socket,
                "POST /v1/account/delete HTTP/1.1\r\n",
                Some(&token),
            )
            .await;
            let request: serde_json::Value = serde_json::from_slice(&request).unwrap();
            assert_eq!(request["auth_key"] == auth, correct);
            if correct {
                reply(&mut socket, "{}").await;
            } else {
                reply_status(&mut socket, "401 Unauthorized", r#"{"error":"auth"}"#).await;
            }
        }
        assert!(
            tokio::time::timeout(Duration::from_millis(25), listener.accept())
                .await
                .is_err()
        );
    });
    assert_eq!(
        accounts
            .delete_remote_account(Password::new(b"wrong".to_vec()))
            .await,
        Err(HttpError::Auth.into())
    );
    assert!(accounts.current_session().await.unwrap().is_some());
    accounts
        .delete_remote_account(Password::new(password.to_vec()))
        .await
        .unwrap();
    drop(accounts);
    let restarted = Accounts::new(http, vault);
    let SavedAccount::Offline(offline) = restarted.load_account().await.unwrap().unwrap() else {
        panic!("expected local journal after deletion");
    };
    assert!(offline.deleted);
    assert_eq!(offline.account_id, session.account_id);
    assert!(offline.dek.key().ct_eq(session.dek.key()));
    assert!(matches!(
        restarted
            .login("fixture", Password::new(password.to_vec()))
            .await,
        Err(AccountError::Deleted)
    ));
    server.await.unwrap();
}

fn fixture() -> Session {
    Session {
        account_id: Uuid::new_v4().to_string(),
        login: "fixture".into(),
        profile: Profile::P1,
        credential_version: 4,
        dek: Dek::generate(1).unwrap(),
        token: take_token(URL_SAFE_NO_PAD.encode([0x61; 32])).unwrap(),
    }
}
