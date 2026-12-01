//! A new pull from zero after a stale cursor or a restored generation (ADR-0001 §6.3).

use super::{AFTER, ENTITY, PHASE, PULLING, SyncPosition, invalid, position};
use crate::attachment::BLOB_PROBE_AFTER;
use crate::error::{read_err, write_err};
use crate::hlc_state::{get_state, set_state};
use crate::sync_outbox::keys_for_account;
use crate::{Store, StoreError};
use kinige_domain::sync::ResyncCause;
use rusqlite::{Connection, Transaction, TransactionBehavior};
use std::collections::HashSet;

const CAUSE: &str = "resync_cause";
const LINEAGE: &str = "lineage";

impl Store {
    /// The lineage saved with the cursor, oldest generation first. Times and ids are kept as integers locally.
    pub fn sync_lineage(&self) -> Result<Vec<(u64, i64)>, StoreError> {
        self.read(|conn| match get_state(conn, LINEAGE).map_err(read_err)? {
            Some(saved) => {
                serde_json::from_str(&saved).map_err(|_| invalid("invalid stored sync lineage"))
            }
            None => Ok(Vec::new()),
        })
    }

    /// Accepts a stale or generation-change reply for the cursor the request used. Push waits for the new full pull.
    pub fn restart_sync_pull(
        &self,
        expected: SyncPosition,
        generation: u64,
        epoch: i64,
        stale: bool,
        lineage: Vec<(u64, i64)>,
    ) -> Result<(), StoreError> {
        let changed = expected.generation != generation;
        if generation == 0
            || epoch < 0
            || (!changed && (!stale || epoch < expected.known_epoch))
            || (changed && !valid_lineage(generation, &lineage))
        {
            return Err(invalid("invalid server cursor reset"));
        }
        self.write_with_sync(move |conn, keys| {
            let tx = conn
                .transaction_with_behavior(TransactionBehavior::Immediate)
                .map_err(write_err)?;
            keys_for_account(&tx, keys)?;
            if position(&tx)? != expected {
                return Err(invalid("the sync cursor has already moved"));
            }
            let initial =
                expected.generation == 0 && get_state(&tx, "bound").map_err(write_err)?.is_none();
            if changed {
                let encoded = serde_json::to_string(&lineage)
                    .map_err(|_| invalid("could not save sync lineage"))?;
                set_state(&tx, LINEAGE, &encoded).map_err(write_err)?;
                reset_acknowledgements(&tx)?;
            }
            set_state(&tx, "generation", &generation.to_string()).map_err(write_err)?;
            set_state(&tx, "known_epoch", &epoch.to_string()).map_err(write_err)?;
            set_state(&tx, "cursor", "0").map_err(write_err)?;
            set_state(&tx, PHASE, PULLING).map_err(write_err)?;
            tx.execute(
                "DELETE FROM sync_state WHERE key IN (?1, ?2, ?3, 'head')",
                (CAUSE, ENTITY, AFTER),
            )
            .map_err(write_err)?;
            tx.execute("DELETE FROM sync_remote_seen", [])
                .map_err(write_err)?;
            if !initial {
                if changed {
                    set_state(&tx, BLOB_PROBE_AFTER, "").map_err(write_err)?;
                }
                let cause = match (changed, stale) {
                    (true, true) => "both",
                    (true, false) => "generation",
                    _ => "stale",
                };
                set_state(&tx, CAUSE, cause).map_err(write_err)?;
            }
            tx.commit().map_err(write_err)
        })
    }
}

fn reset_acknowledgements(tx: &Transaction<'_>) -> Result<(), StoreError> {
    // Keep one purge per entity id when resetting the generation's sequences. The outbox has a matching unique index.
    tx.execute(
        "DELETE FROM change_outbox AS old WHERE old.kind = 'purged' AND old.acked_seq IS NOT NULL AND EXISTS \
         (SELECT 1 FROM change_outbox newer WHERE newer.entity = old.entity AND newer.entity_id = old.entity_id \
          AND newer.kind = 'purged' AND (newer.acked_seq IS NULL OR newer.rowid > old.rowid))",
        [],
    ).map_err(write_err)?;
    tx.execute(
        "UPDATE change_outbox SET acked_seq = NULL, skew_observed_at = NULL
         WHERE acked_seq IS NOT NULL OR skew_observed_at IS NOT NULL",
        [],
    )
    .map_err(write_err)?;
    tx.execute(
        "UPDATE tombstone AS child SET confirmed = 0, cascade_of = CASE WHEN EXISTS \
         (SELECT 1 FROM tombstone AS parent WHERE parent.id = child.known_parent \
         AND parent.entity = CASE WHEN child.entity = 'message' THEN 'chat' ELSE 'message' END) \
         THEN child.known_parent ELSE child.cascade_of END WHERE confirmed = 1",
        [],
    )
    .map_err(write_err)?;
    Ok(())
}

pub(super) fn cause(conn: &Connection) -> Result<ResyncCause, StoreError> {
    match get_state(conn, CAUSE).map_err(read_err)?.as_deref() {
        None => Ok(ResyncCause::Binding),
        Some("stale") => Ok(ResyncCause::StaleCursor),
        Some("generation") => Ok(ResyncCause::GenerationChanged),
        Some("both") => Ok(ResyncCause::StaleAndGeneration),
        Some(_) => Err(invalid("invalid resync cause")),
    }
}

pub(super) fn clear_cause(tx: &Transaction<'_>) -> Result<(), StoreError> {
    tx.execute("DELETE FROM sync_state WHERE key = ?1", [CAUSE])
        .map_err(write_err)?;
    Ok(())
}

pub(crate) fn observe_epoch(
    tx: &Transaction<'_>,
    previous: i64,
    received: i64,
) -> Result<(), StoreError> {
    if received > previous && cause(tx)? == ResyncCause::GenerationChanged {
        set_state(tx, CAUSE, "both").map_err(write_err)?;
    }
    Ok(())
}

fn valid_lineage(generation: u64, lineage: &[(u64, i64)]) -> bool {
    let mut seen = HashSet::new();
    lineage.len() <= 64
        && lineage.last().is_some_and(|entry| entry.0 == generation)
        && lineage
            .iter()
            .all(|&(id, cut)| id != 0 && cut >= 0 && seen.insert(id))
}
