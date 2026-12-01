//! Retire a previous or losing blob only after the replacement reference is known to the server.

use crate::error::{read_err, write_err};
use crate::hlc_state::get_state;
use crate::sync_binding::{self, BindingStage, SyncPosition};
use crate::{Store, StoreError};
use kinige_crypto::envelope;
use kinige_crypto::header::{Header, Kind};
use kinige_domain::attachment::is_uuid_v7;
use kinige_domain::sync::Group;
use rusqlite::{OptionalExtension, Transaction, TransactionBehavior};
use serde_json::Value;
use uuid::Uuid;

pub(super) fn register(
    tx: &Transaction<'_>,
    attachment: &str,
    previous: Uuid,
    candidate: &str,
    stamp: &str,
) -> Result<(), StoreError> {
    tx.execute(
        "INSERT INTO sync_blob_replacement (attachment_id, previous_id, candidate_id, core_hlc) VALUES (?1, ?2, ?3, ?4)",
        (attachment, previous.to_string(), candidate, stamp),
    ).map_err(write_err)?;
    Ok(())
}

pub(crate) fn confirm_push(
    tx: &Transaction<'_>,
    header: &Header,
    generation: &str,
) -> Result<(), StoreError> {
    if header.entity != "attachment" || header.kind != Kind::Upsert {
        return Ok(());
    }
    let Some(core) = header.groups.get("core") else {
        return Ok(());
    };
    tx.execute(
        "INSERT INTO sync_blob_cleanup (blob_id, generation)
         SELECT previous_id, ?3 FROM sync_blob_replacement WHERE attachment_id = ?1 AND core_hlc = ?2
         ON CONFLICT (blob_id) DO UPDATE SET generation = excluded.generation",
        (&header.id, &core.h, generation),
    ).map_err(write_err)?;
    Ok(())
}

/// A matching authenticated core confirms the replacement even when its push response was lost.
/// A newer authenticated core settles the competition and retires our losing candidate as well.
pub(crate) fn confirm_pull(
    tx: &Transaction<'_>,
    id: &str,
    core: &Group,
) -> Result<bool, StoreError> {
    let mut query = tx
        .prepare_cached(
            "SELECT previous_id, candidate_id, core_hlc FROM sync_blob_replacement
         WHERE attachment_id = ?1 AND core_hlc <= ?2",
        )
        .map_err(write_err)?;
    let candidates = query
        .query_map((id, &core.hlc), |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
            ))
        })
        .map_err(write_err)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(write_err)?;
    let pruned = discard_stale_upserts(tx, id, &core.hlc)?;
    if candidates.is_empty() {
        return Ok(pruned);
    }
    let raw: Value = serde_json::from_str(&core.raw).map_err(|_| invalid())?;
    let winner = raw
        .get("remote_blob_id")
        .and_then(Value::as_str)
        .filter(|id| is_uuid_v7(id))
        .ok_or_else(invalid)?;
    let generation = get_state(tx, "generation")
        .map_err(write_err)?
        .ok_or_else(invalid)?;
    for (previous, candidate, stamp) in candidates {
        if candidate == winner {
            queue(tx, &previous, &generation)?;
        } else if stamp < core.hlc {
            if previous != winner {
                queue(tx, &previous, &generation)?;
            }
            queue(tx, &candidate, &generation)?;
        }
    }
    Ok(pruned)
}

fn discard_stale_upserts(
    tx: &Transaction<'_>,
    id: &str,
    winner_hlc: &str,
) -> Result<bool, StoreError> {
    let mut statement = tx
        .prepare_cached(
            "SELECT op_id, envelope FROM change_outbox
         WHERE entity = 'attachment' AND entity_id = ?1 AND kind = 'upsert' AND acked_seq IS NULL",
        )
        .map_err(write_err)?;
    let mut pending = statement.query([id]).map_err(write_err)?;
    let mut removed = Vec::new();
    while let Some(row) = pending.next().map_err(write_err)? {
        let blob = row
            .get_ref(1)
            .map_err(write_err)?
            .as_blob()
            .map_err(|_| invalid())?;
        let header = envelope::peek(blob)
            .and_then(|peek| Header::parse(peek.header))
            .map_err(|_| invalid())?;
        if header
            .groups
            .get("core")
            .is_some_and(|group| group.h.as_str() < winner_hlc)
        {
            removed.push(row.get::<_, String>(0).map_err(write_err)?);
        }
    }
    for op in &removed {
        tx.execute("DELETE FROM change_outbox WHERE op_id = ?1", [op])
            .map_err(write_err)?;
    }
    Ok(!removed.is_empty())
}

fn queue(tx: &Transaction<'_>, id: &str, generation: &str) -> Result<(), StoreError> {
    tx.execute(
        "INSERT INTO sync_blob_cleanup (blob_id, generation) VALUES (?1, ?2)
         ON CONFLICT (blob_id) DO UPDATE SET generation = excluded.generation",
        (id, generation),
    )
    .map_err(write_err)?;
    Ok(())
}

impl Store {
    pub fn next_retired_sync_blob(
        &self,
        expected: SyncPosition,
    ) -> Result<Option<Uuid>, StoreError> {
        self.read(|conn| {
            if expected.binding != BindingStage::Complete
                || sync_binding::position(conn)? != expected
            {
                return Ok(None);
            }
            let id: Option<String> = conn
                .query_row(
                    "SELECT c.blob_id FROM sync_blob_cleanup c WHERE c.generation = ?1
                 AND NOT EXISTS (SELECT 1 FROM attachment a WHERE a.remote_blob_id = c.blob_id)
                 ORDER BY c.rowid LIMIT 1",
                    [expected.generation.to_string()],
                    |row| row.get(0),
                )
                .optional()
                .map_err(read_err)?;
            id.map(|id| Uuid::parse_str(&id).map_err(|_| invalid()))
                .transpose()
        })
    }

    pub fn record_retired_sync_blob(&self, generation: u64, id: Uuid) -> Result<(), StoreError> {
        self.write(move |conn| {
            let tx = conn
                .transaction_with_behavior(TransactionBehavior::Immediate)
                .map_err(write_err)?;
            let deleted = tx
                .execute(
                    "DELETE FROM sync_blob_cleanup WHERE generation = ?1 AND blob_id = ?2",
                    (generation.to_string(), id.to_string()),
                )
                .map_err(write_err)?;
            if deleted > 0 {
                tx.execute(
                    "DELETE FROM sync_blob_replacement WHERE candidate_id = ?1",
                    [id.to_string()],
                )
                .map_err(write_err)?;
            }
            tx.commit().map_err(write_err)
        })
    }
}

fn invalid() -> StoreError {
    StoreError::Write("invalid retired sync blob".into())
}
