use super::*;

#[test]
fn independent_reactions_survive_a_restart_between_pull_pages() {
    let a = tempfile::tempdir().unwrap();
    let b = tempfile::tempdir().unwrap();
    let first = journal(a.path());
    let second = journal(b.path());
    let now = moscow(T0);
    let entry = first.send_message(INBOX_ID, "Shared", &now).unwrap();
    let item = |seq, bytes: Vec<u8>| {
        let op = open_operation(&bytes, &account(), &key(1)).unwrap();
        reported(seq, &op, bytes)
    };
    let latest = |store: &Store| store.sync_outbox(10).unwrap().pop().unwrap().envelope;
    let initial = latest(&first);
    for store in [&first, &second] {
        store
            .apply_sync_page(page(0, 1, vec![item(1, initial.clone())]), &now)
            .unwrap();
    }
    first
        .set_message_reaction(&entry.id, "❤️", true, &now)
        .unwrap();
    second
        .set_message_reaction(&entry.id, "🔥", true, &now)
        .unwrap();
    let mut partial = page(1, 2, vec![item(2, latest(&first))]);
    partial.head = 3;
    second.apply_sync_page(partial, &now).unwrap();
    assert_eq!(count_rows(b.path(), "sync_reaction_merge"), 1);
    assert_eq!(pending(&second).len(), 1);
    drop(second);
    let second = open_without_mirror(b.path());
    second.install_sync_key(ACCOUNT, key(1)).unwrap();
    let db = raw(b.path());
    db.execute_batch("CREATE TRIGGER pause_merge BEFORE INSERT ON change_outbox BEGIN SELECT RAISE(ABORT,'test'); END;").unwrap();
    assert!(second.apply_sync_page(page(2, 3, vec![]), &now).is_err());
    assert_eq!(cursor(b.path()).as_deref(), Some("2"));
    assert_eq!(count_rows(b.path(), "sync_reaction_merge"), 1);
    db.execute_batch("DROP TRIGGER pause_merge").unwrap();
    second.apply_sync_page(page(2, 3, vec![]), &now).unwrap();
    assert_eq!(count_rows(b.path(), "sync_reaction_merge"), 0);
    let merged = latest(&second);
    first
        .apply_sync_page(page(1, 3, vec![item(3, merged.clone())]), &now)
        .unwrap();
    second
        .apply_sync_page(page(3, 4, vec![item(4, merged)]), &now)
        .unwrap();
    for store in [&first, &second] {
        assert_eq!(
            store
                .list_messages(INBOX_ID, None, 10, &now)
                .unwrap()
                .messages[0]
                .reactions
                .len(),
            2
        );
        assert_eq!(pending(store).len(), 1);
    }
}
