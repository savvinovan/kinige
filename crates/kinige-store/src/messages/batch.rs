//! Atomic batch entry operations (slice 14): multi-select delete, restore, and move to chat in one transaction.

use super::{apply, begin, load};
use crate::error::write_err;
use crate::hlc_state::next_hlc;
use crate::send::mark_dirty;
use crate::{Now, Store, StoreError};
use kinige_domain::{MAX_BATCH_IDS, message_ops};
use std::collections::HashSet;

fn unique_ids(ids: &[String]) -> Result<Vec<String>, StoreError> {
    if ids.len() > MAX_BATCH_IDS {
        return Err(StoreError::Internal("batch size exceeds limit".into()));
    }
    let mut seen = HashSet::with_capacity(ids.len());
    let mut out = Vec::with_capacity(ids.len());
    for id in ids {
        if seen.insert(id.as_str()) {
            out.push(id.clone());
        }
    }
    Ok(out)
}

impl Store {
    /// Moves up to [`MAX_BATCH_IDS`] entries to the trash in one atomic transaction. Returns the number of entries changed.
    pub fn delete_messages(&self, ids: &[String], now: &Now) -> Result<u32, StoreError> {
        self.set_deleted_batch(ids, now, true)
    }

    /// Restores up to [`MAX_BATCH_IDS`] trashed entries in one atomic transaction. Returns the number of entries restored.
    pub fn restore_messages(&self, ids: &[String], now: &Now) -> Result<u32, StoreError> {
        self.set_deleted_batch(ids, now, false)
    }

    fn set_deleted_batch(
        &self,
        ids: &[String],
        now: &Now,
        deleted: bool,
    ) -> Result<u32, StoreError> {
        let ids = unique_ids(ids)?;
        if ids.is_empty() {
            return Ok(0);
        }
        let now = now.clone();
        self.write_with_sync(move |conn, keys| {
            let tx = begin(conn)?;
            let mut changed: u32 = 0;
            for id in &ids {
                let loaded = match load(&tx, id) {
                    Ok(loaded) => loaded,
                    Err(StoreError::MessageNotFound) => continue,
                    Err(error) => return Err(error),
                };
                if loaded.columns.deleted_at.is_some() == deleted {
                    continue;
                }
                loaded.ensure_writable()?;
                let hlc = next_hlc(&tx, now.ms)?;
                let rewritten =
                    message_ops::set_deleted(&loaded.groups(), deleted.then_some(now.ms), &hlc)?;
                apply(&tx, keys, id, &rewritten, now.ms)?;
                if !deleted {
                    crate::sync_purge::cancel_request(&tx, id)?;
                }
                mark_dirty(&tx, &loaded.columns.chat_id, &loaded.columns.journal_date)
                    .map_err(write_err)?;
                changed = changed.saturating_add(1);
            }
            tx.commit().map_err(write_err)?;
            Ok(changed)
        })
    }

    /// Moves up to [`MAX_BATCH_IDS`] live entries to `chat_id` in one atomic transaction. Returns the number of entries moved.
    pub fn move_messages(
        &self,
        ids: &[String],
        chat_id: &str,
        now: &Now,
    ) -> Result<u32, StoreError> {
        let ids = unique_ids(ids)?;
        if ids.is_empty() {
            return Ok(0);
        }
        let (chat_id, now) = (chat_id.to_string(), now.clone());
        self.write_with_sync(move |conn, keys| {
            let tx = begin(conn)?;
            let chat_exists: bool = tx
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM chat WHERE id = ?1 AND deleted_at IS NULL)",
                    [&chat_id],
                    |row| row.get(0),
                )
                .map_err(write_err)?;
            if !chat_exists {
                return Err(StoreError::ChatNotFound);
            }
            let mut moved: u32 = 0;
            for id in &ids {
                let loaded = match load(&tx, id) {
                    Ok(loaded) => loaded,
                    Err(StoreError::MessageNotFound) => continue,
                    Err(error) => return Err(error),
                };
                loaded.ensure_writable()?;
                if loaded.columns.deleted_at.is_some() {
                    return Err(StoreError::MessageInTrash);
                }
                if loaded.columns.chat_id == chat_id {
                    continue;
                }
                let hlc = next_hlc(&tx, now.ms)?;
                let rewritten = message_ops::move_to_chat(
                    &loaded.groups(),
                    &chat_id,
                    loaded.group_confirmed(&tx, "placement")?,
                    &hlc,
                )?;
                apply(&tx, keys, id, &rewritten, now.ms)?;
                let day = &loaded.columns.journal_date;
                mark_dirty(&tx, &loaded.columns.chat_id, day).map_err(write_err)?;
                mark_dirty(&tx, &chat_id, day).map_err(write_err)?;
                moved = moved.saturating_add(1);
            }
            tx.commit().map_err(write_err)?;
            Ok(moved)
        })
    }
}
