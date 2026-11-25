//! Deterministic revisions for concurrent text and placement edits (ADR-0001 §3.4).

use super::projection;
use crate::StoreError;
use crate::sync_outbox::{Entity, SyncKeys, enqueue_upsert, version_confirmed};
use kinige_crypto::ids::conflict_revision_id;
use kinige_domain::sync::{Contest, Versioned, conflict_revision, needs_conflict_revision};
use rusqlite::Transaction;

pub(super) fn preserve(
    tx: &Transaction<'_>,
    keys: &SyncKeys,
    message: &str,
    known: bool,
    contests: &[Contest],
    at: i64,
) -> Result<(), StoreError> {
    for contest in contests
        .iter()
        .filter(|c| matches!(c.group.as_str(), "body" | "placement"))
    {
        let own_pending = contest.loser_is_local
            && !version_confirmed(tx, message, &contest.group, &contest.loser.hlc, known)?;
        if !needs_conflict_revision(&contest.group, &contest.winner, &contest.loser, own_pending) {
            continue;
        }
        let made = conflict_revision(message, &contest.group, &contest.loser)
            .map_err(|_| StoreError::Write("could not preserve a sync conflict".into()))?;
        let id = conflict_revision_id(keys.dek.rev_key(), &made)
            .map_err(|_| StoreError::Write("could not identify a sync conflict".into()))?;
        let mut record = Versioned::new();
        record.set("core", made.core);
        if projection::store_conflict(tx, &id, &record)? {
            enqueue_upsert(tx, Some(keys), Entity::Revision, &id, at)?;
        }
    }
    Ok(())
}
