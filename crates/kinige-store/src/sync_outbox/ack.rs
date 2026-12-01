//! Successful push results, scoped to the server generation that accepted the operation (ADR-0001 §6.1).

use super::{Entity, clock, cursor, discard_covered};
use crate::error::write_err;
use crate::hlc_state::get_state;
use crate::{Now, Store, StoreError};
use kinige_crypto::envelope;
use kinige_crypto::header::{Header, Kind};
use kinige_domain::sync::Snapshot;
use rusqlite::{OptionalExtension, TransactionBehavior};

struct Pending {
    entity: String,
    id: String,
    previous: Option<i64>,
    envelope: Vec<u8>,
}

impl Store {
    /// Records a successful push. A late acknowledgement from an earlier generation is ignored.
    pub fn record_sync_ack(
        &self,
        generation: u64,
        op_id: &str,
        seq: i64,
    ) -> Result<(), StoreError> {
        self.record_sync_ack_with_snapshot(generation, op_id, seq, None, &Now::system())
    }

    /// A repeated purge can report an earlier snapshot. Wait for its authenticated envelope before acting on different stamps.
    pub fn record_sync_ack_with_snapshot(
        &self,
        generation: u64,
        op_id: &str,
        seq: i64,
        accepted_purge: Option<Snapshot>,
        now: &Now,
    ) -> Result<(), StoreError> {
        let op_id = op_id.to_string();
        let at = now.ms;
        let purged = self.write(move |conn| {
            let tx = conn
                .transaction_with_behavior(TransactionBehavior::Immediate)
                .map_err(write_err)?;
            if get_state(&tx, "generation").map_err(write_err)?.as_deref()
                != Some(&generation.to_string())
            {
                return Ok(false);
            }
            let pending: Option<Pending> = tx
                .query_row(
                    "SELECT entity, entity_id, acked_seq, envelope \
                 FROM change_outbox WHERE op_id = ?1",
                    [&op_id],
                    |row| {
                        Ok(Pending {
                            entity: row.get(0)?,
                            id: row.get(1)?,
                            previous: row.get(2)?,
                            envelope: row.get(3)?,
                        })
                    },
                )
                .optional()
                .map_err(write_err)?;
            let Some(pending) = pending else {
                return Ok(false);
            };
            if seq <= 0 || pending.previous.is_some_and(|previous| previous != seq) {
                return Err(invalid());
            }
            let entity = Entity::parse(&pending.entity).ok_or_else(invalid)?;
            let header = envelope::peek(&pending.envelope)
                .and_then(|peeked| Header::parse(peeked.header))
                .map_err(|_| invalid())?;
            if header.entity != pending.entity || header.id != pending.id || header.op != op_id {
                return Err(invalid());
            }
            let purged = if header.kind == Kind::Purged {
                let matches = accepted_purge
                    .as_ref()
                    .is_none_or(|snapshot| header.purged_of.as_ref() == Some(snapshot));
                if matches {
                    crate::sync_receive::apply_purge_ack(&tx, entity, &header, at)?;
                    clock::store_floor(&tx, clock::latest_stamp(&header))?;
                }
                matches
            } else {
                if accepted_purge.is_some() {
                    return Err(invalid());
                }
                tx.execute(
                    &format!(
                        "UPDATE {} SET server_known = 1 WHERE id = ?1",
                        entity.table()
                    ),
                    [&pending.id],
                )
                .map_err(write_err)?;
                clock::store_floor(&tx, clock::latest_stamp(&header))?;
                crate::attachment::retired_blobs::confirm_push(
                    &tx,
                    &header,
                    &generation.to_string(),
                )?;
                false
            };
            tx.execute(
                "UPDATE change_outbox SET acked_seq = ?1, skew_observed_at = NULL WHERE op_id = ?2",
                (seq, op_id),
            )
            .map_err(write_err)?;
            discard_covered(&tx, cursor(&tx)?)?;
            tx.commit().map_err(write_err)?;
            Ok(purged)
        })?;
        if purged {
            self.wake_mirror();
            self.inner.maintenance.wake_now();
        }
        Ok(())
    }
}

fn invalid() -> StoreError {
    StoreError::Write("invalid sync acknowledgement".into())
}
