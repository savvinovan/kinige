//! Trash (slice 3, PRD §2.1, §4.1, §16; ADR-0001 §3.5): the list, "Delete forever" and auto-deletion after 30 days.
//!
//! Physical deletion (purge) is local while there is no account: the entry and its revisions leave the tables, and
//! `tombstone` keeps traces with a `purged_of` snapshot -- the HLC of **all** groups, including unknown ones. For
//! revisions `cascade_of` is the entry id and `held` is `NULL`. The traces are kept until the first binding to an account
//! and for at least 180 days; in slices 1-10 nobody erases them. The trash does not get into the Markdown copy.
//!
//! Purge reads only the columns `hlc_json` and `deleted_at`, not `groups_raw`: an entry with damaged group bytes can still
//! be deleted forever (what is readable gets into the snapshot). An entry whose `deleted` group has an unsupported `sv`
//! is deleted neither manually nor automatically (ADR-0001 §4 item 4: `purged` is created only if `deleted` is supported).

use crate::attachment::{PurgedFile, delete_for_purge, delete_stored_files};
use crate::error::{read_err, write_err};
use crate::hlc_state::get_state;
use crate::send::mark_dirty;
use crate::view::{VIEW_COLUMNS, VIEW_LEN, view_from_row_at};
use crate::{Now, Store, StoreError};
use kinige_domain::TrashItem;
use kinige_domain::chat_color::resolve_color;
use kinige_domain::groups::INBOX_ID;
use kinige_domain::history::{
    DAY_MS, TRASH_DAYS, days_left, deleted_group_supported, purged_of_best_effort,
};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior};

/// How many entries are deleted in one transaction during auto-deletion.
const PURGE_BATCH: i64 = 200;
/// The largest number of entries in the trash list.
const TRASH_LIMIT: i64 = 1000;

/// An entry as purge sees it: without parsing the groups.
struct PurgeTarget {
    id: String,
    hlc_json: String,
    deleted_at: Option<i64>,
}

fn load_target(conn: &Connection, id: &str) -> Result<PurgeTarget, StoreError> {
    conn.query_row(
        "SELECT hlc_json, deleted_at FROM message WHERE id = ?1",
        [id],
        |row| {
            Ok(PurgeTarget {
                id: id.to_string(),
                hlc_json: row.get(0)?,
                deleted_at: row.get(1)?,
            })
        },
    )
    .optional()
    .map_err(read_err)?
    .ok_or(StoreError::MessageNotFound)
}

/// Physically deletes an entry from the trash together with its revisions and attachments and writes tombstones. The caller has
/// opened a transaction and, after the commit, deletes the files of the returned attachments (`finish_purge`).
fn purge(
    tx: &Connection,
    target: &PurgeTarget,
    now_ms: i64,
) -> Result<Vec<PurgedFile>, StoreError> {
    let message_snapshot = purged_of_best_effort(&target.hlc_json)?;
    let files = delete_for_purge(tx, &target.id, now_ms)?;
    tx.execute(
        "INSERT OR REPLACE INTO tombstone (entity, id, purged_of, purged_at, cascade_of, held) \
         VALUES ('message', ?1, ?2, ?3, NULL, NULL)",
        (&target.id, message_snapshot, now_ms),
    )
    .map_err(write_err)?;
    let revisions: Vec<(String, String)> = {
        let mut statement = tx
            .prepare("SELECT id, hlc_json FROM message_revision WHERE message_id = ?1")
            .map_err(write_err)?;
        let rows = statement
            .query_map([&target.id], |row| Ok((row.get(0)?, row.get(1)?)))
            .map_err(write_err)?;
        rows.collect::<Result<_, _>>().map_err(write_err)?
    };
    for (revision_id, hlc_json) in &revisions {
        tx.execute(
            "INSERT OR REPLACE INTO tombstone (entity, id, purged_of, purged_at, cascade_of, held, known_parent) \
             VALUES ('message_revision', ?1, ?2, ?3, ?4, NULL, ?4)",
            (
                revision_id,
                purged_of_best_effort(hlc_json)?,
                now_ms,
                &target.id,
            ),
        )
        .map_err(write_err)?;
    }
    tx.execute(
        "DELETE FROM sync_local_revision WHERE revision_id IN (SELECT id FROM message_revision WHERE message_id = ?1)",
        [&target.id],
    )
    .map_err(write_err)?;
    tx.execute(
        "DELETE FROM message_revision WHERE message_id = ?1",
        [&target.id],
    )
    .map_err(write_err)?;
    erase_message(tx, &target.id)?;
    Ok(files)
}

/// Removes a message and its local indexes. The caller handles the child records and attachment files.
pub(crate) fn erase_message(tx: &Connection, id: &str) -> Result<(), StoreError> {
    let place: Option<(String, String)> = tx
        .query_row(
            "SELECT chat_id, journal_date FROM message WHERE id = ?1",
            [id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()
        .map_err(write_err)?;
    if let Some((chat_id, journal_date)) = place {
        mark_dirty(tx, &chat_id, &journal_date).map_err(write_err)?;
    }
    tx.execute("DELETE FROM message_tag WHERE message_id = ?1", [id])
        .map_err(write_err)?;
    crate::ext::remove(tx, id).map_err(write_err)?;
    // The derived rows of the entry's reactions go with it: the group is part of the record, reactions are not records of their own.
    crate::reactions::remove_rows(tx, id).map_err(write_err)?;
    // The entry's traces in the agent access log go with it; the access row itself stays (ADR-0009).
    crate::agent_log::delete_log_messages(tx, id).map_err(write_err)?;
    tx.execute(
        "DELETE FROM sync_purge_request WHERE entity = 'message' AND entity_id = ?1",
        [id],
    )
    .map_err(write_err)?;
    tx.execute("DELETE FROM message WHERE id = ?1", [id])
        .map_err(write_err)?;
    // After the `message` row is deleted: a damaged index is rebuilt from the remaining entries, and the deleted one will not return to it.
    crate::search::remove(tx, id).map_err(write_err)
}

impl Store {
    /// Entries in the trash, most recently deleted first: the chat, the date, how long is left before auto-deletion.
    pub fn list_trash(&self, now: &Now) -> Result<Vec<TrashItem>, StoreError> {
        let now_ms = now.ms;
        self.read(|conn| {
            let mut statement = conn
                .prepare(&format!(
                    "SELECT {VIEW_COLUMNS}, m.deleted_at, c.title, c.icon, c.id = ?1, c.color \
                     FROM message m LEFT JOIN chat c ON c.id = m.chat_id \
                     WHERE m.deleted_at IS NOT NULL \
                     ORDER BY m.deleted_at DESC, m.id DESC LIMIT ?2"
                ))
                .map_err(read_err)?;
            let rows = statement
                .query_map(rusqlite::params![INBOX_ID, TRASH_LIMIT], |row| {
                    let deleted_at: i64 = row.get(VIEW_LEN)?;
                    let message = view_from_row_at(row, 0)?;
                    let stored_color: Option<String> = row.get(VIEW_LEN + 4)?;
                    Ok(TrashItem {
                        chat_color: resolve_color(&message.chat_id, stored_color.as_deref()),
                        message,
                        chat_title: row
                            .get::<_, Option<String>>(VIEW_LEN + 1)?
                            .unwrap_or_default(),
                        chat_icon: row.get(VIEW_LEN + 2)?,
                        chat_is_inbox: row.get::<_, Option<bool>>(VIEW_LEN + 3)?.unwrap_or(false),
                        deleted_at,
                        days_left: days_left(deleted_at, now_ms),
                    })
                })
                .map_err(read_err)?;
            rows.collect::<Result<Vec<_>, _>>().map_err(read_err)
        })
    }

    /// "Delete forever" for an entry in the trash: the same as auto-deletion after 30 days. No such entry --
    /// `MessageNotFound`, the entry is not in the trash -- `NotInTrash`: a live entry cannot be deleted this way. A
    /// `deleted` group newer than supported -- `ReadOnly`.
    pub fn purge_message(&self, id: &str, now: &Now) -> Result<(), StoreError> {
        let (id, now_ms) = (id.to_string(), now.ms);
        let files = self.write(move |conn| {
            let tx = conn
                .transaction_with_behavior(TransactionBehavior::Immediate)
                .map_err(write_err)?;
            let target = load_target(&tx, &id)?;
            if target.deleted_at.is_none() {
                return Err(StoreError::NotInTrash);
            }
            if !deleted_group_supported(&target.hlc_json)
                || !crate::sync_purge::attachments_deleted_supported(&tx, &id)?
            {
                return Err(StoreError::ReadOnly);
            }
            if get_state(&tx, "bound").map_err(write_err)?.as_deref() == Some("1") {
                purged_of_best_effort(&target.hlc_json)?;
                crate::sync_purge::request(&tx, &id)?;
                tx.commit().map_err(write_err)?;
                return Ok(Vec::new());
            }
            let files = purge(&tx, &target, now_ms)?;
            tx.commit().map_err(write_err)?;
            Ok(files)
        })?;
        self.finish_purge(&files);
        Ok(())
    }

    /// After the commit of a purge: the files of its attachments and their thumbnails go. A deletion that fails or is cut short by
    /// a crash is finished by the sweep (the ids have tombstones), not left for 30 days in `.orphans/`.
    pub(crate) fn finish_purge(&self, files: &[PurgedFile]) {
        let list: Vec<(String, Option<String>)> = files
            .iter()
            .map(|file| (file.id.clone(), file.file_name.clone()))
            .collect();
        delete_stored_files(&self.dirs(), self.faults(), &list);
    }

    /// Auto-deletion: entries that lay in the trash for 30 days are deleted physically (at start and once a day). Returns
    /// how many were deleted. A damaged entry does not stop the others: it stays in the trash, and the last error is
    /// returned after the rest are processed. Entries with a `deleted` group in an unsupported `sv` are skipped silently.
    pub fn purge_expired(&self, now: &Now) -> Result<usize, StoreError> {
        match self.purge_expired_report(now) {
            (purged, None) => Ok(purged),
            (_, Some(error)) => Err(error),
        }
    }

    /// The same, but the result is partial and the error does not interrupt the caller: how many were deleted and the last error (if any).
    pub(crate) fn purge_expired_report(&self, now: &Now) -> (usize, Option<StoreError>) {
        let border = now.ms.saturating_sub(TRASH_DAYS * DAY_MS);
        let now_ms = now.ms;
        let mut purged = 0usize;
        let mut skip: Vec<String> = Vec::new();
        let mut last_error = None;
        loop {
            let skipped = skip.clone();
            let outcome = self.write(move |conn| {
                let mut tx = conn
                    .transaction_with_behavior(TransactionBehavior::Immediate)
                    .map_err(write_err)?;
                if get_state(&tx, "bound").map_err(write_err)?.as_deref() == Some("1") {
                    return Ok((0, Vec::new(), None, Vec::new()));
                }
                let ids: Vec<String> = {
                    let mut statement = tx
                        .prepare(
                            "SELECT id FROM message WHERE deleted_at IS NOT NULL AND deleted_at <= ?1 \
                             ORDER BY deleted_at, id LIMIT ?2",
                        )
                        .map_err(write_err)?;
                    let rows = statement
                        .query_map(
                            rusqlite::params![border, PURGE_BATCH + skipped.len() as i64],
                            |row| row.get::<_, String>(0),
                        )
                        .map_err(write_err)?;
                    rows.collect::<Result<Vec<_>, _>>().map_err(write_err)?
                };
                let mut done = 0usize;
                let mut bad = Vec::new();
                let mut error = None;
                let mut files: Vec<PurgedFile> = Vec::new();
                for id in ids.into_iter().filter(|id| !skipped.contains(id)) {
                    // A savepoint per entry: a damaged one is rolled back alone, the already deleted ones stay.
                    let step = tx.savepoint().map_err(write_err)?;
                    let result = load_target(&step, &id).and_then(|target| {
                        if deleted_group_supported(&target.hlc_json) {
                            purge(&step, &target, now_ms).map(Some)
                        } else {
                            Ok(None)
                        }
                    });
                    match result {
                        Ok(Some(purged_files)) => {
                            step.commit().map_err(write_err)?;
                            files.extend(purged_files);
                            done += 1;
                        }
                        // An entry (or one of its attachments) with a `deleted` group in an unsupported `sv`: skipped silently.
                        Ok(None) | Err(StoreError::ReadOnly) => {
                            drop(step);
                            bad.push(id);
                        }
                        Err(e) => {
                            drop(step);
                            bad.push(id);
                            error = Some(e);
                        }
                    }
                }
                tx.commit().map_err(write_err)?;
                Ok((done, bad, error, files))
            });
            let (done, bad, error, files) = match outcome {
                Ok(found) => found,
                Err(error) => {
                    last_error = Some(error);
                    break;
                }
            };
            self.finish_purge(&files);
            purged += done;
            // Skipped entries (an unsupported group, damaged JSON) do not block the healthy ones behind them: the
            // selection in the next pass is longer by the number of skipped ones, the loop ends only when no new entries are left.
            let seen_new = done + bad.len();
            skip.extend(bad);
            if error.is_some() {
                last_error = error;
            }
            if seen_new == 0 {
                break;
            }
        }
        let (chats_purged, chat_err) = self.purge_expired_chats(border, now_ms);
        purged += chats_purged;
        if chat_err.is_some() {
            last_error = chat_err;
        }
        (purged, last_error)
    }

    fn purge_expired_chats(&self, border: i64, now_ms: i64) -> (usize, Option<StoreError>) {
        let outcome = self.write(move |conn| {
            let mut tx = conn
                .transaction_with_behavior(TransactionBehavior::Immediate)
                .map_err(write_err)?;
            if get_state(&tx, "bound").map_err(write_err)?.as_deref() == Some("1") {
                return Ok((0usize, None, Vec::new()));
            }
            let rows: Vec<(String, String)> = {
                let mut stmt = tx
                    .prepare(
                        "SELECT id, hlc_json FROM chat \
                         WHERE id != ?1 AND deleted_at IS NOT NULL AND deleted_at <= ?2 \
                         ORDER BY deleted_at, id",
                    )
                    .map_err(write_err)?;
                let mapped = stmt
                    .query_map(rusqlite::params![INBOX_ID, border], |r| {
                        Ok((r.get(0)?, r.get(1)?))
                    })
                    .map_err(write_err)?;
                mapped.collect::<Result<_, _>>().map_err(write_err)?
            };
            let mut done = 0usize;
            let mut error = None;
            let mut files = Vec::new();
            for (chat_id, hlc_json) in rows {
                if !deleted_group_supported(&hlc_json) {
                    continue;
                }
                let step = tx.savepoint().map_err(write_err)?;
                let res = kinige_domain::history::purged_of_best_effort(&hlc_json)
                    .map_err(StoreError::from)
                    .and_then(|snap| {
                        crate::chat_trash::purge_chat_local(&step, &chat_id, &snap, now_ms)
                    });
                match res {
                    Ok(chat_files) => {
                        step.commit().map_err(write_err)?;
                        files.extend(chat_files);
                        done += 1;
                    }
                    Err(StoreError::ReadOnly) => drop(step),
                    Err(e) => {
                        drop(step);
                        error = Some(e);
                    }
                }
            }
            tx.commit().map_err(write_err)?;
            Ok((done, error, files))
        });
        match outcome {
            Ok((done, err, files)) => {
                self.finish_purge(&files);
                if done > 0 {
                    self.wake_mirror();
                }
                (done, err)
            }
            Err(err) => (0, Some(err)),
        }
    }
}
