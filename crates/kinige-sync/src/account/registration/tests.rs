use super::*;
use crate::{SecretVault, SyncHttp, Token, VaultError};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};

#[derive(Default)]
struct MemoryVault(Mutex<HashMap<SecretSlot, Vec<u8>>>);

impl SecretVault for MemoryVault {
    fn load(&self, slot: SecretSlot) -> Result<Option<SecretBytes>, VaultError> {
        Ok(self
            .0
            .lock()
            .unwrap()
            .get(&slot)
            .cloned()
            .map(SecretBytes::new))
    }

    fn replace(&self, slot: SecretSlot, bytes: &SecretBytes) -> Result<(), VaultError> {
        self.0
            .lock()
            .unwrap()
            .insert(slot, bytes.as_slice().to_vec());
        Ok(())
    }

    fn remove(&self, slot: SecretSlot) -> Result<(), VaultError> {
        self.0.lock().unwrap().remove(&slot);
        Ok(())
    }
}

#[tokio::test]
async fn restart_restores_a_saved_key_and_server_even_without_connectivity() {
    let vault = Arc::new(MemoryVault::default());
    let http = SyncHttp::new("https://kinige.example.invalid/sync/").unwrap();
    let session = Session {
        account_id: "a261e4bf-bae7-4845-bfe9-9eea4e4cd15a".into(),
        login: "fixture".into(),
        profile: Profile::P1,
        credential_version: 2,
        dek: Dek::new(1, DekKey::from_bytes([10; 32])).unwrap(),
        token: Token::from_base64(&URL_SAFE_NO_PAD.encode([6; 32])).unwrap(),
    };
    let accounts = Accounts::new(http, vault.clone());
    accounts.save_session(&session).await.unwrap();
    drop(accounts);
    let (restored_server, restored) = Accounts::resume(vault).await.unwrap().unwrap();
    assert_eq!(
        restored_server.endpoint(),
        "https://kinige.example.invalid/sync/"
    );
    assert!(restored.dek.key().ct_eq(session.dek.key()));
    assert_eq!(restored.credential_version, 2);
}

#[tokio::test]
async fn a_canceled_save_never_sends_and_a_lost_reply_retries_the_same_request_after_restart() {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let endpoint = format!("http://{}", listener.local_addr().unwrap());
    let vault = Arc::new(MemoryVault::default());
    let accounts = Accounts::new(
        SyncHttp::with_base(&endpoint, false).unwrap(),
        vault.clone(),
    );
    let password = b"synthetic password for registration test";
    let words = accounts
        .prepare_registration("  fake@example.test ", Password::new(password.to_vec()))
        .await
        .unwrap();
    let record = vault.load(SecretSlot::PendingCredentials).unwrap().unwrap();
    let prepared = decode(accounts.http.endpoint(), &record).unwrap();
    assert!(!prepared.saved);
    assert!(
        !record
            .as_slice()
            .windows(words.len())
            .any(|candidate| candidate == words.as_slice())
    );
    assert!(
        !record
            .as_slice()
            .windows(password.len())
            .any(|candidate| candidate == password)
    );
    assert!(
        !accounts
            .save_registration_words(|_| Ok(false))
            .await
            .unwrap()
    );
    assert!(matches!(
        accounts.submit_registration().await,
        Err(AccountError::SaveRequired)
    ));
    assert!(
        tokio::time::timeout(Duration::from_millis(30), listener.accept())
            .await
            .is_err()
    );

    let proof = tempfile::tempdir().unwrap();
    let invalid = proof.path().join("missing").join("synthetic.pdf");
    assert!(matches!(
        accounts
            .save_registration_words(move |phrase| {
                crate::save_recovery_pdf(&invalid, &SecretBytes::new(phrase.as_bytes().to_vec()))?;
                Ok(true)
            })
            .await,
        Err(AccountError::RecoverySave)
    ));
    assert!(matches!(
        accounts.submit_registration().await,
        Err(AccountError::SaveRequired)
    ));

    let path = proof.path().join("synthetic-recovery-kit.pdf");
    let to_save = path.clone();
    assert!(
        accounts
            .save_registration_words(move |phrase| {
                crate::save_recovery_pdf(&to_save, &SecretBytes::new(phrase.as_bytes().to_vec()))?;
                Ok(true)
            })
            .await
            .unwrap()
    );
    let pdf = std::fs::read_to_string(&path).unwrap();
    for (index, word) in std::str::from_utf8(words.as_slice())
        .unwrap()
        .split_ascii_whitespace()
        .enumerate()
    {
        assert!(pdf.contains(&format!("({}. {word}) Tj", index + 1)));
    }

    let replies = tokio::spawn(async move {
        let (mut first, _) = listener.accept().await.unwrap();
        let request = read_request(&mut first, "POST /v1/register HTTP/1.1\r\n").await;
        drop(first);
        let (mut second, _) = listener.accept().await.unwrap();
        let retried = read_request(&mut second, "POST /v1/register HTTP/1.1\r\n").await;
        assert!(
            request == retried,
            "a retry must send the original prepared request"
        );
        let response = serde_json::json!({"token": URL_SAFE_NO_PAD.encode([0x12; 32])}).to_string();
        reply(&mut second, &response).await;
    });

    assert!(matches!(
        accounts.submit_registration().await,
        Err(AccountError::Http(HttpError::Offline))
    ));
    drop(accounts);
    let restarted = Accounts::new(
        SyncHttp::with_base(&endpoint, false).unwrap(),
        vault.clone(),
    );
    let session = restarted.submit_registration().await.unwrap();
    replies.await.unwrap();
    assert_eq!(session.login, "fake@example.test");
    assert!(session.dek.key().ct_eq(&prepared.key));
    assert!(
        vault
            .load(SecretSlot::PendingCredentials)
            .unwrap()
            .is_none()
    );
    assert!(
        restarted
            .current_session()
            .await
            .unwrap()
            .unwrap()
            .dek
            .key()
            .ct_eq(&prepared.key)
    );
}

#[tokio::test]
async fn a_definite_login_clash_changes_the_login_and_preserves_the_keys() {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let endpoint = format!("http://{}", listener.local_addr().unwrap());
    let vault = Arc::new(MemoryVault::default());
    let accounts = Accounts::new(SyncHttp::with_base(&endpoint, false).unwrap(), vault);
    let words = accounts
        .prepare_registration(
            "taken@example.test",
            Password::new(b"synthetic password".to_vec()),
        )
        .await
        .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("synthetic-recovery-kit.txt");
    let save = path.clone();
    accounts
        .save_registration_words(move |phrase| {
            std::fs::write(save, phrase).map_err(|_| AccountError::Worker)?;
            Ok(true)
        })
        .await
        .unwrap();
    assert_eq!(
        accounts
            .rename_prepared_registration("new@example.test")
            .await,
        Err(AccountError::Pending)
    );
    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let first = read_request(&mut socket, "POST /v1/register HTTP/1.1\r\n").await;
        reply_status(&mut socket, "409 Conflict", r#"{"error":"login_taken"}"#).await;
        drop(socket);
        let (mut socket, _) = listener.accept().await.unwrap();
        let second = read_request(&mut socket, "POST /v1/register HTTP/1.1\r\n").await;
        let mut first: serde_json::Value = serde_json::from_slice(&first).unwrap();
        let mut second: serde_json::Value = serde_json::from_slice(&second).unwrap();
        assert_eq!(
            first.as_object_mut().unwrap().remove("login").unwrap(),
            "taken@example.test"
        );
        assert_eq!(
            second.as_object_mut().unwrap().remove("login").unwrap(),
            "new@example.test"
        );
        assert!(
            first == second,
            "the server sees the same account id and credential package"
        );
        reply(
            &mut socket,
            &serde_json::json!({"token": URL_SAFE_NO_PAD.encode([0x19;32])}).to_string(),
        )
        .await;
    });
    assert!(matches!(
        accounts.submit_registration().await,
        Err(AccountError::Http(HttpError::Rejected(
            Rejection::LoginTaken
        )))
    ));
    accounts
        .rename_prepared_registration("new@example.test")
        .await
        .unwrap();
    assert_eq!(
        accounts.submit_registration().await.unwrap().login,
        "new@example.test"
    );
    assert!(std::fs::read(path).unwrap() == words.as_slice());
    server.await.unwrap();
}

#[tokio::test]
async fn login_unwraps_and_persists_the_accounts_key() {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let endpoint = format!("http://{}", listener.local_addr().unwrap());
    let vault = Arc::new(MemoryVault::default());
    let accounts = Accounts::new(SyncHttp::with_base(&endpoint, false).unwrap(), vault);
    let password = b"synthetic login password";
    let account = Uuid::new_v4();
    let dek = Dek::generate(1).unwrap();
    let salt = [0x75; 16];
    let root = keys::derive_pw_root(&Password::new(password.to_vec()), &salt, Profile::P1).unwrap();
    let auth = keys::pw_auth_key(&root).unwrap();
    let wrapped = wrap_pw(
        &dek,
        &keys::pw_kek(&root).unwrap(),
        &AccountId::from_bytes(*account.as_bytes()),
        &salt,
        Profile::P1,
    )
    .unwrap();
    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        read_request(&mut socket, "POST /v1/login/params HTTP/1.1\r\n").await;
        let params =
            serde_json::json!({"profile": 1, "salt": URL_SAFE_NO_PAD.encode(salt)}).to_string();
        reply(&mut socket, &params).await;
        drop(socket);
        let (mut socket, _) = listener.accept().await.unwrap();
        let request = read_request(&mut socket, "POST /v1/login HTTP/1.1\r\n").await;
        let request: serde_json::Value = serde_json::from_slice(&request).unwrap();
        assert!(request["auth_key"] == URL_SAFE_NO_PAD.encode(auth.as_bytes()));
        let response = serde_json::json!({"account_id": account.to_string(), "key_id": 1, "cred_version": 7,
            "wrap_pw": URL_SAFE_NO_PAD.encode(wrapped), "token": URL_SAFE_NO_PAD.encode([0x13; 32])}).to_string();
        reply(&mut socket, &response).await;
    });
    let session = accounts
        .login("fake@example.test", Password::new(password.to_vec()))
        .await
        .unwrap();
    assert!(session.dek.key().ct_eq(dek.key()));
    assert_eq!(
        accounts
            .current_session()
            .await
            .unwrap()
            .unwrap()
            .credential_version,
        7
    );
    server.await.unwrap();
}

#[tokio::test]
async fn a_lower_profile_is_refused_before_sending_the_password_proof() {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let endpoint = format!("http://{}", listener.local_addr().unwrap());
    let vault = Arc::new(MemoryVault::default());
    let accounts = Accounts::new(SyncHttp::with_base(&endpoint, false).unwrap(), vault);
    accounts
        .save_session(&Session {
            account_id: Uuid::new_v4().to_string(),
            login: "fake@example.test".into(),
            profile: Profile::P2,
            credential_version: 1,
            dek: Dek::generate(1).unwrap(),
            token: Token::from_base64(&URL_SAFE_NO_PAD.encode([0x43; 32])).unwrap(),
        })
        .await
        .unwrap();
    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        read_request(&mut socket, "POST /v1/login/params HTTP/1.1\r\n").await;
        let response =
            serde_json::json!({"profile": 1, "salt": URL_SAFE_NO_PAD.encode([0x43; 16])})
                .to_string();
        reply(&mut socket, &response).await;
        assert!(
            tokio::time::timeout(Duration::from_millis(50), listener.accept())
                .await
                .is_err()
        );
    });
    let attempt = accounts
        .login("fake@example.test", Password::new(b"synthetic".to_vec()))
        .await;
    assert!(matches!(
        attempt,
        Err(AccountError::Crypto(kinige_crypto::CryptoError::Profile(
            kinige_crypto::ProfileError::LowerThanSeen { sent: 1, seen: 2 }
        )))
    ));
    server.await.unwrap();
}

async fn read_request(conn: &mut TcpStream, expected: &str) -> Vec<u8> {
    let mut read = BufReader::new(conn);
    let mut line = String::new();
    read.read_line(&mut line).await.unwrap();
    assert_eq!(line, expected);
    let mut length = None;
    loop {
        line.clear();
        assert_ne!(read.read_line(&mut line).await.unwrap(), 0);
        if line == "\r\n" {
            break;
        }
        if let Some(value) = line.strip_prefix("content-length: ") {
            length = Some(value.trim().parse::<usize>().unwrap());
        }
    }
    let mut body = vec![0; length.unwrap()];
    read.read_exact(&mut body).await.unwrap();
    body
}

async fn reply(conn: &mut TcpStream, body: &str) {
    reply_status(conn, "200 OK", body).await;
}

async fn reply_status(conn: &mut TcpStream, status: &str, body: &str) {
    let header = format!(
        "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    conn.write_all(header.as_bytes()).await.unwrap();
    conn.write_all(body.as_bytes()).await.unwrap();
}
