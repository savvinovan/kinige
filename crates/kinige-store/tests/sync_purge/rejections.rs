use super::*;

#[test]
fn rejection_without_a_snapshot_keeps_the_record_and_attachment_in_quarantine() {
    let dir = tempfile::tempdir().unwrap();
    let store = bound(dir.path());
    let (entry, attachment) = photo(&store, dir.path());
    let now = moscow(T0 + MINUTE);
    let operation = store
        .sync_record_outbox(20)
        .unwrap()
        .into_iter()
        .find(|row| opened(row).header.id == entry)
        .unwrap();
    for _ in 0..2 {
        store
            .record_sync_purged_refusal(GENERATION, &operation.op_id, &now)
            .unwrap();
    }
    assert_eq!(count_rows(dir.path(), "message"), 0);
    assert_eq!(count_rows(dir.path(), "quarantine"), 2);
    assert_eq!(count_rows(dir.path(), "tombstone"), 2);
    assert!(store.sync_outbox(20).unwrap().is_empty());
    assert!(
        dir.path()
            .join("attachments")
            .join(format!("{attachment}.png"))
            .is_file()
    );
}

#[test]
fn pulling_a_restore_discards_the_stale_purge_and_keeps_the_children() {
    let first = tempfile::tempdir().unwrap();
    let second = tempfile::tempdir().unwrap();
    let store = bound(first.path());
    let peer = bound(second.path());
    let (entry, attachment) = photo(&store, first.path());
    let now = moscow(T0 + MINUTE);
    store.delete_message(&entry, &now).unwrap();
    let outbox = store.sync_outbox(20).unwrap();
    let head = outbox.len() as i64;
    let items = || {
        store
            .sync_outbox(20)
            .unwrap()
            .into_iter()
            .enumerate()
            .map(|(index, row)| item(index as i64 + 1, row))
            .collect()
    };
    peer.apply_sync_page(page(0, head, head, items()), &now)
        .unwrap();
    store
        .apply_sync_page(page(0, head, head, items()), &now)
        .unwrap();
    store.purge_message(&entry, &now).unwrap();
    assert_eq!(store.queue_sync_purges(GENERATION, &now).unwrap(), 1);
    assert_eq!(pending_purges(&store).len(), 1);
    peer.restore_message(&entry, &moscow(T0 + 2 * MINUTE))
        .unwrap();
    let restore = peer.sync_record_outbox(20).unwrap().pop().unwrap();
    store
        .apply_sync_page(
            page(head, head + 1, head + 1, vec![item(head + 1, restore)]),
            &now,
        )
        .unwrap();
    assert!(pending_purges(&store).is_empty());
    assert_eq!(count_rows(first.path(), "sync_purge_request"), 0);
    let visible = store.list_messages(INBOX_ID, None, 10, &now).unwrap();
    assert_eq!(visible.messages[0].attachments[0].id, attachment);
}
