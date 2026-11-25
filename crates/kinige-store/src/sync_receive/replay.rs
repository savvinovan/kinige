//! Apply preserved envelopes once the format or key becomes available (ADR-0001 §4, §A.4).

use super::{PullReport, PulledEnvelope, apply_item};
use crate::error::write_err;
use crate::hlc_state::{load_clock, save_clock};
use crate::sync_binding::position;
use crate::sync_outbox::keys_for_account;
use crate::{Now, Store, StoreError};
use rusqlite::{Transaction, TransactionBehavior};

const MAX_REPLAY: u16 = 8;

#[derive(Debug, Default, PartialEq, Eq)]
pub struct ReplayReport {
    /// Pass this to the next batch. An empty batch is the end of this replay pass.
    pub last_seq: Option<i64>,
    pub pull: PullReport,
}

impl Store {
    /// Replays a bounded batch in the current generation without moving the pull cursor.
    pub fn replay_pending_sync(
        &self,
        after: i64,
        limit: u16,
        now: &Now,
    ) -> Result<ReplayReport, StoreError> {
        if after < 0 {
            return Err(StoreError::Write("invalid sync replay position".into()));
        }
        let limit = limit.clamp(1, MAX_REPLAY);
        let at = now.ms;
        let report = self.write_with_sync(move |conn, keys| {
            let tx = conn
                .transaction_with_behavior(TransactionBehavior::Immediate)
                .map_err(write_err)?;
            let keys = keys_for_account(&tx, keys)?;
            let position = position(&tx)?;
            let generation = position.generation.to_string();
            let items = pending(&tx, &generation, after, position.cursor, limit)?;
            let mut clock = load_clock(&tx)?
                .ok_or_else(|| StoreError::Write("the journal has no clock state".into()))?;
            let mut report = ReplayReport::default();
            for item in &items {
                let deferred = report.pull.pending_unknown;
                apply_item(
                    &tx,
                    keys,
                    &generation,
                    item,
                    at,
                    &mut clock,
                    &mut report.pull,
                )?;
                if report.pull.pending_unknown == deferred {
                    tx.execute(
                        "DELETE FROM pending_unknown WHERE generation = ?1 AND seq = ?2",
                        (&generation, item.seq),
                    )
                    .map_err(write_err)?;
                }
                report.last_seq = Some(item.seq);
            }
            save_clock(&tx, clock).map_err(write_err)?;
            crate::sync_outbox::clock::store_floor(&tx, report.pull.clock_floor.as_deref())?;
            tx.commit().map_err(write_err)?;
            Ok(report)
        })?;
        if report.pull.applied != 0 {
            self.wake_mirror();
        }
        if report.pull.purged != 0 {
            self.inner.maintenance.wake_now();
        }
        Ok(report)
    }
}

fn pending(
    tx: &Transaction<'_>,
    generation: &str,
    after: i64,
    cursor: i64,
    limit: u16,
) -> Result<Vec<PulledEnvelope>, StoreError> {
    tx.prepare_cached(
        "SELECT seq, entity, entity_id, op_id, envelope FROM pending_unknown \
         WHERE generation = ?1 AND seq > ?2 AND seq <= ?3 ORDER BY seq LIMIT ?4",
    )
    .map_err(write_err)?
    .query_map((generation, after, cursor, limit), |row| {
        Ok(PulledEnvelope {
            seq: row.get(0)?,
            entity: row.get(1)?,
            id: row.get(2)?,
            op: row.get(3)?,
            envelope: row.get(4)?,
        })
    })
    .map_err(write_err)?
    .collect::<Result<_, _>>()
    .map_err(write_err)
}
