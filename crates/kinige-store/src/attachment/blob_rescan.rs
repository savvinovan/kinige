//! After a server generation changes, recheck the published blobs this device can recover (ADR-0001 §7).

use super::SyncBlob;
use crate::error::write_err;
use crate::hlc_state::{get_state, next_hlc, set_state};
use crate::sync_binding::{self, BindingStage, SyncPosition};
use crate::sync_outbox::{Entity, enqueue_upsert, keys_for_account};
use crate::{Now, Store, StoreError};
use kinige_crypto::secret::BlobKey;
use kinige_domain::attachment::hex_lower;
use kinige_domain::rewrite::{Groups, rewrite_group};
use rusqlite::{OptionalExtension, Transaction, TransactionBehavior};
use serde_json::json;
use uuid::Uuid;

pub(crate) const BLOB_PROBE_AFTER: &str = "blob_probe_after";

impl Store {
    /// Handles an explicit retired-blob reply outside generation scans.
    pub fn replace_retired_blob(
        &self,
        expected: SyncPosition,
        blob: &SyncBlob,
        now: &Now,
    ) -> Result<bool, StoreError> {
        let blob = blob.clone();
        let at = now.ms;
        let old = blob.remote_id;
        let changed = self.write_with_sync(move |conn, keys| {
            let tx = conn
                .transaction_with_behavior(TransactionBehavior::Immediate)
                .map_err(write_err)?;
            keys_for_account(&tx, keys)?;
            if expected.binding != BindingStage::Complete
                || sync_binding::position(&tx)? != expected
            {
                return Ok(false);
            }
            let changed = replace_if_local(&tx, keys, &blob, at)?;
            tx.commit().map_err(write_err)?;
            Ok(changed)
        })?;
        if changed {
            self.forget_sync_blob_spool(old);
        }
        Ok(changed)
    }

    /// The next locally held blob to check after a restored server. The position is durable across restarts.
    pub fn next_sync_blob_probe(
        &self,
        expected: SyncPosition,
    ) -> Result<Option<SyncBlob>, StoreError> {
        if !self.read(|conn| {
            get_state(conn, BLOB_PROBE_AFTER)
                .map(|after| after.is_some())
                .map_err(crate::error::read_err)
        })? {
            return Ok(None);
        }
        let next = self.write(move |conn| {
            let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate).map_err(write_err)?;
            if sync_binding::position(&tx)? != expected || expected.binding != BindingStage::Complete {
                return Ok(None);
            }
            let Some(after) = get_state(&tx, BLOB_PROBE_AFTER).map_err(write_err)? else {
                return Ok(None);
            };
            let id = tx.query_row(
                "SELECT a.id FROM attachment a JOIN attachment_local l ON a.id = l.attachment_id \
                 WHERE a.id > ?1 AND a.deleted_at IS NULL AND a.server_known = 1 AND l.state = 'local' \
                 ORDER BY a.id LIMIT 1",
                [after],
                |row| row.get::<_, String>(0),
            ).optional().map_err(write_err)?;
            if id.is_none() {
                tx.execute("DELETE FROM sync_state WHERE key = ?1", [BLOB_PROBE_AFTER]).map_err(write_err)?;
            }
            tx.commit().map_err(write_err)?;
            Ok(id)
        })?;
        next.map(|id| self.sync_blob(&id)).transpose()
    }

    /// Save the probe outcome for this exact cursor. A missing blob gets a fresh id and key, and one new sealed upsert.
    pub fn record_sync_blob_probe(
        &self,
        expected: SyncPosition,
        blob: &SyncBlob,
        unavailable: bool,
        now: &Now,
    ) -> Result<(), StoreError> {
        let blob = blob.clone();
        let at = now.ms;
        let remote = blob.remote_id;
        let changed = self.write_with_sync(move |conn, keys| {
            let tx = conn
                .transaction_with_behavior(TransactionBehavior::Immediate)
                .map_err(write_err)?;
            keys_for_account(&tx, keys)?;
            let after = get_state(&tx, BLOB_PROBE_AFTER).map_err(write_err)?;
            if sync_binding::position(&tx)? != expected
                || after
                    .as_ref()
                    .is_none_or(|after| *after >= blob.attachment_id)
            {
                return Ok(false);
            }
            let changed = unavailable && replace_if_local(&tx, keys, &blob, at)?;
            set_state(&tx, BLOB_PROBE_AFTER, &blob.attachment_id).map_err(write_err)?;
            tx.commit().map_err(write_err)?;
            Ok(changed)
        })?;
        if changed {
            self.forget_sync_blob_spool(remote);
        }
        Ok(())
    }
}

fn replace_if_local(
    tx: &Transaction<'_>,
    keys: Option<&crate::sync_outbox::SyncKeys>,
    blob: &SyncBlob,
    at: i64,
) -> Result<bool, StoreError> {
    let changed = rewrite_unavailable(tx, blob, at)?;
    if changed {
        enqueue_upsert(tx, keys, Entity::Attachment, &blob.attachment_id, at)?;
    }
    Ok(changed)
}

fn rewrite_unavailable(tx: &Transaction<'_>, blob: &SyncBlob, at: i64) -> Result<bool, StoreError> {
    let id = &blob.attachment_id;
    let current = tx.query_row(
        "SELECT a.groups_raw, a.hlc_json FROM attachment a JOIN attachment_local l ON l.attachment_id = a.id \
         WHERE a.id = ?1 AND a.remote_blob_id = ?2 AND a.deleted_at IS NULL AND l.state = 'local'",
        (id, blob.remote_id.to_string()),
        |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
    ).optional().map_err(write_err)?;
    let Some((groups_raw, hlc_json)) = current else {
        return Ok(false);
    };
    let stamp = next_hlc(tx, at)?;
    let remote_id = Uuid::now_v7().to_string();
    let key = BlobKey::random();
    let encoded = hex_lower(key.as_bytes());
    let rewritten = rewrite_group(
        &Groups {
            groups_raw: &groups_raw,
            hlc_json: &hlc_json,
        },
        "core",
        &stamp,
        None,
        |value, _| {
            value.insert("remote_blob_id".into(), json!(remote_id));
            value.insert("blob_key".into(), json!(encoded));
            Ok(())
        },
    )?;
    tx.execute(
        "UPDATE attachment SET remote_blob_id = ?2, blob_key = ?3, groups_raw = ?4, hlc_json = ?5, schema_version = ?6 \
         WHERE id = ?1",
        (id, &remote_id, encoded, rewritten.groups_raw, rewritten.hlc_json, rewritten.schema_version),
    ).map_err(write_err)?;
    super::retired_blobs::register(tx, id, blob.remote_id, &remote_id, &stamp)?;
    // The new full envelope covers every still-pending group on this attachment.
    tx.execute(
        "DELETE FROM change_outbox WHERE entity = 'attachment' AND entity_id = ?1 AND kind = 'upsert' AND acked_seq IS NULL",
        [id],
    ).map_err(write_err)?;
    Ok(true)
}
