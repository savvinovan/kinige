//! A push refusal for an entity already purged on the server. Preserve the local record when the snapshot is unknown.

use super::Entity;
use crate::error::write_err;
use crate::hlc_state::get_state;
use crate::{Now, Store, StoreError};
use kinige_crypto::envelope::peek;
use kinige_crypto::header::Header;
use kinige_domain::sync::{Versioned, newer_than_snapshot};
use rusqlite::{OptionalExtension, Transaction, TransactionBehavior};

impl Store {
    pub fn record_sync_purged_refusal(
        &self,
        generation: u64,
        op_id: &str,
        now: &Now,
    ) -> Result<(), StoreError> {
        let op_id = op_id.to_string();
        let at = now.ms;
        let applied = self.write(move |conn| {
            let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate).map_err(write_err)?;
            if get_state(&tx, "generation").map_err(write_err)?.as_deref() != Some(&generation.to_string()) {
                return Ok(false);
            }
            let pending = tx.query_row(
                "SELECT entity, entity_id FROM change_outbox WHERE op_id = ?1 AND kind = 'upsert' AND acked_seq IS NULL",
                [op_id],
                |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
            ).optional().map_err(write_err)?;
            let Some((entity, id)) = pending else { return Ok(false); };
            let entity = Entity::parse(&entity).ok_or_else(|| StoreError::Write("invalid stored sync entity".into()))?;
            crate::sync_receive::apply_purged_refusal(&tx, entity, &id, at)?;
            tx.commit().map_err(write_err)?;
            Ok(true)
        })?;
        if applied {
            self.wake_mirror();
            self.inner.maintenance.wake_now();
        }
        Ok(())
    }
}

/// The server refused a stale purge, or will refuse it. Any newer authenticated upsert supersedes the saved intent.
pub(crate) fn discard_superseded_purge(
    tx: &Transaction<'_>,
    entity: Entity,
    id: &str,
    incoming: &Versioned,
) -> Result<(), StoreError> {
    let pending = tx.query_row(
        "SELECT op_id, envelope FROM change_outbox WHERE entity = ?1 AND entity_id = ?2 AND kind = 'purged' AND acked_seq IS NULL",
        (entity.table(), id),
        |row| Ok((row.get::<_, String>(0)?, row.get::<_, Vec<u8>>(1)?)),
    ).optional().map_err(write_err)?;
    if let Some((op, bytes)) = pending {
        let invalid = || StoreError::Write("invalid stored purge operation".into());
        let header = peek(&bytes)
            .and_then(|bytes| Header::parse(bytes.header))
            .map_err(|_| invalid())?;
        let snapshot = header.purged_of.ok_or_else(invalid)?;
        if header.op != op || header.entity != entity.table() || header.id != id {
            return Err(invalid());
        }
        if newer_than_snapshot(&incoming.snapshot(), &snapshot) {
            tx.execute("DELETE FROM change_outbox WHERE op_id = ?1", [op])
                .map_err(write_err)?;
        }
    }
    Ok(())
}
