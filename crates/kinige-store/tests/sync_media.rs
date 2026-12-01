//! The media protocol independently checks the stored bytes and the kind and MIME supplied by sync.

#![cfg(test)]

mod common;

use common::attach::{jpeg, write};
use common::voice::{CLIP_MS, m4a};
use common::*;
use kinige_crypto::blob::seal_blob;
use kinige_crypto::envelope::peek;
use kinige_crypto::header::Header;
use kinige_crypto::secret::{BlobKey, DekKey};
use kinige_crypto::{AccountId, Dek, open_operation, seal_operation};
use kinige_domain::attachment::{AttachmentState, WAVEFORM_PEAKS};
use kinige_domain::groups::INBOX_ID;
use kinige_store::{BindingStage, MediaVariant, PullPage, PulledEnvelope, Store, StoreError};
use std::path::Path;

#[test]
fn a_claimed_image_type_must_match_the_file_even_with_a_cached_thumbnail() {
    let dir = tempfile::tempdir().unwrap();
    let store = open_without_mirror(dir.path());
    let bytes = jpeg(64, 64);
    let id = sent_image(&store, dir.path(), &bytes);
    assert_eq!(store.media(&id, MediaVariant::Full).unwrap().bytes, bytes);
    assert_eq!(
        store.media(&id, MediaVariant::Thumb).unwrap().content_type,
        "image/jpeg"
    );
    assert!(
        dir.path()
            .join("thumbs")
            .join(format!("{id}.jpg"))
            .is_file()
    );

    let conn = raw(dir.path());
    conn.execute(
        "UPDATE attachment SET mime = 'image/png' WHERE id = ?1",
        [&id],
    )
    .unwrap();
    assert_hidden(&store, &id);
    conn.execute(
        "UPDATE attachment SET kind = 'file', mime = 'image/jpeg' WHERE id = ?1",
        [&id],
    )
    .unwrap();
    assert_hidden(&store, &id);
    conn.execute("UPDATE attachment SET kind = 'image' WHERE id = ?1", [&id])
        .unwrap();
    let fake = vec![b'x'; bytes.len()];
    std::fs::write(
        dir.path().join("attachments").join(format!("{id}.jpg")),
        fake,
    )
    .unwrap();
    assert_hidden(&store, &id);
}

#[test]
fn a_sealed_spool_survives_restart_and_downloads_only_appear_after_verification() {
    let one = tempfile::tempdir().unwrap();
    let two = tempfile::tempdir().unwrap();
    let account = "a261e4bf-bae7-4845-bfe9-9eea4e4cd15a";
    let now = moscow(T0);
    let source = open_without_mirror(one.path());
    let receiver = open_without_mirror(two.path());
    for store in [&source, &receiver] {
        store
            .bind_sync_for_test(
                account,
                Dek::new(1, DekKey::from_bytes([4; 32])).unwrap(),
                9,
            )
            .unwrap();
    }
    let bytes = jpeg(64, 64);
    let id = sent_image(&source, one.path(), &bytes);
    let items = source
        .sync_outbox(20)
        .unwrap()
        .into_iter()
        .enumerate()
        .map(|(index, row)| {
            let metadata = Header::parse(peek(&row.envelope).unwrap().header).unwrap();
            PulledEnvelope {
                seq: index as i64 + 1,
                entity: metadata.entity,
                id: metadata.id,
                op: row.op_id,
                envelope: row.envelope,
            }
        })
        .collect::<Vec<_>>();
    let head = items.len() as i64;
    receiver
        .apply_sync_page(
            PullPage {
                generation: 9,
                after: 0,
                next: head,
                head,
                epoch: 0,
                items,
            },
            &now,
        )
        .unwrap();
    assert_hidden(&receiver, &id);
    assert_eq!(
        receiver.next_sync_download("").unwrap().as_deref(),
        Some(id.as_str())
    );
    assert!(receiver.next_sync_download(&id).unwrap().is_none());
    let view = receiver
        .list_messages(INBOX_ID, None, 20, &now)
        .unwrap()
        .messages
        .remove(0);
    assert_eq!(view.attachments[0].state, AttachmentState::Missing);

    let remote = source.sync_blob(&id).unwrap();
    let (spool, reused) = source.prepare_sync_blob_upload(&remote).unwrap();
    assert!(!reused);
    let ciphertext = std::fs::read(&spool).unwrap();
    assert_eq!(ciphertext.len() as u64, remote.ciphertext_size);
    drop(source);
    let source = open_without_mirror(one.path());
    assert_eq!(
        source.prepare_sync_blob_upload(&remote).unwrap(),
        (spool.clone(), true)
    );
    assert_eq!(std::fs::read(spool).unwrap(), ciphertext);
    assert_eq!(remote, receiver.sync_blob(&id).unwrap());
    let mut tampered = ciphertext.clone();
    tampered[0] ^= 1;
    assert!(matches!(
        receiver.install_sync_blob(&remote, tampered.as_slice()),
        Err(StoreError::AttachmentUnreadable)
    ));
    assert_hidden(&receiver, &id);
    receiver
        .install_sync_blob(&remote, ciphertext.as_slice())
        .unwrap();
    assert!(receiver.next_sync_download("").unwrap().is_none());
    assert_eq!(
        receiver.media(&id, MediaVariant::Full).unwrap().bytes,
        bytes
    );
    assert_eq!(
        receiver
            .media(&id, MediaVariant::Thumb)
            .unwrap()
            .content_type,
        "image/jpeg"
    );
}

#[test]
fn the_waveform_changes_only_with_the_verified_replacement_transaction() {
    let dir = tempfile::tempdir().unwrap();
    let store = open_without_mirror(dir.path());
    let now = moscow(T0);
    let bytes = m4a(512);
    let peaks = [6; WAVEFORM_PEAKS];
    let id = store
        .send_voice_with_waveform(INBOX_ID, None, &bytes, CLIP_MS, Some(&peaks), &now)
        .unwrap()
        .attachments
        .remove(0)
        .id;
    let conn = raw(dir.path());
    let remote = store.sync_blob(&id).unwrap();
    let key: String = conn
        .query_row(
            "SELECT blob_key FROM attachment WHERE id = ?1",
            [&id],
            |r| r.get(0),
        )
        .unwrap();
    let key = BlobKey::from_lower_hex(key.as_bytes()).unwrap();
    let mut wrong = bytes.clone();
    wrong[300] ^= 1;
    let wrong = seal_blob(&wrong, &key).unwrap();
    assert!(matches!(
        store.install_sync_blob(&remote, wrong.as_slice()),
        Err(StoreError::AttachmentUnreadable)
    ));
    let read_local = || {
        conn.query_row(
            "SELECT file_name, waveform FROM attachment_local WHERE attachment_id = ?1",
            [&id],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, Option<Vec<u8>>>(1)?)),
        )
        .unwrap()
    };
    let before = read_local();
    assert_eq!(before.1, Some(peaks.to_vec()));
    let valid = seal_blob(&bytes, &key).unwrap();
    conn.execute_batch("CREATE TRIGGER interrupted_install BEFORE UPDATE ON attachment_local BEGIN SELECT RAISE(ABORT, 'test'); END;").unwrap();
    assert!(store.install_sync_blob(&remote, valid.as_slice()).is_err());
    assert_eq!(read_local(), before);
    conn.execute("DROP TRIGGER interrupted_install", [])
        .unwrap();
    store.install_sync_blob(&remote, valid.as_slice()).unwrap();
    let after = read_local();
    assert_ne!(after.0, before.0);
    assert_eq!(after.1, None);
    assert_eq!(
        std::fs::read(dir.path().join("attachments").join(after.0)).unwrap(),
        bytes
    );
}

fn sent_image(store: &Store, folder: &Path, bytes: &[u8]) -> String {
    let path = write(folder, "image.jpg", bytes);
    let now = moscow(T0);
    let draft = store.attach_path(INBOX_ID, &path, &now).unwrap();
    store
        .send_entry(INBOX_ID, "", None, &[draft.id], &now)
        .unwrap()
        .attachments
        .remove(0)
        .id
}

fn assert_hidden(store: &Store, id: &str) {
    for variant in [MediaVariant::Full, MediaVariant::Thumb] {
        assert!(store.media(id, variant).is_none(), "{variant:?}");
    }
}

#[test]
fn after_a_server_restore_a_missing_blob_is_queued_under_a_new_key_and_id() {
    let dir = tempfile::tempdir().unwrap();
    let store = open_without_mirror(dir.path());
    let account = "a261e4bf-bae7-4845-bfe9-9eea4e4cd15a";
    let dek = Dek::new(1, DekKey::from_bytes([4; 32])).unwrap();
    let account_id = AccountId::parse(account).unwrap();
    store.bind_sync_for_test(account, dek.clone(), 9).unwrap();
    let image = jpeg(64, 64);
    let id = sent_image(&store, dir.path(), &image);
    let old = store.sync_blob(&id).unwrap();
    let old_key: String = raw(dir.path())
        .query_row(
            "SELECT blob_key FROM attachment WHERE id = ?1",
            [&id],
            |r| r.get(0),
        )
        .unwrap();
    let outbox = store.sync_file_outbox(1).unwrap().pop().unwrap();
    store.record_sync_ack(9, &outbox.op_id, 2).unwrap();
    let before = store.sync_position().unwrap().unwrap();
    store
        .restart_sync_pull(before, 10, 0, false, vec![(9, 0), (10, T0)])
        .unwrap();
    let now = moscow(T0 + MINUTE);
    let pulling = store.sync_position().unwrap().unwrap();
    assert!(store.next_sync_blob_probe(pulling).unwrap().is_none());
    store
        .apply_sync_page(
            PullPage {
                generation: 10,
                after: 0,
                next: 0,
                head: 0,
                epoch: 0,
                items: Vec::new(),
            },
            &now,
        )
        .unwrap();
    for _ in 0..4 {
        store.queue_binding_batch(100, &now).unwrap();
    }
    let after = store.sync_position().unwrap().unwrap();
    assert_eq!(after.binding, BindingStage::Complete);
    assert_eq!(
        store.next_sync_blob_probe(after).unwrap(),
        Some(old.clone())
    );
    store
        .record_sync_blob_probe(before, &old, true, &now)
        .unwrap();
    assert_eq!(
        store.sync_blob(&id).unwrap(),
        old,
        "a result from the previous generation did not update it"
    );
    store
        .record_sync_blob_probe(after, &old, true, &now)
        .unwrap();
    let next = store.sync_blob(&id).unwrap();
    assert_ne!(old.remote_id, next.remote_id);
    assert_eq!(old.ciphertext_size, next.ciphertext_size);
    let current = store.sync_file_outbox(2).unwrap();
    assert_eq!(current.len(), 1);
    let new = open_operation(&current[0].envelope, &account_id, &dek).unwrap();
    let core: serde_json::Value = serde_json::from_str(&new.groups["core"]).unwrap();
    assert_eq!(core["remote_blob_id"], next.remote_id.to_string());
    assert!(core["blob_key"] != old_key);
    assert!(store.next_sync_blob_probe(after).unwrap().is_none());
    assert_eq!(store.media(&id, MediaVariant::Full).unwrap().bytes, image);
    assert!(store.next_retired_sync_blob(after).unwrap().is_none());
    store.record_sync_ack(10, &current[0].op_id, 1).unwrap();
    assert_eq!(
        store.next_retired_sync_blob(after).unwrap(),
        Some(old.remote_id)
    );
    store.record_retired_sync_blob(9, old.remote_id).unwrap();
    assert_eq!(
        store.next_retired_sync_blob(after).unwrap(),
        Some(old.remote_id)
    );
    store.record_retired_sync_blob(10, old.remote_id).unwrap();
    assert!(store.next_retired_sync_blob(after).unwrap().is_none());

    store
        .set_attachment_details(
            &id,
            &kinige_domain::attachment::AttachmentDetailsChanges {
                name: None,
                description: Some(Some("A local synthetic description".to_string())),
                spoiler: None,
            },
            &now,
        )
        .unwrap();
    let losing = store.sync_file_outbox(1).unwrap().pop().unwrap();
    let mut winner = new;
    let winner_id = uuid::Uuid::now_v7();
    let mut winner_core = core;
    winner_core["remote_blob_id"] = serde_json::json!(winner_id.to_string());
    winner_core["blob_key"] = serde_json::json!("52".repeat(32));
    let stamp = winner.header.groups.get_mut("core").unwrap();
    let (clock, _) = kinige_domain::hlc::parse(&stamp.h).unwrap();
    stamp.h = clock
        .tick(clock.l)
        .unwrap()
        .format(&uuid::Uuid::new_v4().to_string());
    winner.header.op = uuid::Uuid::new_v4().to_string();
    winner.groups.insert(
        "core".to_string(),
        kinige_domain::jcs::canonical_string(&winner_core).unwrap(),
    );
    let sealed = seal_operation(&account_id, &dek, &winner).unwrap();
    store
        .apply_sync_page(
            PullPage {
                generation: 10,
                after: 0,
                next: 2,
                head: 2,
                epoch: 0,
                items: vec![PulledEnvelope {
                    seq: 2,
                    entity: "attachment".into(),
                    id: id.clone(),
                    op: winner.header.op,
                    envelope: sealed,
                }],
            },
            &now,
        )
        .unwrap();
    assert_eq!(store.sync_blob(&id).unwrap().remote_id, winner_id);
    let merged = store.sync_file_outbox(1).unwrap().pop().unwrap();
    assert_ne!(merged.op_id, losing.op_id);
    let merged = open_operation(&merged.envelope, &account_id, &dek).unwrap();
    assert!(merged.groups["core"].contains(&winner_id.to_string()));
    assert!(merged.groups["description"].contains("A local synthetic description"));
    let position = store.sync_position().unwrap().unwrap();
    assert_eq!(
        store.next_retired_sync_blob(position).unwrap(),
        Some(old.remote_id)
    );
    store.record_retired_sync_blob(10, old.remote_id).unwrap();
    drop(store);
    let store = open_without_mirror(dir.path());
    assert_eq!(
        store.next_retired_sync_blob(position).unwrap(),
        Some(next.remote_id)
    );
    store.record_retired_sync_blob(10, next.remote_id).unwrap();
    assert!(store.next_retired_sync_blob(position).unwrap().is_none());
}
