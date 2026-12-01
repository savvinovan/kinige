//! Regression tests for damaged SQLite cells (KINIG-168) and deleted `search_fts_config` healing (KINIG-23).
//!
//! No writer produces a BLOB in a TEXT/INTEGER column, but local damage or manual edits can. A single damaged attachment or
//! reaction row must never fail the whole chat page with `StoreReadFailed`: required-column damage skips that one row while
//! siblings remain intact, optional-column damage degrades to `None`, and `spoiler` fails closed.

#![cfg(test)]

mod common;

use common::*;
use kinige_domain::SearchFilters;
use kinige_domain::attachment::AttachmentKind;
use kinige_domain::groups::INBOX_ID;
use kinige_store::Store;

/// Valid 1x1 PNG so `attach_path` accepts it as an image.
fn tiny_png() -> Vec<u8> {
    let mut bytes = Vec::new();
    let img = image::RgbaImage::from_pixel(1, 1, image::Rgba([10, 20, 30, 255]));
    img.write_to(
        &mut std::io::Cursor::new(&mut bytes),
        image::ImageFormat::Png,
    )
    .unwrap();
    bytes
}

fn send_with_two_photos(dir: &std::path::Path, store: &Store) -> (String, String, String) {
    let p1 = dir.join("one.png");
    let p2 = dir.join("two.png");
    std::fs::write(&p1, tiny_png()).unwrap();
    std::fs::write(&p2, tiny_png()).unwrap();
    let d1 = store.attach_path(INBOX_ID, &p1, &moscow(T0)).unwrap();
    let d2 = store
        .attach_path(INBOX_ID, &p2, &moscow(T0 + 1000))
        .unwrap();
    let msg = store
        .send_entry(
            INBOX_ID,
            "entry with photos",
            None,
            &[d1.id.clone(), d2.id.clone()],
            &moscow(T0 + 2000),
        )
        .unwrap();
    assert_eq!(msg.attachments.len(), 2);
    (msg.id, d1.id, d2.id)
}

#[test]
fn blob_in_required_attachment_column_skips_only_that_attachment_and_page_opens() {
    for col in ["kind", "filename", "mime", "byte_size", "sort_index"] {
        let dir = tempfile::tempdir().unwrap();
        let store = open_without_mirror(dir.path());
        let (_msg_id, bad_att, good_att) = send_with_two_photos(dir.path(), &store);

        raw(dir.path())
            .execute(
                &format!("UPDATE attachment SET {col} = X'DEADBEEF' WHERE id = ?1"),
                [&bad_att],
            )
            .unwrap();

        let page = store
            .list_messages(INBOX_ID, None, 20, &moscow(T0 + 3000))
            .unwrap();
        assert_eq!(page.messages.len(), 1, "chat page opens with blob in {col}");
        let atts = &page.messages[0].attachments;
        assert_eq!(atts.len(), 1, "damaged attachment skipped for {col}");
        assert_eq!(atts[0].id, good_att, "healthy sibling preserved for {col}");
    }
}

#[test]
fn blob_in_optional_attachment_column_degrades_field_and_spoiler_fails_closed() {
    let dir = tempfile::tempdir().unwrap();
    let store = open_without_mirror(dir.path());
    let (msg_id, att_id, _) = send_with_two_photos(dir.path(), &store);

    raw(dir.path())
        .execute(
            "UPDATE attachment SET display_name = X'AA', description = X'BB', width = X'CC', \
             height = X'DD', duration_ms = X'EE', sticker = X'FF', sticker_emoji = X'11', \
             spoiler = X'22' WHERE id = ?1",
            [&att_id],
        )
        .unwrap();
    let conn = raw(dir.path());
    conn.execute_batch("PRAGMA ignore_check_constraints = ON;")
        .unwrap();
    conn.execute(
        "UPDATE attachment_local SET state = X'33' WHERE attachment_id = ?1",
        [&att_id],
    )
    .unwrap();

    let page = store
        .list_messages(INBOX_ID, None, 20, &moscow(T0 + 3000))
        .unwrap();
    assert_eq!(page.messages.len(), 1);
    let att = page.messages[0]
        .attachments
        .iter()
        .find(|a| a.id == att_id)
        .expect("attachment still opens when only optional columns are blobs");
    assert_eq!(att.kind, AttachmentKind::Image);
    assert_eq!(att.name, att.filename, "display_name degrades to filename");
    assert_eq!(att.description, None);
    assert_eq!(att.width, None);
    assert_eq!(att.height, None);
    assert_eq!(att.duration_ms, None);
    assert!(
        !att.sticker,
        "damaged sticker cell does not masquerade as sticker"
    );
    assert_eq!(att.sticker_emoji, None);
    assert!(att.spoiler, "damaged spoiler cell on image fails closed");
    assert_eq!(
        att.state,
        kinige_domain::attachment::AttachmentState::Missing
    );

    // Editing the entry also reindexes attachments without failing on BLOB display_name/description.
    store
        .edit_message(&msg_id, "updated text", &moscow(T0 + 5000))
        .unwrap();
}

#[test]
fn blob_in_reaction_and_reaction_keys_columns_never_fails_chat_page_or_mirror() {
    for col in ["key", "emoji", "put_at", "put_tz"] {
        let dir = tempfile::tempdir().unwrap();
        let store = open(dir.path());
        let msg = store
            .send_message(INBOX_ID, "reacted", &moscow(T0))
            .unwrap();
        store
            .set_message_reaction(&msg.id, "🔥", true, &moscow(T0 + 1000))
            .unwrap();
        store
            .set_message_reaction(&msg.id, "🎉", true, &moscow(T0 + 2000))
            .unwrap();

        raw(dir.path())
            .execute(
                &format!("UPDATE message_reaction SET {col} = X'CAFEBABE' WHERE emoji = '🔥'"),
                [],
            )
            .unwrap();

        let page = store
            .list_messages(INBOX_ID, None, 20, &moscow(T0 + 2500))
            .unwrap();
        assert_eq!(
            page.messages.len(),
            1,
            "chat page opens with blob in reaction.{col}"
        );
        assert_eq!(
            page.messages[0].reactions.len(),
            1,
            "damaged reaction skipped for {col}"
        );
        assert_eq!(page.messages[0].reactions[0].emoji, "🎉");

        // Trigger Markdown copy flush to verify day_reactions also skips the damaged row cleanly.
        store
            .edit_message(&msg.id, "reacted edited", &moscow(T0 + 3000))
            .unwrap();
        let mirror = mirror_dir(dir.path());
        wait_until("mirror writes day with healthy reaction", || {
            mirror.join("Inbox").exists()
        });
    }

    // Also test BLOBs in `message_reaction_keys` columns.
    let dir = tempfile::tempdir().unwrap();
    let store = open_without_mirror(dir.path());
    let msg = store.send_message(INBOX_ID, "keys", &moscow(T0)).unwrap();
    store
        .set_message_reaction(&msg.id, "🎉", true, &moscow(T0 + 1000))
        .unwrap();
    raw(dir.path())
        .execute(
            "UPDATE message_reaction_keys SET keys = X'0102', item_count = X'03', live_count = X'04' WHERE message_id = ?1",
            [&msg.id],
        )
        .unwrap();
    let page = store
        .list_messages(INBOX_ID, None, 20, &moscow(T0 + 2000))
        .unwrap();
    assert_eq!(page.messages.len(), 1);
    assert!(page.messages[0].reaction_keys_had.is_empty());
    assert_eq!(page.messages[0].reaction_key_count, 0);
    assert_eq!(page.messages[0].reaction_live_count, 0);
    assert_eq!(page.messages[0].reactions.len(), 1);
}

#[test]
fn blob_in_reply_target_attachment_never_fails_chat_page() {
    let dir = tempfile::tempdir().unwrap();
    let store = open_without_mirror(dir.path());
    let (parent_id, att_id, _) = send_with_two_photos(dir.path(), &store);
    let reply = store
        .send_reply(INBOX_ID, "reply text", Some(&parent_id), &moscow(T0 + 5000))
        .unwrap();
    assert!(reply.reply_to.is_some());

    raw(dir.path())
        .execute(
            "UPDATE attachment SET display_name = X'AA', filename = X'BB', kind = X'CC', \
             duration_ms = X'DD', sticker = X'EE', spoiler = X'FF', sticker_emoji = X'11' WHERE id = ?1",
            [&att_id],
        )
        .unwrap();

    let page = store
        .list_messages(INBOX_ID, None, 20, &moscow(T0 + 6000))
        .unwrap();
    assert_eq!(page.messages.len(), 2);
}

#[test]
fn deleted_search_fts_config_table_is_healed_on_search() {
    let dir = tempfile::tempdir().unwrap();
    let store = open_without_mirror(dir.path());
    store
        .send_message(INBOX_ID, "уникальное слово телескоп", &moscow(T0))
        .unwrap();

    // Drop the FTS5 shadow config table directly (previously unhealable: "vtable constructor failed: search_fts").
    raw(dir.path())
        .execute("DROP TABLE search_fts_config", [])
        .unwrap();

    let found = store
        .search("телескоп", &SearchFilters::default(), None, 20)
        .unwrap();
    assert_eq!(
        found.hits.len(),
        1,
        "index healed and search found the entry"
    );
}
