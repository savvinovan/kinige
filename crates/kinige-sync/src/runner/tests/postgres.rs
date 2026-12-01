//! Two SQLite journals and the shipping HTTP client against the server router and a disposable Postgres database.

use super::*;
use crate::account::MemoryVault;
use crate::{AccountError, Accounts, save_recovery_pdf};
use kinige_crypto::secret::Password;
use kinige_domain::attachment::AttachmentState;
use kinige_domain::sync_ui::ConflictVersion;
use kinige_domain::{Language, MessageView, telegram::parse_export};
use kinige_server::testing::TestDb;
use kinige_server::{Config, ManualClock, router};
use kinige_store::MediaVariant;
use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

const LOGIN: &str = "synthetic-desktop";
const PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAAIAAAABCAIAAAB7QOjdAAAAD0lEQVR4nGPg0qgwSpkGAATfAdccYZJuAAAAAElFTkSuQmCC";

#[tokio::test]
#[ignore = "requires the disposable Postgres service in the server CI job"]
async fn desktop_journals_converge_against_postgres() {
    let db = TestDb::create().await.expect("a disposable database");
    let now = Now::system();
    let state = db
        .state(
            Arc::new(ManualClock::new(u64::try_from(now.ms).unwrap())),
            Config::default(),
        )
        .await
        .expect("server state");
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let http =
        SyncHttp::with_base(&format!("http://{}", listener.local_addr().unwrap()), false).unwrap();
    let server = tokio::spawn(async move {
        axum::serve(
            listener,
            router(state).into_make_service_with_connect_info::<SocketAddr>(),
        )
        .await
        .unwrap();
    });

    let root = tempfile::tempdir().unwrap();
    let left = journal(root.path().join("left"));
    let right = journal(root.path().join("right"));
    let note = left
        .send_message(INBOX_ID, "Existing left entry", &now)
        .unwrap();
    let other = right
        .send_message(INBOX_ID, "Existing right entry", &now)
        .unwrap();

    let primary = Accounts::new(http.clone(), Arc::new(MemoryVault::default()));
    primary
        .prepare_registration(LOGIN, password())
        .await
        .unwrap();
    assert!(matches!(
        primary.submit_registration().await,
        Err(AccountError::SaveRequired)
    ));
    let pdf = root.path().join("recovery.pdf");
    assert!(
        primary
            .save_registration_words(move |words| {
                save_recovery_pdf(
                    &pdf,
                    &kinige_crypto::secret::SecretBytes::new(words.as_bytes().to_vec()),
                )?;
                Ok(true)
            })
            .await
            .unwrap()
    );
    let first = primary.submit_registration().await.unwrap();
    let secondary = Accounts::new(http.clone(), Arc::new(MemoryVault::default()));
    let second = secondary.login(LOGIN, password()).await.unwrap();
    assert_eq!(first.account_id, second.account_id);
    let a = SyncRunner::new(http.clone(), left.clone(), first)
        .await
        .unwrap();
    let b = SyncRunner::new(http, right.clone(), second).await.unwrap();

    sync_to_head(&a).await;
    sync_to_head(&b).await;
    sync_to_head(&a).await;
    assert_eq!(entry(&left, &other.id).body_md, "Existing right entry");
    assert_eq!(entry(&right, &note.id).body_md, "Existing left entry");

    // The devices are disconnected while their existing Inbox entry is edited independently.
    left.edit_message(&note.id, "Left version", &now).unwrap();
    right.edit_message(&note.id, "Right version", &now).unwrap();
    left.set_message_reaction(&other.id, "👍", true, &now)
        .unwrap();
    let voice_bytes = b"\0\0\0\x20ftypM4A \0\0\0\0synthetic voice";
    let voice = left
        .send_voice(INBOX_ID, None, voice_bytes, 5000, &now)
        .unwrap();
    let png = base64::engine::general_purpose::STANDARD
        .decode(PNG)
        .unwrap();
    let photo_path = root.path().join("synthetic.png");
    std::fs::write(&photo_path, &png).unwrap();
    let tile = right.attach_path(INBOX_ID, &photo_path, &now).unwrap();
    let photo = right
        .send_entry(INBOX_ID, "Photo", None, &[tile.id], &now)
        .unwrap();
    import_twice(&left, &now);

    sync_to_head(&a).await;
    sync_to_head(&b).await;
    sync_to_head(&a).await;
    sync_to_head(&b).await;
    let winner = entry(&left, &note.id).body_md;
    assert_eq!(winner, entry(&right, &note.id).body_md);
    assert!(matches!(winner.as_str(), "Left version" | "Right version"));
    let loser = if winner == "Left version" {
        "Right version"
    } else {
        "Left version"
    };
    for store in [&left, &right] {
        let versions = store.list_sync_conflicts(&note.id, None).unwrap().versions;
        assert!(
            matches!(versions.as_slice(), [ConflictVersion::Text { markdown, .. }] if markdown == loser)
        );
        assert_eq!(entry(store, &other.id).reaction_live_count, 1);
        assert_eq!(
            store
                .list_messages(INBOX_ID, None, 20, &now)
                .unwrap()
                .messages
                .iter()
                .filter(|item| item.origin == "import_telegram")
                .count(),
            1
        );
    }

    let remote_voice = &entry(&right, &voice.id).attachments[0];
    assert_eq!(remote_voice.state, AttachmentState::Missing);
    b.download_attachment(&remote_voice.id).await.unwrap();
    assert_eq!(
        right.audio_for_waveform(&remote_voice.id).unwrap(),
        voice_bytes
    );
    let remote_photo = &entry(&left, &photo.id).attachments[0];
    assert_eq!(remote_photo.state, AttachmentState::Missing);
    assert_eq!(
        (remote_photo.width, remote_photo.height),
        (Some(2), Some(1))
    );
    a.download_attachment(&remote_photo.id).await.unwrap();
    assert_eq!(
        left.media(&remote_photo.id, MediaVariant::Full)
            .unwrap()
            .bytes,
        png
    );
    assert_eq!(
        entry(&left, &photo.id).attachments[0].state,
        AttachmentState::Local
    );

    secondary.log_out().await.unwrap();
    assert_eq!(b.cycle().await, Err(SyncError::Http(HttpError::Auth)));
    sync_to_head(&a).await;
    server.abort();
    assert!(server.await.unwrap_err().is_cancelled());
}

fn journal(dir: std::path::PathBuf) -> Store {
    let mut options = StoreOptions::new(dir.join("kinige.db"), None);
    options.start_maintenance = false;
    options.start_mirror = false;
    Store::open(options).unwrap()
}

fn entry(store: &Store, id: &str) -> MessageView {
    store
        .list_messages(INBOX_ID, None, 20, &Now::system())
        .unwrap()
        .messages
        .into_iter()
        .find(|entry| entry.id == id)
        .expect("entry arrived through the runner")
}

fn import_twice(store: &Store, now: &Now) {
    let export = Arc::new(
        parse_export(
            r#"{
        "type":"saved_messages", "id":1000001, "messages":[{
          "id":1, "type":"message", "date":"2019-03-08T12:00:00", "date_unixtime":"1552035600",
          "from":"Synthetic", "from_id":"user1000001", "text":"Synthetic Telegram entry"
        }]
    }"#,
        )
        .unwrap(),
    );
    let chats = export
        .chats
        .iter()
        .map(|chat| chat.id.clone())
        .collect::<Vec<_>>();
    for _ in 0..2 {
        store
            .import_telegram(
                export.clone(),
                chats.clone(),
                Language::En,
                now,
                |_| {},
                Arc::new(AtomicBool::new(false)),
            )
            .unwrap();
    }
}

async fn sync_to_head(runner: &SyncRunner) {
    for _ in 0..32 {
        if runner.cycle().await.expect("desktop sync cycle") == SyncCycle::Current {
            return;
        }
    }
    panic!("desktop journal did not reach the end of the queue");
}

fn password() -> Password {
    Password::new(b"Synthetic desktop integration password".to_vec())
}
