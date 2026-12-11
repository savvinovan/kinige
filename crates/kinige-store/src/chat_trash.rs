//! Chat trash (slice 17, PRD §2.1, ADR-0001 §3.5): soft-deleting custom chats to Trash, restoring them,
//! listing trashed chats, and permanently purging them (with tombstones and cascade cleanup).

use crate::attachment::{PurgedFile, delete_for_purge};
use crate::chats::{apply_chat, begin, folder_map, load_chat, mark_folder_changes, summary};
use crate::error::{read_err, write_err};
use crate::hlc_state::{get_state, next_hlc};
use crate::send::mark_all_dirty;
use crate::trash::erase_message;
use crate::{Now, Store, StoreError};
use kinige_domain::chat::{is_inbox, set_deleted};
use kinige_domain::chat_color::resolve_color;
use kinige_domain::groups::INBOX_ID;
use kinige_domain::history::{days_left, deleted_group_supported, purged_of_best_effort};
use kinige_domain::rewrite::{Groups, is_read_only};
use kinige_domain::{ChatSummary, TrashedChat};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior};

impl Store {
    /// Moves a custom chat to the 30-day trash (sets `deleted.deleted_at`). Inbox is strictly protected.
    pub fn delete_chat(&self, id: &str, now: &Now) -> Result<(), StoreError> {
        if is_inbox(id) {
            return Err(StoreError::InboxProtected);
        }
        let (id, now) = (id.to_string(), now.clone());
        self.write_with_sync(move |conn, keys| {
            let tx = begin(conn)?;
            let loaded = load_chat(&tx, &id)?;
            loaded.ensure_writable()?;
            let before = folder_map(&tx)?;
            let hlc = next_hlc(&tx, now.ms)?;
            let rewritten = set_deleted(&loaded.groups(), Some(now.ms), &hlc)?;
            apply_chat(&tx, keys, &id, &rewritten, now.ms)?;
            mark_chat_days_dirty(&tx, &id).map_err(write_err)?;
            mark_folder_changes(&tx, &before, &folder_map(&tx)?)?;
            mark_all_dirty(&tx).map_err(write_err)?;
            tx.commit().map_err(write_err)?;
            Ok(())
        })?;
        self.wake_mirror();
        Ok(())
    }

    /// Restores a custom chat from the trash (clears `deleted.deleted_at`).
    pub fn restore_chat(&self, id: &str, now: &Now) -> Result<ChatSummary, StoreError> {
        if is_inbox(id) {
            return Err(StoreError::InboxProtected);
        }
        let (id, now) = (id.to_string(), now.clone());
        let restored = self.write_with_sync(move |conn, keys| {
            let tx = begin(conn)?;
            let row: Option<(String, String, Option<i64>)> = tx
                .query_row(
                    "SELECT hlc_json, groups_raw, deleted_at FROM chat WHERE id = ?1",
                    [&id],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .optional()
                .map_err(read_err)?;
            let Some((hlc_json, groups_raw, deleted_at)) = row else {
                return Err(StoreError::ChatNotFound);
            };
            if deleted_at.is_none() {
                return Err(StoreError::NotInTrash);
            }
            if is_read_only(&hlc_json)? {
                return Err(StoreError::ReadOnly);
            }
            let before = folder_map(&tx)?;
            let hlc = next_hlc(&tx, now.ms)?;
            let groups = Groups {
                groups_raw: &groups_raw,
                hlc_json: &hlc_json,
            };
            let rewritten = set_deleted(&groups, None, &hlc)?;
            apply_chat(&tx, keys, &id, &rewritten, now.ms)?;
            crate::sync_purge::cancel_chat_request(&tx, &id)?;
            mark_folder_changes(&tx, &before, &folder_map(&tx)?)?;
            mark_all_dirty(&tx).map_err(write_err)?;
            let sum = summary(&tx, &id)?;
            tx.commit().map_err(write_err)?;
            Ok(sum)
        })?;
        self.wake_mirror();
        Ok(restored)
    }

    /// Lists custom chats currently in the trash, newest deletion first, with live entry counts and remaining days.
    pub fn list_trashed_chats(&self, now: &Now) -> Result<Vec<TrashedChat>, StoreError> {
        let now_ms = now.ms;
        self.read(|conn| {
            let mut stmt = conn
                .prepare(
                    "SELECT c.id, c.title, c.icon, c.color, c.deleted_at, \
                            (SELECT COUNT(*) FROM message m WHERE m.chat_id = c.id AND m.deleted_at IS NULL) \
                     FROM chat c \
                     WHERE c.id != ?1 AND c.deleted_at IS NOT NULL \
                     ORDER BY c.deleted_at DESC, c.id DESC",
                )
                .map_err(read_err)?;
            let rows = stmt
                .query_map([INBOX_ID], |row| {
                    let id: String = row.get(0)?;
                    let stored_color: Option<String> = row.get(3)?;
                    let deleted_at: i64 = row.get(4)?;
                    Ok(TrashedChat {
                        color: resolve_color(&id, stored_color.as_deref()),
                        id,
                        title: row.get(1)?,
                        icon: row.get(2)?,
                        message_count: row.get(5)?,
                        deleted_at,
                        days_left: days_left(deleted_at, now_ms),
                    })
                })
                .map_err(read_err)?;
            rows.collect::<Result<Vec<_>, _>>().map_err(read_err)
        })
    }

    /// Permanently deletes a trashed custom chat together with all its messages, revisions, and attachments.
    pub fn purge_chat(&self, id: &str, now: &Now) -> Result<(), StoreError> {
        if is_inbox(id) {
            return Err(StoreError::InboxProtected);
        }
        let (id, now_ms) = (id.to_string(), now.ms);
        let files = self.write(move |conn| {
            let tx = conn
                .transaction_with_behavior(TransactionBehavior::Immediate)
                .map_err(write_err)?;
            let row: Option<(String, Option<i64>)> = tx
                .query_row(
                    "SELECT hlc_json, deleted_at FROM chat WHERE id = ?1",
                    [&id],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()
                .map_err(read_err)?;
            let Some((hlc_json, deleted_at)) = row else {
                return Err(StoreError::ChatNotFound);
            };
            if deleted_at.is_none() {
                return Err(StoreError::NotInTrash);
            }
            if !deleted_group_supported(&hlc_json) {
                return Err(StoreError::ReadOnly);
            }
            let chat_snapshot = purged_of_best_effort(&hlc_json)?;
            if get_state(&tx, "bound").map_err(write_err)?.as_deref() == Some("1") {
                crate::sync_purge::request_chat(&tx, &id)?;
                tx.commit().map_err(write_err)?;
                return Ok(Vec::new());
            }
            let files = purge_chat_local(&tx, &id, &chat_snapshot, now_ms)?;
            tx.commit().map_err(write_err)?;
            Ok(files)
        })?;
        self.finish_purge(&files);
        self.wake_mirror();
        Ok(())
    }
}

pub(crate) fn cleanup_chat_aux(tx: &Connection, chat_id: &str) -> Result<(), StoreError> {
    let draft_key = format!("chat:{chat_id}");
    tx.execute("DELETE FROM draft WHERE key = ?1", [&draft_key])
        .map_err(write_err)?;
    tx.execute(
        "DELETE FROM draft_attachment WHERE draft_key = ?1",
        [&draft_key],
    )
    .map_err(write_err)?;
    tx.execute(
        "DELETE FROM sync_purge_request WHERE entity = 'chat' AND entity_id = ?1",
        [chat_id],
    )
    .map_err(write_err)?;
    Ok(())
}

pub(crate) fn mark_chat_days_dirty(tx: &Connection, chat_id: &str) -> rusqlite::Result<()> {
    tx.execute(
        "INSERT INTO mirror_dirty (chat_id, journal_date, seq) \
         SELECT DISTINCT chat_id, journal_date, (SELECT COALESCE(MAX(seq), 0) + 1 FROM mirror_dirty) \
         FROM message WHERE chat_id = ?1 \
         ON CONFLICT(chat_id, journal_date) DO UPDATE SET seq = excluded.seq",
        [chat_id],
    )?;
    crate::mirror::note_dirty_written();
    Ok(())
}

pub(crate) fn purge_chat_local(
    tx: &Connection,
    chat_id: &str,
    chat_snapshot: &str,
    now_ms: i64,
) -> Result<Vec<PurgedFile>, StoreError> {
    mark_chat_days_dirty(tx, chat_id).map_err(write_err)?;
    let msgs: Vec<(String, String)> = {
        let mut stmt = tx
            .prepare("SELECT id, hlc_json FROM message WHERE chat_id = ?1")
            .map_err(write_err)?;
        let rows = stmt
            .query_map([chat_id], |r| Ok((r.get(0)?, r.get(1)?)))
            .map_err(write_err)?;
        rows.collect::<Result<_, _>>().map_err(write_err)?
    };
    let mut files = Vec::new();
    for (msg_id, msg_hlc) in &msgs {
        if !deleted_group_supported(msg_hlc) {
            return Err(StoreError::ReadOnly);
        }
        let msg_files = delete_for_purge(tx, msg_id, now_ms)?;
        files.extend(msg_files);
        let msg_snap = purged_of_best_effort(msg_hlc)?;
        tx.execute(
            "INSERT OR REPLACE INTO tombstone (entity, id, purged_of, purged_at, cascade_of, held, known_parent) \
             VALUES ('message', ?1, ?2, ?3, ?4, NULL, ?4)",
            (msg_id, msg_snap, now_ms, chat_id),
        )
        .map_err(write_err)?;
        let revs: Vec<(String, String)> = {
            let mut stmt = tx
                .prepare("SELECT id, hlc_json FROM message_revision WHERE message_id = ?1")
                .map_err(write_err)?;
            let rows = stmt
                .query_map([msg_id], |r| Ok((r.get(0)?, r.get(1)?)))
                .map_err(write_err)?;
            rows.collect::<Result<_, _>>().map_err(write_err)?
        };
        for (rev_id, rev_hlc) in &revs {
            tx.execute(
                "INSERT OR REPLACE INTO tombstone (entity, id, purged_of, purged_at, cascade_of, held, known_parent) \
                 VALUES ('message_revision', ?1, ?2, ?3, ?4, NULL, ?4)",
                (rev_id, purged_of_best_effort(rev_hlc)?, now_ms, msg_id),
            )
            .map_err(write_err)?;
        }
        tx.execute(
            "DELETE FROM sync_local_revision WHERE revision_id IN (SELECT id FROM message_revision WHERE message_id = ?1)",
            [msg_id],
        )
        .map_err(write_err)?;
        tx.execute(
            "DELETE FROM message_revision WHERE message_id = ?1",
            [msg_id],
        )
        .map_err(write_err)?;
        erase_message(tx, msg_id)?;
    }
    tx.execute(
        "INSERT OR REPLACE INTO tombstone (entity, id, purged_of, purged_at, cascade_of, held) \
         VALUES ('chat', ?1, ?2, ?3, NULL, NULL)",
        (chat_id, chat_snapshot, now_ms),
    )
    .map_err(write_err)?;
    let draft_key = format!("chat:{chat_id}");
    {
        let mut stmt = tx
            .prepare("SELECT attachment_id, file_name FROM draft_attachment WHERE draft_key = ?1")
            .map_err(write_err)?;
        let draft_files: Vec<PurgedFile> = stmt
            .query_map([&draft_key], |r| {
                Ok(PurgedFile {
                    id: r.get(0)?,
                    file_name: r.get(1)?,
                })
            })
            .map_err(write_err)?
            .collect::<Result<_, _>>()
            .map_err(write_err)?;
        files.extend(draft_files);
    }
    tx.execute("DELETE FROM draft WHERE key = ?1", [&draft_key])
        .map_err(write_err)?;
    tx.execute(
        "DELETE FROM draft_attachment WHERE draft_key = ?1",
        [&draft_key],
    )
    .map_err(write_err)?;
    for sql in [
        "DELETE FROM sync_purge_request WHERE entity = 'chat' AND entity_id = ?1",
        "DELETE FROM chat WHERE id = ?1",
    ] {
        tx.execute(sql, [chat_id]).map_err(write_err)?;
    }
    mark_all_dirty(tx).map_err(write_err)?;
    Ok(files)
}
