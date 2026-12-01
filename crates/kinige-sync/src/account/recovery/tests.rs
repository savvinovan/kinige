use super::*;
use crate::account::tests::{MemoryVault, read_request, reply, reply_status};
use crate::{SecretVault, SyncHttp};
use std::sync::Arc;
use std::time::Duration;
use tokio::net::TcpListener;
use uuid::Uuid;

#[tokio::test]
async fn recovery_keeps_its_saved_words_when_restarted_before_and_after_sending() {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let endpoint = format!("http://{}", listener.local_addr().unwrap());
    let http = SyncHttp::with_base(&endpoint, false).unwrap();
    let vault = Arc::new(MemoryVault::default());
    let accounts = Accounts::new(http.clone(), vault.clone());
    let old = Words::generate().unwrap();
    let old_root = old.rc_root().unwrap();
    let old_proof = URL_SAFE_NO_PAD.encode(keys::rc_auth_key(&old_root).unwrap().as_bytes());
    let old_words = || SecretBytes::new(old.phrase().as_bytes().to_vec());
    let dek = Dek::generate(1).unwrap();
    let id = Uuid::new_v4();
    let account = AccountId::from_bytes(*id.as_bytes());
    let wrap = wrap_rc(&dek, &keys::rc_kek(&old_root).unwrap(), &account).unwrap();
    let fetch = serde_json::json!({
        "account_id":id.to_string(),
        "key_id":1,
        "profile":1,
        "wrap_rc":URL_SAFE_NO_PAD.encode(wrap),
    })
    .to_string();
    let new = b"synthetic new recovery password";

    let first_fetch = fetch.clone();
    let expected_proof = old_proof.clone();
    let initial_server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let request = read_request(&mut socket, "POST /v1/recovery/fetch HTTP/1.1\r\n").await;
        let request: serde_json::Value = serde_json::from_slice(&request).unwrap();
        assert!(request["rc_auth_key"] == expected_proof);
        assert_eq!(request["login"], "fixture");
        reply(&mut socket, &first_fetch).await;
        listener
    });
    let new_words = accounts
        .prepare_recovery(
            "fixture",
            old_words(),
            Password::new(new.to_vec()),
            Some(&id.to_string()),
        )
        .await
        .unwrap();
    let listener = initial_server.await.unwrap();
    let stored = vault.load(SecretSlot::PendingCredentials).unwrap().unwrap();
    for private in [
        old.phrase().as_bytes(),
        new_words.as_slice(),
        old_proof.as_bytes(),
        new,
    ] {
        assert!(
            !stored
                .as_slice()
                .windows(private.len())
                .any(|bytes| bytes == private)
        );
    }
    assert!(!accounts.save_recovery_words(|_| Ok(false)).await.unwrap());
    assert!(matches!(
        accounts.submit_recovery().await,
        Err(AccountError::SaveRequired)
    ));
    assert!(
        tokio::time::timeout(Duration::from_millis(30), listener.accept())
            .await
            .is_err()
    );

    let dir = tempfile::tempdir().unwrap();
    let kit = dir.path().join("recovery.pdf");
    let path = kit.clone();
    assert!(
        accounts
            .save_recovery_words(move |phrase| {
                crate::save_recovery_pdf(&path, &SecretBytes::new(phrase.as_bytes().to_vec()))?;
                Ok(true)
            })
            .await
            .unwrap()
    );
    assert!(kit.is_file());
    drop(accounts);

    let accounts = Accounts::new(http.clone(), vault.clone());
    assert!(matches!(
        accounts.submit_recovery().await,
        Err(AccountError::ReenterRecoveryWords)
    ));
    assert!(matches!(
        accounts.settle_recovery(Password::new(new.to_vec())).await,
        Err(AccountError::Pending)
    ));
    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        read_request(&mut socket, "POST /v1/recovery/fetch HTTP/1.1\r\n").await;
        reply(&mut socket, &fetch).await;
        let (mut socket, _) = listener.accept().await.unwrap();
        let request = read_request(&mut socket, "POST /v1/recovery HTTP/1.1\r\n").await;
        let request: serde_json::Value = serde_json::from_slice(&request).unwrap();
        assert!(request["old_rc_auth_key"] == old_proof);
        assert!(request["old_rc_auth_key"] != request["rc_auth_key"]);
        drop(socket);

        let salt = request["new"]["salt"].as_str().unwrap();
        let wrapping = request["new"]["wrap_pw"].as_str().unwrap();
        let verifier = request["new"]["auth_key"].as_str().unwrap();
        for valid in [false, true] {
            let (mut socket, _) = listener.accept().await.unwrap();
            read_request(&mut socket, "POST /v1/login/params HTTP/1.1\r\n").await;
            reply(
                &mut socket,
                &serde_json::json!({"salt":salt,"profile":1}).to_string(),
            )
            .await;
            let (mut socket, _) = listener.accept().await.unwrap();
            let login = read_request(&mut socket, "POST /v1/login HTTP/1.1\r\n").await;
            let login: serde_json::Value = serde_json::from_slice(&login).unwrap();
            assert_eq!(login["auth_key"] == verifier, valid);
            if valid {
                let receipt = serde_json::json!({
                    "account_id":id.to_string(),
                    "key_id":1,
                    "wrap_pw":wrapping,
                    "token":URL_SAFE_NO_PAD.encode([0x81; 32]),
                    "cred_version":4
                });
                reply(&mut socket, &receipt.to_string()).await;
            } else {
                reply_status(&mut socket, "401 Unauthorized", r#"{"error":"auth"}"#).await;
            }
        }
        request
    });
    accounts
        .reenter_old_recovery_words(old_words())
        .await
        .unwrap();
    assert!(matches!(
        accounts.submit_recovery().await,
        Err(AccountError::Http(HttpError::Offline))
    ));
    drop(accounts);
    let restarted = Accounts::new(http, vault.clone());
    assert!(matches!(
        restarted
            .settle_recovery(Password::new(b"synthetic typo".to_vec()))
            .await,
        Err(AccountError::Http(HttpError::Auth))
    ));
    assert!(
        vault
            .load(SecretSlot::PendingCredentials)
            .unwrap()
            .is_some()
    );
    let session = restarted
        .settle_recovery(Password::new(new.to_vec()))
        .await
        .unwrap();
    assert!(session.dek.key().ct_eq(dek.key()));
    assert_eq!(session.credential_version, 4);
    assert!(
        vault
            .load(SecretSlot::PendingCredentials)
            .unwrap()
            .is_none()
    );

    let request = server.await.unwrap();
    let (auth, kek) = recovery_proof(&new_words).unwrap();
    assert!(request["rc_auth_key"] == URL_SAFE_NO_PAD.encode(auth.as_bytes()));
    let after = unwrap_rc(
        &fixed::<WRAP_LEN>(request["wrap_rc"].as_str().unwrap()).unwrap(),
        &kek,
        &account,
        1,
    )
    .unwrap();
    assert!(after.key().ct_eq(dek.key()));
}

#[tokio::test]
async fn saved_unsent_recovery_can_be_discarded_while_sent_preserves_guard_and_replays_without_fetch()
 {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let endpoint = format!("http://{}", listener.local_addr().unwrap());
    let http = SyncHttp::with_base(&endpoint, false).unwrap();
    let vault = Arc::new(MemoryVault::default());
    let accounts = Accounts::new(http.clone(), vault.clone());
    let old = Words::generate().unwrap();
    let old_root = old.rc_root().unwrap();
    let old_words = || SecretBytes::new(old.phrase().as_bytes().to_vec());
    let dek = Dek::generate(1).unwrap();
    let id = Uuid::new_v4();
    let account = AccountId::from_bytes(*id.as_bytes());
    let wrap = wrap_rc(&dek, &keys::rc_kek(&old_root).unwrap(), &account).unwrap();
    let fetch = serde_json::json!({
        "account_id": id.to_string(),
        "key_id": 1,
        "profile": 1,
        "wrap_rc": URL_SAFE_NO_PAD.encode(wrap),
    })
    .to_string();

    let server = tokio::spawn(async move {
        // Two prepare_recovery calls (first is discarded after save, second is sent and rejected with 401).
        for _ in 0..2 {
            let (mut socket, _) = listener.accept().await.unwrap();
            read_request(&mut socket, "POST /v1/recovery/fetch HTTP/1.1\r\n").await;
            reply(&mut socket, &fetch).await;
        }
        // First submit drops connection -> RecoverSent.
        let (mut socket, _) = listener.accept().await.unwrap();
        read_request(&mut socket, "POST /v1/recovery HTTP/1.1\r\n").await;
        drop(socket);
        // Post-restart replay must go straight to POST /v1/recovery (NOT /v1/recovery/fetch!).
        let (mut socket, _) = listener.accept().await.unwrap();
        read_request(&mut socket, "POST /v1/recovery HTTP/1.1\r\n").await;
        reply_status(&mut socket, "401 Unauthorized", r#"{"error":"auth"}"#).await;
    });

    accounts
        .prepare_recovery(
            "fixture",
            old_words(),
            Password::new(b"synthetic pw 1".to_vec()),
            Some(&id.to_string()),
        )
        .await
        .unwrap();
    assert!(accounts.save_recovery_words(|_| Ok(true)).await.unwrap());
    // Saved-but-unsent recovery can be discarded cleanly.
    accounts.discard_unsent_recovery().await.unwrap();
    assert!(
        vault
            .load(SecretSlot::PendingCredentials)
            .unwrap()
            .is_none()
    );

    // Prepare, save, and transmit -> SENT flag set -> discard must be refused.
    accounts
        .prepare_recovery(
            "fixture",
            old_words(),
            Password::new(b"synthetic pw 2".to_vec()),
            Some(&id.to_string()),
        )
        .await
        .unwrap();
    assert!(accounts.save_recovery_words(|_| Ok(true)).await.unwrap());
    assert!(matches!(
        accounts.submit_recovery().await,
        Err(AccountError::Http(HttpError::Offline))
    ));
    drop(accounts);

    let restarted = Accounts::new(http, vault.clone());
    assert_eq!(
        restarted.discard_unsent_recovery().await,
        Err(AccountError::Pending),
        "already-sent recovery must preserve the discard guard"
    );
    // Re-entering old words on RecoverSent skips /v1/recovery/fetch and submits directly.
    restarted
        .reenter_old_recovery_words(old_words())
        .await
        .unwrap();
    // Definitive 401 Auth on POST /v1/recovery clears the pending record instead of bricking the device.
    assert!(matches!(
        restarted.submit_recovery().await,
        Err(AccountError::Http(HttpError::Auth))
    ));
    assert!(
        vault
            .load(SecretSlot::PendingCredentials)
            .unwrap()
            .is_none()
    );
    server.await.unwrap();
}
