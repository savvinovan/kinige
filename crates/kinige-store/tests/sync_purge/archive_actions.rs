use super::*;
use kinige_domain::sync_ui::QuarantineEntity;

fn quarantined_picture(
    store: &Store,
    path: &Path,
) -> (String, String, kinige_store::SyncBlob, String) {
    let (message, attachment) = photo(store, path);
    let blob = store.sync_blob(&attachment).unwrap();
    let key = blob_key(path, &attachment);
    let refused = store.sync_record_outbox(10).unwrap().pop().unwrap();
    store
        .record_sync_purged_refusal(GENERATION, &refused.op_id, &moscow(T0 + MINUTE))
        .unwrap();
    (message, attachment, blob, key)
}

fn blob_key(path: &Path, id: &str) -> String {
    raw(path)
        .query_row(
            "SELECT blob_key FROM attachment WHERE id = ?1",
            [id],
            |row| row.get(0),
        )
        .unwrap()
}

#[test]
fn a_found_entry_restores_as_a_new_record_and_new_verified_attachment() {
    let dir = tempfile::tempdir().unwrap();
    let store = bound(dir.path());
    let (old_id, old_attachment, old_blob, old_key) = quarantined_picture(&store, dir.path());
    let mut roots = store.list_sync_quarantine(None).unwrap();
    assert_eq!(roots.len(), 1);
    let root = roots.pop().unwrap();
    assert!(matches!(root.entity, QuarantineEntity::Message));
    assert_eq!(root.reason, "purged");
    assert_eq!(root.label.as_deref(), Some("A photo entry"));
    assert!(root.can_restore);
    assert!(
        store
            .list_sync_quarantine(Some(&root.cursor))
            .unwrap()
            .is_empty()
    );

    let now = moscow(T0 + 2 * MINUTE);
    let source = dir
        .path()
        .join("attachments")
        .join(format!("{old_attachment}.png"));
    let missing = source.with_extension("hidden");
    std::fs::rename(&source, &missing).unwrap();
    assert!(matches!(
        store.restore_sync_quarantine(&root.cursor.id, &now),
        Err(kinige_store::StoreError::AttachmentUnreadable)
    ));
    assert_eq!(count_rows(dir.path(), "message"), 0);
    assert_eq!(count_rows(dir.path(), "quarantine"), 2);
    assert!(store.sync_outbox(10).unwrap().is_empty());
    std::fs::rename(&missing, &source).unwrap();
    let contents = std::fs::read(&source).unwrap();

    let restored = store
        .restore_sync_quarantine(&root.cursor.id, &now)
        .unwrap();
    assert_ne!(restored, old_id);
    assert!(store.list_sync_quarantine(None).unwrap().is_empty());
    assert_eq!(count_rows(dir.path(), "message"), 1);
    let (id, file): (String, String) = raw(dir.path()).query_row(
        "SELECT a.id, l.file_name FROM attachment a JOIN attachment_local l ON l.attachment_id = a.id WHERE a.message_id = ?1",
        [&restored], |row| Ok((row.get(0)?, row.get(1)?)),
    ).unwrap();
    assert_ne!(id, old_attachment);
    let uploaded = store.sync_blob(&id).unwrap();
    assert_ne!(uploaded.remote_id, old_blob.remote_id);
    assert!(blob_key(dir.path(), &id) != old_key);
    assert_eq!(
        std::fs::read(dir.path().join("attachments").join(file)).unwrap(),
        contents
    );
    assert_eq!(store.sync_outbox(10).unwrap().len(), 2);
    assert!(
        store
            .restore_sync_quarantine(&root.cursor.id, &now)
            .is_err()
    );
}

#[test]
fn discarding_the_found_entry_removes_its_archive_family_but_leaves_live_entries() {
    let dir = tempfile::tempdir().unwrap();
    let store = bound(dir.path());
    quarantined_picture(&store, dir.path());
    let live = store
        .send_message(INBOX_ID, "A separate synthetic note", &moscow(T0 + MINUTE))
        .unwrap();
    let root = store.list_sync_quarantine(None).unwrap().pop().unwrap();
    store.discard_sync_quarantine(&root.cursor.id).unwrap();
    assert!(store.list_sync_quarantine(None).unwrap().is_empty());
    assert_eq!(count_rows(dir.path(), "quarantine"), 0);
    assert_eq!(count_rows(dir.path(), "message"), 1);
    assert_eq!(
        opened(&store.sync_record_outbox(10).unwrap().pop().unwrap())
            .header
            .id,
        live.id
    );
}
