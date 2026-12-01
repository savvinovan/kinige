//! The last authenticated or acknowledged HLC and durable clock-skew receipts (§2 of ADR-0001).

use crate::error::{read_err, write_err};
use crate::hlc_state::get_state;
use crate::{Now, Store, StoreError};
use kinige_crypto::header::Header;
use kinige_domain::hlc;
use rusqlite::{Transaction, TransactionBehavior};

pub(crate) const FLOOR: &str = "server_clock_floor";

pub(crate) fn store_floor(tx: &Transaction<'_>, newest: Option<&str>) -> Result<(), StoreError> {
    if let Some(newest) = newest {
        tx.execute(
            "INSERT INTO sync_state(key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value
             WHERE excluded.value > sync_state.value COLLATE BINARY",
            (FLOOR, newest),
        )
        .map_err(write_err)?;
    }
    Ok(())
}

pub(crate) fn latest_stamp(header: &Header) -> Option<&str> {
    stamps(header).max()
}

pub(crate) fn stamps(header: &Header) -> impl Iterator<Item = &str> {
    header.groups.values().map(|group| group.h.as_str()).chain(
        header
            .purged_of
            .iter()
            .flat_map(|groups| groups.values().map(String::as_str)),
    )
}

impl Store {
    /// Keeps the original bytes and remembers which exact operation was refused for its clock.
    pub fn record_sync_clock_refusal(
        &self,
        generation: u64,
        op: &str,
        now: &Now,
    ) -> Result<(), StoreError> {
        let op = op.to_string();
        let at = now.ms;
        self.write(move |conn| {
            let tx = conn
                .transaction_with_behavior(TransactionBehavior::Immediate)
                .map_err(write_err)?;
            if get_state(&tx, "generation").map_err(write_err)?.as_deref()
                == Some(&generation.to_string())
            {
                tx.execute(
                    "UPDATE change_outbox SET skew_observed_at = COALESCE(skew_observed_at, ?2)
                     WHERE op_id = ?1 AND acked_seq IS NULL",
                    (&op, at),
                )
                .map_err(write_err)?;
            }
            tx.commit().map_err(write_err)
        })
    }

    /// Positive drift of the newest verified server timestamp. Local and unauthenticated stamps do not affect it.
    pub fn sync_peer_clock_ahead(&self, now: &Now) -> Result<u64, StoreError> {
        let physical = u64::try_from(now.ms).unwrap_or(0);
        self.read(|conn| {
            let Some(stamp) = get_state(conn, FLOOR).map_err(read_err)? else {
                return Ok(0);
            };
            let (clock, _) = hlc::parse(&stamp)
                .map_err(|_| StoreError::Read("invalid verified clock stamp".into()))?;
            Ok(clock.l.saturating_sub(physical))
        })
    }
}
