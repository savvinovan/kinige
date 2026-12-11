//! Queue physical deletions after pulling to the head. The local record stays until the server accepts its snapshot.

use crate::error::write_err;
use crate::hlc_state::get_state;
use crate::sync_binding;
use crate::sync_outbox::{Entity, SyncKeys, insert_operation, keys_for_account};
use crate::{Now, Store, StoreError};
use kinige_crypto::Operation;
use kinige_crypto::header::{Header, Kind};
use kinige_domain::history::{DAY_MS, TRASH_DAYS, deleted_group_supported, purged_of_best_effort};
use kinige_domain::sync::Snapshot;
use rusqlite::{Transaction, TransactionBehavior};
use uuid::Uuid;

const BATCH: u16 = 200;

pub(crate) fn request(tx: &Transaction<'_>, id: &str) -> Result<(), StoreError> {
    tx.execute(
        "INSERT OR IGNORE INTO sync_purge_request (entity, entity_id) VALUES ('message', ?1)",
        [id],
    )
    .map_err(write_err)?;
    Ok(())
}

pub(crate) fn cancel_request(tx: &Transaction<'_>, id: &str) -> Result<(), StoreError> {
    tx.execute(
        "DELETE FROM sync_purge_request WHERE entity = 'message' AND entity_id = ?1",
        [id],
    )
    .map_err(write_err)?;
    Ok(())
}

pub(crate) fn request_chat(tx: &Transaction<'_>, id: &str) -> Result<(), StoreError> {
    tx.execute(
        "INSERT OR IGNORE INTO sync_purge_request (entity, entity_id) VALUES ('chat', ?1)",
        [id],
    )
    .map_err(write_err)?;
    Ok(())
}

pub(crate) fn cancel_chat_request(tx: &Transaction<'_>, id: &str) -> Result<(), StoreError> {
    tx.execute(
        "DELETE FROM sync_purge_request WHERE entity = 'chat' AND entity_id = ?1",
        [id],
    )
    .map_err(write_err)?;
    Ok(())
}

impl Store {
    /// Prepares one batch of eligible deletions after the pull has reached the head of the current generation.
    pub fn queue_sync_purges(&self, generation: u64, now: &Now) -> Result<usize, StoreError> {
        let at = now.ms;
        self.write_with_sync(move |conn, keys| {
            let tx = conn
                .transaction_with_behavior(TransactionBehavior::Immediate)
                .map_err(write_err)?;
            let keys = keys_for_account(&tx, keys)?;
            let position = sync_binding::position(&tx)?;
            let head = get_state(&tx, "head")
                .map_err(write_err)?
                .and_then(|head| head.parse::<i64>().ok());
            if position.generation != generation
                || sync_binding::is_binding(&tx).map_err(write_err)?
                || head.is_none_or(|head| position.cursor < head)
            {
                return Ok(0);
            }
            let tombstones = queue_tombstones(&tx, keys, BATCH, at)?;
            let rem = BATCH.saturating_sub(u16::try_from(tombstones).unwrap_or(BATCH));
            let chats = queue_chats(&tx, keys, rem, at)?;
            let rem = rem.saturating_sub(u16::try_from(chats).unwrap_or(rem));
            let requested = queue_messages(&tx, keys, rem, at)?;
            tx.commit().map_err(write_err)?;
            Ok(tombstones + chats + requested)
        })
    }
}

struct PendingPurge {
    entity: Entity,
    id: String,
    snapshot: Snapshot,
    blob: Option<String>,
}

pub(crate) fn queue_tombstones(
    tx: &Transaction<'_>,
    keys: &SyncKeys,
    limit: u16,
    at: i64,
) -> Result<usize, StoreError> {
    let mut select = tx.prepare_cached(
        "SELECT t.entity, t.id, t.purged_of, t.remote_blob_id FROM tombstone t WHERE t.confirmed = 0 \
         AND (t.cascade_of IS NULL OR EXISTS(SELECT 1 FROM tombstone p WHERE p.id = t.cascade_of AND p.confirmed = 1 \
         AND p.entity = CASE WHEN t.entity = 'message' THEN 'chat' ELSE 'message' END)) \
         AND NOT EXISTS (SELECT 1 FROM change_outbox o WHERE o.entity = t.entity AND o.entity_id = t.id AND o.kind = 'purged') \
         ORDER BY t.cascade_of IS NOT NULL, t.purged_at, t.entity, t.id LIMIT ?1",
    ).map_err(write_err)?;
    let rows: Vec<(String, String, String, Option<String>)> = select
        .query_map([limit], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
        })
        .map_err(write_err)?
        .collect::<Result<_, _>>()
        .map_err(write_err)?;
    for (entity, id, raw, blob) in &rows {
        let entity = Entity::parse(entity).ok_or_else(|| invalid("unknown tombstone entity"))?;
        let snapshot = parse_snapshot(raw)?;
        enqueue(
            tx,
            keys,
            PendingPurge {
                entity,
                id: id.clone(),
                snapshot,
                blob: blob.clone(),
            },
            at,
        )?;
    }
    Ok(rows.len())
}

fn queue_messages(
    tx: &Transaction<'_>,
    keys: &SyncKeys,
    limit: u16,
    at: i64,
) -> Result<usize, StoreError> {
    let cutoff = at.saturating_sub(DAY_MS * TRASH_DAYS);
    let mut select = tx.prepare_cached(
        "SELECT m.id, m.hlc_json FROM message m WHERE m.deleted_at IS NOT NULL AND (m.deleted_at <= ?1 OR \
         EXISTS(SELECT 1 FROM sync_purge_request r WHERE r.entity = 'message' AND r.entity_id = m.id)) \
         AND CASE WHEN json_valid(m.hlc_json) THEN \
             CASE WHEN json_type(m.hlc_json, '$.deleted.sv') = 'integer' \
                  THEN json_extract(m.hlc_json, '$.deleted.sv') <= ?3 ELSE 1 END ELSE 0 END \
         AND NOT EXISTS (SELECT 1 FROM change_outbox o WHERE o.entity = 'message' AND o.entity_id = m.id AND o.kind = 'purged') \
         ORDER BY m.deleted_at, m.id LIMIT ?2",
    ).map_err(write_err)?;
    let rows: Vec<(String, String)> = select
        .query_map(
            (cutoff, limit, kinige_domain::groups::SCHEMA_VERSION),
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .map_err(write_err)?
        .collect::<Result<_, _>>()
        .map_err(write_err)?;
    let mut queued = 0;
    for (id, stamps) in rows {
        if !deleted_group_supported(&stamps) || !attachments_deleted_supported(tx, &id)? {
            continue;
        }
        let Ok(raw_snapshot) = purged_of_best_effort(&stamps) else {
            log::warn!("sync purge: skipping trashed message with unreadable hlc_json");
            continue;
        };
        let Ok(snapshot) = parse_snapshot(&raw_snapshot) else {
            log::warn!("sync purge: skipping trashed message with invalid purge snapshot");
            continue;
        };
        enqueue(
            tx,
            keys,
            PendingPurge {
                entity: Entity::Message,
                id,
                snapshot,
                blob: None,
            },
            at,
        )?;
        queued += 1;
    }
    Ok(queued)
}

fn queue_chats(
    tx: &Transaction<'_>,
    keys: &SyncKeys,
    limit: u16,
    at: i64,
) -> Result<usize, StoreError> {
    if limit == 0 {
        return Ok(0);
    }
    let cutoff = at.saturating_sub(TRASH_DAYS * DAY_MS);
    let mut select = tx.prepare_cached(
        "SELECT c.id, c.hlc_json FROM chat c WHERE c.id != ?1 AND c.deleted_at IS NOT NULL \
         AND COALESCE(json_extract(c.hlc_json, '$.deleted.sv'), 1) <= ?2 \
         AND (c.deleted_at <= ?3 OR EXISTS(SELECT 1 FROM sync_purge_request r WHERE r.entity = 'chat' AND r.entity_id = c.id)) \
         AND NOT EXISTS (SELECT 1 FROM change_outbox o WHERE o.entity = 'chat' AND o.entity_id = c.id AND o.kind = 'purged') \
         ORDER BY c.deleted_at, c.id LIMIT ?4",
    ).map_err(write_err)?;
    let rows: Vec<(String, String)> = select
        .query_map(
            rusqlite::params![
                kinige_domain::groups::INBOX_ID,
                i64::from(kinige_domain::groups::SCHEMA_VERSION),
                cutoff,
                limit
            ],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .map_err(write_err)?
        .collect::<Result<_, _>>()
        .map_err(write_err)?;
    let mut queued = 0;
    for (id, stamps) in rows {
        if !deleted_group_supported(&stamps) || !chat_children_deleted_supported(tx, &id)? {
            continue;
        }
        let Ok(raw_snapshot) = purged_of_best_effort(&stamps) else {
            continue;
        };
        let Ok(snapshot) = parse_snapshot(&raw_snapshot) else {
            continue;
        };
        enqueue(
            tx,
            keys,
            PendingPurge {
                entity: Entity::Chat,
                id,
                snapshot,
                blob: None,
            },
            at,
        )?;
        queued += 1;
    }
    Ok(queued)
}

fn chat_children_deleted_supported(
    tx: &Transaction<'_>,
    chat_id: &str,
) -> Result<bool, StoreError> {
    let mut query = tx
        .prepare_cached("SELECT id, hlc_json FROM message WHERE chat_id = ?1")
        .map_err(write_err)?;
    let msgs: Vec<(String, String)> = query
        .query_map([chat_id], |r| Ok((r.get(0)?, r.get(1)?)))
        .map_err(write_err)?
        .collect::<Result<_, _>>()
        .map_err(write_err)?;
    for (msg_id, stamps) in msgs {
        if !deleted_group_supported(&stamps) || !attachments_deleted_supported(tx, &msg_id)? {
            return Ok(false);
        }
    }
    Ok(true)
}

pub(crate) fn attachments_deleted_supported(
    tx: &Transaction<'_>,
    message_id: &str,
) -> Result<bool, StoreError> {
    let mut query = tx
        .prepare_cached("SELECT hlc_json FROM attachment WHERE message_id = ?1")
        .map_err(write_err)?;
    let stamps: Vec<String> = query
        .query_map([message_id], |row| row.get(0))
        .map_err(write_err)?
        .collect::<Result<_, _>>()
        .map_err(write_err)?;
    Ok(stamps.iter().all(|raw| deleted_group_supported(raw)))
}

fn enqueue(
    tx: &Transaction<'_>,
    keys: &SyncKeys,
    purge: PendingPurge,
    at: i64,
) -> Result<(), StoreError> {
    let header = Header {
        entity: purge.entity.table().into(),
        id: purge.id,
        op: Uuid::new_v4().to_string(),
        kind: Kind::Purged,
        groups: Default::default(),
        purged_of: Some(purge.snapshot),
        blob: purge.blob,
    };
    insert_operation(
        tx,
        keys,
        purge.entity,
        Operation {
            header,
            groups: Default::default(),
        },
        at,
    )
}

pub(crate) fn parse_snapshot(raw: &str) -> Result<Snapshot, StoreError> {
    serde_json::from_str(raw).map_err(|_| invalid("could not read a tombstone snapshot"))
}

fn invalid(reason: &str) -> StoreError {
    StoreError::Write(reason.into())
}
